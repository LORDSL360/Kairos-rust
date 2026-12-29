//! The user's recorded phrases: their samples, how they are compared with what is said, and their files.
use crate::models::{Embedder, RATE, Seq};
use kairos_core::settings::{Voice, VoiceSensitivity};
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// What a phrase does when it is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action { Clip, Shot }
impl Action {
    pub fn other(self) -> Action { if self == Action::Clip { Action::Shot } else { Action::Clip } }
}

pub const SAMPLES: usize = 3;
const MIN_SECONDS: f64 = 0.4;
const MAX_SECONDS: f64 = 2.5;
/// Samples further apart than this are never a phrase: ordinary words come as close to it as the user does.
pub const MAX_SPREAD: f64 = 0.066;
/// Samples further apart than this are asked again up to `LOOSE_RETRIES` times, then kept with a warning.
pub const TIGHT_SPREAD: f64 = 0.055;
pub const LOOSE_RETRIES: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict { Keep, SayAgain, KeepLoose }
pub fn verdict(spread: f64, retries: u32) -> Verdict {
    if spread > MAX_SPREAD { Verdict::SayAgain }
    else if spread <= TIGHT_SPREAD { Verdict::Keep }
    else if retries < LOOSE_RETRIES { Verdict::SayAgain }
    else { Verdict::KeepLoose }
}

fn easy(spread: f64) -> f64 { Voice { sensitivity: VoiceSensitivity::Easy, ..Default::default() }.threshold(spread) }

/// The cheapest way to lay the whole of `template` along any stretch of `query` (dynamic time warping, up to twice as fast or slow),
/// for each of its steps. The stretch starts within the query's first `max_start` steps.
pub fn cost(template: &Seq, query: &Seq, max_start: usize) -> f64 {
    let (n, m) = (template.len(), query.len());
    if n == 0 || m == 0 || m < n / 2 { return f64::INFINITY; }
    let far = |i: usize, j: usize| 1.0 - crate::math::dot(template.at(i), query.at(j)) as f64;
    let mut before = vec![f64::INFINITY; m];
    let mut last: Vec<f64> = (0..m).map(|j| if j < max_start { far(0, j) } else { f64::INFINITY }).collect();
    let mut now = vec![f64::INFINITY; m];
    for i in 1..n {
        for j in 0..m {
            let mut best = f64::INFINITY;
            if j >= 1 { best = best.min(last[j - 1]).min(before[j - 1]); }
            if j >= 2 { best = best.min(last[j - 2]); }
            now[j] = if best.is_finite() { best + far(i, j) } else { best };
        }
        std::mem::swap(&mut before, &mut last);
        std::mem::swap(&mut last, &mut now);
    }
    last.into_iter().fold(f64::INFINITY, f64::min) / n as f64
}
/// The mean cost of the two templates that fit best.
pub fn score<'a>(templates: impl Iterator<Item = &'a Seq>, query: &Seq, max_start: usize) -> f64 {
    let (mut first, mut second) = (f64::INFINITY, f64::INFINITY);
    for t in templates {
        let c = cost(t, query, max_start);
        if c < first { second = first; first = c; } else if c < second { second = c; }
    }
    if second.is_finite() { (first + second) / 2.0 } else { first }
}
/// 0..1 to show: full at 0.6 of the threshold, 0.6 at it, nothing at 1.6 of it.
pub fn strength(score: f64, threshold: f64) -> f64 { ((1.6 * threshold - score) / threshold).clamp(0.0, 1.0) }

/// A sample taken for a phrase, and what it is compared by.
pub struct Sample { pub sound: Vec<f32>, seq: Seq }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem { Short, Long, Different }

/// Whether what was said can join the samples before it: the right length, and like one of them.
pub fn check(e: &mut Embedder, said: &[f32], before: &[Sample]) -> std::result::Result<Sample, Problem> {
    let sound = trim(said);
    let seconds = sound.len() as f64 / RATE as f64;
    let power = sound.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / sound.len().max(1) as f64;
    if seconds < MIN_SECONDS || power.sqrt() < 0.003 { return Err(Problem::Short); }
    if seconds > MAX_SECONDS { return Err(Problem::Long); }
    let seq = Seq::new(e.embed(sound));
    if !before.is_empty() && before.iter().map(|b| cost(&b.seq, &seq, usize::MAX)).fold(f64::INFINITY, f64::min) > 1.6 * easy(0.0) { return Err(Problem::Different); }
    Ok(Sample { sound: sound.to_vec(), seq })
}

