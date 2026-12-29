//! The replay: the last minutes of encoded packets, in a file on a drive or in RAM. Packets are written one after the
//! other, each behind a small head, into blocks of 1 MiB; only the open block, the key pictures' places and the blocks'
//! order are kept in memory. What reaches a drive is encrypted with a key that exists only here.
use crate::packet::{Packet, SECOND, Ticks, TrackInfo, TrackKind};
use aes::Aes128;
use ctr::cipher::{KeyIvInit, StreamCipher, StreamCipherSeek};
use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

pub const BLOCK: usize = 1 << 20;
/// Before each packet: its size, its track and key mark, a check, its dts, how much later it is shown, its length.
const HEAD: usize = 28;
const MARK: u16 = 0x4b52;
/// Blocks waiting for a drive: here a save that holds the drive's place up is given up, there the drive is.
const SAVE_BEHIND: usize = 64;
const DRIVE_BEHIND: usize = 256;
/// Waits before a failed write is tried again: a busy drive, a virus scanner.
const AGAIN: [u64; 5] = [100, 200, 400, 800, 1000];

/// Where the blocks go. Always whole blocks at whole multiples of `BLOCK`, from memory aligned to 4096 (ready for
/// unbuffered files).
pub trait RingStore {
    fn write(&mut self, at: u64, block: &[u8]) -> io::Result<()>;
    fn read(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()>;
    /// Bytes; the ring uses the whole blocks in it, four at least.
    fn capacity(&self) -> u64;
    /// Memory: written at once on the caller's thread and not encrypted.
    fn in_memory(&self) -> bool { false }
}

/// In RAM; a block takes its room when it is first written.
pub struct MemStore { blocks: Vec<Option<Box<[u8]>>> }
impl MemStore {
    pub fn new(capacity: u64) -> Self { MemStore { blocks: (0..capacity / BLOCK as u64).map(|_| None).collect() } }
}
impl RingStore for MemStore {
    fn write(&mut self, at: u64, block: &[u8]) -> io::Result<()> {
        match &mut self.blocks[at as usize / BLOCK] { Some(b) => b.copy_from_slice(block), none => *none = Some(block.into()) }
        Ok(())
    }
    fn read(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
        buf.copy_from_slice(self.blocks[at as usize / BLOCK].as_deref().ok_or(io::ErrorKind::NotFound)?);
        Ok(())
    }
    fn capacity(&self) -> u64 { (self.blocks.len() * BLOCK) as u64 }
    fn in_memory(&self) -> bool { true }
}

/// An ordinary file (tests, and any system without a better one).
pub struct FileStore { file: std::fs::File, capacity: u64 }
impl FileStore {
    pub fn new(path: &std::path::Path, capacity: u64) -> io::Result<Self> {
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(path)?;
        file.set_len(capacity)?;
        Ok(FileStore { file, capacity })
    }
}
impl RingStore for FileStore {
    fn write(&mut self, at: u64, block: &[u8]) -> io::Result<()> {
        use io::{Seek, Write};
        self.file.seek(io::SeekFrom::Start(at))?;
        self.file.write_all(block)
    }
    fn read(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
        use io::{Read, Seek};
        self.file.seek(io::SeekFrom::Start(at))?;
        self.file.read_exact(buf)
    }
    fn capacity(&self) -> u64 { self.capacity }
}

#[repr(C, align(4096))]
struct Block([u8; BLOCK]);
// Any byte is a valid u8; the megabyte never passes through the stack.
fn block() -> Box<Block> { unsafe { Box::new_zeroed().assume_init() } }
fn shared_block() -> Arc<Block> { unsafe { Arc::new_zeroed().assume_init() } }

/// A key picture's place in the stream and the time it is shown.
#[derive(Clone, Copy)]
struct Key { at: u64, pts: Ticks }
/// A save still reading: the block it is at; the ring took its place back.
struct Pin { block: AtomicU64, lost: AtomicBool }

struct State {
    /// Nobody else holds it while it is open.
    open: Arc<Block>,
    /// Bytes ever written: the stream's end. Its last block is the open one.
    end: u64,
    /// Full blocks on their way to the store, from number `placed` on.
    queue: VecDeque<Arc<Block>>,
    spare: Vec<Arc<Block>>,
    /// The places of the blocks in the store, from number `first` on.
    places: VecDeque<u32>,
    first: u64,
    free: VecDeque<u32>,
    unused: u32,
    /// The earliest packet's place that can still be read, and the key pictures after it.
    origin: u64,
    keys: VecDeque<Key>,
    newest: Ticks,
    span: Ticks,
    pins: Vec<Arc<Pin>>,
    /// The line waits for a save, not for the drive.
    held: bool,
    closing: bool,
    failed: Option<String>,
}
impl State {
    fn placed(&self) -> u64 { self.first + self.places.len() as u64 }
}

struct Shared {
    state: Mutex<State>,
    /// The writer: a block is full, a save moved on, the ring closes.
    work: Condvar,
    store: Mutex<Box<dyn RingStore + Send>>,
    blocks: u32,
    memory: bool,
    key: [u8; 16],
    nonce: [u8; 16],
    failed: AtomicBool,
}

pub struct Ring { shared: Arc<Shared>, tracks: Mutex<Vec<TrackInfo>>, video: Option<u16>, writer: Option<std::thread::JoinHandle<()>> }

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

impl Ring {
    /// Keeps the last `span` (and one key picture more). A drive gets a thread of its own that sleeps until a block is
    /// full: `push` never waits for it.
    pub fn new(store: Box<dyn RingStore + Send>, span: Ticks, tracks: Vec<TrackInfo>) -> io::Result<Ring> {
        let blocks = (store.capacity() / BLOCK as u64).min(u32::MAX as u64) as u32;
        if blocks < 4 { return Err(io::Error::new(io::ErrorKind::InvalidInput, "a ring holds at least four blocks")); }
        let (mut key, mut nonce) = ([0u8; 16], [0u8; 16]);
        getrandom::fill(&mut key).map_err(io::Error::other)?;
        getrandom::fill(&mut nonce[..8]).map_err(io::Error::other)?;
        let memory = store.in_memory();
        let video = tracks.iter().position(|t| matches!(t.kind, TrackKind::Video { .. })).map(|i| i as u16);
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                open: shared_block(), end: 0, queue: VecDeque::new(), spare: vec![], places: VecDeque::new(), first: 0, free: VecDeque::new(), unused: 0,
                origin: 0, keys: VecDeque::new(), newest: Ticks::MIN, span, pins: vec![], held: false, closing: false, failed: None,
            }),
            work: Condvar::new(), store: Mutex::new(store), blocks, memory, key, nonce, failed: AtomicBool::new(false),
        });
        let writer = if memory { None } else {
            let s = shared.clone();
            Some(std::thread::Builder::new().name("kairos-ring".into()).stack_size(256 << 10).spawn(move || s.write_blocks())?)
        };
        Ok(Ring { shared, tracks: Mutex::new(tracks), video, writer })
    }

    pub fn tracks(&self) -> Vec<TrackInfo> { lock(&self.tracks).clone() }
    /// A track's description once its encoder knows it (its headers come with the first picture).
    pub fn set_track(&self, i: usize, info: TrackInfo) { if let Some(t) = lock(&self.tracks).get_mut(i) { *t = info; } }
    /// Why the ring takes nothing more: the drive refused, or could not keep up.
    pub fn failed(&self) -> Option<String> {
        if self.shared.failed.load(Relaxed) { lock(&self.shared.state).failed.clone() } else { None }
    }

    /// Adds a packet: a copy into the open block.
    pub fn push(&self, p: &Packet) {
        let size = HEAD + p.data.len();
        if self.shared.failed.load(Relaxed) || p.data.is_empty() || size as u64 > self.shared.blocks as u64 * BLOCK as u64 / 2 { return; }
        let mut head = [0u8; HEAD];
        head[..4].copy_from_slice(&(p.data.len() as u32).to_le_bytes());
        head[4..6].copy_from_slice(&(p.track << 1 | p.key as u16).to_le_bytes());
        head[6..8].copy_from_slice(&MARK.to_le_bytes());
        head[8..16].copy_from_slice(&p.dts.to_le_bytes());
        head[16..24].copy_from_slice(&p.pts.to_le_bytes());
        head[24..].copy_from_slice(&(p.duration.clamp(0, u32::MAX as i64) as u32).to_le_bytes());

        let mut s = lock(&self.shared.state);
        let at = s.end;
        let main = match self.video { Some(v) => p.track == v, None => p.track == 0 };
        self.shared.append(&mut s, &head, at);
        self.shared.append(&mut s, &p.data, at);
        if !main { return; }
        s.newest = s.newest.max(p.pts + p.duration);
        if !p.key { return; }
        s.keys.push_back(Key { at, pts: p.pts });
        let oldest = s.newest - s.span;
        // One key picture before the span, so a save has all of it; one more, for the sound that was encoded before it.
        while s.keys.len() > 2 && s.keys[2].pts <= oldest { s.keys.pop_front(); s.origin = s.keys[0].at; }
        s.release();
    }

    /// How much a save would hold now.
    pub fn seconds(&self) -> f64 {
        let s = lock(&self.shared.state);
        match s.keys.front() { Some(k) => (s.newest - k.pts).clamp(0, s.span) as f64 / SECOND as f64, None => 0.0 }
    }
    /// Shorter: the older part goes with the next key picture. Longer: it fills from here on.
    pub fn set_span(&self, span: Ticks) { lock(&self.shared.state).span = span; }
    /// Starts empty; a save already begun still gets all of its own.
    pub fn clear(&self) {
        let mut s = lock(&self.shared.state);
        s.keys.clear();
        s.origin = s.end;
        s.newest = Ticks::MIN;
        s.release();
    }

    /// The last `last` of the ring as it is now, from the key picture at or before it; read later, on any thread, while
    /// the ring goes on. None without a key picture.
    pub fn snapshot(&self, last: Ticks) -> Option<Snapshot> {
        let mut s = lock(&self.shared.state);
        // Times rounded to the tick must not cost a whole second more.
        let from = s.newest.saturating_sub(last.clamp(0, s.span.max(0))).saturating_add(SECOND / 100);
        let i = s.keys.iter().rposition(|k| k.pts <= from).unwrap_or(0);
        let key = *s.keys.get(i)?;
        let at = if i > 0 { s.keys[i - 1].at } else { s.origin };
        let pin = Arc::new(Pin { block: AtomicU64::new(at / BLOCK as u64), lost: AtomicBool::new(false) });
        s.pins.push(pin.clone());
        Some(Snapshot { shared: self.shared.clone(), pin, video: self.video.unwrap_or(0), at, key, end: s.end, until: s.newest })
    }
    /// `snapshot`, read at once.
    pub fn save(&self, last: Ticks, sink: &mut dyn FnMut(Packet) -> io::Result<()>) -> io::Result<()> {
        self.snapshot(last).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the replay is still empty"))?.read(sink)
    }
}
impl Drop for Ring {
    fn drop(&mut self) {
        lock(&self.shared.state).closing = true;
        self.shared.work.notify_all();
        if let Some(w) = self.writer.take() { let _ = w.join(); }
    }
}

