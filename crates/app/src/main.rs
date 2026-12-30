//! KairosStudio.exe: the window. It exists only while it is open; the recorder is a program of its own.
#![windows_subsystem = "windows"]
mod clips;
#[cfg(debug_assertions)]
mod demo;
mod editor;
mod engine_link;
mod instance;
mod pages;
mod picture;
mod playback;
mod player;
mod share;
mod shell;
mod welcome;

use kairos_core::settings::Settings;
use kairos_core::{info, text, warn};
use kairos_uikit::{Theme, WindowOptions, run_with};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The hidden modes: this program started by itself, by the recorder or by the uninstaller. No window.
    match args.first().map(String::as_str) {
        Some(kairos_gaming::steam::HELPER_FLAG) => std::process::exit(kairos_gaming::steam::helper_main(&args[1..])),
        Some(kairos_captions::WORKER) => { kairos_win::start("captions"); std::process::exit(kairos_captions::worker()) }
        Some("--look-for-update") => { kairos_win::start("studio"); if kairos_share::update::due() && let Err(e) = kairos_share::update::check().wait() { warn!("update: {e:?}"); } return; }
        Some("--uninstall-cleanup") => { kairos_win::start("studio"); return clean_up(); }
        #[cfg(debug_assertions)]
        Some("--render") => { kairos_win::start("render"); std::process::exit(demo::render(&args[1..])) }
        _ => {}
    }
    let Some(lock) = kairos_win::OnlyOne::take(info::UI_MUTEX) else {
        if !instance::hand_over(&args) { warn!("the open window does not answer"); }
        return;
    };
    kairos_win::start("studio");
    let (settings, first_run) = Settings::load(&kairos_win::locale());
    text::set_language(&settings.general.language);
    // The recorder may have been first and written the file already: no window was ever open then.
    let memory = shell::Memory::load();
    let first_run = first_run || (memory.is_none() && !kairos_core::paths::local().join("welcomed").exists());
    let asked = shell::Args::parse(&args);
    let page = asked.page.or(memory.map(|m| m.page)).unwrap_or(shell::PageId::Status);
    let options = WindowOptions {
        title: shell::TITLE.into(), size: (1120.0, 740.0), min_size: (720.0, 520.0), placement: memory.map(|m| m.placement), theme: Theme::from(&settings.appearance), icon: 1, ..Default::default()
    };
    let open = run_with(options, |ui| { let ctx = shell::Ctx::new(settings, first_run, ui.waker(), false); shell::Shell::new(ui, ctx, asked, page) });
    if let Err(e) = &open { warn!("no window: {e}"); }
    drop(lock);
    // What a driver's own threads do at an exit is not waited for.
    std::process::exit(open.is_err() as i32);
}

/// Uninstall: what Kairos changed outside its own folders goes back (the ReShade looks in games, a screen's colours), and its
/// working files go: the captions engine, the sites' sign-ins, pictures. Settings, drafts and Smart Save's phrases stay.
fn clean_up() {
    use kairos_core::paths;
    if paths::settings_file().exists() { kairos_gaming::filters::remove_all(&Settings::load(&kairos_win::locale()).0.filters); }
    if paths::local().join("colours-restore.txt").exists() {
        // Starting puts back what an earlier run left; it ends with everything restored.
        drop(kairos_gaming::vibrance::Vibrance::start(|_| {}));
    }
    for d in ["captions", "WebView", "replay", "Share", "Shaders", "Waves", "steam-icons", "steam-shots", "thumbs", "updates"] {
        let d = paths::local().join(d);
        if d.is_dir() && let Err(e) = std::fs::remove_dir_all(&d) { warn!("clean up: {}: {e}", d.display()); }
    }
    // A replay a crash left on another drive; one of another account's that runs stays.
    for d in 'A'..='Z' {
        let d = std::path::PathBuf::from(format!("{d}:\\.kairos-rust"));
        for f in std::fs::read_dir(&d).into_iter().flatten().flatten() { if kairos_core::library::unused(&f.path()) { let _ = std::fs::remove_file(f.path()); } }
        let _ = std::fs::remove_dir(&d);
    }
    let _ = std::fs::remove_file(paths::local().join("signed-in.txt"));
}
