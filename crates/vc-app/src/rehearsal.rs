//! Headless rehearsal of the ear battery (P5-14): the app's own drill view runs `vcoach battery
//! --ear --headphones` block by block with a simulated singer and listener, the takes are logged
//! exactly as the app logs them, and the digest, the problems and the ear items are read back from
//! those files. No audio device is opened and nothing is played.
//!
//! The simulated singer is built on the user's real profile from the phase 2 battery: single notes
//! fine, every take started about 60 cents flat, fifths sung 45 cents small, and melodies of five
//! or more notes losing their last notes. The listener hears down to 20 cents and names 9 of 12
//! intervals.
//!
//! Set `VC_REHEARSAL_DIR=<x>/vocal-coach` to keep the session files, then read them with
//! `XDG_DATA_HOME=<x> vcoach digest` (or hand them to a fresh coaching agent); by default they go
//! to a temporary folder that is removed. The test never touches the real data folder.

use super::*;
use vc_drills::battery::{BatteryNotes, ear_plan_json};
use vc_log::{SessionLog, TakeRecord, digest};

/// Where every take starts, in semitones off the asked notes.
const START_OFFSET: f32 = -0.6;
/// How much smaller than asked the singer makes intervals of a fifth and wider, semitones.
const WIDE_SHRINK: f32 = 0.45;
/// Melodies longer than this lose their extra notes.
const NOTES_KEPT: usize = 4;
/// Intervals named right in the quiz, out of 12.
const QUIZ_RIGHT: usize = 9;

/// The pitch the singer sings `t` seconds into the turn (MIDI), or `None` when silent.
fn sung(task: &Task, t: f32) -> Option<f32> {
    let (notes, note_s) = match task {
        Task::Melody { notes, note_s, .. } => (notes.as_slice(), *note_s),
        Task::Drone { notes, note_s, .. } => (notes.as_slice(), *note_s),
        Task::Single { target } => return (t < 1.2).then_some(target + START_OFFSET),
        _ => return None,
    };
    let kept = if matches!(task, Task::Melody { .. }) { notes.len().min(NOTES_KEPT) } else { notes.len() };
    let i = (t / note_s) as usize;
    if i >= kept {
        return None;
    }
    let mut m = notes[i];
    // A wide step lands short of its target: every later note keeps the smaller step.
    for w in notes[..=i].windows(2) {
        let step = w[1] - w[0];
        if step.abs() >= 7.0 {
            m -= step.signum() * WIDE_SHRINK;
        }
    }
    let drone = matches!(task, Task::Drone { .. });
    Some(m + if drone { 0.0 } else { START_OFFSET })
}

/// One analyzed frame every 10 ms, with a small steady wobble on voiced frames.
fn frame(t: f64, midi: Option<f32>) -> Frame {
    let wobble = 0.04 * (t * 2.0 * std::f64::consts::PI * 5.0).sin() as f32;
    Frame {
        t,
        f0_hz: midi.map(|m| 440.0 * 2f32.powf((m + wobble - 69.0) / 12.0)),
        clarity: if midi.is_some() { 0.92 } else { 0.1 },
        level_dbfs: if midi.is_some() { -18.0 } else { -55.0 },
    }
}

/// Runs the ear battery through the drill view and returns every take as the app would log it.
fn run_battery(plan: Plan) -> (String, Vec<TakeRecord>) {
    let mut engine = Engine::offline();
    let mut v = DrillView::new();
    let plan_id = plan.plan_id.clone();
    let blocks = plan.blocks.len();
    let mut now = 0.0;
    v.start_plan(plan, 0, now, &mut engine);
    let mut records = Vec::new();
    let mut sing_from: Option<f64> = None;
    let log = |v: &mut DrillView, records: &mut Vec<TakeRecord>| {
        for o in v.drain_output() {
            let i = records.len() as u32 + 1;
            match o {
                DrillOutput::Take(t) => {
                    records.push(crate::record::take_record(i, "rehearsal", &t, &[], None))
                }
                DrillOutput::Ear(f) => records.push(crate::ear::take_record(i, "rehearsal", &f)),
                DrillOutput::Quiz(f) => records.push(crate::quiz::take_record(i, "rehearsal", &f)),
                _ => {}
            }
        }
    };
    loop {
        assert!(now < 1800.0, "the battery does not finish: {:?}", v.plan.as_ref().map(|p| &p.done));
        let action = match &mut v.state {
            State::Listen { card, range, finished } => {
                if !*finished {
                    match card.as_mut() {
                        ListenCard::Ear(e) => e.answer_all(*range),
                        ListenCard::Quiz(q) => q.answer_all(*range, QUIZ_RIGHT),
                    }
                    v.collect_listen();
                }
                now += 30.0;
                Some(v.next_block().map_or(Action::Close, |_| Action::NextBlock))
            }
            State::Running(r) if r.stage == Stage::Done && r.result.is_some() => {
                sing_from = None;
                Some(Action::Next)
            }
            State::Running(r) => {
                now += 0.01;
                if r.stage == Stage::Sing && sing_from.is_none() {
                    sing_from = Some(now);
                }
                let midi = sing_from.and_then(|from| sung(&r.task, (now - from) as f32));
                v.feed(&[frame(now, midi)]);
                v.update(now, &mut engine);
                None
            }
            State::Summary { .. } => Some(v.next_block().map_or(Action::Close, |_| Action::NextBlock)),
            State::Closed | State::Setup => break,
        };
        v.act(action, now, &mut engine);
        log(&mut v, &mut records);
    }
    let done = v.plan.as_ref().map(|p| p.done.clone()).unwrap_or_default();
    assert_eq!(done, vec![true; blocks], "every block of the battery runs to its end");
    (plan_id, records)
}

