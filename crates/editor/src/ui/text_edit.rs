//! Typing in a text where it stands on the picture.
use super::state::{EditorState, View};
use kairos_core::edit::{Id, TextStyle};
use kairos_uikit::Ui;
#[derive(Default)]
pub struct State;
pub fn overlay(_ui: &mut Ui, _st: &mut EditorState, _view: &View) {}
pub fn add(_st: &mut EditorState, _style: Option<TextStyle>) {}
pub fn start(_st: &mut EditorState, _id: Id) {}
pub fn stop(_st: &mut EditorState) {}
