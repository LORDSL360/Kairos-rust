//! A game's achievements and stats as Steam keeps them on this PC: what there is (UserGameStatsSchema_<app>.bin) and what an account
//! has of it (UserGameStats_<account>_<app>.bin).
use super::kv::{self, Node};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub fn stats_folder(steam: &Path) -> PathBuf { steam.join(r"appcache\stats") }
pub fn schema_file(steam: &Path, app: u32) -> PathBuf { stats_folder(steam).join(format!("UserGameStatsSchema_{app}.bin")) }
pub fn state_file(steam: &Path, account: u32, app: u32) -> PathBuf { stats_folder(steam).join(format!("UserGameStats_{account}_{app}.bin")) }

#[derive(Clone, Debug, PartialEq)]
pub struct Stat { pub name: String, pub float: bool, pub default: f64, pub only_up: bool, pub protected: bool }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// The game's own key for it.
    pub api: String,
    pub name: String,
    pub description: String,
    pub hidden: bool,
    /// Steam keeps it on its servers: no tool changes it.
    pub protected: bool,
    /// The stat that unlocks it, and at what value.
    pub stat: Option<(String, f64)>,
    /// Its icons' file names on Steam's servers, unlocked and locked.
    pub icon: String,
    pub icon_locked: String,
    /// Where its state is in the account's file: the stat's number and its bit.
    pub at: (u32, u32),
}
#[derive(Clone, Debug, Default)]
pub struct Schema { pub app: u32, pub name: String, pub entries: Vec<Entry>, pub stats: Vec<Stat> }

/// In the language asked for, else English, else whatever there is.
fn localized(display: Option<&Node>, key: &str, language: &str) -> String {
    let Some(d) = display else { return String::new() };
    match d.node(key) {
        Some(words) => words.text(language).filter(|t| !t.is_empty()).or_else(|| words.text("english")).or_else(|| words.0.iter().find(|(k, _)| *k != b"token").and_then(|(k, _)| words.text(std::str::from_utf8(k).ok()?))).unwrap_or_default(),
        None => d.text(key).unwrap_or_default(),
    }
}
fn protects(n: &Node) -> bool { n.number("permission").unwrap_or(0.0) as i64 & 3 != 0 }
fn kind(stat: &Node) -> i64 {
    if let Some(n) = stat.number("type_int").or_else(|| stat.number("type")) { return n as i64; }
    match stat.text("type").unwrap_or_default().to_ascii_uppercase().as_str() { "INT" => 1, "FLOAT" => 2, "AVGRATE" => 3, "ACHIEVEMENTS" => 4, "GROUPACHIEVEMENTS" => 5, _ => 0 }
}

impl Schema {
    /// None: missing, cut short or not a schema. `language`: Steam's name for it ("english", "arabic").
    pub fn read(steam: &Path, app: u32, language: &str) -> Option<Schema> { Schema::parse(&std::fs::read(schema_file(steam, app)).ok()?, language) }
    pub fn parse(bytes: &[u8], language: &str) -> Option<Schema> {
        let root = kv::parse(bytes)?;
        let (app, game) = root.numbered().next()?;
        let mut s = Schema { app, name: game.text("gamename").unwrap_or_default(), ..Default::default() };
        for (id, stat) in game.node("stats").iter().flat_map(|n| n.numbered()) {
            match kind(stat) {
                4 | 5 => for (index, bit) in stat.node("bits").iter().flat_map(|n| n.numbered()) {
                    let Some(api) = bit.text("name").filter(|n| !n.is_empty()) else { continue };
                    let display = bit.node("display");
                    let from_stat = || {
                        let progress = bit.node("progress")?;
                        let value = progress.node("value")?;
                        if !value.text("operation")?.eq_ignore_ascii_case("statvalue") { return None; }
                        Some((value.text("operand1").filter(|o| !o.is_empty())?, progress.number("max_val").filter(|m| *m > 0.0)?))
                    };
                    s.entries.push(Entry {
                        name: localized(display, "name", language), description: localized(display, "desc", language), stat: from_stat(),
                        hidden: display.and_then(|d| d.number("hidden")).unwrap_or(0.0) > 0.0, protected: protects(bit),
                        icon: display.and_then(|d| d.text("icon")).unwrap_or_default(), icon_locked: display.and_then(|d| d.text("icon_gray")).unwrap_or_default(),
                        at: (id, bit.number("bit").map_or(index, |b| b as u32)), api,
                    });
                },
                // An average rate (3) changes only through a call of its own: never written, as if protected.
                k @ 1..=3 => if let Some(name) = stat.text("name").filter(|n| !n.is_empty()) {
                    s.stats.push(Stat { name, float: k != 1, default: stat.number("default").unwrap_or(0.0), only_up: stat.number("incrementonly").unwrap_or(0.0) > 0.0, protected: k == 3 || protects(stat) });
                },
                _ => {}
            }
        }
        Some(s)
    }
    fn stat(&self, name: &str) -> Option<&Stat> { self.stats.iter().find(|s| s.name.eq_ignore_ascii_case(name)) }
    fn writable(&self, name: &str) -> Option<&Stat> { self.stat(name).filter(|s| !s.only_up && !s.protected) }
    /// Its stat cannot be set back: locked, the game may give it back.
    pub fn keeps(&self, e: &Entry) -> bool { e.stat.as_ref().is_some_and(|(s, _)| self.writable(s).is_none()) }

