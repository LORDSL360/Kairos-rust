//! What a recording is, to the number: its size, rate, format and bits; and how much of it the replay keeps, and where.
//! The page works out the same as the engine does (`pipeline::{size_of, rate, encoders}`), which changes nothing by itself.
use super::parts::*;
use crate::shell::{Ctx, Page, PageId, Task, page_body};
use kairos_core::ipc::Monitor;
use kairos_core::quality::{self, output_size, plan};
use kairos_core::settings::*;
use kairos_core::text::{duration, ltr, t, tf};
use kairos_uikit::*;
use kairos_win::wide;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::PCWSTR;

pub fn page() -> Box<dyn Page> { Box::new(QualityPage::default()) }

#[derive(Default)]
struct QualityPage { drives: Vec<Drive>, looking: Task<Vec<Drive>>, memory: (u64, u64), av1: Option<bool>, av1_look: Task<bool> }

/// What these settings record on that screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome { pub size: (u32, u32), pub fps: u32, pub codec: VideoCodec, pub hdr: bool, /** The most, or (`average`) what the file comes to. */ pub kbps: u32, pub average: bool, pub sound_kbps: u32 }
pub fn outcome(s: &Settings, screen: (u32, u32), screen_hdr: bool, preset: QualityPreset) -> Outcome {
    let v = &s.video.recorded();
    let (w, h) = output_size(v.resolution, screen.0.max(2), screen.1.max(2));
    let size = if s.camera.enabled && s.camera.layout == CameraLayout::Vertical { let w = h.min(w).min(1440) & !1; (w, (w as f64 * 16.0 / 9.0).round() as u32 & !1) } else { (w, h) };
    let average = preset == QualityPreset::Custom;
    let kbps = if average { v.custom_mbps * 1000 } else { plan(v.codec, preset, size.0, size.1, v.fps, v.custom_cq, v.custom_mbps).max_kbps };
    Outcome { size, fps: v.fps, codec: v.codec, hdr: v.hdr && screen_hdr && v.codec != VideoCodec::H264, kbps, average, sound_kbps: super::audio::track_count(&s.audio) * s.audio.bitrate_kbps }
}
impl Outcome {
    /// "40 Mbps", "24.7 Mbps".
    fn rate(kbps: u32) -> String { let m = kbps as f64 / 1000.0; ltr(&if (m - m.round()).abs() < 0.05 { format!("{m:.0} {}", t("unit.mbps")) } else { format!("{m:.1} {}", t("unit.mbps")) }) }
    fn rate_words(&self) -> String { if self.average { Self::rate(self.kbps) } else { tf("quality.upTo", &[&Self::rate(self.kbps)]) } }
    fn minute(&self) -> String { bytes((self.kbps + self.sound_kbps) as u64 * 1000 / 8 * 60) }
    fn minute_words(&self) -> String { tf(if self.average { "quality.minute" } else { "quality.minuteMost" }, &[&self.minute()]) }
}
fn codec_name(c: VideoCodec) -> &'static str { kairos_core::packet::Codec::from(c).label() }
/// None: the engine has not said yet what the card can do.
fn can(encoders: Option<&[String]>, c: VideoCodec) -> bool { encoders.is_none_or(|e| e.iter().any(|x| x == c.id())) }

