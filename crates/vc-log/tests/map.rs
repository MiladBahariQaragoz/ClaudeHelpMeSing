//! The voice map (P2-11): range, break clusters and the comfortable band, from written take files.

mod common;

use common::*;
use vc_log::digest::{self, Since};
use vc_log::*;

fn p(midi: f64) -> Pitch {
    let name = vc_core::Note::from_midi(midi.round() as i32).unwrap().to_string();
    pitch(&name, 440.0 * 2f64.powf((midi - 69.0) / 12.0), midi)
}

/// A siren from G#2 to `high`, breaking on the way up between `jump_from` and `jump_from + 1.8`.
fn siren(index: u32, high: f64, jumps: &[f64]) -> TakeRecord {
    let mut t = take(index);
    t.summary.drill_id = "siren".into();
    t.detail.drill_id = "siren".into();
    t.summary.summary.range_low_midi = Some(44.0);
    t.summary.summary.range_high_midi = Some(high);
    t.detail.notes.clear();
    t.detail.siren = Some(SirenRecord {
        start: p(45.0),
        top: p(57.0),
        low_reached: Some(p(44.0)),
        high_reached: Some(p(high)),
        reached: high >= 56.5,
        breaks: jumps
            .iter()
            .map(|&f| BreakRecord { kind: "jump".into(), t_s: 5.0, from: p(f), to: p(f + 1.8) })
            .chain([BreakRecord { kind: "gap".into(), t_s: 6.0, from: p(48.0), to: p(48.0) }])
            .collect(),
    });
    t
}

/// A pitch-matching take holding `midi`: steady with a clear tone at B2–D3, shakier elsewhere.
fn held(index: u32, midi: f64) -> TakeRecord {
    let mut t = take(index);
    let good = (47.0..=50.0).contains(&midi);
    let n = &mut t.detail.notes[0];
    n.pitch = p(midi);
    n.steadiness_cents = if good { 8.0 } else { 20.0 + (midi - 48.0).abs() };
    let start = n.start_s;
    t.detail.voice = Some(VoiceRecord {
        analysis_version: VOICE_ANALYSIS_VERSION,
        voiced_frames: 100,
        cpps_db: None,
        spr_db: None,
        h1_h2_db: None,
        f1_hz: None,
        f2_hz: None,
        f3_hz: None,
        vtl_cm: None,
        notes: vec![NoteVoice {
            start_s: start,
            end_s: start + 1.0,
            cpps_db: Some(if good { 16.0 } else { 12.0 }),
            spr_db: None,
            h1_h2_db: None,
            f1_hz: None,
            f2_hz: None,
            vtl_cm: None,
            tone: None,
            vibrato: None,
            onset: None,
            loudness: None,
        }],
        vowels: Vec::new(),
        vowel_space_hz2: None,
    });
    t
}

fn sessions(root: &std::path::Path) {
    for (day, id) in [(1, "aa0001"), (3, "bb0003"), (5, "cc0005")] {
        let started = at(&format!("2026-12-{day:02}T19:05:12+01:00[+01:00]"));
        let mut log = SessionLog::new(root.to_path_buf(), id, &started, "0.1.0", 48_000);
        let mut i = 0;
        let mut next = |t: TakeRecord| {
            i += 1;
            let mut t = t;
            t.summary.index = i;
            t.detail.index = i;
            log.write_take(t, None).unwrap();
        };
        // Two sirens a day, both breaking on the way up near F3; one stray break on day 3.
        next(siren(0, 55.0 + f64::from(day) * 0.4, &[51.6]));
        next(siren(0, 56.0, if day == 3 { &[51.3, 46.2] } else { &[51.8] }));
        for midi in 45..=55 {
            next(held(0, f64::from(midi)));
        }
    }
}

#[test]
fn the_map_finds_the_range_one_break_and_the_comfortable_band() {
    let root = temp_root("map");
    sessions(&root);
    let (all, _) = digest::load_sessions(&root);
    assert_eq!(all.len(), 3);
    let refs: Vec<&digest::Loaded> = all.iter().collect();
    let m = vc_log::map::build(&root, &refs).unwrap();
    assert_eq!(m.sirens, 6);
    assert_eq!((m.range_low.as_deref(), m.range_high.as_deref()), (Some("G#2"), Some("G#3")));
    assert_eq!(m.highest.as_deref(), Some("A3"));
    // One cluster near 52.6 (the stray 47.1 is seen once and gaps are not register breaks).
    assert_eq!(m.breaks.len(), 1, "{:?}", m.breaks);
    let b = &m.breaks[0];
    assert_eq!((b.note.as_str(), b.sirens, b.going_up, b.going_down), ("F3", 6, 6, 0));
    let c = m.comfortable.as_ref().unwrap();
    assert_eq!((c.low.as_str(), c.high.as_str()), ("B2", "D3"));
    assert_eq!(m.notes.len(), 11);

    // The digest prints it.
    let now = 1_796_673_600; // 2026-12-07 21:00 +01:00
    let since = Since::parse("7d").unwrap();
    let d = digest::build(&all, &since, now, "2026-12-07T21:00:00+01:00", &[]);
    let d = digest::with_map(d, &root, &all, &since, now);
    let text = digest::render(&d);
    assert!(
        text.contains("Voice map (last 30 days, 3 sessions, 6 sirens): usual range G#2–G#3 (lowest G#2, highest A3); breaks near F3 (6 of 6 sirens, 6 up / 0 down); comfortable band B2–D3 (steadiest, clearest tone of the notes held)"),
        "{text}"
    );
    std::fs::remove_dir_all(root).unwrap();
}
