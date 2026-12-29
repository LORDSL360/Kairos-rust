//! Every name Kairos registers with Windows, in one place.
pub const NAME: &str = "Kairos";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The engine's one-at-a-time lock (a named mutex) and the window's.
pub const ENGINE_MUTEX: &str = r"Local\KairosRust.Engine";
pub const UI_MUTEX: &str = r"Local\KairosRust.Ui";
/// The run value in HKCU\...\Run.
pub const RUN_VALUE: &str = "Kairos";
/// Programs, side by side in the install folder.
pub const ENGINE_EXE: &str = "Kairos.exe";
pub const UI_EXE: &str = "KairosStudio.exe";
/// Where updates come from (owner/name on GitHub).
pub const UPDATE_REPO: &str = "LORDSL360/Kairos-rust";
pub const PROJECT_URL: &str = "https://github.com/LORDSL360/Kairos-rust";
/// The project this is a rewrite of.
pub const ORIGINAL_URL: &str = "https://github.com/BasilForge/Kairos";

/// The engine's pipe in this Windows session (KAIROS_PIPE: a test run's own).
pub fn pipe_name(session: u32) -> String {
    match std::env::var("KAIROS_PIPE") {
        Ok(p) if !p.is_empty() => format!(r"\\.\pipe\{p}"),
        _ => format!(r"\\.\pipe\KairosRust.{session}"),
    }
}
