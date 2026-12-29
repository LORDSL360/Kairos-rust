//! A clip playing: one thread decodes pictures a few ahead, one the sound, and the sound device's clock is the time.
//! The window asks which picture is due. Paused, both threads sleep and the device is closed.
use kairos_core::edit::dsp::Tempo;
use kairos_core::packet::{SECOND, Ticks};
use kairos_core::{info, warn};
use kairos_media::{AudioOut, AudioReader, Frame, Gpu, RATE, VideoInfo, VideoReader};
use kairos_uikit::{Texture, Waker};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;

/// Pictures decoded ahead: the decoder has only a few of its own.
const AHEAD: usize = 4;
/// Sound made ahead, in frames.
const SOUND_AHEAD: usize = RATE as usize / 4;

#[derive(Default)]
struct State {
    quit: bool,
    playing: bool,
    speed: f64,
    /// Where the time was last counted from; `turn` counts that, `cut` the jumps of the pictures: nothing from before one is
    /// used after it. Going on after a pause, another speed or track start the sound anew, not the pictures.
    from: Ticks,
    turn: u64,
    cut: u64,
    frames: VecDeque<Frame>,
    pictures_done: bool,
    info: Option<VideoInfo>,
    failed: bool,
    /// Which sound track; None: the first is not opened (a file without sound).
    track: usize,
}
struct Shared { s: Mutex<State>, stir: Condvar, sound: Mutex<VecDeque<f32>>, waker: Waker }
impl Shared {
    fn state(&self) -> MutexGuard<'_, State> { self.s.lock().unwrap_or_else(|e| e.into_inner()) }
    fn sound(&self) -> MutexGuard<'_, VecDeque<f32>> { self.sound.lock().unwrap_or_else(|e| e.into_inner()) }
    fn change<R>(&self, f: impl FnOnce(&mut State) -> R) -> R { let r = f(&mut self.state()); self.stir.notify_all(); r }
}

pub struct Playback {
    shared: Arc<Shared>,
    out: Option<AudioOut>,
    threads: Vec<JoinHandle<()>>,
    shown: Option<Frame>,
    serial: u64,
    /// The picture asked for by the last seek is not there yet.
    waiting: bool,
}
impl Playback {
    pub fn open(device: &ID3D11Device, path: &Path, waker: Waker) -> Playback {
        crate::clips::media();
        let shared = Arc::new(Shared { s: Mutex::new(State { speed: 1.0, ..Default::default() }), stir: Condvar::new(), sound: Default::default(), waker });
        let mut threads = vec![];
        let mut start = |name: &str, f: Box<dyn FnOnce() + Send>| match std::thread::Builder::new().name(name.into()).spawn(f) { Ok(t) => threads.push(t), Err(e) => warn!("player: {e}") };
        match Gpu::of(device) {
            Ok(gpu) => { let (s, p) = (shared.clone(), path.to_path_buf()); start("player pictures", Box::new(move || pictures(&s, &gpu, &p))); }
            Err(e) => { warn!("player: {e}"); shared.state().failed = true; }
        }
        let (s, p) = (shared.clone(), path.to_path_buf());
        start("player sound", Box::new(move || sound(&s, p)));
        let s = shared.clone();
        // Never waits for a file: what is not there yet is silence, and the clock stands meanwhile.
        let out = AudioOut::open(None, Box::new(move |to: &mut [f32]| {
            let mut q = s.sound();
            let n = q.len().min(to.len()) & !1;
            for (t, v) in to.iter_mut().zip(q.drain(..n)) { *t = v; }
            drop(q);
            if n > 0 { s.stir.notify_all(); }
            n / 2
        })).inspect_err(|e| warn!("player: {e}")).ok();
        Playback { shared, out, threads, shown: None, serial: 0, waiting: true }
    }

    pub fn info(&self) -> Option<VideoInfo> { self.shared.state().info.clone() }
    pub fn failed(&self) -> bool { self.shared.state().failed }
    pub fn duration(&self) -> Ticks { self.shared.state().info.as_ref().map_or(0, |i| i.duration) }
    pub fn playing(&self) -> bool { self.shared.state().playing }
    pub fn speed(&self) -> f64 { self.shared.state().speed }
    pub fn track(&self) -> usize { self.shared.state().track }

