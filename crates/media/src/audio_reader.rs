use std::path::Path;
use crate::mft::{self, Free};
use crate::resample::{Resampler, SampleFormat};
use crate::source::{self, Read};
use kairos_core::packet::{SECOND, Ticks};
use windows::Win32::Media::MediaFoundation::*;
use windows::core::Result;

/// A file's sound as 48 kHz stereo f32.
pub struct AudioReader {
    reader: Free<IMFSourceReader>,
    stream: u32,
    duration: Ticks,
    resampler: Resampler,
    /// The time the next sample given is to have (after opening and seeks).
    want: Option<Ticks>,
    /// Frames (at 48 kHz) to drop to get there.
    skip: usize,
    ended: bool,
}
/// Decoders need a run-up: the first frames after a jump are not whole.
const RUN_UP: Ticks = SECOND / 10;

impl AudioReader {
    /// `track`: the n-th sound track, from 0.
    pub fn open(path: &Path, track: usize) -> Result<AudioReader> {
        let r = source::open(path, &mft::attributes(1)?)?;
        let stream = streams(&r).nth(track).ok_or(MF_E_INVALIDSTREAMNUMBER)?;
        unsafe {
            r.SetStreamSelection(stream, true)?;
            let ask = |subtype| {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
                r.SetCurrentMediaType(stream, None, &t)
            };
            ask(&MFAudioFormat_Float).or_else(|_| ask(&MFAudioFormat_PCM))?;
        }
        Ok(AudioReader { resampler: resampler(&r, stream)?, duration: source::duration(&r), reader: Free(r), stream, want: Some(0), skip: 0, ended: false })
    }
    pub fn duration(&self) -> Ticks { self.duration }
    /// The next sample read is the one at `t`.
    pub fn seek(&mut self, t: Ticks) -> Result<()> {
        let t = t.max(0);
        source::go_to(&self.reader, t - RUN_UP)?;
        self.resampler.reset();
        (self.want, self.skip, self.ended) = (Some(t), 0, false);
        Ok(())
    }
    /// Adds the next piece to `out` (some 20 ms); false at the end.
    pub fn read(&mut self, out: &mut Vec<f32>) -> Result<bool> {
        let start = out.len();
        while out.len() == start {
            if self.ended { return Ok(false); }
            let mut changed = false;
            let read = source::read(&self.reader, self.stream, &mut changed)?;
            if changed { self.resampler.flush(out); self.resampler = resampler(&self.reader, self.stream)?; }
            match read {
                Read::Sample(sample, time) => {
                    if let Some(want) = self.want.take() {
                        let frames = ((time - want) as i128 * crate::RATE as i128 / SECOND as i128) as i64;
                        // A track that starts later is silent until then (no longer than the file).
                        if frames > 0 { out.resize(out.len() + (frames as usize).min(crate::RATE as usize * 3600) * 2, 0.0); } else { self.skip = -frames as usize; }
                    }
                    let from = out.len();
                    let buffer = unsafe { sample.ConvertToContiguousBuffer()? };
                    mft::with_bytes(&buffer, |b| self.resampler.push(b, out))?;
                    self.drop_skipped(from, out);
                }
                Read::Nothing => {}
                Read::End => { let from = out.len(); self.resampler.flush(out); self.drop_skipped(from, out); self.ended = true; }
            }
        }
        Ok(true)
    }
    fn drop_skipped(&mut self, from: usize, out: &mut Vec<f32>) {
        let n = self.skip.min((out.len() - from) / 2);
        out.drain(from..from + n * 2);
        self.skip -= n;
    }
}
fn resampler(r: &IMFSourceReader, stream: u32) -> Result<Resampler> {
    unsafe {
        let t = r.GetCurrentMediaType(stream)?;
        let bits = t.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE).unwrap_or(16);
        let format = match (t.GetGUID(&MF_MT_SUBTYPE)? == MFAudioFormat_Float, bits) {
            (true, 64) => SampleFormat::F64,
            (true, _) => SampleFormat::F32,
            (_, 8) => SampleFormat::U8,
            (_, 24) => SampleFormat::I24,
            (_, 32) => SampleFormat::I32,
            _ => SampleFormat::I16,
        };
        let (rate, channels) = (t.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?, t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?);
        if !(1000..=768_000).contains(&rate) || !(1..=64).contains(&channels) { return Err(MF_E_INVALIDMEDIATYPE.into()); }
        Ok(Resampler::new(format, rate, channels as u16))
    }
}
/// The stream numbers of a file's sound tracks.
fn streams(r: &IMFSourceReader) -> impl Iterator<Item = u32> + '_ {
    (0..64).map_while(move |i| match unsafe { r.GetNativeMediaType(i, 0) } {
        Ok(t) => Some((i, unsafe { t.GetGUID(&MF_MT_MAJOR_TYPE) }.is_ok_and(|m| m == MFMediaType_Audio))),
        Err(e) if e.code() == MF_E_INVALIDSTREAMNUMBER => None,
        Err(_) => Some((i, false)),
    }).filter(|s| s.1).map(|s| s.0)
}
pub fn track_count(path: &Path) -> usize {
    mft::attributes(1).and_then(|a| source::open(path, &a)).map_or(0, |r| streams(&r).count())
}
