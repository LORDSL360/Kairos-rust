//! The helper process: connected to Steam as one game, it reads and changes achievements for the window (`manage`), or tells what
//! only Steam knows of one just unlocked (`details`). Its own process because Steam's library takes one app per process, stays
//! loaded for good, and must not take Kairos down with it.
use super::client::{Client, Source};
use super::schema::{Entry, Schema};
use super::session::{Change, Line, finish, helper};
use super::{folder, icon_folder, language};
use crate::util::{png, write_whole};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};
use windows::Win32::System::Diagnostics::Debug::*;

/// The window's program run with this as its first argument is the helper: `helper_main` gets the arguments after it.
pub const FLAG: &str = "--steam-helper";
const IDLE: Duration = Duration::from_secs(60);
/// How long a game's unlocks make no trophy after Kairos changed them itself.
const QUIET: Duration = Duration::from_secs(30);

/// `--steam-helper manage <app>` or `--steam-helper details <app> <achievement>`; the process's exit code.
pub fn helper_main(args: &[String]) -> i32 {
    // Steam's library crashing in here ends this process only, never with Windows's error box over the game.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX); }
    let mut out = Out(Box::new(std::io::stdout()));
    let (what, app) = (args.first().map(String::as_str).unwrap_or(""), args.get(1).and_then(|a| a.parse::<u32>().ok()));
    let Some(app) = app.filter(|_| what == "manage" || (what == "details" && args.len() > 2)) else { out.error("usage: --steam-helper manage <app> | details <app> <achievement>"); return 2 };
    let steam = match Client::open(app) { Ok(s) => s, Err(why) => { out.error(&why); return 3 } };
    let icons = icon_folder(app);
    if what == "details" {
        if let Some(l) = tell(&steam, &args[2], &icons, &std::thread::sleep) { out.line(&l); }
        return 0;
    }
    let schema = folder().and_then(|f| Schema::read(&f, app, &language())).unwrap_or_default();
    let (tx, rx) = channel();
    std::thread::spawn(move || for line in std::io::stdin().lock().lines().map_while(Result::ok) { if tx.send(line).is_err() { break; } });
    serve(&steam, &schema, &icons, &rx, &mut out, IDLE, &|| mark(&changed_file(app)));
    0
}

struct Out<'a>(Box<dyn Write + 'a>);
impl Out<'_> {
    /// False: nobody reads any more.
    fn line(&mut self, l: &Line) -> bool {
        let Ok(mut b) = serde_json::to_vec(l) else { return true };
        b.push(b'\n');
        self.0.write_all(&b).and_then(|()| self.0.flush()).is_ok()
    }
    fn error(&mut self, why: &str) { self.line(&Line { error: Some(why.into()), ..Default::default() }); }
}

/// The game's achievements once Steam knows every one's state (none for a game without any), asked again less and less often while
/// it does not; None: `go_on` said no first.
fn wait_for_stats(steam: &dyn Source, go_on: &mut dyn FnMut() -> bool, sleep: &dyn Fn(Duration)) -> Option<Vec<String>> {
    let (mut wait, mut since, mut asked) = (10_000, 10_000, false);
    while go_on() {
        if since >= wait { steam.request_stats(); since = 0; if asked { wait = (wait * 2).min(60_000); } asked = true; }
        let arrived = steam.callbacks();
        let names = steam.names();
        if !names.is_empty() && names.iter().all(|n| steam.achieved(n).is_some()) || arrived && names.is_empty() { return Some(names); }
        sleep(Duration::from_millis(250));
        since += 250;
    }
    None
}
fn wait_for_shares(steam: &dyn Source, sleep: &dyn Fn(Duration)) {
    let call = steam.request_shares();
    for _ in 0..30 {
        steam.callbacks();
        if call == 0 || steam.done(call) { break; }
        sleep(Duration::from_millis(100));
    }
}
/// The icon of an achievement's state now, kept as a picture file; None while Steam fetches it.
fn keep_icon(steam: &dyn Source, api: &str, unlocked: bool, folder: &Path) -> Option<PathBuf> {
    let (w, h, rgba) = steam.icon(api)?;
    // An achievement's key can hold anything: only plain letters go into the name, and its hash keeps two apart.
    let hash = api.bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3));
    let plain: String = api.chars().filter(|c| c.is_ascii_alphanumeric()).take(24).collect();
    let path = folder.join(format!("{plain}-{hash:016x}{}.png", if unlocked { "" } else { "-locked" }));
    std::fs::create_dir_all(folder).ok()?;
    write_whole(&path, &png(w, h, &rgba)).ok()?;
    Some(path)
}