    pub fn time(&self) -> Ticks {
        let s = self.shared.state();
        if !s.playing { return s.from; }
        let end = s.info.as_ref().map_or(Ticks::MAX, |i| i.duration);
        (s.from + (self.out.as_ref().map_or(0, |o| o.position()) as f64 * s.speed) as Ticks).min(end)
    }
    /// Everything goes on from `t`.
    fn start_at(&mut self, t: Ticks, jump: bool, more: impl FnOnce(&mut State)) {
        self.shared.change(|s| {
            let end = s.info.as_ref().map_or(Ticks::MAX, |i| (i.duration - i.duration.min(SECOND / 30)).max(0));
            s.from = t.clamp(0, end);
            s.turn += 1;
            if jump { s.cut += 1; s.frames.clear(); s.pictures_done = false; }
            more(s);
        });
        // After the count went up: the sound thread puts nothing old in any more.
        self.shared.sound().clear();
        if let Some(o) = &self.out { o.flush(); }
        self.waiting |= jump;
    }
    pub fn seek(&mut self, t: Ticks) { self.start_at(t, true, |_| {}); }
    pub fn play(&mut self) {
        if self.playing() { return; }
        let at = self.time();
        let end = self.duration();
        let over = end > 0 && at >= end - SECOND / 10;
        self.start_at(if over { 0 } else { at }, over, |s| s.playing = true);
        if let Some(o) = &self.out { o.play(); }
    }
    pub fn pause(&mut self) {
        if !self.playing() { return; }
        let at = self.time();
        if let Some(o) = &self.out { o.pause(); }
        // The picture that shows stays; the next ones are those after it.
        self.shared.change(|s| { s.playing = false; s.from = at; });
    }
    /// The next picture or the one before, paused.
    pub fn step(&mut self, on: bool) {
        self.pause();
        let long = self.info().map_or(SECOND / 60, |i| SECOND * i.fps.1.max(1) as i64 / i.fps.0.max(1) as i64);
        let (at, d) = self.shown.as_ref().map_or((self.time(), long), |f| (f.pts, if f.duration > 0 { f.duration } else { long }));
        // Into the middle of the picture, so rounding never lands beside it.
        self.seek(if on { at + d + d / 2 } else { at - d / 2 });
    }
    pub fn set_speed(&mut self, speed: f64) { let at = self.time(); self.start_at(at, false, |s| s.speed = speed.clamp(0.1, 4.0)); }
    pub fn set_track(&mut self, track: usize) { let at = self.time(); self.start_at(at, false, |s| s.track = track); }
    pub fn set_volume(&self, v: f32) { if let Some(o) = &self.out { o.set_volume(v); } }
    pub fn ended(&self) -> bool { let d = self.duration(); d > 0 && self.playing() && self.time() >= d - SECOND / 200 }

    /// The picture to show now, and how many milliseconds until the next is due (None: nothing is coming by itself).
    pub fn picture(&mut self) -> (Option<Texture>, Option<f64>) {
        let now = self.time();
        let mut s = self.shared.state();
        let mut took = false;
        if self.waiting {
            if let Some(f) = s.frames.pop_front() { self.shown = Some(f); self.waiting = false; took = true; }
        }
        if s.playing && !self.waiting { while s.frames.front().is_some_and(|f| f.pts <= now) { self.shown = s.frames.pop_front(); took = true; } }
        let next = s.playing.then(|| match s.frames.front() { Some(f) => (f.pts - now) as f64 / 10_000.0 / s.speed, None if s.pictures_done => 30.0, None => 4.0 });
        let hdr = s.info.as_ref().is_some_and(|i| i.hdr);
        drop(s);
        if took { self.serial += 1; self.shared.stir.notify_all(); }
        (self.shown.as_ref().map(|f| Texture { texture: f.texture.clone(), slice: f.subresource, serial: self.serial, hdr }), next)
    }
    /// The time of the picture that shows.
    pub fn shown_at(&self) -> Option<Ticks> { self.shown.as_ref().map(|f| f.pts) }
    /// Out of the way of a file to be moved or deleted: the threads end, the file is closed.
    pub fn close(&mut self) {
        self.shared.change(|s| { s.quit = true; s.frames.clear(); });
        self.out = None;
        self.shown = None;
        for t in self.threads.drain(..) { let _ = t.join(); }
    }
}
impl Drop for Playback { fn drop(&mut self) { self.close(); } }

