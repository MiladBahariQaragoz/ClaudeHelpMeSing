//! Song drill: one or more phrases of a song (`vc_songs`), moved into the singer's range, with
//! the syllable sung on each note.

use vc_songs::Song;

/// A breath between joined phrases, in quarter notes.
const BREATH_Q: f64 = 1.0;
/// The level given to both sides when comparing a take with the song: loudness is not compared.
pub const SILENT_DB: f32 = -60.0;

/// One note of a section, in the singer's key.
#[derive(Clone, Debug, PartialEq)]
pub struct SongNote {
    pub midi: f32,
    /// Start from the section's first note, and length, seconds.
    pub start_s: f32,
    pub dur_s: f32,
    /// The syllable sung on this note (`None` when the syllable before is held over it).
    pub syllable: Option<String>,
    /// The word goes on in the next syllable.
    pub joins_next: bool,
}

/// What one take of the song drill sings.
#[derive(Clone, Debug, PartialEq)]
pub struct SongSection {
    /// `<pack>/<id>`.
    pub song_id: String,
    pub title: String,
    /// "Phrase 2 of 8" (with the part: "Chorus, phrase 2 of 8").
    pub label: String,
    pub notes: Vec<SongNote>,
    /// Semitones the song was moved by to sit in the singer's range.
    pub transpose: i32,
    /// 1-based verse whose words are sung.
    pub verse: usize,
    /// First and last phrase sung, 1-based.
    pub phrases: (usize, usize),
}

impl SongSection {
    /// From the first note's start to the last note's end, seconds.
    pub fn dur_s(&self) -> f32 {
        self.notes.last().map_or(0.0, |n| n.start_s + n.dur_s)
    }

    /// The words, as one line.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for n in &self.notes {
            if let Some(s) = &n.syllable {
                out.push_str(s);
                if !n.joins_next {
                    out.push(' ');
                }
            }
        }
        out.trim_end().to_string()
    }

    /// The pitches the singer should land on, in order, with repeated notes on one pitch counted
    /// once (sung legato, syllables on one pitch blend into one held note).
    pub fn scored_notes(&self) -> Vec<f32> {
        let mut out: Vec<f32> = Vec::new();
        for n in &self.notes {
            if out.last() != Some(&n.midi) {
                out.push(n.midi);
            }
        }
        out
    }

    /// Seconds of singing in the section (notes, not the breaths between them).
    pub fn voiced_s(&self) -> f32 {
        self.notes.iter().map(|n| n.dur_s).sum()
    }

    /// The section as a reference to compare a take with (as the imitate drill does): its pitch
    /// every 10 ms. Loudness is left flat on both sides, so only pitch and timing are compared.
    pub fn reference(&self) -> crate::imitate::ImitateRef {
        let dur = self.dur_s();
        let frames: Vec<vc_dsp::expression::ExprFrame> = (0..(dur / 0.01).ceil() as usize)
            .map(|i| {
                let t = i as f32 * 0.01;
                vc_dsp::expression::ExprFrame {
                    t: f64::from(t),
                    midi: self.note_at(t).map(|k| self.notes[k].midi),
                    db: SILENT_DB,
                }
            })
            .collect();
        let (a, b) = self.phrases;
        let which = if b > a { format!("{a}-{b}") } else { a.to_string() };
        crate::imitate::ImitateRef {
            id: format!("song:{}:{which}", self.song_id),
            name: format!("{}, {}", self.title, self.label.to_lowercase()),
            frames: frames.into(),
            dur_s: dur,
        }
    }

    /// The note sounding `t` seconds after the first note's start.
    pub fn note_at(&self, t: f32) -> Option<usize> {
        self.notes.iter().position(|n| t >= n.start_s && t < n.start_s + n.dur_s)
    }
}

/// The shift (semitones) that puts a song spanning `song` (lowest, highest MIDI) in the range
/// `low..=high`: whole octaves when they are enough, so the song keeps its key; otherwise the shift
/// that centers it.
pub fn fit_transpose(song: (i32, i32), low: i32, high: i32) -> i32 {
    let center = |a: i32, b: i32| f64::from(a + b) / 2.0;
    let diff = center(low, high) - center(song.0, song.1);
    let octave = 12 * (diff / 12.0).round() as i32;
    let fits = |s: i32| song.0 + s >= low && song.1 + s <= high;
    if fits(octave) {
        return octave;
    }
    // Every octave that fits, nearest the center first.
    for k in [octave - 12, octave + 12] {
        if fits(k) {
            return k;
        }
    }
    diff.round() as i32
}

