//! The window's frame: the side bar, the pages, and what lies over them (player, picture viewer, editor, sharing, welcome).
//! `Ctx` is all a page gets besides `Ui`.
use crate::clips::Clips;
use crate::engine_link::EngineLink;
use crate::{pages, share};
use kairos_core::settings::Settings;
use kairos_core::text::{self, t};
use kairos_core::{info, paths, warn};
use kairos_uikit::*;
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{SIZE_MINIMIZED, WM_SIZE};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageId { Status, Library, Capture, Quality, Audio, Gaming, Hotkeys, SmartSave, Accounts, General, About }
/// Every page in the side bar's order: its id on the command line, its icon, its name's key.
pub const PAGES: [(PageId, &str, &str, &str); 11] = [
    (PageId::Status, "status", "gauge", "nav.status"), (PageId::Library, "library", "film-strip", "nav.clips"), (PageId::Capture, "capture", "monitor-play", "nav.capture"),
    (PageId::Quality, "quality", "hd", "nav.quality"), (PageId::Audio, "audio", "speaker-high", "nav.audio"), (PageId::Gaming, "gaming", "game-controller", "nav.looks"),
    (PageId::Hotkeys, "hotkeys", "keyboard", "nav.hotkeys"), (PageId::SmartSave, "smart-save", "microphone", "nav.voice"), (PageId::Accounts, "accounts", "user-circle", "nav.connections"),
    (PageId::General, "general", "gear-six", "nav.general"), (PageId::About, "about", "info", "nav.about"),
];
impl PageId {
    pub fn parse(s: &str) -> Option<PageId> { PAGES.iter().find(|p| p.1.eq_ignore_ascii_case(s)).map(|p| p.0) }
    pub fn id(self) -> &'static str { PAGES[self as usize].1 }
    pub fn name(self) -> String { t(PAGES[self as usize].3) }
}

/// One page. It is made when the window opens and lives as long as it; it is written only while it shows.
pub trait Page {
    fn show(&mut self, ui: &mut Ui, ctx: &mut Ctx);
    fn opened(&mut self, _ctx: &mut Ctx) {}
    fn closed(&mut self, _ctx: &mut Ctx) {}
}
/// Something over the pages.
pub trait Overlay {
    /// One frame of it; false: it is closed and dropped. `ctx.front` is false while another lies over it.
    fn show(&mut self, ui: &mut Ui, ctx: &mut Ctx) -> bool;
    /// It fills the window (the page under it is not written then); false: a dialog.
    fn covers(&self) -> bool { true }
    /// The window is asked to close; false keeps it, and the next frames ask the user.
    fn closing(&mut self, _ui: &mut Ui, _ctx: &mut Ctx) -> bool { true }
    /// The window was minimised: nothing goes on (a player pauses).
    fn hidden(&mut self) {}
}

/// What the program was started with, or another start of it handed over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args { pub page: Option<PageId>, pub edit: Option<PathBuf>, pub share: Vec<PathBuf>, pub play: Option<PathBuf> }
impl Args {
    pub fn parse(args: &[String]) -> Args {
        let mut a = Args::default();
        let mut i = args.iter().peekable();
        while let Some(arg) = i.next() {
            let mut next = || i.next_if(|n| !n.starts_with("--")).cloned();
            match arg.as_str() {
                "--page" => a.page = next().and_then(|p| PageId::parse(&p)),
                "--edit" => a.edit = next().map(PathBuf::from),
                "--share" => while let Some(f) = next() { a.share.push(f.into()); },
                "--play" => a.play = next().map(PathBuf::from),
                // A file opened with Kairos.
                f if !f.starts_with("--") && kairos_core::library::kind_of(Path::new(f)).is_some() => a.play = Some(f.into()),
                _ => {}
            }
        }
        a
    }
}

enum Ask { Go(PageId), Play(PathBuf), Edit(PathBuf), Share(Vec<PathBuf>), Over(Box<dyn Overlay>) }

