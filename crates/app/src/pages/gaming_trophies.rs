//! Trophy notifications: a card and a sound for each Steam achievement; the recorder shows them (`kairos_gaming::trophies`).
use crate::pages::parts::*;
use crate::shell::{Ctx, Task};
use kairos_core::ipc::Request;
use kairos_core::text::t;
use kairos_gaming::trophies::{Theme as Look, Tier, theme};
use kairos_uikit::*;
use std::path::Path;

#[derive(Default)]
pub struct Trophies { taking: Task<bool>, tried: Option<f64> }

impl Trophies {
    pub fn show(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        if let Some(own) = self.taking.take() { for t in Tier::ALL { ui.forget_thumb(("cup", t.id())); } ui.forget_thumb("platinum"); ui.toast(if own { Toast::good(t("trophies.taken")) } else { Toast::warning(t("trophies.takeNone")) }); }
        let mut changed = false;
        ui.card(|ui| {
            ui.row(lay().gap(18.0).justify(Justify::Center).pads(0.0, 10.0, 0.0, 14.0), |ui| for tier in Tier::ALL {
                let i = ui.thumb(("cup", tier.id()), move || last_picture(Look::load()?.picture(tier)?)).0;
                let (c, bg) = (ui.theme.accent_text, ui.theme.box_fill);
                ui.key(tier.id(), |ui| ui.canvas(lay().size(92.0, 92.0), Sense::NONE, |p, _| {
                    let r = p.rect();
                    p.fill(r, 22.0, bg);
                    match &i { Some(i) => { let q = r.shrink(12.0).fit(i.aspect(), false); p.image(i, q, 0.0, 1.0); } None => p.icon("trophy", r.shrink(26.0), c) }
                }));
            });
            ui.divider();
            changed |= ui.setting_toggle(&t("trophies.title"), &t("trophies.tip"), &mut ctx.settings.trophies.on).changed;
            if !ctx.settings.trophies.on { return; }
            ui.divider();
            changed |= ui.setting_toggle(&t("trophies.clip"), &t("trophies.clipTip"), &mut ctx.settings.trophies.save_clip).changed;
            if ctx.settings.trophies.save_clip && !ctx.settings.replay.enabled { warn_line(ui, &t("trophies.needsReplay")); }
            ui.divider();
            ui.setting(&t("trophies.sample"), "", |ui| {
                // Two cards follow each other: another press waits for them.
                let left = self.tried.map_or(0.0, |s| s + 12.0 - ui.time());
                if left > 0.0 { ui.repaint_after((left * 1000.0) as u32 + 10); }
                if Button::new(&t("trophies.try")).icon("play").enabled(left <= 0.0).show(ui).clicked { self.tried = Some(ui.time()); send(ctx, Request::TrophyTest); }
            });
            ui.divider();
            ui.setting(&t("trophies.theme"), &t("trophies.themeTip"), |ui| if Button::new(&t("trophies.take")).icon("download-simple").busy(self.taking.busy()).show(ui).clicked && !ctx.demo() { self.taking = Task::run(&ctx.waker, take); });
        });
        ui.notice(ToastKind::Info, &t("trophies.exclusive"));
        if changed { ctx.saved(); }
    }
}
/// The look and sounds of Steam Achievement Notifier, when it is on this PC.
fn take() -> bool {
    if kairos_media::startup().is_err() { return false; }
    let own = theme::import(&|p| {
        let mut r = kairos_media::AudioReader::open(p, 0).ok()?;
        let mut all = vec![];
        while all.len() < 10 * 48_000 * 2 && r.read(&mut all).ok()? {}
        Some(all)
    });
    kairos_media::shutdown();
    own
}

/// A picture, an animated one as it ends, cut to what it covers.
pub fn last_picture(p: &Path) -> Option<Pixels> {
    let whole = if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif")) {
        let mut a = kairos_media::images::Animation::open(p).ok()?;
        for _ in 1..a.len() { a.next().ok()?; }
        let i = a.next().ok()?.0;
        Pixels { w: i.width, h: i.height, bgra: i.pixels.clone() }
    } else { decode(p, 256).ok()? };
    let (w, h) = (whole.w as usize, whole.h as usize);
    let seen = |x: usize, y: usize| whole.bgra[(y * w + x) * 4 + 3] > 20;
    let (mut l, mut t, mut r, mut b) = (w, h, 0, 0);
    for y in 0..h { for x in 0..w { if seen(x, y) { (l, t, r, b) = (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1)); } } }
    if r <= l { return None; }
    let bgra = (t..b).flat_map(|y| whole.bgra[(y * w + l) * 4..(y * w + r) * 4].iter().copied()).collect();
    Some(Pixels { w: (r - l) as u32, h: (b - t) as u32, bgra })
}