/// A phrase: its three samples and a slower and a faster copy of each.
pub struct Phrase {
    templates: Vec<Seq>,
    /// How far each sample is from the others (the worst one): the user's own variation.
    pub spread: f64,
    /// The sample that sets it: the one to say again.
    pub worst: usize,
    /// The longest sample's seconds.
    pub seconds: f64,
}
impl Phrase {
    pub fn build(e: &mut Embedder, samples: &[Sample]) -> Phrase {
        let mut templates = Vec::with_capacity(samples.len() * 3);
        for s in samples {
            templates.push(s.seq.clone());
            for rate in [0.9, 1.1] { templates.push(Seq::new(e.embed(&stretch(&s.sound, rate)))); }
        }
        let (mut spread, mut worst) = (0.0, 0);
        if samples.len() > 1 {
            for (i, s) in samples.iter().enumerate() {
                let far = score(templates.iter().enumerate().filter(|(t, _)| t / 3 != i).map(|(_, t)| t), &s.seq, usize::MAX);
                if far > spread { (spread, worst) = (far, i); }
            }
        }
        Phrase { templates, spread, worst, seconds: samples.iter().map(|s| s.sound.len()).max().unwrap_or(0) as f64 / RATE as f64 }
    }
    /// How far what was heard (over `seconds`) is from the phrase, said within its first `start` seconds.
    pub fn score(&self, heard: &Seq, seconds: f64, start: f64) -> f64 {
        let first = (heard.len() as f64 * start / seconds.max(1e-3)).ceil().max(1.0);
        score(self.templates.iter(), heard, if first.is_finite() { first as usize } else { usize::MAX })
    }
    /// A sample of the other phrase this near could not be told apart from this one.
    pub fn too_close(&self, s: &Sample) -> bool { score(self.templates.iter(), &s.seq, usize::MAX) < easy(self.spread) }
}

/// The sound without the quiet around it (30 dB under its loudest 128 ms).
pub fn trim(x: &[f32]) -> &[f32] {
    const FRAME: usize = 2048;
    const STEP: usize = 512;
    let level: Vec<f64> = (0..x.len() / STEP + 1).map(|f| {
        let part = &x[(f * STEP).saturating_sub(FRAME / 2).min(x.len())..(f * STEP + FRAME / 2).min(x.len())];
        10.0 * (part.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / FRAME as f64 + 1e-12).log10()
    }).collect();
    let floor = level.iter().copied().fold(f64::NEG_INFINITY, f64::max) - 30.0;
    let (Some(first), Some(last)) = (level.iter().position(|l| *l > floor), level.iter().rposition(|l| *l > floor)) else { return x };
    let (from, to) = (first * STEP, ((last + 1) * STEP).min(x.len()));
    if to > from + RATE / 10 { &x[from..to] } else { x }
}

/// The sound `rate` times as fast at the same pitch (waveform-similarity overlap-add).
pub fn stretch(x: &[f32], rate: f64) -> Vec<f32> {
    const FRAME: usize = 512;
    const HOP: usize = 256;
    const REACH: usize = 128;
    let length = (x.len() as f64 / rate) as usize;
    let mut src = x.to_vec();
    src.resize(x.len() + FRAME + 2 * REACH + HOP, 0.0);
    let window: Vec<f32> = (0..FRAME).map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (FRAME - 1) as f64).cos()) as f32).collect();
    let (mut sum, mut weight) = (vec![0f32; length + FRAME], vec![0f32; length + FRAME]);
    let mut before = 0;
    for k in 0..length.div_ceil(HOP) {
        let mut at = 0;
        if k > 0 {
            // The place near the nominal one that best goes on from the last piece.
            let nominal = (k as f64 * HOP as f64 * rate).round() as usize;
            let next = &src[before + HOP..][..FRAME];
            let mut best = f32::NEG_INFINITY;
            for p in nominal.saturating_sub(REACH)..=(nominal + REACH).min(src.len() - FRAME) {
                let c = crate::math::dot(&src[p..p + FRAME], next);
                if c > best { (best, at) = (c, p); }
            }
        }
        for i in 0..FRAME { sum[k * HOP + i] += src[at + i] * window[i]; weight[k * HOP + i] += window[i]; }
        before = at.min(src.len() - FRAME - HOP);
    }
    sum.iter().zip(&weight).take(length).map(|(s, w)| s / w.max(1e-3)).collect()
}

