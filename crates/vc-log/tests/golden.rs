//! Golden-file test: a synthetic session must produce exactly the files in `tests/golden/`.
//! After an intended format change, regenerate with `UPDATE_GOLDEN=1 cargo test -p vc-log` and
//! update `docs/schema/v1.md` to match.

mod common;

use common::{at, take, temp_root};
use std::path::Path;
use vc_log::*;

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
            neutral_face_recorded: Some(true),
            neutral_face: Some([("mouth_open".to_string(), 0.012), ("brow_raise".to_string(), 0.08)].into()),
            neutral_face_saved_at: None,
            input_processing: None,
            echo_canceller: None,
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
    compare(&dir.join("takes/001_pitch-match.face.csv"), "001_pitch-match.face.csv");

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
    assert_eq!(s.takes[0].face_csv.as_deref(), Some("takes/001_pitch-match.face.csv"));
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
    let sink = writer.audio_sink();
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
    writer.rate(1, Ratings { effort: Some(5), ease: Some(7), cue_clicked: Some(6) });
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
    assert_eq!(s.takes[0].ratings, Some(Ratings { effort: Some(5), ease: Some(7), cue_clicked: Some(6) }));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_style_is_logged_with_the_session() {
    let root = temp_root("style");
    let mut log =
        SessionLog::new(root.clone(), "c3d4e5", &at("2026-12-03T19:05:12+01:00[+01:00]"), "0.1.0", 48_000)
            .with_style("rock");
    log.write_take(take(1), None).unwrap();
    let path = log.dir().unwrap().join("session.json");
    let s: Session = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(s.style.as_deref(), Some("rock"));
    // Older sessions have no style; they read as the default.
    let old = std::fs::read_to_string(&path).unwrap().replace("\"style\": \"rock\",", "");
    std::fs::write(&path, old).unwrap();
    let s: Session = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        (s.style.as_deref(), vc_log::styles::or_default(s.style.as_deref()).id.as_str()),
        (None, "pop")
    );
    std::fs::remove_dir_all(root).unwrap();
}
