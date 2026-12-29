//! Smart Save: the user's own phrase, said into the microphone, saves the replay (another one takes a screenshot).
//! In silence only an energy gate runs, on the microphone's thread; sound wakes one thread that asks a small speech detector, and only
//! the start of what someone says is compared with the phrase. Nothing at all is loaded or running while it is off. No Windows here.
mod feed;
mod math;
mod models;
mod onnx;
mod phrase;
mod segment;

pub use models::{CHUNK, RATE, Vad, VadState};
pub use feed::{BLOCK, Third};
pub use math::{L, Spectra};
pub use phrase::Action;

use feed::{Block, Gate, Queue};
use kairos_core::ipc::VoiceStatus;
use kairos_core::packet::{SECOND, Ticks};
use kairos_core::settings::Voice;
use kairos_core::{info, warn};
use models::{Embedder, Seq};
use phrase::{Phrase, Problem, SAMPLES, Sample, Verdict};
use segment::{STARTS_WITHIN, Segmenter};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// One phrase acts at most once in this time.
const COOLDOWN: Duration = Duration::from_secs(10);
/// A test ends by itself.
const TEST_LASTS: Duration = Duration::from_secs(90);
/// A recording or a test ends once nobody asks for the status: a window that went away never leaves Smart Save deaf.
const UNWATCHED: Duration = Duration::from_secs(15);
/// A match stays shown this long though something else is heard.
const SHOWN: Duration = Duration::from_secs(2);

/// A phrase was said.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub action: Action,
    /// When it began, on the clock `feed` was given.
    pub since: Ticks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode { Idle, Enrolling, Testing }

struct State {
    settings: Voice,
    mode: Mode,
    target: Action,
    samples: usize,
    message: Option<&'static str>,
    mic: bool,
    /// The models did not load.
    failed: bool,
    /// The phrases on the disk, and a count that changes with them.
    saved: [bool; 2],
    version: [u32; 2],
    /// Changes with every change of mode: what was heard before it no longer counts.
    epoch: u32,
    asked: Instant,
    since: Instant,
    /// The last thing heard: strength, whether it matched, which phrase it was nearer to, when.
    last: Option<(f64, bool, Action, Instant)>,
    thread: Option<std::thread::Thread>,
}
impl State {
    fn wanted(&self) -> bool { !self.failed && (self.mode != Mode::Idle || self.settings.enabled && (self.saved[0] || self.saved[1])) }
    fn enter(&mut self, mode: Mode) {
        self.mode = mode;
        (self.asked, self.since) = (Instant::now(), Instant::now());
        (self.message, self.last, self.samples) = (None, None, 0);
        self.epoch = self.epoch.wrapping_add(1);
    }
    /// Ends a recording or a test nobody watches any more.
    fn expire(&mut self) {
        if self.mode != Mode::Idle && (self.asked.elapsed() > UNWATCHED || self.mode == Mode::Testing && self.since.elapsed() > TEST_LASTS) { self.enter(Mode::Idle); }
    }
}

struct Shared {
    models: PathBuf,
    dir: PathBuf,
    state: Mutex<State>,
    /// The microphone's thread only ever tries this lock; the others hold it for a moment, as listening starts and ends.
    gate: Mutex<Option<Gate>>,
    wanted: AtomicBool,
    begin: Box<dyn Fn() + Send + Sync>,
    heard: Box<dyn Fn(Heard) + Send + Sync>,
}
impl Shared {
    fn state(&self) -> MutexGuard<'_, State> { self.state.lock().unwrap_or_else(|e| e.into_inner()) }
    fn gate(&self) -> MutexGuard<'_, Option<Gate>> { self.gate.lock().unwrap_or_else(|e| e.into_inner()) }
}

pub struct VoiceTrigger(Arc<Shared>);

