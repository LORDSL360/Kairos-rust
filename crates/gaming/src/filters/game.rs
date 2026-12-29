//! A game's program as the filters need it, and whether they may go in at all.
use crate::util::{file_name, file_stem};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// How a game draws: Direct3D 10 to 12 (through DXGI), Direct3D 9, OpenGL, or Vulkan alone (no filters for it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api { Dxgi, D3d9, OpenGl, Vulkan }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Program { pub is64: bool, pub api: Api }

/// In the order games that carry several start with.
const NAMES: [(&str, Api); 7] = [("d3d12.dll", Api::Dxgi), ("d3d11.dll", Api::Dxgi), ("dxgi.dll", Api::Dxgi), ("d3d10", Api::Dxgi),
    ("d3d9.dll", Api::D3d9), ("opengl32.dll", Api::OpenGl), ("vulkan-1.dll", Api::Vulkan)];

fn u16_at(b: &[u8], at: usize) -> Option<usize> { Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize) }
fn u32_at(b: &[u8], at: usize) -> Option<u32> { Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?)) }
fn read_at(f: &mut File, at: u64, n: usize) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(at)).ok()?;
    let mut b = vec![0; n];
    f.read_exact(&mut b).ok()?;
    Some(b)
}

impl Program {
    /// The name the filters' DLL takes beside the game, so the game loads it.
    pub fn proxy(self) -> &'static str { match self.api { Api::D3d9 => "d3d9.dll", Api::OpenGl => "opengl32.dll", _ => "dxgi.dll" } }

    /// Reads a program: x64 or x86 (None: anything else), then how it draws: the graphics DLLs it imports or delay-loads,
    /// else the names its bytes carry (Unreal loads its renderer by name), else DXGI, most games' way.
    pub fn read(exe: &Path) -> Option<Program> {
        let mut f = File::open(exe).ok()?;
        let (is64, pe, coff) = header(&mut f)?;
        let imported = imports(&mut f, pe, u16_at(&coff, 6)?, u16_at(&coff, 20)?).unwrap_or_default();
        let api = NAMES.iter().find(|n| imported.iter().any(|i| i.starts_with(n.0))).or_else(|| carried(&mut f)).map(|n| n.1)
            // A Source game's small hl2.exe carries no graphics name; bin\shaderapidx9.dll draws.
            .or_else(|| exe.parent()?.join(r"bin\shaderapidx9.dll").exists().then_some(Api::D3d9));
        Some(Program { is64, api: api.unwrap_or(Api::Dxgi) })
    }
    /// Only whether it is 64-bit (None: not a program for x64 or x86).
    pub fn bits(exe: &Path) -> Option<bool> { header(&mut File::open(exe).ok()?).map(|h| h.0) }
}

/// 64-bit or not, where the PE header is, and its first part.
fn header(f: &mut File) -> Option<(bool, u64, Vec<u8>)> {
    let head = read_at(f, 0, 0x40)?;
    if !head.starts_with(b"MZ") { return None; }
    let pe = u32_at(&head, 0x3C)? as u64;
    let coff = read_at(f, pe, 24)?;
    if !coff.starts_with(b"PE\0\0") { return None; }
    Some((match u16_at(&coff, 4)? { 0x8664 => true, 0x014C => false, _ => return None }, pe, coff))
}

/// The DLL names (lower case) in the import and delay-load tables.
fn imports(f: &mut File, pe: u64, sections: usize, size: usize) -> Option<Vec<String>> {
    let optional = read_at(f, pe + 24, size)?;
    let table = read_at(f, pe + 24 + size as u64, sections * 40)?;
    let directories = if u16_at(&optional, 0)? == 0x20B { 112 } else { 96 };
    let place = |rva: u32| table.chunks_exact(40).find_map(|s| {
        let (len, va, raw_len, raw) = (u32_at(s, 8)?, u32_at(s, 12)?, u32_at(s, 16)?, u32_at(s, 20)?);
        (rva >= va && rva - va < len.max(raw_len)).then(|| (rva - va) as u64 + raw as u64)
    });
    let mut names = vec![];
    // Directory 1: imports (20-byte entries, the name's address at 12); 13: delay-loads (32 bytes, at 4).
    for (index, entry, name_at) in [(1, 20, 12), (13, 32, 4)] {
        let Some(at) = u32_at(&optional, directories + index * 8).filter(|r| *r != 0).and_then(place) else { continue };
        for i in 0..512 {
            let Some(d) = read_at(f, at + i * entry as u64, entry).filter(|d| d.iter().any(|b| *b != 0)) else { break };
            let Some(name) = u32_at(&d, name_at).and_then(place) else { continue };
            let mut b = [0u8; 64];
            if f.seek(SeekFrom::Start(name)).is_err() { continue; }
            let n = f.read(&mut b).unwrap_or(0);
            let end = b[..n].iter().position(|c| *c == 0).unwrap_or(n);
            names.push(String::from_utf8_lossy(&b[..end]).to_ascii_lowercase());
        }
    }
    Some(names)
}

