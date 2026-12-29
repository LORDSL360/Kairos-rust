//! The look drawn on a still of the game, with the steps Kairos.fx takes (smooth edges left out: they show only close up).
//! Pictures are BGRA, top row first.
use super::look::Values;

const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
const BLUR: [f32; 5] = [0.2042, 0.1802, 0.1238, 0.0663, 0.0276];

struct Grid { px: Vec<f32>, w: usize, h: usize }
impl Grid {
    fn new(w: usize, h: usize) -> Grid { Grid { px: vec![0.0; w * h], w, h } }
    /// Read between cells (x, y in cells, the edges repeating), as a GPU's linear sampler does.
    fn at(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (x.clamp(0.0, (self.w - 1) as f32), y.clamp(0.0, (self.h - 1) as f32));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let row = |y: usize| { let (a, b) = (self.px[y * self.w + x0], self.px[y * self.w + x1]); a + (b - a) * fx };
        let top = row(y0);
        top + (row(y1) - top) * fy
    }
    /// At a place given as shares of the picture.
    fn share(&self, u: f32, v: f32) -> f32 { self.at(u * self.w as f32 - 0.5, v * self.h as f32 - 0.5) }
    /// `factor` times smaller, each cell the mean of its block.
    fn down(&self, factor: usize) -> Grid {
        let mut g = Grid::new((self.w / factor).max(1), (self.h / factor).max(1));
        for y in 0..g.h {
            for x in 0..g.w {
                let (ys, xs) = (y * factor..((y + 1) * factor).min(self.h), x * factor..((x + 1) * factor).min(self.w));
                let n = (ys.len() * xs.len()).max(1);
                g.px[y * g.w + x] = ys.map(|y| self.px[y * self.w..][xs.clone()].iter().sum::<f32>()).sum::<f32>() / n as f32;
            }
        }
        g
    }
    /// A Gaussian blur whose width is a share of the grid's height, so a smaller picture blurs alike.
    fn gauss(self, share: f32) -> Grid {
        let sigma = (share * self.h as f32).max(0.5);
        let reach = (sigma * 3.0).ceil() as isize;
        let mut weights: Vec<f32> = (-reach..=reach).map(|d| (-((d * d) as f32) / (2.0 * sigma * sigma)).exp()).collect();
        let total: f32 = weights.iter().sum();
        weights.iter_mut().for_each(|w| *w /= total);
        let near = |at: usize, d: usize, len: usize| (at as isize + d as isize - reach).clamp(0, len as isize - 1) as usize;
        let (w, h) = (self.w, self.h);
        let (mut across, mut down) = (Grid::new(w, h), Grid::new(w, h));
        for y in 0..h { for x in 0..w { across.px[y * w + x] = weights.iter().enumerate().map(|(d, k)| self.px[y * w + near(x, d, w)] * k).sum(); } }
        for y in 0..h {
            for (d, k) in weights.iter().enumerate() {
                let from = near(y, d, h) * w;
                for x in 0..w { down.px[y * w + x] += across.px[from + x] * k; }
            }
        }
        down
    }
    /// Kairos.fx's quarter-size blur: taps 4 pixels apart across, then a quarter-size texel apart down.
    fn wide(&self) -> Grid {
        let (qw, qh) = ((self.w / 4).max(1), (self.h / 4).max(1));
        let (mut across, mut down) = (Grid::new(qw, qh), Grid::new(qw, qh));
        let taps = |read: &dyn Fn(f32) -> f32| read(0.0) * BLUR[0] + (1..5).map(|t| (read(t as f32) + read(-(t as f32))) * BLUR[t]).sum::<f32>();
        for y in 0..qh {
            let fy = (y as f32 + 0.5) / qh as f32 * self.h as f32 - 0.5;
            for x in 0..qw {
                let fx = (x as f32 + 0.5) / qw as f32 * self.w as f32 - 0.5;
                across.px[y * qw + x] = taps(&|t| self.at(fx + 4.0 * t, fy));
            }
        }
        let step = 4.0 * qh as f32 / self.h as f32;
        for y in 0..qh { for x in 0..qw { down.px[y * qw + x] = taps(&|t| across.at(x as f32, y as f32 + step * t)); } }
        down
    }
}