/// What a card shows of an achievement just unlocked: its share of players and its icon, waited for some seconds at most.
fn tell(steam: &dyn Source, api: &str, icons: &Path, sleep: &dyn Fn(Duration)) -> Option<Line> {
    let mut tries = 0..16;
    wait_for_stats(steam, &mut || tries.next().is_some(), sleep)?;
    wait_for_shares(steam, sleep);
    let mut icon = keep_icon(steam, api, true, icons);
    for _ in 0..20 {
        if icon.is_some() { break; }
        sleep(Duration::from_millis(100));
        steam.callbacks();
        icon = keep_icon(steam, api, true, icons);
    }
    Some(Line { api: Some(api.into()), unlocked: true, percent: steam.percent(api), icon, ..Default::default() })
}
/// Asks a helper for `tell`'s line; None when it does not answer within ten seconds. Blocks.
pub(crate) fn details(app: u32, api: &str) -> Option<Line> {
    let mut child = helper(&["details", &app.to_string(), api]).spawn().ok()?;
    let output = child.stdout.take()?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let line = BufReader::new(output).lines().map_while(Result::ok).filter(|l| l.starts_with('{')).find_map(|l| serde_json::from_str::<Line>(&l).ok());
        let _ = tx.send(line);
    });
    let line = rx.recv_timeout(Duration::from_secs(10)).ok().flatten();
    if line.is_none() { let _ = child.kill(); }
    finish(child);
    line.filter(|l| l.api.is_some())
}

/// Writes every achievement once Steam knows them, then applies each change that comes in, until the input closes or a minute
/// goes by without one. `mark` is called around each change, before Steam hears of it.
fn serve(steam: &dyn Source, schema: &Schema, icons: &Path, input: &Receiver<String>, out: &mut Out, idle: Duration, mark: &dyn Fn()) {
    let mut early: Vec<Change> = vec![];
    // Changes read while waiting are kept; a closed input ends the wait.
    let mut listen = || loop {
        match input.try_recv() {
            Ok(l) => early.extend(serde_json::from_str::<Change>(&l).ok()),
            Err(e) => return e == std::sync::mpsc::TryRecvError::Empty,
        }
    };
    let Some(names) = wait_for_stats(steam, &mut listen, &std::thread::sleep) else { return };
    wait_for_shares(steam, &std::thread::sleep);
    let mut late: Vec<String> = vec![];
    for api in &names { row(steam, api, icons, out, &mut late); }
    if !out.line(&Line { ready: Some(names.len() as u32), ..Default::default() }) { return; }
    let mut early = early.into_iter();
    let mut last = Instant::now();
    loop {
        let change = match early.next() {
            Some(c) => Some(c),
            // Steam's queue is emptied now and then; quicker only while an icon is on its way.
            None => match input.recv_timeout(Duration::from_millis(if late.is_empty() { 1000 } else { 250 }).min(idle)) {
                Ok(l) => serde_json::from_str(&l).ok(),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };
        steam.callbacks();
        if let Some(c) = change {
            let error = apply(steam, schema, &names, &c, icons, out, &mut late, mark);
            if !out.line(&Line { done: Some(c.id), error, ..Default::default() }) { return; }
            last = Instant::now();
        } else if last.elapsed() >= idle {
            out.line(&Line { idle: true, ..Default::default() });
            return;
        }
        for api in std::mem::take(&mut late) {
            if steam.icon(&api).is_some() { row(steam, &api, icons, out, &mut late); } else { late.push(api); }
        }
    }
}
/// `late`: those whose icon Steam still fetches.
fn row(steam: &dyn Source, api: &str, icons: &Path, out: &mut Out, late: &mut Vec<String>) {
    let time = steam.achieved(api).flatten();
    let icon = keep_icon(steam, api, time.is_some(), icons);
    if icon.is_none() { late.push(api.into()); }
    out.line(&Line { api: Some(api.into()), unlocked: time.is_some(), time: time.unwrap_or(0), percent: steam.percent(api), icon, ..Default::default() });
}
/// Changes what was asked and sets back the stats that would unlock a locked one again; what went wrong, if anything.
#[allow(clippy::too_many_arguments)]
fn apply(steam: &dyn Source, schema: &Schema, names: &[String], c: &Change, icons: &Path, out: &mut Out, late: &mut Vec<String>, mark: &dyn Fn()) -> Option<String> {
    let protected = |api: &str| schema.entries.iter().any(|e: &Entry| e.api == api && e.protected);
    let has = |api: &str| steam.achieved(api).flatten().is_some();
    if let Some(api) = &c.api {
        if !names.contains(api) { return Some(format!("no achievement {api}")); }
        if protected(api) { return Some(format!("{api} is protected")); }
    }
    let targets: Vec<String> = names.iter().filter(|n| c.api.as_ref().is_none_or(|a| a == *n) && !protected(n) && has(n) != c.on).cloned().collect();
    if targets.is_empty() { return None; }
    mark();
    let mut refused: Option<String> = None;
    for api in &targets { if !steam.change(api, c.on) { refused.get_or_insert_with(|| api.clone()); } }
    if !c.on {
        for (stat, value) in schema.resets(&targets, &has, &|s| steam.stat(&s.name, s.float)) {
            if !steam.set_stat(&stat.name, stat.float, value) { refused.get_or_insert_with(|| stat.name.clone()); }
        }
    }
    let stored = steam.store();
    mark();
    for api in &targets { late.retain(|l| l != api); row(steam, api, icons, out, late); }
    match refused { Some(r) => Some(format!("Steam refused {r}")), None => (!stored).then(|| "Steam did not save the change".into()) }
}

/// The note of when Kairos last changed a game's achievements itself: those are not earned, no trophy.
fn changed_file(app: u32) -> PathBuf { icon_folder(app).join("changed") }
fn mark(file: &Path) { if let Some(f) = file.parent() { let _ = std::fs::create_dir_all(f); } let _ = std::fs::write(file, ""); }
pub(crate) fn changed_here(app: u32) -> bool { is_fresh(&changed_file(app)) }
fn is_fresh(file: &Path) -> bool { std::fs::metadata(file).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e < QUIET)) }

