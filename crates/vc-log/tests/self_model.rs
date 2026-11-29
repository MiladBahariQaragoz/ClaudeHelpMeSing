//! Saving a self-model from the log thread's audio buffer.

mod common;

use common::{at, temp_root};
use vc_log::self_model::{self, SelfModel};
use vc_log::{LogWriter, Pitch, SCHEMA_VERSION, SessionLog};

fn model(id: &str) -> SelfModel {
    let p = |note: &str, midi: f64| Pitch {
        note: note.into(),
        hz: 440.0 * 2f64.powf((midi - 69.0) / 12.0),
        midi,
    };
    SelfModel {
        schema_version: SCHEMA_VERSION,
        id: id.into(),
        drill_id: "pitch-match".into(),
        pitch: p("A2", 45.1),
        target: p("A2", 45.0),
        cents_error: Some(10.0),
        duration_s: 1.0,
        created_at: "2026-12-03T19:06:00+01:00".into(),
        session_id: "a1b2c3".into(),
        take_index: 1,
        audio: format!("{id}.flac"),
    }
}

#[test]
fn a_model_is_cut_from_the_recent_audio() {
    let root = temp_root("self-model");
    let log =
        SessionLog::new(root.clone(), "a1b2c3", &at("2026-12-03T19:05:12+01:00[+01:00]"), "0.1.0", 48_000);
    let writer = LogWriter::spawn(log, true);
    let sink = writer.audio_sink().unwrap();
    // Three seconds of audio: silence, then a second of tone from 1.0 s.
    let audio: Vec<f32> = (0..144_000)
        .map(|i| if (48_000..96_000).contains(&i) { 0.25 * (i as f32 * 0.0144).sin() } else { 0.0 })
        .collect();
    sink.send(0, &audio);
    let ok = writer.save_model(model("m1"), (48_000, 96_000)).recv().unwrap();
    assert!(ok.is_ok(), "{ok:?}");
    // Before the buffer: refused with a reason.
    let sink2 = sink.clone();
    sink2.send(144_000, &vec![0.0; 48_000 * 61]);
    let old = writer.save_model(model("m2"), (48_000, 96_000)).recv().unwrap();
    assert!(old.unwrap_err().to_string().contains("no longer in memory"));
    drop((sink, sink2));
    drop(writer);

    let models = self_model::list(&root);
    assert_eq!(models.len(), 1);
    let (clip, sr) = self_model::load_audio(&root, &models[0]).unwrap();
    assert_eq!((clip.len(), sr), (48_000, 48_000));
    assert!((clip[1000] - audio[49_000]).abs() < 1e-5);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn without_audio_recording_no_model_is_saved() {
    let root = temp_root("self-model-off");
    let log =
        SessionLog::new(root.clone(), "a1b2c3", &at("2026-12-03T19:05:12+01:00[+01:00]"), "0.1.0", 48_000);
    let writer = LogWriter::spawn(log, false);
    let r = writer.save_model(model("m1"), (0, 48_000)).recv().unwrap();
    assert!(r.unwrap_err().to_string().contains("recording is off"));
    drop(writer);
    let _ = std::fs::remove_dir_all(root);
}