fn pictures(sh: &Shared, gpu: &Arc<Gpu>, path: &Path) {
    kairos_win::com(true);
    let fail = |e: windows::core::Error| { info!("player: {e}"); sh.state().failed = true; sh.waker.wake(); };
    let mut r = match VideoReader::open(gpu, path) { Ok(r) => r, Err(e) => return fail(e) };
    sh.change(|s| s.info = Some(r.info().clone()));
    sh.waker.wake();
    let mut cut = 0;
    let mut errors = 0;
    loop {
        let to = {
            let mut s = sh.state();
            while !s.quit && s.cut == cut && (s.pictures_done || s.frames.len() >= AHEAD) { s = sh.stir.wait(s).unwrap_or_else(|e| e.into_inner()); }
            if s.quit { return; }
            (s.cut != cut).then(|| { cut = s.cut; s.from })
        };
        if let Some(t) = to && let Err(e) = r.seek(t) { info!("player: {e}"); }
        let next = r.next();
        let mut s = sh.state();
        if s.cut != cut { continue; }
        match next {
            Ok(Some(f)) => {
                errors = 0;
                let first = s.frames.is_empty();
                s.frames.push_back(f);
                let news = first && to.is_some();
                drop(s);
                if news { sh.waker.wake(); }
            }
            Ok(None) => { s.pictures_done = true; drop(s); sh.waker.wake(); }
            Err(e) => {
                s.pictures_done = true;
                drop(s);
                errors += 1;
                // A broken place in the file: it shows what it has. Nothing at all: it cannot be played.
                if errors > 3 { return fail(e); }
                info!("player: {e}");
                sh.waker.wake();
            }
        }
    }
}

/// The decoded sound around the place being played, for the tempo's looks back and ahead.
struct Source { reader: Option<AudioReader>, first: i64, data: Vec<f32>, ended: bool }
impl Source {
    fn read(&mut self, at: i64, to: &mut [f32]) {
        let n = (to.len() / 2) as i64;
        if let Some(r) = &mut self.reader { while !self.ended && self.first + (self.data.len() as i64 / 2) < at + n { match r.read(&mut self.data) { Ok(true) => {} Ok(false) => self.ended = true, Err(e) => { info!("player sound: {e}"); self.ended = true; } } } }
        for (i, f) in to.chunks_exact_mut(2).enumerate() {
            let k = at + i as i64 - self.first;
            let v = if k >= 0 { self.data.get(k as usize * 2..k as usize * 2 + 2) } else { None };
            f.copy_from_slice(v.unwrap_or(&[0.0, 0.0]));
        }
        // What lies well behind is let go, now and then.
        let old = (at - RATE as i64 / 10 - self.first).clamp(0, self.data.len() as i64 / 2);
        if old > RATE as i64 { self.data.drain(..old as usize * 2); self.first += old; }
    }
}
fn sound(sh: &Shared, path: PathBuf) {
    kairos_win::com(true);
    let mut turn = u64::MAX;
    let mut opened = usize::MAX;
    let mut src = Source { reader: None, first: 0, data: vec![], ended: false };
    let mut tempo = Tempo::new();
    let mut out = vec![0f32; Tempo::HOP * 2];
    let mut made = 0u64;
    loop {
        let (from, speed, track, fresh) = {
            let mut s = sh.state();
            loop {
                if s.quit { return; }
                if s.playing && (s.turn != turn || sh.sound().len() < SOUND_AHEAD * 2) { break; }
                s = sh.stir.wait(s).unwrap_or_else(|e| e.into_inner());
            }
            let fresh = s.turn != turn;
            turn = s.turn;
            (s.from, s.speed, s.track, fresh)
        };
        if fresh {
            if track != opened { opened = track; src.reader = AudioReader::open(&path, track).inspect_err(|e| info!("player sound: {e}")).ok(); }
            // From a little before, where the tempo looks back.
            src.first = (from as i128 * RATE as i128 / SECOND as i128) as i64;
            src.data.clear();
            src.ended = src.reader.as_mut().is_some_and(|r| r.seek(from).is_err());
            tempo = Tempo::new();
            made = 0;
        }
        let start = from as f64 * RATE as f64 / SECOND as f64;
        let at = start + made as f64 * speed;
        if speed == 1.0 { src.read(at.round() as i64, &mut out); } else { tempo.hop(at, &mut |a, b| src.read(a, b), &mut out); }
        made += Tempo::HOP as u64;
        // Under the state's lock, so a seek between never gets sound from before it.
        let s = sh.state();
        if s.turn == turn { sh.sound().extend(&out); }
    }
}
