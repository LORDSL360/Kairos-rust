//! The files beside a game's program: our ReShade copy under the name the game loads, its settings, the look, Kairos.fx, and a
//! list of what was put and moved aside, so taking them off leaves the folder exactly as it was. The names and the list are
//! the original Kairos's, so either program finds and cleans what the other left.
use super::{Api, Guard, Program, Values, guard, is_online};
use crate::util::{file_name, file_stem, held, same, sha256, version_string, write_whole};
use kairos_core::{info, paths, settings, warn};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

pub const CONFIG: &str = "KairosFilters.ini";
pub const PRESET: &str = "KairosFilters.preset.ini";
pub const LIST: &str = "kairos-filters.json";
const FOLDER: &str = "kairos-filters";
const EFFECT: &str = r"kairos-filters\Kairos.fx";
/// The DLL until it is whole.
const NEW: &str = r"kairos-filters\new.dll";
const LOG: &str = "kairosfilters.log";
const BACKUP: &str = ".kairos-backup";
/// The names a ReShade (ours or another) may have beside a game.
const PROXIES: [&str; 7] = ["dxgi.dll", "d3d9.dll", "d3d10.dll", "d3d11.dll", "d3d12.dll", "opengl32.dll", "dinput8.dll"];
/// The look with no effect in it. The running game reads the look again only when its file changes, so a deleted one would stay
/// on its screen: this one is written instead.
const NO_EFFECT: &str = "Techniques=\r\n";
/// The builds the original placed before its list kept their hash.
const BEFORE_HASHES: [&str; 2] = ["818CF3BC5EF000E2D32A1591B410ADFB4AA2EC8438FC03E27A42D3F0B795AFED", "3022E7572136C2E8B1B12661FE1D0C33621D8E6B79B51EA95A79F89A286A85E6"];

/// Where a game's folder stands.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Off,
    On,
    /// The game's program is gone or cannot be read.
    Missing,
    /// A known online game: never.
    Online,
    /// It draws with Vulkan alone, which filters do not support.
    Vulkan,
    /// Another ReShade or mod uses the name the filters need (these files): left alone until the user lets Kairos manage it.
    Taken(Vec<String>),
    /// A normal user cannot write there (Kairos never asks for admin).
    Protected,
}
/// Why the filters did not go in.
#[derive(Debug)]
pub enum Refused {
    /// The game's program is gone or cannot be read.
    Missing,
    Online,
    /// An anti-cheat lies beside the game and the user was not told of it (it came with an update): to be asked again.
    AntiCheat,
    Vulkan,
    Taken,
    Protected,
    Failed(io::Error),
}
impl From<io::Error> for Refused {
    fn from(e: io::Error) -> Self { if e.kind() == io::ErrorKind::PermissionDenied { Refused::Protected } else { Refused::Failed(e) } }
}

/// The list: the files put (relative to the game's folder), those moved aside, and the hash of the DLL last written: one that no
/// longer has it is another mod's since, never written over or deleted.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Placed {
    files: Vec<String>,
    moved_aside: Vec<String>,
    #[serde(default)]
    wrote: Option<String>,
}
fn is_proxy(name: &str) -> bool { PROXIES.iter().any(|p| p.eq_ignore_ascii_case(name)) }
impl Placed {
    /// Only names Kairos writes are taken from it: a list naming a file elsewhere never has it moved or deleted.
    fn read(folder: &Path) -> Option<Placed> {
        let mut p: Placed = serde_json::from_slice(&std::fs::read(folder.join(LIST)).ok()?).ok()?;
        p.files.retain(|f| is_proxy(f) || [CONFIG, PRESET, EFFECT].iter().any(|o| o.eq_ignore_ascii_case(f)));
        p.moved_aside.retain(|f| is_proxy(f));
        Some(p)
    }
    fn write(&self, folder: &Path) -> io::Result<()> { write_whole(&folder.join(LIST), &serde_json::to_vec_pretty(self)?) }
    /// A DLL with this hash is the one Kairos wrote.
    fn wrote_it(&self, hash: &str) -> bool { match &self.wrote { Some(w) => w == hash, None => BEFORE_HASHES.contains(&hash) } }
    /// The DLL there is still the one Kairos wrote (or there is none).
    fn ours(&self, path: &Path) -> bool { !path.exists() || sha256(path).is_ok_and(|h| self.wrote_it(&h)) }
}