#[cfg(test)]
pub mod tests {
    use super::super::schema::tests::schema;
    use super::*;
    use crate::util::temp;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake { has: RefCell<BTreeMap<&'static str, bool>>, kills: Cell<f64>, refuse: &'static str, calls: RefCell<Vec<String>>, stores: Cell<u32>, polls: Cell<u32>, requests: Cell<u32>, loaded_after: u32 }
    const ALL: [&str; 6] = ["ACH_10", "ACH_50", "ACH_100", "ACH_TIME", "ACH_PROT", "ACH_PLAIN"];
    impl Fake {
        fn new(unlocked: &[&str]) -> Fake { Fake { has: RefCell::new(ALL.map(|a| (a, unlocked.contains(&a))).into()), ..Default::default() } }
    }
    impl Source for Fake {
        fn request_stats(&self) { self.requests.set(self.requests.get() + 1); }
        fn request_shares(&self) -> u64 { 2 }
        fn done(&self, _: u64) -> bool { true }
        fn callbacks(&self) -> bool { self.polls.set(self.polls.get() + 1); self.polls.get() >= self.loaded_after }
        fn names(&self) -> Vec<String> { if self.has.borrow().is_empty() { vec![] } else { ALL.map(String::from).into() } }
        fn achieved(&self, api: &str) -> Option<Option<u32>> { (self.polls.get() >= self.loaded_after).then(|| self.has.borrow()[api].then_some(1_700_000_000)) }
        fn percent(&self, _: &str) -> Option<f32> { Some(12.5) }
        fn icon(&self, _: &str) -> Option<(u32, u32, Vec<u8>)> { Some((1, 1, vec![9; 4])) }
        fn change(&self, api: &str, on: bool) -> bool {
            self.calls.borrow_mut().push(format!("{} {api}", if on { "set" } else { "clear" }));
            if api == self.refuse { return false; }
            *self.has.borrow_mut().get_mut(api).unwrap() = on;
            true
        }
        fn store(&self) -> bool { self.stores.set(self.stores.get() + 1); true }
        fn stat(&self, name: &str, _: bool) -> Option<f64> { Some(if name == "kills" { self.kills.get() } else { 9.0 }) }
        fn set_stat(&self, name: &str, _: bool, v: f64) -> bool { self.calls.borrow_mut().push(format!("stat {name}={v}")); true }
    }
    fn run(steam: &Fake, changes: &[(u32, bool, Option<&str>)]) -> Vec<Line> {
        let (tx, rx) = channel();
        let mut out = vec![];
        let marks = Cell::new(0);
        for (id, on, api) in changes { tx.send(serde_json::to_string(&Change { id: *id, on: *on, api: api.map(String::from) }).unwrap()).unwrap(); }
        tx.send("not a change".into()).unwrap();
        serve(steam, &Schema::parse(&schema(false), "english").unwrap(), &temp("icons"), &rx, &mut Out(Box::new(&mut out)), Duration::from_millis(100), &|| marks.set(marks.get() + 1));
        assert_eq!(marks.get(), steam.stores.get() * 2, "each change is noted before Steam hears of it and after");
        String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    #[test]
    fn it_lists_then_changes_storing_once_each() {
        let steam = Fake::new(&["ACH_10"]);
        let lines = run(&steam, &[(1, true, Some("ACH_PLAIN")), (2, false, Some("ACH_10"))]);
        assert_eq!(lines[6].ready, Some(6));
        let first = &lines[0];
        assert!(first.unlocked && first.time == 1_700_000_000 && first.percent == Some(12.5) && first.icon.as_ref().unwrap().exists() && !lines[5].unlocked);
        assert_eq!((steam.calls.borrow().join(","), steam.stores.get()), ("set ACH_PLAIN,clear ACH_10".into(), 2));
        let rest = &lines[7..];
        assert!(rest[0].api.as_deref() == Some("ACH_PLAIN") && rest[0].unlocked && rest[1].done == Some(1) && rest[1].error.is_none());
        assert!(rest[2].api.as_deref() == Some("ACH_10") && !rest[2].unlocked && rest[3].done == Some(2) && rest[4].idle);
    }
    #[test]
    fn lock_all_skips_protected_ones_and_sets_linked_stats_back() {
        let steam = Fake::new(&ALL);
        steam.kills.set(150.0);
        run(&steam, &[(2, false, None)]);
        assert_eq!((steam.calls.borrow().join(","), steam.stores.get()), ("clear ACH_10,clear ACH_50,clear ACH_100,clear ACH_TIME,clear ACH_PLAIN,stat kills=0".into(), 1));
        let steam = Fake::new(&ALL);
        let lines = run(&steam, &[(3, false, Some("ACH_PROT")), (4, true, Some("NOPE")), (5, true, Some("ACH_10"))]);
        assert!(steam.calls.borrow().is_empty() && lines[7].error.is_some() && lines[8].error.is_some() && lines[9] == Line { done: Some(5), ..Default::default() });
    }
    #[test]
    fn a_refused_change_answers_with_its_error() {
        let steam = Fake { refuse: "ACH_PLAIN", ..Fake::new(&[]) };
        let lines = run(&steam, &[(3, true, Some("ACH_PLAIN"))]);
        assert!(!lines[7].unlocked && lines[8].done == Some(3) && lines[8].error.as_ref().unwrap().contains("ACH_PLAIN"));
    }
    #[test]
    fn stats_are_asked_for_less_and_less_often_and_a_game_without_any_is_left() {
        let slow = Fake { loaded_after: 400, ..Fake::new(&[]) };
        let mut left = 0..500;
        assert!(wait_for_stats(&slow, &mut || left.next().is_some(), &|_| {}).is_some());
        assert_eq!(slow.requests.get(), 4, "at 0, 10, 30 and 70 s");
        assert_eq!(wait_for_stats(&Fake::default(), &mut || true, &|_| {}), Some(vec![]));
        assert_eq!(wait_for_stats(&Fake { loaded_after: 9, ..Fake::new(&[]) }, &mut || false, &|_| {}), None);
    }
    #[test]
    fn a_change_made_here_is_known_for_a_while() {
        let f = temp("changed").join("sub").join("changed");
        assert!(!is_fresh(&f));
        mark(&f);
        assert!(is_fresh(&f));
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(std::time::SystemTime::now() - QUIET).unwrap();
        assert!(!is_fresh(&f));
    }
    #[test]
    fn it_says_when_it_was_started_wrong() { assert_eq!(helper_main(&["manage".into()]), 2); }
    /// Not a check: the session's test runs this program again as the helper.
    #[test]
    fn stands_in_for_the_helper() {
        let Some(idle) = std::env::var("KAIROS_STAND_IN").ok().and_then(|v| v.parse().ok()) else { return };
        let (tx, rx) = channel();
        std::thread::spawn(move || for l in std::io::stdin().lock().lines().map_while(Result::ok) { let _ = tx.send(l); });
        println!();
        serve(&Fake::new(&["ACH_10"]), &Schema::parse(&schema(false), "english").unwrap(), &temp("stand-in"), &rx, &mut Out(Box::new(std::io::stdout())), Duration::from_millis(idle), &|| {});
    }
}
