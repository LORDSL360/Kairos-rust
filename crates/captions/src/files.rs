//! What auto captions download once, after the user agreed: the engine and the models. Checked by size and SHA-256, removable, and carried on
//! from where a download stopped.
use kairos_core::{captions, paths, warn};
use kairos_win::http::{self, Cancel, Download};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// CrispASR 0.8.55 with Vulkan: it runs both models.
    Engine,
    /// Whisper large-v3-turbo: every language, and which one is spoken.
    Whisper,
    /// Cohere Transcribe Arabic: Arabic as it is spoken, dialects too.
    Arabic,
}
struct Source { file: &'static str, bytes: u64, sha256: &'static str, url: &'static str }
const ENGINE: Source = Source {
    file: "kairos-captions-runtime-crispasr-0.8.55.zip",
    bytes: 22_179_341,
    sha256: "bffb983c2547196c13cb273c9071786d73a55c5d2192af939799aebd3353f91f",
    url: "https://github.com/BasilForge/Kairos/releases/download/captions-runtime-crispasr-0.8.55/kairos-captions-runtime-crispasr-0.8.55.zip",
};
/// The same files in CrispASR's own release, should the first place not have them any more.
const ENGINE_AGAIN: (&str, &str) = ("https://github.com/CrispStrobe/CrispASR/releases/download/v0.8.55/crispasr-windows-x86_64-vulkan.zip",
    "17c49ce37de0eedb8aa5077564fd29ec5f789c440057c3126cbe09bf7dd88c33");
const WHISPER: Source = Source {
    file: "ggml-large-v3-turbo-q5_0.bin",
    bytes: 574_041_195,
    sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin",
};
const ARABIC: Source = Source {
    file: "cohere-transcribe-arabic-q8_0.gguf",
    bytes: 2_423_806_208,
    sha256: "06c8d0acc4350b325dc9677760601c7ac16281fc3c31b09960513b3bb99a2552",
    url: "https://huggingface.co/cstr/cohere-transcribe-arabic-07-2026-GGUF/resolve/dfd6d279cd26c4a8862e5af601976e5c552e709e/cohere-transcribe-arabic-q8_0.gguf",
};
/// The libraries that are loaded, and the notices that go with them.
const LIBRARIES: [&str; 5] = ["ggml-base.dll", "ggml-cpu.dll", "ggml-vulkan.dll", "ggml.dll", "crispasr.dll"];
const NOTICES: [&str; 2] = ["LICENSE", "THIRD_PARTY_NOTICES.txt"];
/// A part of a download nobody went on with for this long goes.
const PART_KEPT: Duration = Duration::from_secs(14 * 24 * 3600);

fn root() -> PathBuf { paths::local().join("captions") }
pub fn engine_folder() -> PathBuf { root().join("runtime") }
fn models() -> PathBuf { root().join("model") }
fn whole(path: &Path, bytes: u64) -> bool { std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == bytes) }

