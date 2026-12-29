//! Stickers and emoji: found by name in the user's language, by kind, or in a file of their own.
use super::*;
use crate::ui::Pick;
use kairos_core::text::language;
use std::sync::Arc;

#[derive(Default)]
pub struct State { all: Option<Arc<Vec<Sticker>>>, found: Option<(String, usize, Arc<(Vec<usize>, Vec<usize>)>)> }

const GROUPS: [&str; 6] = ["faces", "hands", "nature", "food", "things", "symbols"];
/// The emoji pictures and their Unicode names, faces first.
const EMOJI: &str = include_str!("emoji.txt");
fn emoji() -> &'static [(&'static str, &'static str)] {
    static ALL: std::sync::LazyLock<Vec<(&str, &str)>> = std::sync::LazyLock::new(|| EMOJI.lines().filter_map(|l| l.split_once(' ')).collect());
    &ALL
}
/// What the words and the chip leave: stickers by all their words, emoji by their names or by a sticker of the same meaning.
fn search_in(all: &[Sticker], find: &str, chip: usize) -> (Vec<usize>, Vec<usize>) {
    let hit = |s: &Sticker| find.is_empty() || s.words_in(language()).to_lowercase().contains(find) || s.name.contains(find);
    let stickers = (0..all.len()).filter(|i| (chip == 0 || GROUPS.get(chip - 1) == Some(&&all[*i].group[..])) && hit(&all[*i])).collect();
    let emojis = if chip == 0 || chip == GROUPS.len() + 1 {
        let same: Vec<String> = if find.is_empty() { vec![] } else {
            all.iter().filter(|s| hit(s)).flat_map(|s| s.words_in("en").to_lowercase().split([',', ' ']).filter(|w| w.len() > 3).map(str::to_string).collect::<Vec<_>>()).collect()
        };
        emoji().iter().enumerate().filter(|(_, e)| find.is_empty() || e.1.contains(find) || e.1.split(' ').any(|w| same.iter().any(|s| s == w))).map(|e| e.0).collect()
    } else { vec![] };
    (stickers, emojis)
}

pub fn pane(ui: &mut Ui, st: &mut EditorState) {
    let all = st.library.stickers.all.get_or_insert_with(|| Arc::new(stickers())).clone();
    let find = search(ui, st, Tab::Stickers);
    let mut words = vec![t("editor.lib.all")];
    words.extend(GROUPS.iter().map(|g| t(&format!("editor.sticker.{g}"))));
    words.push(t("editor.sticker.emoji"));
    let chip = chips(ui, st, Tab::Stickers, &words);
    let me = &mut st.library.stickers;
    let found = match &me.found { Some((f, c, v)) if *f == find && *c == chip => v.clone(), _ => { let v = Arc::new(search_in(&all, &find, chip)); me.found = Some((find.clone(), chip, v.clone())); v } };
    ui.scroll_id(Name::new(("lib-stickers", chip)), lay().grow().pads(0.0, 2.0, 0.0, 12.0).gap(10.0), |ui| {
        if find.is_empty() && chip == 0 {
            if crate::ui::inspector::parts::wide_button(ui, "image", &t("editor.sticker.own"), false).clicked { st.pick(Pick::Image, Place::End); }
        }
        if !found.0.is_empty() {
            ui.cells(found.0.len(), 48.0, 6.0, |w| w, |ui, n| {
                let s = &all[found.0[n]];
                let name = s.name_in(language()).to_string();
                small(ui, st, &name, &format!("stickers/{}.png", s.name), 5.0, || Drag::Sticker(s.name.clone()));
            });
        }
        if !found.1.is_empty() {
            if chip == 0 && find.is_empty() { ui.text(Text::new(t("editor.sticker.emoji").to_uppercase()).size(11.0).semi().muted()); }
            ui.cells(found.1.len(), 36.0, 4.0, |w| w, |ui, n| { let (code, name) = emoji()[found.1[n]]; small(ui, st, name, &format!("emoji/{code}.png"), 5.0, || Drag::Emoji(code.into())); });
        }
        if found.0.is_empty() && found.1.is_empty() { none(ui, &t("picker.noResults")); }
    });
}
/// A little picture without words: its name comes with a rest of the pointer.
fn small(ui: &mut Ui, st: &mut EditorState, name: &str, asset: &str, room: f32, what: impl Fn() -> Drag) {
    let over = ui.theme.ghost_hover;
    let i = { let f = kairos_core::paths::asset(asset); ui.thumb(("sticker", asset), move || decode(&f, 96).ok()).0 };
    let r = ui.key(asset, |ui| ui.canvas(lay().fill().radius(12.0), Sense::DRAG | Sense::CLICK | Sense::FOCUS, |p, r| {
        let (b, h) = (p.rect(), p.anim(r.id.with("h"), r.hovered as u8 as f32, 120.0));
        if h > 0.0 { p.fill(b, 12.0, over.fade(over.a() as f32 / 255.0 * h)); }
        if let Some(i) = &i { let q = b.shrink(room - 2.0 * h); p.image(i, q.fit(i.aspect(), false), 0.0, 1.0); }
    }));
    ui.name(r.id, name, Role::Button);
    ui.tip(&r, name);
    acts(ui, st, &r, name, what);
}
