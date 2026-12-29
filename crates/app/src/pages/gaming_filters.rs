//! The games that have filters: the warning first, then a switch, and the looks on a picture of the game to pick from.
//! Whatever reads or writes a game's folder runs on threads; what they find is taken in the next frame.
use crate::pages::parts::*;
use crate::shell::{Ctx, Task};
use kairos_core::settings::*;
use kairos_core::text::{ltr, t};
use kairos_core::warn;
use kairos_gaming::filters::{self, Guard, Look, Refused, State, Tab, Values, picture, preview};
use kairos_gaming::steam;
use kairos_uikit::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn name(g: &FilteredGame) -> String { ltr(if g.label.is_empty() { Path::new(&g.exe).file_stem().and_then(|s| s.to_str()).unwrap_or(&g.exe) } else { &g.label }) }
fn on_disk(ctx: &Ctx, exe: &str) -> Task<Found> {
    let exe = PathBuf::from(exe);
    Task::run(&ctx.waker, move || Found { state: filters::state(&exe), guard: if exe.is_file() { filters::guard(&exe, None) } else { Guard::Free } })
}

struct Found { state: State, guard: Guard }
/// What a game's line knows besides the settings.
#[derive(Default)]
struct Row { found: Option<Found>, look: Task<Found>, putting: Task<(Result<(), Refused>, bool)>, taking: Task<std::io::Result<bool>>, restart: bool, writing: Task<()>, written: Option<Values> }

/// A picture's pixels, shared with the thread that draws the looks on them.
struct Picture { w: usize, h: usize, bgra: Vec<u8> }
impl Picture {
    fn image(&self) -> Option<Image> { Image::from_bgra(self.w as u32, self.h as u32, self.bgra.clone()) }
    fn through(&self, v: Values) -> Picture { Picture { w: self.w, h: self.h, bgra: preview::apply(&self.bgra, self.w, self.h, v) } }
    /// A quarter as wide: a sixteenth of the work for each small one.
    fn quarter(&self) -> Picture {
        let (w, h) = ((self.w / 4).max(1), (self.h / 4).max(1));
        let mut bgra = Vec::with_capacity(w * h * 4);
        for y in 0..h { for x in 0..w { for c in 0..4 {
            let sum: u32 = (0..16).map(|i| self.bgra.get(((y * 4 + i / 4).min(self.h - 1) * self.w + (x * 4 + i % 4).min(self.w - 1)) * 4 + c).copied().unwrap_or(0) as u32).sum();
            bgra.push((sum / 16) as u8);
        } } }
        Picture { w, h, bgra }
    }
}
type Whole = (Look, u32, Picture);
type Small = (u32, Vec<(Look, Picture)>);
/// The open game's gallery.
struct Gallery {
    exe: String, tab: Tab, split: f32,
    finding: Task<(Picture, picture::From)>, from: picture::From,
    whole: Option<Arc<Picture>>, small: Option<Arc<Picture>>,
    before: Option<Image>, before_small: Option<Image>,
    after: Option<(Look, u32, Image)>, big: Task<Whole>,
    tiles: HashMap<Look, Image>, tiles_at: Option<u32>, tiling: Task<Small>,
}

#[derive(Default)]
pub struct Filters { open: Option<String>, rows: HashMap<String, Row>, gallery: Option<Gallery>, started: bool }

const WIDE: usize = 960;

impl Filters {
    /// The game just put on the list shows open.
    pub fn added(&mut self, exe: &Path) { self.open = Some(exe.to_string_lossy().into_owned()); }