/// The first of the API names in the program's bytes, any case, read in pieces that overlap by a name's length.
fn carried(f: &mut File) -> Option<&'static (&'static str, Api)> {
    const OVERLAP: usize = 16;
    f.seek(SeekFrom::Start(0)).ok()?;
    let (mut b, mut kept, mut found) = (vec![0u8; (1 << 20) + OVERLAP], 0, [false; NAMES.len()]);
    loop {
        let n = f.read(&mut b[kept..]).unwrap_or(0);
        if n == 0 { break; }
        let len = kept + n;
        b[kept..len].make_ascii_lowercase();
        for at in (0..len).filter(|i| matches!(b[*i], b'd' | b'o' | b'v')) {
            for (i, (name, _)) in NAMES.iter().enumerate() { if b[at..len].starts_with(name.as_bytes()) { found[i] = true; } }
        }
        if found[0] { break; }
        kept = len.min(OVERLAP);
        b.copy_within(len - kept..len, 0);
    }
    found.iter().position(|f| *f).map(|i| &NAMES[i])
}

/// Whether a game may get filters: free, behind an anti-cheat (warned, the user decides), or a known online game (never).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard { Free, AntiCheat, Online }

/// Online games whose anti-cheat bans for changed graphics files, by program or install folder.
const ONLINE: &[&str] = &["r5apex", "r5apex_dx12", "apex legends", "valorant", "valorant-win64-shipping", "fortniteclient-win64-shipping", "fortnite", "cs2",
    "counter-strike global offensive", "csgo", "cod", "call of duty", "modernwarfare", "blackops6", "fallguys_client", "fallguys", "fall guys", "rainbowsix", "rainbowsix_be",
    "tom clancy's rainbow six siege", "rocketleague", "tslgame", "pubg", "overwatch", "league of legends", "leagueclient", "dota2", "dota 2 beta", "deadbydaylight-win64-shipping",
    "dead by daylight", "escapefromtarkov", "rustclient", "rust", "destiny2", "destiny 2", "warframe.x64", "warframe", "discovery", "the finals", "marvel-win64-shipping",
    "marvelrivals", "marvel rivals", "thedivision2", "gta5", "gta5_enhanced", "grand theft auto v", "grand theft auto v enhanced", "naraka", "naraka bladepoint", "xdefiant",
    "bf2042", "battlefield 2042", "bf6", "battlefield 6", "huntgame", "hunt showdown", "hunt showdown 1896", "squadgame", "arenabreakoutinfinite",
    "deltaforceclient-win64-shipping", "delta force", "fragpunk"];

/// A known online game, by names alone (no look in its folders). `folder`: its install folder, else the program's own.
pub fn is_online(exe: &Path, folder: Option<&Path>) -> bool {
    let folder = folder.or(exe.parent()).map(file_name).unwrap_or_default();
    [file_stem(exe), folder].iter().any(|n| ONLINE.contains(&n.to_lowercase().as_str()))
}

fn is_anti_cheat(name: &str) -> bool {
    let n = name.to_lowercase();
    ["anticheat", "anti_cheat", "anti-cheat", "anti cheat"].iter().any(|p| n.contains(p)) || n.starts_with("beservice") || n.starts_with("xigncode")
        || matches!(n.as_str(), "battleye" | "nprotect" | "start_protected_game.exe")
}
fn holds_anti_cheat(folder: &Path) -> bool {
    std::fs::read_dir(folder).into_iter().flatten().flatten().any(|e| is_anti_cheat(&e.file_name().to_string_lossy()))
}

