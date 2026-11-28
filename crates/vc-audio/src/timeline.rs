//! Maps sample (or frame) positions of a stream to instants on the audio clock.
//!
//! Each callback reports when its first sample was captured (input) or will be played (output). The
//! capture and playback instants share one clock (spike S1 measured speakers → mic at a stable 4.4 ms
//! with them), so a time from the output timeline minus a time from the input timeline is a real delay.

use std::collections::VecDeque;

/// Points kept: about 20 s of 256-frame callbacks at 48 kHz.
const KEEP: usize = 4096;

/// (position, nanoseconds) pairs, one per callback, oldest first.
#[derive(Clone, Debug)]
pub struct Timeline {
    points: VecDeque<(u64, u128)>,
    sample_rate: u32,
}

impl Timeline {
    pub fn new(sample_rate: u32) -> Self {
        Self { points: VecDeque::with_capacity(KEEP), sample_rate }
    }

    /// Adds the instant of the first sample of one callback. Positions must increase.
    pub fn push(&mut self, position: u64, ns: u128) {
        if self.points.back().is_some_and(|&(p, _)| position <= p) {
            return;
        }
        if self.points.len() == KEEP {
            self.points.pop_front();
        }
        self.points.push_back((position, ns));
    }

    /// Instant of `position` in nanoseconds: from the nearest callback at or before it, counting
    /// samples at the nominal rate. Positions after the newest callback are extrapolated; positions
    /// older than the kept history give `None`.
    pub fn ns_at(&self, position: u64) -> Option<u128> {
        let i = self.points.partition_point(|&(p, _)| p <= position);
        let &(p, ns) = self.points.get(i.checked_sub(1)?)?;
        Some(ns + u128::from(position - p) * 1_000_000_000 / u128::from(self.sample_rate))
    }

    /// The position playing or captured at `ns` (inverse of [`Timeline::ns_at`]).
    pub fn position_at(&self, ns: u128) -> Option<u64> {
        let i = self.points.partition_point(|&(_, t)| t <= ns);
        let &(p, t) = self.points.get(i.checked_sub(1)?)?;
        Some(p + ((ns - t) * u128::from(self.sample_rate) / 1_000_000_000) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolates_between_and_after_callbacks() {
        let mut t = Timeline::new(48_000);
        assert_eq!(t.ns_at(0), None);
        t.push(0, 1_000_000_000);
        t.push(480, 1_010_000_000);
        assert_eq!(t.ns_at(240), Some(1_005_000_000));
        // A late callback wins over counting: the stream clock is the reference.
        t.push(960, 1_020_500_000);
        assert_eq!(t.ns_at(960), Some(1_020_500_000));
        assert_eq!(t.ns_at(1440), Some(1_030_500_000));
        assert_eq!(t.position_at(1_005_000_000), Some(240));
        assert_eq!(t.position_at(999_000_000), None);
    }

    #[test]
    fn forgets_old_history_and_ignores_repeats() {
        let mut t = Timeline::new(48_000);
        for k in 0..(KEEP as u64 + 10) {
            t.push(k * 256, u128::from(k) * 5_333_333);
        }
        t.push(256, 0); // out of order: ignored
        assert_eq!(t.ns_at(0), None);
        assert!(t.ns_at(20 * 256).is_some());
    }
}