pub struct Ctx {
    /// Changed in place; call `saved()` after a change.
    pub settings: Settings,
    pub engine: EngineLink,
    /// The clips folder's content, kept up to date while something shows it.
    pub clips: Clips,
    pub waker: Waker,
    /// The window opened for the first time on this PC.
    pub first_run: bool,
    /// False: something else lies over what is written now (keys are not for it).
    pub front: bool,
    /// See `demo()`.
    #[cfg(debug_assertions)]
    demo: bool,
    asks: Vec<Ask>,
    dirty: bool,
    save_at: Option<f64>,
    first_frame: bool,
    bag: HashMap<TypeId, Box<dyn Any>>,
}
impl Ctx {
    pub fn new(settings: Settings, first_run: bool, waker: Waker, demo: bool) -> Ctx {
        Ctx { engine: EngineLink::new(waker.clone(), demo), clips: Clips::new(waker.clone(), demo), settings, waker, first_run, front: true, #[cfg(debug_assertions)] demo, asks: vec![], dirty: false, save_at: None, first_frame: !demo, bag: HashMap::new() }
    }
    /// Made-up data for a picture of the page: no engine, no files, no threads. Never so in a release: the compiler leaves all of it out.
    pub fn demo(&self) -> bool { #[cfg(debug_assertions)] { self.demo } #[cfg(not(debug_assertions))] { false } }
    /// The settings were changed: they are written, and the engine told, once nothing changed for 300 ms.
    pub fn saved(&mut self) { self.dirty = true; self.save_at = None; }
    /// Volumes and mutes while a slider moves; nothing is written.
    pub fn live(&mut self, rows: Vec<kairos_core::ipc::LiveRow>) { self.engine.send(kairos_core::ipc::Request::Live { rows }); }
    pub fn go(&mut self, page: PageId) { self.asks.push(Ask::Go(page)); }
    /// A clip in the player, a screenshot in the picture viewer.
    pub fn open_player(&mut self, path: impl Into<PathBuf>) { self.asks.push(Ask::Play(path.into())); }
    pub fn open_editor(&mut self, path: impl Into<PathBuf>) { self.asks.push(Ask::Edit(path.into())); }
    pub fn open_share(&mut self, paths: Vec<PathBuf>) { if !paths.is_empty() { self.asks.push(Ask::Share(paths)); } }
    /// Anything else over the pages.
    pub fn open(&mut self, o: Box<dyn Overlay>) { self.asks.push(Ask::Over(o)); }
    /// Something of the program's own kept between pages (one of each type): take it, use it, `put` it back.
    pub fn take<T: Default + 'static>(&mut self) -> T { self.bag.remove(&TypeId::of::<T>()).and_then(|b| b.downcast().ok()).map(|b| *b).unwrap_or_default() }
    pub fn put<T: 'static>(&mut self, v: T) { self.bag.insert(TypeId::of::<T>(), Box::new(v)); }

    /// Writes what waits now.
    fn flush(&mut self) {
        self.save_at = None;
        if !std::mem::take(&mut self.dirty) || self.demo() { return; }
        self.settings.normalize();
        self.engine.save(&self.settings);
    }
    fn quiet(&mut self, ui: &mut Ui) {
        if !self.dirty { return; }
        let at = *self.save_at.get_or_insert(ui.time() + 0.3);
        let left = at - ui.time();
        if left <= 0.0 { self.flush(); } else { ui.repaint_after((left * 1000.0) as u32 + 5); }
    }
}

/// Work on a thread of its own whose result a page takes when it is there.
pub struct Task<T>(Option<Arc<Mutex<Option<T>>>>);
impl<T> Default for Task<T> { fn default() -> Self { Task(None) } }
impl<T: Send + 'static> Task<T> {
    pub fn run(waker: &Waker, f: impl FnOnce() -> T + Send + 'static) -> Task<T> {
        let slot = Arc::new(Mutex::new(None));
        let (s, w) = (slot.clone(), waker.clone());
        let work = move || {
            kairos_win::com(true);
            let v = f();
            *s.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
            drop(s);
            w.wake();
        };
        let started = std::thread::Builder::new().name("task".into()).spawn(work).is_ok();
        Task(started.then_some(slot))
    }
    pub fn busy(&self) -> bool { self.0.is_some() }
    /// The result, once. A thread that failed gives nothing and is not busy any more.
    pub fn take(&mut self) -> Option<T> {
        let slot = self.0.as_ref()?;
        let gone = Arc::strong_count(slot) == 1;
        let v = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        if v.is_some() || gone { self.0 = None; }
        v
    }
}

/// Free room at the end of a page's first line: the window's own buttons stand there.
pub const CAPTION: f32 = 146.0;
/// A page's first line: its name, then what `more` adds. It also moves the window.
#[track_caller]
pub fn page_head<R>(ui: &mut Ui, title: &str, more: impl FnOnce(&mut Ui) -> R) -> R {
    let end = if ui.window().fullscreen { 0.0 } else { CAPTION - 24.0 };
    ui.row(lay().h(56.0).gap(14.0).pads(4.0, 8.0, end, 0.0).drag_window(), |ui| {
        ui.text(Text::new(title).size(26.0).bold());
        more(ui)
    })
}
/// The usual settings page: its name, then a column of cards that scrolls.
pub fn page_body(ui: &mut Ui, page: PageId, f: impl FnOnce(&mut Ui)) {
    page_head(ui, &page.name(), |_| {});
    ui.scroll_id(Id::new(("page", page)), lay().grow().align(Align::Center).pads(4.0, 6.0, 12.0, 28.0), |ui| ui.col(lay().wide().max_w(860.0).gap(12.0), f));
}
/// "34 MB", "1.2 GB".
pub fn size_words(bytes: u64) -> String {
    const GB: f64 = (1u64 << 30) as f64;
    if bytes as f64 >= GB { format!("{:.1} {}", bytes as f64 / GB, t("unit.gb")) } else if bytes >= 1 << 20 { format!("{} {}", bytes >> 20, t("unit.mb")) } else { format!("{} {}", bytes.div_ceil(1024), t("unit.kb")) }
}

pub struct Shell { pub ctx: Ctx, pages: Vec<Box<dyn Page>>, page: PageId, overlays: Vec<Box<dyn Overlay>>, look: kairos_core::settings::Appearance, started: bool }

impl Shell {
    pub fn new(ui: &mut Ui, ctx: Ctx, args: Args, page: PageId) -> Shell {
        let look = ctx.settings.appearance.clone();
        ui.theme = Theme::from(&look);
        let mut s = Shell { ctx, pages: PAGES.iter().map(|p| pages::make(p.0)).collect(), page, overlays: vec![], look, started: false };
        if s.ctx.first_run { s.overlays.push(crate::welcome::open()); }
        // The page is the one it was made with: going there would shut the welcome.
        s.told(Args { page: None, ..args });
        s
    }
    /// Does what a command line asks.
    pub fn told(&mut self, a: Args) {
        if let Some(p) = a.page { self.ctx.go(p); }
        if let Some(f) = a.play { self.ctx.open_player(f); }
        if !a.share.is_empty() { self.ctx.open_share(a.share); }
        if let Some(f) = a.edit { self.ctx.open_editor(f); }
    }