    pub fn show(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        if !std::mem::replace(&mut self.started, true) && self.open.is_none() { self.open = ctx.settings.filters.games.first().map(|g| g.exe.clone()); }
        if ctx.settings.filters.games.is_empty() {
            ui.card_in(lay().h(280.0), |ui| ui.empty("sparkle", &t("gaming.noGames"), &t("filters.about"), |_| {}));
        } else {
            let games: Vec<String> = ctx.settings.filters.games.iter().map(|g| g.exe.clone()).collect();
            ui.card_in(lay().gap(10.0), |ui| for exe in games { ui.key(&exe, |ui| self.game(ui, ctx, &exe)); });
        }
        ui.card(|ui| {
            let keys: Vec<(u32, String)> = [(0x91, "Scroll Lock"), (0x13, "Pause"), (0x2D, "Insert"), (0x24, "Home"), (0x23, "End")].map(|k| (k.0, ltr(k.1))).into();
            let mut key = ctx.settings.filters.toggle_key;
            let mut keys = keys;
            if !keys.iter().any(|k| k.0 == key) { keys.push((key, ltr(&kairos_core::keys::name(key as u8)))); }
            if choose(ui, &t("filters.key"), &t("filters.keyTip"), &mut key, &keys, 170.0) {
                ctx.settings.filters.toggle_key = key;
                for g in ctx.settings.filters.games.iter().filter(|g| g.on) { if let Err(e) = filters::set_key(Path::new(&g.exe), key) { warn!("filters: key: {e}"); } }
                ctx.saved();
            }
        });
    }

