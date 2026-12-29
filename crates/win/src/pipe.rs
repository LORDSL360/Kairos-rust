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
    unsafe { let _ = WaitNamedPipeW(PCWSTR(n.as_ptr()), 400); }
    let h = unsafe { CreateFileW(PCWSTR(n.as_ptr()), (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()? };
    let mut f = unsafe { std::fs::File::from_raw_handle(h.0 as RawHandle) };
    let mut line = serde_json::to_string(r).ok()?;
    line.push('\n');
    f.write_all(line.as_bytes()).ok()?;
    let mut answer = String::new();
    BufReader::new(f).read_line(&mut answer).ok()?;
    serde_json::from_str(&answer).ok()
}

/// Answers one connection after another on this thread (asleep in Windows between them) until `answer` gives None.
pub fn serve(mut answer: impl FnMut(Request) -> Option<Reply>) -> windows::core::Result<()> {
    let n = name();
    loop {
        // The default security of a pipe lets others only read; one instance, this PC only.
        let h = unsafe { CreateNamedPipeW(PCWSTR(n.as_ptr()), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 1 << 16, 1 << 16, 0, None) };
        if h.is_invalid() { return Err(windows::core::Error::from_thread()); }
        if unsafe { ConnectNamedPipe(h, None) }.is_err() && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED {
            unsafe { let _ = CloseHandle(h); }
            continue;
        }
        let mut f = unsafe { std::fs::File::from_raw_handle(h.0 as RawHandle) };
        let mut line = String::new();
        let read = BufReader::new((&f).take(1 << 20)).read_line(&mut line);
        let reply = match read.ok().and_then(|_| serde_json::from_str::<Request>(&line).ok()) {
            Some(r) => match answer(r) { Some(a) => a, None => { let _ = f.write_all(b"{\"is\":\"ok\"}\n"); return Ok(()) } },
            None => Reply::Error { text: "bad request".into() },
        };
        let mut out = serde_json::to_string(&reply).unwrap_or_default();
        out.push('\n');
        let _ = f.write_all(out.as_bytes());
        unsafe { let _ = FlushFileBuffers(HANDLE(h.0)); let _ = DisconnectNamedPipe(HANDLE(h.0)); }
    }
}
