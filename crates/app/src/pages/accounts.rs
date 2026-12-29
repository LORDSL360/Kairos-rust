use crate::shell::{Ctx, Page, PageId, page_body};
use kairos_uikit::Ui;

struct Here;
pub fn page() -> Box<dyn Page> { Box::new(Here) }
impl Page for Here { fn show(&mut self, ui: &mut Ui, _ctx: &mut Ctx) { page_body(ui, PageId::Accounts, |_| {}); } }
