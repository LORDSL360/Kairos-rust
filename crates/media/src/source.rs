//! What every reader of files shares: Media Foundation's source reader, opened by path, and exact seeking over it.
use std::path::Path;
use crate::mft::{self, Free, unpair};
use kairos_core::packet::{SECOND, Ticks};
use windows::Win32::Media::MediaFoundation::*;
use windows::core::{GUID, PCWSTR, Result};

pub const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const ALL: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;

/// A reader with no stream chosen.
pub fn open(path: &Path, attributes: &IMFAttributes) -> Result<IMFSourceReader> {
    let wide = kairos_win::wide(path);
    unsafe {
        // As a file, not an address: '#' and '%' in a name mean nothing here.
        let r = MFCreateFile(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE, PCWSTR(wide.as_ptr())).and_then(|f| MFCreateSourceReaderFromByteStream(&f, attributes))
            .or_else(|_| MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), attributes))?;
        r.SetStreamSelection(ALL, false)?;
        Ok(r)
    }
}
pub fn duration(r: &IMFSourceReader) -> Ticks {
    unsafe { r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION) }.ok().and_then(|v| u64::try_from(&v).ok()).map_or(0, |v| v.min(i64::MAX as u64) as i64)
}
pub fn go_to(r: &IMFSourceReader, t: Ticks) -> Result<()> { unsafe { r.SetCurrentPosition(&GUID::zeroed(), &t.max(0).into()) } }

/// One ReadSample.
pub enum Read { Sample(IMFSample, Ticks), Nothing, End }
/// `changed` is set when the stream's type is another from here on.
pub fn read(r: &IMFSourceReader, stream: u32, changed: &mut bool) -> Result<Read> {
    let (mut flags, mut time, mut sample) = (0, 0, None);
    unsafe { r.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))?; }
    let has = |f: MF_SOURCE_READER_FLAG| flags & f.0 as u32 != 0;
    if has(MF_SOURCE_READERF_ERROR) { return Err(MF_E_INVALID_STREAM_DATA.into()); }
    if has(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) { *changed = true; }
    Ok(match sample { Some(s) => Read::Sample(s, time), None if has(MF_SOURCE_READERF_ENDOFSTREAM) => Read::End, None => Read::Nothing })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layout { Nv12, P010, Bgrx }
/// The pictures of a file as the decoder gives them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub layout: Layout,
    /// The decoder's picture, padding included.
    pub coded: (u32, u32),
    /// What of it is shown, from the top left.
    pub shown: (u32, u32),
    pub stride: i32,
}

pub struct Picture { pub sample: Free<IMFSample>, pub pts: Ticks, pub duration: Ticks }
impl Clone for Picture { fn clone(&self) -> Self { Picture { sample: self.sample.clone(), ..*self } } }

/// A file's pictures one after another, with exact seeks.
pub struct Pictures {
    reader: Free<IMFSourceReader>,
    pub shape: Shape,
    pub fps: (u32, u32),
    pub rotation: u32,
    pub hdr: bool,
    pub duration: Ticks,
    /// Read already, given next.
    ready: Option<Picture>,
    /// Pictures before this one are only decoded.
    want: Option<Ticks>,
    /// Time of the last picture decoded; None after a jump.
    last: Option<Ticks>,
}
/// Times in files are rounded; a request this little early still means the picture.
const ROUNDING: Ticks = 2000;

