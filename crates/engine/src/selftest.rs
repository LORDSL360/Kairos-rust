//! `Kairos.exe --self-test [seconds] [folder]`: a real recording of this PC's screen and sound with the user's settings, and
//! a report of what it cost and whether the files are exactly what the settings say.
use crate::pipeline::{self, Hooks, Pipeline, Want};
use crate::replay::Job;
use crate::{displays, perf};
use kairos_core::mp4::{Demuxer, FileMeta};
use kairos_core::packet::{Codec, SECOND, TrackKind};
use kairos_core::quality;
use kairos_core::settings::Settings;
use kairos_media::RateMode;
use kairos_win::now;
use std::collections::HashSet;
use std::fmt::Write;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc;
use std::time::Duration;

#[derive(Default)]
struct Report { text: String, failed: u32 }
impl Report {
    fn line(&mut self, s: impl AsRef<str>) { let _ = writeln!(self.text, "{}", s.as_ref()); }
    fn check(&mut self, ok: bool, what: impl AsRef<str>) { if !ok { self.failed += 1; } self.line(format!("{} {}", if ok { "PASS" } else { "FAIL" }, what.as_ref())); }
}

/// 0: everything passed.
pub fn run(settings: Settings, args: &[String]) -> i32 {
    let seconds = args.first().and_then(|a| a.parse::<u32>().ok()).unwrap_or(15).clamp(5, 600);
    let folder = args.iter().find(|a| !a.starts_with('-') && a.parse::<u32>().is_err()).map(PathBuf::from).unwrap_or_else(|| kairos_core::paths::local().join("self-test"));
    kairos_win::com(true);
    let mut r = Report::default();
    r.line(format!("Kairos {} self-test, {} (UTC), {seconds} s", kairos_core::info::VERSION, kairos_core::log::stamp(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64))));
    if let Err(e) = std::fs::create_dir_all(&folder) { r.check(false, format!("the folder can be written: {e}")); }
    else if let Err(e) = record(&mut r, settings, seconds, &folder) { r.check(false, e); }
    if !args.iter().any(|a| a == "--no-codecs") {
        r.line("\n== encoders, files and decoders");
        let m = kairos_media::selftest::run(&Default::default());
        r.line(m.text.trim_end());
        r.check(m.ok, "the media test");
    }
    r.line(format!("\n{}", if r.failed == 0 { "ALL PASSED".into() } else { format!("{} FAILED", r.failed) }));
    let _ = std::fs::write(folder.join("report.txt"), &r.text);
    if cfg!(debug_assertions) { println!("{}", r.text); }
    (r.failed > 0) as i32
}

