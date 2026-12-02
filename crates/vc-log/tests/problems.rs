//! Problem rules (P2-15): fixture sessions give the expected problems in the expected order, each
//! with its evidence, and the style changes what counts.

mod common;

use common::*;
use vc_log::digest::{self, Since};
use vc_log::*;

/// Three sessions in `style`: pitch matching 45 cents off with every onset 100 cents below, sirens
/// whose brows rise with the pitch, and one s-z pair with a high s/z ratio.
fn sessions(root: &std::path::Path, style: &str) {
    for day in 1..=3 {
        let started = at(&format!("2026-12-{day:02}T19:05:12+01:00[+01:00]"));
        let mut log = SessionLog::new(root.to_path_buf(), &format!("p{day:05}"), &started, "0.1.0", 48_000)
            .with_style(style);
        let mut i = 0;
        let mut write = |mut t: TakeRecord, drill: &str| {
            i += 1;
            t.summary.index = i;
            t.detail.index = i;
            t.summary.drill_id = drill.into();
            t.detail.drill_id = drill.into();
            log.write_take(t, None).unwrap();
        };
        for k in 0..6 {
            let mut t = take(0);
            t.summary.summary.cents_error = Some(if k % 2 == 0 { 45.0 } else { -45.0 });
            t.summary.summary.onset_cents = Some(-100.0);
            t.summary.summary.outcome = "miss".into();
            write(t, "pitch-match");
        }
        for _ in 0..4 {
            let mut t = take(0);
            let m = &mut t.summary.summary;
            m.cents_error = None;
            m.onset_cents = None;
            m.brow_raise_vs_pitch_r = Some(0.6);
            m.mouth_open_vs_pitch_r = Some(0.5);
            write(t, "siren");
        }
        if day == 3 {
            for (sound, held) in [("s", 20.0), ("z", 11.0)] {
                let mut t = take(0);
                let m = &mut t.summary.summary;
                (m.cents_error, m.onset_cents) = (None, None);
                (m.sound, m.held_s) = (Some(sound.into()), Some(held));
                write(t, "s-z");
            }
        }
    }
}

/// A fourth session of probes: face tension (brows rise with the pitch on plain sirens, not with
/// the relaxed-face cue) and pitch (45 cents off with or without the live line).
fn probes(root: &std::path::Path) {
    let started = at("2026-12-04T19:05:12+01:00[+01:00]");
    let mut log = SessionLog::new(root.to_path_buf(), "p00004", &started, "0.1.0", 48_000).with_style("pop");
    let mut i = 0;
    for (problem, arm, drill) in [
        ("face-tension", "plain", "siren"),
        ("face-tension", "helped", "siren"),
        ("inaccurate-pitch", "plain", "pitch-match"),
        ("inaccurate-pitch", "helped", "pitch-match"),
    ] {
        for _ in 0..3 {
            i += 1;
            let mut t = take(i);
            t.summary.drill_id = drill.into();
            t.detail.drill_id = drill.into();
            let m = &mut t.summary.summary;
            if drill == "siren" {
                (m.cents_error, m.onset_cents) = (None, None);
                m.brow_raise_vs_pitch_r = Some(if arm == "plain" { 0.6 } else { 0.1 });
            } else {
                m.cents_error = Some(if arm == "plain" { 45.0 } else { 44.0 });
                m.onset_cents = None;
            }
            t.summary.probe = Some(ProbeRecord { problem: problem.into(), arm: arm.into() });
            log.write_take(t, None).unwrap();
        }
    }
}

#[test]
fn probes_raise_or_lower_the_confidence() {
    let root = temp_root("problems-probes");
    sessions(&root, "pop");
    probes(&root);
    let (all, _) = digest::load_sessions(&root);
    let r = digest::problems(&root, &all, &Since::parse("30d").unwrap(), 1_797_000_000);
    std::fs::remove_dir_all(root).unwrap();
    let get = |id: &str| r.problems.iter().find(|p| p.id == id).unwrap();
    // The relaxed face took the brow rise away: tension is real and responds, up from medium.
    let face = get("face-tension");
    let pr = face.probe_result.as_ref().unwrap();
    assert_eq!((pr.plain, pr.helped, pr.verdict.as_str()), (0.6, 0.1, "helped"), "{face:#?}");
    assert_eq!(face.confidence, "high");
    assert!(
        face.evidence
            .last()
            .unwrap()
            .starts_with("probe: brow or chin vs. pitch r 0.1 with help vs. 0.6 without")
    );
    // The live line changed nothing: down from high.
    let pitch = get("inaccurate-pitch");
    assert_eq!(pitch.probe_result.as_ref().unwrap().verdict, "no-change");
    assert_eq!(pitch.confidence, "medium");
    assert!(r.problems.iter().all(|p| vc_log::problems::IDS.contains(&p.id.as_str())));
}

fn report(style: &str) -> digest::ProblemReport {
    let root = temp_root(&format!("problems-{style}"));
    sessions(&root, style);
    let (all, _) = digest::load_sessions(&root);
    let r = digest::problems(&root, &all, &Since::parse("30d").unwrap(), 1_797_000_000);
    std::fs::remove_dir_all(root).unwrap();
    r
}