impl State {
    /// Blocks before everything that can be read, and that no save is at, give their places back.
    fn release(&mut self) {
        let keep = self.origin / BLOCK as u64;
        while self.first < keep && !self.pinned(self.first) && let Some(p) = self.places.pop_front() {
            self.free.push_back(p);
            self.first += 1;
        }
    }
    fn pinned(&self, block: u64) -> bool { self.pins.iter().any(|p| p.block.load(Relaxed) <= block) }
    /// A place for the next full block; None while a save still needs the oldest one. `whole`: where the packet being
    /// added starts, the first place that is sure to stay readable.
    fn place(&mut self, blocks: u32, whole: u64) -> Option<u32> {
        if let Some(p) = self.free.pop_front() { return Some(p); }
        if self.unused < blocks { self.unused += 1; return Some(self.unused - 1); }
        self.held = self.pinned(self.first);
        if self.held { return None; }
        let p = self.places.pop_front()?;
        self.first += 1;
        let gone = self.first * BLOCK as u64;
        while self.keys.front().is_some_and(|k| k.at < gone) { self.keys.pop_front(); }
        if self.origin < gone { self.origin = self.keys.front().map_or(whole.max(gone), |k| k.at); }
        Some(p)
    }
}

impl Shared {
    /// Every block has a part of the key stream of its own: the stream's place, which only grows.
    fn cipher(&self, number: u64) -> ctr::Ctr64BE<Aes128> {
        let mut c = ctr::Ctr64BE::<Aes128>::new(&self.key.into(), &self.nonce.into());
        c.seek(number * BLOCK as u64);
        c
    }
    fn append(&self, s: &mut State, mut data: &[u8], whole: u64) {
        while !data.is_empty() {
            let at = (s.end % BLOCK as u64) as usize;
            let n = data.len().min(BLOCK - at);
            Arc::get_mut(&mut s.open).expect("its own").0[at..at + n].copy_from_slice(&data[..n]);
            s.end += n as u64;
            data = &data[n..];
            if at + n == BLOCK { self.seal(s, whole); }
        }
    }
    /// The open block is full: it goes to the store, or waits in line for it.
    fn seal(&self, s: &mut State, whole: u64) {
        if self.memory {
            // No drive to wait for; blocks a save holds up wait in RAM as well.
            if s.queue.is_empty() && let Some(place) = s.place(self.blocks, whole) {
                let r = lock(&self.store).write(place as u64 * BLOCK as u64, &s.open.0);
                s.places.push_back(place);
                if let Err(e) = r { self.fail(s, e.to_string()); }
                return;
            }
        }
        let next = s.spare.pop().unwrap_or_else(shared_block);
        let full = std::mem::replace(&mut s.open, next);
        s.queue.push_back(full);
        if self.memory {
            while !s.queue.is_empty() && let Some(place) = s.place(self.blocks, whole) {
                let b = s.queue.pop_front().expect("not empty");
                let r = lock(&self.store).write(place as u64 * BLOCK as u64, &b.0);
                s.places.push_back(place);
                if let Err(e) = r { self.fail(s, e.to_string()); return; }
            }
        }
        if s.queue.len() > SAVE_BEHIND && s.held {
            // Newer seconds matter more than a save whose disk stands still.
            for p in s.pins.drain(..) { p.lost.store(true, Relaxed); }
            s.held = false;
        }
        if s.queue.len() > DRIVE_BEHIND { self.fail(s, "the drive could not keep up".into()); }
        if !self.memory { self.work.notify_one(); }
    }
    fn fail(&self, s: &mut State, why: String) {
        s.failed.get_or_insert(why);
        s.queue.clear();
        self.failed.store(true, Relaxed);
    }