/// What a placement needs from Kairos itself; `standard` is the installed one's.
struct Kit { assets: PathBuf, app: PathBuf }
impl Kit {
    /// `app`: our copy loads no effects once that program is gone (Kairos taken off).
    fn standard() -> Kit { Kit { assets: paths::asset("filters"), app: paths::program().join(info::ENGINE_EXE) } }
}

fn folder_of(exe: &Path) -> &Path { exe.parent().unwrap_or(Path::new("")) }
fn is_reshade(dll: &Path) -> bool { ["ProductName", "FileDescription"].iter().any(|n| version_string(dll, n).is_some_and(|v| v.to_lowercase().contains("reshade"))) }
/// The name the filters need when another program has it, and any ReShade under another name (two would fight).
fn in_the_way(folder: &Path, program: Program) -> Vec<String> {
    PROXIES.iter().filter(|n| { let p = folder.join(n); p.exists() && (**n == program.proxy() || is_reshade(&p)) }).map(|n| n.to_string()).collect()
}
/// A file made and gone at once: whether a normal user may write there.
fn writable(folder: &Path) -> bool {
    let p = folder.join(".kairos-write-check");
    let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&p).is_ok();
    if made { let _ = std::fs::remove_file(p); }
    made
}

pub fn state(exe: &Path) -> State {
    let folder = folder_of(exe);
    if !exe.is_file() { return State::Missing; }
    if is_online(exe, None) { return State::Online; }
    if folder.join(LIST).exists() { return State::On; }
    let Some(program) = Program::read(exe) else { return State::Missing };
    if program.api == Api::Vulkan { return State::Vulkan; }
    let taken = in_the_way(folder, program);
    if !taken.is_empty() { State::Taken(taken) } else if writable(folder) { State::Off } else { State::Protected }
}

/// Gone, or was never there.
fn delete(path: &Path) -> bool { match std::fs::remove_file(path) { Ok(()) => true, Err(e) => e.kind() == io::ErrorKind::NotFound } }
fn copy_if_changed(from: &Path, to: &Path) -> io::Result<()> {
    if std::fs::read(to).ok() != Some(std::fs::read(from)?) { copy(from, to)?; }
    Ok(())
}
/// A file held by the running game stays as it is.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    match std::fs::copy(from, to) {
        Err(e) if held(&e) && to.exists() => Ok(()),
        r => r.map(|_| ()),
    }
}
/// The DLL, whole or not at all: half of one, left by a crash or a full disk, would keep the game from starting. Ok(false): the
/// game runs with the older copy loaded, which is replaced at the next start, when it is closed.
fn copy_dll(from: &Path, folder: &Path, to: &Path) -> io::Result<bool> {
    let new = folder.join(NEW);
    let done = std::fs::copy(from, &new).and_then(|_| std::fs::rename(&new, to));
    if done.is_err() { delete(&new); }
    match done {
        Err(e) if (held(&e) || e.kind() == io::ErrorKind::PermissionDenied) && to.exists() => Ok(false),
        r => r.map(|_| true),
    }
}
fn config_text(app: &Path, key: u32) -> String {
    // No compiled effects kept: ReShade's %TEMP%\ReShade is never cleaned and is another ReShade's too.
    format!("[GENERAL]\r\nEffectSearchPaths=.\\{FOLDER}\r\nTextureSearchPaths=.\\{FOLDER}\r\nPresetPath=.\\{PRESET}\r\nPerformanceMode=0\r\nSkipLoadingDisabledEffects=0\r\n\
        NoEffectCache=1\r\nIntermediateCachePath=.\\{FOLDER}\r\n\r\n[INPUT]\r\nKeyEffects={key},0,0,0\r\nKeyScreenshot=0,0,0,0\r\nKeyReload=0,0,0,0\r\nKeyNextPreset=0,0,0,0\r\n\
        KeyPreviousPreset=0,0,0,0\r\n\r\n[KAIROS]\r\nApp={}\r\n", app.display())
}

