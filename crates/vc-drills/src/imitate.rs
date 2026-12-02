//! The imitate drill (P4-05): hear a reference (a kept take, an imported voice, or a section of
//! one), then sing it back. The take is lined up with the reference ([`vc_dsp::align`]) and scored
//! on the key it was sung in, each note's pitch after that, the loudness shape and the pace; the
//! three biggest differences are named in words.

use crate::cue::note_name;
use crate::hold::LevelPoint;
use std::sync::Arc;
use vc_dsp::align::{Alignment, Section, align};
use vc_dsp::expression::ExprFrame;
use vc_dsp::notes::PitchPoint;

/// Longest reference (or section of one) a take imitates, seconds.
pub const MAX_S: f32 = 15.0;
/// A section's loudness difference worth naming, dB.
const LOUDNESS_DB: f32 = 4.0;
/// A section's pace difference worth naming (0.25: a quarter faster or slower).
const TEMPO: f32 = 0.25;
/// Singing on after the reference ended, worth naming, seconds.
const TAIL_S: f64 = 0.5;

/// What the singer imitates: the reference's frames (time from the start of the part played).
#[derive(Clone, Debug, PartialEq)]
pub struct ImitateRef {
    pub id: String,
    pub name: String,
    pub frames: Arc<[ExprFrame]>,
    /// Length of the part played, seconds.
    pub dur_s: f32,
}

impl ImitateRef {
    /// Seconds of voice in the reference.
    pub fn voiced_s(&self) -> f32 {
        self.frames.iter().filter(|f| f.midi.is_some()).count() as f32 * 0.01
    }
}

/// How a take compared with its reference.
#[derive(Clone, Debug, PartialEq)]
pub struct ImitateScore {
    pub reference_id: String,
    pub reference_name: String,
    /// Take minus reference over the whole take, cents.
    pub key_offset_cents: f32,
    pub level_offset_db: f32,
    /// Take length over reference length (1.2: 20% slower).
    pub tempo: f32,
    /// 0–100.
    pub similarity: f32,
    pub sections: Vec<Section>,
    /// The biggest differences, in words, biggest first (at most three).
    pub differences: Vec<String>,
    /// For the result card: the reference's pitch laid on the take's time line, and the take's
    /// own pitch (seconds from the start of the take's voice, MIDI).
    pub ref_line: Vec<(f64, f32)>,
    pub take_line: Vec<(f64, f32)>,
}

impl ImitateScore {
    /// Every note within `tol` cents once the key is taken out, and the key itself within `tol`.
    pub fn passed(&self, tol: f32) -> bool {
        self.key_offset_cents.abs() <= tol
            && self.sections.iter().filter_map(|s| s.pitch_cents).all(|c| c.abs() <= tol)
    }
}

/// Scores a turn (pitch points and levels, 10 ms apart) against `reference`. `None` when the turn
/// has no voice.
pub fn score_imitation(
    reference: &ImitateRef,
    points: &[PitchPoint],
    levels: &[LevelPoint],
    tol: f32,
) -> Option<ImitateScore> {
    let take: Vec<ExprFrame> = points
        .iter()
        .map(|p| ExprFrame {
            t: p.t,
            midi: p.midi,
            db: levels.iter().find(|l| (l.t - p.t).abs() < 0.005).map_or(-60.0, |l| l.dbfs),
        })
        .collect();
    let a = align(&reference.frames, &take, 0.01)?;
    let r0 = reference.frames.iter().position(|f| f.midi.is_some())?;
    let t0 = take.iter().position(|f| f.midi.is_some())?;
    let ref_line = a
        .path
        .iter()
        .filter_map(|&(i, j)| {
            let rm = reference.frames.get(r0 + i)?.midi?;
            Some(((j as f64) * 0.01, rm + a.key_offset_cents / 100.0))
        })
        .collect();
    let take_line =
        take[t0..].iter().enumerate().filter_map(|(j, f)| Some((j as f64 * 0.01, f.midi?))).collect();
    Some(ImitateScore {
        reference_id: reference.id.clone(),
        reference_name: reference.name.clone(),
        key_offset_cents: a.key_offset_cents,
        level_offset_db: a.level_offset_db,
        tempo: a.tempo,
        similarity: a.similarity,
        differences: differences(&a, tol),
        sections: a.sections,
        ref_line,
        take_line,
    })
}