#[test]
fn the_ear_battery_runs_in_the_app_and_its_logs_read_back() {
    let today = vc_log::ear::today();
    let started = jiff::ZonedDateTime::now();
    let text = ear_plan_json(
        BatteryNotes::from_range(Some((43.0, 54.0))),
        true,
        &today.to_string(),
        &started.timestamp().to_string(),
    );
    let plan = vc_drills::plan::parse(&text).unwrap();
    let (plan_id, records) = run_battery(plan);

    // Every block's takes are there, in plan order.
    let per_drill = |id: &str| records.iter().filter(|r| r.summary.drill_id == id).count();
    assert_eq!(per_drill("pitch-discrimination"), 1);
    assert_eq!(per_drill("interval-echo"), 10);
    assert_eq!(per_drill("melody-echo"), 6);
    assert_eq!(per_drill("interval-names"), 1);
    assert_eq!(per_drill("drone"), 3);
    let blocks: Vec<u32> = records.iter().filter_map(|r| r.summary.plan_block).collect();
    assert!(blocks.windows(2).all(|w| w[0] <= w[1]), "{blocks:?}");
    assert_eq!(records.len(), blocks.len(), "every take carries its plan block");

    // The session goes to disk the way the app writes it.
    let keep = std::env::var_os("VC_REHEARSAL_DIR").map(std::path::PathBuf::from);
    let root = keep
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join(format!("vc-rehearsal-{}", std::process::id())));
    let mut log = SessionLog::new(root.clone(), "rehears", &started, env!("CARGO_PKG_VERSION"), 48_000);
    log.update(|s| s.plan_id = Some(plan_id)).unwrap();
    for r in records {
        log.write_take(r, None).unwrap();
    }
    log.finish(&jiff::ZonedDateTime::now()).unwrap();

    // What `vcoach digest`, `vcoach ear` and `vcoach problems` read from it.
    let (all, skipped) = digest::load_sessions(&root);
    assert!(skipped.is_empty(), "{skipped:?}");
    let since = digest::Since::parse("7d").unwrap();
    let (now_s, now) = digest::now();
    let d = digest::build(&all, &since, now_s, &now, &skipped);
    let d = digest::with_ear(d, &root, &all, &since, now_s, today);
    let report = digest::problems(&root, &all, &since, now_s);
    let states = vc_log::ear::states(&vc_log::ear::attempts(&all), today);
    println!("{}", digest::render(&d));
    println!("{}", vc_log::ear::render(&states, today));
    println!("{}", digest::render_problems(&report));

    let ear = d.ear.as_ref().expect("the digest has an ear section");
    assert!(ear.discrimination_cents.is_some(), "{ear:#?}");
    assert_eq!(ear.melodies.len(), 4, "{ear:#?}");
    assert_eq!(ear.intervals.len(), 10, "each interval and direction sung once: {ear:#?}");
    assert!(!ear.drone.is_empty(), "{ear:#?}");
    assert!(!states.is_empty(), "every ear take records its items");
    for family in ["interval-echo", "melody-echo", "interval-names", "drone"] {
        assert!(states.iter().any(|s| s.family == family), "no {family} items: {states:#?}");
    }
    let found: Vec<&str> = report.problems.iter().map(|p| p.id.as_str()).collect();
    // Fifths 45 cents small, with hearing intact: the singer's mapping, not the ear.
    assert!(found.contains(&"interval-size"), "{found:?}");
    // Long tunes lose notes while the kept ones stay in tune: memory.
    assert!(found.contains(&"melody-memory"), "{found:?}");
    // Hearing is fine (20 cents, intervals named well); steps are right apart from the wide ones.
    assert!(!found.contains(&"pitch-hearing"), "{found:?}");
    assert!(!found.contains(&"pitch-mapping"), "{found:?}");
    if keep.is_none() {
        let _ = std::fs::remove_dir_all(&root);
    }
}