impl VoiceTrigger {
    /// `models`: the folder of the three ONNX files (`paths::asset("models")`); `dir`: where the phrases are kept
    /// (`paths::local().join("voice")`). `begin` runs first on the voice's thread (lower its priority there); `heard` runs on it too.
    pub fn new(models: PathBuf, dir: PathBuf, begin: impl Fn() + Send + Sync + 'static, heard: impl Fn(Heard) + Send + Sync + 'static) -> VoiceTrigger {
        let saved = [Action::Clip, Action::Shot].map(|a| phrase::saved(&dir, a));
        let now = Instant::now();
        let state = State {
            settings: Voice::default(), mode: Mode::Idle, target: Action::Clip, samples: 0, message: None, mic: false, failed: false, saved, version: [0; 2],
            epoch: 0, asked: now, since: now, last: None, thread: None,
        };
        VoiceTrigger(Arc::new(Shared { models, dir, state: Mutex::new(state), gate: Mutex::new(None), wanted: AtomicBool::new(false), begin: Box::new(begin), heard: Box::new(heard) }))
    }

    /// Whether the microphone's sound is wanted now (one atomic read): open the microphone for it when nothing else has.
    pub fn listening(&self) -> bool { self.0.wanted.load(Relaxed) }

    /// A phrase is being recorded or tested now: the microphone is wanted whatever else runs.
    pub fn trying(&self) -> bool { let mut s = self.0.state(); s.expire(); s.mode != Mode::Idle }

    /// The microphone's sound, 48 kHz mono, first heard at `at`. For one audio thread: it never waits and wakes nobody in silence.
    pub fn feed(&self, sound: &[f32], at: Ticks) {
        if !self.listening() { return; }
        if let Ok(mut g) = self.0.gate.try_lock() && let Some(g) = g.as_mut() { g.feed(sound, at); }
    }

    /// On or off, and how strict.
    pub fn configure(&self, v: &Voice) {
        let mut s = self.0.state();
        s.settings = v.clone();
        s.failed = false;
        self.look(&mut s);
        self.update(&mut s);
    }
    pub fn mic(&self, connected: bool) { self.0.state().mic = connected; }

    /// Records a phrase: three samples, one after another.
    pub fn enroll(&self, target: Action) {
        let mut s = self.0.state();
        s.failed = false;
        s.enter(Mode::Enrolling);
        s.target = target;
        self.update(&mut s);
    }
    /// Shows how near what is said comes to the phrases, and does nothing else.
    pub fn test(&self) {
        let mut s = self.0.state();
        self.look(&mut s);
        if s.saved == [false; 2] { return; }
        s.failed = false;
        s.enter(Mode::Testing);
        self.update(&mut s);
    }
    pub fn cancel(&self) {
        let mut s = self.0.state();
        s.enter(Mode::Idle);
        self.update(&mut s);
    }
    pub fn delete(&self, which: Action) {
        let mut s = self.0.state();
        phrase::delete(&self.0.dir, which);
        s.saved[which as usize] = phrase::saved(&self.0.dir, which);
        s.version[which as usize] += 1;
        s.enter(Mode::Idle);
        self.update(&mut s);
    }
    /// What the window shows; asked again and again while a recording or a test is on.
    pub fn status(&self) -> VoiceStatus {
        let mut s = self.0.state();
        s.expire();
        s.asked = Instant::now();
        self.look(&mut s);
        self.update(&mut s);
        let on = s.settings.enabled && s.saved != [false; 2];
        VoiceStatus {
            state: match s.mode {
                _ if s.failed => "error",
                Mode::Enrolling => "enrolling",
                Mode::Testing => "testing",
                Mode::Idle if on && !s.mic => "no-mic",
                Mode::Idle if on => "listening",
                Mode::Idle => "",
            }.into(),
            samples: s.samples as u32,
            needed: SAMPLES as u32,
            has_phrase: s.saved[0],
            has_shot_phrase: s.saved[1],
            heard: s.last.map(|l| l.1),
            strength: s.last.map(|l| l.0),
            heard_shot: s.last.is_some_and(|l| l.2 == Action::Shot),
            for_shot: s.target == Action::Shot,
            message: if s.failed { Some("voice.err.files") } else if s.mode != Mode::Idle && !s.mic { Some("voice.err.noMic") } else { s.message }.map(Into::into),
        }
    }

