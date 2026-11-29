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
            } else if f.t < t.sing_to_s {
                // Exactly the frames the drill scored (and counted as phonation time): frames stop
                // being collected when the take is scored.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Frame;
    use vc_drills::{Stage, Take, TakeEvent, Timing};
    use vc_dsp::notes::PitchPoint;

    const TIMING: Timing = Timing { listen_s: 1.2, gap_s: 0.5, sing_s: 3.5 };

    /// Drives one take as the app does: frames arrive in batches, are kept while the take runs and
    /// pushed to the drill, then the drill is ticked at the live clock (sometimes exactly at the
    /// newest frame). `voiced(t)` says when the mic hears a pitch.
    fn drive(start: f64, voiced: impl Fn(f64) -> bool) -> FinishedTake {
        let (mut take, _) = Take::start(TIMING, 0.011, 57.0, 50.0, start);
        let mut frames = Vec::new();
        let mut result = None;
        let mut n = 0u32;
        let mut scored_at = 0.0;
        while result.is_none() {
            let batch: Vec<Frame> = (0..3)
                .map(|_| {
                    n += 1;
                    let t = start + f64::from(n) * 0.01;
                    let hz = voiced(t - start).then_some(220.0 + (n % 7) as f32);
                    Frame { t, f0_hz: hz, clarity: 0.9, level_dbfs: -20.0 }
                })
                .collect();
            if take.stage() != Stage::Done {
                frames.extend_from_slice(&batch);
            }
            let points: Vec<PitchPoint> = batch
                .iter()
                .map(|f| PitchPoint { t: f.t, midi: f.f0_hz.map(|hz| 69.0 + 12.0 * (hz / 440.0).log2()) })
                .collect();
            take.push(&points);
            let now = batch[2].t + if n.is_multiple_of(2) { 0.0 } else { 0.004 };
            for e in take.tick(now) {
                if let TakeEvent::Scored(r) = e {
                    result = Some(r);
                    scored_at = now;
                }
            }
        }
        let (sing_from_s, sing_to_s) = take.sing_window();
        FinishedTake {
            drill_id: "pitch-match".into(),
            params: vc_drills::def::find("pitch-match").unwrap().defaults,
            result: result.unwrap(),
            cue: "cue".into(),
            tolerance_change: None,
            take_start_s: start,
            gap_s: take.gap_s(),
            sing_from_s,
            sing_to_s,
            scored_at_s: scored_at,
            output_delay_s: take.output_delay_s(),
            frames,
        }
    }

    /// Voiced `sing` rows in a written frame CSV, in seconds.
    fn csv_phonation(path: &std::path::Path) -> f64 {
        let text = std::fs::read_to_string(path).unwrap();
        let rows = text.lines().skip(1).map(|l| l.split(',').collect::<Vec<_>>());
        rows.filter(|c| c[1] == "sing" && c[3] == "1").count() as f64 * 0.01
    }

    #[test]
    fn phonation_time_matches_the_voiced_frames_in_the_csvs() {
        let root = std::env::temp_dir().join(format!("vc-app-phonation-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let started: jiff::ZonedDateTime = "2026-12-03T19:05:12+01:00[+01:00]".parse().unwrap();
        let mut log = vc_log::SessionLog::new(root.clone(), "a1b2c3", &started, "0.1.0", SAMPLE_RATE);
        // Speaker leak in listen/gap, a held note that ends the turn early, voicing right up to the
        // window edges, and a take that runs the whole window with broken voicing.
        let takes = [
            drive(10.0, |t| t < 1.6 || (1.75..3.4).contains(&t)),
            drive(20.0, |t| t < 1.2 || t >= 1.71),
            drive(30.0, |t| (t * 10.0) as i64 % 3 != 0),
        ];
        for (i, t) in takes.iter().enumerate() {
            log.write_take(take_record(i as u32 + 1, "a1b2c3", t), None).unwrap();
        }
        let dir = log.dir().unwrap().to_path_buf();
        let session = log.session().clone();
        let mut total = 0.0;
        for t in &session.takes {
            let csv = csv_phonation(&dir.join(t.frames_csv.as_ref().unwrap()));
            assert!(csv > 0.5, "the take was sung");
            assert!(
                (t.summary.phonation_s - csv).abs() < 1e-9,
                "take {}: {} vs CSV {csv}",
                t.index,
                t.summary.phonation_s
            );
            total += csv;
        }
        assert!((session.phonation_seconds - total).abs() < 1e-9, "{} vs {total}", session.phonation_seconds);
        std::fs::remove_dir_all(root).unwrap();
    }
}
