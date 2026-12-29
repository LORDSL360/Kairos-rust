//! How a trophy looks and sounds: the shipped theme (assets\trophy-theme), or the one the user set up in Steam Achievement
//! Notifier, taken into Kairos's own folder so it stays when that app is removed.
use super::Tier;
use crate::util::write_whole;
use kairos_core::text::t;
use kairos_core::{info, paths};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const LIST: &str = "theme.json";

/// theme.json: file names in its folder, and the words of the notifier it came from.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Names { background: String, cups: Vec<Option<String>>, platinum_icon: Option<String>, unlocked: String, congrats: String, all_unlocked: String }

/// A theme's files, ready for whoever draws the card.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// The card's moving background (an animated GIF, or a still).
    pub background: PathBuf,
    /// The trophy beside the name: bronze, silver, gold.
    pub cups: [Option<PathBuf>; 3],
    pub platinum_icon: Option<PathBuf>,
    /// Its fonts, when it has them: the title's and the text's.
    pub title_font: Option<PathBuf>,
    pub text_font: Option<PathBuf>,
    pub unlocked: String,
    pub congrats: String,
    pub all_unlocked: String,
}
fn shipped() -> PathBuf { paths::asset("trophy-theme") }
fn own() -> PathBuf { paths::roaming().join("trophy-theme") }

impl Theme {
    /// The user's own once taken, else the shipped one. None: neither is whole (Kairos's plain card).
    pub fn load() -> Option<Theme> { Theme::load_from(&own()).or_else(|| Theme::load_from(&shipped()).map(Theme::in_words)) }
    /// The shipped one speaks the user's language (one taken from the notifier has its words from there).
    fn in_words(mut self) -> Theme {
        self.unlocked = t("trophy.earned");
        let all = t("trophy.platinum");
        if let Some((a, b)) = all.split_once([':', '：']) { (self.congrats, self.all_unlocked) = (a.trim().into(), b.trim().into()); }
        self
    }
    fn load_from(folder: &Path) -> Option<Theme> {
        let n: Names = serde_json::from_slice(&std::fs::read(folder.join(LIST)).ok()?).ok()?;
        // Only files of the folder itself.
        let file = |name: &str| Some(folder.join(name)).filter(|p| !name.is_empty() && !name.contains(['/', '\\', ':']) && p.is_file());
        let cups: [Option<String>; 3] = n.cups.try_into().ok()?;
        Some(Theme {
            background: file(&n.background)?, cups: cups.map(|c| file(&c?)), platinum_icon: n.platinum_icon.and_then(|p| file(&p)),
            title_font: file("title.ttf"), text_font: file("text.ttf"), unlocked: n.unlocked, congrats: n.congrats, all_unlocked: n.all_unlocked,
        })
    }
    /// The picture beside a tier's name.
    pub fn picture(&self, tier: Tier) -> Option<&Path> { match tier { Tier::Platinum => self.platinum_icon.as_deref(), t => self.cups[t as usize].as_deref() } }
}

/// A tier's sound (a WAV file): the user's own once taken, else the shipped one.
pub fn sound(tier: Tier) -> Option<PathBuf> { sound_in(tier, &[own(), shipped()]) }
fn sound_in(tier: Tier, folders: &[PathBuf]) -> Option<PathBuf> { folders.iter().map(|f| f.join(format!("{}.wav", tier.id()))).find(|p| is_wav(p)) }
fn is_wav(p: &Path) -> bool {
    let mut head = [0u8; 45];
    File::open(p).and_then(|mut f| f.read_exact(&mut head)).is_ok() && head.starts_with(b"RIFF") && &head[8..12] == b"WAVE"
}

/// Any sound file as 48 kHz stereo samples, ten seconds at most are used (`kairos_media::AudioReader`).
pub type Decode<'a> = &'a dyn Fn(&Path) -> Option<Vec<f32>>;
/// Takes Steam Achievement Notifier's sounds, at the volumes set there, and its look when that is the PS5 one; nothing is taken
/// twice. True: the user has a theme of their own now. Reads and copies files: call it off the engine's thread, once a run.
pub fn import(decode: Decode) -> bool {
    let has_all = own().join(LIST).exists() && Tier::ALL.iter().all(|t| is_wav(&own().join(format!("{}.wav", t.id()))));
    if has_all { return true; }
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else { return false };
    let taken = import_from(&local, &own(), decode);
    info!("trophy theme: {}", if taken { "taken" } else { "none (the shipped look)" });
    taken
}