    /// The phrases' files may have been changed from outside.
    fn look(&self, s: &mut State) {
        for a in [Action::Clip, Action::Shot] {
            let there = phrase::saved(&self.0.dir, a);
            if there != s.saved[a as usize] { s.saved[a as usize] = there; s.version[a as usize] += 1; }
        }
    }
    /// Starts the voice's thread when it is wanted; it ends by itself when it is not.
    fn update(&self, s: &mut State) {
        let wanted = s.wanted();
        self.0.wanted.store(wanted, Relaxed);
        if let Some(t) = &s.thread {
            if let Some(g) = self.0.gate().as_mut() { g.epoch(s.epoch); }
            t.unpark();
            return;
        }
        if !wanted { return; }
        let (shared, queue) = (self.0.clone(), Arc::new(Queue::new()));
        let reads = queue.clone();
        match std::thread::Builder::new().name("Smart Save".into()).stack_size(512 << 10).spawn(move || run(&shared, &reads)) {
            Ok(t) => {
                *self.0.gate() = Some(Gate::new(queue, t.thread().clone(), s.epoch));
                s.thread = Some(t.thread().clone());
            }
            Err(e) => warn!("smart save: no thread ({e})"),
        }
    }
}
impl Drop for VoiceTrigger {
    fn drop(&mut self) {
        let mut s = self.0.state();
        s.settings.enabled = false;
        s.enter(Mode::Idle);
        self.update(&mut s);
    }
}

fn run(sh: &Shared, queue: &Queue) {
    (sh.begin)();
    let mut l = Listener::new(sh);
    let mut b = Block::EMPTY;
    while l.follow() {
        let mut any = false;
        while queue.pop(&mut b) {
            any = true;
            if l.epoch != Some(b.epoch) {
                if !l.follow() { return; }
                if l.epoch != Some(b.epoch) { continue; }
            }
            if !l.block(&b) { break; }
        }
        if !any { if l.mode == Mode::Idle { std::thread::park(); } else { std::thread::park_timeout(Duration::from_secs(1)); } }
    }
}

/// How near this voice's ordinary talk comes to a phrase: the line a phrase must be under stays clear of it.
#[derive(Default)]
struct Talk(VecDeque<f64>);
impl Talk {
    fn add(&mut self, score: f64) {
        if !score.is_finite() { return; }
        if self.0.len() == 200 { self.0.pop_front(); }
        self.0.push_back(score);
    }
    /// The sensitivity's threshold, lowered to stay under the nearest tenth of the talk heard; careful until enough was heard.
    fn limit(&self, threshold: f64) -> f64 {
        if self.0.len() < 30 { return threshold.min(0.085); }
        let mut all: Vec<f64> = self.0.iter().copied().collect();
        let (_, near, _) = all.select_nth_unstable_by(self.0.len() / 10, f64::total_cmp);
        threshold.min((*near - 0.010).max(0.050))
    }
}

/// Of the phrases under their own line, the nearer one for its line.
fn pick(scores: [Option<f64>; 2], limits: [f64; 2]) -> Option<Action> {
    let near = |i: usize| scores[i].filter(|s| *s < limits[i]).map(|s| s / limits[i]);
    match (near(0), near(1)) {
        (None, None) => None,
        (Some(c), Some(s)) if s < c => Some(Action::Shot),
        (Some(_), _) => Some(Action::Clip),
        _ => Some(Action::Shot),
    }
}

/// The voice's thread: everything that is only there while Smart Save listens.
struct Listener<'a> {
    sh: &'a Shared,
    loaded: Option<(Vad, Embedder)>,
    third: Third,
    vad: VadState,
    segments: Segmenter,
    ready: bool,
    epoch: Option<u32>,
    mode: Mode,
    phrases: [Option<Phrase>; 2],
    versions: [u32; 2],
    talk: [Talk; 2],
    samples: Vec<Sample>,
    loose: u32,
    acted: [Option<Instant>; 2],
}

impl<'a> Listener<'a> {
    fn new(sh: &'a Shared) -> Self {
        Listener {
            sh, loaded: None, third: Third::new(), vad: VadState::default(), segments: Segmenter::new(false, segment::MAX_SPEECH), ready: false, epoch: None, mode: Mode::Idle,
            phrases: [None, None], versions: [0; 2], talk: Default::default(), samples: vec![], loose: 0, acted: [None; 2],
        }
    }
    /// Takes over the mode it should be in; false: nothing is wanted any more, and the thread ends.
    fn follow(&mut self) -> bool {
        let mut s = self.sh.state();
        s.expire();
        let wanted = s.wanted();
        self.sh.wanted.store(wanted, Relaxed);
        if !wanted {
            s.thread = None;
            *self.sh.gate() = None;
            return false;
        }
        if self.epoch != Some(s.epoch) {
            if let Some(g) = self.sh.gate().as_mut() { g.epoch(s.epoch); }
            (self.epoch, self.mode, self.ready, self.loose) = (Some(s.epoch), s.mode, false, 0);
            self.samples.clear();
            self.vad = VadState::default();
            self.third.reset();
        }
        true
    }