impl Part {
    fn source(self) -> &'static Source { match self { Part::Engine => &ENGINE, Part::Whisper => &WHISPER, Part::Arabic => &ARABIC } }
    /// What downloading it fetches.
    pub fn bytes(self) -> u64 { self.source().bytes }
    /// Where its file is or goes: a model the original Kairos on this PC has already is used where it lies.
    pub fn path(self) -> PathBuf {
        let s = self.source();
        if self == Part::Engine { return engine_folder(); }
        let own = models().join(s.file);
        if !paths::own_data() && !whole(&own, s.bytes) && let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let there = PathBuf::from(local).join("Kairos").join("captions").join("model").join(s.file);
            if whole(&there, s.bytes) { return there; }
        }
        own
    }
    pub fn present(self) -> bool {
        if self == Part::Engine { LIBRARIES.iter().all(|f| engine_folder().join(f).is_file()) } else { whole(&self.path(), self.bytes()) }
    }
    /// Bytes on the disk that removing it frees, an unfinished download's too.
    pub fn on_disk(self) -> u64 {
        let size = |p: PathBuf| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        let part = size(self.part());
        part + if self == Part::Engine { std::fs::read_dir(engine_folder()).map(|d| d.flatten().map(|f| size(f.path())).sum()).unwrap_or(0) } else { size(models().join(self.source().file)) }
    }
    /// Its download, until it is whole.
    fn to(self) -> PathBuf { if self == Part::Engine { root().join(ENGINE.file) } else { models().join(self.source().file) } }
    fn part(self) -> PathBuf { let mut p = self.to().into_os_string(); p.push(".part"); p.into() }

    pub fn remove(self) -> io::Result<()> {
        self.clear_part();
        let gone = |r: io::Result<()>| match r { Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()), r => r };
        if self == Part::Engine { gone(std::fs::remove_dir_all(engine_folder()))?; }
        gone(std::fs::remove_file(self.to()))
    }
    fn clear_part(self) {
        let mut tag = self.part().into_os_string();
        tag.push(".tag");
        for p in [self.part(), tag.into()] { let _ = std::fs::remove_file(p); }
    }

    fn fetch(self, cancel: &Cancel, progress: &mut dyn FnMut(u64)) -> http::Result<()> {
        let s = self.source();
        let download = |url: &str, sha256: &str, size: Option<u64>, progress: &mut dyn FnMut(u64)| {
            let mut d = Download::new(url, &self.to());
            (d.size, d.sha256, d.most, d.cancel) = (size, Some(sha256.into()), s.bytes.max(200 << 20), cancel.clone());
            d.run(|here, _| progress(here.min(s.bytes)))
        };
        match download(s.url, s.sha256, Some(s.bytes), progress) {
            Err(http::Error::Status(_)) if self == Part::Engine => {
                self.clear_part();
                download(ENGINE_AGAIN.0, ENGINE_AGAIN.1, None, progress)?;
            }
            r => r?,
        }
        if self == Part::Engine {
            let done = unpack(&self.to(), &engine_folder());
            let _ = std::fs::remove_file(self.to());
            done?;
        }
        Ok(())
    }
}

/// What a run in this language (`captions::AUTO`, or one of `captions::LANGUAGES`) still needs, in the order it is fetched. `ui`: Kairos's
/// own language, which "detected" expects to hear.
pub fn missing(language: &str, ui: &str) -> Vec<Part> {
    let all = [Part::Engine, Part::Whisper, Part::Arabic];
    all.into_iter().filter(|p| (*p != Part::Arabic || captions::needs_arabic(language, ui)) && !p.present()).collect()
}
/// Fetches these, only after the user agreed to it. Blocks; `progress` is 0..1 over all of them. What was fetched of a download that
/// stopped or was cancelled stays, and the next one goes on from it.
pub fn download(parts: &[Part], cancel: &Cancel, mut progress: impl FnMut(f64)) -> http::Result<()> {
    let total = parts.iter().map(|p| p.bytes()).sum::<u64>().max(1) as f64;
    let (mut done, mut shown) = (0, -1.0);
    for p in parts {
        if !p.present() {
            p.fetch(cancel, &mut |here| {
                let now = (done + here) as f64 / total;
                // A thousandth at a time: a model comes in half a million pieces.
                if now - shown >= 0.001 || now < shown { shown = now; progress(now); }
            })?;
        }
        done += p.bytes();
    }
    progress(1.0);
    Ok(())
}
/// Clears unfinished downloads nobody went on with for two weeks. Cheap; once as the window opens.
pub fn clean_up() {
    for p in [Part::Engine, Part::Whisper, Part::Arabic] {
        let old = std::fs::metadata(p.part()).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|t| t > PART_KEPT));
        if old { p.clear_part(); }
    }
}

