//! The screens Windows shows its desktop on.
use kairos_win::{from_wide, wide};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::core::PCWSTR;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Screen {
    /// Its device path, the same after a restart; what the settings keep.
    pub id: String,
    pub name: String,
    /// "\\.\DISPLAY1": DXGI's and GDI's name for it.
    pub device: String,
    pub monitor: isize,
    pub rect: (i32, i32, i32, i32),
    pub hz: u32,
    pub primary: bool,
    pub hdr: bool,
    /// Brightness of SDR white on it in HDR, in nits.
    pub white: f32,
}
impl Screen {
    pub fn size(&self) -> (u32, u32) { ((self.rect.2 - self.rect.0).max(0) as u32, (self.rect.3 - self.rect.1).max(0) as u32) }
}

pub fn all() -> Vec<Screen> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> windows::core::BOOL {
        unsafe { (*(out.0 as *mut Vec<HMONITOR>)).push(m); }
        true.into()
    }
    let mut found: Vec<HMONITOR> = vec![];
    unsafe { let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut found as *mut _ as isize)); }
    let targets = targets();
    found.into_iter().filter_map(|m| {
        let mut i = MONITORINFOEXW::default();
        i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if !unsafe { GetMonitorInfoW(m, &mut i.monitorInfo) }.as_bool() { return None; }
        let (r, device) = (i.monitorInfo.rcMonitor, from_wide(&i.szDevice));
        let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        unsafe { let _ = EnumDisplaySettingsW(PCWSTR(wide(&device).as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode); }
        let t = targets.iter().find(|t| t.0 == device).map(|t| t.1.clone()).unwrap_or_else(|| {
            let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            unsafe { let _ = EnumDisplayDevicesW(PCWSTR(wide(&device).as_ptr()), 0, &mut d, 1); }
            Screen { id: from_wide(&d.DeviceID), name: from_wide(&d.DeviceString), white: 200.0, ..Default::default() }
        });
        Some(Screen { monitor: m.0 as isize, rect: (r.left, r.top, r.right, r.bottom), hz: mode.dmDisplayFrequency, primary: i.monitorInfo.dwFlags & 1 != 0,
            id: if t.id.is_empty() { device.clone() } else { t.id }, name: if t.name.is_empty() { device.clone() } else { t.name }, device, ..t })
    }).collect()
}

/// By GDI device: the path, the maker's name, HDR and its white.
fn targets() -> Vec<(String, Screen)> {
    unsafe {
        let (mut np, mut nm) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).is_err() { return vec![]; }
        let (mut paths, mut modes) = (vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize], vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize]);
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None).is_err() { return vec![]; }
        paths.truncate(np as usize);
        paths.iter().map(|p| {
            let head = |kind, size: usize, adapter, id| DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size as u32, adapterId: adapter, id };
            let (sa, si, ta, ti) = (p.sourceInfo.adapterId, p.sourceInfo.id, p.targetInfo.adapterId, p.targetInfo.id);
            let mut s = DISPLAYCONFIG_SOURCE_DEVICE_NAME { header: head(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(), sa, si), ..Default::default() };
            DisplayConfigGetDeviceInfo(&mut s.header);
            let mut t = DISPLAYCONFIG_TARGET_DEVICE_NAME { header: head(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(), ta, ti), ..Default::default() };
            DisplayConfigGetDeviceInfo(&mut t.header);
            let mut c = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO { header: head(DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(), ta, ti), ..Default::default() };
            // Enabled, and not just an SDR desktop with managed colours.
            let hdr = DisplayConfigGetDeviceInfo(&mut c.header) == 0 && c.Anonymous.value & 2 != 0 && c.Anonymous.value & 4 == 0;
            let mut w = DISPLAYCONFIG_SDR_WHITE_LEVEL { header: head(DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>(), ta, ti), ..Default::default() };
            let white = if DisplayConfigGetDeviceInfo(&mut w.header) == 0 && w.SDRWhiteLevel > 0 { w.SDRWhiteLevel as f32 * 80.0 / 1000.0 } else { 200.0 };
            (from_wide(&s.viewGdiDeviceName), Screen { id: from_wide(&t.monitorDevicePath), name: from_wide(&t.monitorFriendlyDeviceName), hdr, white, ..Default::default() })
        }).collect()
    }
}

/// The screen a window is on, as `Screen::monitor`.
pub fn on(window: isize) -> isize { unsafe { MonitorFromWindow(HWND(window as _), MONITOR_DEFAULTTONEAREST) }.0 as isize }

/// The screen to record: the chosen one, else the one `window` is on, else the main one.
pub fn pick(chosen: &str, window: Option<isize>) -> Option<Screen> {
    let mut v = all();
    let on = window.map(on);
    let i = v.iter().position(|s| !chosen.is_empty() && s.id.eq_ignore_ascii_case(chosen))
        .or_else(|| v.iter().position(|s| Some(s.monitor) == on)).or_else(|| v.iter().position(|s| s.primary)).or(if v.is_empty() { None } else { Some(0) })?;
    Some(v.swap_remove(i))
}
