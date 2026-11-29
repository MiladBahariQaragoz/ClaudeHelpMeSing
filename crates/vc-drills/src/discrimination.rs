//! Pitch discrimination check (P2-17, research 14.1): two tones, "was the second higher or
//! lower?", with a 2-down/1-up staircase that starts at 100 cents. Two right answers in a row make
//! the step smaller, one wrong answer makes it larger, so the difference settles where the
//! listener is right about 71% of the time. That difference is the threshold.
//!
//! Hearing a difference is not the same as singing it (perception and production are only loosely
//! linked), so the result is read next to the pitch-matching numbers, not instead of them.

/// The difference the staircase starts at, cents.
pub const START_CENTS: f64 = 100.0;
/// Bounds of the difference, cents.
const MIN_CENTS: f64 = 1.0;
const MAX_CENTS: f64 = 200.0;
/// Step factors: large until the first reversal, then finer.
const COARSE: f64 = 2.0;
const FINE: f64 = std::f64::consts::SQRT_2;
/// The check ends after this many reversals, or this many trials.
const REVERSALS: usize = 8;
const MAX_TRIALS: usize = 60;
/// The threshold is the geometric mean of the differences at the last reversals.
const AVERAGED_REVERSALS: usize = 6;
/// Tone length and the gap between them, seconds.
pub const TONE_S: f32 = 0.6;
pub const GAP_S: f32 = 0.4;

/// One trial: a base note, then the same note moved by `cents`, up or down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trial {
    pub base_midi: f64,
    pub cents: f64,
    pub second_higher: bool,
}

impl Trial {
    pub fn second_midi(&self) -> f64 {
        self.base_midi + if self.second_higher { self.cents } else { -self.cents } / 100.0
    }
}

/// A trial and the answer given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Answered {
    pub trial: Trial,
    pub answered_higher: bool,
}

impl Answered {
    pub fn correct(&self) -> bool {
        self.answered_higher == self.trial.second_higher
    }
}

/// Small deterministic generator (xorshift), so a seed replays the same trials.
#[derive(Clone, Debug)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[derive(Clone, Debug)]
pub struct Staircase {
    rng: Rng,
    /// Base notes are drawn from this range (MIDI), so the listener cannot learn one note.
    low: f64,
    high: f64,
    cents: f64,
    right_in_a_row: u32,
    /// Direction of the last step: true = got harder (smaller).
    last_down: Option<bool>,
    reversals: Vec<f64>,
    pub answered: Vec<Answered>,
    current: Option<Trial>,
}

impl Staircase {
    /// Base notes between `low` and `high` (MIDI), the singer's range.
    pub fn new(low: f64, high: f64, seed: u64) -> Self {
        Self {
            rng: Rng(seed | 1),
            low,
            high: high.max(low),
            cents: START_CENTS,
            right_in_a_row: 0,
            last_down: None,
            reversals: Vec::new(),
            answered: Vec::new(),
            current: None,
        }
    }

    pub fn is_done(&self) -> bool {
        self.reversals.len() >= REVERSALS || self.answered.len() >= MAX_TRIALS
    }

    /// The trial to play now (the same one until it is answered); `None` when done.
    pub fn trial(&mut self) -> Option<Trial> {
        if self.is_done() {
            return None;
        }
        if self.current.is_none() {
            let base = self.low + (self.high - self.low) * self.rng.unit();
            let second_higher = self.rng.unit() < 0.5;
            self.current =
                Some(Trial { base_midi: (base * 10.0).round() / 10.0, cents: self.cents, second_higher });
        }
        self.current
    }

    /// Records the answer to the current trial. Returns whether it was right.
    pub fn answer(&mut self, higher: bool) -> Option<bool> {
        let trial = self.current.take()?;
        let a = Answered { trial, answered_higher: higher };
        self.answered.push(a);
        let step = |s: &Self| if s.reversals.is_empty() { COARSE } else { FINE };
        if a.correct() {
            self.right_in_a_row += 1;
            if self.right_in_a_row == 2 {
                self.right_in_a_row = 0;
                if self.last_down == Some(false) {
                    self.reversals.push(self.cents);
                }
                self.cents = (self.cents / step(self)).max(MIN_CENTS);
                self.last_down = Some(true);
            }
        } else {
            self.right_in_a_row = 0;
            if self.last_down == Some(true) {
                self.reversals.push(self.cents);
            }
            self.cents = (self.cents * step(self)).min(MAX_CENTS);
            self.last_down = Some(false);
        }
        Some(a.correct())
    }

