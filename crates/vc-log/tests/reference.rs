//! Keeping a take as a reference from the log thread's audio buffer.

mod common;

use common::{at, temp_root};
use vc_log::reference::{self, Reference, Source};
use vc_log::{LogWriter, SessionLog};

fn kept(id: &str) -> Reference {
    Reference::new(
        id.into(),
        "Pitch match, Dec 3".into(),
        "pitch-match".into(),
        Source::Take,
        "2026-12-03T19:06:00+01:00".into(),
    )
}

#[test]
fn a_reference_is_cut_from_the_recent_audio() {
    let root = temp_root("reference");
    let log =
        SessionLog::new(root.clone(), "a1b2c3", &at("2026-12-03T19:05:12+01:00[+01:00]"), "0.1.0", 48_000);
    let writer = LogWriter::spawn(log, true);
    let sink = writer.audio_sink();
    // Three seconds of audio: silence, then a second of tone from 1.0 s.
    let audio: Vec<f32> = (0..144_000)
        .map(|i| if (48_000..96_000).contains(&i) { 0.25 * (i as f32 * 0.0144).sin() } else { 0.0 })
        .collect();
    sink.send(0, &audio);
    let ok = writer.save_reference(kept("m1"), (48_000, 96_000)).recv().unwrap();
    assert!(ok.is_ok(), "{ok:?}");
    // Before the buffer: refused with a reason.
    let sink2 = sink.clone();
    sink2.send(144_000, &vec![0.0; 48_000 * 61]);
    let old = writer.save_reference(kept("m2"), (48_000, 96_000)).recv().unwrap();
    assert!(old.unwrap_err().to_string().contains("no longer in memory"));
    drop((sink, sink2));
    drop(writer);

    let refs = reference::list(&root);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].duration_s, 1.0);
    assert!(reference::load_track(&root, &refs[0]).unwrap().len() > 90);
    let (clip, sr) = reference::load_audio(&root, &refs[0]).unwrap();
    assert_eq!((clip.len(), sr), (48_000, 48_000));
    assert!((clip[1000] - audio[49_000]).abs() < 1e-5);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn without_audio_recording_no_reference_is_kept() {
    let root = temp_root("reference-off");
    let log =
        SessionLog::new(root.clone(), "a1b2c3", &at("2026-12-03T19:05:12+01:00[+01:00]"), "0.1.0", 48_000);
    let writer = LogWriter::spawn(log, false);
    let r = writer.save_reference(kept("m1"), (0, 48_000)).recv().unwrap();
    assert!(r.unwrap_err().to_string().contains("recording is off"));
    drop(writer);
    let _ = std::fs::remove_dir_all(root);
}