    /// The drive's thread.
    fn write_blocks(&self) {
        let mut sealed = block();
        let mut s = lock(&self.state);
        loop {
            let ready = if s.closing || s.failed.is_some() { return } else if s.queue.is_empty() { None } else {
                let whole = s.end;
                s.place(self.blocks, whole)
            };
            let Some(place) = ready else {
                s = self.work.wait(s).unwrap_or_else(|e| e.into_inner());
                continue;
            };
            let (number, plain) = (s.placed(), s.queue[0].clone());
            drop(s);
            self.cipher(number).apply_keystream_b2b(&plain.0, &mut sealed.0);
            drop(plain);
            let mut waits = AGAIN.iter();
            let r = loop {
                let r = lock(&self.store).write(place as u64 * BLOCK as u64, &sealed.0);
                match (&r, waits.next()) { (Err(_), Some(&ms)) if !lock(&self.state).closing => std::thread::sleep(Duration::from_millis(ms)), _ => break r }
            };
            s = lock(&self.state);
            if let Err(e) = r { self.fail(&mut s, e.to_string()); return; }
            if let Some(mut b) = s.queue.pop_front() && s.spare.len() < 2 && Arc::get_mut(&mut b).is_some() { s.spare.push(b); }
            s.places.push_back(place);
            s.release();
        }
    }

