//! The small card at the top of the screen that says what was saved, and a trophy's own card. Each is a window that lives on
//! a thread of its own only while it shows: it takes no focus, no clicks, and the save card is in no recording.
use crate::art::{self, Canvas, Dib, Font};
use kairos_core::{info, text};
use kairos_gaming::trophies::{Card, Theme, Tier};
use kairos_media::images::{self, Animation};
use kairos_media::Image;
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{QUNS_PRESENTATION_MODE, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon { Saved, Warning, Tip }

/// Ends the card on the screen when another comes.
struct Slot(Mutex<isize>);
static SAVE: Slot = Slot(Mutex::new(0));
static TROPHY: Slot = Slot(Mutex::new(0));

pub fn show(title: &str, detail: &str, icon: Icon) { show_file(title, detail, icon, None); }
/// `file`: a click on the card opens it; without one the pointer goes through the card.
pub fn show_file(title: &str, detail: &str, icon: Icon, file: Option<PathBuf>) {
    let (title, detail) = (title.to_string(), detail.to_string());
    let hold = if icon == Icon::Tip { 7.0 } else if detail.len() > 90 { 4.0 } else { 2.2 };
    info!("toast: {title}{}{detail}", if detail.is_empty() { "" } else { " | " });
    begin(&SAVE, true, file.is_some(), move |c| {
        let picture = paint(&title, &detail, icon, text::rtl(), c.scale);
        let margin = (16.0 * c.scale) as i32;
        let (x, y) = (c.work.right - picture.w - margin, c.work.top + margin);
        let slide = 14.0 * c.scale;
        let Some(mut film) = Shown::new(picture.w, picture.h) else { return };
        film.dib.pixels().copy_from_slice(&picture.px);
        let clicked = c.play(hold + 0.53, |t, first| {
            let k = if t < 0.18 { 1.0 - (1.0 - t / 0.18).powi(3) } else if t < 0.18 + hold { 1.0 } else { let k = (t - 0.18 - hold) / 0.35; 1.0 - k * k * k };
            film.at = (x + if t < 0.18 { ((1.0 - k) * slide) as i32 } else { 0 }, y);
            film.alpha = (k.clamp(0.0, 1.0) * 255.0) as u8;
            film.put(c.window, first);
            // Nothing moves while it stands: the thread sleeps through it.
            if (0.18..0.18 + hold).contains(&t) { 0.18 + hold - t } else { 0.015 }
        });
        if clicked && let Some(f) = &file { crate::app::open_window(&["--play", &f.to_string_lossy()]); }
    });
}

fn begin(slot: &'static Slot, hidden: bool, takes_clicks: bool, run: impl FnOnce(&Stage) + Send + 'static) {
    let stop = unsafe { CreateEventW(None, true, false, None) }.unwrap_or_default();
    let mine = stop.0 as isize;
    {
        let mut s = slot.0.lock().unwrap_or_else(|e| e.into_inner());
        if *s != 0 { unsafe { let _ = SetEvent(HANDLE(*s as _)); } }
        *s = mine;
    }
    let done = std::thread::Builder::new().name("Card".into()).stack_size(256 << 10).spawn(move || {
        kairos_win::com(true);
        if let Some(stage) = Stage::new(HANDLE(mine as _), hidden, takes_clicks) { run(&stage); }
        unsafe { windows::Win32::System::Com::CoUninitialize(); }
        let mut s = slot.0.lock().unwrap_or_else(|e| e.into_inner());
        if *s == mine { *s = 0; }
        unsafe { let _ = CloseHandle(HANDLE(mine as _)); }
    });
    if done.is_err() { *slot.0.lock().unwrap_or_else(|e| e.into_inner()) = 0; }
}

thread_local! {
    /// What the pointer did on this thread's card since it was last asked.
    static OVER: Cell<bool> = const { Cell::new(false) };
    static CLICKED: Cell<bool> = const { Cell::new(false) };
}
struct Stage { window: HWND, stop: HANDLE, whole: RECT, work: RECT, scale: f32 }
impl Drop for Stage { fn drop(&mut self) { unsafe { let _ = DestroyWindow(self.window); } } }
impl Stage {
    /// None: the PC is in presentation mode, or no window can be made.
    fn new(stop: HANDLE, hidden: bool, takes_clicks: bool) -> Option<Stage> {
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            const NO_ACTIVATE: LRESULT = LRESULT(3);
            match m {
                WM_MOUSEACTIVATE => return NO_ACTIVATE,
                // Only a card that takes clicks hears of the pointer at all.
                WM_SETCURSOR => { unsafe { SetCursor(LoadCursorW(None, IDC_HAND).ok()); } return LRESULT(1); }
                WM_MOUSEMOVE => OVER.set(true),
                WM_LBUTTONUP => CLICKED.set(true),
                _ => return unsafe { DefWindowProcW(h, m, w, l) },
            }
            LRESULT(0)
        }
        unsafe {
            if SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_PRESENTATION_MODE) { info!("card not shown: presentation mode"); return None; }
            let m = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(m, &mut i).as_bool() { return None; }
            let (mut dpi, mut y) = (96, 96);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dpi, &mut y);
            let instance = GetModuleHandleW(None).ok()?;
            let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: w!("KairosCard"), ..Default::default() };
            RegisterClassW(&class);
            let window = CreateWindowExW(WS_EX_LAYERED | if takes_clicks { WINDOW_EX_STYLE(0) } else { WS_EX_TRANSPARENT } | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("KairosCard"), w!("Kairos"), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance.into()), None).ok()?;
            if hidden { let _ = SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE); }
            Some(Stage { window, stop, whole: i.rcMonitor, work: i.rcWork, scale: dpi as f32 / 96.0 })
        }
    }
    /// Calls `draw` with the time since the start; it says in how many seconds it wants to be called again. The pointer over
    /// the card holds it. True: it was clicked.
    fn play(&self, seconds: f32, mut draw: impl FnMut(f32, bool) -> f32) -> bool {
        const CAME: Duration = Duration::from_millis(180);
        let mut start = Instant::now();
        let mut first = true;
        loop {
            if OVER.take() && start.elapsed() > CAME { start = Instant::now() - CAME; }
            let t = start.elapsed().as_secs_f32();
            if t >= seconds { return false; }
            let wait = draw(t, std::mem::take(&mut first)).max(0.005);
            unsafe {
                if MsgWaitForMultipleObjects(Some(&[self.stop]), false, (wait * 1000.0) as u32, QS_ALLINPUT) == WAIT_OBJECT_0 { return false; }
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { DispatchMessageW(&m); }
            }
            if CLICKED.take() { return true; }
        }
    }
}
/// What a card's window shows now.
struct Shown { dib: Dib, size: SIZE, at: (i32, i32), alpha: u8 }
impl Shown {
    fn new(w: i32, h: i32) -> Option<Shown> { Some(Shown { dib: Dib::new(w, h)?, size: SIZE { cx: w, cy: h }, at: (0, 0), alpha: 0 }) }
    fn put(&self, window: HWND, first: bool) {
        unsafe {
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: self.alpha, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
            let _ = UpdateLayeredWindow(window, None, Some(&POINT { x: self.at.0, y: self.at.1 }), Some(&self.size), Some(self.dib.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
            if first {
                let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE);
            }
        }
    }
}

/// A pill: a disc with its sign, the title and a quieter line.
fn paint(title: &str, detail: &str, icon: Icon, rtl: bool, s: f32) -> Canvas {
    const PAD: f32 = 16.0;
    const DISC: f32 = 30.0;
    const GAP: f32 = 12.0;
    let (big, small) = (Font::new(title, 14.0 * s, true), Font::new(detail, 12.0 * s, false));
    let around = (PAD * 2.0 + DISC + GAP) * s;
    let line = small.measure("Ag", None).1;
    let wish = small.measure(detail, None).0;
    let most = (360.0 * s - around) as i32;
    let two = wish > most;
    let words = if two { most } else { wish.max(big.measure(title, None).0).clamp((300.0 * s - around) as i32, most) } + 1;
    let (w, h) = ((words as f32 + around) as i32, (64.0 * s) as i32 + if two { line } else { 0 });
    let mut c = Canvas::new(w, h);
    let r = 32.0 * s;
    let whole = (0.5, 0.5, w as f32 - 1.0, h as f32 - 1.0);
    c.round_rect(art::PLATE, 0.97, whole, r);
    c.round_frame(0x4E4241, 1.0, whole, r, s.max(1.0));
    let (d, y) = (DISC * s, (h as f32 - DISC * s) / 2.0);
    let x = if rtl { w as f32 - PAD * s - d } else { PAD * s };
    c.disc(match icon { Icon::Saved => art::GREEN, Icon::Warning => art::AMBER, Icon::Tip => art::ROSE }, x + d / 2.0, y + d / 2.0, d / 2.0);
    let at = |px: f32, py: f32| (x + d * px, y + d * py);
    let line_w = 2.6 * s;
    if icon == Icon::Saved { c.stroke(art::PLATE, &[at(0.28, 0.52), at(0.44, 0.67), at(0.73, 0.36)], line_w); }
    else { c.stroke(art::PLATE, &[at(0.5, 0.26), at(0.5, 0.56)], line_w); c.stroke(art::PLATE, &[at(0.5, 0.74), at(0.5, 0.745)], line_w); }
    let left = if rtl { PAD * s } else { (PAD + DISC + GAP) * s } as i32;
    let side = if rtl { DT_RTLREADING | DT_RIGHT } else { DT_LEFT };
    let alone = detail.is_empty();
    let top = if alone { 0 } else { (11.0 * s) as i32 };
    c.text(&big, title, 0xF5ECEA, RECT { left, top, right: left + words, bottom: if alone { h } else { (33.0 * s) as i32 } }, side | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    c.text(&small, detail, 0xBBAAA7, RECT { left, top: (34.0 * s) as i32, right: left + words, bottom: (36.0 * s) as i32 + line * if two { 2 } else { 1 } }, side | if two { DT_WORDBREAK | DT_END_ELLIPSIS } else { DT_SINGLELINE | DT_END_ELLIPSIS });
    c
}

/// A trophy's card: a moving background, the achievement's picture and its name, six seconds at the top right.
pub fn trophy(card: Card, theme: Option<Theme>) {
    info!("trophy: {} | {} ({})", card.title, card.text, card.tier.id());
    begin(&TROPHY, false, false, move |c| match theme { Some(t) => film(c, &card, &t), None => plain(c, &card) });
}
fn cup_colour(t: Tier) -> u32 { match t { Tier::Bronze => 0xC77B4A, Tier::Silver => 0xC3CAD3, Tier::Gold => 0xF2C14E, Tier::Platinum => 0xA9C8E8 } }
/// Without a theme: Kairos's own pill with the tier's colour.
fn plain(c: &Stage, card: &Card) {
    let s = c.scale * 1.25;
    let mut p = paint(&card.title, &card.text, Icon::Saved, text::rtl(), s);
    let (d, y) = (30.0 * s, (p.h as f32 - 30.0 * s) / 2.0);
    let x = if text::rtl() { p.w as f32 - 16.0 * s - d } else { 16.0 * s };
    p.disc(cup_colour(card.tier), x + d / 2.0, y + d / 2.0, d / 2.0);
    if let Some(i) = card.icon.as_ref().and_then(|p| images::load_fit(p, 128, 128).ok()) { p.picture(&i, (x + d * 0.1, y + d * 0.1, d * 0.8, d * 0.8), 1.0); }
    let Some(mut f) = Shown::new(p.w, p.h) else { return };
    f.dib.pixels().copy_from_slice(&p.px);
    let margin = (24.0 * c.scale) as i32;
    f.at = (c.whole.right - p.w - margin, c.whole.top + margin);
    c.play(5.85, |t, first| {
        f.alpha = ((t / 0.35).min((5.85 - t) / 0.5).clamp(0.0, 1.0) * 255.0) as u8;
        f.put(c.window, first);
        if (0.35..5.35).contains(&t) { 5.35 - t } else { 0.015 }
    });
}
/// CSS's "ease".
fn ease(x: f32) -> f32 {
    let curve = |t: f32, a: f32, b: f32| 3.0 * (1.0 - t).powi(2) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t;
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..16 { let mid = (lo + hi) / 2.0; if curve(mid, 0.25, 0.25) < x { lo = mid } else { hi = mid } }
    if x <= 0.0 { 0.0 } else if x >= 1.0 { 1.0 } else { curve((lo + hi) / 2.0, 0.1, 1.0) }
}
/// The look of the notifier it came from, its numbers at 100 % scale.
fn film(c: &Stage, card: &Card, theme: &Theme) {
    const W: f32 = 690.0;
    const H: f32 = 115.0;
    const EDGE: f32 = 25.0;
    const LAST: f32 = 6.0;
    const MOVE: f32 = 0.4;
    let s = c.scale;
    let (cw, ch, edge) = ((W * s) as i32, (H * s) as i32, (EDGE * s) as i32);
    let platinum = card.tier == Tier::Platinum;
    let load = |p: &std::path::Path| images::load_fit(p, 256, 256).ok();
    let mut icon_film = if platinum { theme.platinum_icon.as_ref().and_then(|p| Animation::open(p).ok()) } else { None };
    let mut icon: Option<Image> = if platinum { None } else { card.icon.as_deref().and_then(load) };
    let cup = if platinum { None } else { theme.picture(card.tier).and_then(load) };
    let words = words(card, theme, cup.as_ref(), icon.is_none() && icon_film.is_none(), cw, ch, s);
    let mut back = Animation::open(&theme.background).ok();
    let mut behind = Canvas::new(cw, ch);
    behind.fill(0x101B33, 1.0, |_, _| -1.0);
    let Some(mut f) = Shown::new(cw + edge, ch) else { return };
    f.at = (c.whole.right - cw - edge, c.whole.top + edge);
    let (mut back_due, mut icon_due, mut drawn) = (0f32, 0f32, None);
    c.play(LAST, |t, first| {
        let mut changed = false;
        while t >= back_due && let Some(a) = &mut back {
            match a.next() {
                Ok((i, long)) => {
                    let k = (cw as f32 / i.width as f32).max(ch as f32 / i.height as f32);
                    let (w, h) = (i.width as f32 * k, i.height as f32 * k);
                    // Frames gone by already are not drawn.
                    back_due += (long as f32 / 1e7).max(0.02);
                    if t < back_due { behind.picture(i, ((cw as f32 - w) / 2.0, (ch as f32 - h) / 2.0, w, h), 1.0); changed = true; }
                }
                Err(_) => back = None,
            }
        }
        while t >= icon_due && let Some(a) = &mut icon_film {
            match a.next() { Ok((i, long)) => { icon_due += (long as f32 / 1e7).max(0.02); if t < icon_due { icon = Some(i.clone()); changed = true; } } Err(_) => icon_film = None }
        }
        let (right, shown) = if t < MOVE { (1.0 - ease(t / MOVE), ease(t / MOVE)) } else if t < LAST - MOVE { (0.0, 1.0) } else { let k = ease((t - LAST + MOVE) / MOVE); (k, 1.0 - k) };
        let x = (right * W / 8.5 * s) as i32;
        let words_x = x + (if t < MOVE { 23.1 * (1.0 - t / MOVE) } else { 0.0 } * s) as i32;
        let faded = (ease(t) * 255.0) as i32;
        if changed || drawn != Some((x, words_x, faded)) {
            drawn = Some((x, words_x, faded));
            let mut all = Canvas::new(cw + edge, ch);
            all.over(&behind, x, 0);
            if let Some(i) = &icon { all.picture(i, (x as f32 + 24.3 * s, 24.3 * s, 66.5 * s, 66.5 * s), faded as f32 / 255.0); }
            all.over(&words, words_x, 0);
            all.clip((x as f32, 0.0, cw as f32, ch as f32), 14.4 * s);
            f.dib.pixels().copy_from_slice(&all.px);
        }
        f.alpha = (shown * 255.0) as u8;
        f.put(c.window, first);
        if t < MOVE || t > LAST - MOVE { 0.016 } else { (back_due.min(if icon_film.is_some() { icon_due } else { f32::MAX }) - t).clamp(0.015, (LAST - MOVE - t).max(0.015)) }
    });
}
fn words(card: &Card, theme: &Theme, cup: Option<&Image>, cup_as_icon: bool, w: i32, h: i32, s: f32) -> Canvas {
    let mut c = Canvas::new(w, h);
    if let Some(i) = cup {
        let (ch, k) = (32.74 * s, i.width as f32 / i.height.max(1) as f32);
        c.picture(i, (121.23 * s - ch * k / 2.0, 33.0 * s - ch / 2.0, ch * k, ch), 1.0);
        if cup_as_icon { let ch = 46.5 * s; c.picture(i, (57.5 * s - ch * k / 2.0, 57.5 * s - ch / 2.0, ch * k, ch), 1.0); }
    }
    let (title, line) = if card.tier == Tier::Platinum { (&theme.congrats, &theme.all_unlocked) } else { (&card.text, &theme.unlocked) };
    let own = |file: &Option<std::path::PathBuf>, words: &str| words.chars().all(|c| c < '\u{0530}' || ('\u{1E00}'..='\u{22FF}').contains(&c)) && file.as_deref().is_some_and(art::load_font);
    let font = |file, family, words: &str, px| if own(file, words) { Font::of(family, px, 400) } else { Font::new(words, px * 0.85, false) };
    let big = font(&theme.title_font, "Source Sans Pro Light", title, 31.2 * s);
    let small = font(&theme.text_font, "Source Sans Pro ExtraLight", line, 25.0 * s);
    let left = (if cup.is_some() { 139.94 } else { 115.0 } * s) as i32;
    let width = (if cup.is_some() { 437.8 } else { 462.73 } * s) as i32;
    // Two lines at most, closer to each other than the font would have them.
    const PITCH: f32 = 29.94;
    let mut lines = vec![String::new()];
    for word in title.split_whitespace() {
        let last = lines.last().expect("never empty").clone();
        let longer = if last.is_empty() { word.to_string() } else { format!("{last} {word}") };
        if last.is_empty() || lines.len() == 2 || big.measure(&longer, None).0 <= width { *lines.last_mut().expect("never empty") = longer; } else { lines.push(word.into()); }
    }
    let extra = (lines.len() - 1) as f32 * PITCH * s;
    for (i, l) in lines.iter().enumerate() {
        let top = (9.0 * s - extra / 2.0 + i as f32 * PITCH * s) as i32;
        c.text(&big, l, 0xFFFFFF, RECT { left, top, right: left + width, bottom: top + (46.0 * s) as i32 }, DT_SINGLELINE | DT_END_ELLIPSIS);
    }
    let y = (64.0 * s + extra / 2.0) as i32;
    c.text(&small, line, 0xFFFFFF, RECT { left: (115.0 * s) as i32, top: y, right: (578.0 * s) as i32, bottom: h }, DT_SINGLELINE | DT_END_ELLIPSIS);
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_long_line_takes_two() {
        let short = paint("Clip saved", "Game", Icon::Saved, false, 1.0);
        assert_eq!((short.w, short.h), (301, 64));
        let long = paint("تم", &"كلمة ".repeat(25), Icon::Warning, true, 1.0);
        assert!(long.h > 70 && long.w <= 361, "{}x{}", long.w, long.h);
    }
}
