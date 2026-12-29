//! Where the pictures come from: a screen (desktop duplication) or one window (Windows.Graphics.Capture).
use crate::displays::Screen;
use kairos_core::{info, warn};
use kairos_media::{Colour, Gpu};
use std::sync::Arc;
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, Interface, Result, factory};

/// What a look at a source found.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Look {
    /// A new picture, in `Source::picture` until the next look.
    New,
    /// Nothing changed.
    Same,
}
/// A picture as Windows holds it.
#[derive(Clone)]
pub struct Shown {
    pub texture: ID3D11Texture2D,
    /// The part with the picture; None: all of it.
    pub part: Option<RECT>,
    pub size: (u32, u32),
    pub format: DXGI_FORMAT,
    pub colour: Colour,
    /// Clockwise, in degrees, to stand upright.
    pub turn: u32,
}
impl Shown {
    /// Upright width and height.
    pub fn upright(&self) -> (u32, u32) {
        let (w, h) = self.part.map_or(self.size, |r| ((r.right - r.left) as u32, (r.bottom - r.top) as u32));
        if self.turn % 180 == 0 { (w, h) } else { (h, w) }
    }
}

pub enum Source {
    Screen(Duplication),
    Window(Window),
    /// A moving pattern, for runs with no screen to copy.
    #[cfg(debug_assertions)]
    Fake(Fake),
}
impl Source {
    pub fn look(&mut self, wait_ms: u32) -> Result<Look> {
        match self {
            Source::Screen(s) => s.look(wait_ms), Source::Window(w) => w.look(),
            #[cfg(debug_assertions)]
            Source::Fake(f) => f.look(),
        }
    }
    pub fn picture(&self) -> Option<Shown> {
        match self {
            Source::Screen(s) => s.picture(), Source::Window(w) => w.picture(),
            #[cfg(debug_assertions)]
            Source::Fake(f) => Some(f.shown.clone()),
        }
    }
    pub fn pointer(&self) -> Option<&Pointer> { match self { Source::Screen(s) => Some(&s.pointer), _ => None } }
}

/// The mouse pointer: Windows gives it apart from the picture.
#[derive(Default)]
pub struct Pointer {
    pub visible: bool,
    pub at: (i32, i32),
    pub image: Option<PointerImage>,
    /// Counts the images.
    pub version: u32,
}
/// Premultiplied BGRA.
#[derive(Clone, Debug, PartialEq)]
pub struct PointerImage { pub width: u32, pub height: u32, pub pixels: Vec<u8> }

