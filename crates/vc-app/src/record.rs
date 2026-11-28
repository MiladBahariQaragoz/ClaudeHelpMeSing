//! Turns a finished drill take into the session-log records (schema v1, `docs/schema/v1.md`).

use crate::drill::FinishedTake;
use crate::engine::SAMPLE_RATE;
use vc_core::Note;
use vc_drills::{Feedback, Outcome};
use vc_dsp::notes::{GlideKind, SungNote};
use vc_log::{
    Cue, FrameRow, GlideRecord, NoteRecord, Pitch, SCHEMA_VERSION, TakeDetail, TakeMetrics, TakeRecord,
    TakeSummary, TakeTiming, round,
};

fn pitch(midi: f64) -> Pitch {
    let note = Note::from_midi(midi.round() as i32).map_or_else(String::new, |n| n.to_string());
    Pitch { note, hz: round(440.0 * 2f64.powf((midi - 69.0) / 12.0), 2), midi: round(midi, 2) }
}

fn outcome(o: Outcome) -> &'static str {
    match o {
        Outcome::Hit => "hit",
        Outcome::Miss => "miss",
        Outcome::NoSteadyNote => "no-steady-note",
        Outcome::Silent => "silent",
    }
}

fn feedback(f: Feedback) -> &'static str {
    match f {
        Feedback::Live => "live",
        Feedback::AfterTake => "after-take",
    }
}

fn note_record(n: &SungNote, target: f64) -> NoteRecord {
    NoteRecord {
        voiced_start_s: round(n.voiced_start_s, 3),
        start_s: round(n.start_s, 3),
        end_s: round(n.end_s, 3),
        pitch: pitch(f64::from(n.midi)),
        cents_error: Some(round((f64::from(n.midi) - target) * 100.0, 1)),
        steadiness_cents: round(f64::from(n.steadiness_cents), 1),
        drift_cents: round(f64::from(n.drift_cents), 1),
        onset_cents: n.onset_cents.map(|c| round(f64::from(c), 1)),
    }
}

/// Builds the record for take number `index` of session `session_id`.
pub fn take_record(index: u32, session_id: &str, t: &FinishedTake) -> TakeRecord {
    let r = &t.result;
    let target = f64::from(r.target_midi);
    let target_hz = 440.0 * 2f64.powf((target - 69.0) / 12.0);
    let cue = Cue { kind: "result".into(), id: None, text: t.cue.clone() };
    let notes: Vec<NoteRecord> = r.segmentation.notes.iter().map(|n| note_record(n, target)).collect();
    let mut abs: Vec<f64> = notes.iter().filter_map(|n| n.cents_error.map(f64::abs)).collect();
    abs.sort_by(|a, b| a.total_cmp(b));
    let tol = f64::from(r.tolerance_cents);
    let within = (!abs.is_empty())
        .then(|| round(abs.iter().filter(|&&c| c <= tol).count() as f64 * 100.0 / abs.len() as f64, 1));
    let summary = TakeSummary {
        index,
        drill_id: t.drill_id.clone(),
        file: String::new(),
        frames_csv: None,
        audio_flac: None,
        started_s: round(t.take_start_s, 3),
        ended_s: round(t.scored_at_s, 3),
        feedback_level: feedback(t.params.feedback).into(),
        cue: Some(cue.clone()),
        summary: TakeMetrics {
            outcome: outcome(r.outcome).into(),
            target_note: Some(pitch(target).note),
            target_hz: Some(round(target_hz, 2)),
            cents_error: r.cents_error.map(|c| round(f64::from(c), 1)),
            tolerance_cents: tol,
            notes: notes.len() as u32,
            median_abs_cents: abs.get(abs.len() / 2).map(|&c| round(c, 1)),
            within_tolerance_pct: within,
            steadiness_cents: r.note.map(|n| round(f64::from(n.steadiness_cents), 1)),
            onset_cents: r.note.and_then(|n| n.onset_cents).map(|c| round(f64::from(c), 1)),
            phonation_s: round(f64::from(r.voiced_s), 2),
        },
        ratings: None,
    };
    let kind = |k: GlideKind| match k {
        GlideKind::Attack => "attack",
        GlideKind::Transition => "transition",
        GlideKind::Release => "release",
        GlideKind::Free => "free",
    };
    let detail = TakeDetail {
        schema_version: SCHEMA_VERSION,
        session_id: session_id.into(),
        index,
        drill_id: t.drill_id.clone(),
        params: serde_json::json!({
            "low": t.params.low.to_string(),
            "high": t.params.high.to_string(),
            "feedback": feedback(t.params.feedback),
            "tolerance_cents": t.params.tolerance_cents,
        }),
        timing: TakeTiming {
            take_start_s: round(t.take_start_s, 3),
            sing_from_s: round(t.sing_from_s, 3),
            sing_to_s: round(t.sing_to_s, 3),
            scored_at_s: round(t.scored_at_s, 3),
            output_delay_s: round(t.output_delay_s, 3),
        },
        target: Some(pitch(target)),
        tolerance_cents: tol,
        outcome: outcome(r.outcome).into(),
        scored_note: r.note.as_ref().map(|n| note_record(n, target)),
        notes,
        glides: r
            .segmentation
            .glides
            .iter()
            .map(|g| GlideRecord {
                kind: kind(g.kind).into(),
                start_s: round(g.start_s, 3),
                end_s: round(g.end_s, 3),
                from_midi: round(f64::from(g.from_midi), 2),
                to_midi: round(f64::from(g.to_midi), 2),
                semitones_per_s: round(f64::from(g.semitones_per_s()), 1),
            })
            .collect(),
        cue: Some(cue),
        tolerance_changed_to: t.tolerance_change.map(f64::from),
    };
    let listen_end = t.sing_from_s - t.gap_s;
    let frames = t
        .frames
        .iter()
        .map(|f| FrameRow {
            t_ms: f.t * 1000.0,
            stage: if f.t < listen_end {
                "listen"
            } else if f.t < t.sing_from_s {
                "gap"
            } else if f.t < t.sing_to_s.min(t.scored_at_s) {
                "sing"
            } else {
                "done"
            },
            f0_hz: f.f0_hz.map(f64::from),
            confidence: f64::from(f.clarity),
            loudness_dbfs: f64::from(f.level_dbfs),
            target_hz: Some(target_hz),
        })
        .collect();
    let sr = f64::from(SAMPLE_RATE);
    let audio_window = Some(((t.take_start_s * sr) as u64, (t.scored_at_s * sr) as u64));
    TakeRecord { summary, detail, frames, audio_window }
}