/// What the chosen settings cannot have here, each said plainly. (words, it stops the recording)
fn troubles(s: &Settings, m: Option<&Monitor>, encoders: Option<&[String]>, o: &Outcome) -> Vec<(String, bool)> {
    let (v, mut all) = (&s.video.recorded(), vec![]);
    if v.on_cpu { return all; }
    if encoders.is_some_and(|e| e.is_empty()) { all.push((t("quality.noEncoder"), true)); }
    else if !can(encoders, v.codec) { all.push((tf("quality.cannotCodec", &[codec_name(v.codec)]), true)); }
    if v.codec == VideoCodec::H264 && (o.size.0 > 4096 || o.size.1 > 4096) { all.push((tf("quality.tooWide", &[&size_words(o.size.0, o.size.1)]), true)); }
    let Some(m) = m else { return all };
    let wanted = match v.resolution { OutputResolution::Native => 0, OutputResolution::P2160 => 2160, OutputResolution::P1440 => 1440, OutputResolution::P1080 => 1080, OutputResolution::P720 => 720 };
    if wanted > m.height { all.push((tf("quality.screenSmaller", &[&size_words(m.width, m.height), &ltr(&format!("{wanted}p"))]), false)); }
    if v.fps > m.hz && m.hz > 0 { all.push((tf("quality.fpsAboveScreen", &[&m.hz.to_string()]), false)); }
    if v.hdr && v.codec == VideoCodec::H264 { all.push((t("quality.hdrCodec"), false)); } else if v.hdr && !m.hdr { all.push((t("quality.hdrScreen"), false)); }
    all
}

impl Page for QualityPage {
    fn opened(&mut self, ctx: &mut Ctx) {
        send(ctx, kairos_core::ipc::Request::Caps);
        self.memory = if ctx.demo() { (32 << 30, 20 << 30) } else { memory() };
        if ctx.demo() { self.drives = vec![Drive { name: "C:".into(), free: 214 << 30, hdd: Some(false) }, Drive { name: "D:".into(), free: 1240 << 30, hdd: Some(true) }]; } else { self.looking = Task::run(&ctx.waker, drives); }
    }
    fn show(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        if let Some(d) = self.looking.take() { self.drives = d; }
        if let Some(p) = self.av1_look.take() { self.av1 = Some(p); }
        page_body(ui, PageId::Quality, |ui| {
            let m = screen(ctx);
            let (size, hdr) = m.as_ref().map_or(((2560, 1440), false), |m| ((m.width, m.height), m.hdr));
            let encoders = caps(ctx).map(|c| c.encoders.clone());
            let encoders = encoders.as_deref();
            result(ui, ctx, m.as_ref(), size, hdr, encoders);
            on_cpu(ui, ctx, encoders);
            presets(ui, ctx, size, hdr);
            self.format(ui, ctx, encoders);
            picture(ui, ctx, m.as_ref(), size);
            self.replay(ui, ctx, size, hdr);
        });
    }
}

/// The whole outcome in one line, and what is in its way.
fn result(ui: &mut Ui, ctx: &Ctx, m: Option<&Monitor>, size: (u32, u32), hdr: bool, encoders: Option<&[String]>) {
    let o = outcome(&ctx.settings, size, hdr, ctx.settings.video.quality);
    let all = troubles(&ctx.settings, m, encoders, &o);
    let stops = all.iter().any(|t| t.1);
    let l = lay().bg(ui.theme.accent_soft).gap(6.0);
    ui.card_in(l, |ui| {
        ui.text(Text::new(t("quality.result")).size(12.0).semi().muted());
        let (ink, dim) = if stops { (ui.theme.danger, ui.theme.text2) } else { (ui.theme.text, ui.theme.text2) };
        ui.wrap(lay().gaps(14.0, 4.0), |ui| {
            let parts = [size_words(o.size.0, o.size.1), ltr(&format!("{} {}", o.fps, t("unit.fps"))), ltr(&format!("{}{}", codec_name(o.codec), if o.hdr { " HDR" } else { "" })), o.rate_words()];
            for (n, p) in parts.iter().enumerate() {
                if n > 0 { ui.row(lay().fit().h(30.0), |ui| { ui.text(Text::new("·").size(20.0).bold().color(dim)); }); }
                ui.row(lay().fit().h(30.0), |ui| { ui.text(Text::new(p.as_str()).size(20.0).bold().color(ink)); });
            }
        });
        ui.text(Text::new(format!("{} {}", t(if ctx.settings.video.ease && !ctx.settings.video.on_cpu { "quality.exactEase" } else { "quality.exact" }), o.minute_words())).size(12.0).muted().wrap());
    });
    for (words, stops) in &all { ui.key(words, |ui| ui.notice(if *stops { ToastKind::Bad } else { ToastKind::Warning }, words)); }
    // The recorder's own word on it: it could not start so, or goes on as it was until the recording ends.
    waits(ui, ctx);
    if let Some(s) = status(ctx) {
        if let Some(e) = s.error.as_ref().filter(|_| s.encoder.is_empty() && !stops) { ui.notice(ToastKind::Bad, e); }
    }
}

