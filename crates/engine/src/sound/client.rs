//! One capture from Windows: a device, what a device plays, or a process with its children. Always 48 kHz, two channels.
use super::devices;
use std::sync::mpsc;
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::{BLOB, CLSCTX_ALL};
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::*;

pub const RATE: i64 = 48_000;
/// Windows keeps this much for a thread that comes late (100 ns units).
const BUFFER: i64 = 10_000_000;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target { Input(String), Output(String), Process(u32) }

pub struct Client { from: From, name: String }
enum From {
    Windows { audio: IAudioClient, capture: IAudioCaptureClient, ready: HANDLE, channels: usize },
    /// A tone, for runs on a PC without sound.
    #[cfg(debug_assertions)]
    Fake { at: i64, hz: f32 },
}

fn format(channels: u16, mask: u32) -> WAVEFORMATEXTENSIBLE {
    let align = channels * 4;
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX { wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16, nChannels: channels, nSamplesPerSec: RATE as u32, nAvgBytesPerSec: RATE as u32 * align as u32, nBlockAlign: align, wBitsPerSample: 32, cbSize: 22 },
        Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: 32 }, dwChannelMask: mask, SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
    }
}

impl Client {
    pub fn open(target: &Target) -> Result<Client> {
        #[cfg(debug_assertions)]
        if crate::fake() {
            let hz = match target { Target::Input(_) => 330.0, Target::Output(_) => 220.0, Target::Process(p) => 400.0 + (p % 400) as f32 };
            return Ok(Client { from: From::Fake { at: kairos_win::now(), hz }, name: format!("{target:?}") });
        }
        unsafe {
            let (audio, flags, channels, name): (IAudioClient, u32, u16, String) = match target {
                Target::Process(pid) => (process_client(*pid)?, AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 8, format!("process {pid}")),
                Target::Input(id) | Target::Output(id) => {
                    let out = matches!(target, Target::Output(_));
                    let d = devices::find(&devices::enumerator()?, id, out)?;
                    let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY | if out { AUDCLNT_STREAMFLAGS_LOOPBACK } else { 0 };
                    (d.Activate(CLSCTX_ALL, None)?, flags, 2, devices::name_of(&d))
                }
            };
            // A program's sound is asked for in eight channels: asked for in two, a surround game loses its middle and its sides.
            let f = format(channels, if channels == 8 { 0x63F } else { 3 });
            audio.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER, 0, &f.Format, None)?;
            let ready = if flags & AUDCLNT_STREAMFLAGS_EVENTCALLBACK != 0 {
                // Windows wants the event; nobody waits on it: the sound thread looks at its own pace.
                let h = CreateEventW(None, false, false, None)?;
                if let Err(e) = audio.SetEventHandle(h) { let _ = CloseHandle(h); return Err(e); }
                h
            } else { HANDLE::default() };
            let made = audio.GetService::<IAudioCaptureClient>().and_then(|c| audio.Start().map(|_| c));
            match made {
                Ok(capture) => Ok(Client { from: From::Windows { audio, capture, ready, channels: channels as usize }, name }),
                Err(e) => { if !ready.is_invalid() { let _ = CloseHandle(ready); } Err(e) }
            }
        }
    }
    pub fn name(&self) -> &str { &self.name }

    /// Hands over everything that came: the time of the first sample (100 ns, QPC; None: Windows does not know) and the
    /// samples, or None for that many silent ones. `fold`: room for the mix down to two channels, kept by the caller.
    pub fn read(&mut self, fold: &mut Vec<f32>, mut got: impl FnMut(Option<i64>, usize, Option<&[f32]>)) -> Result<()> {
        let (capture, channels) = match &mut self.from {
            From::Windows { capture, channels, .. } => (&*capture, *channels),
            #[cfg(debug_assertions)]
            From::Fake { at, hz } => {
                while *at + 100_000 <= kairos_win::now() {
                    fold.clear();
                    fold.extend((0..480).flat_map(|i| { let s = ((*at / 100_000 * 480 + i) as f32 * *hz * std::f32::consts::TAU / 48_000.0).sin() * 0.2; [s, s] }));
                    got(Some(*at), 480, Some(fold));
                    *at += 100_000;
                }
                return Ok(());
            }
        };
        unsafe {
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags, mut qpc) = (std::ptr::null_mut(), 0u32, 0u32, 0u64);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut qpc))?;
                if frames == 0 { break; }
                let n = frames as usize;
                let at = (qpc != 0 && flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 == 0).then_some(qpc as i64);
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() { got(at, n, None); } else {
                    let raw = std::slice::from_raw_parts(data as *const f32, n * channels);
                    if raw.iter().all(|&s| s == 0.0) { got(at, n, None); }
                    else if channels == 2 { got(at, n, Some(raw)); }
                    else { fold_down(raw, fold); got(at, n, Some(fold)); }
                }
                capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        #[allow(irrefutable_let_patterns)]
        if let From::Windows { audio, ready, .. } = &self.from { unsafe { let _ = audio.Stop(); if !ready.is_invalid() { let _ = CloseHandle(*ready); } } }
    }
}

/// 7.1 to stereo: the middle and the sides at -3 dB; the subwoofer left out.
pub fn fold_down(raw: &[f32], out: &mut Vec<f32>) {
    const SIDE: f32 = std::f32::consts::FRAC_1_SQRT_2;
    out.clear();
    out.extend(raw.chunks_exact(8).flat_map(|s| {
        let middle = SIDE * s[2];
        [s[0] + middle + SIDE * (s[4] + s[6]), s[1] + middle + SIDE * (s[5] + s[7])]
    }));
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Done(mpsc::Sender<()>);
impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> { let _ = self.0.send(()); Ok(()) }
}
fn process_client(pid: u32) -> Result<IAudioClient> {
    unsafe {
        let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 { ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: pid, ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE } },
        };
        // Never cleared: the blob is this function's own.
        let variant = std::mem::ManuallyDrop::new(PROPVARIANT { Anonymous: PROPVARIANT_0 { Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
            vt: VT_BLOB, Anonymous: PROPVARIANT_0_0_0 { blob: BLOB { cbSize: size_of_val(&params) as u32, pBlobData: &mut params as *mut _ as *mut u8 } }, ..Default::default()
        }) } });
        let (tx, rx) = mpsc::channel();
        let done: IActivateAudioInterfaceCompletionHandler = Done(tx).into();
        let op = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*variant), &done)?;
        if rx.recv_timeout(Duration::from_millis(700)).is_err() { return Err(Error::from(ERROR_TIMEOUT.to_hresult())); }
        let (mut hr, mut unknown) = (HRESULT(0), None);
        op.GetActivateResult(&mut hr, &mut unknown)?;
        hr.ok()?;
        unknown.ok_or_else(|| Error::from(E_FAIL))?.cast()
    }
}

/// Windows records single programs from version 2004 on.
pub fn processes_supported() -> bool {
    static YES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *YES.get_or_init(|| crate::fake() || kairos_win::reg::read_string(windows::Win32::System::Registry::HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber")
        .and_then(|b| b.parse::<u32>().ok()).is_some_and(|b| b >= 19041))
}
