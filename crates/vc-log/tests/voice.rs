//! Voice analysis of a take's audio: the `voice` block and the summary values it fills.

mod common;

use common::*;
use std::f32::consts::TAU;
use vc_dsp::testsignals::{Timbre, tone};
use vc_log::voice::{TakeAudio, analyze, fill_summary};
use vc_log::*;

const SR: u32 = 48_000;
/// The take's audio starts here on the session clock.
const START_S: f64 = 10.0;

/// A sung "ah" on C3 (130.8 Hz) with a 5.5 Hz, ±40-cent vibrato, 2 s, after 0.3 s of silence; its
/// frame rows (every 10 ms, all in the scored window) and its one held note.
fn sung_take() -> (Vec<f32>, Vec<FrameRow>, NoteRecord) {
    let s = tone("ah", SR, Timbre::Voice, 2.0, 35.0, |t| {
        130.81 * 2f32.powf(40.0 * (TAU * 5.5 * t).sin() / 1200.0)
    });
    let frames = (0..s.samples.len() / 480)
        .map(|i| {
            let f0 = s.truth[i * 480];
            FrameRow {
                t_ms: (START_S + i as f64 * 0.01) * 1000.0,
                stage: "sing",
                f0_hz: (f0 > 0.0).then_some(f64::from(f0)),
                confidence: if f0 > 0.0 { 0.95 } else { 0.1 },
                loudness_dbfs: -20.0,
                target_hz: Some(130.81),
            }
        })
        .collect();
    let note = NoteRecord {
        voiced_start_s: START_S + 0.3,
        start_s: START_S + 0.45,
        end_s: START_S + 2.2,
        pitch: pitch("C3", 130.81, 48.0),
        cents_error: Some(0.0),
        steadiness_cents: 28.0,
        drift_cents: 0.0,
        onset_cents: None,
    };
    (s.samples, frames, note)
}

#[test]
fn a_sung_take_gets_tone_formants_vibrato_and_onset() {
    let (x, frames, note) = sung_take();
    let v =
        analyze(TakeAudio { samples: &x, sample_rate: SR, start_s: START_S }, &frames, &[note], &[]).unwrap();
    assert_eq!(v.analysis_version, VOICE_ANALYSIS_VERSION);
    assert!(v.voiced_frames >= 195, "{}", v.voiced_frames);
    // A clean harmonic tone: a tall cepstral peak.
    assert!(v.cpps_db.unwrap().median > 15.0, "{:?}", v.cpps_db);
    // The test timbre's envelope peaks near 700 and 1200 Hz.
    let f1 = v.f1_hz.unwrap().median;
    assert!((600.0..800.0).contains(&f1), "F1 {f1}");
    let n = &v.notes[0];
    assert_eq!(n.tone.as_deref(), Some("vibrato"));
    let vib = n.vibrato.unwrap();
    assert!((vib.rate_hz - 5.5).abs() < 0.3 && (vib.extent_cents - 40.0).abs() < 6.0, "{vib:?}");
    // A 20 ms ramp (measured through a 10 ms window), with the pitch from the first sound.
    let on = n.onset.as_ref().unwrap();
    assert!(on.rise_ms < 40.0 && on.unvoiced_lead_ms < 1.0 && on.kind != "breathy", "{on:?}");
    assert!(n.loudness.unwrap().slope_db_per_s.abs() < 1.0, "{:?}", n.loudness);

    let mut m = TakeMetrics::default();
    fill_summary(&mut m, &v);
    assert_eq!(m.cpps_db, Some(v.cpps_db.unwrap().median));
    assert_eq!(m.vibrato_rate_hz, Some(vib.rate_hz));
    assert!(m.onset_rise_ms.is_some() && m.loudness_slope_db_per_s.is_some());
}

#[test]
fn silence_gives_no_voice_block() {
    let (x, mut frames, note) = sung_take();
    frames.iter_mut().for_each(|f| f.f0_hz = None);
    assert!(
        analyze(TakeAudio { samples: &x, sample_rate: SR, start_s: START_S }, &frames, &[note], &[])
            .is_none()
    );
}

#[test]
fn written_takes_carry_the_voice_block_even_without_saving_audio() {
    let root = temp_root("voice");
    let (x, frames, note) = sung_take();
    let mut rec = take(1);
    rec.frames = frames;
    rec.detail.notes = vec![note];
    rec.audio_window =
        Some(((START_S * f64::from(SR)) as u64, (START_S * f64::from(SR)) as u64 + x.len() as u64));
    let mut log =
        SessionLog::new(root.clone(), "v01ce0", &at("2026-11-30T09:00:00+01:00[Europe/Berlin]"), "test", SR);
    log.set_save_audio(false);
    log.write_take(rec, Some(&x)).unwrap();
    let s = log.session();
    let t = &s.takes[0];
    assert!(t.audio_flac.is_none());
    assert!(t.summary.cpps_db.is_some() && t.summary.f1_hz.is_some());
    let dir = log.dir().unwrap().to_path_buf();
    let detail: TakeDetail = serde_json::from_slice(&std::fs::read(dir.join(&t.file)).unwrap()).unwrap();
    assert!(detail.voice.unwrap().notes[0].vibrato.is_some());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_vowel_ladder_gets_formants_per_vowel_and_a_vowel_space() {
    use vc_dsp::testsignals::vowel;
    // Male vowel formants (Peterson & Barney style), 1.5 s each on C3.
    let ladder = [
        ("i", [270.0, 2290.0, 3010.0]),
        ("e", [530.0, 1840.0, 2480.0]),
        ("a", [730.0, 1090.0, 2440.0]),
        ("o", [570.0, 840.0, 2410.0]),
        ("u", [300.0, 870.0, 2240.0]),
    ];
    let mut x = Vec::new();
    let mut windows = Vec::new();
    for (i, (v, f)) in ladder.iter().enumerate() {
        x.extend(vowel(SR, 130.81, *f, 1.5));
        let start = START_S + i as f64 * 1.5;
        windows.push(VowelWindowRecord {
            vowel: (*v).into(),
            start_s: start,
            end_s: start + 1.5,
            mouth_open: None,
        });
    }
    let frames: Vec<FrameRow> = (0..x.len() / 480)
        .map(|i| FrameRow {
            t_ms: (START_S + i as f64 * 0.01) * 1000.0,
            stage: "sing",
            f0_hz: Some(130.81),
            confidence: 0.95,
            loudness_dbfs: -20.0,
            target_hz: Some(130.81),
        })
        .collect();
    let v = analyze(TakeAudio { samples: &x, sample_rate: SR, start_s: START_S }, &frames, &[], &windows)
        .unwrap();
    assert_eq!(v.vowels.iter().map(|w| w.vowel.as_str()).collect::<Vec<_>>(), ["i", "e", "a", "o", "u"]);
    for (got, (name, f)) in v.vowels.iter().zip(&ladder) {
        let f1 = got.f1_hz.unwrap();
        let f2 = got.f2_hz.unwrap();
        // LPC pulls a low F1 toward the nearest harmonic (130.8 Hz apart here).
        assert!((f1 - f64::from(f[0])).abs() < 0.12 * f64::from(f[0]).max(400.0), "{name} F1 {f1}");
        assert!((f2 - f64::from(f[1])).abs() < 0.10 * f64::from(f[1]), "{name} F2 {f2}");
    }
    // The true pentagon (shoelace over the formants above) is about 4.0e5 Hz².
    let area = v.vowel_space_hz2.unwrap();
    assert!((3.0e5..9.0e5).contains(&area), "{area}");
}
