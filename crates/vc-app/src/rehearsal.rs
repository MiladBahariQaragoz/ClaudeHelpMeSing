//! Headless rehearsal of the ear battery (P5-14): the app's own drill view runs `vcoach battery
//! --ear --headphones` block by block with a simulated singer and listener, the takes are logged
//! exactly as the app logs them, and the digest, the problems and the ear items are read back from
//! those files. No audio device is opened and nothing is played.
//!
//! The simulated singer is built on the user's real profile from the phase 2 battery: single notes
//! fine, every take started about 60 cents flat (too far from the note heard, so echoes miss),
//! fifths sung 45 cents small, and melodies of five or more notes losing their last notes. The
//! listener hears down to 20 cents and names 9 of 12 intervals.
//!
//! Set `VC_REHEARSAL_DIR=<x>/vocal-coach` to keep the session files, then read them with
//! `XDG_DATA_HOME=<x> vcoach digest` (or hand them to a fresh coaching agent); by default they go
//! to a temporary folder that is removed. Nothing is written to the real data folder (blocks with
//! due items only read it).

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
        Task::Scale { notes } => (notes.as_slice(), 0.45),
        Task::Single { target } | Task::Model { target, .. } => {
            return (t < 1.2).then_some(target + START_OFFSET);
        }
        Task::Sustain { target } | Task::Messa { target } | Task::Contrast { target, .. } => {
            return (t < 3.5).then_some(*target);
        }
        Task::Vowels { target, vowels, each_s } => {
            return (t < vowels.len() as f32 * each_s).then_some(*target);
        }
        Task::Siren { low, top } => {
            return (t < 3.0).then(|| low + (top - low) * if t < 1.5 { t / 1.5 } else { 2.0 - t / 1.5 });
        }
        Task::Hiss { .. } | Task::Phrase { .. } => return None,
        // Sings the line in time, starting flat like every take.
        Task::Song { section } => {
            return section
                .notes
                .iter()
                .find(|n| t >= n.start_s && t < n.start_s + n.dur_s - 0.06)
                .map(|n| n.midi + START_OFFSET);
        }
        // Copies the reference note for note, starting flat like every take.
        Task::Imitate { reference } => {
            let k = ((t * 100.0) as usize).min(reference.frames.len().saturating_sub(1));
            return reference.frames.get(k).and_then(|f| f.midi).map(|m| m + START_OFFSET);
        }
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

/// One analyzed frame every 10 ms at `level` dBFS, with a small steady wobble on voiced frames.
fn frame(t: f64, midi: Option<f32>, level: f32) -> Frame {
    let wobble = 0.04 * (t * 2.0 * std::f64::consts::PI * 5.0).sin() as f32;
    Frame {
        t,
        f0_hz: midi.map(|m| 440.0 * 2f32.powf((m + wobble - 69.0) / 12.0)),
        clarity: if midi.is_some() { 0.92 } else { 0.1 },
        level_dbfs: if midi.is_some() { level } else { -55.0 },
    }
}

/// Runs a plan through the drill view, block by block as the singer would with the space bar, and
/// returns every take as the app would log it.
fn run_plan(plan: Plan) -> (String, Vec<TakeRecord>) {
    run_plan_with(plan, None, |r, _, t| (t.and_then(|t| sung(&r.task, t)), -18.0))
}

