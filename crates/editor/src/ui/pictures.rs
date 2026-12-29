//! Small pictures for the window: frames of files for the timeline, and finished stills of the edit (looks, effects,
//! transitions). One quiet thread makes them, what shows now first; it ends (its decoders with it) when nothing is wished.
use crate::still::Stills;
use kairos_core::edit::{Project, resolve};
use kairos_core::packet::SECOND;
use kairos_media::{Gpu, Thumbnailer};
use kairos_uikit::{Id, Image};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

enum Work {
    /// A file's picture at a second; not `exact`: the key picture before it.
    Frame { file: PathBuf, at: f64, width: u32, exact: bool },
    Still { project: Arc<Project>, at: f64, size: (u32, u32) },
}
#[derive(Default)]
struct Shared { queue: HashMap<u64, (Work, u64)>, done: Vec<(u64, Option<Image>)>, working: bool, closing: bool }
pub struct Pictures {
    gpu: Option<Arc<Gpu>>,
    shared: Arc<(Mutex<Shared>, Condvar)>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// None: it could not be made, and is not asked for again.
    have: HashMap<u64, (Option<Image>, u64)>,
    /// The frames kept of each file, by their milliseconds.
    frames: HashMap<String, BTreeMap<i64, u64>>,
    bytes: usize,
    tick: u64,
}
/// All the pictures kept, in bytes.
const MOST: usize = 24 << 20;
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }
fn weight(i: &Option<Image>) -> usize { i.as_ref().map_or(0, |i| (i.size().x * i.size().y) as usize * 4) }

impl Pictures {
    pub fn new(gpu: Option<Arc<Gpu>>, wake: Arc<dyn Fn() + Send + Sync>) -> Pictures { Pictures { gpu, shared: Arc::default(), wake, have: HashMap::new(), frames: HashMap::new(), bytes: 0, tick: 0 } }
    /// Takes in what was made, forgets what no frame asks for any more.
    pub fn new_frame(&mut self) {
        self.tick += 1;
        let now = self.tick;
        let done = {
            let mut s = lock(&self.shared.0);
            s.queue.retain(|_, w| w.1 + 2 >= now);
            std::mem::take(&mut s.done)
        };
        for (k, i) in done { self.bytes += weight(&i); if let Some(old) = self.have.insert(k, (i, now)) { self.bytes -= weight(&old.0); } }
        if self.bytes > MOST {
            let mut old: Vec<(u64, u64)> = self.have.iter().filter(|(_, h)| h.0.is_some() && h.1 + 2 < now).map(|(k, h)| (h.1, *k)).collect();
            old.sort_unstable();
            for (_, k) in old { if self.bytes <= MOST * 3 / 4 { break; } if let Some(h) = self.have.remove(&k) { self.bytes -= weight(&h.0); } }
            let have = &self.have;
            self.frames.retain(|_, f| { f.retain(|_, k| have.contains_key(k)); !f.is_empty() });
        }
    }
    fn get(&mut self, key: u64, work: impl FnOnce() -> Work) -> Option<Image> {
        let now = self.tick;
        if let Some(h) = self.have.get_mut(&key) { h.1 = now; return h.0.clone(); }
        let mut s = lock(&self.shared.0);
        if let Some(w) = s.queue.get_mut(&key) { w.1 = now; return None; }
        s.queue.insert(key, (work(), now));
        if s.working { drop(s); self.shared.1.notify_one(); return None; }
        s.working = true;
        drop(s);
        let (shared, gpu, wake) = (self.shared.clone(), self.gpu.clone(), self.wake.clone());
        if std::thread::Builder::new().name("editor pictures".into()).spawn(move || make(&shared, gpu, &*wake)).is_err() { lock(&self.shared.0).working = false; }
        None
    }
    /// The file's picture at a second (what a project keeps for it will do), `width` pixels wide; none until it is ready:
    /// a frame comes by itself then. `exact`: that very picture, else the key picture before it, which is much quicker.
    pub fn frame(&mut self, file: &str, at: f64, width: u32, exact: bool) -> Option<Image> {
        let at = (at.max(0.) * 1000.).round();
        self.get(Id::new((file, at as i64, width, exact)).0, || Work::Frame { file: resolve(file), at: at / 1000., width, exact })
    }
    /// The same, and while it is being made the nearest one there is (a strip of them never goes blank when it is zoomed).
    pub fn frame_or_near(&mut self, file: &str, at: f64, width: u32, exact: bool) -> Option<Image> {
        let ms = (at.max(0.) * 1000.).round() as i64;
        if let Some(i) = self.frame(file, at, width, exact) {
            let key = Id::new((file, ms, width, exact)).0;
            if !self.frames.contains_key(file) { self.frames.insert(file.into(), BTreeMap::new()); }
            self.frames.get_mut(file)?.insert(ms, key);
            return Some(i);
        }
        let of = self.frames.get(file)?;
        let (before, after) = (of.range(..=ms).next_back(), of.range(ms..).next());
        let key = match (before, after) { (Some(b), Some(a)) => if ms - b.0 <= a.0 - ms { b.1 } else { a.1 }, (b, a) => b.or(a)?.1 };
        self.have.get(key).and_then(|h| h.0.clone())
    }
    /// A finished still of an edit, made once for each `key` (put all it depends on in it): `edit` gives the project and the edit second.
    pub fn still(&mut self, key: impl std::hash::Hash, size: (u32, u32), edit: impl FnOnce() -> (Arc<Project>, f64)) -> Option<Image> {
        self.get(Id::new(("still", size)).with(key).0, || { let (project, at) = edit(); Work::Still { project, at, size } })
    }
    /// Pictures are still being made.
    pub fn busy(&self) -> bool { let s = lock(&self.shared.0); !s.queue.is_empty() || !s.done.is_empty() }
}
impl Drop for Pictures { fn drop(&mut self) { lock(&self.shared.0).closing = true; self.shared.1.notify_one(); } }

