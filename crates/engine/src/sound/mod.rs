//! The sound of a session: one thread takes every row's sound about sixteen times a second (Windows keeps it meanwhile),
//! lays it on the engine's clock, mixes and encodes it. With nothing to encode it only measures or listens.
mod client;
pub mod devices;
mod fx;
mod line;
pub mod partition;
pub mod plan;

use client::{Client, Target};
use devices::Change;
use kairos_core::ipc::LiveRow;
use kairos_core::packet::{Packet, Ticks, TrackInfo};
use kairos_core::settings::{Audio, AudioSourceKind};
use kairos_core::{info, warn};
use kairos_media::AacEncoder;
use kairos_win::{fore, now};
use line::{Line, Place};
use plan::{Row, Source};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::*;

pub use client::processes_supported;

/// One AAC frame.
const BLOCK: usize = 1024;
const TICK_MS: u32 = 60;
/// A block is mixed this long after its end (100 ms, in frames): what every capture brings by then.
const LATE: i64 = 4800;

#[derive(Clone)]
pub struct Config { pub audio: Audio, pub game_only: bool, pub voice: bool, pub start: Ticks }
impl Config {
    pub fn plan(&self) -> plan::Plan { plan::plan(&self.audio, processes_supported(), self.game_only, self.voice) }
}
pub type Out = Box<dyn FnMut(Packet) + Send>;
/// Hears the microphone: 48 kHz, one channel, and when it began.
pub type Ear = Box<dyn FnMut(&[f32], Ticks) + Send>;

enum Cmd { Config(Box<Config>), Live(Vec<LiveRow>), Stop }
struct Shared {
    wake: HANDLE,
    cmds: Mutex<Vec<Cmd>>,
    levels: Mutex<Vec<(String, f32)>>,
    /// Someone looks at the levels until then.
    levels_until: AtomicI64,
    game: AtomicU32,
    /// Kairos's own chime plays until then: what records the whole PC is silent meanwhile.
    chime_until: AtomicI64,
    devices_changed: AtomicBool,
    look: AtomicBool,
    quiet: Mutex<Vec<String>>,
    no_mic: AtomicBool,
}
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}
impl Shared { fn wake(&self) { unsafe { let _ = SetEvent(self.wake); } } }
impl Drop for Shared { fn drop(&mut self) { unsafe { let _ = CloseHandle(self.wake); } } }