// ---- files: phrase1..3.wav and shot1..3.wav, 16 kHz mono 16 bit

pub(crate) fn file(dir: &Path, a: Action, i: usize) -> PathBuf { dir.join(format!("{}{}.wav", if a == Action::Shot { "shot" } else { "phrase" }, i + 1)) }
pub fn saved(dir: &Path, a: Action) -> bool { (0..SAMPLES).all(|i| file(dir, a, i).is_file()) }
pub fn save(dir: &Path, a: Action, samples: &[Sample]) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    for (i, s) in samples.iter().enumerate() { write_wav(&file(dir, a, i), &s.sound)?; }
    Ok(())
}
pub fn delete(dir: &Path, a: Action) {
    for i in 0..SAMPLES { let _ = std::fs::remove_file(file(dir, a, i)); }
}
/// The saved phrase; an `InvalidData` error: a recording that will never load.
pub fn load(dir: &Path, a: Action, e: &mut Embedder) -> Result<Phrase> {
    let mut samples = vec![];
    for i in 0..SAMPLES {
        let sound = trim(&read_wav(&file(dir, a, i))?).to_vec();
        samples.push(Sample { seq: Seq::new(e.embed(&sound)), sound });
    }
    Ok(Phrase::build(e, &samples))
}

pub fn write_wav(path: &Path, x: &[f32]) -> Result<()> {
    let size = x.len() as u32 * 2;
    let mut b = Vec::with_capacity(44 + x.len() * 2);
    b.extend(b"RIFF"); b.extend((36 + size).to_le_bytes()); b.extend(b"WAVEfmt "); b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes()); b.extend(1u16.to_le_bytes()); b.extend((RATE as u32).to_le_bytes()); b.extend((RATE as u32 * 2).to_le_bytes());
    b.extend(2u16.to_le_bytes()); b.extend(16u16.to_le_bytes()); b.extend(b"data"); b.extend(size.to_le_bytes());
    for v in x { b.extend(((v * 32767.0).round() as i16).to_le_bytes()); }
    // Beside it, then in its place: never half a recording.
    let part = path.with_extension("wav.part");
    std::fs::write(&part, b)?;
    std::fs::rename(&part, path)
}
pub fn read_wav(path: &Path) -> Result<Vec<f32>> {
    let bad = || Error::new(ErrorKind::InvalidData, "a damaged recording");
    // A sample is a few seconds; anything far bigger is not ours.
    if std::fs::metadata(path)?.len() > 8 << 20 { return Err(bad()); }
    let b = std::fs::read(path)?;
    if b.len() < 12 || &b[..4] != b"RIFF" || &b[8..12] != b"WAVE" { return Err(bad()); }
    let (mut at, mut channels) = (12, 0);
    while let Some(head) = b.get(at..at + 8) {
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let body = at.checked_add(8 + size).and_then(|to| b.get(at + 8..to)).ok_or_else(bad)?;
        let word = |i: usize| body.get(i..i + 2).map(|w| u16::from_le_bytes([w[0], w[1]]) as usize);
        match &head[..4] {
            b"fmt " => {
                let rate = body.get(4..8).map(|r| u32::from_le_bytes([r[0], r[1], r[2], r[3]]) as usize);
                channels = word(2).filter(|c| (1..=8).contains(c)).ok_or_else(bad)?;
                if word(0) != Some(1) || word(14) != Some(16) || rate != Some(RATE) { return Err(bad()); }
            }
            b"data" if channels > 0 => {
                return Ok(body.chunks_exact(2 * channels).map(|f| f.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]) as f32).sum::<f32>() / (32768.0 * channels as f32)).collect());
            }
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    Err(bad())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{fixture, models, temp};
    const ANY: usize = usize::MAX;

    fn normal() -> f64 { Voice::default().threshold(0.0) }
    fn random(n: usize, seed: u32) -> Vec<f32> {
        let mut s = (seed as u64) << 40;
        (0..n * 96).map(|_| {
            s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let z = (s ^ (s >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            ((z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB) >> 40) as f32 / (1u32 << 23) as f32 - 1.0
        }).collect()
    }
    fn seq(parts: &[Vec<f32>]) -> Seq { Seq::new(parts.concat()) }
    fn sample(e: &mut Embedder, name: &str) -> Sample { check(e, &fixture(name), &[]).unwrap() }
    fn enroll(e: &mut Embedder, who: &str) -> Phrase {
        let s: Vec<Sample> = (1..=3).map(|r| sample(e, &format!("pos_{who}_r{r}"))).collect();
        Phrase::build(e, &s)
    }
    fn far(p: &Phrase, e: &mut Embedder, x: &[f32]) -> f64 { score(p.templates.iter(), &Seq::new(e.embed(x)), ANY) }

    #[test]
    fn the_matcher_finds_a_phrase_faster_slower_and_where_it_may_start() {
        let p = random(16, 1);
        let phrase = seq(&[p.clone()]);
        assert!(cost(&phrase, &seq(&[random(10, 2), p.clone(), random(10, 3)]), ANY).abs() < 1e-5);
        assert!(cost(&phrase, &seq(&[random(35, 4)]), ANY) > 0.4);
        assert!(cost(&phrase, &seq(&[random(7, 9)]), ANY).is_infinite());
        let later = seq(&[random(40, 3), p.clone()]);
        assert!(cost(&phrase, &seq(&[p.clone(), random(20, 2)]), 5).abs() < 1e-5);
        assert!(cost(&phrase, &later, 5) > 0.3 && cost(&phrase, &later, ANY).abs() < 1e-5);
        let steps: Vec<Vec<f32>> = p.chunks(96).map(<[f32]>::to_vec).collect();
        let slower: Vec<Vec<f32>> = steps.iter().enumerate().flat_map(|(i, s)| vec![s.clone(); 2 - i % 2]).collect();
        let faster: Vec<Vec<f32>> = steps.iter().enumerate().filter(|(i, _)| i % 3 != 2).map(|(_, s)| s.clone()).collect();
        assert!(cost(&phrase, &seq(&slower), ANY) < 0.01 && cost(&phrase, &seq(&faster), ANY) < 0.01);
        let (a, b) = (seq(&[random(12, 6)]), seq(&[random(12, 7)]));
        assert!(score([&a, &a, &b].into_iter(), &a, ANY).abs() < 1e-5);
        assert!((score([&a, &b].into_iter(), &a, ANY) - cost(&b, &a, ANY) / 2.0).abs() < 1e-5);
        assert!((strength(0.03, 0.06) - 1.0).abs() < 1e-9 && (strength(0.06, 0.06) - 0.6).abs() < 1e-9 && strength(0.2, 0.06) == 0.0);
    }

    #[test]
    fn stretching_changes_the_length_not_the_pitch() {
        let x: Vec<f32> = (0..16000).map(|i| 0.5 * (std::f32::consts::TAU * 220.0 * i as f32 / 16000.0).sin()).collect();
        for rate in [0.9, 1.1] {
            let y = stretch(&x, rate);
            assert!((y.len() as f64 - 16000.0 / rate).abs() < 2.0);
            let mid = &y[800..y.len() - 800];
            let crossings = mid.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
            assert!((crossings as f64 / 2.0 / (mid.len() as f64 / 16000.0) - 220.0).abs() < 6.0);
        }
        assert!(stretch(&[], 0.9).is_empty() && trim(&[]).is_empty());
    }

    #[test]
    fn a_phrase_is_known_and_talk_is_not() {
        let e = &mut Embedder::load(&models()).unwrap();
        let en = enroll(e, "en_v1");
        assert!(en.spread > 0.0 && en.spread < 0.04, "{}", en.spread);
        for name in ["pos_en_v1_r0", "pos_en_v1_r4"] { let s = far(&en, e, &fixture(name)); eprintln!("{name} {s:.4}"); assert!(s < normal(), "{name}: {s}"); }
        let gap = vec![0f32; 2400];
        let chat = fixture("chat_v1_1");
        let inside = [&chat[chat.len() - 16000..], &gap, trim(&fixture("pos_en_v1_r0")), &gap, &fixture("chat_v1_2")[..16000]].concat();
        assert!(far(&en, e, &inside) < normal());
        for name in ["near_v1_1", "near_v1_2", "near_v1_3", "near_v1_4", "near_v1_5", "near_v1_12", "chat_v1_1", "chat_v1_2", "chat_v2_3"] {
            let s = far(&en, e, &fixture(name));
            eprintln!("{name} {s:.4}");
            assert!(s > normal(), "{name}: {s}");
        }
        let ar = enroll(e, "ar_v2");
        for name in ["pos_ar_v2_r0", "pos_ar_v2_r4"] { let s = far(&ar, e, &fixture(name)); assert!(s < normal(), "{name}: {s}"); }
        let mixed = [sample(e, "pos_en_v1_r1"), sample(e, "pos_en_v1_r2"), sample(e, "pos_ar_v2_r1")];
        let mixed = Phrase::build(e, &mixed);
        assert!(mixed.spread > MAX_SPREAD && mixed.worst == 2);
    }

    #[test]
    fn samples_are_checked() {
        let e = &mut Embedder::load(&models()).unwrap();
        assert_eq!(check(e, &[0.0; 3000], &[]).err(), Some(Problem::Short));
        assert_eq!(check(e, &[], &[]).err(), Some(Problem::Short));
        assert_eq!(check(e, &[fixture("chat_v1_1"), fixture("chat_v1_2")].concat(), &[]).err(), Some(Problem::Long));
        let first = [sample(e, "pos_en_v1_r1")];
        assert!(check(e, &fixture("pos_en_v1_r2"), &first).is_ok());
        assert_eq!(check(e, &fixture("near_v1_4"), &first).err(), Some(Problem::Different));
    }

    #[test]
    fn loose_samples_are_asked_again_twice_then_kept_with_a_warning() {
        assert_eq!(verdict(0.045, 0), Verdict::Keep);
        assert_eq!([verdict(0.065, 0), verdict(0.065, 1), verdict(0.074, 5)], [Verdict::SayAgain; 3]);
        assert_eq!(verdict(0.065, 2), Verdict::KeepLoose);
    }

    #[test]
    fn samples_are_saved_apart_and_a_damaged_one_is_refused() {
        let e = &mut Embedder::load(&models()).unwrap();
        let dir = temp("samples");
        let s: Vec<Sample> = (1..=3).map(|r| sample(e, &format!("pos_en_v1_r{r}"))).collect();
        save(&dir, Action::Shot, &s).unwrap();
        assert!(saved(&dir, Action::Shot) && !saved(&dir, Action::Clip));
        let again = load(&dir, Action::Shot, e).unwrap();
        assert!((again.spread - Phrase::build(e, &s).spread).abs() < 2e-3);
        let path = file(&dir, Action::Shot, 0);
        let good = std::fs::read(&path).unwrap();
        for (at, v) in [(40usize, 0x7FFF_FFF0u32), (16, 0xFFFF_FFF8), (22, 0)] {
            let mut b = good.clone();
            b[at..at + if at == 22 { 2 } else { 4 }].copy_from_slice(&v.to_le_bytes()[..if at == 22 { 2 } else { 4 }]);
            std::fs::write(&path, b).unwrap();
            assert_eq!(read_wav(&path).unwrap_err().kind(), ErrorKind::InvalidData);
        }
        delete(&dir, Action::Shot);
        assert!(!saved(&dir, Action::Shot));
        let _ = std::fs::remove_dir_all(dir);
    }
}