    /// Block `number` as it was pushed: from the open one, the line to the drive, or the store.
    fn fetch(&self, number: u64, pin: &Pin, into: &mut Block) -> io::Result<()> {
        let s = lock(&self.state);
        if pin.lost.load(Relaxed) { return Err(io::Error::other("the replay went on over the part being saved")); }
        let placed = s.placed();
        if number >= placed {
            // What had reached the drive before it failed can still be saved.
            if let Some(why) = &s.failed { return Err(io::Error::other(why.clone())); }
            let waiting = s.queue.get((number - placed) as usize).cloned();
            match waiting {
                Some(b) => { drop(s); into.0.copy_from_slice(&b.0); }
                None => { let n = (s.end % BLOCK as u64) as usize; into.0[..n].copy_from_slice(&s.open.0[..n]); }
            }
            return Ok(());
        }
        let place = number.checked_sub(s.first).and_then(|i| s.places.get(i as usize).copied()).ok_or_else(|| io::Error::other("a part of the replay is gone"))?;
        drop(s);
        lock(&self.store).read(place as u64 * BLOCK as u64, &mut into.0)?;
        if !self.memory { self.cipher(number).apply_keystream(&mut into.0); }
        // Given up while it was read: another block may be there already.
        if pin.lost.load(Relaxed) { return Err(io::Error::other("the replay went on over the part being saved")); }
        Ok(())
    }
}