pub struct Sound { shared: Arc<Shared>, thread: Option<JoinHandle<()>> }
impl Sound {
    /// `out`: where the encoded tracks go (their `Packet::track` counts from 1; the picture is 0). None: nothing is encoded.
    pub fn start(config: Config, game: u32, out: Option<Out>, voice: Option<Ear>) -> windows::core::Result<(Sound, Vec<TrackInfo>)> {
        let shared = Arc::new(Shared {
            wake: unsafe { CreateEventW(None, false, false, None)? }, cmds: Mutex::default(), levels: Mutex::default(), levels_until: AtomicI64::new(0), game: AtomicU32::new(game),
            chime_until: AtomicI64::new(0), devices_changed: AtomicBool::new(false), look: AtomicBool::new(true), quiet: Mutex::default(), no_mic: AtomicBool::new(false),
        });
        let (tx, rx) = mpsc::sync_channel(1);
        let s = shared.clone();
        let thread = std::thread::Builder::new().name("Sound".into()).stack_size(256 << 10).spawn(move || {
            kairos_win::com(true);
            unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL); }
            {
                let names = config.plan().tracks;
                let tracks: windows::core::Result<Vec<Track>> = if out.is_some() {
                    names.iter().enumerate().map(|(i, _)| Track::new(i as u16 + 1, config.audio.bitrate_kbps)).collect()
                } else { Ok(vec![]) };
                match tracks {
                    Ok(tracks) => {
                        let _ = tx.send(Ok(tracks.iter().zip(&names).map(|(t, n)| t.encoder.track(n)).collect()));
                        Mixer::new(s, config, tracks, out, voice).run();
                    }
                    Err(e) => { let _ = tx.send(Err(e)); }
                }
            }
            unsafe { windows::Win32::System::Com::CoUninitialize(); }
        }).map_err(|_| windows::core::Error::from_thread())?;
        let tracks = rx.recv().unwrap_or_else(|_| Err(windows::Win32::Foundation::E_FAIL.into()))?;
        Ok((Sound { shared, thread: Some(thread) }, tracks))
    }
    fn send(&self, c: Cmd) { if let Ok(mut v) = self.shared.cmds.lock() { v.push(c); } self.shared.wake(); }
    /// New rows, volumes, filters or devices; the file's tracks must be the same ones (`Config::plan`).
    pub fn configure(&self, c: Config) { self.send(Cmd::Config(Box::new(c))); }
    pub fn live(&self, rows: Vec<LiveRow>) { self.send(Cmd::Live(rows)); }
    pub fn game(&self, pid: u32) { if self.shared.game.swap(pid, Relaxed) != pid { self.shared.look.store(true, Relaxed); self.shared.wake(); } }
    /// The loudest since the last ask, by row (0..1).
    pub fn levels(&self) -> Vec<(String, f32)> {
        self.shared.levels_until.store(now() + 2 * kairos_core::packet::SECOND, Relaxed);
        let mut l = self.shared.levels.lock().unwrap_or_else(|e| e.into_inner());
        let v = l.clone();
        for r in l.iter_mut() { r.1 = 0.0; }
        v
    }
    pub fn chime(&self, until: Ticks) { self.shared.chime_until.store(until, Relaxed); }
    /// Rows with nothing to record now (their app is closed).
    pub fn quiet(&self) -> Vec<String> { self.shared.quiet.lock().map(|q| q.clone()).unwrap_or_default() }
    pub fn no_mic(&self) -> bool { self.shared.no_mic.load(Relaxed) }
}
impl Drop for Sound {
    fn drop(&mut self) {
        self.send(Cmd::Stop);
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
}

/// Windows's encoder, or a development run's stand-in.
enum Encoder {
    Windows(AacEncoder),
    #[cfg(debug_assertions)]
    Fake(crate::fake::Aac),
}
impl Encoder {
    fn new(kbps: u32, index: u16) -> windows::core::Result<Encoder> {
        #[cfg(debug_assertions)]
        if crate::fake() { return Ok(Encoder::Fake(crate::fake::Aac::new(index))); }
        Ok(Encoder::Windows(AacEncoder::new(48_000, 2, kbps, index)?))
    }
    fn track(&self, name: &str) -> TrackInfo {
        match self {
            Encoder::Windows(e) => e.track(name),
            #[cfg(debug_assertions)]
            Encoder::Fake(e) => e.track(name),
        }
    }
    fn push(&mut self, sound: &[f32], pts: Ticks, out: &mut dyn FnMut(Packet)) -> windows::core::Result<()> {
        match self {
            Encoder::Windows(e) => e.push(sound, pts, out),
            #[cfg(debug_assertions)]
            Encoder::Fake(e) => { e.push(sound, pts, out); Ok(()) }
        }
    }
    fn finish(&mut self, out: &mut dyn FnMut(Packet)) -> windows::core::Result<()> {
        match self {
            Encoder::Windows(e) => e.finish(out),
            #[cfg(debug_assertions)]
            Encoder::Fake(_) => Ok(()),
        }
    }
}
/// One track's encoder. Silence goes on as copies of the encoder's own silent packet, which costs nothing.
struct Track { index: u16, encoder: Encoder, silent: u32, last: Option<Arc<[u8]>>, resting: bool, next: Ticks }
/// Silent frames through the encoder before its packets hold nothing but silence.
const SETTLED: u32 = 6;
impl Track {
    fn new(index: u16, kbps: u32) -> windows::core::Result<Track> {
        Ok(Track { index, encoder: Encoder::new(kbps, index)?, silent: 0, last: None, resting: false, next: Ticks::MIN })
    }
    fn feed(&mut self, sound: Option<&[f32]>, pts: Ticks, out: &mut dyn FnMut(Packet)) -> windows::core::Result<()> {
        const FRAME: Ticks = BLOCK as i64 * 625 / 3;
        let Track { last, next, .. } = self;
        let mut pass = |p: Packet| {
            // An encoder started again gives a frame from before its start: that place is taken.
            if p.pts < next.saturating_sub(FRAME / 2) { return; }
            *next = p.pts + FRAME;
            *last = Some(p.data.clone());
            out(p);
        };
        match sound {
            Some(s) => { self.silent = 0; self.resting = false; return self.encoder.push(s, pts, &mut pass); }
            None if self.silent < SETTLED => { self.silent += 1; return self.encoder.push(&SILENCE, pts, &mut pass); }
            None => {}
        }
        if !self.resting { self.encoder.finish(&mut pass)?; self.resting = true; }
        if let Some(data) = last.clone() && pts >= next.saturating_sub(FRAME / 2) {
            *next = pts + FRAME;
            out(Packet { track: self.index, pts, dts: pts, duration: FRAME, key: true, data });
        }
        Ok(())
    }
}
static SILENCE: [f32; BLOCK * 2] = [0.0; BLOCK * 2];

struct Capture { target: Target, client: Option<Client>, place: Place, mic: Option<fx::Mic>, pending: Vec<f32>, pending_at: i64, opened: String, retry: Ticks, wait: Ticks }
impl Capture {
    fn new(target: Target, row: &Row) -> Capture {
        Capture { target, client: None, place: Place::default(), mic: fx::Mic::new(row.noise, row.gate), pending: vec![], pending_at: 0, opened: String::new(), retry: 0, wait: kairos_core::packet::SECOND }
    }
    fn open(&mut self, e: Option<&windows::Win32::Media::Audio::IMMDeviceEnumerator>) {
        self.opened = self.device(e);
        match Client::open(&self.target) {
            Ok(c) => { info!("sound: {} opened", c.name()); self.client = Some(c); self.place = Place::default(); self.pending.clear(); self.wait = kairos_core::packet::SECOND; }
            Err(e) => {
                if self.wait == kairos_core::packet::SECOND { warn!("sound: {:?} did not open: {e}", self.target); }
                self.retry = now() + self.wait;
                self.wait = (self.wait * 2).min(60 * kairos_core::packet::SECOND);
            }
        }
    }
    /// The device its setting means now.
    fn device(&self, e: Option<&windows::Win32::Media::Audio::IMMDeviceEnumerator>) -> String {
        match (&self.target, e) {
            (Target::Input(id), Some(e)) => devices::find(e, id, false).map(|d| devices::id_of(&d)).unwrap_or_default(),
            (Target::Output(id), Some(e)) => devices::find(e, id, true).map(|d| devices::id_of(&d)).unwrap_or_default(),
            _ => String::new(),
        }
    }
}

struct Strip { row: Row, gain: f32, line: Line, captures: Vec<Capture>, peak: f32 }

struct Mixer {
    shared: Arc<Shared>, config: Config, strips: Vec<Strip>, tracks: Vec<Track>, out: Option<Out>, voice: Option<Ear>,
    /// The next frame to mix, by its number since `config.start`; `late`: how long after it that happens.
    next: i64, late: i64, limiter: fx::Limiter, enumerator: Option<windows::Win32::Media::Audio::IMMDeviceEnumerator>, watch: Option<devices::Watch>,
    /// Kept while they run: an app's session closes in its silence, and the start of its next sound would be lost.
    kept: HashSet<u32>, looked: Ticks, buffers: Vec<Vec<f32>>, fold: Vec<f32>, mono: Vec<f32>, failed: bool,
}
impl Mixer {
    fn new(shared: Arc<Shared>, config: Config, tracks: Vec<Track>, out: Option<Out>, voice: Option<Ear>) -> Mixer {
        let enumerator = if crate::fake() { None } else { devices::enumerator().inspect_err(|e| warn!("sound: no devices: {e}")).ok() };
        let tell = shared.clone();
        let watch = enumerator.as_ref().and_then(|e| devices::Watch::new(e, Arc::new(move |c| {
            tell.look.store(true, Relaxed);
            if c == Change::Devices { tell.devices_changed.store(true, Relaxed); tell.wake(); }
        })).ok());
        let mut m = Mixer { shared, config: config.clone(), strips: vec![], tracks, out, voice, next: 0, late: LATE, limiter: Default::default(), enumerator, watch, kept: HashSet::new(), looked: 0,
            buffers: vec![vec![0.0; BLOCK * 2]; kairos_core::settings::OWN_TRACKS + 2], fold: vec![], mono: vec![], failed: false };
        m.next = m.frame(now());
        m.next -= m.next.rem_euclid(BLOCK as i64);
        m.configure(config);
        m
    }
    fn frame(&self, t: Ticks) -> i64 { (t - self.config.start) * 3 / 625 }

