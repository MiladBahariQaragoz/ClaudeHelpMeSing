//! Drill definitions, drill state machines, scoring and cues for Vocal Coach.
//!
//! No audio, camera or GUI dependencies: drills are driven by a clock value and pitch points, and
//! tell the caller when to play a tone. That makes them testable with synthetic frames.

pub mod call_response;
pub mod cue;
pub mod def;
pub mod pitch_match;
pub mod tolerance;

pub use call_response::{Outcome, Stage, Take, TakeEvent, TakeResult};
pub use def::{DrillDef, Feedback, Params, Timing};
pub use pitch_match::{DrillEvent, PitchMatch};
pub use tolerance::Tolerance;