fn sat(v: f32) -> f32 { v.clamp(0.0, 1.0) }
fn luma(c: [f32; 3]) -> f32 { c[0] * LUMA[0] + c[1] * LUMA[1] + c[2] * LUMA[2] }
fn smooth(from: f32, to: f32, v: f32) -> f32 { let t = sat((v - from) / (to - from)); t * t * (3.0 - 2.0 * t) }
fn byte(v: f32) -> u8 { (sat(v) * 255.0).round() as u8 }
/// A fixed pattern of 0..1 per pixel.
fn noise(x: usize, y: usize) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393).wrapping_add((y as u32).wrapping_mul(668_265_263));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xFFFF) as f32 / 65535.0
}

/// Contrast-adaptive sharpening of one channel at one pixel.
fn sharpen(g: &Grid, x: usize, y: usize, amount: f32) -> f32 {
    let (xs, ys) = ([x.saturating_sub(1), x, (x + 1).min(g.w - 1)], [y.saturating_sub(1), y, (y + 1).min(g.h - 1)]);
    let at = |i: usize, j: usize| g.px[ys[j] * g.w + xs[i]];
    let (b, d, e, f, h) = (at(1, 0), at(0, 1), at(1, 1), at(2, 1), at(1, 2));
    let corners = [at(0, 0), at(2, 0), at(0, 2), at(2, 2)];
    let low = d.min(e).min(f).min(b).min(h);
    let low = low + corners.iter().fold(low, |a, c| a.min(*c));
    let high = d.max(e).max(f).max(b).max(h);
    let high = high + corners.iter().fold(high, |a, c| a.max(*c));
    let room = sat(low.min(2.0 - high) / high.max(1e-5)).sqrt();
    let w = room * (-1.0 / (8.0 - 3.0 * amount));
    let sharp = sat((b * w + d * w + f * w + h * w + e) / (1.0 + 4.0 * w));
    e + (sharp - e) * sat(amount * 4.0)
}

/// Runs `row(y, its pixels)` over every row, on up to four threads for a big picture.
fn rows(out: &mut [u8], width: usize, row: impl Fn(usize, &mut [u8]) + Sync) {
    let height = out.len() / (width * 4);
    let threads = if width * height < 60_000 { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get()).min(4) };
    let part = height.div_ceil(threads).max(1);
    let work = |i: usize, block: &mut [u8]| for (y, r) in block.chunks_exact_mut(width * 4).enumerate() { row(i * part + y, r) };
    if threads == 1 { return work(0, out); }
    std::thread::scope(|s| for (i, block) in out.chunks_mut(part * width * 4).enumerate() { s.spawn(move || work(i, block)); });
}