/// The way out for a card that cannot record; not shown to anyone else.
fn on_cpu(ui: &mut Ui, ctx: &mut Ctx, encoders: Option<&[String]>) {
    let cannot = encoders.is_some_and(|e| e.is_empty()) || status(ctx).is_some_and(|s| s.error_fix == "cpu");
    if !cannot && !ctx.settings.video.on_cpu { return; }
    let mut changed = false;
    ui.card(|ui| changed = ui.setting_toggle(&t("quality.onCpu"), &t("quality.onCpuTip"), &mut ctx.settings.video.on_cpu).changed);
    if changed { ctx.saved(); }
}

fn presets(ui: &mut Ui, ctx: &mut Ctx, size: (u32, u32), hdr: bool) {
    let mut changed = false;
    ui.card(|ui| {
        ui.heading(&t("quality.preset"));
        ui.space(12.0);
        ui.auto_grid(146.0, lay().gap(10.0), |ui| for (p, name) in [(QualityPreset::Light, "quality.light"), (QualityPreset::Balanced, "quality.balanced"), (QualityPreset::High, "quality.high"), (QualityPreset::Ultra, "quality.ultra"), (QualityPreset::Custom, "quality.custom")] {
            let (o, on) = (outcome(&ctx.settings, size, hdr, p), ctx.settings.video.quality == p);
            let r = ui.key(name, |ui| ui.choice_card(on, lay().gap(3.0).tall().pads(12.0, 12.0, 10.0, 12.0), |ui| {
                let word = t(name);
                let size = if word.chars().count() > 14 { 12.5 } else { 14.0 };
                ui.text(Text::new(word).size(size).semi());
                ui.space(2.0);
                ui.text(Text::new(o.rate_words()).size(12.0).medium());
                ui.text(Text::new(o.minute_words()).size(11.5).muted().wrap());
            }));
            ui.name(r.id, &t(name), Role::Choice);
            if r.clicked && !on { ctx.settings.video.quality = p; changed = true; }
        });
        if ctx.settings.video.quality == QualityPreset::Custom {
            ui.space(12.0);
            let v = &mut ctx.settings.video;
            ui.setting(&t("quality.bitrate"), &t("quality.bitrateTip"), |ui| ui.row(lay().fit_w().gap(12.0), |ui| {
                let mut near = v.custom_mbps.clamp(5, 200);
                let r = Slider::new(&mut near, 5..=200).step(5.0).default(40).width(230.0).show_as(&|m| Outcome::rate(m as u32 * 1000)).show(ui);
                if r.changed { v.custom_mbps = near; }
                changed |= r.settled();
                changed |= NumberField::new(&mut v.custom_mbps, 2..=300).unit(&format!(" {}", t("unit.mbps"))).show(ui).changed;
            }));
        }
    });
    if changed { ctx.saved(); }
}

