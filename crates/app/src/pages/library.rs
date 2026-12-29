//! Every clip and screenshot, by day: found, looked at under the pointer, chosen, dragged into another program.
use crate::clips::{self, MOMENTS, Trouble};
use crate::pages::status::reveal;
use crate::shell::{Ctx, Page, page_head, size_words};
use kairos_core::library::{self, Item, Kind};
use kairos_core::text::{self, count, ltr, t, tf};
use kairos_uikit::{Kind as Look, *};
use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Show { #[default] All, Videos, Pictures }
#[derive(Default)]
struct Here {
    show: Show,
    /// Empty: every folder.
    game: String,
    starred: bool,
    find: String,
    // What the filters leave, worked out when one of them or the list changes.
    key: Option<(u64, Show, String, bool, String, &'static str)>,
    list: Arc<Vec<Item>>,
    days: Vec<(String, Range<usize>)>,
    games: Vec<(String, String)>,
    counts: [usize; 3],
    bytes: u64,
    chosen: HashSet<PathBuf>,
    /// Where a Shift choice starts.
    from: Option<PathBuf>,
    /// The card under the pointer and since when.
    over: Option<(PathBuf, f64)>,
    rename: Option<(PathBuf, String)>,
    renaming: bool,
    /// What was deleted last, while it can be taken back: its number, the words, until when.
    undo: Option<(u64, String, f64)>,
    forever: Vec<PathBuf>,
    sure: bool,
}
pub fn page() -> Box<dyn Page> { Box::<Here>::default() }

enum Act { Open(PathBuf), Choose(PathBuf), Range(PathBuf), Edit(PathBuf), Share(Vec<PathBuf>), Copy(Vec<PathBuf>), Reveal(PathBuf), Star(Vec<PathBuf>, bool), Rename(PathBuf), Delete(Vec<PathBuf>), Camera(PathBuf), Drag(PathBuf) }

impl Page for Here {
    fn opened(&mut self, ctx: &mut Ctx) { ctx.clips.look(); }
    fn closed(&mut self, _ctx: &mut Ctx) { self.chosen.clear(); self.over = None; }
    fn show(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        let folder = ctx.settings.clips();
        ctx.clips.watch(&folder);
        self.work_out(ctx);
        let mut acts = vec![];
        self.head(ui, ctx);
        if self.counts[0] == 0 && ctx.clips.ready() { self.nothing(ui, ctx); } else if self.list.is_empty() && ctx.clips.ready() {
            let mut all = false;
            ui.empty("magnifying-glass", &t("clips.nothingFound"), "", |ui| all = ui.button(&t("clips.showAll")).clicked);
            if all { (self.show, self.starred) = (Show::All, false); self.game.clear(); self.find.clear(); }
        } else if !ctx.clips.ready() { let c = ui.theme.text2; ui.col(lay().grow().center(), |ui| { ui.spinner(28.0, c); }); } else {
            ui.stack(lay().grow(), |ui| {
                self.days(ui, &mut acts);
                if !self.chosen.is_empty() { self.chosen_bar(ui, &mut acts); }
            });
        }
        if ctx.front { self.keys(ui, &mut acts); }
        for a in acts { self.act(ui, ctx, a); }
        self.dialogs(ui, ctx);
        self.undo_bar(ui, ctx);
        match ctx.clips.trouble() { Some(Trouble::Rename) => ui.toast(Toast::bad(t("clips.renameFailed"))), Some(Trouble::Delete) => ui.toast(Toast::bad(t("clips.deleteFailed"))), None => {} }
    }
}

impl Here {
    fn work_out(&mut self, ctx: &Ctx) {
        let key = (ctx.clips.stamp(), self.show, self.game.clone(), self.starred, self.find.trim().to_lowercase(), text::language());
        if self.key.as_ref() == Some(&key) { return; }
        let all = ctx.clips.items();
        let find = &key.4;
        // The kinds' numbers count what the other filters leave.
        let fits = |i: &&Item| (self.game.is_empty() || i.game.eq_ignore_ascii_case(&self.game)) && (!self.starred || i.starred) && (find.is_empty() || i.title.to_lowercase().contains(find) || i.game.to_lowercase().contains(find));
        let there: Vec<&Item> = all.iter().filter(fits).collect();
        let videos = there.iter().filter(|i| i.kind == Kind::Video).count();
        self.counts = [all.len(), videos, there.len() - videos];
        let list: Vec<Item> = there.into_iter().filter(|i| match self.show { Show::All => true, Show::Videos => i.kind == Kind::Video, Show::Pictures => i.kind == Kind::Picture }).cloned().collect();
        self.bytes = list.iter().map(|i| i.size).sum();
        self.days = library::by_day(&list, &|s| clips::local(s * 1000)).into_iter().map(|(d, r)| (day_words(d), r)).collect();
        self.games = [(String::new(), format!("{} ({})", t("clips.all"), all.len()))].into_iter().chain(library::games(all).into_iter().map(|(g, n)| (g.clone(), format!("{g} ({n})")))).collect();
        if !self.game.is_empty() && !self.games.iter().any(|g| g.0.eq_ignore_ascii_case(&self.game)) { self.game.clear(); self.key = None; return self.work_out(ctx); }
        if !self.chosen.is_empty() { let there: HashSet<&PathBuf> = list.iter().map(|i| &i.path).collect(); self.chosen.retain(|p| there.contains(p)); }
        self.list = Arc::new(list);
        self.key = Some(key);
    }

    fn head(&mut self, ui: &mut Ui, ctx: &Ctx) {
        page_head(ui, &t("nav.clips"), |ui| {
            if self.counts[0] == 0 { return; }
            let sum = format!("{} • {}", count("count.items", self.list.len() as u64), ltr(&size_words(self.bytes)));
            ui.text_in(Text::new(sum).muted(), lay().shift(0.0, 4.0));
            if ui.icon_button("folder-open", &t("status.openFolder")).clicked { kairos_win::open(ctx.settings.clips()); }
        });
        if self.counts[0] == 0 { return; }
        let roomy = ui.size().x > 1000.0;
        ui.row(lay().gap(10.0).pads(0.0, 6.0, 10.0, 8.0), |ui| {
            let [_, v, p] = self.counts;
            let (all, videos, pictures) = (tf("clips.kind.all", &[&(v + p).to_string()]), tf("clips.kind.videos", &[&v.to_string()]), tf("clips.kind.pictures", &[&p.to_string()]));
            if roomy { ui.segmented(&mut self.show, &[(Show::All, &all), (Show::Videos, &videos), (Show::Pictures, &pictures)]); } else {
                ui.segmented_icons(&mut self.show, &[(Show::All, "squares-four", ""), (Show::Videos, "film-strip", ""), (Show::Pictures, "camera", "")]);
            }
            ui.spacer();
            if ui.icon_toggle("star", &t("clips.starred"), 36.0, self.starred).clicked { self.starred = !self.starred; }
            if self.games.len() > 2 { Dropdown::new(&mut self.game, &self.games).icon("folder").width(if roomy { 190.0 } else { 160.0 }).search().show(ui); }
            let f = TextField::new(&mut self.find).search().hint(&t("picker.search")).width(if roomy { 200.0 } else { 150.0 }).show(ui);
            if ui.take_key(b'F' as u16, Mods::CTRL) { ui.focus(f.id); }
        });
    }

    fn nothing(&mut self, ui: &mut Ui, ctx: &Ctx) {
        let k = &ctx.settings.hotkeys;
        let words = if k.save.is_empty() { t("clips.emptyNoKey") } else { tf("clips.empty", &[&ltr(&k.save)]) };
        let more = if k.screenshot.is_empty() { String::new() } else { tf("clips.emptyShots", &[&ltr(&k.screenshot)]) };
        ui.empty("film-strip", &words, &more, |ui| if ui.button(&t("status.openFolder")).clicked { let f = ctx.settings.clips(); let _ = std::fs::create_dir_all(&f); kairos_win::open(f); });
    }

    fn days(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let list = self.list.clone();
        let days = std::mem::take(&mut self.days);
        let mut over = None;
        ui.scroll_id(Id::new("library"), lay().fill().pads(0.0, 0.0, 12.0, if self.chosen.is_empty() { 24.0 } else { 90.0 }), |ui| {
            for (n, (name, range)) in days.iter().enumerate() {
                ui.key(("day", n), |ui| {
                    let c = ui.theme.text2;
                    ui.text_in(Text::new(name).size(14.0).semi().color(c), lay().pads(6.0, if n == 0 { 4.0 } else { 22.0 }, 6.0, 10.0));
                    let items = &list[range.clone()];
                    ui.cells(items.len(), 228.0, 14.0, |w| (w - 12.0) * 9.0 / 16.0 + 12.0 + 50.0, |ui, i| {
                        let item = &items[i];
                        ui.key(&item.path, |ui| if self.card(ui, item, acts) { over = Some(item.path.clone()); });
                    });
                });
            }
        });
        self.days = days;
        if self.over.as_ref().map(|o| &o.0) != over.as_ref() { self.over = over.map(|p| (p, ui.time())); }
    }

    /// One clip. True: the pointer is on it.
    fn card(&self, ui: &mut Ui, i: &Item, acts: &mut Vec<Act>) -> bool {
        let chosen = self.chosen.contains(&i.path);
        let many = !self.chosen.is_empty();
        let ink = ui.theme.on_video;
        let r = ui.sensed_col(lay().fill().radius(20.0).pad(6.0), Sense::CLICK | Sense::DRAG | Sense::FOCUS, |ui, r| {
            let inside = r.over;
            let h = ui.fade(r.id.with("h"), inside || r.focused);
            let on = ui.fade(r.id.with("on"), chosen);
            let bg = ui.theme.surface.mix(ui.theme.card_hover, h);
            let edge = ui.theme.accent.fade(on);
            ui.under(|p| { let q = p.rect(); p.fill(q, 20.0, bg); if on > 0.0 { p.stroke(q, 20.0, 2.0, edge); } });
            ui.stack(lay().wide().aspect(16.0 / 9.0), |ui| {
                self.picture(ui, i, inside, h);
                let chip = lay().float(Align::Start, Align::End).shift(8.0, -8.0);
                match (i.kind, i.seconds) { (Kind::Picture, _) => ui.chip("camera", "", chip), (_, Some(s)) if s > 0.0 => ui.chip("", &text::duration(s.round() as u64), chip), _ => {} }
                ui.row(lay().fit().gap(6.0).float(Align::End, Align::End).shift(-8.0, -8.0), |ui| {
                    if !i.marks.is_empty() { ui.chip("flag", &i.marks.len().to_string(), lay()); }
                    if !i.local { ui.chip("cloud", "", lay()); }
                });
                // Choosing: a ring at the corner once the pointer is near or something is chosen.
                let show = h.max(on).max(if many { 1.0 } else { 0.0 });
                if show > 0.01 {
                    let (acc, on_acc, veil) = (ui.theme.accent, ui.theme.on_accent, ui.theme.seek_tip);
                    let c = ui.canvas(lay().size(34.0, 34.0).float(Align::Start, Align::Start).fade(show), Sense::CLICK, |p, _| {
                        let c = p.rect().center();
                        p.circle(c, 11.0, veil.mix(acc, on));
                        if on < 1.0 { p.ring(c, 11.0, 1.5, ink.fade(0.85 * (1.0 - on))); }
                        if on > 0.0 { p.icon("check", Rect::around(c, 14.0, 14.0), on_acc.fade(on)); }
                    });
                    ui.name(c.id, &t("clips.selected").replace("{0}", "1"), Role::Toggle);
                    if c.clicked { acts.push(if ui.mods().shift { Act::Range(i.path.clone()) } else { Act::Choose(i.path.clone()) }); }
                }
                if i.starred || h > 0.01 {
                    let gold = ui.theme.warning;
                    let veil = ui.theme.seek_tip;
                    let starred = i.starred;
                    let s = ui.canvas(lay().size(34.0, 34.0).float(Align::End, Align::Start).fade(if starred { 1.0 } else { h }), Sense::CLICK, |p, r| {
                        let c = p.rect().center();
                        p.circle(c, 12.0, veil);
                        if starred { star(p, c, 7.5, gold); } else { p.icon("star", Rect::around(c, 15.0, 15.0), if r.hovered { ink } else { ink.fade(0.8) }); }
                    });
                    ui.name(s.id, &t("clips.keep"), Role::Toggle);
                    if s.tip(ui, t("clips.keepTip")).clicked { acts.push(Act::Star(vec![i.path.clone()], !i.starred)); }
                }
            });
            ui.row(lay().grow().pads(8.0, 0.0, 4.0, 0.0).gap(4.0), |ui| {
                ui.col(lay().grow().gap(0.0), |ui| {
                    ui.text(Text::new(&i.title).semi());
                    let at = clips::local(i.time);
                    let words = format!("{}:{:02} • {}", at.hour, at.minute, size_words(i.size));
                    ui.text(Text::new(ltr(&words)).size(12.0).muted());
                });
                if h > 0.01 {
                    ui.row(lay().fit().fade(h), |ui| {
                        if ui.icon_toggle("share-fat", &t("clips.share"), 30.0, false).clicked { acts.push(Act::Share(vec![i.path.clone()])); }
                        if ui.icon_toggle("pencil-simple", &t("viewer.edit"), 30.0, false).clicked { acts.push(Act::Edit(i.path.clone())); }
                    });
                }
            });
        });
        ui.name(r.id, &i.title, Role::Button);
        if r.drag_started { acts.push(Act::Drag(i.path.clone())); }
        if r.clicked { let m = ui.mods(); acts.push(if m.shift { Act::Range(i.path.clone()) } else if m.ctrl || many { Act::Choose(i.path.clone()) } else { Act::Open(i.path.clone()) }); }
        ui.context_menu(&r, |m| self.menu(m, i, acts));
        r.over
    }

    fn picture(&self, ui: &mut Ui, i: &Item, over: bool, h: f32) {
        let item = i.clone();
        let icon = if i.kind == Kind::Video { "film-strip" } else { "image" };
        Thumb::new(("thumb", &i.path, i.time, i.size)).lay(lay().over()).icon(icon).zoom(1.0 + 0.03 * h * (i.kind == Kind::Picture) as u8 as f32).show(ui, move || clips::thumb(&item));
        // A rest on a clip plays some of its moments, and only then are they read.
        let Some((_, since)) = self.over.as_ref().filter(|o| over && i.kind == Kind::Video && i.local && o.0 == i.path) else { return };
        let past = ui.time() - since - 0.35;
        if past < 0.0 { ui.repaint_after((-past * 1000.0) as u32 + 10); return; }
        let path = i.path.clone();
        let (Some(all), _) = ui.thumb(("moments", &i.path, i.time), move || clips::moments(&path)) else { return };
        const EACH: f64 = 0.65;
        let n = (past / EACH) as u32 % MOMENTS;
        ui.repaint_after(((EACH - past % EACH) * 1000.0) as u32 + 5);
        let s = all.size();
        let tall = s.y / MOMENTS as f32;
        let (track, fill) = (ui.theme.on_video.fade(0.3), ui.theme.on_video_accent);
        ui.canvas(lay().over(), Sense::NONE, |p, _| {
            let r = p.rect();
            let part = rect(0.0, n as f32 * tall, s.x, tall).fit(r.w / r.h.max(1.0), false);
            p.image_part(&all, part, r, 14.0, 1.0);
            let w = (r.w - 24.0 - 3.0 * (MOMENTS - 1) as f32) / MOMENTS as f32;
            for k in 0..MOMENTS { let q = p.flip(rect(12.0 + k as f32 * (w + 3.0), r.h - 5.0, w, 2.0)); p.fill(q, 1.0, if k <= n { fill } else { track }); }
        });
    }

    fn menu(&self, m: &mut Menu, i: &Item, acts: &mut Vec<Act>) {
        let p = &i.path;
        // On one of several chosen it is about them all.
        let these: Vec<PathBuf> = if self.chosen.contains(p) { self.list.iter().filter(|i| self.chosen.contains(&i.path)).map(|i| i.path.clone()).collect() } else { vec![p.clone()] };
        if these.len() == 1 {
            if m.item(if i.kind == Kind::Video { "play" } else { "image" }, &t(if i.kind == Kind::Video { "clips.play" } else { "clips.view" })) { acts.push(Act::Open(p.clone())); }
            if m.item("pencil-simple", &t("viewer.edit")) { acts.push(Act::Edit(p.clone())); }
        } else { m.heading(&count("count.selected", these.len() as u64)); }
        if m.item("share-fat", &t("clips.share")) { acts.push(Act::Share(these.clone())); }
        if m.item("copy", &t("share.copyFile")) { acts.push(Act::Copy(these.clone())); }
        if m.item("star", &t(if i.starred { "clips.unkeep" } else { "clips.keep" })) { acts.push(Act::Star(these.clone(), !i.starred)); }
        if these.len() == 1 {
            m.line();
            if m.item("text-t", &t("clips.rename")) { acts.push(Act::Rename(p.clone())); }
            if m.item("folder-open", &t("clips.show")) { acts.push(Act::Reveal(p.clone())); }
            if let Some(c) = &i.camera && m.item("video-camera", &t("clips.openCamera")) { acts.push(Act::Camera(c.clone())); }
        }
        m.line();
        if m.danger("trash", &t(if clips::has_bin(p) { "clips.recycle" } else { "clips.deleteForever" })) { acts.push(Act::Delete(these)); }
    }

    fn chosen_bar(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let these: Vec<&Item> = self.list.iter().filter(|i| self.chosen.contains(&i.path)).collect();
        let paths = || these.iter().map(|i| i.path.clone()).collect::<Vec<_>>();
        let bytes: u64 = these.iter().map(|i| i.size).sum();
        let (bg, line) = (ui.theme.flyout_raised, ui.theme.flyout_stroke);
        let all_starred = these.iter().all(|i| i.starred);
        let (mut clear, mut all) = (false, false);
        ui.row(lay().fit().h(56.0).pads(20.0, 0.0, 10.0, 0.0).gap(8.0).radius(28.0).bg(bg).stroke(line, 1.0).shadow(26.0).float(Align::Center, Align::End).shift(0.0, -18.0), |ui| {
            ui.sensed_row(lay().fit().gap(8.0), Sense::BLOCK, |ui, _| {
                ui.text(Text::new(count("count.selected", these.len() as u64)).semi());
                ui.text(Text::new(ltr(&size_words(bytes))).muted());
                ui.space(6.0);
                if Button::new(&t("clips.share")).icon("share-fat").primary().show(ui).clicked { acts.push(Act::Share(paths())); }
                if ui.icon_button("copy", &t("share.copyFile")).clicked { acts.push(Act::Copy(paths())); }
                if ui.icon_toggle("star", &t("clips.keep"), 36.0, all_starred).clicked { acts.push(Act::Star(paths(), !all_starred)); }
                if ui.icon_button("trash", &t("clips.recycle")).clicked { acts.push(Act::Delete(paths())); }
                if these.len() < self.list.len() { all = ui.icon_button("check-square", &t("clips.selectAll")).clicked; }
                clear = ui.icon_button("x", &t("clips.clearSelection")).clicked;
            });
        });
        if all { self.chosen = self.list.iter().map(|i| i.path.clone()).collect(); }
        if clear { self.chosen.clear(); }
    }

    fn keys(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        if self.renaming || self.sure || ui.typing() { return; }
        if ui.shortcut(b'A' as u16, Mods::CTRL) { self.chosen = self.list.iter().map(|i| i.path.clone()).collect(); }
        if self.chosen.is_empty() { return; }
        let these: Vec<PathBuf> = self.list.iter().filter(|i| self.chosen.contains(&i.path)).map(|i| i.path.clone()).collect();
        if ui.shortcut(vk::ESCAPE, Mods::NONE) { self.chosen.clear(); }
        if ui.shortcut(vk::DELETE, Mods::NONE) { acts.push(Act::Delete(these)); } else if ui.shortcut(b'C' as u16, Mods::CTRL) { acts.push(Act::Copy(these)); }
        else if ui.shortcut(vk::F1 + 1, Mods::NONE) && let [one] = &these[..] { acts.push(Act::Rename(one.clone())); }
    }

    fn act(&mut self, ui: &mut Ui, ctx: &mut Ctx, a: Act) {
        match a {
            Act::Open(p) => ctx.open_player(p),
            Act::Choose(p) => { if !self.chosen.remove(&p) { self.chosen.insert(p.clone()); } self.from = Some(p); }
            Act::Range(p) => {
                let at = |p: &PathBuf| self.list.iter().position(|i| i.path == *p);
                if let Some(b) = at(&p) { let a = self.from.as_ref().and_then(at).unwrap_or(b); self.chosen.extend(self.list[a.min(b)..=a.max(b)].iter().map(|i| i.path.clone())); }
            }
            Act::Edit(p) => ctx.open_editor(p),
            Act::Share(p) => ctx.open_share(p),
            Act::Copy(p) => if kairos_share::files::copy_files(&p) { ui.toast(Toast::good(t("viewer.copied"))); },
            Act::Reveal(p) => reveal(&p),
            Act::Star(p, on) => ctx.clips.star(p, on),
            Act::Rename(p) => { let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned(); let name = self.list.iter().find(|i| i.path == p).map_or(name, |i| i.title.clone()); self.rename = Some((p, name)); self.renaming = true; }
            Act::Delete(p) => { if p.iter().all(|f| clips::has_bin(f)) { self.delete(ui, ctx, p); } else { self.forever = p; self.sure = true; } }
            Act::Camera(p) => ctx.open_player(p),
            Act::Drag(p) => { let these = if self.chosen.contains(&p) { self.list.iter().filter(|i| self.chosen.contains(&i.path)).map(|i| i.path.clone()).collect() } else { vec![p] }; ui.drag_files_out(these); }
        }
    }
    fn delete(&mut self, ui: &mut Ui, ctx: &mut Ctx, p: Vec<PathBuf>) {
        let words = tf("clips.recycled", &[&count("count.items", p.len() as u64)]);
        for f in &p { self.chosen.remove(f); }
        let n = ctx.clips.delete(p);
        // A little before the thread does it, so a late press is never too late.
        self.undo = Some((n, words, ui.time() + (clips::UNDO_MS - 600) as f64 / 1000.0));
        ui.repaint();
    }
    /// What was just deleted, and the way back: a press or Ctrl+Z.
    fn undo_bar(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        let Some((n, words, until)) = &self.undo else { return };
        let (n, left) = (*n, until - ui.time());
        if left <= 0.0 { self.undo = None; return; }
        ui.repaint_after((left * 1000.0) as u32 + 10);
        let (bg, line, ink) = (ui.theme.flyout_raised, ui.theme.flyout_stroke, ui.theme.text2);
        let mut back = ctx.front && ui.shortcut(b'Z' as u16, Mods::CTRL);
        let up = if self.chosen.is_empty() { -20.0 } else { -86.0 };
        ui.row(lay().fit().h(48.0).pads(16.0, 0.0, 7.0, 0.0).gap(10.0).radius(24.0).bg(bg).stroke(line, 1.0).shadow(22.0).float(Align::Center, Align::End).shift(0.0, up), |ui| {
            ui.icon("trash", 19.0, ink);
            ui.text(Text::new(words).medium());
            back |= Button::new(&t("editor.undo")).icon("arrow-counter-clockwise").kind(Look::Accent).show(ui).clicked;
        });
        if back { ctx.clips.undo(n); self.undo = None; }
    }
    fn dialogs(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        let mut open = self.renaming;
        let mut done = None;
        if let Some((path, name)) = &mut self.rename {
            ui.modal(&mut open, ModalOptions::default(), |ui| {
                ui.text(Text::new(t("clips.rename")).size(17.0).semi());
                let f = TextField::new(name).max(60).show(ui);
                if !f.focused && f.rect.is_empty() { ui.focus(f.id); }
                let fine = kairos_core::names::typed(name).is_some();
                ui.row(lay().gap(10.0).justify(Justify::End).pads(0.0, 6.0, 0.0, 0.0), |ui| {
                    if ui.button(&t("clips.cancel")).clicked { done = Some(None); }
                    if (Button::new(&t("clips.rename")).primary().enabled(fine).show(ui).clicked || f.entered) && fine { done = Some(Some((path.clone(), name.clone()))); }
                });
            });
        }
        if let Some(d) = done { open = false; if let Some((p, n)) = d { ctx.clips.rename(p, n); } }
        self.renaming = open;
        if !open { self.rename = None; }
        let words = tf("clips.confirmForever", &[&count("count.items", self.forever.len() as u64)]);
        if ui.ask(&mut self.sure, Question { title: &t("clips.deleteForever"), text: &words, yes: &t("clips.confirm"), no: &t("clips.cancel"), danger: true }) {
            let p = std::mem::take(&mut self.forever);
            for f in &p { self.chosen.remove(f); }
            ctx.clips.delete(p);
        }
    }
}

/// A full star.
fn star(p: &mut Painter, c: Vec2, r: f32, colour: Color) {
    let points: Vec<Vec2> = (0..10).map(|n| { let (s, k) = (n as f32 * std::f32::consts::PI / 5.0).sin_cos(); let r = if n % 2 == 0 { r } else { r * 0.46 }; c + vec2(s * r, -k * r) }).collect();
    if let Some(shape) = p.polygon(&points, true) { p.path(&shape, Vec2::ZERO, 1.0, colour); p.path_stroke(&shape, Vec2::ZERO, 1.0, 1.2, colour); }
}
/// "Today", "Yesterday", "12 March", "3 May 2025".
fn day_words(day: (i32, u8, u8)) -> String {
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::Globalization::{ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx};
    use windows::core::PCWSTR;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    let today = clips::local(now);
    if day == today.date() { return t("clips.groupToday"); }
    if day == clips::local(now - 86_400_000).date() { return t("clips.groupYesterday"); }
    let format = kairos_win::wide(t(if day.0 == today.year { "date.dayMonth" } else { "date.dayMonthYear" }));
    // Plain "ar" would count years by the Hijri calendar.
    let locale = kairos_win::wide(match text::language() { "ar" => "ar-EG", l => l });
    let d = SYSTEMTIME { wYear: day.0.clamp(1601, 9999) as u16, wMonth: day.1 as u16, wDay: day.2 as u16, ..Default::default() };
    let mut b = [0u16; 80];
    let n = unsafe { GetDateFormatEx(PCWSTR(locale.as_ptr()), ENUM_DATE_FORMATS_FLAGS(0), Some(&d), PCWSTR(format.as_ptr()), Some(&mut b), PCWSTR::null()) };
    if n > 1 { kairos_win::from_wide(&b) } else { format!("{}-{:02}-{:02}", day.0, day.1, day.2) }
}
