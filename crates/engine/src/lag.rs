//! Whether recording keeps up. It only measures, for the warning: what the user chose is what is recorded.
use kairos_core::packet::{SECOND, Ticks};
use std::collections::VecDeque;

/// Pictures that came late or not at all out of those due, over the last twenty seconds.
#[derive(Default)]
pub struct Guard { looks: VecDeque<(Ticks, u64, u64)>, since: Option<Ticks> }
impl Guard {
    /// A tenth lost: the clip stutters.
    const MUCH: f64 = 0.10;
    const WINDOW: Ticks = 20 * SECOND;
    pub fn look(&mut self, t: Ticks, lost: u64, due: u64) {
        // Another pipeline counts from zero; after a long gap (sleep) the numbers say nothing.
        if self.looks.back().is_some_and(|l| due < l.2 || t - l.0 > 15 * SECOND) { self.reset(); }
        self.looks.push_back((t, lost, due));
        while self.looks.len() > 1 && t - self.looks[1].0 >= Self::WINDOW { self.looks.pop_front(); }
        let behind = self.share().is_some_and(|s| s > Self::MUCH);
        self.since = if behind { self.since.or(Some(t)) } else { None };
    }
    /// None: too little seen.
    pub fn share(&self) -> Option<f64> {
        let (a, b) = (self.looks.front()?, self.looks.back()?);
        (b.0 - a.0 >= Self::WINDOW && b.2 > a.2).then(|| (b.1 - a.1.min(b.1)) as f64 / (b.2 - a.2) as f64)
    }
    pub fn behind_for(&self, t: Ticks, span: Ticks) -> bool { self.since.is_some_and(|s| t - s >= span) }
    pub fn reset(&mut self) { *self = Guard::default(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn behind_after_twenty_seconds() {
        let mut g = Guard::default();
        for i in 0..5 { g.look(i * 5 * SECOND, i as u64 * 60, i as u64 * 300); }
        assert!(g.behind_for(20 * SECOND, 0));
        for i in 5..10 { g.look(i * 5 * SECOND, 300, i as u64 * 300); }
        assert!(!g.behind_for(45 * SECOND, 0));
        g.look(60 * SECOND, 0, 10);
        assert_eq!(g.share(), None);
    }
}