pub struct Duplication {
    output: IDXGIOutputDuplication, held: Option<ID3D11Texture2D>, owned: bool, size: (u32, u32), format: DXGI_FORMAT, turn: u32, hdr: bool,
    pub pointer: Pointer, shape: Vec<u8>, seen: bool, born: i64,
    /// The first picture counts whatever Windows says of it.
    pub any: bool,
}
impl Duplication {
    /// `hdr`: take an HDR desktop as it is. Else Windows gives the 8-bit picture of an SDR desktop, and an HDR one still
    /// comes as HDR (Windows's own 8-bit copy of it is washed out).
    pub fn new(gpu: &Arc<Gpu>, screen: &Screen) -> Result<Duplication> {
        unsafe {
            let output = output_of(gpu, &screen.device)?;
            let formats: &[DXGI_FORMAT] = if screen.hdr { &[DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM] } else { &[DXGI_FORMAT_B8G8R8A8_UNORM] };
            let output = match output.cast::<IDXGIOutput5>().and_then(|o| o.DuplicateOutput1(&gpu.device, 0, formats)) {
                Ok(d) => d,
                Err(e) if e.code() == E_ACCESSDENIED || e.code() == DXGI_ERROR_NOT_CURRENTLY_AVAILABLE || e.code() == DXGI_ERROR_SESSION_DISCONNECTED => return Err(e),
                Err(_) => output.cast::<IDXGIOutput1>()?.DuplicateOutput(&gpu.device)?,
            };
            let d = output.GetDesc();
            let turn = match d.Rotation { DXGI_MODE_ROTATION_ROTATE90 => 90, DXGI_MODE_ROTATION_ROTATE180 => 180, DXGI_MODE_ROTATION_ROTATE270 => 270, _ => 0 };
            Ok(Duplication { output, held: None, owned: false, size: (d.ModeDesc.Width, d.ModeDesc.Height), format: d.ModeDesc.Format, turn, hdr: screen.hdr, pointer: Pointer::default(), shape: vec![], seen: false, born: kairos_win::now(), any: false })
        }
    }
    /// Lets the last picture go and takes the newest. Kairos holds it in between, so Windows copies nothing for pictures
    /// nobody takes; what came meanwhile is there a moment after the letting go, which is what `wait_ms` waits for.
    fn look(&mut self, wait_ms: u32) -> Result<Look> {
        unsafe {
            let held = std::mem::take(&mut self.owned);
            self.held = None;
            if held { let _ = self.output.ReleaseFrame(); }
            let (mut i, mut r) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match self.output.AcquireNextFrame(if held { wait_ms } else { 0 }, &mut i, &mut r) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(Look::Same),
                Err(e) => return Err(e),
            }
            self.owned = true;
            let texture: ID3D11Texture2D = r.ok_or_else(|| Error::from(E_FAIL))?.cast()?;
            let was = self.pointer.visible;
            let mut moved = false;
            if i.LastMouseUpdateTime != 0 {
                let p = i.PointerPosition;
                moved = p.Visible.as_bool() != was || self.pointer.at != (p.Position.x, p.Position.y);
                self.pointer.visible = p.Visible.as_bool();
                if p.Visible.as_bool() { self.pointer.at = (p.Position.x, p.Position.y); }
            }
            if i.PointerShapeBufferSize > 0 { self.read_shape(i.PointerShapeBufferSize); moved = true; }
            // Before the desktop's first change after a start the texture can be empty.
            let changed = i.LastPresentTime != 0 || !self.seen && (i.AccumulatedFrames > 0 || self.any);
            self.seen |= changed;
            self.held = Some(texture);
            Ok(if changed || self.seen && moved && (was || self.pointer.visible) { Look::New } else { Look::Same })
        }
    }
    unsafe fn read_shape(&mut self, size: u32) {
        unsafe {
            self.shape.resize(size as usize, 0);
            let (mut need, mut info) = (0, DXGI_OUTDUPL_POINTER_SHAPE_INFO::default());
            if self.output.GetFramePointerShape(size, self.shape.as_mut_ptr() as _, &mut need, &mut info).is_ok() && let Some(p) = pointer_image(&info, &self.shape) {
                self.pointer.image = Some(p);
                self.pointer.version += 1;
            }
        }
    }
    fn picture(&self) -> Option<Shown> {
        if !self.seen { return None; }
        let mut d = D3D11_TEXTURE2D_DESC::default();
        let texture = self.held.clone()?;
        unsafe { texture.GetDesc(&mut d); }
        let colour = match d.Format { DXGI_FORMAT_R16G16B16A16_FLOAT => Colour::ScRgb, DXGI_FORMAT_R10G10B10A2_UNORM if self.hdr => Colour::Hdr10, _ => Colour::Srgb };
        Some(Shown { texture, part: None, size: (d.Width, d.Height), format: d.Format, colour, turn: self.turn })
    }
    /// It gave nothing for a quarter of a second since it was opened.
    pub fn blank(&self) -> bool { !self.seen && !self.any && kairos_win::now() - self.born > kairos_core::packet::SECOND / 4 }
    pub fn describe(&self) -> String { format!("{}x{} format {} turned {}", self.size.0, self.size.1, self.format.0, self.turn) }
}
impl Drop for Duplication {
    fn drop(&mut self) { self.held = None; if self.owned { unsafe { let _ = self.output.ReleaseFrame(); } } }
}

