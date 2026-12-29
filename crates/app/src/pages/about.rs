//! What this program is, whom it comes from, and under which licences.
use super::parts::*;
use crate::shell::{Ctx, Page, PageId, page_body};
use kairos_core::text::{ltr, t, tf};
use kairos_core::{info, paths};
use kairos_uikit::*;

/// The page of the original's author where he can be thanked with more than words.
const SUPPORT: &str = "https://creators.sa/bas2l";

struct AboutPage;
pub fn page() -> Box<dyn Page> { Box::new(AboutPage) }
impl Page for AboutPage {
    fn show(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        page_body(ui, PageId::About, |ui| {
            ui.card_in(lay().pad_xy(24.0, 22.0).gap(10.0), |ui| {
                ui.row(lay().gap(18.0), |ui| {
                    let (soft, ink) = (ui.theme.accent_soft, ui.theme.accent_text);
                    ui.canvas(lay().size(64.0, 64.0), Sense::NONE, |p, _| { let r = p.rect(); p.fill(r, 20.0, soft); p.icon_as("record", Rect::around(r.center(), 36.0, 36.0), ink, true); });
                    ui.col(lay().grow().gap(2.0), |ui| {
                        ui.text(Text::new(info::NAME).size(24.0).bold());
                        ui.text(Text::new(tf("general.version", &[&ltr(info::VERSION)])).muted());
                        if let Some(s) = status(ctx).filter(|s| !s.version.is_empty() && s.version != info::VERSION) { warn_line(ui, &tf("about.otherVersion", &[&ltr(&s.version)])); }
                    });
                });
                ui.text(Text::new(t("about.text")).wrap());
                ui.row(lay().gap(10.0).pads(0.0, 4.0, 0.0, 0.0), |ui| if Button::new(&t("about.source")).icon("arrow-square-out").show(ui).clicked { kairos_win::open(info::PROJECT_URL); });
            });
            ui.card_in(lay().pad_xy(24.0, 20.0).gap(10.0), |ui| {
                ui.row(lay().gap(12.0), |ui| { let c = ui.theme.accent_text; ui.icon("heart", 22.0, c); ui.heading(&t("about.thanks")); });
                ui.text(Text::new(t("about.thanksText")).wrap());
                ui.wrap(lay().gap(10.0).pads(0.0, 4.0, 0.0, 0.0), |ui| {
                    if Button::new(&t("donate.open")).icon("heart").primary().show(ui).clicked { kairos_win::open(SUPPORT); }
                    if Button::new(&t("about.original")).icon("arrow-square-out").show(ui).clicked { kairos_win::open(info::ORIGINAL_URL); }
                });
            });
            ui.card_in(lay().pad_xy(24.0, 16.0), |ui| {
                let row = |ui: &mut Ui, title: &str, about: &str, open: &dyn Fn()| ui.setting(title, about, |ui| if ui.icon_button("arrow-square-out", &t("about.open")).clicked { open(); });
                ui.heading(&t("about.licences"));
                ui.space(4.0);
                row(ui, &t("about.licence"), "GPL-2.0-or-later", &|| shipped(&["LICENSE.txt", "LICENSE"]));
                ui.divider();
                row(ui, &t("about.notices"), &t("about.noticesTip"), &|| shipped(&["THIRD-PARTY-NOTICES.md", "THIRD-PARTY-NOTICES.txt", "licenses"]));
            });
        });
    }
}
/// Opens the first of these that lies beside the program, else the project's page, which has them all.
fn shipped(names: &[&str]) {
    match names.iter().map(|n| paths::program().join(n)).find(|p| p.exists()) {
        // Windows knows no program for ".md": its folder is shown instead of a question.
        Some(p) if p.extension().is_some_and(|e| e == "md") => { let _ = std::process::Command::new("notepad.exe").arg(p).spawn(); }
        Some(p) => kairos_win::open(p),
        None => kairos_win::open(info::PROJECT_URL),
    }
}
