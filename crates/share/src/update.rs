//! Kairos's updates: GitHub's latest release once a day at most, the installer downloaded and verified, and run only when asked for
//! and never during a recording.
use crate::job::{Job, Result, ShareError};
use kairos_core::{info, ipc, paths, text};
use kairos_win::http::{self, Download};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const INSTALLER: &str = "Kairos-Setup.exe";
const DAY: u64 = 24 * 3600;

/// A newer Kairos.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Update {
    pub version: String,
    /// The release's page ("What's new").
    pub page: String,
    pub notes: String,
    url: String,
    size: u64,
    /// The installer's SHA-256, or the address of the asset that says it.
    sha256: String,
}
impl Update {
    /// `<!-- important -->` in its notes.
    pub fn important(&self) -> bool { comments(&self.notes).any(|c| c.eq_ignore_ascii_case("important")) }
    /// The card's lines in the user's language: the notes' own `<!-- summary.ar: line | line -->`, else their first points.
    pub fn summary(&self) -> Vec<String> { summary(&self.notes, text::language()) }
    /// Its card was closed: shown again only when the user looks for an update.
    pub fn dismissed(&self) -> bool { Kept::read().dismissed == self.version }
    pub fn dismiss(&self) { let mut k = Kept::read(); k.dismissed = self.version.clone(); k.write(); }
}
fn comments(notes: &str) -> impl Iterator<Item = &str> { notes.split("<!--").skip(1).filter_map(|c| c.split_once("-->")).map(|c| c.0.trim()) }
fn summary(notes: &str, language: &str) -> Vec<String> {
    let own = comments(notes).filter_map(|c| c.strip_prefix("summary.")?.split_once(':')).find(|(l, _)| l.trim().eq_ignore_ascii_case(language));
    let lines: Vec<&str> = match own {
        Some((_, words)) => words.split('|').map(str::trim).collect(),
        None => notes.lines().filter_map(|l| l.trim().strip_prefix("- ")).map(|l| l.split(": ").next().unwrap_or(l).trim_end_matches('.').trim()).collect(),
    };
    lines.into_iter().filter(|l| !l.is_empty()).take(3).map(String::from).collect()
}

/// What is kept between runs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Kept { looked: u64, etag: String, dismissed: String, found: Option<Update> }
impl Kept {
    fn file() -> PathBuf { paths::local().join("update.json") }
    fn read() -> Kept { std::fs::read(Kept::file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
    fn write(&self) {
        let _ = std::fs::create_dir_all(paths::local());
        if let Ok(t) = serde_json::to_vec(self) { let _ = std::fs::write(Kept::file(), t); }
    }
}
fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }

/// Time for the daily look (the setting is the caller's: `general.checkUpdates`). A clock set back never stops the looks.
pub fn due() -> bool { let (last, now) = (Kept::read().looked, now()); now < last || now - last >= DAY }
/// What the last look found, if it is still newer than this Kairos.
pub fn known() -> Option<Update> { Kept::read().found.filter(|u| newer(&u.version, info::VERSION)) }

pub use kairos_core::info::newer;

/// The installer in a release as GitHub's API tells it; None: not newer, or a release without one that can be verified.
fn read_release(v: &Value, current: &str) -> Option<Update> {
    let version = v["tag_name"].as_str()?.trim_start_matches(['v', 'V']).to_string();
    if v["draft"] == true || v["prerelease"] == true || !newer(&version, current) { return None; }
    let assets = v["assets"].as_array()?;
    let named = |n: &str| assets.iter().find(|a| a["name"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(n)));
    // Only this project's own release files.
    let ours = format!("https://github.com/{}/releases/download/", info::UPDATE_REPO);
    let url = |a: &Value| a["browser_download_url"].as_str().filter(|u| u.starts_with(&ours) && !u.contains("..")).map(String::from);
    let setup = named(INSTALLER)?;
    let sha256 = match setup["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).filter(|d| is_sha(d)) {
        Some(d) => d.to_ascii_lowercase(),
        None => url(named(&format!("{INSTALLER}.sha256"))?)?,
    };
    let page = v["html_url"].as_str().filter(|u| u.starts_with("https://github.com/")).map_or_else(|| format!("{}/releases", info::PROJECT_URL), String::from);
    Some(Update { version, page, notes: v["body"].as_str().unwrap_or("").into(), url: url(setup)?, size: setup["size"].as_u64().filter(|&s| s > 0)?, sha256 })
}
fn is_sha(s: &str) -> bool { s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()) }

