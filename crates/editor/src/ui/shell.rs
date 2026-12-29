use super::*;
pub struct Editor;
impl Editor { pub fn open(_clip: &Path, _host: Host) -> Editor { Editor } }
impl View for Editor { fn show(&mut self, _ui: &mut Ui) -> Vec<Out> { vec![] } }