impl QualityPage {
    fn format(&mut self, ui: &mut Ui, ctx: &mut Ctx, encoders: Option<&[String]>) {
        let mut changed = false;
        ui.card(|ui| {
            ui.heading(&t("quality.codec"));
            ui.space(12.0);
            let cpu = ctx.settings.video.on_cpu;
            ui.enabled(!cpu, |ui| ui.row(lay().gap(10.0).align(Align::Stretch), |ui| for (c, about) in [(VideoCodec::Av1, "quality.codecAv1Tip"), (VideoCodec::Hevc, "quality.codecHevcTip"), (VideoCodec::H264, "quality.codecH264Tip")] {
                let (on, able) = (ctx.settings.video.codec == c, can(encoders, c));
                let r = ui.key(c, |ui| ui.enabled(able, |ui| ui.choice_card(on, lay().grow().gap(4.0), |ui| {
                    ui.row(lay().gap(10.0).min_h(24.0), |ui| {
                        ui.text(Text::new(codec_name(c)).size(17.0).bold().ltr());
                        if c == VideoCodec::H264 && able { let a = ui.theme.accent_text; ui.badge(&t("quality.recommended"), a); }
                    });
                    ui.text(Text::new(if able { t(about) } else { t("quality.cardCannot") }).size(12.0).muted().wrap());
                })));
                if r.clicked && !on && able { ctx.settings.video.codec = c; changed = true; }
            }));
            if ctx.settings.video.codec == VideoCodec::Av1 {
                if self.av1.is_none() && !self.av1_look.busy() && !ctx.demo() { self.av1_look = Task::run(&ctx.waker, av1_plays); }
                if self.av1 == Some(false) {
                    ui.space(10.0);
                    let bg = ui.theme.warning.fade(0.11);
                    ui.row(lay().pads(14.0, 8.0, 8.0, 8.0).gap(12.0).radius(16.0).bg(bg), |ui| {
                        ui.text_in(Text::new(t("quality.av1Note")).wrap(), lay().grow());
                        if Button::new(&t("quality.av1Install")).small().show(ui).clicked { self.av1 = None; kairos_win::open("ms-windows-store://pdp/?ProductId=9MVZQVXJBQ9V"); }
                    });
                }
            }
            ui.space(8.0);
            ui.divider();
            changed |= ui.enabled(!cpu, |ui| ui.setting_toggle(&t("quality.hdr"), &t("quality.hdrTip"), &mut ctx.settings.video.hdr).changed);
        });
        if changed { ctx.saved(); }
    }