fn record(r: &mut Report, mut s: Settings, seconds: u32, folder: &Path) -> Result<(), String> {
    s.replay.enabled = true;
    s.replay.seconds = s.replay.seconds.max(seconds + 5);
    let v = s.video.clone();
    let screen = displays::pick(&s.capture.monitor_id, None).ok_or("a screen")?;
    let size = pipeline::size_of(&v, &s.camera, screen.size());
    let rate = pipeline::rate(&v, size);
    r.line(format!("screen: {} {}x{} at {} Hz{}", screen.name, screen.size().0, screen.size().1, screen.hz, if screen.hdr { ", HDR" } else { "" }));
    r.line(format!("chosen: {} {}x{} at {} FPS, {}", Codec::from(v.codec).label(), size.0, size.1, v.fps, match rate { RateMode::Quality { cq, max_kbps } => format!("quality {cq} up to {max_kbps} kbps"), RateMode::Bitrate { kbps } => format!("{kbps} kbps") }));
    r.check(size == quality::output_size(v.resolution, screen.size().0, screen.size().1) || s.camera.enabled, "the size is the chosen one");

    perf::busy(true);
    let begun = now();
    let (lost, ended) = mpsc::channel();
    let want = Want { settings: s.clone(), screen: screen.clone(), window: None, game: 0, colours: 0.0, replay: true, clips: folder.into() };
    let p = Pipeline::build(want, None, Hooks { lost: Box::new(move |e| { let _ = lost.send(e); }), ear: None }).map_err(|e| format!("the recording starts: {e}"))?;
    r.line(format!("started in {} ms: {} on {}{}", (now() - begun) / 10_000, p.facts.encoder, p.facts.gpu, p.facts.notice.as_ref().map(|n| format!(" ({n})")).unwrap_or_default()));

    // A recording from the first picture on, and a clip of the replay near its end.
    let file = |name: &str| { let f = folder.join(name); let _ = std::fs::remove_file(&f); f };
    let (whole, clip, picture) = (file("recording.mp4"), file("clip.mp4"), file("screenshot.png"));
    let (done, recorded) = mpsc::channel();
    let start = now();
    loop {
        let done = done.clone();
        match p.record(whole.clone(), FileMeta { title: "Self-test".into(), ..Default::default() }, move |d| { let _ = done.send(d); }) {
            Ok(()) => break,
            Err(e) if now() - start > 5 * SECOND => return Err(format!("the recording starts: {e}")),
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    let gpu = GpuUse::new();
    let (cpu, t, frames) = (perf::cpu_used(), now(), p.stats().sent.load(Relaxed));
    std::thread::sleep(Duration::from_secs(seconds as u64 / 2));
    let shot = p.shot();
    std::thread::sleep(Duration::from_secs(seconds as u64) - Duration::from_secs(seconds as u64 / 2));
    let (cores, took) = (std::thread::available_parallelism().map_or(1, |n| n.get()), now() - t);
    let used = (perf::cpu_used() - cpu) as f64 / took as f64;
    let st = p.stats();
    let sent = st.sent.load(Relaxed) - frames;
    r.line(format!("CPU: {:.2} % of the PC ({:.1} % of one core); private memory: {:.1} MB", used * 100.0 / cores as f64, used * 100.0, perf::private_bytes() as f64 / 1_048_576.0));
    for l in gpu.map(|g| g.lines()).unwrap_or_default() { r.line(l); }
    r.line(format!("pictures: {sent} sent, {} new, {} made up for, {} lost", st.fresh.load(Relaxed), st.late.load(Relaxed), st.lost.load(Relaxed)));
    r.check(st.lost.load(Relaxed) == 0, "no picture lost");
    if let Ok(e) = ended.try_recv() { return Err(format!("the recording goes on: {e}")); }

    // The clip's length is one the replay holds whole.
    let last = (seconds - 2).max(3);
    let (saved, answer) = mpsc::channel();
    let job = Job { path: clip.clone(), last, until: now(), meta: FileMeta { title: "Self-test clip".into(), ..Default::default() }, marks: vec![now() - SECOND], camera: None, fresh: false };
    p.save(job, move |x| { let _ = saved.send(x); }).map_err(|e| format!("a clip is saved: {e}"))?;
    let clip_seconds = match answer.recv_timeout(Duration::from_secs(60)) { Ok(Ok(c)) => c.seconds, Ok(Err(e)) => return Err(format!("a clip is saved: {e}")), Err(_) => return Err("a clip is saved within a minute".into()) };
    let stop = now();
    p.stop_recording();
    let d = recorded.recv_timeout(Duration::from_secs(60)).map_err(|_| "the recording ends within a minute")?;
    r.check(d.error.is_none(), format!("the recording is whole{}", d.error.as_ref().map(|e| format!(": {e}")).unwrap_or_default()));
    let shot = shot.recv_timeout(Duration::from_secs(3)).map_err(|e| e.to_string()).and_then(|x| x.and_then(|x| x.image()).and_then(|i| kairos_media::save_png(&picture, &i).map(|_| (i.width, i.height))).map_err(|e| e.to_string()));
    r.check(shot.as_ref().is_ok_and(|x| *x == screen.size()), format!("a screenshot of the screen's size: {shot:?}"));
    let fresh = st.fresh.load(Relaxed) as f64 / st.sent.load(Relaxed).max(1) as f64;
    drop(p);
    perf::busy(false);

    let asked = Asked { codec: v.codec.into(), size, fps: v.fps, rate, still: fresh < 0.5 };
    r.line("\n== recording.mp4");
    let own = check(r, &whole, &asked, (stop - t) as f64 / SECOND as f64, 0.25)?;
    r.line("\n== clip.mp4");
    r.check((clip_seconds - last as f64).abs() < 0.05, format!("the last {last} s were asked for: {clip_seconds:.3} s"));
    let mine = check(r, &clip, &asked, last as f64, 0.05)?;
    // Pictures the recording did not have yet are at the clip's start only.
    let own: HashSet<u64> = own.into_iter().collect();
    let known = mine.iter().skip_while(|h| !own.contains(h)).filter(|h| !own.contains(h)).count();
    r.check(known == 0 && mine.iter().any(|h| own.contains(h)), "the clip's pictures are the encoder's own, bit for bit");
    Ok(())
}

struct Asked { codec: Codec, size: (u32, u32), fps: u32, rate: RateMode, still: bool }
/// Reads a file and holds it against the settings; its pictures' data, each as a number.
fn check(r: &mut Report, path: &Path, a: &Asked, seconds: f64, slack: f64) -> Result<Vec<u64>, String> {
    let open = || Demuxer::open(std::io::BufReader::new(std::fs::File::open(path)?));
    let mut d = open().map_err(|e| format!("{} can be read: {e}", path.display()))?;
    let v = d.video().ok_or("a picture track")?;
    let info = d.tracks()[v].clone();
    let sounds: Vec<String> = d.tracks().iter().filter(|t| matches!(t.kind, TrackKind::Audio { .. })).map(|t| t.name.clone()).collect();
    r.line(format!("{:.1} MB, sound tracks: {}", std::fs::metadata(path).map_or(0, |m| m.len()) as f64 / 1_048_576.0, sounds.join(", ")));
    r.check(info.codec == a.codec, format!("codec {}", info.codec.label()));
    if let TrackKind::Video { width, height, .. } = info.kind { r.check((width, height) == a.size, format!("size {width}x{height}")); }
    let stream = kairos_core::bits::sequence(info.codec, &info.config).map(|s| (s.width, s.height));
    r.check(stream.is_none_or(|s| s == a.size), format!("size in the stream itself {stream:?}"));
    let length = d.duration();
    let long = length as f64 / SECOND as f64;
    r.check((long - seconds).abs() <= slack + 1.0 / a.fps as f64, format!("length {long:.3} s, {seconds:.3} s expected"));

    // The pictures shown; those before the start (a clip begins inside a group) are in the file but hidden.
    let shown: Vec<usize> = (0..d.samples(v).len()).filter(|&i| { let t = d.pts(v, i); t > -SECOND / 2000 && t < length - SECOND / 2000 }).collect();
    let want = long * a.fps as f64;
    r.check((shown.len() as f64 - want).abs() <= 1.0, format!("{} pictures, {want:.1} at {} FPS", shown.len(), a.fps));
    let mut times: Vec<i64> = shown.iter().map(|&i| d.pts(v, i)).collect();
    times.sort_unstable();
    let step = SECOND as f64 / a.fps as f64;
    let uneven = times.windows(2).filter(|w| ((w[1] - w[0]) as f64 - step).abs() > SECOND as f64 / 5000.0).count();
    r.check(uneven == 0, format!("constant frame rate ({uneven} uneven steps)"));

    let bytes: u64 = shown.iter().map(|&i| d.samples(v)[i].size as u64).sum();
    let kbps = bytes as f64 * 8.0 / 1000.0 / long.max(0.001);
    match a.rate {
        RateMode::Quality { cq, max_kbps } => r.check(kbps <= max_kbps as f64 * 1.1, format!("bitrate {kbps:.0} kbps, quality {cq} under its limit of {max_kbps}")),
        RateMode::Bitrate { kbps: want } => {
            let near = (kbps / want as f64 - 1.0).abs() <= 0.10;
            r.check(near || a.still && kbps < want as f64, format!("bitrate {kbps:.0} kbps, {want} chosen{}", if near || !a.still { "" } else { " (a still screen needs less)" }));
        }
    }
    let ends: Vec<f64> = (0..d.tracks().len()).filter(|&t| t != v).map(|t| d.range(t).1 as f64 / SECOND as f64).collect();
    r.check(ends.iter().all(|e| (e - long).abs() < 0.15), format!("the sound ends with the picture ({ends:.2?})"));
    let mut hashes = vec![];
    for i in shown {
        let p = d.read(v, i).map_err(|e| format!("every picture can be read: {e}"))?;
        let mut h = DefaultHasher::new();
        p.data.hash(&mut h);
        hashes.push(h.finish());
    }
    Ok(hashes)
}

/// What Windows's own counters say this process takes of the card's engines.
struct GpuUse { query: windows::Win32::System::Performance::PDH_HQUERY, counter: windows::Win32::System::Performance::PDH_HCOUNTER }
impl GpuUse {
    fn new() -> Option<GpuUse> {
        use windows::Win32::System::Performance::*;
        unsafe {
            let (mut query, mut counter) = (PDH_HQUERY::default(), PDH_HCOUNTER::default());
            if PdhOpenQueryW(None, 0, &mut query) != 0 { return None; }
            let path = kairos_win::wide(format!(r"\GPU Engine(pid_{}_*)\Utilization Percentage", std::process::id()));
            if PdhAddEnglishCounterW(query, windows::core::PCWSTR(path.as_ptr()), 0, &mut counter) != 0 || PdhCollectQueryData(query) != 0 { PdhCloseQuery(query); return None; }
            Some(GpuUse { query, counter })
        }
    }
    /// The mean since `new`, by kind of engine.
    fn lines(&self) -> Vec<String> {
        use windows::Win32::System::Performance::*;
        unsafe {
            if PdhCollectQueryData(self.query) != 0 { return vec![]; }
            let (mut size, mut count) = (0, 0);
            PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, None);
            if size == 0 { return vec![]; }
            let mut b = vec![0u64; size as usize / 8 + 1];
            if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(b.as_mut_ptr() as _)) != 0 { return vec![]; }
            let items = std::slice::from_raw_parts(b.as_ptr() as *const PDH_FMT_COUNTERVALUE_ITEM_W, count as usize);
            let mut by: std::collections::BTreeMap<String, f64> = Default::default();
            for i in items {
                let name = i.szName.to_string().unwrap_or_default();
                *by.entry(name.rsplit("engtype_").next().unwrap_or("").to_string()).or_default() += i.FmtValue.Anonymous.doubleValue;
            }
            by.into_iter().filter(|e| e.1 > 0.005).map(|(k, v)| format!("GPU {k}: {v:.2} %")).collect()
        }
    }
}
impl Drop for GpuUse { fn drop(&mut self) { unsafe { windows::Win32::System::Performance::PdhCloseQuery(self.query); } } }
