//! Staged intonation tolerance (research section 14.3): listeners accept roughly 10–40 cents, so
//! targets tighten in steps (±50 → ±30 → ±20 → ±15) instead of one fixed bar. The ladder aims for
//! about 70% success (research section 6, rule 4): it tightens after a strong run and loosens after
//! a weak one.

/// Tolerance stages in cents, loosest first.
pub const STAGES: [f32; 4] = [50.0, 30.0, 20.0, 15.0];
/// Tighten after this many hits ...
const TIGHTEN_HITS: usize = 8;
/// ... in this many takes at the current stage.
const TIGHTEN_WINDOW: usize = 10;
/// Loosen when the last `LOOSEN_WINDOW` takes at this stage have at most this many hits (< 40%).
const LOOSEN_MAX_HITS: usize = 2;
const LOOSEN_WINDOW: usize = 6;

/// Tolerance for the next take: a fixed value, or the adaptive ladder.
#[derive(Clone, Debug, PartialEq)]
pub enum Tolerance {
    Fixed(f32),
    Ladder { stage: usize, results: Vec<bool> },
}

impl Tolerance {
    /// The ladder starts at the loosest stage.
    pub fn ladder() -> Self {
        Tolerance::Ladder { stage: 0, results: Vec::new() }
    }

    /// From a drill parameter: fixed if given, otherwise the ladder.
    pub fn from_param(cents: Option<f32>) -> Self {
        cents.map_or_else(Self::ladder, Tolerance::Fixed)
    }

    pub fn cents(&self) -> f32 {
        match self {
            Tolerance::Fixed(c) => *c,
            Tolerance::Ladder { stage, .. } => STAGES[*stage],
        }
    }

    /// Records a scored take. Returns the new tolerance if the ladder moved.
    pub fn record(&mut self, hit: bool) -> Option<f32> {
        let Tolerance::Ladder { stage, results } = self else { return None };
        results.push(hit);
        let hits_in_last = |n: usize| results.iter().rev().take(n).filter(|&&h| h).count();
        let moved = if results.len() >= TIGHTEN_WINDOW
            && hits_in_last(TIGHTEN_WINDOW) >= TIGHTEN_HITS
            && *stage + 1 < STAGES.len()
        {
            *stage += 1;
            true
        } else if results.len() >= LOOSEN_WINDOW
            && hits_in_last(LOOSEN_WINDOW) <= LOOSEN_MAX_HITS
            && *stage > 0
        {
            *stage -= 1;
            true
        } else {
            false
        };
        if moved {
            results.clear();
            Some(STAGES[*stage])
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tightens_after_a_strong_run_and_loosens_after_a_weak_one() {
        let mut t = Tolerance::ladder();
        assert_eq!(t.cents(), 50.0);
        for _ in 0..7 {
            assert_eq!(t.record(true), None);
        }
        assert_eq!(t.record(false), None);
        assert_eq!(t.record(true), None);
        assert_eq!(t.record(true), Some(30.0)); // 9 of 10
        for _ in 0..5 {
            assert_eq!(t.record(false), None);
        }
        assert_eq!(t.record(false), Some(50.0)); // 0 of 6
        assert_eq!(t.cents(), 50.0);
    }

    #[test]
    fn never_goes_past_the_ends() {
        let mut t = Tolerance::ladder();
        for _ in 0..12 {
            t.record(false);
        }
        assert_eq!(t.cents(), 50.0);
        for _ in 0..100 {
            t.record(true);
        }
        assert_eq!(t.cents(), 15.0);
    }

    #[test]
    fn fixed_tolerance_never_moves() {
        let mut t = Tolerance::from_param(Some(25.0));
        for _ in 0..20 {
            assert_eq!(t.record(true), None);
        }
        assert_eq!(t.cents(), 25.0);
    }
}