    fn go(&mut self, to: PageId) {
        if self.started && to == self.page { return; }
        if self.started { self.pages[self.page as usize].closed(&mut self.ctx); }
        self.started = true;
        self.page = to;
        self.pages[to as usize].opened(&mut self.ctx);
    }
    fn answer_asks(&mut self, ui: &mut Ui) {
        while !self.ctx.asks.is_empty() {
            for a in std::mem::take(&mut self.ctx.asks) {
                match a {
                    Ask::Go(p) => { self.overlays.retain(|o| !o.covers()); self.go(p); }
                    Ask::Play(f) => {
                        let o = if kairos_core::library::kind_of(&f) == Some(kairos_core::library::Kind::Picture) { crate::picture::open(f) } else { crate::player::open(f) };
                        self.overlays.push(o);
                    }
                    Ask::Edit(f) => match crate::editor::open(f, &self.ctx) { Some(o) => self.overlays.push(o), None => ui.toast(Toast::bad(t("error.generic"))) },
                    Ask::Share(files) => { let o = share::open(files, &mut self.ctx); self.overlays.push(o); }
                    Ask::Over(o) => self.overlays.push(o),
                }
            }
        }
    }
    fn look(&mut self, ui: &mut Ui) {
        if self.ctx.settings.appearance != self.look { self.look = self.ctx.settings.appearance.clone(); ui.theme = Theme::from(&self.look); ui.repaint(); }
        if self.ctx.settings.general.language != text::language() { text::set_language(&self.ctx.settings.general.language); ui.language_changed(); }
    }
    fn keys(&mut self, ui: &mut Ui) {
        for (n, p) in PAGES.iter().enumerate().take(9) { if ui.take_key(b'1' as u16 + n as u16, Mods::CTRL) { self.go(p.0); } }
        let by = ui.take_key(vk::TAB, Mods::CTRL) as i32 - ui.take_key(vk::TAB, Mods::CTRL_SHIFT) as i32;
        if by != 0 { self.go(PAGES[(self.page as i32 + by).rem_euclid(PAGES.len() as i32) as usize].0); }
        if ui.take_key(b'W' as u16, Mods::CTRL) { ui.command(Cmd::Close); }
    }