/// Folders of `at` whose names start so, the last by name first.
fn folders(at: &Path, start: &str) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(at).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with(start)).map(|e| e.path()).collect();
    all.sort();
    all.reverse();
    all
}
fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> { v.get(key)?.as_str().filter(|s| !s.is_empty()) }

fn import_from(local: &Path, to: &Path, decode: Decode) -> bool {
    let Some(config) = folders(local, "steam achievement notifier").iter().find_map(|f| serde_json::from_slice::<Value>(&std::fs::read(f.join("config.json")).ok()?).ok()) else { return false };
    let kinds = &config["customisation"];
    if !kinds.is_object() || std::fs::create_dir_all(to).is_err() { return false; }
    for (kind, tier) in [("main", Tier::Bronze), ("semi", Tier::Silver), ("rare", Tier::Gold), ("plat", Tier::Platinum)] {
        let (one, target) = (&kinds[kind], to.join(format!("{}.wav", tier.id())));
        if target.exists() || !matches!(text(one, "soundmode"), None | Some("file")) { continue; }
        let gain = one["volume"].as_f64().unwrap_or(100.0) as f32 / 100.0;
        if let Some(pcm) = text(one, "soundfile").map(Path::new).filter(|p| p.is_file()).and_then(decode).filter(|p| !p.is_empty()) { let _ = write_whole(&target, &wav(&pcm, gain)); }
    }
    if to.join(LIST).exists() { return true; }
    import_look(&config, local, to).is_some()
}
fn import_look(config: &Value, local: &Path, to: &Path) -> Option<()> {
    let (main, plat) = (config["customisation"].get("main")?, config["customisation"].get("plat")?);
    if text(main, "preset") != Some("ps5") || text(main, "bgstyle") != Some("bgimg") { return None; }
    let background = copy(text(main, "bgimg")?, to, "background")?;
    // The trophy beside the name: each tier from its own kind's list.
    let cups = [("main", "bronze"), ("semi", "silver"), ("rare", "gold")].iter().enumerate().map(|(i, (kind, name))| {
        let one = &config["customisation"][kind];
        if one["decorationpos"].as_f64().unwrap_or(1.0) <= 0.0 { return None; }
        copy(one["customicons"]["ps5"]["decoration"].get(i)?.as_str()?, to, name)
    }).collect();
    let platinum_icon = text(&plat["customicons"], "plat").and_then(|p| copy(p, to, "platinum-icon"));
    // Its install: beside a picture of its own that its settings name, else the usual place.
    let resources = text(&main["customicons"]["default"], "logo").and_then(|l| Path::new(l).parent()?.parent()).map(PathBuf::from).into_iter()
        .chain(folders(&local.join("Programs"), "steamachievementnotifier").into_iter().map(|d| d.join("resources")));
    let asar = resources.map(|r| r.join("app.asar")).find(|a| a.is_file()).unwrap_or_default();
    for (inner, name) in [("fonts/SourceSansPro-Light.ttf", "title.ttf"), ("fonts/SourceSansPro-ExtraLight.ttf", "text.ttf")] {
        if let Some(font) = asar_file(&asar, inner) { write_whole(&to.join(name), &font).ok()?; }
    }
    let language = text(config, "lang").filter(|l| l.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')).unwrap_or("english");
    let scripts = [language, "english"].map(|l| asar_file(&asar, &format!("dist/lang/{l}.js")).map(|b| String::from_utf8_lossy(&b).into_owned()));
    let word = |key: &str, or: &str| scripts.iter().flatten().find_map(|s| script_word(s, key)).unwrap_or_else(|| or.into());
    let names = Names {
        background, cups, platinum_icon, unlocked: word("achievementunlocked", "Achievement unlocked"), congrats: word("congrats", "Congratulations!"),
        all_unlocked: word("gamecompletedesc", "You've unlocked all achievements!"),
    };
    // Written last: the theme is there once this is.
    write_whole(&to.join(LIST), &serde_json::to_vec(&names).ok()?).ok()
}
/// Copies a picture under a name of ours; its file name. Only kinds every PC draws (no SVG, no WebP).
fn copy(from: &str, to: &Path, name: &str) -> Option<String> {
    let from = Path::new(from);
    let kind = from.extension()?.to_str()?.to_ascii_lowercase();
    if !["png", "gif", "jpg", "jpeg", "bmp"].contains(&kind.as_str()) || !from.is_file() { return None; }
    let file = format!("{name}.{kind}");
    std::fs::copy(from, to.join(&file)).ok()?;
    Some(file)
}

/// 48 kHz stereo samples as a 16-bit WAV: ten seconds at most, its last 20 ms faded so a cut makes no click.
fn wav(pcm: &[f32], gain: f32) -> Vec<u8> {
    const RATE: usize = 48_000;
    const FADE: usize = RATE / 50;
    let frames = (pcm.len() / 2).min(RATE * 10);
    let mut out = b"RIFF".to_vec();
    out.extend((36 + frames as u32 * 4).to_le_bytes());
    out.extend(b"WAVEfmt ");
    for v in [16u32, 1 | 2 << 16, RATE as u32, RATE as u32 * 4, 4 | 16 << 16] { out.extend(v.to_le_bytes()); }
    out.extend(b"data");
    out.extend((frames as u32 * 4).to_le_bytes());
    for (i, s) in pcm[..frames * 2].iter().enumerate() {
        let left = frames - i / 2;
        let v = s * gain.clamp(0.0, 1.0) * (left as f32 / FADE as f32).min(1.0);
        out.extend(((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    out
}

/// One file out of an Electron app.asar (a JSON header listing each file's place, then their bytes).
fn asar_file(asar: &Path, inner: &str) -> Option<Vec<u8>> {
    let mut f = File::open(asar).ok()?;
    let mut head = [0u8; 16];
    f.read_exact(&mut head).ok()?;
    let number = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]) as u64;
    let (header, json) = (number(4), number(12));
    if json == 0 || json > 64 << 20 { return None; }
    let mut b = vec![];
    f.by_ref().take(json).read_to_end(&mut b).ok()?;
    let root: Value = serde_json::from_slice(&b).ok()?;
    let node = inner.split('/').try_fold(&root, |n, part| n.get("files")?.get(part))?;
    if node["unpacked"].as_bool() == Some(true) { return std::fs::read(PathBuf::from(format!("{}.unpacked", asar.display())).join(inner.replace('/', r"\"))).ok(); }
    let (offset, size) = (node["offset"].as_str()?.parse::<u64>().ok()?, node["size"].as_u64()?);
    f.seek(SeekFrom::Start(offset.checked_add(8 + header)?)).ok()?;
    let mut b = vec![];
    f.take(size).read_to_end(&mut b).ok()?;
    (b.len() as u64 == size).then_some(b)
}
/// `key: "text"` out of the notifier's language script.
fn script_word(js: &str, key: &str) -> Option<String> {
    js.match_indices(key).find_map(|(at, _)| {
        if js[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '$') { return None; }
        let value = js[at + key.len()..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
        let mut escaped = false;
        let end = value.find(|c| { let end = c == '"' && !escaped; escaped = c == '\\' && !escaped; end })?;
        Some(serde_json::from_str(&format!("\"{}\"", &value[..end])).unwrap_or_else(|_| value[..end].into()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::temp;
    use serde_json::json;

    fn write_asar(path: &Path, files: &[(&str, &[u8])]) {
        let (mut root, mut data): (Value, Vec<u8>) = (json!({ "files": {} }), vec![]);
        for (name, bytes) in files {
            let mut node = &mut root;
            for part in name.split('/') { node = &mut node["files"][part]; }
            *node = json!({ "size": bytes.len(), "offset": data.len().to_string() });
            data.extend(*bytes);
        }
        let json = serde_json::to_vec(&root).unwrap();
        let padded = json.len().next_multiple_of(4);
        let mut out = vec![];
        for n in [4, 8 + padded, 4 + padded, json.len()] { out.extend((n as u32).to_le_bytes()); }
        out.extend(&json);
        out.resize(16 + padded, 0);
        out.extend(data);
        std::fs::write(path, out).unwrap();
    }
    #[test]
    fn files_are_read_out_of_an_app_asar_and_words_out_of_its_script() {
        let d = temp("asar");
        let a = d.join("app.asar");
        write_asar(&a, &[("a/b.txt", b"bee"), ("c.txt", b"sea")]);
        assert_eq!((asar_file(&a, "a/b.txt").as_deref(), asar_file(&a, "c.txt").as_deref()), (Some(&b"bee"[..]), Some(&b"sea"[..])));
        assert_eq!((asar_file(&a, "a/none.txt"), asar_file(&d.join("none.asar"), "c.txt")), (None, None));
        std::fs::write(&a, "hello world, not an archive").unwrap();
        assert_eq!(asar_file(&a, "c.txt"), None);
        let js = r#"{ xcongrats: "no", congrats : "\u00a1Bien \"hecho\"!", other: "x" }"#;
        assert_eq!((script_word(js, "congrats").as_deref(), script_word(js, "missing")), (Some("¡Bien \"hecho\"!"), None));
    }
    /// A Steam Achievement Notifier set up with a look, under a made-up local folder.
    fn notifier(preset: &str) -> PathBuf {
        let local = temp("local");
        let (app, res) = (local.join("Steam Achievement Notifier (V1.9)"), local.join(r"Programs\steamachievementnotifierv1.9\resources"));
        for f in [&app, &res] { std::fs::create_dir_all(f).unwrap(); }
        let file = |name: &str| { let p = app.join(name); std::fs::write(&p, name).unwrap(); p.to_string_lossy().into_owned() };
        write_asar(&res.join("app.asar"), &[("fonts/SourceSansPro-Light.ttf", b"light"), ("fonts/SourceSansPro-ExtraLight.ttf", b"extra"),
            ("dist/lang/english.js", br#"global: { congrats: "Well done!", achievementunlocked: "Trophy \"got\"", gamecompletedesc: "All of them!" }"#)]);
        let (back, bronze, silver, gold, icon, sound) = (file("ps5.gif"), file("b.png"), file("s.png"), file("g.PNG"), file("p.png"), file("a.wav"));
        let kind = |cups: [&str; 3], pos: i32| json!({ "preset": preset, "soundmode": "file", "soundfile": sound, "volume": 30, "bgstyle": "bgimg", "bgimg": back, "decorationpos": pos,
            "customicons": { "plat": icon, "ps5": { "decoration": cups }, "default": { "logo": res.join(r"img\logo.svg") } } });
        let config = json!({ "lang": "english", "customisation": { "main": kind([&bronze, &bronze, "g.svg"], 1), "semi": kind([&bronze, &silver, "g.svg"], 1), "rare": kind([&bronze, &silver, &gold], 1), "plat": kind(["a.svg", "b.svg", &gold], 0) } });
        std::fs::write(app.join("config.json"), config.to_string()).unwrap();
        local
    }
    #[test]
    fn another_notifiers_look_and_sounds_become_kaiross_own_once() {
        let (local, mine) = (notifier("ps5"), temp("theme"));
        let tone = |_: &Path| Some(vec![0.5f32; 48_000 * 2]);
        assert!(import_from(&local, &mine, &tone));
        let t = Theme::load_from(&mine).unwrap();
        assert_eq!((t.unlocked.as_str(), t.congrats.as_str(), t.all_unlocked.as_str()), ("Trophy \"got\"", "Well done!", "All of them!"));
        assert_eq!(t.cups.clone().map(|c| std::fs::read_to_string(c.unwrap()).unwrap()), ["b.png", "s.png", "g.PNG"], "each from its own kind");
        assert!(t.platinum_icon.is_some() && std::fs::read(t.title_font.unwrap()).unwrap() == b"light");
        for tier in Tier::ALL { assert!(sound_in(tier, &[mine.clone()]).is_some()); }
        let bronze = std::fs::read(mine.join("bronze.wav")).unwrap();
        assert_eq!((bronze.len(), i16::from_le_bytes([bronze[44], bronze[45]])), (44 + 48_000 * 4, 4915), "a second, at its 30 %");
        assert!(import_from(&local, &mine, &|_| panic!("nothing is taken twice")));

        let other = temp("other");
        assert!(!import_from(&notifier("xboxone"), &other, &tone) && Theme::load_from(&other).is_none() && sound_in(Tier::Gold, &[other]).is_some(), "another look: its sounds alone");
        assert!(!import_from(&temp("none"), &temp("nothing"), &tone));
    }
    #[test]
    fn the_shipped_theme_is_whole() {
        let folder = if std::env::var_os("KAIROS_ASSETS").is_some() { shipped() } else { PathBuf::from(concat!("Z:", env!("CARGO_MANIFEST_DIR"), "/../../assets/trophy-theme")) };
        let t = Theme::load_from(&folder).unwrap();
        assert!(Tier::ALL.iter().all(|x| t.picture(*x).is_some() && sound_in(*x, &[folder.clone()]).is_some()) && t.title_font.is_some() && t.text_font.is_some());
        assert_eq!(sound_in(Tier::Gold, &[temp("no-sounds"), folder.clone()]), Some(folder.join("gold.wav")));
    }
}