    /// False: the mode changed or the models are missing; look at the state again.
    fn block(&mut self, b: &Block) -> bool {
        if self.loaded.is_none() {
            match Vad::load(&self.sh.models).and_then(|v| Ok((v, Embedder::load(&self.sh.models)?))) {
                Ok(m) => self.loaded = Some(m),
                Err(e) => {
                    warn!("smart save: its models do not load ({e})");
                    let mut s = self.sh.state();
                    s.enter(Mode::Idle);
                    s.failed = true;
                    return false;
                }
            }
        }
        if !self.ready {
            // Listening checks as much of what is said as the longest phrase needs.
            let long = [Action::Clip, Action::Shot].map(|a| if self.know(a) { self.phrases[a as usize].as_ref().map_or(0.0, |p| p.seconds) } else { 0.0 });
            let long = long[0].max(long[1]);
            self.segments = Segmenter::new(self.mode == Mode::Enrolling, if long > 0.0 { Segmenter::head_for(long) } else { segment::MAX_SPEECH });
            self.ready = true;
        }
        let mut found: Vec<Vec<f32>> = vec![];
        let mut keep = |x: &[f32]| found.push(x.to_vec());
        if b.fresh {
            self.segments.end(&mut keep);
            self.vad = VadState::default();
            self.third.reset();
        }
        let mut chunk = [0f32; CHUNK];
        self.third.run(&b.sound, &mut chunk);
        let Some((vad, _)) = &mut self.loaded else { return false };
        let chance = vad.hear(&mut self.vad, &chunk);
        self.segments.push(&chunk, chance, &mut keep);
        if b.end { self.segments.end(&mut keep); }
        for x in found {
            // Its last sample is this block's.
            let since = b.at + feed::BLOCK as Ticks * SECOND / 48_000 - x.len() as Ticks * SECOND / RATE as Ticks;
            if !(if self.mode == Mode::Enrolling { self.sample(&x) } else { self.compare(&x, since) }) { return false; }
        }
        true
    }

