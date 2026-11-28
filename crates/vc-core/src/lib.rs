//! Shared types for Vocal Coach: notes, frequencies and cents, session clock, ids.
//!
//! This crate has no audio, camera or GUI dependencies so every other crate can use it.

pub mod clock;
pub mod id;
pub mod pitch;

pub use clock::SessionClock;
pub use id::{ParseSessionIdError, SessionId};
pub use pitch::{Note, ParseNoteError, cents_between, hz_to_midi, midi_to_hz};