/// Looks now ("Check now", or the daily look when `due`). None: this is the newest.
pub fn check() -> Job<Option<Update>> {
    Job::start("update look", |job| {
        let mut kept = Kept::read();
        let ask = http::get(&format!("https://api.github.com/repos/{}/releases/latest", info::UPDATE_REPO)).cancel(job.switch())
            .header("Accept", "application/vnd.github+json").header("X-GitHub-Api-Version", "2022-11-28");
        let answer = if kept.etag.is_empty() { ask } else { ask.header("If-None-Match", &kept.etag) }.send()?;
        match answer.status {
            304 => {}
            // No release yet.
            404 => (kept.found, kept.etag) = (None, String::new()),
            _ => {
                let answer = answer.ok()?;
                let etag = answer.header("etag").unwrap_or("").to_string();
                kept.found = read_release(&answer.json(4 << 20)?, info::VERSION);
                kept.etag = etag;
            }
        }
        kept.looked = now();
        // What the user closed meanwhile stays closed.
        kept.dismissed = Kept::read().dismissed;
        kept.write();
        Ok(kept.found.filter(|u| newer(&u.version, info::VERSION)))
    })
}

/// A verified installer on this PC.
#[derive(Clone, Debug, PartialEq)]
pub struct Ready { pub version: String, path: PathBuf, sha256: String }

fn folder() -> PathBuf { paths::local().join("updates") }
/// Downloads the installer and checks its size and SHA-256; one already there and right is used as it is.
pub fn download(update: &Update) -> Job<Ready> {
    let u = update.clone();
    Job::start("update download", move |job| {
        let sha256 = if is_sha(&u.sha256) { u.sha256.clone() } else {
            let t = http::get(&u.sha256).cancel(job.switch()).send()?.ok()?.text(4096)?;
            // "<sum>  Kairos-Setup.exe", as sha256sum writes it.
            t.split_whitespace().next().map(|s| s.trim_start_matches('\\').to_ascii_lowercase()).filter(|s| is_sha(s)).ok_or_else(|| ShareError::new("update.failed", "no SHA-256"))?
        };
        let dir = folder();
        let name: String = u.version.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')).collect();
        let path = dir.join(format!("Kairos-Setup-{name}.exe"));
        // Installers of versions gone by.
        if let Ok(all) = std::fs::read_dir(&dir) { for f in all.flatten() { if !f.path().to_string_lossy().starts_with(&*path.to_string_lossy()) { let _ = std::fs::remove_file(f.path()); } } }
        if !matches(&path, &sha256) {
            let mut d = Download::new(&u.url, &path);
            (d.size, d.sha256, d.most, d.cancel) = (Some(u.size), Some(sha256.clone()), 1 << 30, job.switch().clone());
            d.run(|here, all| job.at(here as f64 / all.unwrap_or(u.size).max(1) as f64)).map_err(|e| if e.is_cancelled() { ShareError::cancelled() } else { ShareError::new("update.failed", e) })?;
        }
        Ok(Ready { version: u.version, path, sha256 })
    })
}
fn digest(from: &mut impl std::io::Read) -> std::io::Result<String> {
    let mut sum = kairos_win::hash::Sha256::new().map_err(std::io::Error::other)?;
    let mut b = vec![0; 1 << 16];
    loop { match from.read(&mut b)? { 0 => break, n => sum.update(&b[..n]) } }
    sum.finish().map(|d| kairos_win::hash::hex(&d)).map_err(std::io::Error::other)
}
fn matches(path: &Path, sha256: &str) -> bool { std::fs::File::open(path).and_then(|mut f| digest(&mut f)).is_ok_and(|d| d == sha256) }

