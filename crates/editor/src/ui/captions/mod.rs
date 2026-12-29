//! Auto captions.
use super::state::EditorState;
use kairos_uikit::Ui;
#[derive(Default)]
pub struct State;
pub fn show(_ui: &mut Ui, _st: &mut EditorState) {}
pub fn open(_st: &mut EditorState) {}
pub fn busy(_st: &EditorState) -> bool { false }
pub fn cancel(_st: &mut EditorState) {}