    fn replay(&mut self, ui: &mut Ui, ctx: &mut Ctx, size: (u32, u32), hdr: bool) {
        let o = outcome(&ctx.settings, size, hdr, ctx.settings.video.quality);
        let clips = ctx.settings.output.folder.clone();
        let quick_key = ctx.settings.hotkeys.quick.is_empty();
        let mut changed = false;
        let mut to_keys = false;
        let r = &mut ctx.settings.replay;
        ui.card(|ui| {
            changed |= head_toggle(ui, "clock-counter-clockwise", &t("capture.replay"), &mut r.enabled).changed;
            if !r.enabled { return; }
            ui.space(8.0);
            ui.divider();
            ui.space(12.0);
            ui.row(lay().gap(16.0), |ui| {
                ui.text_in(Text::new(t("capture.length")).medium(), lay().grow());
                let c = ui.theme.accent_text;
                ui.text(Text::new(duration(r.seconds as u64)).size(26.0).semi().ltr().color(c));
            });
            let steps = with_own(&LENGTHS, r.seconds);
            let mut at = steps.iter().position(|s| *s == r.seconds).unwrap_or(0) as u32;
            let last = steps.len() as u32 - 1;
            let s = Slider::new(&mut at, 0..=last).ticks(last + 1).show_as(&|n| duration(steps[(n as usize).min(steps.len() - 1)] as u64)).show(ui);
            if s.changed { r.seconds = steps[at as usize]; }
            changed |= s.settled();
            // The ring holds the quick clip's seconds too, and a little more: a save starts at a key picture.
            let seconds = r.seconds.max(if r.quick_enabled { r.quick_seconds } else { 0 }) + 3;
            let kbps = o.kbps + o.sound_kbps;
            let need = kbps as u64 * 125 * seconds as u64;
            let taken = if r.on_disk { quality::ring_bytes(kbps, seconds) } else { quality::ring_bytes_in_ram(kbps, seconds, self.memory.0, self.memory.1) };
            ui.space(2.0);
            ui.caption(&tf(if r.on_disk { "capture.takesDisk" } else { "capture.takesRam" }, &[&bytes(taken)]));
            let drive = r.disk_drive.clone().unwrap_or_else(|| home(&clips)).to_uppercase();
            let on = self.drives.iter().find(|d| d.name.eq_ignore_ascii_case(&drive));
            // The engine leaves a gigabyte of the drive free.
            let room = if r.on_disk { on.map(|d| d.free.saturating_sub(1 << 30)) } else { Some(taken) };
            if room.is_some_and(|room| room < need) { warn_line(ui, &tf("status.replayShort", &[&duration(r.seconds as u64)])); }
            ui.space(8.0);
            ui.divider();
            ui.setting(&t("capture.onDisk"), &t(if r.on_disk { "capture.onDiskTip" } else { "capture.inRamTip" }), |ui| {
                let kind = match on.and_then(|d| d.hdd) { Some(true) => "HDD", Some(false) => "SSD", None => "SSD/HDD" };
                changed |= ui.segmented_icons(&mut r.on_disk, &[(true, "hard-drive", kind), (false, "stack", "RAM")]).changed;
            });
            if r.on_disk {
                if !self.drives.is_empty() {
                    let mut items: Vec<(String, String, String)> = self.drives.iter().map(|d| (d.name.clone(), ltr(&format!("{}{}", d.name, match d.hdd { Some(true) => " · HDD", Some(false) => " · SSD", None => "" })), tf("capture.diskFree", &[&bytes(d.free)]))).collect();
                    if on.is_none() { items.push((drive.clone(), ltr(&drive), t("capture.driveGone"))); }
                    let mut pick = drive.clone();
                    let row = ui.setting(&t("capture.drive"), "", |ui| Dropdown::detailed(&mut pick, &items).width(230.0).show(ui));
                    if row.changed { r.disk_drive = Some(pick); changed = true; }
                }
                if on.is_some_and(|d| d.hdd == Some(true)) { warn_line(ui, &t("capture.diskHdd")); }
            }
            ui.divider();
            ui.setting(&t("capture.quick"), &t("capture.quickTip"), |ui| ui.row(lay().fit_w().gap(14.0), |ui| {
                if r.quick_enabled {
                    let items: Vec<(u32, String)> = with_own(&[10, 15, 20, 30, 45, 60], r.quick_seconds).into_iter().map(|s| (s, tf("unit.seconds", &[&s.to_string()]))).collect();
                    changed |= Dropdown::new(&mut r.quick_seconds, &items).width(104.0).show(ui).changed;
                }
                changed |= ui.toggle(&mut r.quick_enabled).changed;
            }));
            if r.quick_enabled && quick_key { ui.row(lay().pads(0.0, 0.0, 0.0, 10.0), |ui| to_keys = ui.link(&t("capture.quickNoKey")).clicked); }
            ui.divider();
            changed |= ui.setting_toggle(&t("capture.fresh"), "", &mut r.fresh_after_save).changed;
        });
        if to_keys { ctx.go(PageId::Hotkeys); }
        if changed { ctx.saved(); }
    }
}