/// The adapter a screen hangs on: its desktop can be copied on that one only.
pub fn adapter_of(device: &str) -> Option<IDXGIAdapter1> {
    unsafe {
        let f: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        (0..).map_while(|i| f.EnumAdapters1(i).ok()).find(|a| outputs(a).any(|o| is_named(&o, device)))
    }
}
fn outputs(a: &IDXGIAdapter1) -> impl Iterator<Item = IDXGIOutput> + '_ { (0..).map_while(move |i| unsafe { a.EnumOutputs(i).ok() }) }
fn is_named(o: &IDXGIOutput, device: &str) -> bool { unsafe { o.GetDesc() }.is_ok_and(|d| kairos_win::from_wide(&d.DeviceName) == device) }
fn output_of(gpu: &Gpu, device: &str) -> Result<IDXGIOutput> {
    let a: IDXGIAdapter1 = unsafe { gpu.device.cast::<IDXGIDevice>()?.GetAdapter()?.cast()? };
    if let Some(o) = outputs(&a).find(|o| is_named(o, device)) { return Ok(o); }
    // After a mode change or a monitor plugged in the device's own adapter still lists the old outputs.
    unsafe {
        let a: IDXGIAdapter1 = CreateDXGIFactory1::<IDXGIFactory4>()?.EnumAdapterByLuid(gpu.luid)?;
        outputs(&a).find(|o| is_named(o, device)).ok_or_else(|| DXGI_ERROR_NOT_FOUND.into())
    }
}

/// Windows's three kinds of pointer as one picture. Pixels that turn what is under them over (a text beam) are black
/// with a white edge.
fn pointer_image(info: &DXGI_OUTDUPL_POINTER_SHAPE_INFO, data: &[u8]) -> Option<PointerImage> {
    let (w, pitch) = (info.Width as usize, info.Pitch as usize);
    let mono = info.Type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32;
    let h = info.Height as usize / if mono { 2 } else { 1 };
    if w == 0 || h == 0 || w > 1024 || h > 1024 || data.len() < pitch * info.Height as usize || pitch < if mono { w.div_ceil(8) } else { w * 4 } { return None; }
    let mut out = vec![0u8; w * h * 4];
    let mut turned = vec![];
    for y in 0..h {
        for x in 0..w {
            let o = (y * w + x) * 4;
            if mono {
                let bit = |row: usize| data[row * pitch + x / 8] >> (7 - x % 8) & 1 == 1;
                match (bit(y), bit(y + h)) {
                    (false, white) => out[o..o + 4].copy_from_slice(&if white { [255; 4] } else { [0, 0, 0, 255] }),
                    (true, true) => turned.push((x, y)),
                    (true, false) => {}
                }
                continue;
            }
            let p = &data[y * pitch + x * 4..][..4];
            if info.Type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR.0 as u32 {
                if p[3] == 0 { out[o..o + 4].copy_from_slice(&[p[0], p[1], p[2], 255]); } else if p[..3] != [0, 0, 0] { turned.push((x, y)); }
            } else {
                let a = p[3] as u32;
                for c in 0..3 { out[o + c] = (p[c] as u32 * a / 255) as u8; }
                out[o + 3] = p[3];
            }
        }
    }
    for &(x, y) in &turned { out[(y * w + x) * 4 + 3] = 255; }
    for &(x, y) in &turned {
        for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
            if nx < w && ny < h && out[(ny * w + nx) * 4 + 3] == 0 { out[(ny * w + nx) * 4..][..4].copy_from_slice(&[255; 4]); }
        }
    }
    Some(PointerImage { width: w as u32, height: h as u32, pixels: out })
}