fn put(exe: &Path, program: Program, kit: &Kit, values: Values, key: u32, take_over: bool) -> Result<(), Refused> {
    let folder = folder_of(exe);
    let mut placed = Placed::read(folder).unwrap_or_default();
    // The name chosen once stays: the program read differently later must not swap it.
    let mut dll = placed.files.iter().find(|f| is_proxy(f)).cloned();
    if placed.files.is_empty() {
        let taken = in_the_way(folder, program);
        // Never over an older backup either: that is the user's original.
        if !taken.is_empty() && (!take_over || taken.iter().any(|n| folder.join(format!("{n}{BACKUP}")).exists())) { return Err(Refused::Taken); }
        // A ReShade that was there says how the game draws (dinput8 says nothing of it).
        dll = taken.iter().filter(|n| is_reshade(&folder.join(n))).find_map(|n| match n.as_str() { "d3d9.dll" | "opengl32.dll" => Some(n.clone()), "dinput8.dll" => None, _ => Some("dxgi.dll".into()) });
        // Listed before they move, so a failure halfway still brings them back.
        placed.moved_aside.extend(taken.iter().cloned());
        placed.write(folder)?;
        for n in &taken { std::fs::rename(folder.join(n), folder.join(format!("{n}{BACKUP}")))?; }
    }
    let dll = dll.unwrap_or_else(|| program.proxy().into());
    for name in [dll.as_str(), CONFIG, PRESET, EFFECT] { if !placed.files.iter().any(|f| same(f, name)) { placed.files.push(name.into()); } }
    placed.write(folder)?;
    let path = folder.join(&dll);
    let there = if path.exists() { Some(sha256(&path)?) } else { None };
    let from = kit.assets.join(if program.is64 { "KairosFilters64.dll" } else { "KairosFilters32.dll" });
    let ours = sha256(&from)?;
    // Another mod took the DLL's name since (a ReShade, an upscaler, the game's update): theirs now. Today's copy is ours whatever
    // the list says: a crash may have come between the two.
    if there.as_ref().is_some_and(|h| *h != ours && !placed.wrote_it(h)) { return Err(Refused::Taken); }
    std::fs::create_dir_all(folder.join(FOLDER))?;
    // The first one is known before it is there, so a crash right after it still has it taken off.
    if there.is_none() { placed.wrote = Some(ours.clone()); placed.write(folder)?; }
    placed.wrote = Some(if there.as_ref() == Some(&ours) || copy_dll(&from, folder, &path)? { ours } else { there.unwrap_or_default() });
    placed.write(folder)?;
    copy_if_changed(&kit.assets.join("Kairos.fx"), &folder.join(EFFECT))?;
    write_whole(&folder.join(CONFIG), config_text(&kit.app, key).as_bytes())?;
    // The user's look is kept; the one with no effect (taken off while the game ran) is never theirs.
    if std::fs::read(folder.join(PRESET)).map_or(true, |p| p == NO_EFFECT.as_bytes()) { write_whole(&folder.join(PRESET), values.preset().as_bytes())?; }
    Ok(())
}

fn install_with(kit: &Kit, game: &settings::FilteredGame, key: u32) -> Result<(), Refused> {
    let exe = Path::new(&game.exe);
    if is_online(exe, None) { return Err(Refused::Online); }
    if !game.anti_cheat && guard(exe, None) == Guard::AntiCheat { return Err(Refused::AntiCheat); }
    // Already in under a name: how the game draws is settled, and its whole program is not read again at every start.
    let settled = Placed::read(folder_of(exe)).is_some_and(|p| p.files.iter().any(|f| is_proxy(f)));
    let program = if settled { Program::bits(exe).map(|is64| Program { is64, api: Api::Dxgi }) } else { Program::read(exe) }.ok_or(Refused::Missing)?;
    if program.api == Api::Vulkan { return Err(Refused::Vulkan); }
    put(exe, program, kit, Values::of_game(game), key, game.take_over)
}
/// Puts the filters beside a game's program, or brings them up to date (a missing file back, an older DLL replaced); the look
/// already there is kept (`set_look` changes it). `game.take_over`: files in the way go aside until `remove`.
pub fn install(game: &settings::FilteredGame, key: u32) -> Result<(), Refused> { install_with(&Kit::standard(), game, key) }

