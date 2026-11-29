//! A valid plan runs end to end: every block's drill, set up from the plan, goes through all its
//! takes with a (synthetic) singer who sings what is asked.

use vc_drills::plan;
use vc_drills::{Drill, DrillEvent, Outcome, Stage, TakeEvent, TakeResult, Task};
use vc_dsp::notes::PitchPoint;

const PLAN: &str = r#"{
  "schema_version": 1, "plan_id": "plan-2026-12-03", "written_by": "coach-skill",
  "written_at": "2026-12-02T21:00:00+01:00", "focus": "Open the mouth more on rising notes",
  "blocks": [
    {"drill_id": "siren", "reps": 3, "params": {"low": "A2", "high": "E4"},
     "cue": {"type": "imagery", "text": "Let the jaw fall like a yawn as you go up"}},
    {"drill_id": "pitch-match", "reps": 4, "params": {"low": "C3", "high": "G3", "tolerance_cents": 30},
     "feedback_level": "after-take"},
    {"drill_id": "five-note-scale", "reps": 2, "feedback_level": "summary", "params": {"summary_every": 2}}
  ]
}"#;

/// What the singer sings `t` seconds into the turn, and for how long they sing.
fn sung(task: &Task, t: f64) -> Option<f32> {
    let t = t as f32;
    match task {
        Task::Single { target } | Task::Model { target, .. } => (t < 1.0).then_some(*target),
        Task::Scale { notes } => notes.get((t / 0.45) as usize).copied(),
        Task::Melody { notes, note_s, .. } | Task::Drone { notes, note_s, .. } => {
            notes.get((t / note_s) as usize).copied()
        }
        Task::Siren { low, top } => (t < 3.0).then(|| {
            let x = if t < 1.5 { t / 1.5 } else { 2.0 - t / 1.5 };
            low + (top - low) * x
        }),
        Task::Sustain { target } | Task::Messa { target } => (t < 3.5).then_some(*target),
        Task::Vowels { target, vowels, each_s } => (t < vowels.len() as f32 * each_s).then_some(*target),
        Task::Hiss { .. } => None,
    }
}

fn run_block(b: &plan::Block) -> Vec<TakeResult> {
    let def = vc_drills::def::find(&b.drill_id).unwrap();
    let mut d = Drill::new(def, b.params, 0.0, 7);
    let mut now = 0.0;
    let mut pending = d.next_take(now);
    let (mut task, mut sing_from) = (None, None);
    let mut results = Vec::new();
    loop {
        while !pending.is_empty() {
            let mut scored = false;
            for e in std::mem::take(&mut pending) {
                match e {
                    DrillEvent::TakeStarted { task: t, .. } => task = Some(t),
                    DrillEvent::Take(TakeEvent::Stage(Stage::Sing)) => sing_from = Some(now),
                    DrillEvent::Take(TakeEvent::Scored(r)) => {
                        results.push(r);
                        sing_from = None;
                        scored = true;
                    }
                    _ => {}
                }
            }
            if scored && !d.is_finished() {
                pending = d.next_take(now);
            }
        }
        if d.is_finished() {
            return results;
        }
        assert!(now < 600.0, "block {} does not finish", b.drill_id);
        now += 0.01;
        let midi = match (&task, sing_from) {
            (Some(t), Some(from)) => sung(t, now - from),
            _ => None,
        };
        d.push(&[PitchPoint { t: now, midi }]);
        pending = d.tick(now);
    }
}

#[test]
fn a_valid_plan_runs_every_block_to_the_end() {
    let p = plan::parse(PLAN).unwrap();
    for b in &p.blocks {
        let results = run_block(b);
        assert_eq!(results.len() as u32, b.params.reps, "{}", b.drill_id);
        let hits = results.iter().filter(|r| r.outcome == Outcome::Hit).count();
        assert!(hits as u32 >= b.params.reps - 1, "{}: {results:#?}", b.drill_id);
    }
}

#[test]
fn the_battery_runs_every_block_to_the_end() {
    use vc_drills::battery::{BatteryNotes, plan_json};
    let text = plan_json(
        BatteryNotes::from_range(Some((44.0, 57.0))),
        true,
        "2026-12-01",
        "2026-12-01T09:00:00+01:00",
    );
    let p = plan::parse(&text).unwrap();
    for b in &p.blocks {
        // Pitch only (no loudness frames): every take still ends and is scored.
        let results = run_block(b);
        assert_eq!(results.len() as u32, b.params.reps, "{}", b.drill_id);
    }
}
