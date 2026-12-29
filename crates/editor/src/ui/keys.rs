//! The keyboard, and the sheet that shows it.
use super::state::{EditorState, Mode, Tab, Tile, Tool};
use kairos_core::edit::ShapeKind;
use kairos_core::text::t;
use kairos_uikit::{Align, Mods, ModalOptions, Text, Ui, lay, vk};

// Keys the toolkit has no name for: / and ?, \, and the number pad's + and -.
const SLASH: u16 = 0xBF;
const BACKSLASH: u16 = 0xDC;
const ADD: u16 = 0x6B;
const SUBTRACT: u16 = 0x6D;
const FINE: f64 = 0.1;
const STEP: f64 = 1.0;
const ALT_SHIFT: Mods = Mods { ctrl: false, shift: true, alt: true };

/// A text at the playhead, open for typing.
pub fn add_text(st: &mut EditorState) { super::text_edit::add(st); }

/// Every shortcut of the window. A field that is typed in keeps its plain keys (`Ui::shortcut`).
pub fn run(ui: &mut Ui, st: &mut EditorState) {
    let clip = !st.is_picture();
    if ui.shortcut(vk::ESCAPE, Mods::NONE) {
        // One step back each time; it never leaves the editor.
        if st.full { st.full = false; } else if st.typing.is_some() { st.typing = None; } else if st.tool == Tool::Chroma { st.tool = Tool::Select; } else if st.tile.is_some() { super::simple::close(st); }
        else if st.tool != Tool::Select { st.use_tool(st.tool); } else { st.clear_choice(); }
    }
    if ui.shortcut(b'Z' as u16, Mods::CTRL) { st.undo(); }
    if ui.shortcut(b'Y' as u16, Mods::CTRL) || ui.shortcut(b'Z' as u16, Mods::CTRL_SHIFT) { st.redo(); }
    if ui.shortcut(b'S' as u16, Mods::CTRL) { super::export::open(st); }
    if ui.shortcut(SLASH, Mods::SHIFT) || ui.shortcut(vk::F1, Mods::NONE) { st.show_keys = true; }
    if ui.typing() || st.typing.is_some() { return; }
    if ui.shortcut(b'A' as u16, Mods::CTRL) { st.choose_all(); }
    if ui.shortcut(b'C' as u16, Mods::CTRL) { st.copy(); }
    if ui.shortcut(b'X' as u16, Mods::CTRL) && !st.chosen.items.is_empty() { st.copy(); st.delete(false); }
    if ui.shortcut(b'V' as u16, Mods::CTRL) { st.paste(); }
    if ui.shortcut(b'D' as u16, Mods::CTRL) { st.duplicate(); }
    if ui.shortcut(vk::RETURN, Mods::NONE) && let Some(i) = st.one().filter(|i| i.text().is_some()) { st.typing = Some(i.id); }
    if ui.shortcut(vk::DELETE, Mods::NONE) || ui.shortcut(vk::BACK, Mods::NONE) { if st.can_delete() { st.delete(false); } }
    if ui.shortcut(vk::DELETE, Mods::SHIFT) && st.can_delete() { st.delete(true); }
    if ui.shortcut(b'V' as u16, Mods::NONE) { st.use_tool(Tool::Select); }
    if ui.shortcut(b'T' as u16, Mods::NONE) { add_text(st); }
    for (key, tool, tile) in [(b'U', Tool::Shape(ShapeKind::Arrow), Tile::Shapes), (b'P', Tool::Draw, Tile::Draw), (b'B', Tool::Blur, Tile::Blur), (b'C', Tool::Crop, Tile::Crop), (b'Z', Tool::Zoom, Tile::Zoom)] {
        if ui.shortcut(key as u16, Mods::NONE) {
            if tool == Tool::Crop && clip || tool == Tool::Zoom && !clip { continue; }
            if st.memory.mode == Mode::Advanced && matches!(tool, Tool::Draw | Tool::Shape(_)) { st.memory.tab = Tab::Draw; }
            if st.memory.mode == Mode::Simple && super::simple::tiles(!clip).contains(&tile) { super::simple::press(st, tile); } else { st.use_tool(tool); }
        }
    }
    let (next, back) = (ui.take_key(vk::TAB, Mods::CTRL), ui.take_key(vk::TAB, Mods::CTRL_SHIFT));
    if (next || back) && st.memory.mode == Mode::Advanced {
        let all = Tab::all(!clip);
        let at = all.iter().position(|t| *t == st.memory.tab).unwrap_or(0);
        st.memory.tab = all[(at + if next { 1 } else { all.len() - 1 }) % all.len()];
    }
    if !clip { return; }

    if ui.shortcut(vk::SPACE, Mods::NONE) { st.toggle_play(); }
    if ui.shortcut(b'K' as u16, Mods::NONE) { st.pause(); }
    if ui.shortcut(b'L' as u16, Mods::NONE) { st.play(); }
    let was = st.playhead;
    let mut to = None;
    let (left, right) = (ui.shortcut(vk::LEFT, Mods::NONE) || ui.shortcut(b'J' as u16, Mods::NONE), ui.shortcut(vk::RIGHT, Mods::NONE));
    if left { to = Some(was - STEP); }
    if right { to = Some(was + STEP); }
    if ui.shortcut(vk::LEFT, Mods::SHIFT) { to = Some(was - FINE); }
    if ui.shortcut(vk::RIGHT, Mods::SHIFT) { to = Some(was + FINE); }
    if ui.shortcut(vk::HOME, Mods::NONE) { to = Some(0.); }
    if ui.shortcut(vk::END, Mods::NONE) { to = Some(f64::MAX); }
    if ui.shortcut(vk::UP, Mods::NONE) { to = st.p().jump(was, false); }
    if ui.shortcut(vk::DOWN, Mods::NONE) { to = st.p().jump(was, true); }
    if let Some(to) = to { st.seek(to); st.timeline.follow(); }
    if ui.shortcut(vk::OEM_COMMA, Mods::NONE) { st.step(-1); st.timeline.follow(); }
    if ui.shortcut(vk::OEM_PERIOD, Mods::NONE) { st.step(1); st.timeline.follow(); }
    if ui.shortcut(vk::LEFT, Mods::ALT) { st.nudge(-FINE); }
    if ui.shortcut(vk::RIGHT, Mods::ALT) { st.nudge(FINE); }
    if ui.shortcut(vk::LEFT, ALT_SHIFT) { st.nudge(-STEP); }
    if ui.shortcut(vk::RIGHT, ALT_SHIFT) { st.nudge(STEP); }
    if ui.shortcut(b'S' as u16, Mods::NONE) || ui.shortcut(b'B' as u16, Mods::CTRL) { st.split(); }
    if ui.shortcut(b'Q' as u16, Mods::NONE) { st.trim(true); }
    if ui.shortcut(b'W' as u16, Mods::NONE) { st.trim(false); }
    if ui.shortcut(b'M' as u16, Mods::NONE) { if st.chosen.track.is_some() { st.delete(false); } else if st.memory.mode == Mode::Advanced { st.mark(); } }
    if ui.shortcut(b'N' as u16, Mods::NONE) { st.memory.snap = !st.memory.snap; }
    if ui.shortcut(b'F' as u16, Mods::NONE) { st.full = !st.full; }
    if ui.shortcut(vk::OEM_PLUS, Mods::CTRL) || ui.shortcut(ADD, Mods::CTRL) { st.timeline.zoom_by(1.25); }
    if ui.shortcut(vk::OEM_MINUS, Mods::CTRL) || ui.shortcut(SUBTRACT, Mods::CTRL) { st.timeline.zoom_by(0.8); }
    if ui.shortcut(BACKSLASH, Mods::NONE) { st.timeline.fit(); }
}

