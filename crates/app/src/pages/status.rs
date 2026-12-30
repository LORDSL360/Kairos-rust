//! The first page: whether Kairos is ready, what to press, and the last thing it saved.
use crate::clips;
use crate::shell::{Ctx, Page, PageId, page_head, size_words};
use kairos_core::ipc::{Request, Status};
use kairos_core::library::{Item, Kind};
use kairos_core::text::{duration, ltr, t, tf};
use kairos_uikit::{Kind as Look, *};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

#[derive(Default)]
struct Here { stamp: u64, last: Option<Item>, only_one: bool, seen: Option<String>, menu: bool }
pub fn page() -> Box<dyn Page> { Box::<Here>::default() }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Is { Unknown, Offline, Error, Starting, Paused, Off, Waiting, Active }
fn state(ctx: &Ctx) -> Is {
    let Some(s) = ctx.engine.status() else { return if ctx.engine.known() { Is::Offline } else { Is::Unknown } };
    if s.replay { Is::Active } else if s.error.is_some() && !s.recording && !s.paused && !s.waiting_for_game { Is::Error } else if !ctx.settings.replay.enabled { Is::Off } else if s.paused { Is::Paused } else if s.waiting_for_game { Is::Waiting } else { Is::Starting }
}
fn colour(is: Is, th: &Theme) -> Color { match is { Is::Active => th.success, Is::Error | Is::Offline => th.danger, Is::Paused | Is::Starting => th.warning, Is::Waiting | Is::Off | Is::Unknown => th.idle } }
/// The side bar's dot, when there is something to know: recording, trouble, a pause.
pub fn dot(ctx: &Ctx, th: &Theme) -> Option<Color> {
    // It does not run at all.
    let Some(s) = ctx.engine.status() else { return ctx.engine.known().then_some(th.danger) };
    if s.recording { return Some(th.danger); }
    let is = state(ctx);
    matches!(is, Is::Error | Is::Paused | Is::Active).then(|| colour(is, th))
}

impl Page for Here {
    fn opened(&mut self, ctx: &mut Ctx) { ctx.engine.look_every(1000, true); }
    fn closed(&mut self, ctx: &mut Ctx) { ctx.engine.look_every(4000, false); }
    fn show(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        self.find_last(ctx);
        page_head(ui, &t("nav.status"), |ui| { ui.spacer(); if let Some(s) = ctx.engine.status() { encoder_badge(ui, s); } });
        ui.col(lay().grow().gap(12.0).pads(0.0, 8.0, 6.0, 16.0), |ui| {
            crate::share::cards(ui, ctx);
            notices(ui, ctx);
            self.hero(ui, ctx);
            self.actions(ui, ctx);
            numbers(ui, ctx);
        });
    }
}

impl Here {
    /// The newest clip or screenshot: the recorder's own word first, as it is there before the folder was read.
    fn find_last(&mut self, ctx: &mut Ctx) {
        let folder = ctx.settings.clips();
        ctx.clips.watch(&folder);
        let said = ctx.engine.status().and_then(|s| s.last_clip.clone());
        if self.stamp == ctx.clips.stamp() && self.seen == said && (self.stamp != 0 || self.last.is_some()) { return; }
        (self.stamp, self.seen) = (ctx.clips.stamp(), said);
        let items = ctx.clips.items();
        self.only_one = items.iter().filter(|i| i.kind == Kind::Video).count() == 1;
        self.last = items.first().cloned();
        if !ctx.clips.ready() || self.last.is_none() { self.last = self.seen.as_ref().and_then(|p| clips::item_of(Path::new(p))).or(self.last.take()); }
    }

