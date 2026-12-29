//! The editor's window: what the program that shows it gives and gets.
use kairos_core::settings::Settings;
use kairos_uikit::{Ui, Waker};
use std::path::{Path, PathBuf};

/// What the editor asks of the program around it.
#[derive(Clone, Debug, PartialEq)]
pub enum Out { Close, Share(PathBuf), Saved(PathBuf), Play(PathBuf) }
pub struct Host { pub waker: Waker, pub settings: Settings }

/// An open editor. It fills the window.
pub trait View {
    fn show(&mut self, ui: &mut Ui) -> Vec<Out>;
    /// The window is asked to close; false keeps it (work that is not saved: the next frames ask).
    fn closing(&mut self, _ui: &mut Ui) -> bool { true }
    /// Another thing lies over it, or not any more: it stops playing and takes no keys meanwhile.
    fn front(&mut self, _yes: bool) {}
}
/// Opens the editor on a clip, going on from its draft; None: the file cannot be edited.
pub fn open(_clip: &Path, _host: Host) -> Option<Box<dyn View>> { None }