pub struct Window {
    pub hwnd: isize, item: GraphicsCaptureItem, pool: Direct3D11CaptureFramePool, session: GraphicsCaptureSession, device: IDirect3DDevice,
    size: SizeInt32, held: Option<(Direct3D11CaptureFrame, ID3D11Texture2D)>, hdr: bool, checked: i64, part: Option<RECT>,
}
impl Window {
    pub fn new(gpu: &Arc<Gpu>, hwnd: isize, cursor: bool, hdr: bool, interval: i64) -> Result<Window> {
        unsafe {
            let item: GraphicsCaptureItem = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForWindow(HWND(hwnd as _))?;
            let device: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&gpu.device.cast::<IDXGIDevice>()?)?.cast()?;
            let size = item.Size()?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, Self::format(hdr), 2, size)?;
            let session = pool.CreateCaptureSession(&item)?;
            // What this Windows does not know is left as it is.
            let _ = session.SetIsCursorCaptureEnabled(cursor);
            let _ = session.SetIsBorderRequired(false);
            let _ = session.SetMinUpdateInterval(windows::Foundation::TimeSpan { duration: interval * 9 / 10 });
            session.StartCapture()?;
            Ok(Window { hwnd, item, pool, session, device, size, held: None, hdr, checked: 0, part: None })
        }
    }
    fn format(hdr: bool) -> DirectXPixelFormat { if hdr { DirectXPixelFormat::R16G16B16A16Float } else { DirectXPixelFormat::B8G8R8A8UIntNormalized } }
    fn look(&mut self) -> Result<Look> {
        let mut newest = None;
        while let Ok(f) = self.pool.TryGetNextFrame() { newest = Some(f); }
        let Some(f) = newest else { return Ok(Look::Same) };
        let size = f.ContentSize()?;
        let resized = (size.Width, size.Height) != (self.size.Width, self.size.Height);
        let t = kairos_win::now();
        if resized || t - self.checked > kairos_core::packet::SECOND { self.checked = t; self.part = client_part(self.hwnd, size); }
        if resized && size.Width > 0 && size.Height > 0 {
            // This picture is cut or padded to the old size; the next one fits.
            self.held = None;
            self.size = size;
            drop(f);
            self.pool.Recreate(&self.device, Self::format(self.hdr), 2, size)?;
            return Ok(Look::Same);
        }
        let texture = unsafe { f.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()? };
        self.held = Some((f, texture));
        Ok(Look::New)
    }
    fn picture(&self) -> Option<Shown> {
        let texture = self.held.as_ref()?.1.clone();
        Some(Shown { texture, part: self.part, size: (self.size.Width as u32, self.size.Height as u32), format: if self.hdr { DXGI_FORMAT_R16G16B16A16_FLOAT } else { DXGI_FORMAT_B8G8R8A8_UNORM },
            colour: if self.hdr { Colour::ScRgb } else { Colour::Srgb }, turn: 0 })
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        self.held = None;
        let _ = self.session.Close();
        let _ = self.pool.Close();
        let _ = &self.item;
    }
}
/// The window without its frame and title, in the captured picture; None: all of it.
fn client_part(hwnd: isize, size: SizeInt32) -> Option<RECT> {
    unsafe {
        let h = HWND(hwnd as _);
        let (mut frame, mut client, mut at) = (RECT::default(), RECT::default(), POINT::default());
        DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut frame as *mut _ as _, size_of::<RECT>() as u32).ok()?;
        GetClientRect(h, &mut client).ok()?;
        if !ClientToScreen(h, &mut at).as_bool() { return None; }
        let (x, y) = ((at.x - frame.left).max(0), (at.y - frame.top).max(0));
        let r = RECT { left: x, top: y, right: (x + client.right).min(size.Width), bottom: (y + client.bottom).min(size.Height) };
        (r.right - r.left >= 16 && r.bottom - r.top >= 16 && (r.left, r.top, r.right, r.bottom) != (0, 0, size.Width, size.Height)).then_some(r)
    }
}
/// A window that can give a picture now.
pub fn shows(hwnd: isize) -> bool { unsafe { let h = HWND(hwnd as _); IsWindow(Some(h)).as_bool() && !IsIconic(h).as_bool() && IsWindowVisible(h).as_bool() } }

