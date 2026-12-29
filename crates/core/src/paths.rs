//! Kairos's folders. KAIROS_DATA points a test run at a folder of its own.
use std::path::PathBuf;

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// A run with a data folder of its own never touches what belongs to the installed Kairos outside it.
pub fn own_data() -> bool {
    var("KAIROS_DATA").is_some()
}
/// Settings: %AppData%\KairosRust.
pub fn roaming() -> PathBuf {
    var("KAIROS_DATA").unwrap_or_else(|| var("APPDATA").unwrap_or_default().join("KairosRust"))
}
/// Big working files (drafts, models, sign-ins, logs): %LocalAppData%\KairosRust.
pub fn local() -> PathBuf {
    var("KAIROS_DATA").unwrap_or_else(|| var("LOCALAPPDATA").unwrap_or_default().join("KairosRust"))
}
pub fn settings_file() -> PathBuf {
    roaming().join("settings.json")
}
/// The original Kairos's settings, read once by a first run.
pub fn original_settings_file() -> Option<PathBuf> {
    if own_data() { None } else { var("APPDATA").map(|d| d.join("Kairos").join("settings.json")) }
}
pub fn logs() -> PathBuf {
    local().join("logs")
}
/// The folder the program runs from; its shipped files (sounds, fonts, stickers...) are under `assets`.
pub fn program() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default()
}
/// A shipped file: `assets\<sub>` beside the program, or KAIROS_ASSETS in development.
pub fn asset(sub: &str) -> PathBuf {
    var("KAIROS_ASSETS").unwrap_or_else(|| program().join("assets")).join(sub.replace('/', std::path::MAIN_SEPARATOR_STR))
}
