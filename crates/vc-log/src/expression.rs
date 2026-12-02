//! Expression of phrase takes (phase 4): turns a take's logged frames into an
//! [`ExpressionRecord`] with [`vc_dsp::expression`], and copies its headline values into the take
//! summary. Used by the log thread for new takes and by `vcoach analyze` for older ones. Needs only
//! the frames (pitch and level), not the audio.

use crate::schema::{
    ExpressionNoteRecord, ExpressionRecord, FrameRow, LoudnessCurveRecord, NoteVibratoRecord,
    PhraseTimingRecord, Pitch, SlidesRecord, TakeMetrics, round,
};
use vc_dsp::expression::{ExprFrame, analyze};

/// Bumped when the expression analysis changes.
pub const EXPRESSION_ANALYSIS_VERSION: u32 = 1;

const HOP_S: f64 = 0.01;

fn pitch(midi: f64) -> Pitch {
    let hz = 440.0 * 2f64.powf((midi - 69.0) / 12.0);
    let note = vc_core::Note::from_midi(midi.round() as i32).map_or_else(String::new, |n| n.to_string());
    Pitch { midi: round(midi, 2), hz: round(hz, 2), note }
}

/// The expression of the sung ("sing") frames of a take. `None` when nothing was voiced.
pub fn from_frames(frames: &[FrameRow]) -> Option<ExpressionRecord> {
    let f: Vec<ExprFrame> = frames
        .iter()
        .filter(|f| f.stage == "sing")
        .map(|f| ExprFrame {
            t: f.t_ms / 1000.0,
            midi: f.f0_hz.filter(|hz| *hz > 0.0).map(|hz| (69.0 + 12.0 * (hz / 440.0).log2()) as f32),
            db: f.loudness_dbfs as f32,
        })
        .collect();
    let e = analyze(&f, HOP_S)?;
    let r = |x: f32, d: i32| round(f64::from(x), d);
    Some(ExpressionRecord {
        analysis_version: EXPRESSION_ANALYSIS_VERSION,
        span_s: r(e.span_s, 2),
        notes: e
            .notes
            .iter()
            .map(|n| ExpressionNoteRecord {
                start_s: round(n.start_s, 3),
                dur_s: r(n.dur_s, 2),
                pitch: pitch(f64::from(n.midi)),
                onset_cents: n.onset_cents.map(|c| r(c, 1)),
                long: n.vibrato.is_some(),
                vibrato: n.vibrato.flatten().map(|v| NoteVibratoRecord {
                    onset_s: r(v.onset_s, 2),
                    rate_hz: r(v.rate_hz, 2),
                    extent_cents: r(v.extent_cents, 1),
                }),
            })
            .collect(),
        slides: SlidesRecord {
            count: e.slides.count,
            median_speed: e.slides.median_speed.map(|x| r(x, 1)),
            median_s: e.slides.median_s.map(|x| r(x, 2)),
            scoops: e.slides.scoops,
        },
        loudness: e.loudness.map(|l| LoudnessCurveRecord {
            range_db: r(l.range_db, 1),
            peak_at: r(l.peak_at, 2),
            rise_db_per_s: r(l.rise_db_per_s, 1),
            fall_db_per_s: r(l.fall_db_per_s, 1),
            swells: l.swells,
        }),
        timing: PhraseTimingRecord {
            median_note_s: e.timing.median_note_s.map(|x| r(x, 2)),
            longest_note_s: e.timing.longest_note_s.map(|x| r(x, 2)),
            gaps: e.timing.gaps,
            median_gap_s: e.timing.median_gap_s.map(|x| r(x, 2)),
            voiced_share: r(e.timing.voiced_share, 2),
        },
    })
}

/// Copies the headline values of `e` into the take summary.
pub fn fill_summary(m: &mut TakeMetrics, e: &ExpressionRecord) {
    m.dynamic_range_db = e.loudness.map(|l| l.range_db);
    let mut onsets: Vec<f64> = e.notes.iter().filter_map(|n| n.vibrato.map(|v| v.onset_s)).collect();
    onsets.sort_by(f64::total_cmp);
    m.vibrato_onset_s = onsets.get(onsets.len() / 2).copied();
}
