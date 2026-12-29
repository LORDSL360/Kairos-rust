//! Sound devices: which there are, which Windows uses, and who plays on them.
use kairos_core::ipc::Named;
use std::collections::HashSet;
use windows::Win32::Devices::FunctionDiscovery::{PKEY_Device_EnumeratorName, PKEY_Device_FriendlyName};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::*;
use windows::core::*;

/// A string Windows gave, freed.
pub unsafe fn take(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}
pub fn enumerator() -> Result<IMMDeviceEnumerator> { unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } }
pub fn id_of(d: &IMMDevice) -> String { unsafe { d.GetId().map(|p| take(p)).unwrap_or_default() } }
fn property(d: &IMMDevice, key: &PROPERTYKEY) -> String {
    unsafe {
        let Ok(mut v) = d.OpenPropertyStore(STGM_READ).and_then(|s| s.GetValue(key)) else { return String::new() };
        let s = PropVariantToStringAlloc(&v).map(|p| take(p)).unwrap_or_default();
        let _ = PropVariantClear(&mut v);
        s
    }
}
pub fn name_of(d: &IMMDevice) -> String { property(d, &PKEY_Device_FriendlyName) }
/// A headset's hands-free microphone: opening it drops the headset's sound to a phone call's.
fn hands_free(d: &IMMDevice) -> bool { property(d, &PKEY_Device_EnumeratorName).eq_ignore_ascii_case("BTHHFENUM") }

fn all(e: &IMMDeviceEnumerator, flow: EDataFlow) -> Vec<IMMDevice> {
    unsafe {
        let Ok(c) = e.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else { return vec![] };
        (0..c.GetCount().unwrap_or(0)).filter_map(|i| c.Item(i).ok()).collect()
    }
}
pub fn list(render: bool) -> Vec<Named> {
    let Ok(e) = enumerator() else { return vec![] };
    all(&e, if render { eRender } else { eCapture }).iter().map(|d| Named { id: id_of(d), name: name_of(d) }).collect()
}
/// The device a setting means now. "default" is what Windows uses; for a microphone never a Bluetooth headset's
/// hands-free one while there is another.
pub fn find(e: &IMMDeviceEnumerator, id: &str, render: bool) -> Result<IMMDevice> {
    unsafe {
        if !matches!(id, "" | "default") { return e.GetDevice(PCWSTR(kairos_win::wide(id).as_ptr())); }
        if render { return e.GetDefaultAudioEndpoint(eRender, eConsole); }
        let calls = e.GetDefaultAudioEndpoint(eCapture, eCommunications)?;
        if !hands_free(&calls) { return Ok(calls); }
        let own = e.GetDefaultAudioEndpoint(eCapture, eConsole).ok().filter(|d| !hands_free(d));
        Ok(own.or_else(|| all(e, eCapture).into_iter().find(|d| !hands_free(d))).unwrap_or(calls))
    }
}

/// Who has a sound session: every process with one, and those playing on the devices in `rows` (and not on the main device too).
pub fn players(e: &IMMDeviceEnumerator, rows: &[String]) -> (HashSet<u32>, HashSet<u32>) {
    let (mut with_sound, mut on_rows, mut on_main) = (HashSet::new(), HashSet::new(), HashSet::new());
    let main = unsafe { e.GetDefaultAudioEndpoint(eRender, eConsole).map(|d| id_of(&d)).unwrap_or_default() };
    for d in all(e, eRender) {
        let id = id_of(&d);
        for (pid, active) in sessions(&d).unwrap_or_default() {
            with_sound.insert(pid);
            if rows.contains(&id) { on_rows.insert(pid); } else if active && id == main { on_main.insert(pid); }
        }
    }
    on_rows.retain(|p| !on_main.contains(p));
    (with_sound, on_rows)
}
fn sessions(d: &IMMDevice) -> Result<Vec<(u32, bool)>> {
    unsafe {
        let m: IAudioSessionManager2 = d.Activate(CLSCTX_ALL, None)?;
        let s = m.GetSessionEnumerator()?;
        Ok((0..s.GetCount()?).filter_map(|i| {
            let c = s.GetSession(i).ok()?;
            let state = c.GetState().ok()?;
            let pid = c.cast::<IAudioSessionControl2>().ok()?.GetProcessId().ok()?;
            (pid != 0 && state != AudioSessionStateExpired).then_some((pid, state == AudioSessionStateActive))
        }).collect())
    }
}

/// Says when a device or a program's sound comes or goes, on Windows's own threads.
pub struct Watch { devices: IMMDeviceEnumerator, client: IMMNotificationClient, sessions: Vec<(IAudioSessionManager2, IAudioSessionNotification)>, tell: Tell }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Change { Devices, Session }
type Tell = std::sync::Arc<dyn Fn(Change) + Send + Sync>;

#[implement(IMMNotificationClient)]
struct Devices(Tell);
impl IMMNotificationClient_Impl for Devices_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> { (self.0)(Change::Devices); Ok(()) }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> { (self.0)(Change::Devices); Ok(()) }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> { (self.0)(Change::Devices); Ok(()) }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> { Ok(()) }
}
#[implement(IAudioSessionNotification)]
struct Sessions(Tell);
impl IAudioSessionNotification_Impl for Sessions_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> { (self.0)(Change::Session); Ok(()) }
}

impl Watch {
    pub fn new(e: &IMMDeviceEnumerator, tell: Tell) -> Result<Watch> {
        let client: IMMNotificationClient = Devices(tell.clone()).into();
        unsafe { e.RegisterEndpointNotificationCallback(&client)?; }
        Ok(Watch { devices: e.clone(), client, sessions: vec![], tell })
    }
    /// Listens for new sessions on every playback device there is now (again after a device change).
    pub fn sessions(&mut self, on: bool) {
        self.drop_sessions();
        if !on { return; }
        for d in all(&self.devices, eRender) {
            unsafe {
                let Ok(m) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
                let n: IAudioSessionNotification = Sessions(self.tell.clone()).into();
                // Windows tells of new sessions only once the present ones were asked for.
                if m.RegisterSessionNotification(&n).is_ok() { let _ = m.GetSessionEnumerator().and_then(|s| s.GetCount()); self.sessions.push((m, n)); }
            }
        }
    }
    fn drop_sessions(&mut self) { for (m, n) in self.sessions.drain(..) { unsafe { let _ = m.UnregisterSessionNotification(&n); } } }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.drop_sessions();
        unsafe { let _ = self.devices.UnregisterEndpointNotificationCallback(&self.client); }
    }
}