    fn side_bar(&mut self, ui: &mut Ui, narrow: bool) {
        let bg = ui.theme.nav_bg;
        let wide = ui.anim(Id::new("side"), if narrow { 62.0 } else { 208.0 }, 200.0);
        let icons_only = wide < 130.0;
        // The list keeps room for its focus ring inside its own clip.
        ui.col(lay().w(wide).tall().pad_xy(5.0, 8.0).radius(24.0).bg(bg).clip(), |ui| {
            ui.row(lay().h(47.0).pads(if icons_only { 0.0 } else { 15.0 }, 0.0, 0.0, 3.0).justify(if icons_only { Justify::Center } else { Justify::Start }).drag_window(), |ui| {
                if !icons_only { ui.wordmark(27.0); return; }
                // Only its round mark, where there is no room for the letters.
                let c = ui.theme.accent_text;
                ui.canvas(lay().size(24.0, 24.0), Sense::NONE, |p, _| {
                    let m = p.rect().center();
                    for n in 0..3 { p.arc(m, 9.5, n as f32 / 3.0 + 0.04, 0.25, 2.6, c); }
                    p.circle(m, 4.0, c);
                });
            });
            ui.scroll(lay().grow().pad(3.0), |ui| {
                let y = ui.spring(Id::new("nav-pill"), self.page as usize as f32 * 40.0);
                let accent = ui.theme.accent;
                let mut to = None;
                ui.stack(lay(), |ui| {
                    ui.canvas(lay().over(), Sense::NONE, |p, _| { let w = p.size().x; p.fill(rect(0.0, y, w, 36.0), 18.0, accent); });
                    ui.col(lay().wide().gap(4.0), |ui| for (id, _, icon, name) in PAGES {
                        let label = t(name);
                        let r = ui.key(id, |ui| self.nav_item(ui, id, icon, &label, icons_only));
                        ui.name(r.id, &label, Role::Choice);
                        if icons_only { r.tip(ui, label); }
                        if r.clicked { to = Some(id); }
                    });
                });
                match to {
                    // The page itself again, from whatever was open in it.
                    Some(to) if to == self.page => if to == PageId::Gaming { self.pages[to as usize].closed(&mut self.ctx); self.pages[to as usize].opened(&mut self.ctx); }
                    Some(to) => self.go(to),
                    None => {}
                }
            });
            ui.col(lay().pad_xy(3.0, 0.0), |ui| share::foot(ui, &mut self.ctx, icons_only));
        });
    }
    fn nav_item(&self, ui: &mut Ui, id: PageId, icon: &str, label: &str, icons_only: bool) -> Response {
        let on = ui.anim(Id::new(("nav", id)), (self.page == id) as u8 as f32, 160.0);
        let l = lay().h(36.0).radius(18.0).pad_xy(13.0, 0.0).gap(11.0);
        ui.sensed_row(l, Sense::CLICK | Sense::FOCUS, |ui, r| {
            let h = ui.fade(r.id.with("h"), r.hovered);
            let ink = ui.theme.text2.mix(ui.theme.text, h).mix(ui.theme.on_accent, on);
            let bg = ui.theme.hover_fill.fade(h * (1.0 - on));
            ui.under(|p| { let r = p.rect(); p.fill(r, 18.0, bg); });
            ui.icon(icon, 20.0, ink);
            if !icons_only { ui.text_in(Text::new(label).size(13.5).medium().color(ink), lay().grow()); }
            // The Status page's dot: what the recorder does, seen from every page.
            if id == PageId::Status && self.page != id && let Some(c) = pages::status::dot(&self.ctx, &ui.theme) {
                let l = if icons_only { lay().size(7.0, 7.0).float(Align::End, Align::Start).shift(-9.0, 7.0) } else { lay().size(8.0, 8.0) };
                ui.canvas(l, Sense::NONE, |p, _| { let m = p.rect(); p.circle(m.center(), m.w / 2.0, c); });
            }
        })
    }
}

impl App for Shell {
    fn frame(&mut self, ui: &mut Ui) {
        if !self.started { let p = self.page; self.go(p); }
        if self.ctx.first_frame { self.ctx.first_frame = false; crate::instance::claim(ui.window().handle()); }
        self.ctx.engine.frame(ui);
        self.ctx.clips.writing(self.ctx.engine.status().and_then(|s| s.recording_file.as_deref()));
        self.ctx.clips.frame(ui);
        if self.ctx.engine.save_failed() { ui.toast(Toast::bad(t("bar.notSaved"))); }
        if let Some(n) = ui.toast_action().and_then(|c| c.checked_sub(crate::clips::UNDO_CODE)) { self.ctx.clips.undo(n); }
        self.look(ui);
        self.answer_asks(ui);
        let covered = self.overlays.iter().rposition(|o| o.covers());
        if covered.is_none() && !self.overlays.iter().any(|o| !o.covers()) { self.keys(ui); }
        self.ctx.front = self.overlays.is_empty();
        if covered.is_none() {
            let full = ui.window().fullscreen;
            if full { ui.command(Cmd::Fullscreen(false)); }
            let narrow = ui.size().x < 900.0;
            ui.stack(lay().fill(), |ui| {
                ui.row(lay().fill().align(Align::Stretch), |ui| {
                    ui.col(lay().pads(10.0, 10.0, 0.0, 10.0), |ui| self.side_bar(ui, narrow));
                    ui.key(self.page, |ui| ui.col(lay().grow().pads(20.0, 0.0, 14.0, 0.0), |ui| self.pages[self.page as usize].show(ui, &mut self.ctx)));
                });
                ui.row(lay().float(Align::End, Align::Start), |ui| ui.caption_buttons());
            });
        }
        let mut over = std::mem::take(&mut self.overlays);
        let last = over.len().wrapping_sub(1);
        let mut n = 0;
        over.retain_mut(|o| {
            let (at, shown) = (n, covered.is_none_or(|c| n >= c));
            n += 1;
            self.ctx.front = at == last;
            // One that is covered whole still hears that it is not in front (a player stops).
            if !shown { return true; }
            ui.key(("over", at), |ui| o.show(ui, &mut self.ctx))
        });
        // What was opened meanwhile lies on top.
        over.append(&mut self.overlays);
        if over.len() != last.wrapping_add(1) { ui.repaint(); }
        self.overlays = over;
        if !self.ctx.asks.is_empty() { ui.repaint(); }
        self.ctx.quiet(ui);
    }
    fn woken(&mut self, _ui: &mut Ui) { self.ctx.engine.poll(); self.ctx.clips.poll(); }
    fn closing(&mut self, ui: &mut Ui) -> bool {
        for o in self.overlays.iter_mut().rev() { if !o.closing(ui, &mut self.ctx) { return false; } }
        if !share::closing(ui, &mut self.ctx) { return false; }
        self.pages[self.page as usize].closed(&mut self.ctx);
        self.ctx.flush();
        if !self.ctx.demo() { Memory { placement: ui.window().placement, page: self.page }.save(); }
        // Players and threads of theirs end before the window's device does.
        self.overlays.clear();
        true
    }
    fn message(&mut self, _hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        if msg == WM_SIZE && w.0 as u32 == SIZE_MINIMIZED { for o in &mut self.overlays { o.hidden(); } }
        let args = crate::instance::received(msg, l)?;
        self.told(Args::parse(&args));
        self.ctx.waker.wake();
        Some(LRESULT(1))
    }
}

/// Where the window stood and what it showed.
#[derive(Clone, Copy, Debug)]
pub struct Memory { pub placement: Placement, pub page: PageId }
impl Memory {
    fn file() -> PathBuf { paths::local().join("window.txt") }
    pub fn load() -> Option<Memory> {
        let s = std::fs::read_to_string(Self::file()).ok()?;
        let mut w = s.split_whitespace();
        let mut n = || w.next()?.parse::<i32>().ok();
        let placement = Placement { x: n()?, y: n()?, w: n()?, h: n()?, maximized: n()? != 0 };
        Some(Memory { placement, page: w.next().and_then(PageId::parse).unwrap_or(PageId::Status) })
    }
    fn save(&self) {
        let p = &self.placement;
        let _ = std::fs::create_dir_all(paths::local());
        if let Err(e) = std::fs::write(Self::file(), format!("{} {} {} {} {} {}", p.x, p.y, p.w, p.h, p.maximized as u8, self.page.id())) { warn!("window place: {e}"); }
    }
}
/// The window's name in the task bar.
pub const TITLE: &str = info::NAME;
