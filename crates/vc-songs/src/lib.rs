//! Songs as melody and lyrics, for learning to sing them phrase by phrase.
//!
//! A song is stored as an [ABC notation](https://abcnotation.com/wiki/abc:standard:v2.1) file:
//! plain text that other tools read too (abcjs, abc2midi, MuseScore's importer, EasyABC). This
//! crate reads the subset of ABC that sung tunes need ([`abc::parse`]) into a plain data model:
//! a [`Song`] has [`Part`]s, a part has [`Phrase`]s (one per line of music), and a phrase has
//! [`Note`]s, each with its syllable in every verse. The model serializes to JSON for other
//! programs. See `docs/song-format.md` for the format and the conventions of the song files.

pub mod abc;
pub mod builtin;

use serde::Serialize;

/// One song.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Song {
    /// File stem, for example `sari-gelin`.
    pub id: String,
    /// The first `T:` line; further `T:` lines are other titles.
    pub title: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub other_titles: Vec<String>,
    /// `C:` composer, or "Traditional".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub composer: Option<String>,
    /// `O:` origin (country, region, people).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// `B:` book and `S:` source the tune was taken from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub book: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// `Z:` who transcribed it, and how.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcription: Option<String>,
    /// `N:` notes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// `%%vc-language`: the lyrics' language as an ISO 639 code (`az`, `tr`, `de`, `en`, …).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// `%%vc-license`: `public-domain`, or the terms the user has the song under.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// `M:` as (beats, beat unit), for example (6, 8); `None` for free meter.
    pub meter: Option<(u32, u32)>,
    /// `K:` as written, for example `G` or `D phr ^f`.
    pub key: String,
    /// Quarter notes per minute (from `Q:`).
    pub tempo_qpm: f64,
    pub parts: Vec<Part>,
    /// `W:` lines: words printed after the tune (further stanzas), unaligned.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
}

/// A part of a song (`P:` in the body): a verse, a chorus, a section of a mahnı. A song without
/// `P:` fields has one part with an empty name.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Part {
    pub name: String,
    pub phrases: Vec<Phrase>,
}

/// One line of music: what a singer learns in one go.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Phrase {
    pub notes: Vec<Note>,
    /// How many verses of lyrics the phrase has (`w:` lines under it).
    pub verses: usize,
}

/// One note or rest.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Note {
    /// MIDI note number (middle C, ABC `C`, is 60); `None` for a rest.
    pub midi: Option<i32>,
    /// Start within the phrase and length, in quarter notes.
    pub start_q: f64,
    pub length_q: f64,
    /// Bar number within the phrase (0 for the first, possibly partial, bar).
    pub bar: u32,
    /// The syllable sung on this note in each verse: `None` when the note carries none (a rest, a
    /// skipped note, or a note the previous syllable is held over).
    pub syllables: Vec<Option<Syllable>>,
}

/// A syllable of the lyrics.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Syllable {
    pub text: String,
    /// The word goes on in the next syllable (written `Sa-rı` in ABC).
    pub joins_next: bool,
}

impl Song {
    /// Every phrase in order, with its part.
    pub fn phrases(&self) -> impl Iterator<Item = (&Part, &Phrase)> {
        self.parts.iter().flat_map(|p| p.phrases.iter().map(move |ph| (p, ph)))
    }

    /// Lowest and highest MIDI note.
    pub fn range(&self) -> Option<(i32, i32)> {
        let all = self.phrases().flat_map(|(_, ph)| ph.notes.iter().filter_map(|n| n.midi));
        all.fold(None, |r, m| Some(r.map_or((m, m), |(lo, hi): (i32, i32)| (lo.min(m), hi.max(m)))))
    }

    /// Seconds per quarter note.
    pub fn quarter_s(&self) -> f64 {
        60.0 / self.tempo_qpm
    }
}

impl Phrase {
    /// The sung notes (rests left out): (MIDI, start s, length s) at `quarter_s` seconds per
    /// quarter note, timed from the phrase's first note.
    pub fn timed(&self, quarter_s: f64) -> Vec<(i32, f64, f64)> {
        let first = self.notes.iter().find(|n| n.midi.is_some()).map_or(0.0, |n| n.start_q);
        self.notes
            .iter()
            .filter_map(|n| n.midi.map(|m| (m, (n.start_q - first) * quarter_s, n.length_q * quarter_s)))
            .collect()
    }

    /// Length from the first note's start to the last note's end, in quarter notes.
    pub fn length_q(&self) -> f64 {
        let sung: Vec<&Note> = self.notes.iter().filter(|n| n.midi.is_some()).collect();
        match (sung.first(), sung.last()) {
            (Some(a), Some(b)) => b.start_q + b.length_q - a.start_q,
            _ => 0.0,
        }
    }

    /// The words of verse `verse` (0-based) as one line of text: "Sarı gəlin".
    pub fn text(&self, verse: usize) -> String {
        let mut out = String::new();
        for s in self.notes.iter().filter_map(|n| n.syllables.get(verse).cloned().flatten()) {
            out.push_str(&s.text);
            if !s.joins_next {
                out.push(' ');
            }
        }
        out.trim_end().to_string()
    }

    /// The syllable sung on each sung note in verse `verse`, aligned with [`Phrase::timed`]: a note
    /// the syllable before is held over gets `None`.
    pub fn syllables(&self, verse: usize) -> Vec<Option<Syllable>> {
        self.notes
            .iter()
            .filter(|n| n.midi.is_some())
            .map(|n| n.syllables.get(verse).cloned().flatten())
            .collect()
    }
}