/// The picture through the look. `bgra` holds width x height pixels; anything else comes back as it is.
pub fn apply(bgra: &[u8], width: usize, height: usize, values: Values) -> Vec<u8> {
    let mut out = bgra.to_vec();
    if width == 0 || height == 0 || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(bgra.len()) { return out; }
    let v = values.clamped();
    let f = |p: i32| p as f32 / 100.0;
    let (sharpness, clarity, contrast, vibrance, warmth, fade) = (f(v.sharpness), f(v.clarity), f(v.contrast), f(v.vibrance), f(v.warmth), f(v.fade));
    let (vignette, filmic, glow, dehaze, tone, grain) = (f(v.vignette), f(v.filmic), f(v.glow), f(v.dehaze), f(v.tone), f(v.grain));
    let power = 2f32.powf(-f(v.brightness) * 0.6);
    let plane = |c: usize| Grid { px: bgra.chunks_exact(4).map(|p| p[2 - c] as f32 / 255.0).collect(), w: width, h: height };
    let planes = [plane(0), plane(1), plane(2)];
    let light = Grid { px: (0..width * height).map(|i| luma([planes[0].px[i], planes[1].px[i], planes[2].px[i]])).collect(), w: width, h: height };
    let wide = (clarity > 0.0).then(|| light.wide());
    let haze = (dehaze > 0.0).then(|| light.down(8).gauss(0.06));
    // The bright parts only: a near halo on a quarter-size grid, a far one on a sixteenth.
    let halos = (glow > 0.0).then(|| [0, 1, 2].map(|c| {
        let bright = Grid { px: planes[c].px.iter().zip(&light.px).map(|(p, l)| p * smooth(0.55, 0.95, *l)).collect(), w: width, h: height };
        (bright.down(4).gauss(0.025), bright.down(16).gauss(0.08))
    }));
    rows(&mut out, width, |y, row| for (x, px) in row.chunks_exact_mut(4).enumerate() {
        let i = y * width + x;
        let (u, w) = ((x as f32 + 0.5) / width as f32, (y as f32 + 0.5) / height as f32);
        let mut c: [f32; 3] = std::array::from_fn(|k| if sharpness > 0.0 { sharpen(&planes[k], x, y, sharpness) } else { planes[k].px[i] });
        if let Some(wide) = &wide {
            let l = luma(c);
            let mut detail = l - wide.share(u, w);
            detail /= 1.0 + detail.abs() * 10.0;
            let lift = detail * clarity * 1.5 * (1.0 - (l * 2.0 - 1.0).powi(2));
            c = c.map(|v| v + lift);
        }
        if let Some(haze) = &haze {
            // The grey veil taken off, then the wide shapes given back their depth; neither goes below half of what was there.
            let around = haze.share(u, w);
            let veil = dehaze * 0.18 * around;
            c = c.map(|v| ((v - veil) / (1.0 - veil)).max(v * 0.5));
            let depth = (luma(c) - around) * dehaze * 0.5;
            c = c.map(|v| (v + depth).max(v * 0.5));
        }
        let l = sat(luma(c));
        let curve = (l * l * (3.0 - 2.0 * l) - l) * contrast;
        c = c.map(|v| v + curve);
        if filmic > 0.0 {
            // A film's curve on the brightness, the colour carried along and drawn towards grey only where it would clip.
            let before = sat(luma(c));
            let a = 1.0 + 0.5 * filmic;
            let (low, high) = (before.powf(a), (1.0 - before).powf(a));
            let after = (low / (low + high + 1e-6)).max(before * 0.5);
            let ratio = after / before.max(1e-4);
            c = c.map(|v| v * ratio);
            let top = c[0].max(c[1]).max(c[2]);
            if top > 1.0 {
                let fit = (1.0 - after) / (top - after).max(1e-4);
                c = c.map(|v| after + (v - after) * fit);
            }
        }
        c = c.map(|v| if power == 1.0 { sat(v) } else { sat(v).powf(power) });
        let l = luma(c);
        let more = 1.0 + vibrance * (1.0 - (c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])));
        c = c.map(|v| sat(l + (v - l) * more));
        c = [c[0] * (1.0 + 0.12 * warmth), c[1] * (1.0 + 0.02 * warmth), c[2] * (1.0 - 0.12 * warmth)];
        if tone != 0.0 {
            // Warm light and cool shade (or the other way round), fading out at black and white.
            let t = sat(luma(c));
            let split = tone * 0.07 * (t * t - (1.0 - t) * (1.0 - t)) * (8.0 * t * (1.0 - t)).min(1.0);
            c[0] += split;
            c[2] -= split;
        }
        if let Some(halos) = &halos {
            c = std::array::from_fn(|k| {
                let halo = ((0.6 * halos[k].0.share(u, w) + 0.4 * halos[k].1.share(u, w)) * glow * 1.2).min(0.72);
                1.0 - (1.0 - sat(c[k])) * (1.0 - halo)
            });
        }
        let far = ((u - 0.5).powi(2) + (w - 0.5).powi(2)).sqrt() * std::f32::consts::SQRT_2;
        let dark = 1.0 - vignette * 0.55 * smooth(0.35, 1.0, far);
        c = c.map(|v| (sat(v) * (1.0 - 0.12 * fade) + 0.10 * fade) * dark);
        if grain > 0.0 {
            let t = sat(luma(c));
            let speck = (noise(x, y) - 0.5) * grain * 0.07 * (0.4 + 0.6 * (1.0 - (2.0 * t - 1.0).abs()));
            c = c.map(|v| v + speck);
        }
        (px[0], px[1], px[2]) = (byte(c[2]), byte(c[1]), byte(c[0]));
    });
    out
}

