//! Golden-file test: a synthetic session must produce exactly the files in `tests/golden/`.
//! After an intended format change, regenerate with `UPDATE_GOLDEN=1 cargo test -p vc-log` and
//! update `docs/schema/v1.md` to match.

use std::path::{Path, PathBuf};
use vc_log::*;

fn temp_root(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vc-log-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn at(s: &str) -> jiff::ZonedDateTime {
    s.parse().expect("valid time")
}

fn pitch(note: &str, hz: f64, midi: f64) -> Pitch {
    Pitch { note: note.into(), hz, midi }
}

/// One pitch-matching take: target A3, sung 12 cents sharp after a scoop.
fn take(index: u32) -> TakeRecord {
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
    let summary = TakeSummary {
        index,
        drill_id: "pitch-match".into(),
        file: String::new(),
        frames_csv: None,
        audio_flac: None,
        started_s: 3.0,
        ended_s: 7.0,
        feedback_level: "live".into(),
        cue: Some(cue.clone()),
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
        },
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
        tolerance_changed_to: None,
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
    TakeRecord { summary, detail, frames, audio_window: Some((144_000, 336_000)) }
}

fn compare(produced: &Path, golden: &str) {
    let got = std::fs::read_to_string(produced).unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(golden);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &got).unwrap();
    }
    let want = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(got, want, "{golden} differs from the golden file (UPDATE_GOLDEN=1 regenerates it)");
}

#[test]
fn synthetic_session_matches_golden_files() {
    let root = temp_root("golden");
    let mut log =
        SessionLog::new(root.clone(), "a1b2c3", &at("2026-12-03T19:05:12+01:00[+01:00]"), "0.1.0", 48_000);
    log.update(|s| {
        s.devices.input = Some(InputDevice {
            name: "Built-in Audio Analog Stereo".into(),
            node: "alsa_input.pci-0000_00_1f.3.analog-stereo".into(),
            sample_rate: 48_000,
            bluetooth: false,
        });
        s.devices.output = Some(OutputDevice {
            name: "Built-in Audio Analog Stereo".into(),
            node: "alsa_output.pci-0000_00_1f.3.analog-stereo".into(),
            bluetooth: false,
            reported_latency_ms: 10.7,
            measured_latency_ms: None,
        });
        s.setup = Setup {
            noise_floor_dbfs: Some(-37.0),
            gate_dbfs: Some(-27.0),
            room_steady: Some(true),
            hum_hz: Some(50.0),
            mic_volume: Some(0.26),
            loud_peak_dbfs: None,
            neutral_face_recorded: None,
        };
    })
    .unwrap();
    assert!(log.dir().is_none(), "no folder before the first take");

    // A 220 Hz tone as the take audio.
    let audio: Vec<f32> =
        (0..192_000).map(|i| 0.25 * (i as f32 * 220.0 * std::f32::consts::TAU / 48_000.0).sin()).collect();
    log.write_take(take(1), Some(&audio)).unwrap();
    log.finish(&at("2026-12-03T19:21:40+01:00[+01:00]")).unwrap();

    let dir = root.join("sessions/2026-12-03T19-05-12_a1b2c3");
    compare(&dir.join("session.json"), "session.json");
    compare(&dir.join("takes/001_pitch-match.json"), "001_pitch-match.json");
    compare(&dir.join("takes/001_pitch-match.audio.csv"), "001_pitch-match.audio.csv");

    // The audio decodes back to the same samples (24-bit).
    let mut reader = claxon::FlacReader::open(dir.join("takes/001_pitch-match.flac")).unwrap();
    assert_eq!(reader.streaminfo().sample_rate, 48_000);
    assert_eq!(
        reader.streaminfo().min_block_size,
        reader.streaminfo().max_block_size,
        "seekable stream info"
    );
    let decoded: Vec<i32> = reader.samples().map(Result::unwrap).collect();
    assert_eq!(decoded.len(), audio.len());
    assert!(decoded.iter().zip(&audio).all(|(&d, &a)| (d as f32 / 8_388_607.0 - a).abs() < 1e-6));

    // The files parse back into the schema types.
    let s: Session =
        serde_json::from_str(&std::fs::read_to_string(dir.join("session.json")).unwrap()).unwrap();
    assert_eq!(s.takes[0].audio_flac.as_deref(), Some("takes/001_pitch-match.flac"));
    let _: TakeDetail =
        serde_json::from_str(&std::fs::read_to_string(dir.join(&s.takes[0].file)).unwrap()).unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn opening_without_practicing_leaves_nothing() {
    let root = temp_root("empty");
    let mut log =
        SessionLog::new(root.clone(), "000001", &at("2026-12-03T19:05:12+01:00[+01:00]"), "0.1.0", 48_000);
    log.finish(&at("2026-12-03T19:06:00+01:00[+01:00]")).unwrap();
    assert!(!root.exists());
}

#[test]
fn writer_thread_cuts_take_audio_from_the_stream() {
    let root = temp_root("thread");
    let log =
        SessionLog::new(root.clone(), "b2c3d4", &at("2026-12-03T20:00:00+01:00[+01:00]"), "0.1.0", 48_000);
    let writer = LogWriter::spawn(log, true);
    let sink = writer.audio_sink().unwrap();
    // 10 s of audio in 256-sample chunks; the value encodes the sample position.
    let mut pos = 0u64;
    while pos < 480_000 {
        let chunk: Vec<f32> = (pos..pos + 256).map(|i| (i % 1000) as f32 / 1000.0 - 0.5).collect();
        sink.send(pos, &chunk);
        pos += 256;
    }
    let mut t = take(1);
    t.audio_window = Some((144_000, 192_000)); // 3.0–4.0 s
    writer.take(t);
    drop(sink);
    drop(writer); // joins: everything is written
    let dir = root.join("sessions/2026-12-03T20-00-00_b2c3d4");
    let mut reader = claxon::FlacReader::open(dir.join("takes/001_pitch-match.flac")).unwrap();
    let decoded: Vec<i32> = reader.samples().map(Result::unwrap).collect();
    assert_eq!(decoded.len(), 48_000);
    let first = decoded[0] as f32 / 8_388_607.0;
    assert!((first - ((144_000 % 1000) as f32 / 1000.0 - 0.5)).abs() < 1e-5, "clip starts at 3.0 s");
    let s: Session =
        serde_json::from_str(&std::fs::read_to_string(dir.join("session.json")).unwrap()).unwrap();
    assert!(s.ended_at.is_some(), "end time written when the writer stops");
    std::fs::remove_dir_all(root).unwrap();
}