    /// What this row's threads brought.
    fn frame(&mut self, ctx: &mut Ctx, exe: &str) {
        let row = self.rows.entry(exe.into()).or_default();
        if row.found.is_none() && !row.look.busy() {
            if ctx.demo() { let guard = if exe.contains("elden") { Guard::AntiCheat } else { Guard::Free }; row.found = Some(Found { state: if exe.contains("taken") { State::Taken(vec![]) } else { State::On }, guard }); } else { row.look = on_disk(ctx, exe); }
        }
        if let Some(f) = row.look.take() { row.found = Some(f); }
        // An anti-cheat came with an update of the game: the yes given before did not mean it. Out, and asked again.
        let news = !ctx.demo() && row.found.as_ref().is_some_and(|f| f.guard == Guard::AntiCheat) && !row.putting.busy() && !row.taking.busy();
        if news && let Some(g) = ctx.settings.filters.games.iter_mut().find(|g| g.exe == exe && g.confirmed && !g.anti_cheat) {
            (g.confirmed, g.on) = (false, false);
            let p = PathBuf::from(exe);
            row.taking = Task::run(&ctx.waker, move || filters::remove(&p));
            ctx.saved();
        }
        let Some(g) = ctx.settings.filters.games.iter_mut().find(|g| g.exe == exe) else { return };
        let mut changed = false;
        if let Some((r, running)) = row.putting.take() {
            let mut guard = row.found.as_ref().map_or(Guard::Free, |f| f.guard);
            let state = match r {
                Ok(()) => { g.on = true; g.first_on.get_or_insert_with(|| SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)); row.restart = running; State::On }
                Err(e) => {
                    warn!("filters: not in: {e:?}");
                    g.on = false;
                    match e { Refused::Missing => State::Missing, Refused::Online => State::Online, Refused::AntiCheat => { guard = Guard::AntiCheat; State::Off } Refused::Vulkan => State::Vulkan, Refused::Taken => State::Taken(vec![]), Refused::Protected | Refused::Failed(_) => State::Protected }
                }
            };
            changed = true;
            row.found = Some(Found { state, guard });
        }
        if let Some(r) = row.taking.take() { if let Err(e) = r { warn!("filters: not all out: {e}"); } row.restart = false; row.look = on_disk(ctx, exe); }
        if changed { ctx.saved(); }
    }
    fn put(&mut self, ctx: &mut Ctx, exe: &str) {
        let (Some(g), key) = (ctx.settings.filters.games.iter().find(|g| g.exe == exe).cloned(), ctx.settings.filters.toggle_key) else { return };
        if ctx.demo() { return; }
        let row = self.rows.entry(exe.into()).or_default();
        if row.putting.busy() { return; }
        // The look first: an install keeps the one already there.
        row.putting = Task::run(&ctx.waker, move || { let p = PathBuf::from(&g.exe); let running = filters::is_running(&p); let r = filters::install(&g, key).and_then(|()| filters::set_look(&p, Values::of_game(&g)).map_err(Into::into)); (r, running) });
    }
    /// The running game reads a look again at once: written as it changes, one after another, the last one always.
    fn write(&mut self, ctx: &Ctx, exe: &str) {
        let Some(g) = ctx.settings.filters.games.iter().find(|g| g.exe == exe && g.on) else { return };
        let row = self.rows.entry(exe.into()).or_default();
        let v = Values::of_game(g);
        let _ = row.writing.take();
        if row.written.is_none() { row.written = Some(v); return; }
        if row.written == Some(v) || row.writing.busy() || ctx.demo() { return; }
        row.written = Some(v);
        let p = PathBuf::from(exe);
        row.writing = Task::run(&ctx.waker, move || { if let Err(e) = filters::set_look(&p, v) { warn!("filters: look: {e}"); } });
    }

    fn game(&mut self, ui: &mut Ui, ctx: &mut Ctx, exe: &str) {
        self.frame(ctx, exe);
        let Some(g) = ctx.settings.filters.games.iter().find(|g| g.exe == exe).cloned() else { return };
        let row = self.rows.entry(exe.into()).or_default();
        let busy = row.putting.busy() || row.taking.busy();
        let (state, guard, restart) = (row.found.as_ref().map(|f| f.state.clone()), row.found.as_ref().map_or(Guard::Free, |f| f.guard), row.restart);
        // Known online games stay off, whatever was chosen before.
        let refused = match &state { Some(State::Missing) => "filters.missing", Some(State::Online) => "filters.online", _ if !g.confirmed => "", Some(State::Vulkan) => "filters.vulkan", Some(State::Protected) => "filters.protected", Some(State::Taken(_)) if !g.take_over => "filters.taken", _ => "" };
        let asks = refused.is_empty() && !g.confirmed && state.is_some();
        let can = refused.is_empty() && g.confirmed && state.is_some();
        let open = can && self.open.as_deref() == Some(exe);
        let (mut confirm, mut over, mut turn, mut gone, mut fold) = (false, false, None, false, false);
        let bg = ui.theme.box_fill;
        ui.col(lay().pads(12.0, 10.0, 10.0, 10.0).gap(12.0).radius(18.0).bg(bg), |ui| {
            ui.row(lay().gap(14.0), |ui| {
                game_picture(ui, g.picture.as_deref().map(Path::new), 92.0);
                ui.col(lay().grow().gap(2.0), |ui| {
                    ui.text(Text::new(name(&g)).size(14.0).semi());
                    let note = if !refused.is_empty() { refused } else if restart && g.on { "filters.restart" } else { "" };
                    let c = if refused.is_empty() { ui.theme.warning } else { ui.theme.text2 };
                    if !note.is_empty() { ui.text(Text::new(t(note)).size(12.0).color(c).wrap()); }
                });
                if busy || state.is_none() { let c = ui.theme.accent; ui.spinner(20.0, c); }
                if can { let mut on = g.on; let r = ui.enabled(!busy, |ui| ui.toggle(&mut on)); ui.name(r.id, &name(&g), Role::Toggle); if r.changed { turn = Some(on); } }
                if can && ui.icon_toggle(if open { "caret-up" } else { "caret-down" }, &t("filters.pick"), 34.0, open).clicked { fold = true; }
                if ui.icon_toggle("x", &t("capture.removeApp"), 34.0, false).clicked { gone = true; }
            });
            if asks {
                let bad = guard == Guard::AntiCheat;
                let ink = if bad { ui.theme.danger } else { ui.theme.warning };
                ui.row(lay().pads(14.0, 10.0, 10.0, 10.0).gap(12.0).radius(14.0).bg(ink.fade(0.13)), |ui| {
                    ui.icon(if bad { "warning-circle" } else { "warning" }, 20.0, ink);
                    let words = Text::new(t(if bad { "filters.confirmAntiCheat" } else { "filters.confirm" })).wrap();
                    ui.text_in(if bad { words.color(ink) } else { words }, lay().grow());
                    confirm = Button::new(&t("filters.turnOn")).kind(if bad { Kind::Danger } else { Kind::Accent }).busy(busy).show(ui).clicked;
                });
            }
            if refused == "filters.taken" { ui.row(lay(), |ui| over = Button::new(&t("filters.takeOver")).busy(busy).show(ui).clicked); }
            if open { self.gallery(ui, ctx, exe, &g, &mut turn); }
        });
        if fold { self.open = if open { None } else { Some(exe.into()) }; }
        if confirm {
            filters::confirm(&mut ctx.settings, Path::new(exe));
            if let Some(g) = ctx.settings.filters.games.iter_mut().find(|g| g.exe == exe) { g.anti_cheat = guard == Guard::AntiCheat; }
            ctx.saved(); self.open = Some(exe.into()); self.put(ctx, exe); }
        if over { if let Some(g) = ctx.settings.filters.games.iter_mut().find(|g| g.exe == exe) { g.take_over = true; } ctx.saved(); self.put(ctx, exe); }
        match turn {
            Some(true) => self.put(ctx, exe),
            Some(false) => {
                if let Some(g) = ctx.settings.filters.games.iter_mut().find(|g| g.exe == exe) { g.on = false; }
                ctx.saved();
                if !ctx.demo() { let p = PathBuf::from(exe); self.rows.entry(exe.into()).or_default().taking = Task::run(&ctx.waker, move || filters::remove(&p)); }
            }
            None => {}
        }
        if gone {
            filters::take_off(&mut ctx.settings.filters, Path::new(exe));
            self.rows.remove(exe);
            if self.gallery.as_ref().is_some_and(|x| x.exe == exe) { self.gallery = None; }
            ctx.saved();
            return;
        }
        if open { self.write(ctx, exe); }
    }

    fn gallery(&mut self, ui: &mut Ui, ctx: &mut Ctx, exe: &str, g: &FilteredGame, turn: &mut Option<bool>) {
        if self.gallery.as_ref().is_none_or(|x| x.exe != exe) { self.gallery = Some(Gallery::new(ctx, g)); }
        let Some(x) = &mut self.gallery else { return };
        let picked = g.on.then(|| Look::of(&g.look));
        x.frame(ctx, picked, g.strength);
        // A picture of the page shows them all.
        if ctx.demo() { while x.finding.busy() || x.big.busy() || x.tiling.busy() { std::thread::sleep(Duration::from_millis(5)); x.frame(ctx, picked, g.strength); } }
        let mut choose = None;
        ui.row(lay(), |ui| tabs(ui, &mut x.tab, Tab::of(picked), &Tab::ALL.map(|b| if b == Tab::Kairos { "Kairos".to_string() } else { t(b.label()) })));
        ui.row(lay().gap(12.0).align(Align::Start), |ui| {
            ui.col(lay().grow(), |ui| x.compare(ui, picked));
            ui.col(lay().w(176.0).gap(5.0), |ui| for look in x.tab.looks() {
                let label = t(look.map_or("filters.original", Look::label));
                let image = match look { None => x.before_small.clone(), Some(l) => x.tiles.get(l).cloned() };
                let on = *look == picked;
                let r = ui.key(&label, |ui| tile(ui, &label, image.as_ref(), on));
                if r.clicked && !on { choose = Some(*look); }
            });
        });
        let mut changed = false;
        if let Some(s) = ctx.settings.filters.games.iter_mut().find(|g| g.exe == exe) {
            match choose {
                Some(None) => *turn = Some(false),
                Some(Some(l)) => { s.look = l.id().into(); changed = true; if !s.on { *turn = Some(true); } }
                None => {}
            }
            ui.row(lay().gap(14.0).min_h(40.0), |ui| {
                ui.text(Text::new(t("editor.strength")).medium());
                let r = Slider::new(&mut s.strength, 0..=100).default(50).show(ui);
                ui.name(r.id, &t("editor.strength"), Role::Slider);
                changed |= r.settled();
                ui.space(10.0);
                ui.text(Text::new(t("filters.edges")).medium());
                let r = ui.toggle(&mut s.edges);
                ui.name(r.id, &t("filters.edges"), Role::Toggle);
                changed |= r.changed;
            });
        }
        if changed { ctx.saved(); }
    }
}