    fn hero(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        let (back, stroke) = (ui.theme.hero, ui.theme.stroke);
        let last = self.last.clone();
        ui.stack(lay().grow().min_h(150.0).radius(24.0).clip().bg(back).stroke(stroke, 1.0), |ui| {
            let mut open = false;
            if let Some(i) = &last {
                let item = i.clone();
                let r = ui.sensed_col(lay().over(), Sense::CLICK, |ui, r| {
                    let zoom = 1.0 + 0.02 * ui.anim(r.id.with("z"), r.hovered as u8 as f32, 260.0);
                    Thumb::new(("hero", &item.path, item.time, item.size)).lay(lay().over()).radius(24.0).icon("film-strip").zoom(zoom).show(ui, { let i = item.clone(); move || big(&i) });
                });
                open = r.clicked;
                let hover = ui.fade(r.id.with("play"), r.hovered);
                if i.kind == Kind::Video {
                    let (disc, ink) = (ui.theme.seek_tip, ui.theme.on_video);
                    ui.canvas(lay().size(72.0, 72.0).float(Align::Center, Align::Center).fade(0.55 + 0.45 * hover).zoom(0.94 + 0.06 * hover), Sense::NONE, |p, _| {
                        let c = p.rect().center();
                        p.circle(c, 34.0, disc);
                        p.icon("play", Rect::around(c + vec2(1.5, 0.0), 30.0, 30.0), ink);
                    });
                }
            } else {
                let (ring, ink) = (ui.theme.choice_fill, ui.theme.text2);
                ui.col(lay().over().center().gap(12.0).pads(24.0, 0.0, 24.0, 60.0), |ui| {
                    ui.canvas(lay().size(84.0, 84.0), Sense::NONE, |p, _| { let c = p.rect().center(); p.circle(c, 42.0, ring); p.icon_as("film-strip", Rect::around(c, 40.0, 40.0), ink, true); });
                    let key = &ctx.settings.hotkeys.save;
                    ui.text(Text::new(if key.is_empty() { t("clips.emptyNoKey") } else { tf("clips.empty", &[&ltr(key)]) }).size(14.0).muted().center().wrap());
                });
            }
            // Under the words, so they read over any picture.
            let shade = if last.is_some() { ui.theme.hero.opaque() } else { Color::CLEAR };
            ui.canvas(lay().h(170.0).float(Align::Stretch, Align::End), Sense::NONE, |p, _| { let r = p.rect(); p.fill(r, 24.0, Fill::down(shade.fade(0.0), shade.fade(0.94))); });
            if let Some(i) = &last {
                let first = self.only_one && i.kind == Kind::Video;
                let words = if first { t("welcome.ready") } else if i.kind == Kind::Video { t("status.lastClip") } else { t("status.lastShot") };
                let veil = if first { ui.theme.accent } else { ui.theme.seek_tip };
                let ink = if first { ui.theme.on_accent } else { ui.theme.on_video };
                ui.row(lay().fit().h(32.0).pad_xy(14.0, 0.0).gap(8.0).radius(16.0).bg(veil).float(Align::Start, Align::Start).shift(14.0, 14.0), |ui| {
                    ui.icon(if first { "sparkle" } else if i.kind == Kind::Video { "film-strip" } else { "camera" }, 16.0, ink);
                    ui.text(Text::new(words).medium().color(ink));
                    if !first {
                        ui.text(Text::new(&i.title).semi().color(ink));
                        let at = clips::local(i.time);
                        ui.text(Text::new(format!("{}:{:02}", at.hour, at.minute)).ltr().color(ink.fade(0.75)));
                    }
                });
                ui.row(lay().fit().gap(8.0).float(Align::End, Align::Start).shift(-14.0, 14.0), |ui| {
                    if video_button(ui, "share-fat", &t("clips.share")) { ctx.open_share(vec![i.path.clone()]); }
                    if video_button(ui, "pencil-simple", &t("viewer.edit")) { ctx.open_editor(&i.path); }
                    if video_button(ui, "folder-open", &t("clips.show")) { reveal(&i.path); }
                });
                if open { ctx.open_player(&i.path); }
            }
            ui.col(lay().float(Align::Stretch, Align::End).pads(22.0, 0.0, 22.0, 18.0).gap(10.0), |ui| self.state_words(ui, ctx, last.is_some()));
        });
    }