fn set_look_with(kit: &Kit, exe: &Path, values: Values) -> io::Result<()> {
    let folder = folder_of(exe);
    if !folder.join(LIST).exists() { return Ok(()); }
    std::fs::create_dir_all(folder.join(FOLDER))?;
    copy_if_changed(&kit.assets.join("Kairos.fx"), &folder.join(EFFECT))?;
    write_whole(&folder.join(PRESET), values.preset().as_bytes())
}
/// The look written for the running game, which reads it again at once. Nothing where the filters are not in.
pub fn set_look(exe: &Path, values: Values) -> io::Result<()> { set_look_with(&Kit::standard(), exe, values) }
/// The compare key (a virtual key), read at the game's next start.
pub fn set_key(exe: &Path, key: u32) -> io::Result<()> {
    let folder = folder_of(exe);
    if folder.join(LIST).exists() { write_whole(&folder.join(CONFIG), config_text(&Kit::standard().app, key).as_bytes()) } else { Ok(()) }
}

/// Takes everything off and puts back what was moved aside. Ok(false): the game runs and holds the DLL; the look is off in it at
/// once and the rest is gone, the DLL waits for the next try (`Filters::leftovers` when the game is no longer listed).
pub fn remove(exe: &Path) -> io::Result<bool> {
    let folder = folder_of(exe);
    let Some(mut placed) = Placed::read(folder) else { return Ok(true) };
    let theirs: Vec<String> = placed.files.iter().filter(|f| is_proxy(f) && !placed.ours(&folder.join(f))).cloned().collect();
    placed.files.retain(|f| !theirs.contains(f));
    let kept = placed.files.iter().filter(|f| is_proxy(f)).filter(|f| !delete(&folder.join(f))).count();
    let running = kept > 0;
    if running && placed.files.iter().any(|f| same(f, PRESET)) { write_whole(&folder.join(PRESET), NO_EFFECT.as_bytes())?; }
    placed.files.retain(|f| if is_proxy(f) || (running && same(f, PRESET)) { folder.join(f).exists() } else { !delete(&folder.join(f)) });
    let mut all = placed.files.is_empty();
    delete(&folder.join(NEW));
    // The copy's logs: it numbers a new one when the last is held.
    for log in crate::util::files(folder, 0, &|n| n.starts_with(LOG)) { all &= delete(&log); }
    let _ = std::fs::remove_dir(folder.join(FOLDER));
    if !all { placed.write(folder)?; return Ok(false); }
    for name in &placed.moved_aside {
        let (aside, back) = (folder.join(format!("{name}{BACKUP}")), folder.join(name));
        if aside.exists() && !back.exists() { std::fs::rename(aside, back)?; }
    }
    std::fs::remove_file(folder.join(LIST))?;
    Ok(true)
}

/// A game goes on the list, its filters off until `confirm`: false for one that may never have them or is listed already.
pub fn add(s: &mut settings::Filters, exe: &Path, label: &str, picture: Option<&Path>) -> bool {
    let exe_text = exe.to_string_lossy().into_owned();
    if is_online(exe, None) || s.games.iter().any(|g| same(&g.exe, &exe_text)) { return false; }
    s.leftovers.retain(|l| !same(l, &exe_text));
    s.games.push(settings::FilteredGame { exe: exe_text, label: label.into(), picture: picture.map(|p| p.to_string_lossy().into_owned()), ..Default::default() });
    true
}
/// The user read the warning and said yes: the game's screen colours, if any, move into its filters (two would add up), and
/// `install` may follow (then set `on` and `first_on`).
pub fn confirm(s: &mut settings::Settings, exe: &Path) {
    let Some(g) = s.filters.games.iter_mut().find(|g| same(&g.exe, &exe.to_string_lossy())) else { return };
    g.confirmed = true;
    if let Some(i) = s.colours.games.iter().position(|c| same(&c.exe, &file_stem(exe))) {
        g.look = super::Look::Vivid.id().into();
        g.strength = g.strength.max(super::look::strength_from_screen(s.colours.games.remove(i).level));
    }
}
/// A game leaves the list and its folder; one that runs now is kept as a leftover until its DLL can go.
pub fn take_off(s: &mut settings::Filters, exe: &Path) {
    let (gone, text) = (matches!(remove(exe), Ok(true)), exe.to_string_lossy().into_owned());
    s.games.retain(|g| !same(&g.exe, &text));
    s.leftovers.retain(|l| folder_of(Path::new(l)).join(LIST).exists() && !same(l, &text));
    if !gone { s.leftovers.push(text); }
}
/// The game's program runs now, so a change of its DLL waits for the next start ("filters.restart").
pub fn is_running(exe: &Path) -> bool { let name = file_stem(exe); kairos_win::fore::processes().iter().any(|p| same(&p.2, &name)) }