    /// Has the phrase ready, from its files when it is new or was changed; false: there is none.
    fn know(&mut self, a: Action) -> bool {
        let i = a as usize;
        let (saved, version) = { let s = self.sh.state(); (s.saved[i], s.version[i]) };
        if self.versions[i] != version { (self.phrases[i], self.versions[i]) = (None, version); self.talk[i] = Talk::default(); }
        if !saved { return false; }
        if self.phrases[i].is_none() {
            let Some((_, e)) = &mut self.loaded else { return false };
            match phrase::load(&self.sh.dir, a, e) {
                Ok(p) => { info!("smart save: {a:?} phrase, spread {:.3}", p.spread); self.phrases[i] = Some(p); }
                // Cut short by a crash: asked for again, instead of being deaf to it for good.
                Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                    warn!("smart save: the {a:?} phrase's recording is damaged: record it again");
                    let mut s = self.sh.state();
                    if s.version[i] == version { phrase::delete(&self.sh.dir, a); s.saved[i] = false; s.version[i] += 1; }
                }
                // Held for a moment by another program: read at the next words.
                Err(_) => {}
            }
        }
        self.phrases[i].is_some()
    }

    fn sample(&mut self, said: &[f32]) -> bool {
        let target = { let s = self.sh.state(); if self.epoch != Some(s.epoch) { return false; } s.target };
        let other = self.know(target.other());
        let Some((_, e)) = &mut self.loaded else { return false };
        let taken = phrase::check(e, said, &self.samples).map_err(|p| match p {
            Problem::Short => "voice.err.short", Problem::Long => "voice.err.long", Problem::Different => "voice.err.different",
        }).and_then(|s| {
            let near = other && self.phrases[target.other() as usize].as_ref().is_some_and(|p| p.too_close(&s));
            if near { Err("voice.err.tooClose") } else { Ok(s) }
        });
        let mut message = None;
        let mut done = None;
        match taken {
            Err(m) => message = Some(m),
            Ok(s) => {
                self.samples.push(s);
                if self.samples.len() == SAMPLES {
                    let built = Phrase::build(e, &self.samples);
                    match phrase::verdict(built.spread, self.loose) {
                        Verdict::SayAgain => {
                            // The one furthest from the others is said again.
                            if built.spread <= phrase::MAX_SPREAD { self.loose += 1; }
                            info!("smart save: samples {:.3} apart, sample {} again", built.spread, built.worst + 1);
                            self.samples.remove(built.worst);
                            message = Some("voice.err.notAlike");
                        }
                        v => done = Some((built, if v == Verdict::Keep { "voice.enrolled" } else { "voice.enrolledLoose" })),
                    }
                }
            }
        }
        let mut s = self.sh.state();
        if self.epoch != Some(s.epoch) { return false; }
        if let Some((built, how)) = done {
            if let Err(e) = phrase::save(&self.sh.dir, target, &self.samples) {
                warn!("smart save: the phrase was not saved ({e}): the last sample is asked again");
                self.samples.pop();
            } else {
                let i = target as usize;
                info!("smart save: {target:?} phrase recorded, spread {:.3}", built.spread);
                s.saved[i] = true;
                s.version[i] += 1;
                (self.phrases[i], self.versions[i], self.talk[i]) = (Some(built), s.version[i], Talk::default());
                s.enter(Mode::Idle);
                s.message = Some(how);
                return false;
            }
        }
        s.samples = self.samples.len();
        s.message = message;
        true
    }

    fn compare(&mut self, said: &[f32], since: Ticks) -> bool {
        let known = [Action::Clip, Action::Shot].map(|a| self.know(a));
        if known == [false; 2] { return true; }
        let Some((_, e)) = &mut self.loaded else { return false };
        let heard = Seq::new(e.embed(said));
        let seconds = said.len() as f64 / RATE as f64;
        let scores = [0, 1].map(|i| self.phrases[i].as_ref().filter(|_| known[i]).map(|p| p.score(&heard, seconds, STARTS_WITHIN)));
        let mut s = self.sh.state();
        if self.epoch != Some(s.epoch) { return false; }
        let limits = [0, 1].map(|i| self.talk[i].limit(s.settings.threshold(self.phrases[i].as_ref().map_or(0.0, |p| p.spread))));
        let hit = pick(scores, limits);
        let near = if scores[1].is_some_and(|b| scores[0].is_none_or(|a| b / limits[1] < a / limits[0])) { Action::Shot } else { Action::Clip };
        let (score, limit) = (scores[near as usize].unwrap_or(f64::INFINITY), limits[near as usize]);
        let now = Instant::now();
        if self.mode == Mode::Testing {
            if hit.is_some() || !s.last.is_some_and(|l| l.1 && l.3.elapsed() < SHOWN) { s.last = Some((phrase::strength(score, limit), hit.is_some(), near, now)); }
        } else {
            // Talk that did nothing sets how near talk comes.
            for i in 0..2 { if let Some(x) = scores[i] && hit.is_none_or(|h| h as usize != i) { self.talk[i].add(x); } }
        }
        // Numbers only, and only of what came near: never what was said.
        if self.mode == Mode::Testing || score < 1.5 * limit { info!("smart save: {near:?} phrase {score:.3} (line {limit:.3}) over {seconds:.1} s"); }
        let Some(a) = hit.filter(|_| self.mode == Mode::Idle && s.settings.enabled) else { return true };
        drop(s);
        if self.acted[a as usize].is_none_or(|t| now - t >= COOLDOWN) {
            self.acted[a as usize] = Some(now);
            (self.sh.heard)(Heard { action: a, since });
        }
        true
    }
}

/// The phrases the original Kairos recorded, taken over once: when this one has no folder for them yet.
pub fn take_over(original: &Path, dir: &Path) {
    if dir.exists() || !original.is_dir() || std::fs::create_dir_all(dir).is_err() { return; }
    for a in [Action::Clip, Action::Shot] {
        if phrase::saved(original, a) {
            for i in 0..SAMPLES { let from = phrase::file(original, a, i); if let Some(n) = from.file_name() { let _ = std::fs::copy(&from, dir.join(n)); } }
        }
    }
}

#[cfg(test)]
mod tests;
