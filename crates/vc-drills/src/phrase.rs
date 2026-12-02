//! The free phrase (P4-01): a line sung without a reference. It is not scored against notes; the
//! take records how long and how wide it was, and the expression analysis (P4-02) describes how it
//! was shaped.

use vc_dsp::notes::{PitchPoint, Segmentation};

/// Seconds of voice a phrase needs to count as sung.
pub const MIN_VOICED_S: f32 = 1.0;

/// What a phrase take measured.
#[derive(Clone, Debug, PartialEq)]
pub struct PhraseScore {
    /// The line asked for, if the plan said.
    pub text: Option<String>,
    /// From the first voiced frame to the last, seconds.
    pub span_s: f32,
    /// Seconds with a pitch.
    pub voiced_s: f32,
    /// Held notes found in it.
    pub notes: u32,
    /// Range of the voiced pitch: the 5th and 95th percentiles (MIDI), so a stray frame does not
    /// set it.
    pub low_midi: Option<f32>,
    pub high_midi: Option<f32>,
}

impl PhraseScore {
    /// Long enough to describe.
    pub fn sung(&self) -> bool {
        self.voiced_s >= MIN_VOICED_S
    }
}

/// Measures a phrase from its turn's pitch points (10 ms apart) and their segmentation.
pub fn score_phrase(
    points: &[PitchPoint],
    seg: &Segmentation,
    hop_s: f64,
    text: Option<&str>,
) -> PhraseScore {
    let voiced: Vec<&PitchPoint> = points.iter().filter(|p| p.midi.is_some()).collect();
    let span_s = match (voiced.first(), voiced.last()) {
        (Some(a), Some(b)) => (b.t - a.t + hop_s) as f32,
        _ => 0.0,
    };
    let mut pitches: Vec<f32> = voiced.iter().filter_map(|p| p.midi).collect();
    pitches.sort_by(f32::total_cmp);
    let pct = |q: f32| -> Option<f32> {
        (!pitches.is_empty()).then(|| pitches[((pitches.len() - 1) as f32 * q).round() as usize])
    };
    PhraseScore {
        text: text.map(str::to_string),
        span_s,
        voiced_s: voiced.len() as f32 * hop_s as f32,
        notes: seg.notes.len() as u32,
        low_midi: pct(0.05),
        high_midi: pct(0.95),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vc_dsp::notes::segment;

    #[test]
    fn a_phrase_reports_its_length_and_range_without_stray_frames() {
        // Three notes, a short pause, and one stray high frame.
        let mut points = Vec::new();
        for i in 0..300 {
            let t = i as f64 * 0.01;
            let midi = match i {
                0..=79 => Some(48.0),
                80..=159 => Some(52.0),
                160..=179 => None,
                200 => Some(70.0),
                180..=299 => Some(55.0),
                _ => None,
            };
            points.push(PitchPoint { t, midi });
        }
        let seg = segment(&points, 0.01);
        let s = score_phrase(&points, &seg, 0.01, Some("Happy birthday"));
        assert!((s.span_s - 3.0).abs() < 1e-3, "{s:?}");
        assert!((s.voiced_s - 2.8).abs() < 1e-3, "{s:?}");
        assert_eq!(s.notes, 3);
        assert_eq!((s.low_midi, s.high_midi), (Some(48.0), Some(55.0)));
        assert!(s.sung());
        assert_eq!(s.text.as_deref(), Some("Happy birthday"));
    }
}