/// Phrases `first..first + count` (1-based, in song order) of `song`, verse `verse` (1-based),
/// in the range `low..=high`.
pub fn section(
    song: &Song,
    first: usize,
    count: usize,
    verse: usize,
    low: i32,
    high: i32,
) -> Result<SongSection, String> {
    let phrases: Vec<_> = song.phrases().collect();
    let total = phrases.len();
    if first == 0 || first > total {
        return Err(format!("{} has {total} phrases; phrase {first} does not exist", song.title));
    }
    let last = (first + count.max(1) - 1).min(total);
    let range = song.range().ok_or_else(|| format!("{} has no notes", song.title))?;
    let transpose = fit_transpose(range, low, high);
    let q = song.quarter_s();
    let mut notes = Vec::new();
    let mut offset_q = 0.0;
    for (_, ph) in &phrases[first - 1..last] {
        let v = verse.saturating_sub(1).min(ph.verses.saturating_sub(1));
        let syl = ph.syllables(v);
        for ((m, start, dur), s) in ph.timed(1.0).into_iter().zip(syl) {
            notes.push(SongNote {
                midi: (m + transpose) as f32,
                start_s: ((offset_q + start) * q) as f32,
                dur_s: (dur * q) as f32,
                joins_next: s.as_ref().is_some_and(|s| s.joins_next),
                syllable: s.map(|s| s.text),
            });
        }
        offset_q += ph.length_q() + BREATH_Q;
    }
    let part = phrases[first - 1].0.name.as_str();
    let which = if last > first {
        format!("phrases {first}–{last} of {total}")
    } else {
        format!("phrase {first} of {total}")
    };
    let label = if part.is_empty() {
        let mut c = which.chars();
        c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
    } else {
        format!("{part}, {which}")
    };
    Ok(SongSection {
        song_id: song.id.clone(),
        title: song.title.clone(),
        label,
        notes,
        transpose,
        verse,
        phrases: (first, last),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Song {
        vc_songs::builtin::find("german/haenschen-klein").expect("shipped")
    }

    #[test]
    fn songs_move_by_octaves_when_they_fit() {
        // C4–G4 into A2–E4: an octave down keeps the key.
        assert_eq!(fit_transpose((60, 67), 45, 64), -12);
        // Already in range.
        assert_eq!(fit_transpose((60, 67), 55, 72), 0);
        // A narrow range: centered instead.
        assert_eq!(fit_transpose((60, 72), 50, 58), -12);
        assert_eq!(fit_transpose((60, 67), 51, 55), -11);
    }

    #[test]
    fn a_section_carries_notes_words_and_timing() {
        let s = section(&song(), 1, 1, 1, 45, 64).unwrap();
        assert_eq!(s.transpose, -12);
        assert_eq!(s.label, "A, phrase 1 of 4");
        assert_eq!(s.notes.len(), 13);
        assert_eq!(s.notes[0].midi, 55.0);
        assert_eq!(s.text(), "Hänschen klein ging allein in die weite Welt hinein.");
        // An eighth at 100 quarters a minute is 0.3 s; the phrase is eight quarters long.
        assert!((s.notes[1].start_s - 0.3).abs() < 1e-4);
        assert!((s.dur_s() - 4.8).abs() < 1e-3);
        // Repeated pitches count once: G E F D C D E F G.
        assert_eq!(s.scored_notes(), [55.0, 52.0, 53.0, 50.0, 48.0, 50.0, 52.0, 53.0, 55.0]);
        assert_eq!(s.note_at(0.35), Some(1));
        assert_eq!(s.reference().id, "song:german/haenschen-klein:1");
    }

    #[test]
    fn joined_phrases_take_a_breath_between() {
        let s = section(&song(), 3, 2, 1, 45, 64).unwrap();
        assert_eq!(s.label, "B, phrases 3–4 of 4");
        let second = s.notes.iter().position(|n| n.syllable.as_deref() == Some("Da")).unwrap();
        // Phrase 3 lasts 4.8 s, plus a quarter (0.6 s) of breath.
        assert!((s.notes[second].start_s - 5.4).abs() < 1e-3);
        assert!(section(&song(), 5, 1, 1, 45, 64).is_err());
    }
}