type Group = (&'static str, &'static [(&'static str, &'static [&'static str])]);
const LEFT: [Group; 3] = [
    ("keys.play", &[("keys.playPause", &["Space"]), ("keys.move", &["←", "→"]), ("keys.fine", &["Shift", "←", "→"]), ("keys.frame", &[",", "."]), ("keys.jump", &["↑", "↓"]), ("keys.ends", &["Home", "End"]), ("keys.jkl", &["J", "K", "L"]), ("editor.marker.add", &["M"]), ("editor.view.full", &["F"])]),
    ("keys.parts", &[("keys.split", &["S"]), ("keys.splitOr", &["Ctrl", "B"]), ("keys.cutBefore", &["Q"]), ("keys.cutAfter", &["W"]), ("keys.ripple", &["Shift", "Delete"])]),
    ("keys.tools", &[("keys.select", &["V"]), ("keys.textTool", &["T"]), ("keys.shapesTool", &["U"]), ("keys.drawTool", &["P"]), ("keys.blurTool", &["B"]), ("keys.zoomTool", &["Z"])]),
];
const RIGHT: [Group; 3] = [
    ("keys.choose", &[("keys.all", &["Ctrl", "A"]), ("keys.addOne", &["Ctrl", "t:keys.click"]), ("keys.range", &["Shift", "t:keys.click"]), ("keys.box", &["t:keys.dragBox"]), ("keys.row", &["t:keys.clickName"]), ("keys.none", &["Esc"]), ("keys.nextTab", &["Ctrl", "Tab"]), ("keys.prevTab", &["Ctrl", "Shift", "Tab"])]),
    ("keys.change", &[("keys.nudge", &["Alt", "←", "→"]), ("keys.copy", &["Ctrl", "C", "V"]), ("keys.duplicate", &["Ctrl", "D"]), ("keys.type", &["Enter"]), ("keys.delete", &["Delete"]), ("keys.undo", &["Ctrl", "Z", "Y"]), ("keys.redo", &["Ctrl", "Shift", "Z"])]),
    ("keys.timeline", &[("keys.zoom", &["Ctrl", "+", "−"]), ("keys.fit", &["\\"]), ("editor.snap", &["N"]), ("keys.shortcuts", &["?"]), ("keys.export", &["Ctrl", "S"])]),
];

pub fn sheet(ui: &mut Ui, st: &mut EditorState) {
    let mut open = st.show_keys;
    if open && ui.shortcut(SLASH, Mods::SHIFT) { open = false; }
    let mut shut = false;
    ui.modal(&mut open, ModalOptions { width: 780., ..Default::default() }, |ui| {
        ui.row(lay().gap(10.), |ui| { ui.text(Text::new(t("editor.shortcuts")).size(17.).semi()); ui.spacer(); shut = ui.icon_button("x", &t("editor.close")).clicked; });
        ui.scroll(lay().h((ui.size().y - 170.).min(600.)), |ui| ui.row(lay().gap(34.).align(Align::Start), |ui| for side in [&LEFT, &RIGHT] {
            ui.col(lay().grow().gap(16.), |ui| for (title, lines) in side.iter() {
                ui.col(lay().gap(1.), |ui| {
                    ui.text_in(Text::new(t(title)).size(11.).semi().muted(), lay().pads(0., 0., 0., 5.));
                    for (what, keys) in lines.iter() {
                        ui.row(lay().h(28.).gap(4.), |ui| {
                            ui.text_in(Text::new(t(what)).size(13.), lay().grow());
                            // Keys are pressed from left to right, whatever the language.
                            ui.ltr(|ui| ui.row(lay().gap(4.), |ui| for k in keys.iter() { cap(ui, k); }));
                        });
                    }
                });
            });
        }));
    });
    if shut { open = false; }
    st.show_keys = open;
}
fn cap(ui: &mut Ui, key: &str) {
    let (bg, line, quiet) = (ui.theme.field, ui.theme.stroke, ui.theme.text2);
    if let Some(words) = key.strip_prefix("t:") { ui.text(Text::new(t(words)).size(12.).color(quiet)); return; }
    ui.row(lay().h(22.).min_w(22.).pad_xy(6., 0.).radius(6.).bg(bg).stroke(line, 1.).center(), |ui| { ui.text(Text::new(key).size(11.).semi().ltr()); });
}
