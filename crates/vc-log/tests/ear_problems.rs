//! Ear problem rules (P5-11): fixture sessions give the expected ear problems with their evidence,
//! and the digest gets an ear section.

mod common;

use common::*;
use vc_log::digest::{self, Since};
use vc_log::*;

fn ear_take(drill: &str, f: impl FnOnce(&mut TakeRecord)) -> TakeRecord {
    let mut t = take(0);
    t.summary.drill_id = drill.into();
    t.detail.drill_id = drill.into();
    let m = &mut t.summary.summary;
    (m.cents_error, m.onset_cents) = (None, None);
    t.detail.notes.clear();
    f(&mut t);
    t
}

/// Three sessions of a singer who hears well (ear check 15 cents) but sings fifths 45 cents narrow,
/// and keeps short tunes but loses half of the long ones (in tune).
fn mapping_sessions(root: &std::path::Path) {
    for day in 1..=3 {
        let started = at(&format!("2026-12-{day:02}T19:05:12+01:00[+01:00]"));
        let mut log = SessionLog::new(root.to_path_buf(), &format!("m{day:05}"), &started, "0.1.0", 48_000)
            .with_style("pop");
        let mut takes = vec![ear_take("pitch-discrimination", |t| {
            t.summary.summary.discrimination_cents = Some(15.0);
            t.summary.summary.outcome = "done".into();
        })];
        for k in 0..5 {
            takes.push(ear_take("interval-echo", |t| {
                let up = k % 2 == 0;
                t.summary.items =
                    vec![ItemResult { item: if up { "P5 up" } else { "P5 down" }.into(), right: false }];
                // Narrow: an up fifth comes out low, a down fifth comes out high.
                t.summary.summary.interval_error_cents = Some(if up { -45.0 } else { 45.0 });
                t.summary.summary.outcome = "miss".into();
            }));
        }
        for (length, kept) in [(4, 4), (4, 4), (6, 3), (6, 3)] {
            takes.push(ear_take("melody-echo", |t| {
                let m = &mut t.summary.summary;
                (m.notes_expected, m.notes_kept) = (Some(length), Some(kept));
                m.interval_error_cents = Some(10.0);
                m.outcome = if kept == length { "hit" } else { "miss" }.into();
            }));
        }
        for (i, mut t) in takes.into_iter().enumerate() {
            t.summary.index = i as u32 + 1;
            t.detail.index = i as u32 + 1;
            log.write_take(t, None).unwrap();
        }
    }
}

/// Two sessions of a singer with a coarse ear check (60 cents) who gets half of the two-answer
/// chord questions wrong.
fn hearing_sessions(root: &std::path::Path) {
    for day in 1..=2 {
        let started = at(&format!("2026-12-{day:02}T19:05:12+01:00[+01:00]"));
        let mut log = SessionLog::new(root.to_path_buf(), &format!("h{day:05}"), &started, "0.1.0", 48_000)
            .with_style("pop");
        let check = ear_take("pitch-discrimination", |t| {
            t.summary.summary.discrimination_cents = Some(60.0);
            t.summary.summary.outcome = "done".into();
            t.summary.index = 1;
            t.detail.index = 1;
        });
        log.write_take(check, None).unwrap();
        let quiz = ear_take("chord-quality", |t| {
            let trials: Vec<QuizTrial> = (0..12)
                .map(|k| QuizTrial {
                    asked: "major".into(),
                    answered: if k % 2 == 0 { "major" } else { "minor" }.into(),
                    set: vec!["major".into(), "minor".into()],
                    base_midi: 48,
                    correct: k % 2 == 0,
                })
                .collect();
            t.summary.items =
                trials.iter().map(|q| ItemResult { item: q.asked.clone(), right: q.correct }).collect();
            t.detail.quiz = Some(QuizRecord {
                family: "chord-quality".into(),
                final_set: vec!["major".into(), "minor".into()],
                trials,
            });
            t.summary.summary.outcome = "done".into();
            t.summary.index = 2;
            t.detail.index = 2;
        });
        log.write_take(quiz, None).unwrap();
    }
}

fn report(name: &str, write: fn(&std::path::Path)) -> (digest::ProblemReport, digest::Digest) {
    let root = temp_root(name);
    write(&root);
    let (all, _) = digest::load_sessions(&root);
    let now_s = all.last().unwrap().start_s + 3600;
    let since = Since::parse("14d").unwrap();
    let r = digest::problems(&root, &all, &since, now_s);
    let d = digest::build(&all, &since, now_s, "2026-12-04T10:00:00+01:00", &[]);
    let d = digest::with_ear(d, &root, &all, &since, now_s, jiff::civil::date(2026, 12, 4));
    std::fs::remove_dir_all(&root).ok();
    (r, d)
}