/// The looks' four groups in one pill, a dot on the one that holds the chosen look.
fn tabs(ui: &mut Ui, tab: &mut Tab, holds: Tab, names: &[String; 4]) {
    let bg = ui.theme.field;
    ui.row(lay().fit_w().h(38.0).pad(3.0).gap(2.0).radius(19.0).bg(bg), |ui| for (b, name) in Tab::ALL.into_iter().zip(names) {
        let on = *tab == b;
        let r = ui.key(name, |ui| ui.sensed_row(lay().fit_w().h(32.0).pad_xy(16.0, 0.0).gap(8.0).center().radius(16.0), Sense::CLICK | Sense::FOCUS, |ui, r| {
            let (k, h) = (ui.fade(r.id.with("on"), on), ui.fade(r.id.with("h"), r.hovered));
            let (accent, ink) = (ui.theme.accent, ui.theme.text2.mix(ui.theme.text, h).mix(ui.theme.on_accent, k));
            let dot = ui.theme.accent_text.mix(ui.theme.on_accent, k);
            ui.under(|p| { let q = p.rect(); p.fill(q, 16.0, accent.fade(k)); });
            ui.text(Text::new(name.as_str()).medium().color(ink));
            if holds == b { ui.canvas(lay().size(6.0, 6.0), Sense::NONE, |p, _| { let c = p.rect().center(); p.circle(c, 3.0, dot); }); }
        }));
        ui.name(r.id, name, Role::Choice);
        if r.clicked { *tab = b; }
    });
}
fn tile(ui: &mut Ui, label: &str, i: Option<&Image>, on: bool) -> Response {
    let r = ui.sensed_row(lay().h(39.0).pads(4.0, 0.0, 10.0, 0.0).gap(10.0).radius(10.0), Sense::CLICK | Sense::FOCUS, |ui, r| {
        let (k, h) = (ui.fade(r.id.with("on"), on), ui.fade(r.id.with("h"), r.hovered));
        let (soft, over, line) = (ui.theme.accent_soft, ui.theme.hover_fill, ui.theme.accent);
        ui.under(|p| { let q = p.rect(); p.fill(q, 10.0, over.fade(h * (1.0 - k))); p.fill(q, 10.0, soft.fade(k)); if k > 0.0 { p.stroke(q, 10.0, 1.5, line.fade(k)); } });
        let back = ui.theme.tile;
        ui.canvas(lay().size(54.0, 31.0), Sense::NONE, |p, _| { let q = p.rect(); match i { Some(i) => p.covered(i, q, 7.0, 1.0), None => p.fill(q, 7.0, back) } });
        let ink = ui.theme.text2.mix(ui.theme.text, k.max(h));
        let words = Text::new(label).size(12.5).color(ink);
        ui.text_in(if on { words.semi() } else { words }, lay().grow());
    });
    ui.name(r.id, label, Role::Choice);
    r
}