/// The leftovers no listed game has taken back.
fn unlisted(s: &settings::Filters) -> impl Iterator<Item = &str> { s.leftovers.iter().map(String::as_str).filter(|e| !s.games.iter().any(|g| same(&g.exe, e))) }

/// At start: games with filters on get missing files back and an older DLL replaced; those turned off, taken off the list or
/// found online since lose what is left there. A game that runs now waits for the next start. Costs nothing with no game listed.
pub fn repair(s: &settings::Filters) {
    if s.games.is_empty() && s.leftovers.is_empty() { return; }
    repair_with(&Kit::standard(), s)
}
fn repair_with(kit: &Kit, s: &settings::Filters) {
    let mut running: Option<Vec<String>> = None;
    let mut idle = |exe: &str| {
        let exe = Path::new(exe);
        exe.exists() && !running.get_or_insert_with(|| kairos_win::fore::processes().into_iter().map(|p| p.2).collect()).iter().any(|p| same(p, &file_stem(exe)))
    };
    let said = |exe: &str, why: &dyn std::fmt::Debug| warn!("filters: {}: {why:?}", file_name(Path::new(exe)));
    for g in &s.games {
        if !idle(&g.exe) { continue; }
        let exe = Path::new(&g.exe);
        if g.on && !is_online(exe, None) {
            if let Err(e) = install_with(kit, g, s.toggle_key) {
                said(&g.exe, &e);
                if matches!(e, Refused::AntiCheat) && let Err(e) = remove(exe) { said(&g.exe, &e); }
            }
        }
        else if let Err(e) = remove(exe) { said(&g.exe, &e); }
    }
    for exe in unlisted(s) { if idle(exe) && let Err(e) = remove(Path::new(exe)) { said(exe, &e); } }
}

