//! The pipe the window (and `Kairos.exe --save` and its like) speaks to: its thread sleeps in Windows between two asks.
use crate::app::{Bus, Event};
use crate::{camera, capture, displays, games, sound};
use kairos_core::ipc::*;
use kairos_core::warn;
use std::sync::{Mutex, mpsc};
use std::time::Duration;

pub fn start(bus: Bus) {
    let run = move || {
        kairos_win::com(true);
        loop {
            let done = kairos_win::pipe::serve(|r| Some(answer(&bus, r)));
            if let Err(e) = done { warn!("pipe: {e}"); }
            std::thread::sleep(Duration::from_secs(2));
        }
    };
    if let Err(e) = std::thread::Builder::new().name("Pipe".into()).stack_size(256 << 10).spawn(run) { warn!("pipe: no thread: {e}"); }
}
fn answer(bus: &Bus, r: Request) -> Reply {
    if matches!(r, Request::Caps) { return Reply::Caps(Box::new(caps())); }
    let (to, from) = mpsc::channel();
    bus.send(Event::Ask(r, to));
    from.recv_timeout(Duration::from_secs(5)).unwrap_or(Reply::Error { text: "busy".into() })
}

/// What this PC has, looked up when asked.
fn caps() -> Caps {
    let screens = displays::all();
    let (encoders, gpu) = encoders(screens.iter().find(|s| s.primary).map_or("", |s| &s.device));
    let (default_speaker, default_mic, hands_free) = sound::devices::defaults();
    Caps {
        monitors: screens.into_iter().map(|s| { let (width, height) = s.size(); Monitor { id: s.id, name: s.name, width, height, hz: s.hz, primary: s.primary, hdr: s.hdr } }).collect(),
        windows: games::windows().into_iter().map(|a| Named { id: format!("{}:{}:{}.exe", a.title.replace(':', "#3A"), a.class.replace(':', "#3A"), a.exe), name: if a.title.is_empty() { a.exe } else { a.title } }).collect(),
        mics: sound::devices::list(false), speakers: sound::devices::list(true), cameras: camera::list(), default_speaker, default_mic, hands_free, encoders, gpu, audio_apps: playing(),
    }
}
/// The card's formats. Asked of the driver once a run: it takes a device.
fn encoders(device: &str) -> (Vec<String>, String) {
    static KNOWN: Mutex<Option<(Vec<String>, String)>> = Mutex::new(None);
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = &*k { return k.clone(); }
    if kairos_media::startup().is_err() { return Default::default(); }
    let found = kairos_media::Gpu::new(capture::adapter_of(device).as_ref()).map(|g| (kairos_media::encoders(&g).into_iter().map(|c| format!("{c:?}").to_lowercase()).collect(), g.name.clone()));
    kairos_media::shutdown();
    match found { Ok(f) => k.insert(f).clone(), Err(e) => { warn!("card: {e}"); Default::default() } }
}
/// The programs with sound now, each once.
fn playing() -> Vec<Named> {
    let Ok(e) = sound::devices::enumerator() else { return vec![] };
    let pids = sound::devices::players(&e, &[]).all;
    let mut v: Vec<Named> = vec![];
    for (pid, _, name) in kairos_win::fore::processes() {
        if !pids.contains(&pid) || name.eq_ignore_ascii_case("Kairos") || name.eq_ignore_ascii_case("KairosStudio") || v.iter().any(|n| n.id.eq_ignore_ascii_case(&name)) { continue; }
        v.push(Named { id: name.clone(), name });
    }
    v.sort_by_key(|n| n.name.to_lowercase());
    v
}
