//! Drill definitions, drill state machines, scoring and cues for Vocal Coach.
//!
//! No audio, camera or GUI dependencies: drills are driven by a clock value and pitch points, and
//! tell the caller when to play a tone. That makes them testable with synthetic frames.

pub mod def;
pub mod tolerance;

pub use def::{DrillDef, Feedback, Params, Timing};
pub use tolerance::Tolerance;