/// Puts the engine's files out of its zip into `folder`, wherever they are in it, in place of what was there.
fn unpack(zip: &Path, folder: &Path) -> io::Result<()> {
    let new = folder.with_extension("new");
    let _ = std::fs::remove_dir_all(&new);
    std::fs::create_dir_all(&new)?;
    let done = (|| {
        let mut f = std::fs::File::open(zip)?;
        let entries = entries(&mut f)?;
        for name in LIBRARIES.iter().chain(&NOTICES) {
            let Some(e) = entries.iter().find(|e| e.name.rsplit(['/', '\\']).next().is_some_and(|n| n.eq_ignore_ascii_case(name))) else {
                if NOTICES.contains(name) { continue; }
                return Err(bad("a library is missing in the captions engine"));
            };
            std::fs::File::create(new.join(name))?.write_all(&extract(&mut f, e)?)?;
        }
        let _ = std::fs::remove_dir_all(folder);
        // An antivirus may still read what was just written.
        let mut tries = 0;
        loop {
            match std::fs::rename(&new, folder) {
                Err(e) if tries < 20 => { if tries == 0 { warn!("captions: the engine's folder is held ({e})"); } tries += 1; std::thread::sleep(Duration::from_millis(100)); }
                r => return r,
            }
        }
    })();
    if done.is_err() { let _ = std::fs::remove_dir_all(&new); }
    done
}
fn bad(what: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, what) }
struct Entry { name: String, method: u16, crc: u32, packed: u64, size: u64, at: u64 }
fn n16(b: &[u8], i: usize) -> u16 { b.get(i..i + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]])) }
fn n32(b: &[u8], i: usize) -> u32 { b.get(i..i + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])) }