fn make(shared: &(Mutex<Shared>, Condvar), gpu: Option<Arc<Gpu>>, wake: &(dyn Fn() + Send + Sync)) {
    use windows::Win32::System::Threading::*;
    kairos_win::com(true);
    unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL); }
    let media = kairos_media::startup().is_ok();
    let mut files: Vec<(PathBuf, u32, Option<Thumbnailer>)> = vec![];
    let mut stills: Option<Stills> = None;
    loop {
        let (key, work) = {
            let mut s = lock(&shared.0);
            loop {
                if s.closing { s.working = false; drop(s); drop((files, stills)); if media { kairos_media::shutdown(); } return; }
                // The newest wish first; the frames of one file in their order, so the decoder goes on from one to the next.
                let next = s.queue.iter().max_by(|a, b| a.1.1.cmp(&b.1.1).then_with(|| match (&a.1.0, &b.1.0) {
                    (Work::Frame { file: x, at: p, .. }, Work::Frame { file: y, at: q, .. }) => y.cmp(x).then(q.total_cmp(p)),
                    (Work::Still { .. }, Work::Frame { .. }) => std::cmp::Ordering::Less,
                    (Work::Frame { .. }, Work::Still { .. }) => std::cmp::Ordering::Greater,
                    _ => b.0.cmp(a.0),
                })).map(|w| *w.0);
                if let Some(k) = next && let Some(w) = s.queue.remove(&k) { break (k, w.0); }
                let (g, t) = shared.1.wait_timeout(s, Duration::from_secs(8)).unwrap_or_else(|e| e.into_inner());
                s = g;
                if t.timed_out() && s.queue.is_empty() { s.working = false; drop(s); drop((files, stills)); if media { kairos_media::shutdown(); } return; }
            }
        };
        let made = match work {
            Work::Frame { file, at, width, exact } => frame(&mut files, file, at, width, exact),
            Work::Still { project, at, size } => {
                if stills.is_none() { stills = gpu.as_ref().and_then(|g| Stills::new(g).ok()); }
                stills.as_mut().and_then(|s| s.draw(&project, at, size).ok()).and_then(|i| Image::from_bgra(i.width, i.height, i.pixels))
            }
        };
        lock(&shared.0).done.push((key, made));
        wake();
    }
}
fn frame(files: &mut Vec<(PathBuf, u32, Option<Thumbnailer>)>, file: PathBuf, at: f64, width: u32, exact: bool) -> Option<Image> {
    if crate::files::is_picture(&file) { return Image::load(&file, width); }
    let n = files.iter().position(|f| f.0 == file && f.1 == width).unwrap_or_else(|| {
        // A decoder for each file, the ones used last.
        if files.len() >= 4 { files.remove(0); }
        let t = Thumbnailer::open(&file, width).inspect_err(|e| kairos_core::warn!("frames of {}: {e}", file.display())).ok();
        files.push((file, width, t));
        files.len() - 1
    });
    let f = files.remove(n);
    files.push(f);
    let t = files.last_mut()?.2.as_mut()?;
    let ticks = (at * SECOND as f64) as i64;
    let i = if exact { t.at(ticks) } else { t.near(ticks) }.ok()?;
    Image::from_bgra(i.width, i.height, i.pixels)
}