    pub fn reversals(&self) -> &[f64] {
        &self.reversals
    }

    /// The threshold, cents: the geometric mean of the last reversals (`None` before four).
    pub fn threshold(&self) -> Option<f64> {
        if self.reversals.len() < 4 {
            return None;
        }
        let last = &self.reversals[self.reversals.len().saturating_sub(AVERAGED_REVERSALS)..];
        let mean_log = last.iter().map(|c| c.ln()).sum::<f64>() / last.len() as f64;
        Some((mean_log.exp() * 10.0).round() / 10.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A listener who is right 70.7% of the time at `threshold` cents (Weibull, slope 2), using a
    /// seeded coin.
    fn run(threshold: f64, seed: u64) -> (f64, usize) {
        let beta = 2.0;
        let alpha = threshold / (0.5f64 / (1.0 - std::f64::consts::FRAC_1_SQRT_2)).ln().powf(1.0 / beta);
        let mut s = Staircase::new(45.0, 57.0, seed);
        let mut coin = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        while let Some(t) = s.trial() {
            let p_right = 1.0 - 0.5 * (-(t.cents / alpha).powf(beta)).exp();
            let right = coin.unit() < p_right;
            s.answer(if right { t.second_higher } else { !t.second_higher });
        }
        (s.threshold().unwrap(), s.answered.len())
    }

    #[test]
    fn a_simulated_listener_is_recovered_within_a_factor_of_one_and_a_half() {
        for true_t in [8.0, 25.0, 60.0] {
            let mut estimates: Vec<f64> = (1..=41).map(|seed| run(true_t, seed).0).collect();
            estimates.sort_by(f64::total_cmp);
            let median = estimates[estimates.len() / 2];
            assert!(
                median / true_t < 1.5 && true_t / median < 1.5,
                "threshold {true_t}: median estimate {median} ({estimates:?})"
            );
        }
        let (_, trials) = run(25.0, 7);
        assert!((15..=MAX_TRIALS).contains(&trials), "{trials} trials");
    }

    #[test]
    fn the_staircase_steps_down_after_two_right_and_up_after_one_wrong() {
        let mut s = Staircase::new(48.0, 48.0, 3);
        let t = s.trial().unwrap();
        assert_eq!((t.cents, t.base_midi), (100.0, 48.0));
        assert_eq!(s.trial(), Some(t), "the same trial until answered");
        s.answer(t.second_higher);
        let t = s.trial().unwrap();
        assert_eq!(t.cents, 100.0);
        s.answer(t.second_higher);
        let t = s.trial().unwrap();
        assert_eq!(t.cents, 50.0);
        s.answer(!t.second_higher);
        // The first reversal: from now on the finer step.
        assert!((s.trial().unwrap().cents - 50.0 * FINE).abs() < 1e-9);
        assert_eq!(s.reversals(), &[50.0]);
        let up = Trial { base_midi: 48.0, cents: 50.0, second_higher: true };
        assert!((up.second_midi() - 48.5).abs() < 1e-9);
    }
}

#[cfg(test)]
mod balance {
    use super::*;

    #[test]
    fn up_and_down_come_about_equally_often() {
        for seed in [1, 11, 12345] {
            let mut s = Staircase::new(45.0, 57.0, seed);
            let mut up = 0;
            for _ in 0..200 {
                let t = s.trial().unwrap_or(Trial { base_midi: 0.0, cents: 0.0, second_higher: false });
                up += usize::from(t.second_higher);
                s.current = None;
            }
            assert!((70..=130).contains(&up), "seed {seed}: {up} of 200 up");
        }
    }
}
