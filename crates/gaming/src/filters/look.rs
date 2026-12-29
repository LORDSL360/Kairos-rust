//! The looks: what each gives Kairos.fx, their tabs, and the preset file the running game reads again.
use std::fmt::Write;

macro_rules! looks { ($($v:ident $id:literal $key:literal [$($n:literal),*]),* $(,)?) => {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Look { $($v),* }
    impl Look {
        pub const ALL: &'static [Look] = &[$(Look::$v),*];
        /// Its name in the settings file.
        pub fn id(self) -> &'static str { match self { $(Look::$v => $id),* } }
        /// Its name's key in the language files.
        pub fn label(self) -> &'static str { match self { $(Look::$v => $key),* } }
        fn made(self) -> [i32; 13] { match self { $(Look::$v => [$($n),*]),* } }
    }
} }
looks! {
    // Sharpness, vibrance, clarity, contrast, brightness, warmth, fade, vignette, filmic, glow, dehaze, tone, grain
    Vivid "vivid" "editor.look.vivid" [40, 45, 20, 15, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    Sharp "sharp" "editor.look.sharp" [70, 10, 35, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    Cinematic "cinematic" "editor.look.cinematic" [25, -15, 25, 35, -10, 10, 0, 35, 0, 0, 0, 0, 0],
    Warm "warm" "editor.look.warm" [35, 20, 15, 10, 0, 45, 0, 0, 0, 0, 0, 0, 0],
    Cool "cool" "editor.look.cool" [35, 10, 15, 10, 0, -45, 0, 0, 0, 0, 0, 0, 0],
    Bright "bright" "filters.bright" [40, 25, 30, -5, 40, 0, 0, 0, 0, 0, 0, 0, 0],
    Retro "retro" "editor.look.retro" [15, -35, 10, 20, 0, 30, 40, 40, 0, 0, 0, 0, 0],
    Realistic "realistic" "filters.look.realistic" [30, 10, 20, 5, 0, 0, 0, 10, 40, 5, 25, 5, 0],
    Hdr "hdr" "filters.look.hdr" [35, 25, 35, 0, 5, 0, 0, 0, 50, 15, 30, 0, 0],
    Clarity "clarity" "filters.look.clarity" [40, 10, 40, 5, 0, 0, 0, 0, 15, 0, 50, 0, 0],
    Crisp "crisp" "filters.look.crisp" [60, 15, 30, 15, 0, 0, 0, 0, 20, 0, 15, 0, 0],
    NaturalPlus "naturalPlus" "filters.look.naturalPlus" [20, 15, 15, 5, 0, 0, 0, 0, 20, 5, 10, 0, 0],
    Deep "deep" "filters.look.deep" [30, 30, 20, 20, -10, 0, 0, 20, 45, 0, 20, 0, 0],
    Remaster "remaster" "filters.look.remaster" [45, 25, 30, 10, 0, 0, 0, 0, 35, 25, 25, 0, 0],
    Film "film" "filters.look.film" [15, -5, 10, 5, 0, 0, 10, 20, 45, 15, 0, 25, 25],
    Blockbuster "blockbuster" "filters.look.blockbuster" [30, 15, 25, 25, 0, 0, 0, 25, 40, 30, 0, 35, 0],
    Dramatic "dramatic" "filters.look.dramatic" [30, -10, 35, 30, -15, 0, 0, 50, 45, 0, 0, 15, 0],
    Epic "epic" "filters.look.epic" [25, 20, 25, 10, 5, 0, 0, 20, 30, 45, 20, 15, 0],
    Gritty "gritty" "filters.look.gritty" [50, -40, 50, 25, 0, 0, 0, 25, 30, 0, 25, 0, 30],
    Moody "moody" "filters.look.moody" [15, -25, 20, 10, -20, 0, 5, 40, 35, 10, 0, -20, 0],
    SoftFilm "softFilm" "filters.look.softFilm" [10, 0, 5, -10, 5, 0, 20, 10, 25, 25, 0, 15, 15],
    Dreamy "dreamy" "filters.look.dreamy" [0, 10, 0, -15, 15, 0, 15, 0, 10, 60, 0, 10, 0],
    Lush "lush" "filters.look.lush" [30, 50, 25, 10, 0, 0, 0, 0, 25, 10, 20, 0, 0],
    Sunny "sunny" "filters.look.sunny" [25, 30, 20, 5, 15, 20, 0, 0, 20, 35, 0, 20, 0],
    Misty "misty" "filters.look.misty" [0, -15, 0, -20, 10, 0, 30, 0, 10, 35, 0, -10, 0],
    Gloomy "gloomy" "filters.look.gloomy" [20, -45, 25, 15, -20, -10, 0, 45, 40, 0, 0, -15, 0],
    Night "night" "filters.look.night" [20, -20, 20, 20, -25, -25, 0, 35, 45, 30, 0, -25, 0],
}
impl Look {
    /// A look by its settings name; an unknown one is Vivid, a new game's look.
    pub fn of(id: &str) -> Look { Look::ALL.iter().copied().find(|l| l.id().eq_ignore_ascii_case(id)).unwrap_or(Look::Vivid) }
}

/// The page's tabs and what each shows, in order; None is Original (the filters off, "filters.original").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab { Kairos, Realism, Cinematic, Atmosphere }
impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Kairos, Tab::Realism, Tab::Cinematic, Tab::Atmosphere];
    /// Its name's key (the first tab carries the program's name).
    pub fn label(self) -> &'static str { match self { Tab::Kairos => "Kairos", Tab::Realism => "filters.group.realism", Tab::Cinematic => "filters.group.cinematic", Tab::Atmosphere => "filters.group.atmosphere" } }
    pub fn looks(self) -> &'static [Option<Look>] {
        macro_rules! some { ($($l:ident)*) => { &[$(Some(Look::$l)),*] } }
        match self {
            Tab::Kairos => &[None, Some(Look::Vivid), Some(Look::Sharp), Some(Look::Cinematic), Some(Look::Warm), Some(Look::Cool), Some(Look::Bright), Some(Look::Retro)],
            Tab::Realism => some![Realistic Hdr Clarity Crisp NaturalPlus Deep Remaster],
            Tab::Cinematic => some![Film Blockbuster Dramatic Epic Gritty Moody SoftFilm],
            Tab::Atmosphere => some![Dreamy Lush Sunny Misty Gloomy Night],
        }
    }
    pub fn of(look: Option<Look>) -> Tab { Tab::ALL.into_iter().find(|t| t.looks().contains(&look)).unwrap_or(Tab::Kairos) }
}