    fn state_words(&mut self, ui: &mut Ui, ctx: &mut Ctx, on_picture: bool) {
        let is = state(ctx);
        let (ink, quiet) = if on_picture { (ui.theme.on_video, ui.theme.on_video.fade(0.78)) } else { (ui.theme.text, ui.theme.text2) };
        let c = if on_picture && ui.theme.light { Theme::kairos() } else { ui.theme.clone() };
        let c = colour(is, &c);
        let words = t(match is { Is::Unknown | Is::Starting => "status.starting", Is::Offline => "status.offline", Is::Error => "status.error", Is::Paused => "status.paused", Is::Off => "status.off", Is::Waiting => "status.waiting", Is::Active => "status.active" });
        let (held, target) = ctx.engine.status().map_or((0, 0), |s| (s.replay_seconds.min(s.replay_target), s.replay_target.max(1)));
        let roomy = ui.size().x > 980.0 || !ctx.engine.status().is_some_and(|s| s.recording);
        ui.row(lay().gap(12.0), |ui| {
            ui.canvas(lay().size(12.0, 12.0), Sense::NONE, |p, _| { let m = p.rect().center(); p.circle(m, 6.0, c.fade(0.25)); p.circle(m, 4.0, c); });
            ui.text(Text::new(words).size(20.0).semi().color(ink));
            match is {
                Is::Active => {
                    if roomy { ui.text(Text::new(t("status.buffer")).size(14.0).color(quiet)); }
                    ui.text(Text::new(format!("{} / {}", duration(held as u64), duration(target as u64))).size(14.0).mono().ltr().color(quiet));
                }
                Is::Off => { ui.text(Text::new(t("status.offHint")).size(14.0).color(quiet)); }
                // The reason has its own line on top when it is known.
                Is::Error if ctx.engine.status().is_some_and(|s| s.error_fix.is_empty()) => { ui.text(Text::new(t("fix.closeRecorders")).size(14.0).color(quiet)); }
                _ => {}
            }
            ui.spacer();
            if let Some(s) = ctx.engine.status().filter(|s| s.recording) {
                let red = Theme::kairos().danger;
                let words = t(if s.recording_paused { "toast.recordPaused" } else { "status.recording" });
                ui.row(lay().fit().gap(8.0), |ui| {
                    ui.canvas(lay().size(12.0, 12.0), Sense::NONE, |p, _| { let m = p.rect().center(); if s.recording_paused { p.ring(m, 5.0, 2.0, red); } else { p.circle(m, 5.0, red); } });
                    ui.text(Text::new(words).size(14.0).medium().color(ink));
                    let time = duration(s.recording_seconds as u64);
                    ui.text(Text::new(if roomy { format!("{time} • {}", size_words(s.recording_bytes)) } else { time }).size(14.0).mono().ltr().color(quiet));
                });
            }
            match is {
                Is::Offline => if Button::new(&t("status.start")).primary().small().show(ui).clicked { ctx.engine.start(); },
                Is::Error => if Button::new(&t("status.restart")).primary().small().show(ui).clicked { ctx.engine.send(Request::Restart); },
                Is::Off => if Button::new(&t("nav.capture")).primary().small().show(ui).clicked { ctx.go(PageId::Capture); },
                _ => {}
            }
        });
        if is == Is::Active {
            let k = ui.anim(Id::new("held"), held as f32 / target as f32, 600.0);
            let (track, fill) = (ink.fade(0.22), if on_picture { ui.theme.on_video_accent } else { ui.theme.accent_text });
            ui.canvas(lay().h(4.0).wide(), Sense::NONE, |p, _| { let r = p.rect(); p.fill(r, 2.0, track); if k > 0.0 { let q = p.flip(rect(0.0, 0.0, (r.w * k).max(4.0), 4.0)); p.fill(q, 2.0, fill); } });
        }
    }

