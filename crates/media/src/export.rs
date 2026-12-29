use std::path::Path;
use std::sync::Arc;
use crate::{EncoderConfig, Gpu, Picture};
use kairos_core::packet::Ticks;
use windows::Win32::Foundation::E_NOTIMPL;
use windows::core::Result;

#[derive(Clone, Debug)]
pub struct ExportConfig {
    pub video: EncoderConfig,
    /// The sound tracks' names; 48 kHz stereo each.
    pub audio: Vec<String>,
    pub audio_kbps: u32,
    pub title: String,
    pub game: String,
}
/// Pictures and sound into an MP4 file. Pushes wait for the encoder: nothing is skipped.
pub struct FileExport {}
impl FileExport {
    pub fn new(gpu: &Arc<Gpu>, path: &Path, config: &ExportConfig) -> Result<FileExport> { let _ = (gpu, path, config); Err(E_NOTIMPL.into()) }
    pub fn push_video(&mut self, picture: impl Into<Picture>, pts: Ticks) -> Result<()> { let _ = (picture.into(), pts); Err(E_NOTIMPL.into()) }
    /// The track's next samples (48 kHz stereo), from 0 without holes.
    pub fn push_audio(&mut self, track: usize, samples: &[f32]) -> Result<()> { let _ = (track, samples); Err(E_NOTIMPL.into()) }
    /// "NVIDIA NVENC".
    pub fn encoder(&self) -> String { String::new() }
    pub fn bytes(&self) -> u64 { 0 }
    /// Writes the end of the file. Dropping without it removes the unfinished file.
    pub fn finish(self) -> Result<()> { Err(E_NOTIMPL.into()) }
}