/// The strength each look is made at (the bar's middle); 100 is twice as much, 0 nothing.
pub const MIDDLE: u32 = 50;

/// What Kairos.fx gets, in percent: sharpness, clarity, fade, vignette, filmic, glow, dehaze and grain 0 to 100, the others
/// -100 to 100. All 0 and no edges: the game as it draws itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Values {
    pub sharpness: i32, pub vibrance: i32, pub clarity: i32, pub contrast: i32, pub brightness: i32, pub warmth: i32, pub fade: i32,
    pub vignette: i32, pub filmic: i32, pub glow: i32, pub dehaze: i32, pub tone: i32, pub grain: i32,
    /// Smooth edges, no part of a look.
    pub edges: bool,
}
impl Values {
    /// A look at a strength of 0 to 100.
    pub fn of(look: Look, strength: u32, edges: bool) -> Values {
        let k = strength.min(100) as f64 / MIDDLE as f64;
        let [sharpness, vibrance, clarity, contrast, brightness, warmth, fade, vignette, filmic, glow, dehaze, tone, grain] = look.made().map(|v| (v as f64 * k).round() as i32);
        Values { sharpness, vibrance, clarity, contrast, brightness, warmth, fade, vignette, filmic, glow, dehaze, tone, grain, edges }.clamped()
    }
    pub fn of_game(g: &kairos_core::settings::FilteredGame) -> Values { Values::of(Look::of(&g.look), g.strength, g.edges) }
    pub fn clamped(self) -> Values {
        let (up, both) = (|v: i32| v.clamp(0, 100), |v: i32| v.clamp(-100, 100));
        Values {
            sharpness: up(self.sharpness), vibrance: both(self.vibrance), clarity: up(self.clarity), contrast: both(self.contrast), brightness: both(self.brightness),
            warmth: both(self.warmth), fade: up(self.fade), vignette: up(self.vignette), filmic: up(self.filmic), glow: up(self.glow), dehaze: up(self.dehaze),
            tone: both(self.tone), grain: up(self.grain), edges: self.edges,
        }
    }
    /// Kairos.fx's uniforms by name, as it takes them (percent / 100): the preset's lines, and what a shader of the same steps needs.
    pub fn uniforms(self) -> [(&'static str, f32); 13] {
        let v = self.clamped();
        [("Brightness", v.brightness), ("Clarity", v.clarity), ("Contrast", v.contrast), ("Dehaze", v.dehaze), ("Fade", v.fade), ("Filmic", v.filmic), ("Glow", v.glow),
            ("Grain", v.grain), ("Sharpness", v.sharpness), ("Tone", v.tone), ("Vibrance", v.vibrance), ("Vignette", v.vignette), ("Warmth", v.warmth)].map(|(n, p)| (n, p as f32 / 100.0))
    }
    /// The preset file. Edges are smoothed first, so sharpening never brings the jagged ones back.
    pub fn preset(self) -> String {
        let mut s = format!("Techniques={}Kairos@Kairos.fx\r\nTechniqueSorting=KairosEdges@Kairos.fx,Kairos@Kairos.fx\r\n\r\n[Kairos.fx]\r\n", if self.edges { "KairosEdges@Kairos.fx," } else { "" });
        for (name, v) in self.uniforms() { let _ = write!(s, "{name}={v:.2}\r\n"); }
        s
    }
}
/// A game whose screen colours move into its filters: that level (50 to 100) as Vivid's strength, never below the look as made.
pub fn strength_from_screen(level: u32) -> u32 { level.clamp(MIDDLE, 100) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn looks_scale_with_the_strength_and_the_preset_holds_them() {
        let vivid = Values::of(Look::Vivid, 50, false);
        assert_eq!(vivid, Values { sharpness: 40, vibrance: 45, clarity: 20, contrast: 15, ..Default::default() });
        assert_eq!(Values::of(Look::Vivid, 100, false), Values { sharpness: 80, vibrance: 90, clarity: 40, contrast: 30, ..Default::default() });
        for l in Look::ALL { assert_eq!(Values::of(*l, 0, false), Values::default()); assert_eq!(Look::of(l.id()), *l); }
        assert_eq!(Values::of(Look::Sharp, 100, false).sharpness, 100, "never past a value's range");
        assert_eq!(Values::of(Look::Hdr, 50, false), Values { sharpness: 35, vibrance: 25, clarity: 35, brightness: 5, filmic: 50, glow: 15, dehaze: 30, ..Default::default() });
        let retro = Values::of(Look::Retro, 50, false).preset();
        for part in ["Techniques=Kairos@Kairos.fx\r\n", "Sharpness=0.15\r\n", "Vibrance=-0.35\r\n", "Warmth=0.30\r\n", "Fade=0.40\r\n", "Vignette=0.40\r\n"] { assert!(retro.contains(part), "{part}"); }
        assert!(Values { edges: true, ..vivid }.preset().contains("Techniques=KairosEdges@Kairos.fx,Kairos@Kairos.fx"));
        assert_eq!((strength_from_screen(75), strength_from_screen(20), Look::of("nope")), (75, 50, Look::Vivid));
    }
    #[test]
    fn each_look_is_in_one_tab_and_has_its_words() {
        for l in Look::ALL.iter().map(|l| Some(*l)).chain([None]) { assert_eq!(Tab::ALL.iter().filter(|t| t.looks().contains(&l)).count(), 1, "{l:?}"); }
        assert!(Tab::ALL.iter().all(|t| t.looks().len() <= 8) && Tab::Kairos.looks()[0].is_none());
        assert_eq!((Tab::of(Some(Look::Film)), Tab::of(None)), (Tab::Cinematic, Tab::Kairos));
        for key in Look::ALL.iter().map(|l| l.label()).chain(Tab::ALL.iter().skip(1).map(|t| t.label())) { assert_ne!(kairos_core::text::t(key), key); }
    }
    #[test]
    fn every_value_is_a_uniform_of_the_effect() {
        let effect = include_str!("../../../../assets/filters/Kairos.fx");
        for (name, _) in Values::default().uniforms() { assert!(effect.contains(&format!("uniform float {name} ")), "{name}"); }
    }
}
