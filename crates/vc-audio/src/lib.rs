//! Audio capture and playback for Vocal Coach (cpal on PipeWire), ring buffers, device selection.
//!
//! Lessons from spike S1 built into this crate:
//! - Use `cpal`'s native PipeWire host so devices are real PipeWire nodes with stable names.
//! - Never follow the system default input blindly: connecting AirPods once switched it to a
//!   Bluetooth headset mic (12 kHz bandwidth, gated silence). Bluetooth inputs are only used when
//!   named explicitly.
//! - The audio callback only copies samples into a lock-free ring buffer.
//! - A fixed system mic volume either clipped loud singing or buried soft singing in noise, so the
//!   app sets the volume itself from a loud test take ([`volume`]).
//! - Playback mixes pre-rendered sounds in the callback without allocating or locking
//!   ([`playback`]).

pub mod capture;
pub mod devices;
mod error;
pub mod playback;
pub mod processing;
pub mod timeline;
pub mod volume;

pub use capture::{Capture, CaptureConfig, CaptureReader, CaptureStats};
pub use devices::{
    InputInfo, OutputInfo, active_port, list_inputs, list_outputs, plays_on_speakers, select_input,
    select_output, system_default_output,
};
pub use error::AudioError;
pub use playback::{PlaybackConfig, PlaybackStats, PlaybackTap, Player, Sound};
pub use timeline::Timeline;
