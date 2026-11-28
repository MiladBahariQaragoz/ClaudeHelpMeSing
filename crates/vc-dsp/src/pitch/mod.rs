//! Pitch tracking.
//!
//! - [`mpm::Mpm`]: live tracker (McLeod pitch method) with an octave-error check, used for the
//!   on-screen pitch line. About 21 ms latency at 48 kHz.
//! - [`offline::pyin_track`]: slower, more robust pYIN for the pitch track logged after each take.

pub mod mpm;
pub mod offline;

/// One pitch estimate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchFrame {
    /// Index (in input samples since the tracker started) of the center of the analyzed window.
    pub center_sample: u64,
    /// Fundamental frequency, or `None` when the frame is unvoiced, too quiet or unclear.
    pub f0_hz: Option<f32>,
    /// Periodicity strength in 0..=1 (normalized autocorrelation at the chosen period).
    pub clarity: f32,
    /// RMS level of the analyzed window in dBFS.
    pub level_dbfs: f32,
}

/// A streaming pitch tracker fed with mono samples in arbitrary chunk sizes.
pub trait PitchTracker: Send {
    /// Feeds samples and appends any finished frames to `out`.
    fn push(&mut self, samples: &[f32], out: &mut Vec<PitchFrame>);
    /// Forgets all buffered audio and starts counting samples from zero again.
    fn reset(&mut self);
    /// Samples between the newest input sample and the center of the frame computed from it.
    fn latency_samples(&self) -> usize;
}
