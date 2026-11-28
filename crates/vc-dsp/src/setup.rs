//! Room check at the start of a session: noise floor, mains hum, and whether the room was really
//! quiet while measuring.
//!
//! Lesson from testing: a video playing in the room made the "silent" measurement swing between
//! −25 and −6 dBFS. A floor taken from that would put the voicing gate far too high, so the report
//! says whether the measurement looked steady and the app asks to measure again if not.

use crate::filter::{Hum, InputCleaner, detect_mains_hum};
use crate::level::rms_dbfs;

/// Result of [`analyze_silence`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SilenceReport {
    /// Median 10 ms level of the raw input, dBFS.
    pub raw_floor_dbfs: f32,
    /// Median 10 ms level after rumble and hum removal, dBFS. Use this for the voicing gate.
    pub cleaned_floor_dbfs: f32,
    /// Mains hum, if found.
    pub hum: Option<Hum>,
    /// Spread of 10 ms levels (90th minus 10th percentile) after cleaning, dB.
    pub spread_db: f32,
}

impl SilenceReport {
    /// Largest level spread that still counts as a quiet, steady room.
    pub const MAX_STEADY_SPREAD_DB: f32 = 8.0;
    /// How far above the cleaned floor the voicing gate sits.
    pub const GATE_MARGIN_DB: f32 = 10.0;

    /// False when something (talking, music, a video) was making sound during the measurement.
    pub fn is_steady(&self) -> bool {
        self.spread_db <= Self::MAX_STEADY_SPREAD_DB
    }

    /// Suggested voicing gate for the pitch tracker.
    pub fn gate_dbfs(&self) -> f32 {
        self.cleaned_floor_dbfs + Self::GATE_MARGIN_DB
    }
}

/// Analyzes a stretch of supposedly silent input (2 s recommended).
///
/// Returns the report together with the [`InputCleaner`] to use for the rest of the session (its
/// filter state is already warmed up on this audio).
pub fn analyze_silence(samples: &[f32], sample_rate: u32) -> (SilenceReport, InputCleaner) {
    let hop = (sample_rate / 100) as usize;
    let levels = |x: &[f32]| -> Vec<f32> {
        let mut v: Vec<f32> = x.chunks(hop).filter(|c| c.len() == hop).map(rms_dbfs).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        v
    };
    let pct = |v: &[f32], p: f32| v.get(((v.len().saturating_sub(1)) as f32 * p).round() as usize).copied();

    let raw = levels(samples);
    let hum = detect_mains_hum(samples, sample_rate);
    let mut cleaner = InputCleaner::new(sample_rate, hum.map(|h| h.mains_hz));
    let mut cleaned = samples.to_vec();
    cleaner.process(&mut cleaned);
    // Skip the first quarter: filter start-up transients.
    let settled = levels(&cleaned[cleaned.len() / 4..]);
    let floor = |v: &[f32]| pct(v, 0.5).unwrap_or(crate::level::SILENCE_DBFS);
    let spread = match (pct(&settled, 0.9), pct(&settled, 0.1)) {
        (Some(hi), Some(lo)) => hi - lo,
        _ => f32::INFINITY,
    };
    (
        SilenceReport {
            raw_floor_dbfs: floor(&raw),
            cleaned_floor_dbfs: floor(&settled),
            hum,
            spread_db: spread,
        },
        cleaner,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testsignals::{Timbre, noise, tone};

    #[test]
    fn steady_hiss_is_steady() {
        let x = noise("hiss", 48_000, 2.0, -45.0, false).samples;
        let (r, _) = analyze_silence(&x, 48_000);
        assert!(r.is_steady(), "spread {}", r.spread_db);
        assert!((r.cleaned_floor_dbfs + 45.0).abs() < 2.0, "floor {}", r.cleaned_floor_dbfs);
        assert!(r.hum.is_none());
        assert!((r.gate_dbfs() - (r.cleaned_floor_dbfs + 10.0)).abs() < 1e-6);
    }

    #[test]
    fn talking_during_measurement_is_not_steady() {
        // Hiss with a burst of "voice" in the middle, like someone speaking.
        let mut x = noise("hiss", 48_000, 2.0, -50.0, false).samples;
        let v = tone("speech", 48_000, Timbre::Voice, 0.8, 40.0, |t| 140.0 + 30.0 * t).samples;
        for (i, s) in v.iter().enumerate() {
            x[48_000 / 2 + i] += *s;
        }
        let (r, _) = analyze_silence(&x, 48_000);
        assert!(!r.is_steady(), "spread {} should be large", r.spread_db);
    }
}