/// Why an update waits, as its text key; None: it can go in now.
pub fn waits(engine: Option<&ipc::Status>, window_busy: bool) -> Option<&'static str> {
    if engine.is_some_and(|s| s.recording) { Some("update.waiting") } else if window_busy { Some("update.waitingWindow") } else { None }
}
/// Runs the installer silently: the user asked for it. It asks the engine itself and refuses during a recording ("update.waiting"). The
/// file is verified once more and held so that nothing can change it before it starts. Then close the program: the installer
/// replaces both and starts Kairos again.
pub fn install(ready: &Ready, window_busy: bool) -> Result<()> {
    let engine = match kairos_win::pipe::ask(&ipc::Request::Status) { Some(ipc::Reply::Status(s)) => Some(*s), _ => None };
    // A recorder that runs but does not say what it does may be recording.
    if engine.is_none() && kairos_win::is_held(info::ENGINE_MUTEX) { return Err(ShareError::new("update.waiting", "the recorder does not answer")); }
    if let Some(why) = waits(engine.as_ref(), window_busy) { return Err(ShareError::new(why, "")); }
    use std::os::windows::fs::OpenOptionsExt;
    // Others may read it (FILE_SHARE_READ), not write or replace it.
    let mut held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&ready.path).map_err(|e| ShareError::new("update.failed", e))?;
    if digest(&mut held).map_err(|e| ShareError::new("update.failed", e))? != ready.sha256 {
        drop(held);
        let _ = std::fs::remove_file(&ready.path);
        return Err(ShareError::new("update.failed", "the installer changed"));
    }
    kairos_core::info!("update: installing {}", ready.version);
    std::process::Command::new(&ready.path).args(["/S", "/OPEN"]).current_dir(folder()).spawn().map(|_| ()).map_err(|e| ShareError::new("update.failed", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn versions() {
        assert!(newer("v2.10.0", "2.9.1") && newer("2.0.1", "2.0") && newer("2.1.0", "2.1.0-beta"));
        assert!(!newer("2.0.0", "2.0.0") && !newer("2.0", "2.0.0") && !newer("junk", "1.0") && !newer("1.2.3.4.5", "1.0") && !newer("2.1.0-beta", "2.1.0"));
    }
    #[test]
    fn a_release_is_read() {
        let base = format!("https://github.com/{}/releases/download/v9.0.0/", info::UPDATE_REPO);
        let sum = "AB".repeat(32);
        let make = |digest: Value, url: String| json!({ "tag_name": "v9.0.0", "html_url": "https://github.com/x/y/releases/tag/v9", "body": "- A fix: more", "assets": [
            { "name": "Kairos-Setup.exe", "size": 10, "digest": digest, "browser_download_url": url },
            { "name": "Kairos-Setup.exe.sha256", "size": 80, "browser_download_url": format!("{base}Kairos-Setup.exe.sha256") } ] });
        let good = make(json!(format!("sha256:{sum}")), format!("{base}Kairos-Setup.exe"));
        let u = read_release(&good, "2.0.0").unwrap();
        assert_eq!((u.version.as_str(), u.size, u.sha256.as_str(), u.summary()), ("9.0.0", 10, sum.to_lowercase().as_str(), vec!["A fix".to_string()]));
        assert!(read_release(&good, "9.0.0").is_none());
        assert!(read_release(&make(Value::Null, format!("{base}Kairos-Setup.exe")), "2.0.0").unwrap().sha256.ends_with(".sha256"));
        assert!(read_release(&make(json!("sha256:00"), "https://evil.com/Kairos-Setup.exe".into()), "2.0.0").is_none(), "another place's file");
        for bad in [Value::Null, json!([]), json!({ "tag_name": 3 }), json!({ "tag_name": "v9.0.0", "assets": [{ "name": "Kairos-Setup.exe" }] })] { assert!(read_release(&bad, "2.0.0").is_none()); }
    }
    #[test]
    fn notes() {
        let n = "<!-- important -->\n<!-- summary.ar: سطر | آخر -->\n- Black screen fix: some games.\n- Faster.";
        assert_eq!(summary(n, "ar"), ["سطر", "آخر"]);
        assert_eq!(summary(n, "en"), ["Black screen fix", "Faster"]);
        assert!(comments(n).any(|c| c == "important") && summary("", "en").is_empty() && summary("<!-- summary.ar", "ar").is_empty());
    }
    #[test]
    fn never_during_a_recording() {
        let s = ipc::Status { recording: true, ..Default::default() };
        assert_eq!(waits(Some(&s), false), Some("update.waiting"));
        assert_eq!(waits(None, true), Some("update.waitingWindow"));
        assert_eq!(waits(Some(&Default::default()), false), None);
    }
    #[test]
    fn a_changed_installer_never_runs() {
        let p = std::env::temp_dir().join("kairos-fake-setup.exe");
        std::fs::write(&p, b"other").unwrap();
        let r = install(&Ready { version: "9".into(), path: p.clone(), sha256: "00".repeat(32) }, false);
        assert_eq!(r.unwrap_err().key, "update.failed");
        assert!(!p.exists());
        // A recorder that runs but does not answer may be recording: nothing is even looked at.
        std::fs::write(&p, b"other").unwrap();
        let engine = kairos_win::OnlyOne::take(info::ENGINE_MUTEX).unwrap();
        let r = install(&Ready { version: "9".into(), path: p.clone(), sha256: "00".repeat(32) }, false);
        assert!(r.unwrap_err().key == "update.waiting" && p.exists());
        drop(engine);
        std::fs::remove_file(p).unwrap();
    }
}