    /// The stats to set back when `locking` are locked, or Steam would unlock them again: each at the highest value of an
    /// achievement on it that stays unlocked below the lowest locked one, else at the stat's start.
    pub fn resets(&self, locking: &[String], unlocked_after: &dyn Fn(&str) -> bool, now: &dyn Fn(&Stat) -> Option<f64>) -> Vec<(&Stat, f64)> {
        let mut lowest: Vec<(&Stat, f64)> = vec![];
        for (stat, at) in self.entries.iter().filter(|e| locking.contains(&e.api)).filter_map(|e| e.stat.as_ref()) {
            let Some(stat) = self.writable(stat) else { continue };
            match lowest.iter_mut().find(|l| l.0.name == stat.name) { Some(l) => l.1 = l.1.min(*at), None => lowest.push((stat, *at)) }
        }
        lowest.into_iter().filter(|(s, low)| now(s).is_some_and(|v| v >= *low)).map(|(s, low)| {
            let kept = self.entries.iter().filter(|e| !locking.contains(&e.api)).filter_map(|e| e.stat.as_ref().filter(|(n, v)| n.eq_ignore_ascii_case(&s.name) && *v < low && unlocked_after(&e.api)));
            (s, kept.map(|k| k.1).reduce(f64::max).unwrap_or(s.default))
        }).collect()
    }
}

/// Which achievements an account has, by their place (`Entry::at`), and when each was unlocked (Unix seconds; 0: not said).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unlocked(pub BTreeMap<(u32, u32), u32>);
impl Unlocked {
    pub fn read(file: &Path) -> Option<Unlocked> { Unlocked::parse(&std::fs::read(file).ok()?) }
    pub fn parse(bytes: &[u8]) -> Option<Unlocked> {
        let root = kv::parse(bytes)?;
        let cache = root.node("cache")?;
        let mut all = BTreeMap::new();
        for (id, stat) in cache.numbered() {
            let times = stat.node("AchievementTimes");
            // An ordinary stat's value is no set of bits: only the schema tells (`has` is asked by its places alone).
            let bits = stat.number("data").unwrap_or(0.0) as i64 as u32;
            for bit in (0..32).filter(|b| bits >> b & 1 != 0) { all.insert((id, bit), 0); }
            for (bit, when) in times.iter().flat_map(|t| &t.0).filter_map(|(k, v)| Some((std::str::from_utf8(k).ok()?.parse::<u32>().ok()?, v))) {
                if let kv::Value::Number(when) = when && bits.checked_shr(bit).unwrap_or(0) & 1 != 0 { all.insert((id, bit), *when as u32); }
            }
        }
        Some(Unlocked(all))
    }
    pub fn has(&self, e: &Entry) -> Option<u32> { self.0.get(&e.at).copied() }
}

#[cfg(test)]
pub mod tests {
    use super::kv::Maker;
    use super::*;

    fn progress(m: &mut Maker, stat: &str, at: f32) {
        m.node("progress", |p| { p.int("min_val", 0).float("max_val", at).node("value", |v| { v.text("operation", "statvalue").text("operand1", stat); }); });
    }
    /// Game 480: stats kills, time (only goes up) and rank (protected); achievements on kills at 10, 50 and 100 (hidden), one on
    /// time, one protected, one plain. `numbers`: types as numbers, the achievements' through type_int over a wrong type.
    pub fn schema(numbers: bool) -> Vec<u8> {
        let mut m = Maker(vec![]);
        let kind = |s: &mut Maker, n: i32, t: &str| { if numbers { s.int("type", n); } else { s.text("type", t); } };
        m.node("480", |app| {
            app.text("gamename", "Test Game").int("version", 3).node("stats", |stats| {
                stats.node("1", |s| { kind(s, 1, "INT"); s.text("name", "kills").int("default", 0); });
                stats.node("2", |s| { kind(s, 2, "FLOAT"); s.text("name", "time").float("default", 0.0).int("incrementonly", 1); });
                stats.node("3", |s| { kind(s, 1, "INT"); s.text("name", "rank").int("permission", 2); });
                stats.node("4", |s| {
                    if numbers { s.int("type", 99).int("type_int", 4); } else { s.text("type", "ACHIEVEMENTS"); }
                    s.node("bits", |b| {
                        b.node("0", |a| { a.text("name", "ACH_10").int("bit", 0).node("display", |d| {
                            d.node("name", |n| { n.text("english", "Ten").text("arabic", "عشرة").text("token", "T_1"); }).node("desc", |n| { n.text("english", "Win ten"); }).int("hidden", 0).text("icon", "aa.jpg").text("icon_gray", "bb.jpg"); }); progress(a, "kills", 10.0); });
                        b.node("1", |a| { a.text("name", "ACH_50"); progress(a, "kills", 50.0); });
                        b.node("2", |a| { a.text("name", "ACH_100").node("display", |d| { d.text("name", "Hundred").int("hidden", 1); }); progress(a, "kills", 100.0); });
                        b.node("3", |a| { a.text("name", "ACH_TIME"); progress(a, "time", 5.5); });
                        b.node("4", |a| { a.text("name", "ACH_PROT").int("permission", 1); });
                        b.node("5", |a| { a.text("name", "ACH_PLAIN"); });
                    });
                });
            });
        });
        m.done()
    }
    /// An account's file: bits of stat 4 with their times.
    pub fn state(has: &[(u32, u32)]) -> Vec<u8> {
        let mut m = Maker(vec![]);
        m.node("cache", |c| {
            c.int("crc", 77).int("PendingChanges", 0).node("1", |s| { s.int("data", 12); }).node("4", |s| {
                s.int("data", has.iter().fold(0u32, |a, (b, _)| a | 1 << b) as i32);
                if has.iter().any(|h| h.1 != 0) { s.node("AchievementTimes", |t| for (b, when) in has.iter().filter(|h| h.1 != 0) { t.int(&b.to_string(), *when as i32); }); }
            });
        });
        m.done()
    }

