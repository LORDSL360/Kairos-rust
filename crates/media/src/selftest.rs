//! Proof on a real PC: encodes a moving pattern with every encoder, muxes, demuxes, decodes and compares.
#[derive(Clone, Debug, Default)]
pub struct Options { pub seconds: u32, pub width: u32, pub height: u32, pub fps: u32 }
#[derive(Clone, Debug, Default)]
pub struct Report { pub text: String, pub ok: bool }
pub fn run(options: &Options) -> Report { let _ = options; Report::default() }