    fn actions(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        let s = ctx.engine.status();
        let (on, recording, rec_paused) = s.map_or((false, false, false), |s| (true, s.recording, s.recording_paused));
        let ready = s.is_some_and(|s| s.replay);
        let paused = s.is_some_and(|s| s.paused);
        let h = ctx.settings.hotkeys.clone();
        let mut act = None;
        // And the icons, unless a language's words are too long for both.
        let words = match recording {
            true => ["status.saveNow", "tray.recordStop", if rec_paused { "tray.resumeRecord" } else { "tray.pauseRecord" }, "status.shot"],
            false => ["status.saveNow", "status.record", "status.shot", if paused { "status.resume" } else { "status.pause" }],
        };
        // The row without the side bar, the gaps and the menu's button.
        let room = ui.size().x - if ui.size().x < 900.0 { 188.0 } else { 334.0 };
        let each = words.map(|w| ui.measure(Text::new(t(w)).size(14.0).semi()).x + 36.0 + 28.0);
        let icons = each.iter().sum::<f32>() < room;
        // The keys show where every button has room for its own.
        let combos = if recording { ["", "", "", ""] } else { [&*h.save, &*h.record, &*h.screenshot, &*h.toggle_buffer] };
        let keys = each.iter().zip(combos).all(|(w, k)| w + k.split('+').count() as f32 * 30.0 < (room - 30.0) / 4.0);
        let least = each.map(|w| if icons { w } else { w - 28.0 });
        // Then the pause gives up its words: its icon is known, and its tip says them.
        let short = least.iter().sum::<f32>() > room;
        let rest: f32 = least.iter().sum::<f32>() - if short { least[if recording { 2 } else { 3 }] - 44.0 } else { 0.0 };
        // And at last every one its end: the page never grows past the window.
        let least = least.map(|w| w * (room / rest).min(1.0));
        ui.row(lay().gap(10.0), |ui| {
            if big_button(ui, &t("status.saveNow"), "scissors", &h.save, (keys, icons), least[0], Look::Primary, ready) { act = Some("save"); }
            if recording {
                if big_button(ui, &t("tray.recordStop"), "stop", &h.record, (false, icons), least[1], Look::Danger, on) { act = Some("record"); }
                let (words, icon) = (t(words[2]), if rec_paused { "record" } else { "pause" });
                if if short { ui.icon_button(icon, &words).clicked && on } else { big_button(ui, &words, icon, &h.effective_pause(), (false, icons), least[2], Look::Soft, on) } { act = Some("pauseRecord"); }
            } else if big_button(ui, &t("status.record"), "record", &h.record, (keys, icons), least[1], Look::Soft, on) { act = Some("record"); }
            if big_button(ui, &t("status.shot"), "camera", &h.screenshot, (keys, icons), least[if recording { 3 } else { 2 }], Look::Soft, on) { act = Some("screenshot"); }
            if !recording {
                let (words, icon) = if paused { ("status.resume", "play") } else { ("status.pause", "pause") };
                let on = on && ctx.settings.replay.enabled;
                if if short { ui.icon_button(icon, &t(words)).clicked && on } else { big_button(ui, &t(words), icon, &h.toggle_buffer, (keys, icons), least[3], Look::Soft, on) } { act = Some("toggle"); }
            }
            // The other lengths to save: a menu, as each has its own key too.
            let quick = ctx.settings.replay.quick_enabled;
            if quick || !h.lengths.is_empty() {
                let r = ui.icon_button("dots-three", &t("hotkeys.saveLastLabel"));
                if r.clicked { self.menu = !self.menu; }
                ui.menu(&r, &mut self.menu, Side::BelowEnd, |m| {
                    if quick && m.item_keys("lightning", &tf("tray.quick", &[&ltr(&duration(ctx.settings.replay.quick_seconds as u64))]), &h.quick, ready) { act = Some("quick"); }
                    for (n, l) in h.lengths.iter().enumerate() { if m.item_keys("clock-counter-clockwise", &tf("hotkeys.saveLast", &[&ltr(&duration(l.seconds as u64))]), &l.key, ready) { act = Some(["length1", "length2", "length3"][n.min(2)]); } }
                });
            }
        });
        if let Some(a) = act { ctx.engine.action(a); }
        if let Some(e) = ctx.engine.error() { ui.toast(Toast::bad(t(&e))); }
    }
}