/// Uninstall: every game's folder back as it was (a running game keeps its DLL, which loads no effects once Kairos is gone).
pub fn remove_all(s: &settings::Filters) {
    for exe in s.games.iter().map(|g| g.exe.as_str()).chain(unlisted(s)) {
        if let Err(e) = remove(Path::new(exe)) { warn!("filters: {}: {e}", file_name(Path::new(exe))); }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Look;
    use super::super::game::tests::fake_exe;
    use super::*;
    use crate::util::temp;
    use std::collections::BTreeMap;

    fn kit() -> Kit {
        let assets = temp("assets");
        for (n, t) in [("KairosFilters64.dll", "our 64-bit copy"), ("KairosFilters32.dll", "our 32-bit copy"), ("Kairos.fx", "technique Kairos {}")] { std::fs::write(assets.join(n), t).unwrap(); }
        Kit { assets, app: r"C:\Kairos\Kairos.exe".into() }
    }
    fn snapshot(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> { crate::util::files(folder, 9, &|_| true).into_iter().map(|p| { let b = std::fs::read(&p).unwrap(); (p, b) }).collect() }
    fn text(p: PathBuf) -> String { std::fs::read_to_string(p).unwrap() }
    fn vivid() -> Values { Values::of(Look::Vivid, 50, false) }
    fn sharp() -> Values { Values::of(Look::Sharp, 50, false) }
    fn hold(p: PathBuf) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(1).open(p).unwrap()
    }

    #[test]
    fn the_files_go_in_and_come_out_leaving_the_folder_as_it_was() {
        let (d, k) = (temp("game"), kit());
        let exe = fake_exe(&d, "Game.exe", true, "d3d11.dll");
        std::fs::write(d.join("save.dat"), "the game's own").unwrap();
        let before = snapshot(&d);
        let p = Program::read(&exe).unwrap();
        assert_eq!(state(&exe), State::Off);
        put(&exe, p, &k, vivid(), 0x91, false).unwrap();
        assert_eq!(text(d.join("dxgi.dll")), "our 64-bit copy");
        let config = text(d.join(CONFIG));
        for part in ["KeyEffects=145,0,0,0", r"App=C:\Kairos\Kairos.exe", "KeyScreenshot=0,0,0,0", "\r\nNoEffectCache=1\r\n", "\r\nIntermediateCachePath=.\\kairos-filters\r\n"] { assert!(config.contains(part), "{part}"); }
        assert_eq!((text(d.join(EFFECT)).as_str(), state(&exe)), ("technique Kairos {}", State::On));
        std::fs::write(k.assets.join("Kairos.fx"), "a newer one").unwrap();
        set_look_with(&k, &exe, sharp()).unwrap();
        assert!(text(d.join(PRESET)).contains("Sharpness=0.70") && text(d.join(EFFECT)) == "a newer one");
        std::fs::write(d.join("KairosFilters.log"), "the copy's log").unwrap();
        std::fs::remove_file(d.join("dxgi.dll")).unwrap();
        put(&exe, Program { api: Api::D3d9, ..p }, &k, vivid(), 0x91, false).unwrap();
        assert!(d.join("dxgi.dll").exists() && !d.join("d3d9.dll").exists(), "the name chosen once stays");
        assert!(text(d.join(PRESET)).contains("Sharpness=0.70"), "the user's look kept");
        assert!(remove(&exe).unwrap());
        assert_eq!(before, snapshot(&d));
        assert!(!d.join(FOLDER).exists());
    }
    #[test]
    fn another_reshade_is_left_alone_until_kairos_may_manage_it_and_comes_back() {
        let (d, k) = (temp("taken"), kit());
        let exe = fake_exe(&d, "Game.exe", true, "d3d11.dll");
        std::fs::write(d.join("dxgi.dll"), "someone else's mod").unwrap();
        let (before, p) = (snapshot(&d), Program::read(&exe).unwrap());
        assert_eq!(state(&exe), State::Taken(vec!["dxgi.dll".into()]));
        assert!(matches!(put(&exe, p, &k, vivid(), 0x91, false), Err(Refused::Taken)));
        assert_eq!(before, snapshot(&d));
        put(&exe, p, &k, vivid(), 0x91, true).unwrap();
        assert_eq!((text(d.join("dxgi.dll.kairos-backup")).as_str(), text(d.join("dxgi.dll")).as_str()), ("someone else's mod", "our 64-bit copy"));
        assert!(remove(&exe).unwrap());
        assert_eq!(before, snapshot(&d));
    }
    #[test]
    fn a_mod_that_takes_the_name_later_and_files_elsewhere_are_never_touched() {
        let (d, k) = (temp("mod-later"), kit());
        let exe = fake_exe(&d, "Game.exe", true, "d3d11.dll");
        let p = Program::read(&exe).unwrap();
        put(&exe, p, &k, vivid(), 0x91, false).unwrap();
        let dll = d.join("dxgi.dll");
        std::fs::write(&dll, "a mod installed since").unwrap();
        assert!(matches!(put(&exe, p, &k, vivid(), 0x91, false), Err(Refused::Taken)));
        assert!(remove(&exe).unwrap() && text(dll.clone()) == "a mod installed since");
        // A list with no hash: its DLL is ours only when it is a build from then.
        std::fs::write(d.join(LIST), r#"{"Files":["dxgi.dll","KairosFilters.ini"],"MovedAside":[]}"#).unwrap();
        assert!(matches!(put(&exe, p, &k, vivid(), 0x91, false), Err(Refused::Taken)));
        assert!(remove(&exe).unwrap() && text(dll) == "a mod installed since");
        let outside = temp("outside").join("keep.txt");
        std::fs::write(&outside, "not the game's").unwrap();
        std::fs::write(d.join(LIST), serde_json::json!({ "Files": [outside, r"..\outside\keep.txt"], "MovedAside": [] }).to_string()).unwrap();
        remove(&exe).unwrap();
        assert!(outside.exists());
    }
    #[test]
    fn taken_off_while_the_game_runs_it_goes_off_at_once_and_the_dll_at_the_next_start() {
        let (d, k) = (temp("held"), kit());
        let exe = fake_exe(&d, "SamQuest.exe", false, "d3d9.dll");
        let p = Program::read(&exe).unwrap();
        let mut s = settings::Settings::default();
        put(&exe, p, &k, sharp(), 0x91, false).unwrap();
        assert_eq!(text(d.join("d3d9.dll")), "our 32-bit copy");
        {
            let _game = hold(d.join("d3d9.dll"));
            assert!(!remove(&exe).unwrap());
            assert!(!d.join(CONFIG).exists() && d.join(LIST).exists() && text(d.join(PRESET)) == NO_EFFECT);
            put(&exe, p, &k, sharp(), 0x91, false).unwrap();
            assert!(text(d.join(PRESET)).contains("Sharpness=0.70"), "on again: the empty look is never kept as the user's");
            assert!(add(&mut s.filters, &exe, "Sam Quest", None) && !add(&mut s.filters, &exe, "Again", None) && !add(&mut s.filters, Path::new(r"C:\Games\cs2.exe"), "", None));
            take_off(&mut s.filters, &exe);
            assert!(s.filters.games.is_empty() && s.filters.leftovers == [exe.to_string_lossy()], "kept as one left to take off");
        }
        repair_with(&k, &s.filters);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "only the game left");
        assert!(add(&mut s.filters, &exe, "Sam Quest", None) && s.filters.leftovers.is_empty());
        s.colours.games.push(settings::GameColour { exe: "samquest".into(), level: 90, ..Default::default() });
        confirm(&mut s, &exe);
        assert!(s.filters.games[0].confirmed && s.filters.games[0].strength == 90 && s.colours.games.is_empty(), "the screen's colours moved in");
    }
    #[test]
    fn a_crash_in_the_middle_leaves_nothing_that_stays() {
        let (d, k) = (temp("crash"), kit());
        let exe = fake_exe(&d, "Game.exe", true, "d3d11.dll");
        let (before, p) = (snapshot(&d), Program::read(&exe).unwrap());
        // After the DLL went in, before anything else: listed already.
        put(&exe, p, &k, vivid(), 0x91, false).unwrap();
        for f in [CONFIG, PRESET, EFFECT] { std::fs::remove_file(d.join(f)).unwrap(); }
        std::fs::write(d.join(NEW), "half").unwrap();
        assert!(remove(&exe).unwrap());
        assert_eq!(before, snapshot(&d));
        // A newer copy is there, the list still has the older one's hash.
        put(&exe, p, &k, vivid(), 0x91, false).unwrap();
        std::fs::write(k.assets.join("KairosFilters64.dll"), "a newer copy").unwrap();
        std::fs::write(d.join("dxgi.dll"), "a newer copy").unwrap();
        put(&exe, p, &k, vivid(), 0x91, false).unwrap();
        assert!(remove(&exe).unwrap());
        assert_eq!(before, snapshot(&d));
    }
    #[test]
    fn repair_follows_the_list() {
        let (d, k) = (temp("repair"), kit());
        let exe = fake_exe(&d, "Some.exe", true, "d3d11.dll");
        let game = |on| settings::FilteredGame { exe: exe.to_string_lossy().into(), on, ..Default::default() };
        let list = |g| settings::Filters { games: vec![g], ..Default::default() };
        repair_with(&k, &list(game(true)));
        assert!(d.join("dxgi.dll").exists());
        // An anti-cheat came with an update: out, until the user says yes to it.
        std::fs::create_dir(d.join("EasyAntiCheat")).unwrap();
        assert!(matches!(install_with(&k, &game(true), 0x91), Err(Refused::AntiCheat)));
        repair_with(&k, &list(game(true)));
        assert!(!d.join("dxgi.dll").exists() && !d.join(LIST).exists());
        repair_with(&k, &list(settings::FilteredGame { anti_cheat: true, ..game(true) }));
        assert!(d.join("dxgi.dll").exists());
        std::fs::remove_dir(d.join("EasyAntiCheat")).unwrap();
        repair_with(&k, &list(game(false)));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        assert_eq!((state(&d.join("none.exe")), state(&fake_exe(&d, "vk.exe", true, "vulkan-1.dll"))), (State::Missing, State::Vulkan));
        let online = fake_exe(&d, "cs2.exe", true, "d3d11.dll");
        assert_eq!(state(&online), State::Online);
        assert!(matches!(install_with(&k, &settings::FilteredGame { exe: online.to_string_lossy().into(), ..Default::default() }, 0x91), Err(Refused::Online)));
    }
}
