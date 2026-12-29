//! The words Kairos shows: one file per language in assets/lang, built into the program; English fills any gap.
use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

pub struct Lang { pub code: &'static str, pub name: &'static str, pub rtl: bool, json: &'static str }

macro_rules! lang { ($c:literal, $n:literal, $r:literal) => {
    Lang { code: $c, name: $n, rtl: $r, json: include_str!(concat!("../../../assets/lang/", $c, ".json")) }
} }
/// Every language, in the order they are offered.
pub static LANGUAGES: [Lang; 8] = [
    lang!("ar", "العربية", true), lang!("en", "English", false), lang!("zh-Hans", "简体中文", false), lang!("ru", "Русский", false),
    lang!("es", "Español", false), lang!("pt-BR", "Português (Brasil)", false), lang!("de", "Deutsch", false), lang!("fr", "Français", false),
];

type Words = HashMap<String, String>;
fn load(l: &Lang) -> Words { serde_json::from_str(l.json).expect("a language file built into the program") }
static ENGLISH: LazyLock<Words> = LazyLock::new(|| load(&LANGUAGES[1]));
static CURRENT: LazyLock<RwLock<(usize, Words)>> = LazyLock::new(|| RwLock::new((0, load(&LANGUAGES[0]))));

pub fn find(code: &str) -> Option<usize> { LANGUAGES.iter().position(|l| l.code.eq_ignore_ascii_case(code)) }

/// The language Windows shows, when Kairos speaks it ("zh-CN" is zh-Hans, "es-MX" es, "pt-PT" pt-BR), else English.
pub fn for_locale(locale: &str) -> &'static str {
    if let Some(i) = find(locale) { return LANGUAGES[i].code; }
    let l = locale.to_ascii_lowercase();
    match l.split('-').next().unwrap_or("") {
        "zh" if !l.contains("hant") && !l.ends_with("tw") && !l.ends_with("hk") && !l.ends_with("mo") => "zh-Hans",
        "pt" => "pt-BR",
        base => LANGUAGES.iter().find(|x| x.code == base).map_or("en", |x| x.code),
    }
}
pub fn set_language(code: &str) {
    let i = find(code).unwrap_or(1);
    let mut c = CURRENT.write().unwrap();
    if c.0 != i { *c = (i, load(&LANGUAGES[i])); }
}
pub fn language() -> &'static str { LANGUAGES[CURRENT.read().unwrap().0].code }
/// Written right to left: the window, the toasts and the tray menu are mirrored.
pub fn rtl() -> bool { LANGUAGES[CURRENT.read().unwrap().0].rtl }

/// A key's words (the key itself when no language has it).
pub fn t(key: &str) -> String {
    CURRENT.read().unwrap().1.get(key).or_else(|| ENGLISH.get(key)).cloned().unwrap_or_else(|| key.to_string())
}
/// A key's words with {0}, {1}... filled in.
pub fn tf(key: &str, args: &[&str]) -> String {
    let mut s = t(key);
    for (i, a) in args.iter().enumerate() { s = s.replace(&format!("{{{i}}}"), a); }
    s
}
/// A number with its word in the right form, from "{key}.one/two/few/many/other".
pub fn count(key: &str, n: u64) -> String {
    let full = format!("{key}.{}", plural(language(), n));
    let has = CURRENT.read().unwrap().1.contains_key(&full);
    tf(&if has { full } else { format!("{key}.other") }, &[&n.to_string()])
}
pub fn plural(language: &str, n: u64) -> &'static str {
    match language {
        "ar" => match n { 1 => "one", 2 => "two", _ => match n % 100 { 3..=10 => "few", 11..=99 => "many", _ => "other" } },
        "zh-Hans" => "other",
        "ru" => match (n % 10, n % 100) { (1, x) if x != 11 => "one", (2..=4, x) if !(12..=14).contains(&x) => "few", _ => "many" },
        "pt-BR" | "fr" => if n <= 1 { "one" } else { "other" },
        _ => if n == 1 { "one" } else { "other" },
    }
}
/// Keeps a left-to-right run (like "2560×1440") in order inside Arabic text.
pub fn ltr(s: &str) -> String { if rtl() { format!("\u{2066}\u{200E}{s}\u{200E}\u{2069}") } else { s.to_string() } }
/// "5:00", or "1:02:05" from an hour on.
pub fn duration(s: u64) -> String {
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn languages_load_and_fill_gaps() {
        for l in &LANGUAGES { assert!(load(l).len() > 1000, "{}", l.code); }
        assert_eq!(for_locale("es-MX"), "es");
        assert_eq!(for_locale("zh-TW"), "en");
        assert_eq!(for_locale("ar-KW"), "ar");
        assert_eq!(plural("ar", 11), "many");
        assert_eq!(plural("ru", 22), "few");
        assert_eq!(duration(3725), "1:02:05");
    }
}
