use crate::geom::*;
use crate::image::Pixels;
use crate::layout::*;
use crate::text::Text;
use crate::ui::{Response, ToastKind, Ui};

/// A thumbnail: read in the background, faded in, covering its place with round corners.
pub struct Thumb<'a> { key: Id, l: Lay, radius: f32, icon: &'a str, zoom: f32 }
impl<'a> Thumb<'a> {
    /// `key`: whatever tells this picture from others (its path and date).
    pub fn new(key: impl std::hash::Hash) -> Thumb<'a> { Thumb { key: Id::new(key), l: lay().wide().aspect(16.0 / 9.0), radius: 14.0, icon: "image", zoom: 1.0 } }
    pub fn lay(mut self, l: Lay) -> Self { self.l = l; self }
    pub fn radius(mut self, px: f32) -> Self { self.radius = px; self }
    /// Shown while there is no picture, or when it cannot be read.
    pub fn icon(mut self, name: &'a str) -> Self { self.icon = name; self }
    /// The picture bigger inside its frame (a hover).
    pub fn zoom(mut self, k: f32) -> Self { self.zoom = k; self }
    /// `load` runs on a background thread when the picture is not in memory; bring it down to about the size it shows at.
    #[track_caller]
    pub fn show(self, ui: &mut Ui, load: impl FnOnce() -> Option<Pixels> + Send + 'static) -> Response {
        let id = ui.id();
        let (i, failed) = ui.thumb(self.key, load);
        let k = ui.anim_from(id.with(self.key), if i.is_some() { 1.0 } else { 0.0 }, i.is_some() as u8 as f32, 200.0);
        let (back, ink) = (ui.theme.tile, ui.theme.on_video.fade(if failed { 0.35 } else { 0.18 }));
        ui.canvas_id(id, self.l.radius(self.radius), Sense::NONE, |p, _| {
            let r = p.rect();
            if k < 1.0 { p.fill(r, self.radius, back); let s = (r.h * 0.26).clamp(16.0, 40.0); p.icon(self.icon, Rect::around(r.center(), s, s), ink); }
            let Some(i) = &i else { return };
            if self.zoom <= 1.0 { p.covered(i, r, self.radius, k); return; }
            // Bigger means a smaller part of the picture.
            let s = Rect::of_size(i.size()).fit(r.w / r.h.max(1.0), false);
            let s = Rect::around(s.center(), s.w / self.zoom, s.h / self.zoom);
            p.image_part(i, s, r, self.radius, k);
        })
    }
}

impl Ui {
    /// Kairos's drawn name, `h` high, in the language's own letters: light ones in the text's colour, rose ones in the accent's.
    #[track_caller]
    pub fn wordmark(&mut self, h: f32) -> Response {
        let id = self.id();
        let (ar, t) = (kairos_core::text::language() == "ar", &self.theme);
        let (text, accent) = (t.text.over(t.bg), t.accent_text);
        let key = format!("wordmark {ar} {} {}", text.0, accent.0);
        let i = match self.assets.get(&key) {
            Some(i) => i.clone(),
            None => {
                let i = self.asset(if ar { "brand/wordmark-ar.png" } else { "brand/wordmark-en.png" }, 360).and_then(|i| i.map(|[_, g, _, a]| {
                    if a == 0 { return [0; 4]; }
                    // Two flat colours, told apart by their green.
                    let c = if (g as u32 * 255 / a as u32) < 0xC0 { accent } else { text };
                    let m = |v: u8| (v as u32 * a as u32 / 255) as u8;
                    [m(c.b()), m(c.g()), m(c.r()), a]
                }));
                self.assets.insert(key, i.clone());
                i
            }
        };
        let w = i.as_ref().map_or(0.0, |i| (h * i.aspect()).round());
        let r = self.canvas_id(id, lay().size(w, h), Sense::NONE, |p, _| if let Some(i) = &i { let r = p.rect(); p.image(i, r, 0.0, 1.0) });
        self.name(id, "Kairos", Role::Image);
        r
    }
    /// A card: `surface`, round, padded; a column inside.
    #[track_caller]
    pub fn card<R>(&mut self, f: impl FnOnce(&mut Ui) -> R) -> R { let id = self.id(); let l = lay().bg(self.theme.surface).radius(22.0).pad_xy(20.0, 16.0); self.boxed(id, Kind::Col, l, Sense::NONE, f) }
    /// A card with a layout of its own over the usual look.
    #[track_caller]
    pub fn card_in<R>(&mut self, l: Lay, f: impl FnOnce(&mut Ui) -> R) -> R {
        let id = self.id();
        let l = Lay { bg: l.bg.or(Some(self.theme.surface.into())), radius: if l.radius > 0.0 { l.radius } else { 22.0 }, pad: if l.pad == [0.0; 4] { [20.0, 16.0, 20.0, 16.0] } else { l.pad }, ..l };
        self.boxed(id, Kind::Col, l, Sense::NONE, f)
    }
    /// One setting: its name and what it does at the start, its control at the end.
    #[track_caller]
    pub fn setting<R>(&mut self, title: &str, about: &str, control: impl FnOnce(&mut Ui) -> R) -> R { let id = self.id(); self.setting_id(id, "", title, about, control) }
    /// The same with an icon first.
    #[track_caller]
    pub fn setting_icon<R>(&mut self, icon: &str, title: &str, about: &str, control: impl FnOnce(&mut Ui) -> R) -> R { let id = self.id(); self.setting_id(id, icon, title, about, control) }
    fn setting_id<R>(&mut self, id: Id, icon: &str, title: &str, about: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
        self.boxed(id, Kind::Row, lay().min_h(48.0).pad_xy(0.0, 7.0).gap(18.0), Sense::NONE, |ui| {
            let c = ui.theme.text2;
            if !icon.is_empty() { ui.icon(icon, 20.0, c); }
            ui.col(lay().grow().gap(1.0).min_w(120.0), |ui| {
                ui.text(Text::new(title).medium().wrap());
                if !about.is_empty() { ui.text(Text::new(about).size(12.0).muted().wrap()); }
            });
            control(ui)
        })
    }
    /// A switch that is a whole setting: a press on its words turns it too.
    #[track_caller]
    pub fn setting_toggle(&mut self, title: &str, about: &str, on: &mut bool) -> Response {
        let id = self.id();
        let row = self.respond(id, Sense::CLICK);
        if row.clicked { *on = !*on; }
        let sw = id.with("switch");
        let mut r = Response::default();
        self.setting_id(id, "", title, about, |ui| { r = ui.toggle_id(sw, on); ui.name(sw, title, Role::Toggle); });
        let n = self.tree.nodes.iter_mut().rev().find(|n| n.id == id).expect("just added");
        (n.sense, n.cursor) = (Sense::CLICK, Some(Cursor::Hand));
        r.changed |= row.clicked;
        r
    }
    /// A quiet line.
    #[track_caller]
    pub fn divider(&mut self) { let id = self.id(); let c = self.theme.stroke; let l = if self.me().kind == Kind::Row { lay().w(1.0).tall() } else { lay().h(1.0).wide() }; self.node(id, Kind::Row, l.bg(c), Sense::NONE); }
    /// A group's name over its cards.
    #[track_caller]
    pub fn section(&mut self, title: &str) { let id = self.id(); self.text_id(id, Text::new(title).size(13.0).semi().muted(), lay().pads(6.0, 10.0, 6.0, 2.0)); }