    fn run(mut self) {
        loop {
            unsafe { WaitForSingleObject(self.shared.wake, TICK_MS); }
            let cmds = std::mem::take(&mut *self.shared.cmds.lock().unwrap_or_else(|e| e.into_inner()));
            for c in cmds {
                match c {
                    Cmd::Stop => { self.stop(); return; }
                    Cmd::Config(c) => self.configure(*c),
                    Cmd::Live(rows) => for r in rows {
                        for s in self.strips.iter_mut().filter(|s| s.row.id == r.id) { s.row.gain = if r.muted { 0.0 } else { r.volume.clamp(0.0, 2.0) as f32 }; }
                    },
                }
            }
            if self.shared.devices_changed.swap(false, Relaxed) { self.devices_changed(); }
            let t = now();
            // The look asked for by a new sound; and now and then anyway, for apps that closed or came silently.
            if (self.shared.look.load(Relaxed) && t - self.looked > kairos_core::packet::SECOND / 2) || t - self.looked > 15 * kairos_core::packet::SECOND { self.look(t); }
            self.read(t);
            self.mix(t);
        }
    }
    fn stop(&mut self) {
        if let Some(out) = &mut self.out { for t in self.tracks.iter_mut().filter(|t| !t.resting) { let _ = t.encoder.finish(&mut |p| out(p)); } }
    }

