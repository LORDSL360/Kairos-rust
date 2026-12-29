//! Steam's achievements: read from Steam's own files, so looking at them connects to nothing; the first change opens a session
//! (`kairos_gaming::steam::Session`), which Steam shows friends as playing for as long as it lasts.
use crate::pages::parts::*;
use crate::shell::{Ctx, Task};
use kairos_core::text::{count, language, ltr, t, tf};
use kairos_gaming::steam::{self, Achievement, Game, Line as Said, Session};
use kairos_uikit::*;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Show { #[default] All, Unlocked, Locked }

#[derive(Default)]
pub struct Achievements {
    games: Vec<Game>, looking: Task<Vec<Game>>, find: String, picking: bool,
    game: Option<Game>, rows: Vec<Row>, reading: Task<Vec<Achievement>>, read: bool,
    session: Option<Session>, said: Arc<Mutex<Vec<Said>>>,
    show: Show, search: String, note: Option<&'static str>, ask: Option<bool>,
    /// The game's own program runs; Steam runs with someone signed in.
    running: bool, open: bool, look: Task<(bool, bool)>, looked: f64,
}
/// An achievement, and the change of it Steam has not answered yet.
struct Row { a: Achievement, wait: Option<(u32, bool)>, revealed: bool }
impl Row {
    fn on(&self) -> bool { self.wait.map_or(self.a.unlocked, |w| w.1) }
    /// Hidden and locked: Steam's words for that until "Show", as the description can spoil a story.
    fn veiled(&self) -> bool { self.a.hidden && !self.on() && !self.revealed }
    fn name(&self) -> String { if self.veiled() { t("achievements.hidden") } else { ltr(&self.a.name) } }
    fn about(&self) -> String { if self.veiled() { t("achievements.hiddenTip") } else { ltr(&self.a.description) } }
    fn matches(&self, search: &str) -> bool { search.is_empty() || self.name().to_lowercase().contains(search) || self.about().to_lowercase().contains(search) }
}

impl Achievements {
    pub fn opened(&mut self, ctx: &mut Ctx) {
        if ctx.demo() { self.demo(); return; }
        self.looking = Task::run(&ctx.waker, steam::games);
        self.open = steam::is_open();
    }
    fn demo(&mut self) {
        self.open = true;
        let g = |app, name: &str, total, unlocked| Game { app, name: name.into(), total, unlocked, picture: None };
        self.games = vec![g(1, "Hollow Knight: Silksong", 52, 19), g(2, "Hades II", 50, 8)];
        self.game = self.games.first().cloned();
        let a = |name: &str, about: &str, unlocked, percent, protected, hidden| Row { a: Achievement { api: name.into(), name: name.into(), description: about.into(), unlocked, time: if unlocked { 1_790_000_000 } else { 0 }, percent: Some(percent), protected, hidden, ..Default::default() }, wait: None, revealed: false };
        self.rows = vec![a("Weaver Queen", "Defeat Hornet's last foe", true, 6.4, false, false), a("Pilgrim", "Reach the Citadel", true, 41.2, false, false), a("Steel Heart", "Finish the game in Steel Soul mode", false, 2.1, false, false), a("Secret", "It would spoil the story", false, 11.0, false, true), a("Champion", "Win an online event", false, 0.7, true, false)];
        self.read = true;
    }
    fn pick(&mut self, ctx: &Ctx, g: Game) {
        if self.game.as_ref().is_some_and(|x| x.app == g.app) { return; }
        let app = g.app;
        let (games, find, open) = (std::mem::take(&mut self.games), std::mem::take(&mut self.find), self.open);
        *self = Achievements { games, find, open, game: Some(g), ..Default::default() };
        self.reading = Task::run(&ctx.waker, move || steam::achievements(app));
    }

    fn frame(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        if let Some(g) = self.looking.take() { self.games = g; }
        if let Some(a) = self.reading.take() {
            self.rows = a.into_iter().map(|a| Row { a, wait: None, revealed: false }).collect();
            self.read = true;
            if !self.rows.iter().any(|r| !r.a.protected) { self.note = Some("achievements.none"); }
        }
        let said = std::mem::take(&mut *self.said.lock().unwrap_or_else(|e| e.into_inner()));
        for l in said { self.hear(l); }
        if let Some((running, open)) = self.look.take() { (self.running, self.open) = (running, open); }
        // Whether the game and Steam run: looked at now and then, off the window's thread.
        if ctx.demo() { return; }
        let left = self.looked + 4.0 - ui.time();
        if left <= 0.0 && !self.look.busy() {
            self.looked = ui.time();
            let app = self.game.as_ref().map_or(0, |g| g.app);
            self.look = Task::run(&ctx.waker, move || (app != 0 && steam::running_app() == app, steam::is_open()));
        }
        ui.repaint_after((left.max(0.5) * 1000.0) as u32);
    }
    /// A line of the session: a row as Steam has it now, a change's end, or what went wrong.
    fn hear(&mut self, l: Said) {
        if let Some(api) = &l.api {
            if let Some(r) = self.rows.iter_mut().find(|r| r.a.api == *api) { (r.a.unlocked, r.a.time) = (l.unlocked, l.time); if l.percent.is_some() { r.a.percent = l.percent; } }
            return;
        }
        if let Some(id) = l.done { for r in &mut self.rows { if r.wait.is_some_and(|w| w.0 == id) { r.wait = None; } } if l.error.is_some() { self.note = Some("achievements.refused"); } return; }
        if l.error.is_some() {
            let waited = self.rows.iter().any(|r| r.wait.is_some());
            for r in &mut self.rows { r.wait = None; }
            self.session = None;
            if waited { self.note = Some("achievements.noConnect"); }
        }
    }
    fn change(&mut self, ctx: &Ctx, api: Option<String>, on: bool) {
        if ctx.demo() { return; }
        let Some(app) = self.game.as_ref().map(|g| g.app) else { return };
        self.note = None;
        let (said, wake) = (self.said.clone(), ctx.waker.clone());
        let s = self.session.get_or_insert_with(|| Session::open(app, move |l| { said.lock().unwrap_or_else(|e| e.into_inner()).push(l); wake.wake(); }));
        let id = s.send(api.as_deref(), on);
        for r in self.rows.iter_mut().filter(|r| !r.a.protected && r.on() != on && api.as_ref().is_none_or(|a| *a == r.a.api)) { r.wait = Some((id, on)); }
    }

    pub fn show(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        self.frame(ui, ctx);
        ui.card_in(lay().gap(12.0), |ui| {
            ui.row(lay().gap(18.0), |ui| { self.picker(ui, ctx); self.progress(ui); });
            if !self.open {
                let bg = ui.theme.box_fill;
                ui.row(lay().pads(14.0, 9.0, 9.0, 9.0).gap(12.0).radius(16.0).bg(bg), |ui| {
                    ui.text_in(Text::new(t("achievements.closed")).wrap(), lay().grow());
                    if Button::new(&t("achievements.openSteam")).kind(Kind::Accent).show(ui).clicked { kairos_win::open("steam://open/main"); }
                });
            }
            if self.running { ui.notice(ToastKind::Warning, &t("achievements.running")); }
            if let Some(n) = self.note { ui.notice(ToastKind::Warning, &t(n)); }
            if self.reading.busy() { ui.row(lay().gap(10.0), |ui| { let c = ui.theme.accent; ui.spinner(18.0, c); ui.text(Text::new(t("achievements.loading")).muted()); }); }
        });
        if !self.rows.is_empty() { self.list(ui, ctx); ui.caption(&t("achievements.whileChanging")); }
        else if self.game.is_none() { ui.card_in(lay().h(230.0), |ui| ui.empty("trophy", &t("achievements.pick"), &t("achievements.about"), |_| {})); }
    }

    fn picker(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        let (bg, line) = (ui.theme.field, ui.theme.stroke_strong);
        let g = self.game.clone();
        let r = ui.sensed_row(lay().grow().min_h(60.0).pads(8.0, 8.0, 14.0, 8.0).gap(14.0).radius(16.0).bg(bg).stroke(line, 1.0), Sense::CLICK | Sense::FOCUS, |ui, r| {
            let (h, over) = (ui.fade(r.id.with("h"), r.hovered), ui.theme.hover_fill);
            ui.under(|p| { let q = p.rect(); p.fill(q, 16.0, over.fade(h)); });
            game_picture(ui, g.as_ref().and_then(|g| g.picture.as_deref()), 92.0);
            ui.col(lay().grow().gap(2.0), |ui| match &g {
                Some(g) => { ui.text(Text::new(ltr(&g.name)).size(14.0).semi()); ui.text(Text::new(count("count.achievements", if self.rows.is_empty() { g.total as u64 } else { self.rows.len() as u64 })).size(12.0).muted()); }
                None => { ui.text(Text::new(t("achievements.pick")).size(14.0).semi()); }
            });
            let c = ui.theme.text2;
            ui.icon("caret-down", 15.0, c);
        });
        ui.name(r.id, &t("achievements.pick"), Role::Choice);
        if r.clicked { self.picking = !self.picking; }
        let lines = self.games.iter().map(|g| Line { picture: Some(g.picture.clone().unwrap_or_default()), about: tf("achievements.of", &[&g.unlocked.to_string(), &count("count.achievements", g.total as u64)]), ..Line::new("game-controller", ltr(&g.name)) }).collect();
        let none = t(if self.looking.busy() { "achievements.loadingGames" } else { "achievements.noGames" });
        let hit = list_under(ui, &r, &mut self.picking, 400.0, &mut self.find, &[(String::new(), lines)], &none, |_| false);
        if let Some((_, n)) = hit { let g = self.games[n].clone(); self.pick(ctx, g); }
    }
    fn progress(&self, ui: &mut Ui) {
        if self.rows.is_empty() { return; }
        let (has, all) = (self.rows.iter().filter(|r| r.on()).count(), self.rows.len());
        ui.col(lay().w(230.0).gap(8.0), |ui| {
            ui.text(Text::new(tf("achievements.progress", &[&has.to_string(), &all.to_string(), &(has * 100 / all).to_string()])).size(12.5).muted());
            ui.progress(has as f32 / all as f32);
        });
    }

    fn list(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        let could = |on: bool| self.rows.iter().filter(|r| !r.a.protected && r.on() != on).count();
        let (unlock, lock, busy) = (could(true), could(false), self.rows.iter().any(|r| r.wait.is_some()));
        let mut turn: Option<(Option<String>, bool)> = None;
        let narrow = ui.size().x < 1000.0;
        ui.card_in(lay().gap(12.0), |ui| {
            if narrow { TextField::new(&mut self.search).search().hint(&t("achievements.search")).show(ui); }
            ui.row(lay().gap(10.0), |ui| {
                ui.segmented(&mut self.show, &[(Show::All, t("achievements.all").as_str()), (Show::Unlocked, &t("achievements.showUnlocked")), (Show::Locked, &t("achievements.showLocked"))]);
                if narrow { ui.spacer(); } else { ui.col(lay().grow(), |ui| { TextField::new(&mut self.search).search().hint(&t("achievements.search")).show(ui); }); }
                if Button::new(&t("achievements.unlockAll")).enabled(self.open && unlock > 0 && !busy).show(ui).clicked { self.ask = Some(true); }
                if Button::new(&t("achievements.lockAll")).danger().enabled(self.open && lock > 0 && !busy).show(ui).clicked { self.ask = Some(false); }
            });
            let search = self.search.trim().to_lowercase();
            let shown: Vec<usize> = (0..self.rows.len()).filter(|&i| { let r = &self.rows[i]; (self.show == Show::All || r.on() == (self.show == Show::Unlocked)) && r.matches(&search) }).collect();
            if shown.is_empty() { ui.row(lay().h(70.0).center(), |ui| { ui.text(Text::new(t("picker.noResults")).muted()); }); }
            let app = self.game.as_ref().map_or(0, |g| g.app);
            let (rows, open, demo) = (&mut self.rows, self.open, ctx.demo());
            ui.rows(shown.len(), 70.0, 6.0, |ui, n| { let r = &mut rows[shown[n]]; if let Some(on) = achievement(ui, r, app, open, demo) { turn = Some((Some(r.a.api.clone()), on)); } });
        });
        let on = self.ask == Some(true);
        let mut open = self.ask.is_some();
        let q = (t(if on { "achievements.unlockAll" } else { "achievements.lockAll" }), tf(if on { "achievements.confirmUnlock" } else { "achievements.confirmLock" }, &[&count("count.achievements", if on { unlock } else { lock } as u64)]), t("clips.cancel"));
        if ui.ask(&mut open, Question { title: &q.0, text: &q.1, yes: &q.0, no: &q.2, danger: !on }) { turn = Some((None, on)); }
        if !open { self.ask = None; }
        if let Some((api, on)) = turn { self.change(ctx, api, on); }
    }
}

/// One line of the list; what its switch was turned to.
fn achievement(ui: &mut Ui, r: &mut Row, app: u32, open: bool, demo: bool) -> Option<bool> {
    let mut turned = None;
    let bg = ui.theme.box_fill;
    let icon = if r.on() { r.a.icon.clone() } else if r.a.icon_locked.is_empty() { r.a.icon.clone() } else { r.a.icon_locked.clone() };
    let tip = if r.a.protected { "achievements.protectedTip" } else if r.a.keeps { "achievements.keeps" } else if r.a.linked { "achievements.linkedTip" } else { "" };
    ui.key(&r.a.api.clone(), |ui| {
        let line = ui.sensed_row(lay().h(70.0).pads(12.0, 0.0, 14.0, 0.0).gap(14.0).radius(14.0).bg(bg), Sense::HOVER, |ui, _| {
            ui.row(lay().fit(), |ui| Thumb::new(("achievement", app, &icon)).lay(lay().size(46.0, 46.0)).radius(10.0).icon(if r.on() { "trophy" } else { "lock" }).show(ui, move || if demo { None } else { decode(&steam::icon(app, &icon, true)?, 128).ok() }));
            ui.col(lay().grow().gap(2.0), |ui| {
                ui.row(lay().gap(8.0), |ui| {
                    ui.text(Text::new(r.name()).size(13.5).semi());
                    if r.veiled() && ui.link(&t("achievements.show")).clicked { r.revealed = true; }
                    if r.a.protected { let c = ui.theme.text2; ui.badge(&t("achievements.protected"), c); }
                });
                let about = r.about();
                if !about.is_empty() { ui.text(Text::new(about).size(12.0).muted().lines(2)); }
            });
            ui.col(lay().fit_w().gap(2.0).align(Align::End), |ui| {
                if let Some(p) = r.a.percent {
                    // A gold trophy's share, as the notifications count it.
                    let c = if p < 10.0 { ui.theme.warning } else { ui.theme.text };
                    let p = (p * 10.0).round() / 10.0;
                    ui.text(Text::new(tf("achievements.players", &[&if p.fract() == 0.0 { format!("{p:.0}") } else { format!("{p:.1}") }])).size(12.0).color(c));
                }
                let state = if !r.on() { t("achievements.locked") } else if r.a.unlocked && r.a.time > 0 { tf("achievements.unlockedOn", &[&date(r.a.time)]) } else { t("achievements.unlocked") };
                ui.text(Text::new(state).size(12.0).muted());
            });
            let mut on = r.on();
            let able = open && !r.a.protected && r.wait.is_none();
            let s = ui.enabled(able, |ui| ui.toggle(&mut on));
            ui.name(s.id, &r.name(), Role::Toggle);
            if s.changed { turned = Some(on); }
        });
        if !tip.is_empty() { line.tip(ui, t(tip)); }
    });
    turned
}

/// "12 March 2026" in the window's language.
fn date(unix: u32) -> String {
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::Globalization::{ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx};
    use windows::core::PCWSTR;
    let (y, m, d) = kairos_core::log::civil((unix as i64).div_euclid(86_400));
    let at = SYSTEMTIME { wYear: y as u16, wMonth: m as u16, wDay: d as u16, ..Default::default() };
    // Arabic alone would be Saudi Arabia's, with its own calendar.
    let place = kairos_win::wide(match language() { "ar" => "ar-EG", "zh-Hans" => "zh-CN", l => l });
    let how = kairos_win::wide(t("date.dayMonthYear"));
    let mut b = [0u16; 80];
    let n = unsafe { GetDateFormatEx(PCWSTR(place.as_ptr()), ENUM_DATE_FORMATS_FLAGS(0), Some(&at), PCWSTR(how.as_ptr()), Some(&mut b), PCWSTR::null()) };
    if n > 0 { kairos_win::from_wide(&b) } else { ltr(&format!("{y}-{m:02}-{d:02}")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(api: &str, unlocked: bool, hidden: bool, protected: bool) -> Row { Row { a: Achievement { api: api.into(), name: format!("Name {api}"), unlocked, hidden, protected, ..Default::default() }, wait: None, revealed: false } }
    #[test]
    fn what_steam_says_settles_the_rows() {
        let mut p = Achievements { rows: vec![row("A", false, false, false), row("B", true, true, false)], ..Default::default() };
        p.rows[0].wait = Some((3, true));
        assert!(p.rows[0].on());
        p.hear(Said { api: Some("A".into()), unlocked: true, time: 9, ..Default::default() });
        p.hear(Said { done: Some(3), ..Default::default() });
        assert!(p.rows[0].wait.is_none() && p.rows[0].a.unlocked && p.note.is_none());
        p.rows[1].wait = Some((4, false));
        p.hear(Said { error: Some("ended".into()), ..Default::default() });
        assert!(p.rows[1].on() && p.note == Some("achievements.noConnect"), "a change nobody took goes back");
    }
    #[test]
    fn a_hidden_one_is_not_found_by_its_real_name() {
        let r = row("Ending", false, true, false);
        assert!(r.veiled() && !r.matches("ending"));
        assert!(row("Ending", true, true, false).matches("ending"));
    }
}