impl Gallery {
    fn new(ctx: &Ctx, g: &FilteredGame) -> Gallery {
        let (exe, demo) = (PathBuf::from(&g.exe), ctx.demo());
        let clips = PathBuf::from(&ctx.settings.output.folder);
        let own = kairos_core::names::sanitize(&g.label);
        let mut folders: Vec<PathBuf> = [own.as_str(), &super::stem(&exe)].iter().filter(|n| !n.is_empty()).map(|n| clips.join(n)).collect();
        folders.dedup();
        let (before, art) = (g.first_on.map(|s| UNIX_EPOCH + Duration::from_secs(s)), g.picture.clone().map(PathBuf::from));
        let finding = Task::run(&ctx.waker, move || {
            let (path, from) = if demo { (None, picture::From::None) } else { picture::find(&exe, &folders, steam::folder().as_deref(), before, art.as_deref(), &picture::store_shot) };
            match path.as_deref().and_then(read) { Some(p) => (p, from), None => (Picture { w: WIDE, h: WIDE * 9 / 16, bgra: preview::sample(WIDE, WIDE * 9 / 16) }, picture::From::None) }
        });
        let tab = Tab::of(g.on.then(|| Look::of(&g.look)));
        Gallery { exe: g.exe.clone(), tab, split: 0.5, finding, from: picture::From::None, whole: None, small: None, before: None, before_small: None, after: None, big: Task::default(), tiles: HashMap::new(), tiles_at: None, tiling: Task::default() }
    }
    /// The chosen look drawn whole first, then every look small; one at a time, so a slider being moved never piles work up.
    fn frame(&mut self, ctx: &Ctx, picked: Option<Look>, strength: u32) {
        if let Some((p, from)) = self.finding.take() {
            let small = p.quarter();
            (self.before, self.before_small, self.from) = (p.image(), small.image(), from);
            (self.whole, self.small) = (Some(Arc::new(p)), Some(Arc::new(small)));
        }
        if let Some((l, s, p)) = self.big.take() && let Some(i) = p.image() { self.after = Some((l, s, i)); }
        if let Some((s, all)) = self.tiling.take() { self.tiles = all.into_iter().filter_map(|(l, p)| Some((l, p.image()?))).collect(); self.tiles_at = Some(s); }
        if let (Some(l), Some(w)) = (picked, &self.whole) && !self.big.busy() && self.after.as_ref().is_none_or(|a| (a.0, a.1) != (l, strength)) {
            let w = w.clone();
            self.big = Task::run(&ctx.waker, move || (l, strength, w.through(Values::of(l, strength, false))));
        } else if let Some(s) = &self.small && !self.big.busy() && !self.tiling.busy() && self.tiles_at != Some(strength) {
            let s = s.clone();
            self.tiling = Task::run(&ctx.waker, move || (strength, Look::ALL.iter().map(|l| (*l, s.through(Values::of(*l, strength, false)))).collect()));
        }
    }
    /// The picture as it was and through the look, a line to drag between them: before at the left in every language.
    fn compare(&mut self, ui: &mut Ui, picked: Option<Look>) {
        let id = Id::new("filters compare");
        let r = ui.respond(id, Sense::DRAG | Sense::FOCUS);
        if (r.down || r.drag_ended) && r.rect.w > 1.0 { self.split = (r.local().x / r.rect.w).clamp(0.0, 1.0); }
        if r.focused { for (key, by) in [(vk::LEFT, -0.03), (vk::RIGHT, 0.03)] { if ui.take_key(key, Mods::NONE) { self.split = (self.split + by).clamp(0.0, 1.0); } } }
        let after = picked.and_then(|l| self.after.as_ref().filter(|a| a.0 == l).map(|a| a.2.clone()).or_else(|| self.tiles.get(&l).cloned())).or_else(|| self.before.clone());
        let (before, k, words) = (self.before.clone(), self.split, (t("filters.before"), t("filters.after")));
        ui.canvas_id(id, lay().wide().aspect(16.0 / 9.0).radius(14.0), Sense::DRAG | Sense::FOCUS, |p, r| {
            let b = p.rect();
            let (back, veil, white) = (p.theme().tile, Color(0x99000000), Color::WHITE);
            p.fill(b, 14.0, back);
            let (Some(before), Some(after)) = (&before, &after) else { let c = p.theme().text2; p.icon("image", Rect::around(b.center(), 40.0, 40.0), c); return };
            p.covered(before, b, 14.0, 1.0);
            let x = (b.w * k).round();
            p.clip(rect(x, 0.0, b.w - x, b.h), 0.0, |p| p.covered(after, b, 14.0, 1.0));
            let mut chip = |words: &str, left: bool| {
                let w = p.measure(Text::new(words).size(11.5)).x + 18.0;
                let q = rect(if left { 10.0 } else { b.w - w - 10.0 }, 10.0, w, 22.0);
                p.fill(q, 7.0, veil);
                p.text(q, Text::new(words).size(11.5).center().color(white));
            };
            if x > 70.0 { chip(&words.0, true); }
            if b.w - x > 70.0 { chip(&words.1, false); }
            p.fill(rect(x - 1.0, 0.0, 2.0, b.h), 0.0, white);
            let c = Rect::around(vec2(x.clamp(16.0, b.w - 16.0), b.h / 2.0), 30.0, 30.0);
            p.shadow(c, 15.0, 8.0, 0.35);
            p.fill(if r.hovered || r.down { c.grow(1.5) } else { c }, 16.5, white);
            p.icon("arrows-horizontal", c.shrink(6.0), Color::rgb(0x222222));
        });
        ui.name(id, &t("filters.compare"), Role::Slider);
        ui.space(6.0);
        if self.before.is_some() { ui.caption(&t(self.from.label())); }
    }
}
/// A picture file, or a moment of a clip, no wider than the looks are drawn.
fn read(p: &Path) -> Option<Picture> {
    if picture::is_video(p) {
        kairos_media::startup().ok()?;
        let i = kairos_media::thumbnail(p, 2 * kairos_core::packet::SECOND, WIDE as u32);
        kairos_media::shutdown();
        let i = i.inspect_err(|e| warn!("filters: picture: {e}")).ok()?;
        return Some(Picture { w: i.width as usize, h: i.height as usize, bgra: i.pixels });
    }
    decode(p, WIDE as u32).ok().filter(|p| p.w > 1 && p.h > 1).map(|p| Picture { w: p.w as usize, h: p.h as usize, bgra: p.bgra })
}
