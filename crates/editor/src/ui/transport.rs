//! Playing: the bar under (or over) the picture, and Advanced's tools over the timeline.
use super::names::clock;
use super::state::{EditorState, Job, Tool};
use kairos_core::text::t;
use kairos_uikit::{Response, Sense, Slider, Text, Toast, Ui, lay, vec2};

fn small(ui: &mut Ui, icon: &str, name: &str) -> Response { ui.icon_toggle(icon, name, 32., false).tip(ui, name) }

/// Time, a picture back, play, a picture on, the picture saved, loudness, the whole screen. Left to right in every language.
pub fn bar(ui: &mut Ui, st: &mut EditorState) {
    let total = st.p().output();
    ui.ltr(|ui| ui.row(lay().gap(4.), |ui| {
        ui.text(Text::new(clock(st.playhead, true)).size(14.).semi().mono().ltr());
        ui.text(Text::new(format!("/ {}", clock(total, true))).size(12.).mono().muted().ltr());
        ui.space(8.);
        if small(ui, "skip-back", &t("editor.frameBack")).clicked { st.step(-1); st.timeline.follow(); }
        if play(ui, st.playing).clicked { st.toggle_play(); }
        if small(ui, "skip-forward", &t("editor.frameNext")).clicked { st.step(1); st.timeline.follow(); }
        ui.space(6.);
        if small(ui, "camera", &t("viewer.picture")).clicked { picture(st); }
        let v = st.memory.volume;
        if small(ui, if v > 0. { "speaker-high" } else { "speaker-slash" }, &t(if v > 0. { "viewer.mute" } else { "viewer.unmute" })).clicked { st.memory.volume = if v > 0. { 0. } else { 1. }; }
        // A narrow window has room for the times or for this.
        if ui.size().x >= 900. { Slider::new(&mut st.memory.volume, 0.0..=1.0).default(1.0).no_bubble().width(78.).show(ui).tip(ui, t("viewer.volume")); }
        if st.memory.volume != v && let Some(p) = &st.player { p.set_volume(st.memory.volume); }
        if small(ui, if st.full { "corners-in" } else { "corners-out" }, &t(if st.full { "viewer.exitFull" } else { "viewer.fullScreen" })).clicked { st.full = !st.full; }
    }));
}
fn play(ui: &mut Ui, playing: bool) -> Response {
    let name = t(if playing { "viewer.pause" } else { "viewer.play" });
    let (fill, over, ink) = (ui.theme.accent, ui.theme.accent_hover, ui.theme.on_accent);
    let r = ui.canvas(lay().size(38., 38.), Sense::CLICK, |p, r| {
        let k = p.anim(r.id.with("h"), r.hovered as u8 as f32, 120.);
        let c = p.rect().center();
        p.circle(c, if r.down { 17.5 } else { 18. + k }, fill.mix(over, k));
        let b = kairos_uikit::Rect::around(vec2(c.x + if playing { 0. } else { 1. }, c.y), 17., 17.);
        p.icon_as(if playing { "pause" } else { "play" }, b, ink, true);
    });
    ui.name(r.id, &name, kairos_uikit::Role::Button);
    r.tip(ui, name)
}

/// The picture at the playhead as a file beside the clip.
fn picture(st: &mut EditorState) {
    if st.demo || st.viewer.saving.is_some() { return; }
    let Some(gpu) = st.gpu.clone() else { return };
    let (p, at, clip) = (st.p(), st.playhead, st.clip.clone());
    st.viewer.saving = Some(Job::run(&st.waker, move || {
        let name = format!("{} {}", clip.file_stem()?.to_string_lossy(), clock(at, true).replace(':', "-"));
        let file = (1..1000).map(|n| clip.with_file_name(if n == 1 { format!("{name}.png") } else { format!("{name} ({n}).png") })).find(|f| !f.exists())?;
        let mut s = crate::still::Stills::new(&gpu).ok()?;
        s.save(&p, at, &file).inspect_err(|e| kairos_core::warn!("picture: {e}")).ok()?;
        Some(file)
    }));
}
pub fn tick(st: &mut EditorState) {
    let Some(j) = &mut st.viewer.saving else { return };
    match j.take() {
        Some(Some(f)) => { st.viewer.saving = None; st.say(Toast::good(t("editor.savedTitle"))); st.outs.push(super::Out::Saved(f)); }
        Some(None) => { st.viewer.saving = None; st.say(Toast::bad(t("error.generic"))); }
        None => if j.over() { st.viewer.saving = None; },
    }
}

/// Advanced's strip over the layers.
pub fn tools(ui: &mut Ui, st: &mut EditorState) {
    let line = ui.theme.stroke;
    let gap = |ui: &mut Ui| { ui.row(lay().size(1., 18.).bg(line), |_| {}); };
    let clip = !st.is_picture();
    ui.row(lay().h(46.).pad_xy(12., 0.).gap(6.), |ui| {
        ui.spacer();
        let tip = |name: &str, key: &str| if key.is_empty() { t(name) } else { format!("{} · {}", t(name), kairos_core::text::ltr(key)) };
        let tool = |ui: &mut Ui, icon: &str, name: &str, key: &str, on: bool, can: bool| ui.enabled(can, |ui| ui.key(icon, |ui| ui.icon_toggle(icon, &t(name), 34., on).tip(ui, tip(name, key)))).clicked;
        if tool(ui, "cursor", "keys.select", "V", st.tool == Tool::Select, true) { st.use_tool(Tool::Select); }
        if clip {
            if tool(ui, "scissors", "editor.split", "S", false, true) { st.split(); }
            if tool(ui, "trim-start", "editor.trimStart", "Q", false, true) { st.trim(true); }
            if tool(ui, "trim-end", "editor.trimEnd", "W", false, true) { st.trim(false); }
        }
        if tool(ui, "trash", "editor.delete", "Delete", false, st.can_delete()) { st.delete(false); }
        if !clip { return; }
        gap(ui);
        if tool(ui, "snowflake", "editor.part.freeze", "", false, true) { st.freeze(); }
        if tool(ui, "rewind", "editor.part.reverse", "", st.part().is_some_and(|k| k.1.reversed), true) { st.reverse(); }
        gap(ui);
        if tool(ui, if st.voice.busy() { "stop" } else { "microphone" }, "editor.voice.record", "", st.voice.busy(), true) { super::voice::press(ui, st); }
        if tool(ui, "flag", "editor.marker.add", "M", false, true) { st.mark(); }
        gap(ui);
        if tool(ui, "magnet", "editor.snap", "N", st.memory.snap, true) { st.memory.snap = !st.memory.snap; }
        gap(ui);
        zoom(ui, st);
    });
}
/// Further and nearer on the timeline.
pub fn zoom(ui: &mut Ui, st: &mut EditorState) {
    let tl = std::mem::take(&mut st.timeline);
    let mut k = tl.zoom_step(st);
    st.timeline = tl;
    let was = k;
    let quiet = |ui: &mut Ui, icon: &str| ui.icon_toggle(icon, &t("editor.zoom"), 28., false).clicked;
    if quiet(ui, "magnifying-glass-minus") { st.timeline.zoom_by(0.75); }
    Slider::new(&mut k, 0.0..=1.0).default(0.0).no_bubble().width(120.).show(ui).tip(ui, t("editor.zoom"));
    if k != was { let mut tl = std::mem::take(&mut st.timeline); tl.zoom_to_step(st, k); st.timeline = tl; }
    if quiet(ui, "magnifying-glass-plus") { st.timeline.zoom_by(1.35); }
}