fn picture(ui: &mut Ui, ctx: &mut Ctx, m: Option<&Monitor>, size: (u32, u32)) {
    let mut changed = false;
    let v = &mut ctx.settings.video;
    ui.card(|ui| {
        let mut all = quality::resolutions(size.1);
        if !all.contains(&v.resolution) { all.insert(1, v.resolution); }
        let items: Vec<(OutputResolution, String, String)> = all.into_iter().map(|r| {
            let (w, h) = output_size(r, size.0, size.1);
            let name = match r { OutputResolution::Native => t("quality.native"), OutputResolution::P2160 => ltr("4K · 2160p"), OutputResolution::P1440 => ltr("2K · 1440p"), OutputResolution::P1080 => ltr("1080p"), OutputResolution::P720 => ltr("720p") };
            (r, name, size_words(w, h))
        }).collect();
        let about = if size.1 > 1440 && v.resolution != OutputResolution::Native { t("quality.res4k") } else { String::new() };
        changed |= ui.setting(&t("quality.resolution"), &about, |ui| Dropdown::detailed(&mut v.resolution, &items).width(230.0).show(ui).changed);
        ui.divider();
        let mut rates = with_own(&FPS, v.fps);
        // The screen's own rate, when it is none of the usual ones.
        if let Some(hz) = m.map(|m| m.hz).filter(|hz| (30..=240).contains(hz)) { rates = with_own(&rates, hz); }
        let items: Vec<(u32, String)> = rates.into_iter().map(|f| (f, format!("{}{}", ltr(&format!("{f} {}", t("unit.fps"))), if m.is_some_and(|m| m.hz == f) { format!(" · {}", t("quality.fpsScreen")) } else { String::new() }))).collect();
        changed |= choose(ui, &t("quality.fps"), "", &mut v.fps, &items, 230.0);
        ui.divider();
        let mut level = v.preset.trim_start_matches('p').parse::<u32>().unwrap_or(5).clamp(1, 5);
        let word = t(match level { 0..=2 => "quality.speedFast", 3 | 4 => "quality.speedBalanced", _ => "quality.speedBest" });
        ui.setting(&t("quality.encoderPreset"), &t("quality.encoderPresetTip"), |ui| ui.col(lay().w(230.0), |ui| {
            let r = Slider::new(&mut level, 1..=5).ticks(5).default(5).show_as(&|_| word.clone()).show(ui);
            if r.changed { v.preset = format!("p{level}"); }
            changed |= r.settled();
            ui.row(lay().justify(Justify::Between), |ui| { ui.text(Text::new(t("quality.faster")).size(11.5).muted()); ui.text(Text::new(word.as_str()).size(12.0).medium()); ui.text(Text::new(t("quality.better")).size(11.5).muted()); });
        }));
        if !v.on_cpu { ui.divider(); changed |= ui.setting_toggle(&t("quality.ease"), &t("quality.easeTip"), &mut v.ease).changed; }
    });
    if changed { ctx.saved(); }
}

/// The clips folder's drive: where the replay goes until another is chosen.
fn home(clips: &str) -> String { if clips.as_bytes().get(1) == Some(&b':') { clips[..2].to_string() } else { "C:".into() } }

