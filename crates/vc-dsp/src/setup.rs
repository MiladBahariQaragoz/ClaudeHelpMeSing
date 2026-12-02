//! Setup checks at the start of a session: the room (noise floor, mains hum, whether the room was
//! really quiet while measuring) and a loud test take used to set the mic level.
//!
//! Lesson from testing: a video playing in the room made the "silent" measurement swing between
//! −25 and −6 dBFS. A floor taken from that would put the voicing gate far too high, so the report
//! says whether the measurement looked steady and the app asks to measure again if not.

use crate::filter::{Hum, InputCleaner, detect_mains_hum};
use crate::level::{SILENCE_DBFS, rms_dbfs};
use crate::pitch::PitchTracker;
use crate::pitch::mpm::{Mpm, MpmConfig};

/// Samples at or above this magnitude count as clipped.
pub const CLIP_LEVEL: f32 = 0.98;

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
    /// How far above the cleaned floor the voicing gate sits. Was 10 dB until 2026-12-02: in a noisy
    /// room (floor −34 dBFS) that put the gate at −24 dBFS and cut up to 5% of sung frames, mostly
    /// soft low notes (the "low notes not captured" issue). At 5 dB, 99.4–100% of the frames pYIN
    /// hears in the user's five sessions are tracked (`examples/low_notes.rs`), and the clarity
    /// check alone keeps silence and loud white or fan-like noise at 0% voiced.
    pub const GATE_MARGIN_DB: f32 = 5.0;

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

/// Result of [`analyze_loud_take`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoudTake {
    /// Level of the loudest peaks (99.9th percentile of sample magnitude, so one click does not
    /// count), dBFS.
    pub peak_dbfs: f32,
    /// Fraction of samples at or above [`CLIP_LEVEL`].
    pub clipped_fraction: f32,
    /// Seconds of the take with a clear pitch, to tell singing from silence or noise.
    pub voiced_s: f32,
}

impl LoudTake {
    /// Least voiced time for the take to count as singing.
    pub const MIN_VOICED_S: f32 = 1.0;

    pub fn heard_voice(&self) -> bool {
        self.voiced_s >= Self::MIN_VOICED_S
    }
}

/// Analyzes raw (uncleaned) input recorded while the user sings as loud as they would practice.
pub fn analyze_loud_take(samples: &[f32], sample_rate: u32) -> LoudTake {
    if samples.is_empty() {
        return LoudTake { peak_dbfs: SILENCE_DBFS, clipped_fraction: 0.0, voiced_s: 0.0 };
    }
    let mut mags: Vec<f32> = samples.iter().map(|v| v.abs()).collect();
    let clipped = mags.iter().filter(|&&m| m >= CLIP_LEVEL).count();
    let k = ((mags.len() - 1) as f32 * 0.999) as usize;
    let (_, peak, _) = mags.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
    let peak_dbfs = if *peak > 0.0 { (20.0 * peak.log10()).max(SILENCE_DBFS) } else { SILENCE_DBFS };

    // Pitch at any level: a quiet mic must still be recognized as singing.
    let cfg = MpmConfig { sample_rate, gate_dbfs: -90.0, ..MpmConfig::default() };
    let hop_s = cfg.hop as f32 / sample_rate as f32;
    let mut tracker = Mpm::new(cfg);
    let mut frames = Vec::new();
    tracker.push(samples, &mut frames);
    let voiced = frames.iter().filter(|f| f.f0_hz.is_some()).count();
    LoudTake {
        peak_dbfs,
        clipped_fraction: clipped as f32 / samples.len() as f32,
        voiced_s: voiced as f32 * hop_s,
    }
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
        assert!((r.gate_dbfs() - (r.cleaned_floor_dbfs + 5.0)).abs() < 1e-6);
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

    fn sung(gain: f32) -> Vec<f32> {
        // `tone` peaks at −12 dBFS.
        let t = tone("ah", 48_000, Timbre::Voice, 4.0, 40.0, |_| 220.0);
        t.samples.iter().map(|v| (v * gain).clamp(-1.0, 1.0)).collect()
    }

    #[test]
    fn loud_take_reports_peak_and_voicing() {
        let take = analyze_loud_take(&sung(1.0), 48_000);
        assert!((take.peak_dbfs + 12.0).abs() < 1.0, "peak {}", take.peak_dbfs);
        assert_eq!(take.clipped_fraction, 0.0);
        assert!(take.heard_voice(), "voiced {} s", take.voiced_s);
    }

    #[test]
    fn quiet_voice_is_still_heard_and_noise_is_not() {
        let quiet = analyze_loud_take(&sung(0.01), 48_000); // peaks near −52 dBFS
        assert!(quiet.heard_voice(), "voiced {} s", quiet.voiced_s);
        let hiss = analyze_loud_take(&noise("hiss", 48_000, 4.0, -30.0, false).samples, 48_000);
        assert!(!hiss.heard_voice(), "voiced {} s", hiss.voiced_s);
    }

    #[test]
    fn overdriven_take_counts_clipping() {
        let take = analyze_loud_take(&sung(16.0), 48_000);
        assert!(take.clipped_fraction > 0.01, "clipped {}", take.clipped_fraction);
        assert!(take.peak_dbfs > -0.5);
    }
}
