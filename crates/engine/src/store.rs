//! The replay's file on a drive: whole megabytes straight to the disk, past Windows's cache (which would fill the game's
//! memory with them), gone with the process whatever ends it.
use kairos_core::ring::RingStore;
use kairos_win::wide;
use std::io;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::{OVERLAPPED, OVERLAPPED_0, OVERLAPPED_0_0};
use windows::core::PCWSTR;

pub struct WinStore { file: HANDLE, capacity: u64, folder: Option<PathBuf> }
unsafe impl Send for WinStore {}

fn io(e: windows::core::Error) -> io::Error { io::Error::from_raw_os_error(if e.code().0 as u32 >> 16 == 0x8007 { e.code().0 & 0xFFFF } else { e.code().0 }) }

impl WinStore {
    /// Takes all its room at once. `own_folder`: the folder is Kairos's and goes when it is empty.
    pub fn new(path: &Path, capacity: u64, own_folder: bool) -> io::Result<WinStore> {
        let folder = path.parent().unwrap_or(Path::new("."));
        if !folder.is_dir() {
            std::fs::create_dir_all(folder)?;
            if own_folder { unsafe { let _ = SetFileAttributesW(PCWSTR(wide(folder).as_ptr()), FILE_ATTRIBUTE_HIDDEN); } }
        }
        unsafe {
            let file = CreateFileW(PCWSTR(wide(path).as_ptr()), (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_READ | FILE_SHARE_DELETE, None, CREATE_ALWAYS,
                FILE_FLAG_NO_BUFFERING | FILE_FLAG_DELETE_ON_CLOSE | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED, None).map_err(io)?;
            let s = WinStore { file, capacity, folder: own_folder.then(|| folder.to_path_buf()) };
            let size = FILE_END_OF_FILE_INFO { EndOfFile: capacity as i64 };
            SetFileInformationByHandle(file, FileEndOfFileInfo, &size as *const _ as _, size_of_val(&size) as u32).map_err(io)?;
            Ok(s)
        }
    }
    fn at(at: u64) -> OVERLAPPED { OVERLAPPED { Anonymous: OVERLAPPED_0 { Anonymous: OVERLAPPED_0_0 { Offset: at as u32, OffsetHigh: (at >> 32) as u32 } }, ..Default::default() } }
}
impl RingStore for WinStore {
    fn write(&mut self, at: u64, block: &[u8]) -> io::Result<()> {
        let (mut n, mut o) = (0, Self::at(at));
        unsafe { WriteFile(self.file, Some(block), Some(&mut n), Some(&mut o)).map_err(io)?; }
        if n as usize == block.len() { Ok(()) } else { Err(io::ErrorKind::WriteZero.into()) }
    }
    fn read(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
        let (want, mut n, mut o) = (buf.len(), 0, Self::at(at));
        unsafe { ReadFile(self.file, Some(buf), Some(&mut n), Some(&mut o)).map_err(io)?; }
        if n as usize == want { Ok(()) } else { Err(io::ErrorKind::UnexpectedEof.into()) }
    }
    fn capacity(&self) -> u64 { self.capacity }
}
impl Drop for WinStore {
    fn drop(&mut self) {
        unsafe { let _ = CloseHandle(self.file); }
        if let Some(f) = &self.folder { let _ = std::fs::remove_dir(f); }
    }
}

/// "D:" of a path, or None (a network folder).
pub fn drive_of(p: &Path) -> Option<String> {
    let s = p.to_str()?;
    (s.as_bytes().get(1) == Some(&b':')).then(|| s[..2].to_uppercase())
}
fn fixed(drive: &str) -> bool { const FIXED: u32 = 3; unsafe { GetDriveTypeW(PCWSTR(wide(format!("{drive}\\")).as_ptr())) == FIXED } }

/// Where the replay's file goes, the best place first: the chosen drive, the clips' own, Kairos's folder.
pub fn places(chosen: Option<&str>, clips: &Path) -> Vec<(PathBuf, bool)> {
    let own = kairos_core::paths::local().join("replay");
    let mut v = vec![];
    if !kairos_core::paths::own_data() {
        let home = drive_of(&own);
        for d in [chosen.map(|d| d.trim_end_matches('\\').to_uppercase()), drive_of(clips)].into_iter().flatten() {
            if Some(&d) == home.as_ref() { break; }
            if fixed(&d) { v.push((PathBuf::from(format!("{d}\\.kairos-rust")), true)); }
        }
    }
    v.push((own, true));
    v
}
/// Removes replay files a power cut left (Windows deletes them with the process that made them, however it ends). One in use stays.
pub fn sweep(chosen: Option<&str>, clips: &Path) {
    for (folder, own) in places(chosen, clips) { sweep_in(&folder, own); }
}
fn sweep_in(folder: &Path, own: bool) {
    let mut gone = 0;
    for f in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        // "replay-1234.ring" and its like only.
        let ours = f.file_name().to_str().and_then(|n| n.strip_suffix(".ring")?.rsplit_once('-')).is_some_and(|(_, pid)| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()));
        if ours && kairos_core::library::unused(&f.path()) && std::fs::remove_file(f.path()).is_ok() { gone += 1; }
    }
    if gone > 0 { kairos_core::info!("replay: {gone} left files removed in {}", folder.display()); if own { let _ = std::fs::remove_dir(folder); } }
}
/// Opens the file at the first place with room for `bytes` (less, down to 256 MB, where the drive has less) and a
/// gigabyte beside it.
pub fn open(name: &str, chosen: Option<&str>, clips: &Path, bytes: u64) -> Option<WinStore> {
    const LEAST: u64 = 256 << 20;
    for (folder, own) in places(chosen, clips) {
        let room = crate::perf::free_bytes(&folder).unwrap_or(0).saturating_sub(1 << 30);
        let least = bytes.min(LEAST);
        let bytes = bytes.min(room) >> 20 << 20;
        if bytes < least { kairos_core::warn!("replay: no room in {}", folder.display()); continue; }
        match WinStore::new(&folder.join(format!("{name}-{}.ring", std::process::id())), bytes, own) {
            Ok(s) => { kairos_core::info!("replay: {} MB in {}", bytes >> 20, folder.display()); return Some(s); }
            Err(e) => kairos_core::warn!("replay: {} cannot be used: {e}", folder.display()),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use kairos_core::ring::BLOCK;
    #[repr(align(4096))]
    struct Page([u8; BLOCK]);
    #[test]
    fn blocks_come_back_and_the_file_goes() {
        let dir = std::env::temp_dir().join(format!("kairos-store-{}", std::process::id()));
        let path = dir.join("replay-1.ring");
        let mut s = WinStore::new(&path, 4 * BLOCK as u64, true).unwrap();
        let mut b: Box<Page> = unsafe { Box::new_zeroed().assume_init() };
        b.0.fill(7);
        s.write(3 * BLOCK as u64, &b.0).unwrap();
        b.0.fill(9);
        s.write(0, &b.0).unwrap();
        s.read(3 * BLOCK as u64, &mut b.0).unwrap();
        assert!(b.0.iter().all(|&x| x == 7));
        assert!(path.exists());
        for n in ["replay-12.ring", "mine.ring", "x-1.mp4"] { std::fs::write(dir.join(n), "x").unwrap(); }
        std::fs::rename(dir.join("x-1.mp4"), dir.join("notes.txt")).unwrap();
        sweep_in(&dir, true);
        assert!(path.exists() && !dir.join("replay-12.ring").exists() && dir.join("mine.ring").exists() && dir.join("notes.txt").exists());
        for n in ["mine.ring", "notes.txt"] { std::fs::remove_file(dir.join(n)).unwrap(); }
        drop(s);
        assert!(!path.exists() && !dir.exists());
    }
}