/// Its key stands in it where there is room, else in its tip. Whether it was pressed.
fn big_button(ui: &mut Ui, words: &str, icon: &str, key: &str, (room, icons): (bool, bool), least: f32, kind: Look, on: bool) -> bool {
    let b = Button::new(words);
    let b = if icons { b.icon(icon) } else { b }.keys(if room { key } else { "" }).kind(kind).large().enabled(on);
    // Even shares of the row, but none narrower than its words.
    let r = ui.key(icon, |ui| ui.row(lay().grow().min_w(least), |ui| b.grow().show(ui)));
    if !room && !key.is_empty() { ui.tip(&r, ltr(key)); }
    r.clicked
}

/// A round button over a picture.
pub fn video_button(ui: &mut Ui, icon: &str, name: &str) -> bool {
    ui.key(icon, |ui| {
        let (veil, ink) = (ui.theme.seek_tip, ui.theme.on_video);
        let id = ui.id();
        let r = ui.canvas_id(id, lay().size(32.0, 32.0).radius(16.0), Sense::CLICK | Sense::FOCUS, |p, r| {
            let c = p.rect().center();
            let h = p.anim(id.with("h"), r.hovered as u8 as f32, 140.0);
            p.circle(c, 16.0, veil);
            p.circle(c, 16.0, ink.fade(0.16 * h));
            p.icon(icon, Rect::around(c, 17.0, 17.0), ink);
        });
        ui.name(id, name, Role::Button);
        r.tip(ui, name).clicked
    })
}
pub fn reveal(path: &Path) {
    // Explorer with the file chosen.
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}

/// The hero's picture, bigger than a card's.
fn big(i: &Item) -> Option<Pixels> {
    if !i.local || i.path.starts_with(r"C:\demo") { return clips::thumb(i); }
    clips::media();
    let p = match i.kind { Kind::Picture => kairos_media::images::load_fit(&i.path, 1280, 1280), Kind::Video => kairos_media::Thumbnailer::open(&i.path, 1280).and_then(|mut t| { let at = t.duration() / 2; t.near(at) }) }.ok()?;
    Some(Pixels { w: p.width, h: p.height, bgra: p.pixels })
}

/// "1440p60  AV1 • NVIDIA GeForce RTX 4070".
fn encoder_badge(ui: &mut Ui, s: &Status) {
    if s.encoder.is_empty() || s.height == 0 { return; }
    let (bg, ink, quiet) = (ui.theme.nav_bg, ui.theme.text, ui.theme.text2);
    let gpu = s.gpu.replace("(R)", "").replace("(TM)", "").replace("(tm)", "");
    let more = [s.encoder.as_str(), gpu.trim()].iter().filter(|w| !w.is_empty()).copied().collect::<Vec<_>>().join(" • ");
    ui.ltr(|ui| ui.row(lay().fit().h(32.0).pad_xy(14.0, 0.0).gap(8.0).radius(16.0).bg(bg), |ui| {
        ui.text(Text::new(format!("{}p{}", s.height, s.fps.round() as u32)).semi().ltr().color(ink));
        ui.text(Text::new(more).ltr().color(quiet));
    }));
}

