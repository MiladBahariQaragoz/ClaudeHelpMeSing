//! Drill definitions, drill state machines, scoring and cues for Vocal Coach.
//!
//! No audio, camera or GUI dependencies: drills are driven by a clock value and pitch points, and
//! tell the caller when to play a tone. That makes them testable with synthetic frames.

pub mod battery;
pub mod call_response;
pub mod catalog;
pub mod cue;
pub mod def;
pub mod discrimination;
pub mod hold;
pub mod imitate;
pub mod paths;
pub mod phrase;
pub mod plan;
pub mod quiz;
pub mod runner;
pub mod score;
pub mod song;
pub mod task;
pub mod theory;
pub mod tolerance;

pub use call_response::{Detail, Outcome, Stage, Take, TakeEvent, TakeResult};
pub use catalog::{Catalog, CueDef, CuePicker, CueType, Focus, focus_of};
pub use def::{DrillDef, DrillKind, Feedback, Hold, Params, SUMMARY_EVERY, Timing};
pub use hold::{HissScore, LevelPoint, MessaScore, SustainScore, VowelScore, VowelWindow};
pub use phrase::PhraseScore;
pub use plan::{Block, Plan, PlanCue, PlanError};
pub use runner::{Drill, DrillEvent};
pub use score::{
    Break, BreakKind, DroneDegree, DroneScore, MelodyScore, MelodyStep, ScaleNote, ScaleScore, SirenScore,
};
pub use task::{Shape, Task, Tone};
pub use tolerance::Tolerance;