pub fn guard(exe: &Path, folder: Option<&Path>) -> Guard {
    if is_online(exe, folder) { return Guard::Online; }
    let own = exe.parent().unwrap_or(Path::new(""));
    let folder = folder.unwrap_or(own);
    // The program's folder and up to three above it (Unreal's <game>\<project>\Binaries\Win64), never past a library's "common"
    // nor a drive's root.
    let mut places = vec![folder.to_path_buf()];
    for p in own.ancestors().take(4).take_while(|p| !file_name(p).eq_ignore_ascii_case("common")) {
        if p.parent().is_some() && !places.iter().any(|x| x == p) { places.push(p.to_path_buf()); }
    }
    // One level down too, in the game's own folder only: those above it may hold other games.
    let below = || std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path());
    if places.iter().any(|p: &PathBuf| holds_anti_cheat(p)) || below().any(|p| holds_anti_cheat(&p)) { Guard::AntiCheat } else { Guard::Free }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::util::temp;

    /// A program as far as it is read: an MZ header, the PE signature with its machine, then bytes carrying `text`.
    pub fn fake_exe(folder: &Path, name: &str, is64: bool, text: &str) -> PathBuf {
        let mut b = vec![0u8; 0x46];
        b[..2].copy_from_slice(b"MZ");
        b[0x3C] = 0x40;
        b[0x40..0x44].copy_from_slice(b"PE\0\0");
        b[0x44..0x46].copy_from_slice(&(if is64 { 0x8664u16 } else { 0x014C }).to_le_bytes());
        b.extend([0; 3000]);
        b.extend(text.as_bytes());
        b.extend([0; 100]);
        std::fs::create_dir_all(folder).unwrap();
        let p = folder.join(name);
        std::fs::write(&p, b).unwrap();
        p
    }
    /// A 32-bit program with a real import table: one section at 0x1000 (file 0x200) naming one DLL.
    fn importing(folder: &Path, imported: &str, carried: &str) -> PathBuf {
        let mut b = vec![0u8; 0x600];
        let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
        put(0, b"MZ");
        put(0x3C, &[0x40]);
        put(0x40, b"PE\0\0");
        put(0x44, &0x014Cu16.to_le_bytes());
        put(0x46, &1u16.to_le_bytes());
        put(0x54, &0xE0u16.to_le_bytes());
        put(0x58, &0x10Bu16.to_le_bytes());
        put(0x58 + 104, &0x1000u32.to_le_bytes());
        let s = 0x58 + 0xE0;
        for (at, v) in [(8, 0x200u32), (12, 0x1000), (16, 0x200), (20, 0x200)] { put(s + at, &v.to_le_bytes()); }
        put(0x20C, &0x1100u32.to_le_bytes());
        put(0x300, imported.as_bytes());
        put(0x500, carried.as_bytes());
        let p = folder.join("bayo.exe");
        std::fs::write(&p, b).unwrap();
        p
    }
    #[test]
    fn a_program_is_read_for_its_bits_and_how_it_draws() {
        let d = temp("binary");
        let read = |name: &str, is64, text: &str| Program::read(&fake_exe(&d, name, is64, text)).map(|p| (p.is64, p.api));
        assert_eq!(read("a.exe", true, "kernel32.dll d3d11.dll D3D9.DLL"), Some((true, Api::Dxgi)));
        assert_eq!(read("b.exe", false, "D3D9.DLL"), Some((false, Api::D3d9)));
        assert_eq!(read("c.exe", true, "OPENGL32.dll"), Some((true, Api::OpenGl)));
        assert_eq!(read("d.exe", true, "vulkan-1.dll"), Some((true, Api::Vulkan)));
        assert_eq!(read("e.exe", true, "nothing known"), Some((true, Api::Dxgi)));
        assert_eq!(read("f.exe", true, &format!("{}d3d9.dll", "x".repeat((1 << 20) - 3080))), Some((true, Api::D3d9)), "a name across two pieces");
        assert_eq!(Program::read(&importing(&d, "D3D9.DLL", "dxgi.dll")), Some(Program { is64: false, api: Api::D3d9 }), "an import wins over a carried name");
        std::fs::write(d.join("text.exe"), "not a program").unwrap();
        assert_eq!(Program::read(&d.join("text.exe")), None);
        let mut broken = vec![0u8; 0x80];
        broken[..2].copy_from_slice(b"MZ");
        broken[0x3C..0x40].copy_from_slice(&(-5i32).to_le_bytes());
        std::fs::write(d.join("broken.exe"), broken).unwrap();
        assert_eq!(Program::read(&d.join("broken.exe")), None);
    }
    #[test]
    fn online_games_are_refused_and_an_anti_cheat_near_the_game_warns() {
        let root = temp("guard");
        let exe = |folder: &str, name: &str| fake_exe(&root.join(folder), name, true, "");
        assert_eq!(guard(&exe("Apex", "r5apex.exe"), None), Guard::Online);
        assert!(is_online(Path::new(r"C:\Games\Fall Guys\Game.exe"), None) && !is_online(Path::new(r"C:\Games\Hades\Hades.exe"), None));
        let elden = exe(r"ELDEN RING\Game", "eldenring.exe");
        std::fs::create_dir_all(root.join(r"ELDEN RING\Game\EasyAntiCheat")).unwrap();
        assert_eq!(guard(&elden, None), Guard::AntiCheat);
        let unreal = exe(r"Some Game\Project\Binaries\Win64", "Project-Win64-Shipping.exe");
        std::fs::create_dir_all(root.join(r"Some Game\EasyAntiCheat")).unwrap();
        assert_eq!(guard(&unreal, None), Guard::AntiCheat, "three folders up");
        assert_eq!(guard(&exe("Hollow", "hollow.exe"), None), Guard::Free);
        let ea = exe("An EA Game", "game.exe");
        std::fs::write(root.join(r"An EA Game\EAAntiCheat.GameServiceLauncher.exe"), "").unwrap();
        assert_eq!(guard(&ea, None), Guard::AntiCheat);
        let other = exe("Other", "other.exe");
        std::fs::create_dir_all(root.join(r"Other\Tools\Some Anti-Cheat")).unwrap();
        assert_eq!(guard(&other, None), Guard::AntiCheat, "one folder down");
        let be = exe("BE", "be.exe");
        std::fs::write(root.join(r"BE\BEService_x64.exe"), "").unwrap();
        assert_eq!(guard(&be, None), Guard::AntiCheat);
    }
}
