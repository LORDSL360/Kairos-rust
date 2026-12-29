//! The window's connection to one game's achievements: the helper process, its lines, and the changes sent to it in order.
//! While it runs Steam shows the user playing that game, so the helper lets go by itself a minute after the last change
//! (the next change connects again) and when the session is dropped.
use super::helper::FLAG;
use kairos_core::{info, paths};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

/// One line the helper writes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    /// A row: this achievement as Steam has it now.
    #[serde(skip_serializing_if = "Option::is_none")] pub api: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")] pub unlocked: bool,
    #[serde(skip_serializing_if = "is_zero")] pub time: u32,
    #[serde(skip_serializing_if = "Option::is_none")] pub percent: Option<f32>,
    /// Its icon for that state, as a PNG file.
    #[serde(skip_serializing_if = "Option::is_none")] pub icon: Option<std::path::PathBuf>,
    /// Every row was sent: how many.
    #[serde(skip_serializing_if = "Option::is_none")] pub ready: Option<u32>,
    /// A change was applied: its number, with `error` when Steam refused some of it.
    #[serde(skip_serializing_if = "Option::is_none")] pub done: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")] pub error: Option<String>,
    /// The helper let go after a minute without a change; nothing is wrong.
    #[serde(skip_serializing_if = "std::ops::Not::not")] pub idle: bool,
}
fn is_zero(n: &u32) -> bool { *n == 0 }
/// `Line::error` when the helper ended by itself.
pub const ENDED: &str = "ended";

/// A change asked of the helper; no `api`: every achievement that is not protected.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Change { pub id: u32, pub on: bool, #[serde(default)] pub api: Option<String> }

/// This program's hidden helper mode, below normal priority and without a window.
pub(super) fn helper(args: &[&str]) -> Command {
    let mut c = Command::new(paths::program().join(info::UI_EXE));
    c.arg(FLAG).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0);
    c
}
/// Closing its input asks it to let go of Steam itself; one still there a second later is ended.
pub(super) fn finish(mut child: Child) {
    drop(child.stdin.take());
    let until = Instant::now() + Duration::from_secs(1);
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() >= until { let _ = child.kill(); let _ = child.wait(); return; }
        std::thread::sleep(Duration::from_millis(50));
    }
}

type OnLine = Arc<dyn Fn(Line) + Send + Sync>;
#[derive(Default)]
struct Shared {
    input: Option<ChildStdin>,
    ready: bool,
    /// Counts the helpers: a line of one let go is not this session's any more.
    turn: u32,
    /// Sent or waiting, not answered yet.
    open: Vec<Change>,
    last: u32,
}
pub struct Session { app: u32, shared: Arc<Mutex<Shared>>, on_line: OnLine, start: Arc<dyn Fn(u32) -> Command + Send + Sync> }

fn lock(m: &Mutex<Shared>) -> MutexGuard<'_, Shared> { m.lock().unwrap_or_else(|e| e.into_inner()) }
fn send(input: &mut ChildStdin, c: &Change) {
    // It may have ended: its end tells the window.
    if let Ok(mut line) = serde_json::to_vec(c) { line.push(b'\n'); let _ = input.write_all(&line).and_then(|()| input.flush()); }
}

