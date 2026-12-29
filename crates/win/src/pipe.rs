//! The engine's pipe: one line of JSON each way (`kairos_core::ipc`). The client blocks for one answer at most.
use super::wide;
use kairos_core::ipc::{Reply, Request};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::{FromRawHandle, RawHandle};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::*;
use windows::core::PCWSTR;

fn name() -> Vec<u16> { wide(kairos_core::info::pipe_name(super::session())) }

/// Asks the running engine; None: it does not run (or did not answer).
pub fn ask(r: &Request) -> Option<Reply> {
    let n = name();
    let open = || unsafe {
        let _ = WaitNamedPipeW(PCWSTR(n.as_ptr()), 400);
        CreateFileW(PCWSTR(n.as_ptr()), (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None)
    };
    // Busy: it answers another one just now.
    let h = (0..10).map(|_| open()).find(|h| !h.as_ref().is_err_and(|e| e.code() == ERROR_PIPE_BUSY.to_hresult()))?.ok()?;
    let mut f = unsafe { std::fs::File::from_raw_handle(h.0 as RawHandle) };
    let mut line = serde_json::to_string(r).ok()?;
    line.push('\n');
    f.write_all(line.as_bytes()).ok()?;
    let mut answer = String::new();
    BufReader::new(f).read_line(&mut answer).ok()?;
    serde_json::from_str(&answer).ok()
}

/// Answers one connection after another on this thread (asleep in Windows between them) until `answer` gives None. One pipe
/// serves them all: made anew each time, there would be moments with none, and an ask would say that no engine runs.
pub fn serve(mut answer: impl FnMut(Request) -> Option<Reply>) -> windows::core::Result<()> {
    let n = name();
    // The default security of a pipe lets others only read; one instance, this PC only, and no other program's of that name.
    let h = unsafe { CreateNamedPipeW(PCWSTR(n.as_ptr()), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 1 << 16, 1 << 16, 0, None) };
    if h.is_invalid() { return Err(windows::core::Error::from_thread()); }
    let mut f = unsafe { std::fs::File::from_raw_handle(h.0 as RawHandle) };
    loop {
        if let Err(e) = unsafe { ConnectNamedPipe(h, None) } {
            match e.code() {
                c if c == ERROR_PIPE_CONNECTED.to_hresult() => {}
                // One came and went before it was heard.
                c if c == ERROR_NO_DATA.to_hresult() => { unsafe { let _ = DisconnectNamedPipe(h); } continue; }
                _ => return Err(e),
            }
        }
        let mut line = String::new();
        let read = BufReader::new((&f).take(1 << 20)).read_line(&mut line);
        let request = read.ok().and_then(|_| serde_json::from_str::<Request>(&line).ok());
        let reply = match request { Some(r) => answer(r), None => Some(Reply::Error { text: "bad request".into() }) };
        let end = reply.is_none();
        let mut out = serde_json::to_string(&reply.unwrap_or(Reply::Ok)).unwrap_or_default();
        out.push('\n');
        let _ = f.write_all(out.as_bytes());
        unsafe { let _ = FlushFileBuffers(h); let _ = DisconnectNamedPipe(h); }
        if end { return Ok(()); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn asks_in_a_row_are_all_answered() {
        // SAFETY: no other thread of this test program reads the environment meanwhile.
        unsafe { std::env::set_var("KAIROS_PIPE", format!("kairos-test-{}", std::process::id())); }
        let t = std::thread::spawn(|| { let mut n = 0; serve(|r| { n += 1; (!matches!(r, Request::Exit)).then_some(Reply::Error { text: n.to_string() }) }) });
        std::thread::sleep(std::time::Duration::from_millis(200));
        for i in 1..=100 { assert!(matches!(ask(&Request::Status), Some(Reply::Error { text }) if text == i.to_string()), "{i}"); }
        assert!(matches!(ask(&Request::Exit), Some(Reply::Ok)));
        t.join().unwrap().unwrap();
        assert!(ask(&Request::Status).is_none());
    }
}