    /// A small word in a pill. `ink`: its colour (the fill is a veil of it).
    #[track_caller]
    pub fn badge(&mut self, words: &str, ink: Color) { let id = self.id(); self.boxed(id, Kind::Row, lay().fit().h(22.0).pad_xy(9.0, 0.0).center().radius(11.0).bg(ink.fade(0.16)), Sense::NONE, |ui| { ui.text(Text::new(words).size(11.0).semi().color(ink)); }); }
    /// Words over a picture on a dark veil ("1:15").
    #[track_caller]
    pub fn chip(&mut self, icon: &str, words: &str, l: Lay) {
        let id = self.id();
        let (bg, ink) = (self.theme.seek_tip, self.theme.on_video);
        self.boxed(id, Kind::Row, Lay { w: Len::Fit, h: Len::Px(24.0), pad: [9.0, 0.0, 9.0, 0.0], gap: vec2(6.0, 0.0), radius: 12.0, bg: Some(bg.into()), align: Some(Align::Center), justify: Justify::Center, ..l }, Sense::NONE, |ui| {
            if !icon.is_empty() { ui.icon(icon, 15.0, ink); }
            if !words.is_empty() { ui.text(Text::new(words).size(12.0).medium().mono().ltr().color(ink)); }
        });
    }
    /// Words in a coloured box: something to know before going on.
    #[track_caller]
    pub fn notice(&mut self, kind: ToastKind, words: &str) {
        let id = self.id();
        let t = &self.theme;
        let (icon, ink) = match kind { ToastKind::Info => ("info", t.text2), ToastKind::Good => ("check", t.success), ToastKind::Warning => ("warning", t.warning), ToastKind::Bad => ("warning-circle", t.danger) };
        self.boxed(id, Kind::Row, lay().pad_xy(14.0, 10.0).gap(10.0).radius(16.0).bg(ink.fade(0.11)), Sense::NONE, |ui| { ui.icon(icon, 19.0, ink); ui.text_in(Text::new(words).wrap(), lay().grow()); });
    }
    /// Nothing here yet: an icon, a line, an explanation, and what to do (or an empty closure).
    #[track_caller]
    pub fn empty<R>(&mut self, icon: &str, title: &str, about: &str, action: impl FnOnce(&mut Ui) -> R) -> R {
        let id = self.id();
        let (ring, ink) = (self.theme.choice_fill, self.theme.text2);
        self.boxed(id, Kind::Col, lay().fill().center().gap(8.0).pad(24.0), Sense::NONE, |ui| {
            ui.canvas(lay().size(72.0, 72.0), Sense::NONE, |p, _| { let c = p.rect().center(); p.circle(c, 36.0, ring); p.icon_as(icon, Rect::around(c, 34.0, 34.0), ink, true); });
            ui.space(4.0);
            ui.text(Text::new(title).size(15.0).semi().center().wrap());
            if !about.is_empty() { ui.text_in(Text::new(about).muted().center().wrap(), lay().max_w(380.0)); }
            ui.space(6.0);
            action(ui)
        })
    }