impl Session {
    /// Connects to Steam as this game. `on_line` runs on the session's own thread: a row for each achievement, `ready`, then what
    /// each change did; `error` with neither `done` nor a row: the session ended (the next change tries again).
    pub fn open(app: u32, on_line: impl Fn(Line) + Send + Sync + 'static) -> Session { Session::with(app, on_line, |app| helper(&["manage", &app.to_string()])) }
    fn with(app: u32, on_line: impl Fn(Line) + Send + Sync + 'static, start: impl Fn(u32) -> Command + Send + Sync + 'static) -> Session {
        let s = Session { app, shared: Arc::default(), on_line: Arc::new(on_line), start: Arc::new(start) };
        connect(&s.shared, app, &s.on_line, &s.start);
        s
    }
    pub fn app(&self) -> u32 { self.app }
    /// One achievement (None: every one) on or off; its number, which `Line::done` answers.
    pub fn send(&self, api: Option<&str>, on: bool) -> u32 {
        let mut s = lock(&self.shared);
        s.last += 1;
        let c = Change { id: s.last, on, api: api.map(String::from) };
        s.open.push(c.clone());
        if s.ready && let Some(i) = &mut s.input { send(i, &c); }
        let (id, gone) = (s.last, s.input.is_none());
        drop(s);
        if gone { connect(&self.shared, self.app, &self.on_line, &self.start); }
        id
    }
}
impl Drop for Session {
    fn drop(&mut self) { let mut s = lock(&self.shared); s.turn += 1; s.input = None; }
}

fn connect(shared: &Arc<Mutex<Shared>>, app: u32, on_line: &OnLine, start: &Arc<dyn Fn(u32) -> Command + Send + Sync>) {
    let mut s = lock(shared);
    if s.input.is_some() { return; }
    let mut child = match start(app).spawn() {
        Ok(c) => c,
        Err(e) => { s.open.clear(); drop(s); return on_line(Line { error: Some(e.to_string()), ..Default::default() }); }
    };
    s.turn += 1;
    s.ready = false;
    s.input = child.stdin.take();
    let turn = s.turn;
    drop(s);
    let (shared, on_line, start) = (shared.clone(), on_line.clone(), start.clone());
    std::thread::spawn(move || {
        let mut idle = false;
        for text in child.stdout.take().into_iter().flat_map(|o| BufReader::new(o).lines()).map_while(Result::ok) {
            // Steam's library may write what it likes there: only our lines count.
            let Some(line) = text.starts_with('{').then(|| serde_json::from_str::<Line>(&text).ok()).flatten() else { continue };
            let mut s = lock(&shared);
            if s.turn != turn { break; }
            idle |= line.idle;
            if line.ready.is_some() && !s.ready {
                s.ready = true;
                let Shared { input, open, .. } = &mut *s;
                if let Some(i) = input { for c in open.iter() { send(i, c); } }
            }
            if let Some(id) = line.done { s.open.retain(|c| c.id != id); }
            drop(s);
            if !line.idle { on_line(line); }
        }
        finish(child);
        let mut s = lock(&shared);
        if s.turn != turn { return; }
        s.input = None;
        s.ready = false;
        // A change sent just as it let go was never read: it goes to a new one.
        let missed = idle && !s.open.is_empty();
        if !missed { s.open.clear(); }
        drop(s);
        if missed { connect(&shared, app, &on_line, &start); } else if !idle { on_line(Line { error: Some(ENDED.into()), ..Default::default() }); }
    });
}

/// One change on its own: connects, changes, lets go. Blocks for some seconds; the rows changed, or why not.
pub fn set(app: u32, api: Option<&str>, on: bool) -> Result<Vec<Line>, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let s = Session::open(app, move |l| { let _ = tx.send(l); });
    let id = s.send(api, on);
    let (mut rows, mut ready) = (vec![], false);
    loop {
        let l = rx.recv_timeout(Duration::from_secs(30)).map_err(|_| "Steam did not answer".to_string())?;
        if l.done == Some(id) || (l.error.is_some() && l.done.is_none()) { return match l.error { Some(e) => Err(e), None => Ok(rows) }; }
        ready |= l.ready.is_some();
        if ready && l.api.is_some() { rows.push(l); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    /// This test program again, as the helper with a made-up Steam (`helper::tests::stands_in_for_the_helper`).
    fn stand_in(idle_ms: u32) -> impl Fn(u32) -> Command {
        move |_| {
            let mut c = Command::new(std::env::current_exe().unwrap());
            c.args(["--exact", "steam::helper::tests::stands_in_for_the_helper", "--nocapture", "--test-threads=1"]).env("KAIROS_STAND_IN", idle_ms.to_string())
                .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
            c
        }
    }
    fn until(rx: &Receiver<Line>, want: impl Fn(&Line) -> bool) -> Vec<Line> {
        let mut all = vec![];
        loop {
            let l = rx.recv_timeout(Duration::from_secs(20)).expect("a line in time");
            let end = want(&l);
            all.push(l);
            if end { return all; }
        }
    }
    #[test]
    fn changes_wait_for_the_helper_and_connect_again_once_it_let_go() {
        let (tx, rx) = channel();
        let s = Session::with(480, move |l| { let _ = tx.send(l); }, stand_in(400));
        let id = s.send(Some("ACH_PLAIN"), true);
        let lines = until(&rx, |l| l.done == Some(id));
        assert_eq!(lines.iter().position(|l| l.ready == Some(6)), Some(6), "a row each, then ready");
        assert!(lines.iter().skip(7).any(|l| l.api.as_deref() == Some("ACH_PLAIN") && l.unlocked));
        std::thread::sleep(Duration::from_millis(2500));
        assert!(rx.try_recv().is_err() && lock(&s.shared).input.is_none(), "it let go by itself, and that is no error");
        let id = s.send(Some("ACH_PROT"), true);
        let last = until(&rx, |l| l.done == Some(id)).pop().unwrap();
        assert!(last.error.unwrap().contains("ACH_PROT"));
    }
    #[test]
    fn a_helper_that_cannot_run_says_so() {
        let (tx, rx) = channel();
        let s = Session::with(480, move |l| { let _ = tx.send(l); }, |_| { let mut c = Command::new("cmd.exe"); c.args(["/c", "exit"]).stdin(Stdio::piped()).stdout(Stdio::piped()); c });
        assert_eq!(until(&rx, |_| true)[0].error.as_deref(), Some(ENDED));
        drop(s);
        let (tx, rx) = channel();
        let _s = Session::with(480, move |l| { let _ = tx.send(l); }, |_| Command::new(r"C:\no such program.exe"));
        assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap().error.is_some());
    }
}