/// A zip's list of files (a plain one: no zip64, no encryption).
fn entries(f: &mut (impl Read + Seek)) -> io::Result<Vec<Entry>> {
    let length = f.seek(SeekFrom::End(0))?;
    let tail = length.min(66_000);
    f.seek(SeekFrom::Start(length - tail))?;
    let mut b = vec![0; tail as usize];
    f.read_exact(&mut b)?;
    let end = b.windows(4).rposition(|w| w == b"PK\x05\x06").ok_or_else(|| bad("not a zip"))?;
    let (count, size, at) = (n16(&b, end + 10), n32(&b, end + 12) as u64, n32(&b, end + 16) as u64);
    if at + size > length || size > 1 << 20 { return Err(bad("a damaged zip")); }
    f.seek(SeekFrom::Start(at))?;
    let mut b = vec![0; size as usize];
    f.read_exact(&mut b)?;
    let (mut out, mut i) = (vec![], 0);
    for _ in 0..count {
        if b.get(i..i + 4) != Some(b"PK\x01\x02") { return Err(bad("a damaged zip")); }
        let (name, extra, note) = (n16(&b, i + 28) as usize, n16(&b, i + 30) as usize, n16(&b, i + 32) as usize);
        let text = b.get(i + 46..i + 46 + name).ok_or_else(|| bad("a damaged zip"))?;
        out.push(Entry { name: String::from_utf8_lossy(text).into(), method: n16(&b, i + 10), crc: n32(&b, i + 16), packed: n32(&b, i + 20) as u64, size: n32(&b, i + 24) as u64, at: n32(&b, i + 42) as u64 });
        i += 46 + name + extra + note;
    }
    Ok(out)
}
fn extract(f: &mut (impl Read + Seek), e: &Entry) -> io::Result<Vec<u8>> {
    if e.size > 400 << 20 || e.packed > 400 << 20 { return Err(bad("a file too big in the captions engine")); }
    f.seek(SeekFrom::Start(e.at))?;
    let mut head = [0; 30];
    f.read_exact(&mut head)?;
    if &head[..4] != b"PK\x03\x04" { return Err(bad("a damaged zip")); }
    f.seek(SeekFrom::Current(n16(&head, 26) as i64 + n16(&head, 28) as i64))?;
    let mut packed = vec![];
    f.take(e.packed).read_to_end(&mut packed)?;
    let out = match e.method {
        0 => packed,
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(&packed, e.size as usize).map_err(|_| bad("a damaged zip"))?,
        _ => return Err(bad("a zip packed in a way not known here")),
    };
    if out.len() as u64 != e.size || crc(&out) != e.crc { return Err(bad("a damaged zip")); }
    Ok(out)
}
fn crc(b: &[u8]) -> u32 {
    let table: Vec<u32> = (0..256u32).map(|i| (0..8).fold(i, |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 })).collect();
    !b.iter().fold(!0u32, |c, v| table[((c ^ *v as u32) & 255) as usize] ^ c >> 8)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn zip(files: &[(&str, Vec<u8>, bool)]) -> Vec<u8> {
        let (mut b, mut list) = (vec![], vec![]);
        for (name, data, pack) in files {
            let body = if *pack { miniz_oxide::deflate::compress_to_vec(data, 6) } else { data.clone() };
            let at = b.len() as u32;
            let method = if *pack { 8u16 } else { 0 };
            let mut common = vec![];
            common.extend([20, 0, 0, 0]);
            common.extend(method.to_le_bytes());
            common.extend([0; 4]);
            for n in [crc(data), body.len() as u32, data.len() as u32] { common.extend(n.to_le_bytes()); }
            common.extend((name.len() as u16).to_le_bytes());
            common.extend([0; 2]);
            b.extend(b"PK\x03\x04"); b.extend(&common); b.extend(name.as_bytes()); b.extend(body);
            list.extend(b"PK\x01\x02\x14\x00"); list.extend(&common); list.extend([0; 10]); list.extend(at.to_le_bytes()); list.extend(name.as_bytes());
        }
        let at = b.len() as u32;
        b.extend(&list); b.extend(b"PK\x05\x06\0\0\0\0"); b.extend((files.len() as u16).to_le_bytes()); b.extend((files.len() as u16).to_le_bytes());
        b.extend((list.len() as u32).to_le_bytes()); b.extend(at.to_le_bytes()); b.extend([0, 0]);
        b
    }
    #[test]
    fn the_engine_comes_out_of_its_zip_whole_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("kairos-captions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("runtime")).unwrap();
        std::fs::write(dir.join("runtime/old.dll"), b"old").unwrap();
        let body = |n: usize| -> Vec<u8> { (0..50_000).map(|i| ((i * n) >> 5) as u8).collect() };
        let mut files: Vec<(&str, Vec<u8>, bool)> = LIBRARIES.iter().enumerate().map(|(i, f)| (*f, body(i + 1), i != 1)).collect();
        files.push(("build/bin/LICENSE", b"MIT".to_vec(), true));
        files.push(("../../evil.dll", b"x".to_vec(), true));
        let good = zip(&files);
        let path = dir.join("e.zip");
        // Damaged anywhere: refused, and what was there stays.
        for at in [40, 700, good.len() - 30] {
            let mut b = good.clone();
            for x in &mut b[at..at + 8] { *x ^= 0x5a; }
            std::fs::write(&path, b).unwrap();
            assert!(unpack(&path, &dir.join("runtime")).is_err(), "{at}");
        }
        for cut in [0, 3, 21, good.len() / 2] { std::fs::write(&path, &good[..cut]).unwrap(); assert!(unpack(&path, &dir.join("runtime")).is_err()); }
        assert!(dir.join("runtime/old.dll").exists() && !dir.join("runtime.new").exists());
        std::fs::write(&path, &good).unwrap();
        unpack(&path, &dir.join("runtime")).unwrap();
        assert_eq!(std::fs::read(dir.join("runtime/crispasr.dll")).unwrap(), body(5));
        assert_eq!(std::fs::read_dir(dir.join("runtime")).unwrap().count(), 6);
        assert_eq!(crc(b"123456789"), 0xCBF4_3926);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn each_language_needs_its_models() {
        let need = |l, ui| missing(l, ui);
        assert_eq!(need("en", "ar"), [Part::Engine, Part::Whisper]);
        assert_eq!(need("auto", "ar"), [Part::Engine, Part::Whisper, Part::Arabic]);
        for s in [&ENGINE, &WHISPER, &ARABIC] { assert!(s.sha256.len() == 64 && s.url.starts_with("https://") && s.url.ends_with(s.file) && !s.url.contains("/main/")); }
        // A file of the wrong size is not the model; removing takes it and an unfinished download.
        let p = Part::Whisper.path();
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"half").unwrap();
        std::fs::write(Part::Whisper.part(), b"part").unwrap();
        clean_up();
        assert!(!Part::Whisper.present() && Part::Whisper.on_disk() == 8);
        Part::Whisper.remove().unwrap();
        assert!(Part::Whisper.on_disk() == 0 && Part::Whisper.remove().is_ok() && Part::Engine.remove().is_ok());
    }
}