    fn configure(&mut self, c: Config) {
        let plan = c.plan();
        let early = plan.rows.iter().map(|r| -r.offset_ms as i64 * 48).max().unwrap_or(0).max(0);
        self.late = LATE + early;
        let mut old = std::mem::take(&mut self.strips);
        self.strips = plan.rows.into_iter().map(|row| {
            let room = 24_000 + self.late + (row.offset_ms.max(0) as i64) * 48;
            let line = Line::new(room as usize, self.next);
            match old.iter().position(|s| s.row.id == row.id && s.row.source == row.source && s.row.kind == row.kind) {
                Some(i) => {
                    let mut s = old.swap_remove(i);
                    if (s.row.noise, s.row.gate) != (row.noise, row.gate) { for c in &mut s.captures { c.mic = fx::Mic::new(row.noise, row.gate); c.pending.clear(); } }
                    if s.row.offset_ms != row.offset_ms { s.line = line; }
                    s.row = row;
                    s
                }
                None => {
                    let captures = match &row.source {
                        Source::Input(id) => vec![Capture::new(Target::Input(id.clone()), &row)],
                        Source::Output(id) => vec![Capture::new(Target::Output(id.clone()), &row)],
                        Source::Programs => vec![],
                    };
                    Strip { gain: row.gain, row, line, captures, peak: 0.0 }
                }
            }
        }).collect();
        self.config = Config { start: self.config.start, ..c };
        *self.shared.levels.lock().unwrap_or_else(|e| e.into_inner()) = self.strips.iter().filter(|s| !s.row.id.is_empty()).map(|s| (s.row.id.clone(), 0.0)).collect();
        let programs = self.strips.iter().any(|s| s.row.source == Source::Programs);
        if let Some(w) = &mut self.watch { w.sessions(programs); }
        self.shared.look.store(true, Relaxed);
        self.looked = 0;
    }
    fn devices_changed(&mut self) {
        let programs = self.strips.iter().any(|s| s.row.source == Source::Programs);
        if let Some(w) = &mut self.watch { w.sessions(programs); }
        let e = self.enumerator.clone();
        for c in self.strips.iter_mut().flat_map(|s| &mut s.captures) {
            if c.client.is_none() { c.retry = 0; c.wait = kairos_core::packet::SECOND; }
            else if !matches!(c.target, Target::Process(_)) && c.device(e.as_ref()) != c.opened { c.client = None; c.retry = 0; }
        }
    }