/// The biggest differences, in words, biggest first: the key (when off by more than `tol`), then
/// notes off pitch, louder or softer, faster or slower, each weighed against what is worth naming.
pub fn differences(a: &Alignment, tol: f32) -> Vec<String> {
    let mut found: Vec<(f32, String)> = Vec::new();
    if a.key_offset_cents.abs() > tol {
        let dir = if a.key_offset_cents < 0.0 { "lower" } else { "higher" };
        let size = if a.key_offset_cents.abs() >= 80.0 {
            let semis = (a.key_offset_cents.abs() / 100.0).round();
            format!("about {semis:.0} semitone{}", if semis == 1.0 { "" } else { "s" })
        } else {
            format!("{:.0} cents", a.key_offset_cents.abs())
        };
        found.push((
            a.key_offset_cents.abs() / tol,
            format!("The whole take was {size} {dir} than the reference."),
        ));
    }
    let name = |k: usize, s: &Section| match s.ref_midi {
        Some(m) => format!("Note {} ({})", k + 1, note_name(m)),
        None => format!("At {:.1} s", s.ref_start_s),
    };
    for (k, s) in a.sections.iter().enumerate() {
        if let Some(c) = s.pitch_cents.filter(|c| c.abs() > tol) {
            let dir = if c < 0.0 { "flat" } else { "sharp" };
            found.push((c.abs() / tol, format!("{} was {:.0} cents {dir}.", name(k, s), c.abs())));
        }
        if let Some(d) = s.loudness_db.filter(|d| d.abs() >= LOUDNESS_DB) {
            let dir = if d < 0.0 { "softer" } else { "louder" };
            found.push((d.abs() / LOUDNESS_DB * 0.8, format!("{} was {:.0} dB {dir}.", name(k, s), d.abs())));
        }
        let pace = s.tempo - 1.0;
        if pace.abs() >= TEMPO && s.ref_end_s - s.ref_start_s >= 0.3 {
            let dir = if pace > 0.0 { "longer" } else { "shorter" };
            found.push((
                pace.abs() / TEMPO * 0.6,
                format!("{} was {:.0}% {dir}.", name(k, s), pace.abs() * 100.0),
            ));
        }
    }
    if a.tail_s >= TAIL_S {
        found.push((
            (a.tail_s / TAIL_S) as f32 * 0.6,
            format!("The take went on {:.1} s after the reference ended.", a.tail_s),
        ));
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.into_iter().take(3).map(|(_, s)| s).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: [f32; 5] = [48.0, 50.0, 52.0, 50.0, 48.0];

    fn reference() -> ImitateRef {
        let frames: Vec<ExprFrame> = (0..250)
            .map(|i| {
                let t = i as f64 * 0.01;
                ExprFrame { t, midi: Some(NOTES[(i / 50).min(4)]), db: -20.0 }
            })
            .collect();
        ImitateRef { id: "r1".into(), name: "Scale".into(), frames: frames.into(), dur_s: 2.5 }
    }

    fn turn(note: impl Fn(usize) -> f32) -> (Vec<PitchPoint>, Vec<LevelPoint>) {
        let points = (0..260)
            .map(|i| {
                let t = 10.0 + i as f64 * 0.01;
                PitchPoint { t, midi: (i < 250).then(|| note(i / 50)) }
            })
            .collect();
        let levels = (0..260).map(|i| LevelPoint { t: 10.0 + i as f64 * 0.01, dbfs: -20.0 }).collect();
        (points, levels)
    }

    #[test]
    fn a_flat_note_is_named_and_a_good_copy_passes() {
        let r = reference();
        let (p, l) = turn(|k| NOTES[k.min(4)] - if k == 2 { 0.4 } else { 0.0 });
        let s = score_imitation(&r, &p, &l, 25.0).unwrap();
        assert_eq!(s.differences[0], "Note 3 (E3) was 40 cents flat.", "{:?}", s.differences);
        assert!(!s.passed(25.0));
        let (p, l) = turn(|k| NOTES[k.min(4)]);
        let s = score_imitation(&r, &p, &l, 25.0).unwrap();
        assert!(s.passed(25.0) && s.differences.is_empty(), "{s:?}");
        assert!(s.similarity > 99.0);
        assert_eq!(s.ref_line.len(), s.take_line.len());
    }

    #[test]
    fn a_last_note_held_far_too_long_is_named_and_the_notes_still_line_up() {
        // The reference sung exactly, then its last note held 3.5 s more (2.4 times as long).
        let r = reference();
        let points: Vec<PitchPoint> = (0..610)
            .map(|i| PitchPoint {
                t: 10.0 + i as f64 * 0.01,
                midi: (i < 600).then(|| NOTES[(i / 50).min(4)]),
            })
            .collect();
        let levels: Vec<LevelPoint> =
            (0..610).map(|i| LevelPoint { t: 10.0 + i as f64 * 0.01, dbfs: -20.0 }).collect();
        let s = score_imitation(&r, &points, &levels, 25.0).unwrap();
        assert!(s.sections.iter().filter_map(|x| x.pitch_cents).all(|c| c.abs() < 5.0), "{:?}", s.sections);
        assert!(s.differences.iter().any(|d| d.starts_with("The take went on")), "{:?}", s.differences);
        assert!(!s.differences.iter().any(|d| d.contains("cents")), "{:?}", s.differences);
    }

    #[test]
    fn a_take_in_another_key_says_so_first() {
        let r = reference();
        let (p, l) = turn(|k| NOTES[k.min(4)] - 2.0);
        let s = score_imitation(&r, &p, &l, 25.0).unwrap();
        assert_eq!(s.differences, vec!["The whole take was about 2 semitones lower than the reference."]);
        assert!(!s.passed(25.0));
    }
}
