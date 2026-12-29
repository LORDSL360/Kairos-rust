//! Pages without a window: drawn off-screen, clicked and typed into by a test, looked at as pictures.
use crate::geom::*;
use crate::gpu::{self, Gfx};
use crate::input::*;
use crate::layout::Id;
use crate::theme::Theme;
use crate::ui::Ui;
use crate::window::{App, Waker};
use std::path::Path;
use windows::core::Result;

pub struct Stage { pub ui: Ui, gfx: Gfx, clock: f64 }
impl Stage {
    pub fn new(w: f32, h: f32, scale: f32, theme: Theme) -> Result<Stage> {
        kairos_win::com(false);
        let waker = Waker::new();
        waker.set_clock(1.0);
        let mut ui = Ui::new(theme, waker)?;
        let d = gpu::device()?;
        let gfx = Gfx::new(&ui.f, d.clone())?;
        gfx.text_params(ui.fonts.params.as_ref());
        ui.d3d = Some(d);
        ui.size = vec2(w, h);
        ui.scale = scale;
        Ok(Stage { ui, gfx, clock: 1.0 })
    }
    /// One frame, `ms` after the last.
    pub fn frame(&mut self, app: &mut dyn App, ms: f64) {
        self.clock += ms / 1000.0;
        self.ui.waker.set_clock(self.clock);
        if self.ui.waker.taken() { app.woken(&mut self.ui); }
        self.ui.run(self.clock, &mut |ui| app.frame(ui));
        self.ui.cmds.clear();
        self.ui.files_out = None;
    }
    /// Frames until nothing moves and every picture has loaded (3 seconds at most).
    pub fn settle(&mut self, app: &mut dyn App) {
        let t = std::time::Instant::now();
        for _ in 0..400 {
            self.frame(app, 16.0);
            let busy = self.ui.thumbs.busy();
            if !self.ui.moving && !self.ui.again && !busy { break; }
            if t.elapsed().as_secs() > 20 { break; }
            if busy { std::thread::sleep(std::time::Duration::from_millis(5)); }
        }
    }
    pub fn point(&mut self, app: &mut dyn App, p: Vec2) { self.ui.on_move(p); self.settle(app); }
    /// Moves the pointer without waiting for things to rest (inside a drag).
    pub fn ui_move(&mut self, app: &mut dyn App, p: Vec2) { self.ui.on_move(p); self.frame(app, 16.0); }
    pub fn press(&mut self, app: &mut dyn App) { self.ui.on_press(false); self.frame(app, 16.0); }
    pub fn release(&mut self, app: &mut dyn App) { self.ui.on_release(); self.settle(app); }
    pub fn click(&mut self, app: &mut dyn App, p: Vec2) { self.point(app, p); self.press(app); self.release(app); }
    pub fn right_click(&mut self, app: &mut dyn App, p: Vec2) { self.point(app, p); self.ui.on_press(true); self.settle(app); }
    pub fn drag(&mut self, app: &mut dyn App, a: Vec2, b: Vec2) {
        self.point(app, a);
        self.press(app);
        for i in 1..=8 { self.ui.on_move(a + (b - a) * (i as f32 / 8.0)); self.frame(app, 16.0); }
        self.release(app);
    }
    pub fn wheel(&mut self, app: &mut dyn App, notches: f32) { self.ui.on_wheel(vec2(0.0, notches)); self.settle(app); }
    pub fn key(&mut self, app: &mut dyn App, vk: u16, mods: Mods) { self.ui.mods = mods; self.ui.on_key(Key { vk, mods, repeat: false }); self.settle(app); self.ui.mods = Mods::NONE; }
    pub fn type_text(&mut self, app: &mut dyn App, s: &str) { self.ui.acts.text.push_str(s); self.ui.acts.any = true; self.settle(app); }
    /// Lets time pass (a tooltip, a toast).
    pub fn wait(&mut self, app: &mut dyn App, ms: f64) { self.frame(app, ms); self.settle(app); }
    /// Where the widget with these words (or this accessible name) stands; the last one written, if more have them.
    pub fn find(&self, words: &str) -> Option<Rect> {
        self.ui.prev.nodes.iter().rev().find(|n| n.name.as_deref() == Some(words) || n.text.as_ref().is_some_and(|t| t.0.s == words)).map(|n| n.rect)
    }
    pub fn rect_of(&self, id: Id) -> Option<Rect> { self.ui.place_of(id) }
    /// Which of these words do not fit where they stand: a page's quick check for a long language.
    pub fn cut_words(&self) -> Vec<String> {
        self.ui.prev.nodes.iter().filter(|n| n.laid.as_ref().is_some_and(|l| !l.one) && n.text.as_ref().is_some_and(|t| t.0.lines == 1)).filter_map(|n| n.text.as_ref().map(|t| t.0.s.to_string())).collect()
    }

    /// The last frame's pixels, BGRA. Wine smooths no edges, so there it is drawn three times as big and brought down.
    pub fn pixels(&mut self) -> Result<(u32, u32, Vec<u8>)> {
        let k = if gpu::under_wine() { 3 } else { 1 };
        let px = |v: f32| (v * self.ui.scale).round() as u32;
        let (w, h) = (px(self.ui.size.x), px(self.ui.size.y));
        let t = self.gfx.canvas(w * k, h * k)?;
        self.gfx.begin(&t, self.ui.scale * k as f32);
        crate::paint::draw(&mut self.ui, &mut self.gfx);
        self.gfx.end()?;
        let big = self.gfx.read(&t)?;
        if k == 1 { return Ok((w, h, big)); }
        let (k, row) = (k as usize, w as usize * k as usize * 4);
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize { for x in 0..w as usize { for c in 0..4 {
            let sum: u32 = (0..k * k).map(|i| big[(y * k + i / k) * row + (x * k + i % k) * 4 + c] as u32).sum();
            out.push((sum / (k * k) as u32) as u8);
        } } }
        Ok((w, h, out))
    }
    pub fn png(&mut self, path: impl AsRef<Path>) -> Result<()> { let (w, h, px) = self.pixels()?; crate::image::write_png(path.as_ref(), w, h, &px) }
}

/// A page as a picture, once nothing in it moves any more. `w`, `h` in DIPs.
pub fn render_png(app: &mut dyn App, w: f32, h: f32, scale: f32, theme: Theme, path: impl AsRef<Path>) -> Result<()> {
    let mut s = Stage::new(w, h, scale, theme)?;
    s.settle(app);
    s.png(path)
}