impl Pictures {
    /// `common`: attributes for the reader. Asks for the decoder's own format first, then for one converted by Media Foundation.
    pub fn open(path: &Path, common: impl Fn() -> Result<IMFAttributes>, convert: (&GUID, Layout)) -> Result<Pictures> {
        let first = Self::with(path, &common()?, &[Layout::Nv12, Layout::P010]);
        match first {
            Err(e) if e.code() != MF_E_UNSUPPORTED_BYTESTREAM_TYPE => {
                let a = common()?;
                unsafe { a.SetUINT32(convert.0, 1)?; }
                Self::with(path, &a, &[convert.1])
            }
            r => r,
        }
    }
    fn with(path: &Path, attributes: &IMFAttributes, layouts: &[Layout]) -> Result<Pictures> {
        let r = open(path, attributes)?;
        unsafe {
            r.SetStreamSelection(VIDEO, true)?;
            let native = r.GetNativeMediaType(VIDEO, 0)?;
            let ten = matches!(native.GetUINT32(&MF_MT_VIDEO_PROFILE).ok().map(|p| (native.GetGUID(&MF_MT_SUBTYPE).unwrap_or_default(), p as i32)),
                Some((s, p)) if (s == MFVideoFormat_HEVC && p == eAVEncH265VProfile_Main_420_10.0) || (s == MFVideoFormat_AV1 && p == eAVEncAV1VProfile_Main_420_10.0));
            let transfer = |t: &IMFMediaType| t.GetUINT32(&MF_MT_TRANSFER_FUNCTION).unwrap_or(0) as i32;
            let mut hdr = transfer(&native) == MFVideoTransFunc_2084.0;
            let mut order = layouts.to_vec();
            if ten || hdr { order.reverse(); }
            let mut last = MF_E_INVALIDMEDIATYPE.into();
            let mut set = false;
            for l in order {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, match l { Layout::Nv12 => &MFVideoFormat_NV12, Layout::P010 => &MFVideoFormat_P010, Layout::Bgrx => &MFVideoFormat_RGB32 })?;
                match r.SetCurrentMediaType(VIDEO, None, &t) { Ok(()) => { set = true; break; } Err(e) => last = e }
            }
            if !set { return Err(last); }
            roomy(&r);
            let shape = shape(&r)?;
            let current = r.GetCurrentMediaType(VIDEO)?;
            hdr |= transfer(&current) == MFVideoTransFunc_2084.0;
            let fps = [&current, &native].iter().find_map(|t| t.GetUINT64(&MF_MT_FRAME_RATE).ok().map(unpair).filter(|f| f.0 > 0 && f.1 > 0)).unwrap_or((30, 1));
            let rotation = native.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0) % 360 / 90 * 90;
            Ok(Pictures { duration: duration(&r), reader: Free(r), shape, fps, rotation, hdr: hdr && shape.layout == Layout::P010, ready: None,
                // What an edit list hides before the start is decoded, not shown.
                want: Some(0), last: None })
        }
    }
    /// The next picture `next` gives is the one shown at `t`.
    pub fn seek(&mut self, t: Ticks) -> Result<()> {
        let t = t.max(0);
        // A little ahead: decoding on is faster than starting at a key picture again.
        let near = self.last.is_some_and(|l| l <= t && t - l < SECOND);
        let held = self.ready.as_ref().is_some_and(|r| r.pts > t + ROUNDING);
        if !near || held { self.jump(t)?; }
        self.want = Some(t);
        Ok(())
    }
    /// Reads the first picture now; `next` gives it.
    pub fn first(&mut self) -> Result<()> { if self.ready.is_none() { self.ready = self.decode()?; } Ok(()) }
    fn jump(&mut self, t: Ticks) -> Result<()> {
        (self.ready, self.last) = (None, None);
        go_to(&self.reader, t)
    }
    /// The key picture at or before `t`.
    pub fn near(&mut self, t: Ticks) -> Result<Option<Picture>> {
        self.jump(t)?;
        self.want = None;
        self.decode()
    }
    pub fn next(&mut self) -> Result<Option<Picture>> {
        let Some(want) = self.want.take() else { return match self.ready.take() { Some(p) => Ok(Some(p)), None => self.decode() }; };
        let mut before: Option<Picture> = None;
        let mut back = SECOND;
        loop {
            let Some(p) = (match self.ready.take() { Some(p) => Some(p), None => self.decode()? }) else { return Ok(before); };
            if p.pts > want + ROUNDING {
                if let Some(b) = before { self.ready = Some(p); return Ok(Some(b)); }
                // The file went to a key picture after `want`: from further back, or it is the first there is.
                if want == 0 || back > 16 * SECOND { return Ok(Some(p)); }
                self.jump(want - back)?;
                back *= 4;
                continue;
            }
            if p.pts + p.duration > want + ROUNDING { return Ok(Some(p)); }
            before = Some(p);
        }
    }
    fn decode(&mut self) -> Result<Option<Picture>> {
        loop {
            let mut changed = false;
            let read = read(&self.reader, VIDEO, &mut changed)?;
            if changed { self.shape = shape(&self.reader)?; }
            match read {
                Read::Sample(sample, pts) => {
                    let usual = SECOND * self.fps.1 as i64 / self.fps.0 as i64;
                    let duration = unsafe { sample.GetSampleDuration() }.ok().filter(|&d| d > 0).unwrap_or(usual);
                    self.last = Some(pts);
                    return Ok(Some(Picture { sample: Free(sample), pts, duration }));
                }
                Read::Nothing => {}
                Read::End => { self.last = None; return Ok(None); }
            }
        }
    }
}

