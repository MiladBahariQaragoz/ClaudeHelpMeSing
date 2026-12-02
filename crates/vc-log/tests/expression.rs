//! Phrase takes get their expression from their frames when written, and `vcoach analyze` fills
//! it in for phrase takes that lack it.

mod common;

use common::*;
use std::f64::consts::TAU;
use vc_log::*;

/// A 3 s phrase from 10 s on: two notes with a slide, a swell, and vibrato from 0.5 s into the
/// long second note.
fn phrase_take() -> TakeRecord {
    let mut r = take(1);
    r.summary.drill_id = "phrase".into();
    r.detail.drill_id = "phrase".into();
    r.detail.phrase =
        Some(PhraseRecord { text: Some("la la".into()), span_s: 3.0, voiced_s: 3.0, low: None, high: None });
    r.frames = (0..320)
        .map(|i| {
            let t = 10.0 + i as f64 * 0.01;
            let x = t - 10.0;
            let midi = match x {
                x if x < 1.0 => Some(50.0),
                x if x < 1.1 => Some(50.0 + 2.0 * (x - 1.0) / 0.1),
                x if x < 3.0 => {
                    let vib = if x >= 1.6 { 0.4 * (TAU * 5.5 * (x - 1.6)).sin() } else { 0.0 };
                    Some(52.0 + vib)
                }
                _ => None,
            };
            FrameRow {
                t_ms: t * 1000.0,
                stage: "sing",
                f0_hz: midi.map(|m| 440.0 * 2f64.powf((m - 69.0) / 12.0)),
                confidence: 0.9,
                loudness_dbfs: if x < 1.5 { -30.0 + 12.0 * x } else { -12.0 - 8.0 * (x - 1.5) },
                target_hz: None,
            }
        })
        .collect();
    r
}

fn written(root: &std::path::Path) -> (std::path::PathBuf, Session) {
    let sessions = root.join("sessions");
    let folder = std::fs::read_dir(&sessions).unwrap().next().unwrap().unwrap().path();
    let s: Session = serde_json::from_slice(&std::fs::read(folder.join("session.json")).unwrap()).unwrap();
    (folder, s)
}

#[test]
fn a_phrase_is_described_when_written_and_again_by_analyze() {
    let root = temp_root("expression");
    let mut log =
        SessionLog::new(root.clone(), "phrase", &at("2026-12-02T10:00:00+01:00[+01:00]"), "test", 48_000);
    log.write_take(phrase_take(), None).unwrap();
    log.finish(&at("2026-12-02T10:05:00+01:00[+01:00]")).unwrap();
    let (folder, s) = written(&root);
    let t = &s.takes[0];
    let range = t.summary.dynamic_range_db.unwrap();
    assert!((10.0..=20.0).contains(&range), "{:?}", t.summary);
    let onset = t.summary.vibrato_onset_s.unwrap();
    assert!((onset - 0.5).abs() <= 0.15, "{:?}", t.summary);

    let path = folder.join(&t.file);
    let mut d: TakeDetail = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let e = d.expression.clone().unwrap();
    assert_eq!(e.notes.len(), 2, "{e:#?}");
    assert_eq!((e.notes[0].long, e.notes[1].long), (true, true));
    assert!(e.notes[0].vibrato.is_none() && e.notes[1].vibrato.is_some(), "{e:#?}");
    assert_eq!(e.slides.count, 1);
    assert_eq!(e.loudness.unwrap().swells, 1);

    // An older take without the block gets it back from its frames.
    d.expression = None;
    std::fs::write(&path, serde_json::to_vec_pretty(&d).unwrap()).unwrap();
    let report =
        vc_log::voice::analyze_session(&root, folder.file_name().unwrap().to_str().unwrap(), false).unwrap();
    assert!(report.failed.is_empty(), "{report:?}");
    let back: TakeDetail = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(back.expression, Some(e));
    let _ = std::fs::remove_dir_all(&root);
}