    #[test]
    fn the_schema_gives_names_hidden_protected_and_linked_stats() {
        for numbers in [false, true] {
            let s = Schema::parse(&schema(numbers), "arabic").unwrap();
            assert_eq!((s.app, s.name.as_str()), (480, "Test Game"));
            assert_eq!(s.entries.iter().map(|e| e.api.as_str()).collect::<Vec<_>>(), ["ACH_10", "ACH_50", "ACH_100", "ACH_TIME", "ACH_PROT", "ACH_PLAIN"]);
            let e = |i: usize| &s.entries[i];
            assert_eq!((e(0).name.as_str(), e(0).description.as_str(), e(0).icon.as_str(), e(2).name.as_str()), ("عشرة", "Win ten", "aa.jpg", "Hundred"));
            assert!(e(2).hidden && !e(0).hidden && e(4).protected && !e(5).protected);
            assert_eq!((e(0).stat.clone(), e(3).stat.clone(), e(5).stat.clone(), e(5).at), (Some(("kills".into(), 10.0)), Some(("time".into(), 5.5)), None, (4, 5)));
            let (kills, time, rank) = (&s.stats[0], &s.stats[1], &s.stats[2]);
            assert!(time.float && time.only_up && !kills.float && rank.protected && !kills.protected);
            assert!(s.keeps(e(3)) && !s.keeps(e(0)) && !s.keeps(e(5)));
        }
    }
    #[test]
    fn a_broken_file_is_no_game() {
        let whole = schema(false);
        for cut in 0..whole.len() - 3 { assert!(Schema::parse(&whole[..cut], "english").is_none_or(|s| s.entries.len() <= 6), "never a panic"); }
        assert!(Schema::parse(&whole[..whole.len() / 2], "english").is_none() && Schema::parse(&[], "english").is_none());
        let mut unknown = whole;
        let int = unknown.iter().position(|b| *b == 2).unwrap();
        unknown[int] = 9;
        assert!(Schema::parse(&unknown, "english").is_none());
        assert!(Unlocked::parse(b"hello").is_none());
    }
    #[test]
    fn locking_sets_its_linked_stat_back_just_enough() {
        let s = Schema::parse(&schema(false), "english").unwrap();
        let resets = |lock: &[&str], stay: &[&str], kills: f64| {
            let lock: Vec<String> = lock.iter().map(|l| l.to_string()).collect();
            s.resets(&lock, &|a| stay.contains(&a), &|st| Some(if st.name == "kills" { kills } else { 9.0 })).iter().map(|(s, v)| format!("{}={v}", s.name)).collect::<Vec<_>>().join(";")
        };
        assert_eq!(resets(&["ACH_100"], &["ACH_10", "ACH_50"], 150.0), "kills=50");
        assert_eq!(resets(&["ACH_100", "ACH_50"], &["ACH_10"], 150.0), "kills=10");
        assert_eq!(resets(&["ACH_10", "ACH_50", "ACH_100"], &[], 150.0), "kills=0");
        assert_eq!(resets(&["ACH_100"], &["ACH_10", "ACH_50"], 40.0), "", "already below");
        assert_eq!(resets(&["ACH_TIME", "ACH_PLAIN", "ACH_PROT"], &[], 150.0), "", "a stat that only goes up is never written");
    }
    #[test]
    fn an_accounts_file_says_what_it_has_and_since_when() {
        let s = Schema::parse(&schema(false), "english").unwrap();
        let u = Unlocked::parse(&state(&[(0, 1_700_000_000), (5, 0)])).unwrap();
        assert_eq!(s.entries.iter().map(|e| u.has(e)).collect::<Vec<_>>(), [Some(1_700_000_000), None, None, None, None, Some(0)]);
    }
}
