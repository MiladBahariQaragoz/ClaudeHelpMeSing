//! The free phrase (P4-01): a line sung without a reference. It is not scored against notes; the
//! take records how long and how wide it was, and the expression analysis (P4-02) describes how it
//! was shaped.

use vc_dsp::expression::Expression;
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

/// Loudness ranges below this read as level, dB.
const LEVEL_RANGE_DB: f32 = 4.0;
/// Slides faster than this read as quick (legato), slower as slow (portamento), semitones/s.
const QUICK_SLIDE: f32 = 12.0;

/// The expression of a phrase in a few plain sentences, for the result card and the digest:
/// loudness shape, vibrato, slides and breaks.
pub fn describe(e: &Expression) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(l) = e.loudness {
        if l.range_db < LEVEL_RANGE_DB {
            out.push(format!("Loudness stayed almost level ({:.0} dB range).", l.range_db));
        } else {
            let at = match l.peak_at {
                p if p < 0.25 => "near the start",
                p if p <= 0.75 => "in the middle",
                _ => "near the end",
            };
            let swells = match l.swells {
                0 => String::new(),
                1 => ", in one swell".into(),
                n => format!(", in {n} swells"),
            };
            out.push(format!("Loudness moved over {:.0} dB, loudest {at}{swells}.", l.range_db));
        }
    }
    let (long, with) = e.vibrato_counts();
    if long > 0 {
        out.push(match (with, e.median_vibrato_onset_s()) {
            (0, _) => {
                let n =
                    if long == 1 { "the long note".to_string() } else { format!("the {long} long notes") };
                format!("Straight tone on {n} (no vibrato).")
            }
            (k, Some(t)) if t >= 0.2 => {
                format!("Vibrato on {k} of {long} long notes, starting about {t:.1} s into the note.")
            }
            (k, _) => format!("Vibrato on {k} of {long} long notes, from the start of the note."),
        });
    }
    let sl = e.slides;
    if sl.count > 0 {
        let speed = match sl.median_speed {
            Some(v) if v >= QUICK_SLIDE => " quick",
            Some(_) => " slow",
            None => "",
        };
        let (n, s) = if sl.count == 1 { ("One".to_string(), "") } else { (sl.count.to_string(), "s") };
        out.push(format!("{n}{speed} slide{s} between notes."));
    }
    if sl.scoops > 0 {
        let n = if sl.scoops == 1 { "One note was".to_string() } else { format!("{} notes were", sl.scoops) };
        out.push(format!("{n} scooped into from below."));
    }
    if e.timing.gaps > 0 {
        let s = if e.timing.gaps == 1 { "" } else { "s" };
        out.push(format!("{} breath{s} or rest{s} inside the line.", e.timing.gaps));
    }
    out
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

    #[test]
    fn expression_reads_as_plain_sentences() {
        use vc_dsp::expression::{ExprFrame, analyze};
        // A note growing to a peak in the middle with late vibrato, a slow slide, another note.
        let frames: Vec<ExprFrame> = (0..300)
            .map(|i| {
                let t = i as f64 * 0.01;
                let midi = match t {
                    t if t < 1.6 => {
                        48.0 + if t > 0.8 {
                            0.4 * (std::f64::consts::TAU * 5.5 * (t - 0.8)).sin()
                        } else {
                            0.0
                        }
                    }
                    t if t < 1.9 => 48.0 + 2.0 * (t - 1.6) / 0.3,
                    _ => 50.0,
                };
                let db = -30.0 + 16.0 * (1.0 - ((t - 1.5) / 1.5).abs());
                ExprFrame { t, midi: Some(midi as f32), db: db as f32 }
            })
            .collect();
        let text = describe(&analyze(&frames, 0.01).unwrap()).join(" ");
        assert!(text.contains("loudest in the middle, in one swell"), "{text}");
        assert!(text.contains("Vibrato on 1 of 2 long notes, starting about 0.8 s"), "{text}");
        assert!(text.contains("One slow slide between notes."), "{text}");
    }
}
