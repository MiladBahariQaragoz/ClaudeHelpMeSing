//! Shared test data: a synthetic pitch-matching take.

#![allow(dead_code)]

use std::path::PathBuf;
use vc_log::*;

pub fn temp_root(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vc-log-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

pub fn at(s: &str) -> jiff::ZonedDateTime {
    s.parse().expect("valid time")
}

pub fn pitch(note: &str, hz: f64, midi: f64) -> Pitch {
    Pitch { note: note.into(), hz, midi }
}

/// One pitch-matching take: target A3, sung 12 cents sharp after a scoop.
pub fn take(index: u32) -> TakeRecord {
    let note = NoteRecord {
        voiced_start_s: 5.02,
        start_s: 5.17,
        end_s: 6.4,
        pitch: pitch("A3", 220.53, 57.12),
        cents_error: Some(12.0),
        steadiness_cents: 6.4,
        drift_cents: -3.1,
        onset_cents: Some(-78.0),
    };
    let cue = Cue { kind: "result".into(), id: None, text: "In tune. Remember how that felt.".into() };
    let effect = Cue {
        kind: "external".into(),
        id: Some("pitch-external-far-wall".into()),
        text: "Send the note to the far wall of the room, as if someone there should hear it clearly.".into(),
    };
    let summary = TakeSummary {
        index,
        drill_id: "pitch-match".into(),
        file: String::new(),
        frames_csv: None,
        audio_flac: None,
        face_csv: None,
        started_s: 3.0,
        ended_s: 7.0,
        feedback_level: "live".into(),
        cue: Some(cue.clone()),
        cue_in_effect: Some(effect.clone()),
        summary: TakeMetrics {
            outcome: "hit".into(),
            target_note: Some("A3".into()),
            target_hz: Some(220.0),
            cents_error: Some(12.0),
            tolerance_cents: 50.0,
            notes: 1,
            median_abs_cents: Some(12.0),
            within_tolerance_pct: Some(100.0),
            steadiness_cents: Some(6.4),
            onset_cents: Some(-78.0),
            phonation_s: 1.38,
            face_found_pct: Some(100.0),
            mouth_open_median: Some(0.214),
            brow_raise_vs_pitch_r: None,
            mouth_open_vs_pitch_r: None,
            head_pitch_vs_pitch_r: None,
            notes_expected: None,
            notes_hit: None,
            range_low_midi: None,
            range_high_midi: None,
            breaks: None,
            ..TakeMetrics::default()
        },
        plan_block: None,
        probe: None,
        experiment: None,
        imagine_s: None,
        contrast: None,
        way: None,
        condition: None,
        items: Vec::new(),
        ratings: None,
    };
    let detail = TakeDetail {
        schema_version: SCHEMA_VERSION,
        session_id: "a1b2c3".into(),
        index,
        drill_id: "pitch-match".into(),
        params: serde_json::json!({"low": "A2", "high": "A3", "feedback": "live", "tolerance_cents": null}),
        timing: TakeTiming {
            take_start_s: 3.0,
            sing_from_s: 4.7,
            sing_to_s: 8.2,
            scored_at_s: 7.0,
            output_delay_s: 0.011,
        },
        target: Some(pitch("A3", 220.0, 57.0)),
        tolerance_cents: 50.0,
        outcome: "hit".into(),
        scored_note: Some(note.clone()),
        notes: vec![note],
        glides: vec![GlideRecord {
            kind: "attack".into(),
            start_s: 5.02,
            end_s: 5.17,
            from_midi: 56.3,
            to_midi: 57.05,
            semitones_per_s: 5.0,
        }],
        cue: Some(cue),
        cue_in_effect: Some(effect),
        tolerance_changed_to: None,
        pattern_notes: Vec::new(),
        siren: None,
        face_baseline: Some("neutral".into()),
        sustain: None,
        hiss: None,
        vowels: None,
        messa: None,
        discrimination: None,
        melody: None,
        drone: None,
        quiz: None,
        voice: None,
        phrase: None,
        expression: None,
        imitation: None,
    };
    let frames = vec![
        FrameRow {
            t_ms: 3000.0,
            stage: "listen",
            f0_hz: Some(219.9),
            confidence: 0.97,
            loudness_dbfs: -24.0,
            target_hz: Some(220.0),
        },
        FrameRow {
            t_ms: 4500.0,
            stage: "gap",
            f0_hz: None,
            confidence: 0.12,
            loudness_dbfs: -48.3,
            target_hz: Some(220.0),
        },
        FrameRow {
            t_ms: 5020.0,
            stage: "sing",
            f0_hz: Some(210.4),
            confidence: 0.91,
            loudness_dbfs: -20.1,
            target_hz: Some(220.0),
        },
        FrameRow {
            t_ms: 5500.0,
            stage: "sing",
            f0_hz: Some(221.53),
            confidence: 0.98,
            loudness_dbfs: -18.7,
            target_hz: Some(220.0),
        },
    ];
    let mut values = [0.0; 11];
    values[0] = 0.214; // mouth_open
    values[9] = 4.26; // head_pitch_deg
    let face = vec![
        FaceRow { t_ms: 5010.0, stage: "sing", values: Some(values) },
        FaceRow { t_ms: 5043.0, stage: "sing", values: None },
    ];
    TakeRecord { summary, detail, frames, face, audio_window: Some((144_000, 336_000)) }
}