fn numbers(ui: &mut Ui, ctx: &Ctx) {
    let (bg, line) = (ui.theme.panel, ui.theme.stroke);
    let load = ctx.engine.load();
    let none = || "–".to_string();
    let recording = ctx.engine.status().is_some_and(|s| s.replay || s.recording);
    let all = [
        (t("load.cpu"), load.map_or_else(none, |l| format!("{:.1}%", l.cpu))),
        (t("load.encoder"), load.and_then(|l| l.encoder).filter(|_| recording).map_or_else(none, |e| format!("{e:.0}%"))),
        (t("status.memory"), load.filter(|l| l.memory > 0).map_or_else(none, |l| size_words(l.memory))),
        (t("quality.fps"), ctx.engine.status().filter(|_| recording).map_or_else(none, |s| format!("{}", s.fps.round() as u32))),
    ];
    ui.grid(4, lay().bg(bg).stroke(line, 1.0).radius(22.0).pad_xy(24.0, 13.0).gap(12.0), |ui| for (label, value) in all { ui.stat(&label, &value); });
}

/// What needs the user, each with the way out of it.
fn notices(ui: &mut Ui, ctx: &mut Ctx) {
    enum Fix { Go(PageId), Folder, Cpu, None }
    let mut all: Vec<(ToastKind, String, String, Fix)> = vec![];
    if ctx.engine.original_runs() { all.push((ToastKind::Warning, t("status.originalRuns"), t("status.changeKeys"), Fix::Go(PageId::Hotkeys))); }
    if let Some(s) = ctx.engine.status() {
        if let Some(e) = s.error.as_ref().filter(|e| **e != t("status.error")) {
            let (words, fix) = match s.error_fix.as_str() {
                "capture" => (t("nav.capture"), Fix::Go(PageId::Capture)),
                "quality" => (t("nav.quality"), Fix::Go(PageId::Quality)),
                "folder" => (t("status.chooseFolder"), Fix::Folder),
                "audio" => (t("nav.audio"), Fix::Go(PageId::Audio)),
                "cpu" => (t("quality.onCpu"), Fix::Cpu),
                _ => (String::new(), Fix::None),
            };
            all.push((ToastKind::Warning, e.clone(), words, fix));
        }
        if !s.keys_taken.is_empty() { all.push((ToastKind::Info, tf("status.keysTaken", &[&ltr(&s.keys_taken.join(", "))]), t("status.changeKeys"), Fix::Go(PageId::Hotkeys))); }
    }
    // Two at most, the graver first: the page stays what it is for.
    for (n, (kind, words, button, fix)) in all.into_iter().take(2).enumerate() {
        let th = &ui.theme;
        let (icon, ink) = if kind == ToastKind::Info { ("keyboard", th.text2) } else { ("warning", th.warning) };
        ui.key(n, |ui| ui.row(lay().min_h(48.0).pads(16.0, 7.0, 8.0, 7.0).gap(12.0).radius(18.0).bg(ink.fade(0.12)), |ui| {
            ui.icon(icon, 20.0, ink);
            ui.text_in(Text::new(&words).wrap(), lay().grow());
            if !button.is_empty() && Button::new(&button).small().show(ui).clicked { match fix { Fix::Go(p) => ctx.go(p), Fix::Folder => choose_folder(ui, ctx), Fix::Cpu => { ctx.settings.video.on_cpu = true; ctx.saved(); } Fix::None => {} } }
        }));
    }
    let mut picking = ctx.take::<Picking>();
    if let Some(done) = picking.0.take() { if let Some(p) = done.and_then(|p| p.to_str().map(String::from)) { ctx.settings.output.folder = p; ctx.saved(); } }
    ctx.put(picking);
}
#[derive(Default)]
struct Picking(crate::shell::Task<Option<PathBuf>>);
/// Windows's folder dialog on a thread of its own; `notices` takes the answer.
fn choose_folder(ui: &Ui, ctx: &mut Ctx) {
    let task = crate::pages::parts::pick(ui, crate::pages::parts::Pick::Folder, Some(ctx.settings.clips()));
    ctx.put(Picking(task));
}
