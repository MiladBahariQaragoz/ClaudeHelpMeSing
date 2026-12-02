//! Frame analysis for Vocal Coach: pitch tracking, loudness, voicing, note segmentation.
//!
//! No audio, camera or GUI dependencies: everything here works on plain `f32` sample slices so it can
//! be tested with synthetic signals.

pub mod aec;
pub mod align;
pub mod expression;
pub mod filter;
pub mod level;
pub mod notes;
pub mod pitch;
pub mod setup;
pub mod testsignals;
pub mod timing;
pub mod track;
pub mod voice;

pub use pitch::{PitchFrame, PitchTracker};
