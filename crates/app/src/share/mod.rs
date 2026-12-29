//! Sharing: the dialog, the cards on the Status page, the foot of the side bar.
use crate::shell::{Ctx, Overlay};
use kairos_uikit::Ui;
use std::path::PathBuf;

/// The sharing dialog for these clips or screenshots.
pub fn open(files: Vec<PathBuf>, _ctx: &mut Ctx) -> Box<dyn Overlay> { Box::new(Dialog { files }) }
struct Dialog { files: Vec<PathBuf> }
impl Overlay for Dialog {
    fn show(&mut self, _ui: &mut Ui, _ctx: &mut Ctx) -> bool { !self.files.is_empty() && { self.files.clear(); true } }
    fn covers(&self) -> bool { false }
}
/// Cards on top of the Status page (an update, the phone, what is being sent), each only when it has something to say.
pub fn cards(_ui: &mut Ui, _ctx: &mut Ctx) {}
/// The foot of the side bar (an update's button, what is being sent). `icons_only`: the bar is 46 wide inside.
pub fn foot(_ui: &mut Ui, _ctx: &mut Ctx, _icons_only: bool) {}
/// The window is asked to close: false keeps it while something is being sent; ask the user, then `ui.command(Cmd::Close)`.
pub fn closing(_ui: &mut Ui, _ctx: &mut Ctx) -> bool { true }