    /// Finds the programs of each row.
    fn look(&mut self, t: Ticks) {
        self.shared.look.store(false, Relaxed);
        self.looked = t;
        if self.strips.iter().any(|s| s.row.source == Source::Programs) {
            let found = self.programs();
            for s in self.strips.iter_mut().filter(|s| s.row.source == Source::Programs) {
                let want = found.get(&s.row.id).map(Vec::as_slice).unwrap_or(&[]);
                s.captures.retain(|c| matches!(c.target, Target::Process(p) if want.contains(&p)));
                for &pid in want.iter().take(32) {
                    if !s.captures.iter().any(|c| c.target == Target::Process(pid)) { s.captures.push(Capture::new(Target::Process(pid), &s.row)); }
                }
            }
        }
        *self.shared.quiet.lock().unwrap_or_else(|e| e.into_inner()) = self.strips.iter().filter(|s| s.captures.is_empty() && !s.row.id.is_empty()).map(|s| s.row.id.clone()).collect();
    }
    fn programs(&mut self) -> HashMap<String, Vec<u32>> {
        let game = self.shared.game.load(Relaxed);
        let procs: Vec<partition::Proc> = fore::processes().into_iter().map(|(pid, parent, name)| partition::Proc { pid, parent, name }).collect();
        let e = self.enumerator.as_ref();
        let outputs: Vec<String> = self.strips.iter().filter_map(|s| match &s.row.source { Source::Output(id) => e.and_then(|e| devices::find(e, id, true).ok()).map(|d| devices::id_of(&d)), _ => None }).collect();
        let (with_sound, on_outputs) = e.map(|e| devices::players(e, &outputs)).unwrap_or_default();
        let running: HashSet<u32> = procs.iter().map(|p| p.pid).collect();
        self.kept.retain(|p| running.contains(p) && !on_outputs.contains(p));
        self.kept.extend(&with_sound);
        let a = &self.config.audio;
        let targets = a.sources.iter().filter(|r| r.kind == AudioSourceKind::App).map(|r| (r.id.clone(), r.target.clone())).collect();
        let has = |list: &[String], n: &str| list.iter().any(|x| x.eq_ignore_ascii_case(n));
        let rows: Vec<Row> = self.strips.iter().map(|s| s.row.clone()).collect();
        let found = partition::assign(&procs, &self.kept, &partition::Input {
            game, rows: &rows, targets: &targets, on_outputs: &on_outputs, own_name: "Kairos",
            left_out: &|n| has(&a.other_left_out, n) || partition::is_mixer(n) && !has(&a.other_kept_in, n),
        }, &Processes(Default::default()));
        let other = rows.iter().find(|r| r.kind == AudioSourceKind::OtherSounds).and_then(|r| found.get(&r.id));
        self.kept = other.into_iter().flatten().copied().collect();
        found
    }

    fn read(&mut self, t: Ticks) {
        let start = self.config.start;
        let mut no_mic = false;
        for s in &mut self.strips {
            let Strip { row, line, captures, .. } = s;
            let offset = row.offset_ms as i64 * 48;
            let mic = matches!(row.source, Source::Input(_));
            for c in captures {
                if c.client.is_none() && t >= c.retry { c.open(self.enumerator.as_ref()); }
                let Some(client) = &mut c.client else { no_mic |= row.kind == AudioSourceKind::Microphone; continue };
                let (place, fx, pending, pending_at) = (&mut c.place, &mut c.mic, &mut c.pending, &mut c.pending_at);
                let (mono, mut voice) = (&mut self.mono, if row.voice { self.voice.as_mut() } else { None });
                let done = client.read(&mut self.fold, |at, n, sound| {
                    // With no time from Windows the packet has just ended.
                    let due = at.or((!place.started()).then(|| t - n as i64 * 625 / 3)).map(|at| (at - start) * 3 / 625 + offset);
                    let (at, made, joined) = place.put(due, n);
                    if mic {
                        match sound { Some(s) => fx::voice(s, mono), None => { mono.clear(); mono.resize(n, 0.0); } }
                        if let Some(v) = &mut voice { v(mono, start + (at - offset) * 625 / 3); }
                    }
                    if row.tracks == 0 { return; }
                    if let Some(fx) = fx {
                        if !joined { pending.clear(); }
                        if pending.is_empty() { *pending_at = at; }
                        let k = mono.len();
                        pending.extend((0..made).map(|i| mono[(i * k / made.max(1)).min(k - 1)]));
                        let whole = pending.len() / fx::BLOCK * fx::BLOCK;
                        for (i, b) in pending[..whole].chunks_exact_mut(fx::BLOCK).enumerate() {
                            fx.run(b);
                            line.add(*pending_at + (i * fx::BLOCK) as i64 - fx.delay(), fx::BLOCK, |i| [b[i]; 2]);
                        }
                        pending.drain(..whole);
                        *pending_at += whole as i64;
                    } else if let Some(s) = sound {
                        let empty = |c: usize| s.iter().skip(c).step_by(2).all(|x| x.abs() < 1e-5);
                        if mic && (empty(0) || empty(1)) { line.add(at, made, |i| [mono[(i * n / made).min(n - 1)]; 2]); }
                        else { line.add(at, made, |i| line::stretched(s, n, made, i)); }
                    }
                });
                if let Err(e) = done { info!("sound: {} ended: {e}", client.name()); c.client = None; c.retry = t; }
            }
        }
        self.shared.no_mic.store(no_mic, Relaxed);
    }