/// A fixed drive ("D:"), its free bytes, and whether it is a hard disk (None: Windows does not say).
#[derive(Clone, Debug)]
struct Drive { name: String, free: u64, hdd: Option<bool> }
fn drives() -> Vec<Drive> {
    let letters = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|i| letters & 1 << i != 0).filter_map(|i| {
        let name = format!("{}:", (b'A' + i) as char);
        let root = wide(format!("{name}\\"));
        const FIXED: u32 = 3;
        let mut free = 0;
        // SAFETY: the strings and the answer's place live through the calls.
        let there = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == FIXED && GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut free), None, None).is_ok() };
        there.then(|| Drive { hdd: is_hdd(&name), name, free })
    }).collect()
}
/// Windows's "seek penalty" of the disk a volume is on. No administrator's right is needed for that question.
fn is_hdd(drive: &str) -> Option<bool> {
    struct Closed(HANDLE);
    impl Drop for Closed { fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } } }
    // SAFETY: the question and the answer are of the sizes told.
    unsafe {
        let h = Closed(CreateFileW(PCWSTR(wide(format!(r"\\.\{drive}")).as_ptr()), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?);
        let ask = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceSeekPenaltyProperty, QueryType: PropertyStandardQuery, ..Default::default() };
        let (mut answer, mut got) = (DEVICE_SEEK_PENALTY_DESCRIPTOR::default(), 0);
        DeviceIoControl(h.0, IOCTL_STORAGE_QUERY_PROPERTY, Some(&ask as *const _ as _), size_of_val(&ask) as u32, Some(&mut answer as *mut _ as _), size_of_val(&answer) as u32, Some(&mut got), None).ok()?;
        Some(answer.IncursSeekPenalty != 0)
    }
}
/// The PC's memory and what of it is free.
fn memory() -> (u64, u64) {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() { (m.ullTotalPhys, m.ullAvailPhys) } else { (0, 0) }
}
/// Whether this Windows can play AV1 (its free extension, or the card's driver).
fn av1_plays() -> bool {
    use windows::Win32::Media::MediaFoundation::*;
    if kairos_media::startup().is_err() { return true; }
    let kind = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_AV1 };
    let (mut list, mut count) = (std::ptr::null_mut(), 0u32);
    // SAFETY: Windows gives an array of `count` objects, each let go here, then the array.
    unsafe {
        let ok = MFTEnumEx(MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_ALL, Some(&kind), None, &mut list, &mut count).is_ok();
        if !list.is_null() {
            for i in 0..count as usize { drop(std::ptr::read(list.add(i))); }
            windows::Win32::System::Com::CoTaskMemFree(Some(list as _));
        }
        kairos_media::shutdown();
        !ok || count > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn screen(w: u32, h: u32, hz: u32, hdr: bool) -> Monitor { Monitor { width: w, height: h, hz, hdr, primary: true, ..Default::default() } }
    #[test]
    fn the_outcome_is_the_engines() {
        let mut s = Settings::default();
        s.normalize();
        s.video.codec = VideoCodec::Hevc;
        let o = outcome(&s, (2560, 1440), false, QualityPreset::High);
        assert_eq!((o.size, o.fps, o.kbps, o.average), ((2560, 1440), 60, 46_000, false));
        assert_eq!(o.sound_kbps, 5 * 192, "the mix and four rows");
        s.video.custom_mbps = 40;
        let o = outcome(&s, (2560, 1440), false, QualityPreset::Custom);
        assert_eq!((o.kbps, o.average), (40_000, true));
        s.video.hdr = true;
        assert!(outcome(&s, (2560, 1440), true, QualityPreset::High).hdr);
        s.video.codec = VideoCodec::H264;
        assert!(!outcome(&s, (2560, 1440), true, QualityPreset::High).hdr, "H.264 carries none");
        (s.camera.enabled, s.camera.layout) = (true, CameraLayout::Vertical);
        assert_eq!(outcome(&s, (2560, 1440), false, QualityPreset::High).size, (1440, 2560));
    }
    #[test]
    fn what_cannot_be_is_said() {
        let mut s = Settings::default();
        s.normalize();
        let count = |s: &Settings, m: &Monitor, e: &[&str]| { let e: Vec<String> = e.iter().map(|x| x.to_string()).collect(); let o = outcome(s, (m.width, m.height), m.hdr, s.video.quality); let t = troubles(s, Some(m), Some(&e), &o); (t.len(), t.iter().any(|x| x.1)) };
        assert_eq!(count(&s, &screen(2560, 1440, 144, false), &["h264"]), (0, false));
        assert_eq!(count(&s, &screen(1920, 1080, 60, false), &["h264"]), (1, false), "1440p asked of a 1080p screen");
        assert_eq!(count(&s, &screen(2560, 1440, 30, false), &["h264"]), (1, false));
        assert_eq!(count(&s, &screen(5120, 1440, 60, false), &["h264"]), (1, true), "wider than H.264 goes");
        assert_eq!(count(&s, &screen(2560, 1440, 60, false), &[]), (1, true));
        s.video.codec = VideoCodec::Av1;
        assert_eq!(count(&s, &screen(2560, 1440, 60, false), &["h264", "hevc"]), (1, true));
        s.video.hdr = true;
        assert_eq!(count(&s, &screen(2560, 1440, 60, false), &["av1"]), (1, false), "the screen is not in HDR");
        assert_eq!((home(r"D:\Clips"), home(r"\\nas\clips")), ("D:".into(), "C:".into()));
    }
}
