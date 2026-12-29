//! A row's sound laid on the engine's clock: samples go where their time says, several captures add up, and a device's
//! own clock running off is taken up a sample at a time.

/// Stereo frames by their number on the clock (48,000 a second from the session's start).
pub struct Line { frames: Box<[[f32; 2]]>, read: i64, loud: i64 }
impl Line {
    /// Room for `frames` at least between the oldest unread one and the newest.
    pub fn new(frames: usize, start: i64) -> Line { Line { frames: vec![[0.0; 2]; frames.next_power_of_two()].into(), read: start, loud: i64::MIN } }
    fn at(&self, i: i64) -> usize { i as usize & (self.frames.len() - 1) }
    pub fn add(&mut self, at: i64, count: usize, sample: impl Fn(usize) -> [f32; 2]) {
        let from = (self.read - at).max(0) as usize;
        let to = count.min((self.read + self.frames.len() as i64 - at).max(0) as usize);
        for i in from..to {
            let s = sample(i);
            let k = self.at(at + i as i64);
            self.frames[k][0] += s[0];
            self.frames[k][1] += s[1];
        }
        if to > from { self.loud = self.loud.max(at + to as i64); }
    }
    /// The next `out.len() / 2` frames; false: nothing but silence, `out` left as it was.
    pub fn take(&mut self, out: &mut [f32]) -> bool {
        let n = (out.len() / 2) as i64;
        let any = self.loud > self.read;
        if any {
            for (i, o) in out.chunks_exact_mut(2).enumerate() {
                let k = self.at(self.read + i as i64);
                o.copy_from_slice(&std::mem::take(&mut self.frames[k]));
            }
        }
        self.read += n;
        any
    }
}

/// Where one capture's packets go.
#[derive(Default)]
pub struct Place { next: Option<i64>, off: f32 }
/// Farther off than this (50 ms) is a hole or a jump, not a clock running off.
const JUMP: i64 = 2400;
impl Place {
    /// `due`: the packet's place by its time stamp. Gives where it starts, how many frames to make of its `n`, and
    /// whether it goes on from the last one.
    pub fn put(&mut self, due: Option<i64>, n: usize) -> (i64, usize, bool) {
        let (at, joined) = match (self.next, due) {
            (Some(next), None) => (next, true),
            (Some(next), Some(due)) if (due - next).abs() <= JUMP => {
                self.off += ((due - next) as f32 - self.off) / 64.0;
                (next, true)
            }
            (_, due) => { self.off = 0.0; (due.unwrap_or(0), false) }
        };
        let n = if n < 2 { n } else if self.off > 24.0 { n + 1 } else if self.off < -24.0 { n - 1 } else { n };
        self.next = Some(at + n as i64);
        (at, n, joined)
    }
    pub fn started(&self) -> bool { self.next.is_some() }
}
/// Frame `i` of `out` made from `n` frames: the same ones, or stretched by one.
pub fn stretched(src: &[f32], n: usize, out: usize, i: usize) -> [f32; 2] {
    if n == out { return [src[2 * i], src[2 * i + 1]]; }
    let x = i as f32 * (n - 1) as f32 / (out - 1).max(1) as f32;
    let (k, f) = ((x as usize).min(n - 1), x.fract());
    let k1 = (k + 1).min(n - 1);
    [src[2 * k] * (1.0 - f) + src[2 * k1] * f, src[2 * k + 1] * (1.0 - f) + src[2 * k1 + 1] * f]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn captures_add_up_in_their_place() {
        let mut l = Line::new(64, 100);
        l.add(96, 8, |i| [i as f32, 0.0]); // four frames too late are dropped
        l.add(102, 2, |_| [1.0, 1.0]);
        let mut out = [9.0; 16];
        assert!(l.take(&mut out));
        assert_eq!(out[..10], [4.0, 0.0, 5.0, 0.0, 7.0, 1.0, 8.0, 1.0, 0.0, 0.0]);
        assert!(!l.take(&mut out));
        l.add(116, 200, |_| [1.0, 0.0]); // never past the room there is
        for _ in 0..8 { assert!(l.take(&mut out)); }
        assert!(!l.take(&mut out));
    }
    #[test]
    fn a_fast_clock_is_taken_up() {
        // A device 200 ppm slow: its 480 frames take a little longer than 10 ms.
        let (mut p, mut worst, mut clock) = (Place::default(), 0f64, 0f64);
        for i in 0..60_000 {
            let (at, n, _) = p.put(Some(clock.round() as i64), 480);
            if i > 10_000 { worst = worst.max((at as f64 - clock).abs()); }
            assert!((479..=481).contains(&n));
            clock += 480.096;
        }
        assert!(worst < 60.0, "{worst}");
    }
    #[test]
    fn a_hole_moves_on() {
        let mut p = Place::default();
        assert_eq!(p.put(Some(1000), 480), (1000, 480, false));
        assert_eq!(p.put(Some(1490), 480), (1480, 480, true));
        assert_eq!(p.put(Some(9000), 480), (9000, 480, false));
        assert_eq!(p.put(None, 480), (9480, 480, true));
    }
    #[test]
    fn stretching_keeps_the_ends() {
        let src: Vec<f32> = (0..20).map(|x| x as f32).collect();
        assert_eq!(stretched(&src, 10, 11, 0), [0.0, 1.0]);
        assert_eq!(stretched(&src, 10, 11, 10), [18.0, 19.0]);
        assert_eq!(stretched(&src, 10, 9, 8), [18.0, 19.0]);
    }
}