    fn mix(&mut self, t: Ticks) {
        let end = self.frame(t) - self.late;
        if end - self.next > 480_000 {
            // The PC slept or the thread was held for long: go on from now.
            let skip = (end - self.next) / BLOCK as i64 * BLOCK as i64;
            self.next += skip;
            for s in &mut self.strips { s.line = Line::new((24_000 + self.late + s.row.offset_ms.max(0) as i64 * 48) as usize, self.next); }
        }
        while self.next + BLOCK as i64 <= end { self.block(t); self.next += BLOCK as i64; }
        if t < self.shared.levels_until.load(Relaxed) {
            let mut l = self.shared.levels.lock().unwrap_or_else(|e| e.into_inner());
            for s in &mut self.strips {
                if let Some(r) = l.iter_mut().find(|r| r.0 == s.row.id) { r.1 = r.1.max(s.peak.min(1.0)); }
                s.peak = 0.0;
            }
        }
    }
    fn block(&mut self, t: Ticks) {
        let pts = self.config.start + self.next * 625 / 3;
        let metered = t < self.shared.levels_until.load(Relaxed);
        let chime = pts < self.shared.chime_until.load(Relaxed);
        let (scratch, tracks) = self.buffers.split_last_mut().expect("made with seven");
        let mut used = 0u8;
        for s in &mut self.strips {
            if s.row.tracks == 0 && !metered { s.line.take(scratch); continue; }
            let to = if chime && matches!(s.row.source, Source::Output(_)) { 0.0 } else { s.row.gain };
            let from = std::mem::replace(&mut s.gain, to);
            if !s.line.take(scratch) || from == 0.0 && to == 0.0 { continue; }
            let step = (to - from) / BLOCK as f32;
            for (i, f) in scratch.chunks_exact_mut(2).enumerate() {
                let g = from + step * i as f32;
                f[0] *= g;
                f[1] *= g;
            }
            if metered { s.peak = scratch.iter().fold(s.peak, |m, x| m.max(x.abs())); }
            for (k, track) in tracks.iter_mut().enumerate().filter(|(k, _)| s.row.tracks >> k & 1 == 1) {
                if used >> k & 1 == 0 { track.copy_from_slice(scratch); used |= 1 << k; }
                else { for (a, b) in track.iter_mut().zip(scratch.iter()) { *a += b; } }
            }
        }
        let Some(out) = &mut self.out else { return };
        if used & 1 == 1 { self.limiter.run(&mut tracks[0]); }
        for (k, track) in self.tracks.iter_mut().enumerate() {
            if let Err(e) = track.feed((used >> k & 1 == 1).then_some(&tracks[k][..]), pts, &mut |p| out(p)) && !std::mem::replace(&mut self.failed, true) { warn!("sound: track {k} not encoded: {e}"); }
        }
    }
}

/// What the partition asks about processes, each asked once a look.
struct Processes(std::cell::RefCell<HashMap<u32, Option<u64>>>);
impl partition::Look for Processes {
    fn started(&self, pid: u32) -> Option<u64> { *self.0.borrow_mut().entry(pid).or_insert_with(|| crate::perf::started(pid)) }
    fn path(&self, pid: u32) -> Option<std::path::PathBuf> { fore::path_of(pid) }
    fn install_folder(&self, exe: &std::path::Path) -> Option<std::path::PathBuf> { crate::games::install_folder(exe) }
}