/// Asks the decoder for textures enough that some pictures can be kept: one that has given all of its own away stands still.
fn roomy(r: &IMFSourceReader) {
    use windows::core::Interface;
    let Ok(x) = r.cast::<IMFSourceReaderEx>() else { return };
    for i in 0..4 {
        let (mut kind, mut t) = (GUID::zeroed(), None);
        if unsafe { x.GetTransformForStream(VIDEO, i, Some(&mut kind), &mut t) }.is_err() { return; }
        if let Some(t) = t && kind == MFT_CATEGORY_VIDEO_DECODER && let Ok(a) = unsafe { t.GetOutputStreamAttributes(0) } {
            unsafe { let _ = a.SetUINT32(&MF_SA_MINIMUM_OUTPUT_SAMPLE_COUNT, crate::reader::KEPT as u32); }
        }
    }
}

fn shape(r: &IMFSourceReader) -> Result<Shape> {
    unsafe {
        let t = r.GetCurrentMediaType(VIDEO)?;
        let s = t.GetGUID(&MF_MT_SUBTYPE)?;
        let layout = if s == MFVideoFormat_P010 { Layout::P010 } else if s == MFVideoFormat_NV12 { Layout::Nv12 } else { Layout::Bgrx };
        let coded = unpair(t.GetUINT64(&MF_MT_FRAME_SIZE)?);
        if coded.0 == 0 || coded.1 == 0 || coded.0 > 16384 || coded.1 > 16384 { return Err(MF_E_INVALIDMEDIATYPE.into()); }
        // MFVideoArea: two offsets of four bytes, then the size.
        let area = mft::blob(&t, &MF_MT_MINIMUM_DISPLAY_APERTURE).and_then(|b| {
            let n = |at: usize| Some(i32::from_le_bytes(*b.get(at..at + 4)?.first_chunk()?));
            Some((n(8)?, n(12)?))
        });
        let shown = match area { Some((w, h)) if w > 0 && h > 0 && w as u32 <= coded.0 && h as u32 <= coded.1 => (w as u32, h as u32), _ => coded };
        let usual = coded.0 as i32 * match layout { Layout::Nv12 => 1, Layout::P010 => 2, Layout::Bgrx => 4 };
        let stride = t.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(usual, |s| s as i32);
        Ok(Shape { layout, coded, shown, stride: if stride == 0 { usual } else { stride } })
    }
}

/// A decoded picture's memory: its bytes from the first byte in memory, the distance between rows, and whether the last row is first.
pub fn with_picture<R>(sample: &IMFSample, shape: &Shape, f: impl FnOnce(&[u8], usize, bool) -> R) -> Result<R> {
    use windows::core::Interface;
    let rows = shape.coded.1 as usize * if shape.layout == Layout::Bgrx { 2 } else { 3 } / 2;
    let bad = || windows::core::Error::from(MF_E_INVALID_STREAM_DATA);
    unsafe {
        let buffer = if sample.GetBufferCount()? == 1 { sample.GetBufferByIndex(0)? } else { sample.ConvertToContiguousBuffer()? };
        if let Ok(b) = buffer.cast::<IMF2DBuffer2>() {
            let (mut first, mut pitch, mut start, mut len) = (std::ptr::null_mut(), 0, std::ptr::null_mut(), 0);
            if b.Lock2DSize(MF2DBuffer_LockFlags_Read, &mut first, &mut pitch, &mut start, &mut len).is_ok() {
                let stride = pitch.unsigned_abs() as usize;
                // Top row first: rows run down from `first`; upside down: `first` is the top, the last in memory.
                let from = if pitch >= 0 { first } else { start };
                let room = (len as usize).saturating_sub(from.offset_from(start).max(0) as usize);
                let ok = !from.is_null() && stride > 0 && room >= stride * (rows - 1);
                let r = ok.then(|| f(std::slice::from_raw_parts(from, room.min(stride * rows)), stride, pitch < 0));
                b.Unlock2D()?;
                return r.ok_or_else(bad);
            }
        }
        let stride = shape.stride.unsigned_abs() as usize;
        mft::with_bytes(&buffer, |b| (stride > 0 && b.len() >= stride * (rows - 1)).then(|| f(&b[..b.len().min(stride * rows)], stride, shape.stride < 0)))?.ok_or_else(bad)
    }
}
