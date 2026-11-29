//! Voice measures beyond pitch (phase 2): spectra, linear prediction, and the tone, formant,
//! vibrato and loudness measures built on them.
//!
//! Everything works on plain sample slices, offline, after a take: the measures need whole windows of
//! audio and are not shown live.

pub mod formants;
pub mod loudness;
pub mod lpc;
pub mod resample;
pub mod spectrum;
pub mod tone;
pub mod vibrato;

pub use formants::{FormantAnalyzer, FormantFrame, formant_track, vocal_tract_length_cm};
pub use loudness::{LoudnessShape, Onset, OnsetKind, envelope_db, loudness_shape, onset, sound_start};
pub use lpc::{Formant, burg, formants_from_lpc, polynomial_roots};
pub use resample::resample;
pub use spectrum::{Spectrum, SpectrumAnalyzer, Window};
pub use tone::{Cepstrogram, ToneFrame, cpps, pre_emphasize, tone_track};
pub use vibrato::{Vibrato, VibratoReading, vibrato};
