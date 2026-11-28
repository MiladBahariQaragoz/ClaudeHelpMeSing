//! Pitch math: frequency ↔ MIDI note number ↔ note names, and distances in cents.
//!
//! Equal temperament with A4 = 440 Hz. MIDI note 60 is C4 (scientific pitch notation).

use std::fmt;
use std::str::FromStr;

/// Reference pitch: A4 in Hz.
pub const A4_HZ: f64 = 440.0;
/// MIDI note number of A4.
pub const A4_MIDI: f64 = 69.0;

/// Converts a frequency in Hz to a fractional MIDI note number (69.0 = A4).
///
/// Returns `None` for non-positive or non-finite input.
pub fn hz_to_midi(hz: f64) -> Option<f64> {
    (hz.is_finite() && hz > 0.0).then(|| A4_MIDI + 12.0 * (hz / A4_HZ).log2())
}

/// Converts a (possibly fractional) MIDI note number to a frequency in Hz.
pub fn midi_to_hz(midi: f64) -> f64 {
    A4_HZ * 2f64.powf((midi - A4_MIDI) / 12.0)
}

/// Signed distance in cents from `from_hz` to `to_hz` (positive when `to_hz` is higher).
///
/// Returns `None` if either frequency is non-positive or non-finite.
pub fn cents_between(from_hz: f64, to_hz: f64) -> Option<f64> {
    let valid = |x: f64| x.is_finite() && x > 0.0;
    (valid(from_hz) && valid(to_hz)).then(|| 1200.0 * (to_hz / from_hz).log2())
}

const NAMES_SHARP: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// A note of the equal-tempered scale, identified by its MIDI note number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Note {
    midi: i32,
}

impl Note {
    /// Lowest and highest notes the app accepts (C0 and B8), well beyond any human voice.
    pub const MIN_MIDI: i32 = 12;
    pub const MAX_MIDI: i32 = 119;

    /// Creates a note from a MIDI note number, if it lies in the supported range.
    pub fn from_midi(midi: i32) -> Option<Self> {
        (Self::MIN_MIDI..=Self::MAX_MIDI).contains(&midi).then_some(Self { midi })
    }

    /// The nearest note to `hz` and the offset of `hz` from that note in cents (between −50 and +50).
    pub fn nearest(hz: f64) -> Option<(Self, f64)> {
        let m = hz_to_midi(hz)?;
        let rounded = m.round();
        let note = Self::from_midi(rounded as i32)?;
        Some((note, (m - rounded) * 100.0))
    }

    /// MIDI note number (60 = C4).
    pub fn midi(self) -> i32 {
        self.midi
    }

    /// Frequency in Hz.
    pub fn hz(self) -> f64 {
        midi_to_hz(f64::from(self.midi))
    }

    /// Octave in scientific pitch notation (C4 is middle C).
    pub fn octave(self) -> i32 {
        self.midi.div_euclid(12) - 1
    }

    /// Pitch class name with sharps, for example `"C#"`.
    pub fn pitch_class(self) -> &'static str {
        NAMES_SHARP[self.midi.rem_euclid(12) as usize]
    }

    /// The note `semitones` above (or below, if negative) this one.
    pub fn transpose(self, semitones: i32) -> Option<Self> {
        Self::from_midi(self.midi + semitones)
    }
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.pitch_class(), self.octave())
    }
}

/// Error returned when a note name cannot be parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseNoteError(String);

impl fmt::Display for ParseNoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid note name {:?} (expected something like C4, F#3 or Bb2)", self.0)
    }
}

impl std::error::Error for ParseNoteError {}

impl FromStr for Note {
    type Err = ParseNoteError;

    /// Parses names like `C4`, `F#3`, `Bb2`, `c#5` (sharps `#`, flats `b`, one accidental at most).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || ParseNoteError(s.to_string());
        let mut chars = s.trim().chars();
        let letter = chars.next().ok_or_else(err)?.to_ascii_uppercase();
        let base = match letter {
            'C' => 0,
            'D' => 2,
            'E' => 4,
            'F' => 5,
            'G' => 7,
            'A' => 9,
            'B' => 11,
            _ => return Err(err()),
        };
        let rest: String = chars.collect();
        let (accidental, octave_str) = match rest.chars().next() {
            Some('#') => (1, &rest[1..]),
            Some('b') => (-1, &rest[1..]),
            _ => (0, rest.as_str()),
        };
        let octave: i32 = octave_str.parse().map_err(|_| err())?;
        Self::from_midi((octave + 1) * 12 + base + accidental).ok_or_else(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn reference_values() {
        assert_eq!(hz_to_midi(440.0), Some(69.0));
        assert!((midi_to_hz(60.0) - 261.625_565).abs() < 1e-5);
        assert_eq!("C4".parse::<Note>().unwrap().midi(), 60);
        assert_eq!("A4".parse::<Note>().unwrap().hz(), 440.0);
        assert_eq!("A2".parse::<Note>().unwrap().hz(), 110.0);
    }

    #[test]
    fn names_and_enharmonics() {
        assert_eq!("Db4".parse::<Note>(), "C#4".parse::<Note>());
        assert_eq!("Cb4".parse::<Note>().unwrap().to_string(), "B3");
        assert_eq!("B#3".parse::<Note>().unwrap().to_string(), "C4");
        assert_eq!("f#3".parse::<Note>().unwrap().to_string(), "F#3");
        assert_eq!("G2".parse::<Note>().unwrap().midi(), 43);
    }

    #[test]
    fn invalid_names() {
        for bad in ["", "H4", "C", "C#", "Cx4", "C4.5", "C99", "##4"] {
            assert!(bad.parse::<Note>().is_err(), "{bad:?} should not parse");
        }
    }

    #[test]
    fn invalid_frequencies() {
        assert_eq!(hz_to_midi(0.0), None);
        assert_eq!(hz_to_midi(-5.0), None);
        assert_eq!(hz_to_midi(f64::NAN), None);
        assert_eq!(cents_between(0.0, 440.0), None);
    }

    #[test]
    fn nearest_note_and_offset() {
        let (n, c) = Note::nearest(445.0).unwrap();
        assert_eq!(n.to_string(), "A4");
        assert!((c - 19.56).abs() < 0.01);
        let (n, c) = Note::nearest(220.0 * 2f64.powf(-30.0 / 1200.0)).unwrap();
        assert_eq!(n.to_string(), "A3");
        assert!((c + 30.0).abs() < 1e-9);
    }

    proptest! {
        #[test]
        fn hz_midi_round_trip(hz in 30.0f64..4000.0) {
            let back = midi_to_hz(hz_to_midi(hz).unwrap());
            prop_assert!(cents_between(hz, back).unwrap().abs() < 0.01);
        }

        #[test]
        fn note_name_round_trip(midi in Note::MIN_MIDI..=Note::MAX_MIDI) {
            let n = Note::from_midi(midi).unwrap();
            prop_assert_eq!(n.to_string().parse::<Note>().unwrap(), n);
        }

        #[test]
        fn nearest_offset_in_range(hz in 30.0f64..4000.0) {
            let (n, c) = Note::nearest(hz).unwrap();
            prop_assert!((-50.0..=50.0).contains(&c));
            prop_assert!((cents_between(n.hz(), hz).unwrap() - c).abs() < 0.01);
        }

        #[test]
        fn cents_are_antisymmetric(a in 30.0f64..4000.0, b in 30.0f64..4000.0) {
            prop_assert!((cents_between(a, b).unwrap() + cents_between(b, a).unwrap()).abs() < 1e-9);
        }
    }
}