/// [`run_plan`] with references read from `data_root` and the mic given by `voice`: for the take
/// in progress, the time, and the seconds into the singer's turn (`None` before it), the pitch the
/// tracker follows and the level.
fn run_plan_with(
    plan: Plan,
    data_root: Option<std::path::PathBuf>,
    mut voice: impl FnMut(&Running, f64, Option<f32>) -> (Option<f32>, f32),
) -> (String, Vec<TakeRecord>) {
    let mut engine = Engine::offline();
    let mut v = DrillView::new();
    v.data_root = data_root;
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
        assert!(now < 1800.0, "the plan does not finish: {:?}", v.plan.as_ref().map(|p| &p.done));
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
                let (midi, level) = voice(r, now, sing_from.map(|from| (now - from) as f32));
                v.feed(&[frame(now, midi, level)]);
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
    assert_eq!(done, vec![true; blocks], "every block of the plan runs to its end");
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
    let (plan_id, records) = run_plan(plan);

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
    // Hearing is fine (20 cents, intervals named well), but every echo starts 60 cents below the
    // note just heard: turning what is heard into the voice.
    assert!(!found.contains(&"pitch-hearing"), "{found:?}");
    assert!(found.contains(&"pitch-mapping"), "{found:?}");
    if keep.is_none() {
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn the_skill_example_ear_plan_runs_in_the_app() {
    let text = include_str!("../../../skill/vocal-coach/references/example-ear-plan.json");
    let plan = vc_drills::plan::parse(text).unwrap();
    let (_, records) = run_plan(plan.clone());
    let reps: u32 = plan.blocks.iter().map(|b| if b.listen.is_some() { 1 } else { b.params.reps }).sum();
    assert_eq!(records.len() as u32, reps);
    // The imagine-first block logs its pause on every take.
    let melody: Vec<_> = records.iter().filter(|r| r.summary.drill_id == "melody-echo").collect();
    assert!(melody.iter().all(|r| r.summary.imagine_s == Some(2.0)), "{:?}", melody[0].summary);
}

/// Runs the plan in `VC_REHEARSAL_PLAN` (for example one a fresh coaching agent installed) through
/// the app and prints each take's result: `VC_REHEARSAL_PLAN=<file> cargo test -p vc-app
/// installed_plan -- --ignored --nocapture`. Blocks with due items read them from the data folder
/// (`XDG_DATA_HOME`).
#[test]
#[ignore = "runs the plan named by VC_REHEARSAL_PLAN"]
fn an_installed_plan_runs_in_the_app() {
    let path = std::env::var("VC_REHEARSAL_PLAN").expect("set VC_REHEARSAL_PLAN to a plan file");
    // Loaded as the Today card loads it: running experiments apply the day's condition.
    let crate::today::Loaded::Plan(plan) = crate::today::load(&std::fs::read_to_string(&path).unwrap())
    else {
        panic!("the plan does not load")
    };
    let (plan_id, records) = run_plan(*plan);
    println!("{plan_id}: {} takes", records.len());
    for r in &records {
        let s = &r.summary;
        println!(
            "  block {:?} {} take {}: {} {}{}",
            s.plan_block,
            s.drill_id,
            s.index,
            s.summary.outcome,
            s.items.iter().map(|i| i.item.as_str()).collect::<Vec<_>>().join(" "),
            s.experiment
                .as_ref()
                .map_or(String::new(), |x| format!(" (experiment {} {})", x.id, x.condition))
        );
    }
}

/// Phase 4 rehearsal (P4-15): a phrase block that belongs to a running experiment, an imitation of
/// a kept reference, a soft / loud / medium contrast set, and a sing-along scale whose first take
/// still hears the speakers (the echo canceller learning) while the later ones are clean. The
/// singer here sings in tune: the point is what phase 4 adds to the logs, digest and problems.
#[test]
fn the_phase_4_drills_run_in_the_app_and_their_logs_read_back() {
    let keep = std::env::var_os("VC_REHEARSAL_DIR").map(std::path::PathBuf::from);
    let root = keep
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join(format!("vc-rehearsal4-{}", std::process::id())));
    let today = vc_log::experiment::today();
    let started = jiff::ZonedDateTime::now();

    // A kept reference: C3 D3 E3 D3 C3, half a second each.
    let notes = [48.0f32, 50.0, 52.0, 50.0, 48.0];
    let mut phase = 0.0f32;
    let audio: Vec<f32> = (0..120_000)
        .map(|i| {
            let m = notes[(i / 24_000).min(4)];
            phase += std::f32::consts::TAU * 440.0 * 2f32.powf((m - 69.0) / 12.0) / 48_000.0;
            0.3 * (1..=8).map(|n| (phase * n as f32).sin() / n as f32).sum::<f32>()
        })
        .collect();
    let (now_text, stamp) = vc_log::reference::now_stamps();
    let r = vc_log::reference::Reference::new(
        format!("{stamp}_rehears_001"),
        "My scale".into(),
        "five-note-scale".into(),
        vc_log::reference::Source::Take,
        now_text,
    );
    vc_log::reference::save(&root, &r, &audio, 48_000).unwrap();

    // An experiment on the phrase: plain against a hand on the belly, started today.
    let e: vc_log::experiment::Experiment = serde_json::from_value(serde_json::json!({
        "schema_version": 1, "id": "belly-dynamics", "question": "Does a hand on the belly widen my dynamics?",
        "drill_id": "phrase", "measure": "dynamic_range_db", "days": 6, "seed": 11, "started_on": today.to_string(),
        "conditions": [{"id": "plain"}, {"id": "belly", "label": "Hand on the belly today",
                        "change": {"params": {"condition": "hand-on-belly"}}}]
    }))
    .unwrap();
    vc_log::experiment::save(&root, &e).unwrap();
    let condition = e.condition_on(today).unwrap().id.clone();

    let plan_text = serde_json::json!({
        "schema_version": 1, "plan_id": "plan-rehearsal-p4", "written_by": "rehearsal",
        "written_at": started.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string(), "focus": "Expression and sing-along",
        "blocks": [
            {"drill_id": "phrase", "reps": 2, "feedback_level": "after-take", "experiment": "belly-dynamics",
             "params": {"text": "Twinkle, twinkle, little star", "max_s": 8}},
            {"drill_id": "imitate", "reps": 2, "params": {"reference": "latest"}},
            {"drill_id": "contrast", "reps": 3, "params": {"contrast": "soft-loud"}},
            {"drill_id": "five-note-scale", "reps": 4, "params": {"along": true}}
        ]
    })
    .to_string();
    let crate::today::Loaded::Plan(plan) = crate::today::load_on(&plan_text, std::slice::from_ref(&e), today)
    else {
        panic!("the plan does not load")
    };
    assert_eq!(plan.blocks[0].experiment.as_ref().unwrap().condition.as_deref(), Some(condition.as_str()));

    let line = [57.0f32, 59.0, 61.0, 59.0, 57.0];
    let (plan_id, records) = run_plan_with(*plan, Some(root.clone()), |r, now, t| {
        match (&r.task, t) {
            // A phrase that swells by 10 dB and comes back.
            (Task::Phrase { .. }, Some(t)) if t < 4.5 => {
                (Some(line[(t / 0.9) as usize]), -26.0 + 10.0 * (std::f32::consts::PI * t / 4.5).sin())
            }
            (Task::Contrast { target, way, .. }, Some(t)) if t < 3.5 => {
                let level = match *way {
                    "soft" => -30.0,
                    "loud" => -12.0,
                    _ => -21.0,
                };
                (Some(*target), level)
            }
            (Task::Scale { notes }, Some(t)) => {
                let i = (t / 0.45) as usize;
                (notes.get(i).copied(), -18.0)
            }
            // The first sing-along take: the speakers still reach the tracker while the reference
            // plays alone (the canceller is learning the room).
            (Task::Scale { .. }, None) if r.index == 1 => {
                (r.drill.take().and_then(|k| k.reference_at(now)), -24.0)
            }
            (task, t) => (t.and_then(|t| sung(task, t)), -18.0),
        }
    });
    let per_drill = |id: &str| records.iter().filter(|r| r.summary.drill_id == id).collect::<Vec<_>>();
    assert_eq!(records.len(), 11);
    let phrases = per_drill("phrase");
    assert!(phrases.iter().all(|p| p.summary.experiment.as_ref().is_some_and(|x| x.condition == condition)));
    let scales = per_drill("five-note-scale");
    let leaks: Vec<Option<bool>> = scales.iter().map(|s| s.summary.summary.echo_leak).collect();
    assert_eq!(leaks, [Some(true), Some(false), Some(false), Some(false)]);
    assert!(
        scales[1..].iter().all(|s| s.summary.summary.outcome == "hit"),
        "{:?}",
        scales[1].summary.summary
    );
    let contrast: Vec<_> = per_drill("contrast").iter().map(|c| c.summary.summary.loudness_dbfs).collect();
    assert_eq!(contrast, [Some(-30.0), Some(-12.0), Some(-21.0)]);
    assert!(per_drill("imitate").iter().all(|i| i.summary.summary.similarity.is_some()));

    let mut log = SessionLog::new(root.clone(), "rehears", &started, env!("CARGO_PKG_VERSION"), 48_000);
    log.update(|s| s.plan_id = Some(plan_id)).unwrap();
    for r in records {
        log.write_take(r, None).unwrap();
    }
    log.finish(&jiff::ZonedDateTime::now()).unwrap();

    let (all, skipped) = digest::load_sessions(&root);
    assert!(skipped.is_empty(), "{skipped:?}");
    let since = digest::Since::parse("7d").unwrap();
    let (now_s, now) = digest::now();
    let d = digest::build(&all, &since, now_s, &now, &skipped);
    let d = digest::with_art(d, &root, &all, &since, now_s);
    let d = digest::with_experiments(d, &root, &all, today);
    let report = digest::problems(&root, &all, &since, now_s);
    println!("{}", digest::render(&d));
    println!("{}", digest::render_problems(&report));

    let art = d.art.as_ref().expect("an art section");
    let phrase = art.expression.iter().find(|x| x.drill_id == "phrase").expect("phrase expression");
    assert!(phrase.dynamic_range_db.is_some_and(|r| r >= 6.0), "{phrase:?}");
    assert!(art.expression.iter().any(|x| x.drill_id == "imitate"), "imitations are described too");
    let im = &art.imitation[0];
    assert_eq!((im.reference_name.as_str(), im.takes), ("My scale", 2));
    // The singer copies the notes 60 cents low and holds the last one to the end of the turn.
    assert!(im.last.is_some_and(|s| s >= 90.0), "{im:?}");
    assert!(im.latest_differences.iter().any(|d| d.contains("60 cents lower")), "{im:?}");
    assert!(im.latest_differences.iter().any(|d| d.starts_with("The take went on")), "{im:?}");
    let c = &art.contrast[0];
    assert_eq!((c.sets, c.separated, c.middle_between), (1, 1, 1));
    let scale = d.latest.as_ref().unwrap().drills.iter().find(|x| x.drill_id == "five-note-scale").unwrap();
    assert_eq!((scale.takes, scale.left_out, scale.hit), (4, 1, 3));
    let x = &d.experiments[0];
    let today_stats = x.conditions.iter().find(|c| c.condition == condition).unwrap();
    assert_eq!((today_stats.days, today_stats.takes), (1, 2));
    assert!(digest::render(&d).contains("Experiments:"));
    assert!(report.problems.iter().all(|p| p.id != "flat-dynamics"), "{:?}", report.problems);
    if keep.is_none() {
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn a_song_block_runs_in_the_app_and_logs_each_take_against_its_song() {
    let text = r#"{
      "schema_version": 1, "plan_id": "plan-song", "written_by": "coach-skill",
      "written_at": "2026-12-02T21:00:00+01:00", "focus": "First song",
      "blocks": [{"drill_id": "song", "reps": 2, "params": {"song": "german/haenschen-klein", "phrase": 2}},
                 {"drill_id": "song", "reps": 1,
                  "params": {"song": "german/haenschen-klein", "phrase": 1, "along": true}}]
    }"#;
    let plan = vc_drills::plan::parse(text).unwrap();
    // A singer who sings every line exactly (the shared singer starts each take flat).
    let (_, records) = run_plan_with(plan, None, |r, _, t| {
        let midi = t.and_then(|t| match &r.task {
            Task::Song { section } => section
                .notes
                .iter()
                .find(|n| t >= n.start_s && t < n.start_s + n.dur_s - 0.06)
                .map(|n| n.midi),
            _ => None,
        });
        (midi, -18.0)
    });
    assert_eq!(records.len(), 3);
    for r in &records {
        assert_eq!(r.summary.drill_id, "song");
        assert_eq!(r.summary.summary.outcome, "hit", "{:?}", r.detail.imitation);
        let im = r.detail.imitation.as_ref().expect("an imitation record");
        assert!(im.reference_id.starts_with("song:german/haenschen-klein:"), "{}", im.reference_id);
        assert!(im.reference_name.starts_with("Hänschen klein, a, phrase"), "{}", im.reference_name);
    }
    assert_eq!(records[0].detail.imitation.as_ref().unwrap().reference_id, "song:german/haenschen-klein:2");
}