#[test]
fn fixture_sessions_give_the_expected_problems_in_order() {
    let r = report("pop");
    assert_eq!((r.sessions, r.style.as_str()), (3, "pop"));
    let found: Vec<(&str, &str)> =
        r.problems.iter().map(|p| (p.id.as_str(), p.confidence.as_str())).collect();
    assert_eq!(
        found,
        [
            ("scooping", "high"),
            ("inaccurate-pitch", "high"),
            ("face-tension", "medium"),
            ("weak-breath", "low")
        ],
        "{r:#?}"
    );
    let get = |id: &str| r.problems.iter().find(|p| p.id == id).unwrap();
    assert!(get("inaccurate-pitch").evidence[0].contains("median error 45 cents over 18 takes"), "{r:#?}");
    assert!(
        get("scooping").evidence[0].contains("100% of 18 onsets start more than 80 cents below"),
        "{r:#?}"
    );
    assert!(
        get("face-tension").evidence[0].contains("the brows rise with the pitch (r = 0.60 over 12"),
        "{r:#?}"
    );
    assert!(get("weak-breath").evidence[0].contains("s/z ratio 1.8"), "{r:#?}");
    assert_eq!(get("face-tension").probe.as_deref(), Some("relaxed-face"));
    let text = digest::render_problems(&r);
    assert!(text.contains("1. Scooping into notes (scooping): high confidence"), "{text}");
    assert!(text.contains("Probe: `live-line`. Drills: pitch-match, sustain."), "{text}");
}

#[test]
fn the_style_sets_the_tolerances() {
    // R&B allows slides up to 150 cents: no scooping. Classical allows only ±20 cents of error.
    let rnb = report("rnb");
    assert!(rnb.problems.iter().all(|p| p.id != "scooping"), "{rnb:#?}");
    let classical = report("classical");
    let pitch = classical.problems.iter().find(|p| p.id == "inaccurate-pitch").unwrap();
    assert!(pitch.evidence[0].contains("±20"), "{pitch:#?}");
    assert_eq!(pitch.strength, 1.0);
}

/// Two sessions of six phrases each: loudness moving only 3 dB, and long notes whose vibrato comes
/// 1.2 s in or not at all.
fn phrases(root: &std::path::Path, style: &str) {
    for day in 1..=2 {
        let started = at(&format!("2026-12-{day:02}T19:05:12+01:00[+01:00]"));
        let mut log = SessionLog::new(root.to_path_buf(), &format!("f{day:05}"), &started, "0.1.0", 48_000)
            .with_style(style);
        for i in 1..=6 {
            let mut t = take(i);
            t.summary.drill_id = "phrase".into();
            t.detail.drill_id = "phrase".into();
            let m = &mut t.summary.summary;
            (m.cents_error, m.onset_cents) = (None, None);
            m.dynamic_range_db = Some(3.0);
            let note = |vibrato: Option<f64>| {
                serde_json::json!({"start_s": 1.0, "dur_s": 1.6, "pitch": {"note": "A3", "hz": 220.0, "midi": 57.0},
                    "onset_cents": null, "long": true,
                    "vibrato": vibrato.map(|s| serde_json::json!({"onset_s": s, "rate_hz": 5.5, "extent_cents": 40.0}))})
            };
            t.detail.expression = Some(
                serde_json::from_value(serde_json::json!({
                    "analysis_version": 1, "span_s": 4.0,
                    "notes": [note(Some(1.2)), note(None)],
                    "slides": {"count": 0, "median_speed": null, "median_s": null, "scoops": 0},
                    "loudness": {"range_db": 3.0, "peak_at": 0.5, "rise_db_per_s": 1.0, "fall_db_per_s": 1.0, "swells": 0},
                    "timing": {"median_note_s": 1.6, "longest_note_s": 1.6, "gaps": 1, "median_gap_s": 0.3, "voiced_share": 0.8}
                }))
                .unwrap(),
            );
            log.write_take(t, None).unwrap();
        }
    }
}

#[test]
fn flat_phrases_and_late_vibrato_are_found_for_styles_that_want_it() {
    let found = |style: &str| {
        let root = temp_root(&format!("problems-phrases-{style}"));
        phrases(&root, style);
        let (all, _) = digest::load_sessions(&root);
        let r = digest::problems(&root, &all, &Since::parse("30d").unwrap(), 1_797_000_000);
        std::fs::remove_dir_all(root).unwrap();
        r
    };
    let classical = found("classical");
    let get = |r: &digest::ProblemReport, id: &str| r.problems.iter().find(|p| p.id == id).cloned();
    let flat = get(&classical, "flat-dynamics").expect("flat dynamics");
    assert!(flat.evidence[0].contains("loudness moves only 3.0 dB (median of 12 takes"), "{flat:#?}");
    let late = get(&classical, "late-vibrato").expect("late vibrato");
    assert!(late.evidence.iter().any(|e| e.contains("vibrato sets in 1.2 s")), "{late:#?}");
    assert!(!late.evidence.iter().any(|e| e.starts_with("vibrato on")), "half the notes have vibrato");
    // Optional vibrato (pop): only "very late" counts, and 1.2 s is; rare (belt): never.
    assert!(get(&found("pop"), "late-vibrato").is_some());
    let belt_style =
        vc_log::styles::all().iter().find(|s| s.vibrato == "rare").map(|s| s.id.clone()).unwrap();
    assert!(get(&found(&belt_style), "late-vibrato").is_none());
    assert!(get(&found(&belt_style), "flat-dynamics").is_some());
}