/// The errors after which the screen is asked for again: a mode change, exclusive full screen, the secure desktop.
pub fn passes(e: &Error) -> bool {
    [DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_ACCESS_DENIED, E_ACCESSDENIED, DXGI_ERROR_NOT_CURRENTLY_AVAILABLE, DXGI_ERROR_SESSION_DISCONNECTED, DXGI_ERROR_MODE_CHANGE_IN_PROGRESS,
        DXGI_ERROR_NOT_FOUND, DXGI_ERROR_INVALID_CALL, E_INVALIDARG].contains(&e.code())
}

/// Opens the source, saying what it is.
pub fn open(gpu: &Arc<Gpu>, screen: &Screen, window: Option<isize>, cursor: bool, interval: i64) -> Result<Source> {
    #[cfg(debug_assertions)]
    if crate::fake() { return Ok(Source::Fake(Fake::new(gpu, screen.size())?)); }
    if let Some(h) = window {
        match Window::new(gpu, h, cursor, screen.hdr, interval) {
            Ok(w) => { info!("picture: window {h:#x} {}x{}", w.size.Width, w.size.Height); return Ok(Source::Window(w)); }
            Err(e) => warn!("picture: the window cannot be captured: {e}"),
        }
    }
    let d = Duplication::new(gpu, screen)?;
    info!("picture: {} {}{}", screen.device, d.describe(), if screen.hdr { " HDR" } else { "" });
    Ok(Source::Screen(d))
}

#[cfg(debug_assertions)]
pub struct Fake { gpu: Arc<Gpu>, shown: Shown, n: u32 }
#[cfg(debug_assertions)]
impl Fake {
    const BAND: u32 = 32;
    fn new(gpu: &Arc<Gpu>, size: (u32, u32)) -> Result<Fake> {
        let d = D3D11_TEXTURE2D_DESC { Width: size.0, Height: size.1, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT, BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32, ..Default::default() };
        let mut t = None;
        unsafe { gpu.device.CreateTexture2D(&d, None, Some(&mut t))?; }
        let shown = Shown { texture: t.ok_or_else(|| Error::from(E_FAIL))?, part: None, size, format: d.Format, colour: Colour::Srgb, turn: 0 };
        Ok(Fake { gpu: gpu.clone(), shown, n: 0 })
    }
    fn look(&mut self) -> Result<Look> {
        self.n += 1;
        // A coloured band that moves down.
        let (w, h) = self.shown.size;
        let y = self.n * Self::BAND % h.max(1);
        let to = D3D11_BOX { left: 0, top: y, front: 0, right: w, bottom: (y + Self::BAND).min(h), back: 1 };
        let px = [self.n as u8, (self.n / 3) as u8, 200, 255].repeat((w * Self::BAND) as usize);
        unsafe { self.gpu.context.UpdateSubresource(&self.shown.texture, 0, Some(&to), px.as_ptr() as _, w * 4, 0); }
        Ok(Look::New)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pointers_of_every_kind() {
        let info = |kind: DXGI_OUTDUPL_POINTER_SHAPE_TYPE, w, h, pitch| DXGI_OUTDUPL_POINTER_SHAPE_INFO { Type: kind.0 as u32, Width: w, Height: h, Pitch: pitch, HotSpot: Default::default() };
        // One row of eight: black, white, clear, turned, then clear.
        let p = pointer_image(&info(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME, 8, 2, 1), &[0b0011_1111, 0b0101_0000]).unwrap();
        assert_eq!(p.pixels[..20], [0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255, 255, 255, 255, 255]);
        let p = pointer_image(&info(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR, 1, 1, 4), &[200, 100, 50, 128]).unwrap();
        assert_eq!(p.pixels, [100, 50, 25, 128]);
        let p = pointer_image(&info(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR, 2, 1, 8), &[1, 2, 3, 0, 0, 0, 0, 255]).unwrap();
        assert_eq!(p.pixels, [1, 2, 3, 255, 0, 0, 0, 0]);
        assert!(pointer_image(&info(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR, 8, 8, 4), &[0; 64]).is_none());
    }
}