/// A part of the ring, kept from being written over until it is read or dropped.
pub struct Snapshot { shared: Arc<Shared>, pin: Arc<Pin>, video: u16, at: u64, key: Key, end: u64, until: Ticks }
impl Snapshot {
    /// How long it is.
    pub fn length(&self) -> Ticks { self.until - self.key.pts }
    /// The first picture's time, on the packets' clock.
    pub fn start(&self) -> Ticks { self.key.pts }

    /// Gives every packet, in the order they were pushed: the picture's from its key picture, sound that is heard between
    /// the first picture and the last.
    pub fn read(self, sink: &mut dyn FnMut(Packet) -> io::Result<()>) -> io::Result<()> {
        let mut r = Reader { snapshot: &self, block: block(), number: u64::MAX, at: self.at };
        let broken = || io::Error::new(io::ErrorKind::InvalidData, "the replay's data is damaged");
        while r.at < self.end {
            let place = r.at;
            let mut head = [0u8; HEAD];
            r.fill(&mut head)?;
            let word = |i: usize| u16::from_le_bytes([head[i], head[i + 1]]);
            let long = |i: usize| i64::from_le_bytes(head[i..i + 8].try_into().expect("8 bytes"));
            let four = |i: usize| u32::from_le_bytes(head[i..i + 4].try_into().expect("4 bytes"));
            let size = four(0) as u64;
            if word(6) != MARK || size > self.end - r.at { return Err(broken()); }
            let (track, key, dts, pts, duration) = (word(4) >> 1, word(4) & 1 == 1, long(8), long(16), four(24) as Ticks);
            let wanted = if track == self.video { place >= self.key.at } else { pts + duration > self.key.pts && pts < self.until };
            if !wanted { r.at += size; continue; }
            let mut data: Arc<[u8]> = std::iter::repeat_n(0, size as usize).collect();
            r.fill(Arc::get_mut(&mut data).expect("just made"))?;
            sink(Packet { track, pts, dts, duration, key, data })?;
        }
        Ok(())
    }
}
impl Drop for Snapshot {
    fn drop(&mut self) {
        let mut s = lock(&self.shared.state);
        s.pins.retain(|p| !Arc::ptr_eq(p, &self.pin));
        s.release();
        drop(s);
        self.shared.work.notify_one();
    }
}
struct Reader<'a> { snapshot: &'a Snapshot, block: Box<Block>, number: u64, at: u64 }
impl Reader<'_> {
    fn fill(&mut self, mut out: &mut [u8]) -> io::Result<()> {
        while !out.is_empty() {
            let (number, from) = (self.at / BLOCK as u64, (self.at % BLOCK as u64) as usize);
            if number != self.number {
                let s = self.snapshot;
                s.pin.block.store(number, Relaxed);
                // What was read may be written over now: the drive's thread may be waiting for just that.
                if !s.shared.memory { s.shared.work.notify_one(); }
                s.shared.fetch(number, &s.pin, &mut self.block)?;
                self.number = number;
            }
            let n = out.len().min(BLOCK - from);
            let (part, rest) = std::mem::take(&mut out).split_at_mut(n);
            part.copy_from_slice(&self.block.0[from..from + n]);
            out = rest;
            self.at += n as u64;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::Codec;
    use std::sync::atomic::AtomicUsize;

    fn tracks() -> Vec<TrackInfo> {
        let v = TrackInfo { codec: Codec::H264, name: String::new(), kind: TrackKind::Video { width: 1, height: 1, fps: (60, 1), hdr: false }, bitrate: 0, config: vec![] };
        let a = TrackInfo { codec: Codec::Aac, name: String::new(), kind: TrackKind::Audio { rate: 48000, channels: 2 }, bitrate: 0, config: vec![] };
        vec![v, a]
    }
    /// The picture of a second is `kb` in all; every byte tells which packet it is.
    fn feed(r: &Ring, frames: std::ops::Range<i64>, kb: usize) {
        for i in frames {
            let size = if i % 60 == 0 { kb * 1024 / 4 } else { kb * 1024 * 3 / 4 / 59 };
            let at = i * SECOND / 60;
            // The sound's encoder is 100 ms ahead of the picture's.
            r.push(&Packet { track: 1, pts: at + SECOND / 10, dts: at + SECOND / 10, duration: SECOND / 60, key: true, data: vec![(i % 251) as u8; 300 + (i % 7) as usize].into() });
            r.push(&Packet { track: 0, pts: at, dts: at - 1000, duration: SECOND / 60, key: i % 60 == 0, data: vec![(i % 249) as u8; size].into() });
        }
    }
    fn check(got: &[Packet], first: i64, frames: std::ops::Range<i64>) { check_late(got, first, frames, 0) }
    fn check_late(got: &[Packet], first: i64, frames: std::ops::Range<i64>, late: Ticks) {
        let video: Vec<_> = got.iter().filter(|p| p.track == 0).collect();
        assert!(video[0].key);
        assert_eq!((video[0].pts, video.len() as i64), (first * SECOND / 60, frames.end - first));
        for (n, p) in video.iter().enumerate() {
            let i = first + n as i64;
            assert_eq!((p.pts, p.dts, p.key), (i * SECOND / 60, i * SECOND / 60 - 1000, i % 60 == 0));
            assert!(p.data.iter().all(|&b| b == (i % 249) as u8), "frame {i}");
        }
        let sound: Vec<_> = got.iter().filter(|p| p.track == 1).collect();
        assert!(sound.iter().all(|p| p.pts + p.duration > video[0].pts && p.pts < frames.end * SECOND / 60));
        assert!(sound.windows(2).all(|w| w[1].pts - w[0].pts <= SECOND / 60 + 1), "no hole");
        if first >= 60 { assert!(sound[0].pts <= video[0].pts + late, "the sound from the first picture on, though it was encoded before it"); }
    }
    fn take(r: &Ring, seconds: i64) -> Vec<Packet> {
        let mut v = vec![];
        r.save(seconds * SECOND, &mut |p| { v.push(p); Ok(()) }).unwrap();
        v
    }

    #[test]
    fn keeps_the_last_seconds() {
        let path = std::env::temp_dir().join(format!("kairos-ring-{}", std::process::id()));
        for store in [Box::new(MemStore::new(24 << 20)) as Box<dyn RingStore + Send>, Box::new(FileStore::new(&path, 24 << 20).unwrap())] {
            let r = Ring::new(store, 10 * SECOND, tracks()).unwrap();
            assert!(r.snapshot(SECOND).is_none() && r.seconds() == 0.0);
            feed(&r, 0..200, 1500);
            check(&take(&r, 10), 0, 0..200);
            check(&take(&r, 1), 120, 0..200);
            feed(&r, 200..3000, 1500);
            assert_eq!(r.seconds(), 10.0);
            check(&take(&r, 10), 2400, 0..3000);
            check(&take(&r, 3), 2820, 0..3000);
            check(&take(&r, 600), 2400, 0..3000);
            // Starts empty; what was asked for before still comes whole.
            let before = r.snapshot(5 * SECOND).unwrap();
            assert!((before.length() - 5 * SECOND).abs() < 10);
            r.clear();
            assert!(r.snapshot(SECOND).is_none());
            feed(&r, 3000..3100, 1500);
            let mut v = vec![];
            before.read(&mut |p| { v.push(p); Ok(()) }).unwrap();
            check(&v, 2700, 0..3000);
            check_late(&take(&r, 60), 3000, 0..3100, SECOND / 8);
            r.set_span(2 * SECOND);
            feed(&r, 3100..3600, 1500);
            assert_eq!(r.seconds(), 2.0);
            assert!(r.failed().is_none());
        }
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_small_ring_drops_the_oldest() {
        // 60 s asked, room for about 5 at 1.5 MB a second.
        let r = Ring::new(Box::new(MemStore::new(8 << 20)), 60 * SECOND, tracks()).unwrap();
        for n in 0..40 {
            feed(&r, n * 60 + 7..(n + 1) * 60 + 7, 1500);
            let v = take(&r, 60);
            let first = v.iter().find(|p| p.track == 0).unwrap().pts * 60 / SECOND;
            if n > 6 { assert!(r.seconds() > 3.9 && r.seconds() < 6.0, "{}", r.seconds()); }
            // (Its very oldest second may miss the sound encoded ahead of it: that is gone already.)
            check_late(&v, (first + 59) / 60 * 60, 0..(n + 1) * 60 + 7, SECOND / 8);
        }
        // Key pictures too far apart for it: empty until the next one, never broken.
        for i in 0..2000 {
            r.push(&Packet { track: 0, pts: (3000 + i) * SECOND / 60, dts: 0, duration: 1, key: i == 0, data: vec![1; 30_000].into() });
            if i % 50 == 0 { let _ = r.save(SECOND, &mut |_| Ok(())); }
        }
        assert!(r.snapshot(SECOND).is_none());
        r.push(&Packet { track: 0, pts: 0, dts: 0, duration: 1, key: true, data: vec![1; 5 << 20].into() });
        feed(&r, 6000..6100, 1500);
        check_late(&take(&r, 1), 6000, 0..6100, SECOND / 8);
    }

    /// A drive that takes its time, or stops at some block; it checks nothing readable ever reaches it.
    struct Slow { inner: MemStore, ms: u64, until: usize, writes: Arc<AtomicUsize> }
    impl RingStore for Slow {
        fn write(&mut self, at: u64, b: &[u8]) -> io::Result<()> {
            assert_eq!((at % BLOCK as u64, b.len(), b.as_ptr() as usize % 4096), (0, BLOCK, 0));
            let n = self.writes.fetch_add(1, SeqCst);
            std::thread::sleep(Duration::from_millis(self.ms));
            if n >= self.until { return Err(io::Error::other("gone")); }
            let mut seen = [0usize; 256];
            b.iter().for_each(|&x| seen[x as usize] += 1);
            assert!(seen.iter().all(|&n| n < 6000), "it looks random");
            self.inner.write(at, b)
        }
        fn read(&mut self, at: u64, b: &mut [u8]) -> io::Result<()> { assert_eq!((b.len(), b.as_ptr() as usize % 4096), (BLOCK, 0)); self.inner.read(at, b) }
        fn capacity(&self) -> u64 { self.inner.capacity() }
    }
    fn slow(mb: u64, ms: u64, until: usize) -> (Box<Slow>, Arc<AtomicUsize>) {
        let writes = Arc::new(AtomicUsize::new(0));
        (Box::new(Slow { inner: MemStore::new(mb << 20), ms, until, writes: writes.clone() }), writes)
    }

    #[test]
    fn saves_while_it_goes_on() {
        let (store, _) = slow(8, 2, usize::MAX);
        let r = Arc::new(Ring::new(store, 5 * SECOND, tracks()).unwrap());
        feed(&r, 0..600, 1200);
        std::thread::scope(|scope| {
            for n in 0..6 {
                let begun = r.snapshot(3 * SECOND).unwrap();
                let (first, end) = (begun.start() * 60 / SECOND, 600 + n * 120);
                scope.spawn(move || {
                    let mut v = vec![];
                    begun.read(&mut |p| { if v.len() % 40 == 0 { std::thread::sleep(Duration::from_millis(1)); } v.push(p); Ok(()) }).unwrap();
                    check(&v, first, 0..end);
                });
                feed(&r, end..end + 120, 1200);
            }
        });
        assert!(r.failed().is_none());
        assert!(lock(&r.shared.state).pins.is_empty());
    }

    #[test]
    fn a_save_that_stands_still_is_given_up() {
        for memory in [true, false] {
            let store: Box<dyn RingStore + Send> = if memory { Box::new(MemStore::new(6 << 20)) } else { slow(6, 0, usize::MAX).0 };
            let r = Ring::new(store, 60 * SECOND, tracks()).unwrap();
            feed(&r, 0..180, 1500);
            let stuck = r.snapshot(60 * SECOND).unwrap();
            for n in 1..60 { feed(&r, n * 180..(n + 1) * 180, 1500); std::thread::sleep(Duration::from_millis(if memory { 0 } else { 80 })); }
            assert!(stuck.read(&mut |_| Ok(())).is_err());
            assert!(r.failed().is_none(), "{:?}", r.failed());
            let end = 60 * 180;
            for _ in 0..200 { if lock(&r.shared.state).queue.is_empty() { break; } std::thread::sleep(Duration::from_millis(10)); }
            check(&take(&r, 1), end - 60, 0..end);
        }
    }

    #[test]
    fn a_drive_that_fails_says_so() {
        let (store, writes) = slow(8, 0, 3);
        let r = Ring::new(store, 60 * SECOND, tracks()).unwrap();
        feed(&r, 0..300, 1500);
        for _ in 0..600 { if r.failed().is_some() { break; } std::thread::sleep(Duration::from_millis(10)); }
        assert!(r.failed().unwrap().contains("gone"));
        assert_eq!(writes.load(SeqCst), 3 + 1 + AGAIN.len());
        let mut n = 0;
        assert!(r.save(60 * SECOND, &mut |_| { n += 1; Ok(()) }).is_err());
        assert!(n > 100, "the three blocks that had arrived");
        r.push(&Packet { track: 0, pts: 0, dts: 0, duration: 1, key: true, data: vec![1].into() });
        assert!(Ring::new(Box::new(MemStore::new(3 << 20)), SECOND, tracks()).is_err());
    }
}