#[test]
fn hearing_well_but_singing_off_is_a_mapping_problem() {
    let (r, d) = report("ear-mapping", mapping_sessions);
    let ids: Vec<&str> = r.problems.iter().map(|p| p.id.as_str()).collect();
    assert!(ids.contains(&"pitch-mapping") && ids.contains(&"interval-size"), "{ids:?}");
    assert!(ids.contains(&"melody-memory"), "{ids:?}");
    assert!(!ids.contains(&"pitch-hearing"), "{ids:?}");
    let get = |id: &str| r.problems.iter().find(|p| p.id == id).unwrap();
    let mapping = get("pitch-mapping");
    assert!(mapping.evidence[0].contains("hear differences of 15 cents"), "{:?}", mapping.evidence);
    assert!(
        mapping.evidence[1].contains("steps off by a median 45 cents over 27 takes"),
        "{:?}",
        mapping.evidence
    );
    assert_eq!(mapping.probe.as_deref(), Some("live-line"));
    let size = get("interval-size");
    assert_eq!(
        size.evidence,
        ["fifths and wider sung a median 45 cents too narrow (compressed), 100% of 15 takes the same way"]
    );
    assert_eq!((size.takes, size.confidence.as_str()), (15, "medium"));
    let memory = get("melody-memory");
    assert!(
        memory.evidence[0].contains(
            "100% of the notes kept in tunes of up to 4 notes (6 takes), 50% in tunes of 5 or more (6 takes)"
        ),
        "{:?}",
        memory.evidence
    );
    let ear = d.ear.as_ref().expect("an ear section");
    assert_eq!((ear.discrimination_cents, ear.discrimination_checks), (Some(15.0), 3));
    let items: Vec<(&str, u32, Option<f64>)> =
        ear.intervals.iter().map(|i| (i.item.as_str(), i.takes, i.size_error_cents)).collect();
    assert_eq!(items, [("P5 up", 9, Some(-45.0)), ("P5 down", 6, Some(-45.0))]);
    let lengths: Vec<(u32, f64)> = ear.melodies.iter().map(|m| (m.length, m.kept_pct)).collect();
    assert_eq!(lengths, [(4, 100.0), (6, 50.0)]);
    let text = digest::render(&d);
    assert!(text.contains("P5 up    9 takes, 0% hits, 45 cents too narrow"), "{text}");
    assert!(text.contains("melody of 6: 6 takes, 50% of notes kept"), "{text}");
}

#[test]
fn a_coarse_ear_check_and_a_failed_easy_quiz_are_a_hearing_problem() {
    let (r, d) = report("ear-hearing", hearing_sessions);
    let ids: Vec<&str> = r.problems.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["pitch-hearing"]);
    let p = &r.problems[0];
    assert_eq!(p.evidence.len(), 2, "{:?}", p.evidence);
    assert!(p.evidence[0].starts_with("ear check: told notes apart only from 60 cents (median of 2)"));
    assert!(p.evidence[1].starts_with("chord-quality: 50% right over 24 questions"));
    assert_eq!(p.takes, 4);
    let q = &d.ear.unwrap().quizzes[0];
    assert_eq!((q.family.as_str(), q.questions, q.accuracy_pct), ("chord-quality", 24, 50.0));
    assert_eq!(q.current_set, ["major", "minor"]);
}

/// The mapping singer, then an `imagine-first` probe on six-note tunes: half the notes lost when
/// singing straight back, none after hearing the tune again in the head.
fn memory_probe_sessions(root: &std::path::Path) {
    mapping_sessions(root);
    let started = at("2026-12-04T09:05:12+01:00[+01:00]");
    let mut log = SessionLog::new(root.to_path_buf(), "p00004", &started, "0.1.0", 48_000).with_style("pop");
    for (i, (arm, kept)) in [("plain", 3), ("plain", 3), ("helped", 6), ("helped", 6)].into_iter().enumerate()
    {
        let mut t = ear_take("melody-echo", |t| {
            let m = &mut t.summary.summary;
            (m.notes_expected, m.notes_kept) = (Some(6), Some(kept));
            m.interval_error_cents = Some(10.0);
            m.outcome = if kept == 6 { "hit" } else { "miss" }.into();
            t.summary.probe = Some(ProbeRecord { problem: "melody-memory".into(), arm: arm.into() });
        });
        t.summary.index = i as u32 + 1;
        t.detail.index = i as u32 + 1;
        log.write_take(t, None).unwrap();
    }
}

#[test]
fn imagining_the_tune_first_is_the_probe_for_melody_memory() {
    let (r, _) = report("ear-memory-probe", memory_probe_sessions);
    let memory = r.problems.iter().find(|p| p.id == "melody-memory").expect("melody memory");
    assert_eq!(memory.probe.as_deref(), Some("imagine-first"));
    let p = memory.probe_result.as_ref().expect("the probe is compared");
    assert_eq!((p.measure.as_str(), p.plain, p.helped), ("% of the tune's notes lost", 50.0, 0.0));
    assert_eq!(p.verdict, "helped");
}

/// A singer who hears well and sings every step right, but starts each echo about 70 cents below
/// the note just heard.
fn low_start_sessions(root: &std::path::Path) {
    for day in 1..=2 {
        let started = at(&format!("2026-12-{day:02}T19:05:12+01:00[+01:00]"));
        let mut log = SessionLog::new(root.to_path_buf(), &format!("s{day:05}"), &started, "0.1.0", 48_000)
            .with_style("pop");
        let mut takes = vec![ear_take("pitch-discrimination", |t| {
            t.summary.summary.discrimination_cents = Some(15.0);
            t.summary.summary.outcome = "done".into();
        })];
        for _ in 0..4 {
            takes.push(ear_take("interval-echo", |t| {
                t.summary.items = vec![ItemResult { item: "M3 up".into(), right: true }];
                let m = &mut t.summary.summary;
                (m.interval_error_cents, m.start_cents) = (Some(5.0), Some(-70.0));
                m.outcome = "miss".into();
            }));
        }
        for (i, mut t) in takes.into_iter().enumerate() {
            t.summary.index = i as u32 + 1;
            t.detail.index = i as u32 + 1;
            log.write_take(t, None).unwrap();
        }
    }
}

#[test]
fn echoes_that_start_far_from_the_note_heard_are_a_mapping_problem() {
    let (r, _) = report("ear-low-start", low_start_sessions);
    let mapping = r.problems.iter().find(|p| p.id == "pitch-mapping").expect("pitch mapping");
    assert!(
        mapping
            .evidence
            .iter()
            .any(|e| e.contains("the first note a median 70 cents from the note just heard, over 8 takes")),
        "{:?}",
        mapping.evidence
    );
    assert_eq!(mapping.takes, 8);
}