    /// How far something is, 0 to 1.
    #[track_caller]
    pub fn progress(&mut self, k: f32) -> Response {
        let id = self.id();
        let k = self.anim(id, k.clamp(0.0, 1.0), 220.0);
        let (track, fill) = (self.theme.stroke_strong, self.theme.accent);
        self.canvas_id(id, lay().h(6.0).wide().min_w(40.0), Sense::NONE, |p, _| { let r = p.rect(); p.fill(r, 3.0, track); if k > 0.0 { let q = p.flip(rect(0.0, 0.0, (r.w * k).max(6.0), 6.0)); p.fill(q, 3.0, fill); } })
    }
    /// The same as a ring, its percent inside when it is big enough.
    #[track_caller]
    pub fn progress_ring(&mut self, k: f32, size: f32) -> Response {
        let id = self.id();
        let k = self.anim(id, k.clamp(0.0, 1.0), 220.0);
        let (track, fill) = (self.theme.stroke_strong, self.theme.accent);
        self.canvas_id(id, lay().size(size, size), Sense::NONE, |p, _| {
            let (c, w) = (p.rect().center(), (size * 0.1).clamp(2.0, 7.0));
            p.ring(c, size / 2.0, w, track);
            p.arc(c, size / 2.0 - w / 2.0, 0.0, k, w, fill);
            if size >= 40.0 { let r = p.rect(); p.text(r, Text::new(format!("{:.0}%", k * 100.0)).size(size * 0.24).semi().center().ltr()); }
        })
    }
    /// Something is going on, for as long as it is written. Only for short waits: it draws every frame.
    #[track_caller]
    pub fn spinner(&mut self, size: f32, c: Color) -> Response {
        let id = self.id();
        self.moving = true;
        let t = (self.now % 1000.0) as f32;
        self.canvas_id(id, lay().size(size, size), Sense::NONE, |p, _| {
            let w = (size * 0.12).max(1.8);
            let long = 0.3 + 0.18 * (t * 3.1).sin();
            p.ring(p.rect().center(), size / 2.0, w, c.fade(0.22));
            p.arc(p.rect().center(), size / 2.0 - w / 2.0, (t * 1.15).fract(), long, w, c);
        })
    }
    /// A sound's loudness and its recent peak, both 0 to 1 along the bar (map decibels yourself).
    #[track_caller]
    pub fn meter(&mut self, level: f32, peak: f32) -> Response {
        let id = self.id();
        let t = &self.theme;
        let (track, low, mid, high) = (t.stroke_strong.fade(0.7), t.success, t.warning, t.danger);
        self.canvas_id(id, lay().h(6.0).wide().min_w(40.0), Sense::NONE, |p, _| {
            // Short marks, lit up to the level: read at a glance, and only what changed moves.
            let s = p.size();
            let n = ((s.x + 2.0) / 6.0).floor().max(1.0);
            let step = (s.x + 2.0) / n;
            for i in 0..n as u32 {
                let k = (i as f32 + 0.5) / n;
                let c = if k > 0.92 { high } else if k > 0.75 { mid } else { low };
                let top = peak > 0.0 && (peak * n) as u32 == i;
                let q = p.flip(rect(i as f32 * step, 0.0, step - 2.0, s.y));
                p.fill(q, 1.5, if k <= level || top { c } else { track });
            }
        })
    }
    /// A number that matters with what it is over it ("CPU", "0.4%").
    #[track_caller]
    pub fn stat(&mut self, label: &str, value: &str) {
        let id = self.id();
        self.boxed(id, Kind::Col, lay().gap(2.0).align(Align::Start), Sense::NONE, |ui| { ui.text(Text::new(label).size(12.0).muted()); ui.text(Text::new(value).size(20.0).semi().ltr()); });
    }
}
