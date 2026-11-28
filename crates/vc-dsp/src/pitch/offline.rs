//! Offline pitch track for logging after each take: pYIN (probabilistic YIN with Viterbi smoothing)
//! from the `pitch-core` crate. Slower than [`super::mpm::Mpm`] (it works in ~333 ms batches) but more
//! robust against octave errors, which is why it is the reference for logged pitch.

use super::PitchFrame;
use crate::level::rms_dbfs;
use pitch_core::PyinEstimator;

/// Confidence below which a pYIN frame counts as unvoiced.
const PYIN_CONFIDENCE_MIN: f32 = 0.3;

/// Error from the offline tracker.
#[derive(Debug)]
pub struct OfflineError(String);

impl std::fmt::Display for OfflineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "offline pitch tracking failed: {}", self.0)
    }
}

impl std::error::Error for OfflineError {}

/// Runs pYIN over a whole recording. Frames are 20 ms apart; `center_sample` is in input samples.
pub fn pyin_track(samples: &[f32], sample_rate: u32) -> Result<Vec<PitchFrame>, OfflineError> {
    let err = |e: pitch_core::EstimatorError| OfflineError(e.to_string());
    let estimator = PyinEstimator::new().map_err(err)?;
    let mut tracker = pitch_core::PitchTracker::new(estimator, sample_rate, 4800).map_err(err)?;
    let mut raw = Vec::new();
    for chunk in samples.chunks(4800) {
        raw.extend(tracker.process(chunk).map_err(err)?);
    }
    // Flush the estimator's internal batch with silence.
    raw.extend(tracker.process(&vec![0.0; sample_rate as usize]).map_err(err)?);

    let half_window = (sample_rate as usize * 2048 / 48_000) / 2;
    Ok(raw
        .into_iter()
        .filter(|f| !f.is_preliminary)
        .filter_map(|f| {
            let center = (f.time_s * sample_rate as f32).round() as i64;
            if center < 0 || center as usize >= samples.len() {
                return None;
            }
            let c = center as usize;
            let lo = c.saturating_sub(half_window);
            let hi = (c + half_window).min(samples.len());
            let voiced = f.pitch_hz > 0.0 && f.confidence >= PYIN_CONFIDENCE_MIN;
            Some(PitchFrame {
                center_sample: c as u64,
                f0_hz: voiced.then_some(f.pitch_hz),
                clarity: f.confidence,
                level_dbfs: rms_dbfs(&samples[lo..hi]),
            })
        })
        .collect())
}