/// A made-up outdoor scene (sky, sun, hills, a meadow, a house, a dim corner) for a game there is no picture of.
pub fn sample(width: usize, height: usize) -> Vec<u8> {
    let mut out = vec![255u8; width * height * 4];
    if out.is_empty() { return out; }
    rows(&mut out, width, |y, row| for (x, px) in row.chunks_exact_mut(4).enumerate() {
        let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
        let hills = 0.55 + 0.06 * (u * 9.0).sin() + 0.03 * (u * 23.0 + 1.0).sin();
        let meadow = 0.68 + 0.04 * (u * 5.0 + 2.0).sin();
        let mut c = if v < hills {
            let t = v / hills;
            let sun = ((u - 0.78).powi(2) * 3.2 + (v - 0.22).powi(2)).sqrt();
            let glow = (1.0 - sun * 6.0).max(0.0);
            if sun < 0.05 { [0.97, 0.93, 0.80] } else { [0.30 + 0.38 * t + glow * 0.25, 0.42 + 0.28 * t + glow * 0.18, 0.62 + 0.04 * t + glow * 0.05] }
        } else if v < meadow {
            [0.36, 0.44, 0.50]
        } else {
            let (blade, t) = (noise(x, y / 3) * 0.16, (v - meadow) / (1.0 - meadow));
            [0.30 - 0.10 * t + blade * 0.4, 0.46 - 0.12 * t + blade, 0.20 - 0.06 * t + blade * 0.3]
        };
        if u > 0.16 && u < 0.36 && v > 0.52 && v < 0.80 {
            let window = ((u - 0.16) * 60.0) as i32 % 3 == 1 && ((v - 0.52) * 40.0) as i32 % 3 == 1;
            c = if v < 0.60 { [0.40, 0.38, 0.38] } else if window { [0.86, 0.80, 0.55] } else { [0.58, 0.27, 0.22] };
        }
        let corner = (1.0 - (u * u + (1.0 - v).powi(2)).sqrt() * 2.2).max(0.0);
        (px[0], px[1], px[2]) = (byte(c[2] * (1.0 - corner * 0.6)), byte(c[1] * (1.0 - corner * 0.7)), byte(c[0] * (1.0 - corner * 0.7)));
    });
    out
}

#[cfg(test)]
mod tests {
    use super::super::look::Look;
    use super::*;
    use std::collections::HashSet;

    fn picture(w: usize, h: usize, at: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
        (0..w * h).flat_map(|i| { let [r, g, b] = at(i % w, i / w); [b, g, r, 255] }).collect()
    }
    fn mean(p: &[u8], w: usize, x: std::ops::Range<usize>, y: std::ops::Range<usize>) -> [f64; 3] {
        let n = (x.len() * y.len()) as f64;
        [2, 1, 0].map(|c| y.clone().flat_map(|y| x.clone().map(move |x| (y * w + x) * 4 + c)).map(|i| p[i] as f64).sum::<f64>() / n)
    }
    fn stripes(w: usize, h: usize) -> Vec<u8> {
        picture(w, h, |x, y| if x == w / 2 { [230; 3] } else if y < h / 3 { [128; 3] } else if y < 2 * h / 3 { [150, 90, 80] } else { [30, 40, 70] })
    }
    fn of(l: Look) -> Values { Values::of(l, 50, false) }

