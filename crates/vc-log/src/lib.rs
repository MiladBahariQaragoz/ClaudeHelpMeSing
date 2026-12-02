//! Session logging for Vocal Coach: schema v1 files, SQLite index, digests and plans.
//!
//! Files (plan section 5, schema in `docs/schema/v1.md`):
//!
//! ```text
//! ~/.local/share/vocal-coach/sessions/<start>_<id>/
//!   session.json                 summary, rewritten after every take
//!   takes/001_pitch-match.json   one take in detail
//!   takes/001_pitch-match.audio.csv   10 ms frames
//!   takes/001_pitch-match.flac   mic audio of the take (setting, on by default)
//! ~/.local/share/vocal-coach/coach.db   SQLite index over all sessions (rebuildable)
//! ~/.local/share/vocal-coach/self-models/   the singer's own model takes (P1-24)
//! ~/.local/share/vocal-coach/neutral-face.json   the last neutral face, reused by later sessions
//! ```
//!
//! [`digest`] turns the files into the plain-language summary `vcoach digest` prints.

pub mod art;
pub mod bands;
pub mod conditions;
pub mod digest;
pub mod ear;
pub mod experiment;
pub mod expression;
pub mod flac;
pub mod gain;
pub mod index;
pub mod map;
pub mod paths;
pub mod problems;
pub mod reference;
pub mod saved_neutral;
pub mod schema;
pub mod self_model;
pub mod styles;
pub mod voice;
pub mod voicetype;
pub mod writer;

pub use index::{Index, RebuildReport};
pub use schema::*;
pub use writer::{AudioSink, LogWriter, SessionLog, TakeRecord, face_csv, frames_csv};
