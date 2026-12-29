use super::state::EditorState;
use kairos_uikit::Ui;
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {}
#[derive(Default)]
pub struct State;
pub fn show(_ui: &mut Ui, _st: &mut EditorState) {}