    #[test]
    fn the_preview_draws_each_look_as_the_effect_does() {
        let (w, h) = (64, 48);
        let p = stripes(w, h);
        assert_eq!(apply(&p, w, h, Values::default()), p, "all 0: the picture as it was");
        let through = |v: Values, x: std::ops::Range<usize>, y: std::ops::Range<usize>| mean(&apply(&p, w, h, v), w, x, y);
        let (red, vivid) = (mean(&p, w, 4..20, 20..28), through(of(Look::Vivid), 4..20, 20..28));
        assert!(vivid[0] - vivid[2] > red[0] - red[2] + 5.0, "{red:?} {vivid:?}");
        let (warm, cool) = (through(of(Look::Warm), 4..20, 4..12), through(of(Look::Cool), 4..20, 4..12));
        assert!(warm[0] > warm[2] + 10.0 && cool[2] > cool[0] + 10.0, "{warm:?} {cool:?}");
        assert!(through(of(Look::Bright), 4..20, 38..46)[2] > mean(&p, w, 4..20, 38..46)[2] + 5.0);
        let dark = Values { vignette: 100, ..Default::default() };
        assert!(through(dark, 0..3, 0..3)[0] < mean(&p, w, 0..3, 0..3)[0] - 20.0 && (through(dark, 26..30, 20..24)[0] - mean(&p, w, 26..30, 20..24)[0]).abs() < 1.0);
        let beside = (10 * w + w / 2 - 1) * 4;
        assert!(apply(&p, w, h, Values::of(Look::Sharp, 100, false))[beside] < p[beside], "sharpening darkens beside the bright line");
        assert!(sample(320, 180).iter().skip(2).step_by(4).collect::<HashSet<_>>().len() > 40);
        assert_eq!(apply(&[1, 2, 3], 5, 5, of(Look::Vivid)), [1, 2, 3], "not a whole picture: untouched");
    }
    #[test]
    fn each_step_does_its_own_thing() {
        let (w, h) = (128, 96);
        let flat = |v: u8| picture(w, h, |_, _| [v; 3]);
        let none = Values::default();
        assert!(apply(&flat(13), w, h, Values { filmic: 100, ..none })[1] <= 12);
        assert!(apply(&flat(242), w, h, Values { filmic: 100, ..none })[1] >= 240);
        let block = picture(w, h, |x, y| [if (56..72).contains(&x) && (40..56).contains(&y) { 255 } else { 0 }; 3]);
        let glowing = apply(&block, w, h, Values { glow: 100, ..none });
        assert!(glowing[(48 * w + 74) * 4 + 1] > 0 && glowing[1] == 0);
        let lines = picture(w, h, |_, y| [if y / 4 % 2 == 0 { 115 } else { 140 }; 3]);
        let spread = |p: &[u8]| mean(p, w, 40..80, 52..53)[1] - mean(p, w, 40..80, 50..51)[1];
        let hazy = apply(&lines, w, h, Values { dehaze: 100, ..none });
        assert!(spread(&hazy) > spread(&lines) + 3.0);
        let ramp = apply(&picture(w, h, |x, _| [(x * 2) as u8; 3]), w, h, Values { tone: 100, ..none });
        let (light, dark) = (mean(&ramp, w, 110..120, 40..50), mean(&ramp, w, 8..18, 40..50));
        assert!(light[0] > light[2] + 3.0 && dark[0] < dark[2] - 3.0, "{light:?} {dark:?}");
        for tone in [100, -100] {
            assert_eq!(&apply(&flat(0), w, h, Values { tone, ..none })[..3], [0; 3]);
            assert_eq!(&apply(&flat(255), w, h, Values { tone, ..none })[..3], [255; 3]);
        }
        let grain = apply(&flat(128), w, h, Values { grain: 100, ..none });
        assert!((mean(&grain, w, 0..w, 0..h)[1] - 128.0).abs() <= 1.0 && grain.iter().skip(1).step_by(4).collect::<HashSet<_>>().len() > 5);
        for haze in [50, 100] {
            let spot = picture(w, h, |x, y| [if (60..68).contains(&x) && (44..52).contains(&y) { 25 } else { 153 }; 3]);
            assert!(apply(&spot, w, h, Values { dehaze: haze, ..none })[(48 * w + 64) * 4 + 1] >= 6, "a shadow in a bright place is not black");
        }
    }
    /// A wide grey ramp, one level per two columns, through a look with its vignette off: the middle row's levels.
    fn ramp(from: usize, v: Values) -> Vec<u8> {
        let (w, h) = (104, 32);
        let shown = apply(&picture(w, h, |x, _| [(from + x / 2) as u8; 3]), w, h, Values { vignette: 0, ..v });
        (0..w / 2).map(|x| shown[(h / 2 * w + x * 2) * 4 + 1]).collect()
    }
    #[test]
    fn neither_end_of_the_brightness_goes_flat() {
        let shades = |l: &[u8]| l.iter().collect::<HashSet<_>>().len();
        for look in [Look::Epic, Look::Dreamy, Look::Blockbuster] { assert!(shades(&ramp(200, Values::of(look, 100, false))[32..]) >= 3, "{look:?}"); }
        for v in [Values { filmic: 100, ..Default::default() }, Values::of(Look::Deep, 100, false), Values::of(Look::Night, 100, false), Values::of(Look::Gloomy, 100, false)] {
            let l = ramp(8, v);
            assert!(l[0] >= 1 && shades(&l[..12]) >= 3 && shades(&l) >= 12, "{l:?}");
        }
    }
    #[test]
    fn every_look_draws_on_a_tiny_picture() {
        for look in Look::ALL { for (w, h) in [(112, 64), (1, 1), (3, 500)] { assert_eq!(apply(&sample(w, h), w, h, Values::of(*look, 100, false)).len(), w * h * 4); } }
    }
}
