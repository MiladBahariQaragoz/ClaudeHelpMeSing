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
//! ```

pub mod flac;
pub mod paths;
pub mod schema;
pub mod writer;

pub use schema::*;
pub use writer::{AudioSink, LogWriter, SessionLog, TakeRecord, frames_csv};
