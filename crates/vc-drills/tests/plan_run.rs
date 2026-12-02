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
        Task::Sustain { target } | Task::Messa { target } | Task::Contrast { target, .. } => {
            (t < 3.5).then_some(*target)
        }
        Task::Vowels { target, vowels, each_s } => (t < vowels.len() as f32 * each_s).then_some(*target),
        Task::Hiss { .. } => None,
        // Copies the reference (C3 D3 E3 D3 C3, 0.5 s each) with the third note 40 cents flat.
        Task::Imitate { .. } => {
            let k = (t / 0.5) as usize;
            [48.0, 50.0, 52.0, 50.0, 48.0].get(k).map(|m| m - if k == 2 { 0.4 } else { 0.0 })
        }
        // Sings the line in time, with a short break for the consonant before each syllable.
        Task::Song { section } => {
            section.notes.iter().find(|n| t >= n.start_s && t < n.start_s + n.dur_s - 0.06).map(|n| n.midi)
        }
        // A free line: four notes, a breath, two more.
        Task::Phrase { .. } => match t {
            t if t < 2.0 => Some(48.0 + 2.0 * (t / 0.5).floor()),
            t if t < 2.3 => None,
            t if t < 3.5 => Some(if t < 2.9 { 55.0 } else { 52.0 }),
            _ => None,
        },
    }
}

fn run_block(b: &plan::Block) -> Vec<TakeResult> {
    let def = vc_drills::def::find(&b.drill_id).unwrap();
    let mut d = Drill::new(def, b.params, 0.0, 7).with_text(b.text.clone());
    if let Some(s) = &b.song {
        let song = vc_songs::builtin::find(&s.id).unwrap();
        let (lo, hi) = (b.params.low.midi(), b.params.high.midi());
        let section =
            vc_drills::song::section(&song, s.phrase as usize, s.phrases as usize, s.verse as usize, lo, hi);
        d = d.with_song(section.unwrap());
    }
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

#[test]
fn a_phrase_block_shows_its_line_and_ends_when_the_singer_stops() {
    use vc_drills::Detail;
    let text = r#"{
      "schema_version": 1, "plan_id": "plan-2026-12-04", "written_by": "coach-skill",
      "written_at": "2026-12-02T21:00:00+01:00", "focus": "Shape a phrase",
      "blocks": [{"drill_id": "phrase", "reps": 2,
                  "params": {"text": "Somewhere over the rainbow", "max_s": 12}}]
    }"#;
    let p = plan::parse(text).unwrap();
    let b = &p.blocks[0];
    assert_eq!(b.text.as_deref(), Some("Somewhere over the rainbow"));
    assert!(b.describe().contains("\"Somewhere over the rainbow\""), "{}", b.describe());
    assert!(b.describe().contains("up to 12 s"), "{}", b.describe());
    let results = run_block(b);
    assert_eq!(results.len(), 2);
    for r in &results {
        assert_eq!(r.outcome, Outcome::Hit);
        assert!(matches!(&r.task, Task::Phrase { max_s, .. } if *max_s == 12.0));
        let Detail::Phrase(s) = &r.detail else { panic!("{:?}", r.detail) };
        assert_eq!(s.text.as_deref(), Some("Somewhere over the rainbow"));
        // The breath in the middle does not end the turn: the whole line is there.
        assert!((s.span_s - 3.5).abs() < 0.05, "{s:?}");
        assert_eq!(s.notes, 6, "{s:?}");
    }
}

#[test]
fn phrase_params_belong_to_the_phrase_drill() {
    let block = |b: &str| {
        let text = format!(
            r#"{{"schema_version": 1, "plan_id": "p", "written_by": "x", "written_at": "2026-12-02T21:00:00+01:00",
                "focus": "f", "blocks": [{b}]}}"#
        );
        plan::parse(&text)
            .map(|_| ())
            .map_err(|e| e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; "))
    };
    let e = block(r#"{"drill_id": "sustain", "params": {"text": "la"}}"#).unwrap_err();
    assert!(e.contains("params.text") && e.contains("only for the phrase drill"), "{e}");
    let e = block(r#"{"drill_id": "phrase", "params": {"max_s": 60}}"#).unwrap_err();
    assert!(e.contains("params.max_s"), "{e}");
    let e = block(r#"{"drill_id": "phrase", "params": {"imagine_s": 2}}"#).unwrap_err();
    assert!(e.contains("params.imagine_s"), "{e}");
    block(r#"{"drill_id": "phrase"}"#).unwrap();
}

#[test]
fn an_imitation_names_the_note_sung_flat() {
    use vc_drills::Detail;
    use vc_drills::imitate::ImitateRef;
    use vc_dsp::expression::ExprFrame;
    let text = r#"{
      "schema_version": 1, "plan_id": "plan-2026-12-05", "written_by": "coach-skill",
      "written_at": "2026-12-02T21:00:00+01:00", "focus": "Copy your best scale",
      "blocks": [{"drill_id": "imitate", "reps": 2, "params": {"reference": "latest:five-note-scale", "section": [0, 2.5], "tolerance_cents": 25}}]
    }"#;
    let p = plan::parse(text).unwrap();
    let b = &p.blocks[0];
    assert_eq!(b.reference.as_deref(), Some("latest:five-note-scale"));
    assert!(b.describe().contains("reference latest:five-note-scale (0.0–2.5 s)"), "{}", b.describe());
    // What the app loads for that reference: five notes, 0.5 s each.
    let frames: Vec<ExprFrame> = (0..250)
        .map(|i| ExprFrame {
            t: i as f64 * 0.01,
            midi: Some([48.0, 50.0, 52.0, 50.0, 48.0][i / 50]),
            db: -20.0,
        })
        .collect();
    let reference =
        ImitateRef { id: "r".into(), name: "Five-note scale".into(), frames: frames.into(), dur_s: 2.5 };
    let def = vc_drills::def::find("imitate").unwrap();
    let mut d = Drill::new(def, b.params, 0.0, 7).with_reference(reference);
    let mut now = 0.0;
    let mut pending = d.next_take(now);
    let (mut task, mut sing_from, mut results) = (None, None, Vec::new());
    while !d.is_finished() || !pending.is_empty() {
        for e in std::mem::take(&mut pending) {
            match e {
                DrillEvent::TakeStarted { task: t, .. } => task = Some(t),
                DrillEvent::Take(TakeEvent::Stage(Stage::Sing)) => sing_from = Some(now),
                DrillEvent::Take(TakeEvent::Scored(r)) => {
                    results.push(r);
                    sing_from = None;
                    if !d.is_finished() {
                        pending.extend(d.next_take(now));
                    }
                }
                _ => {}
            }
        }
        if d.is_finished() {
            break;
        }
        assert!(now < 60.0);
        now += 0.01;
        let midi = match (&task, sing_from) {
            (Some(t), Some(from)) => sung(t, now - from),
            _ => None,
        };
        d.push(&[PitchPoint { t: now, midi }]);
        d.push_levels(&[vc_drills::LevelPoint { t: now, dbfs: if midi.is_some() { -20.0 } else { -60.0 } }]);
        pending.extend(d.tick(now));
    }
    assert_eq!(results.len(), 2);
    for r in &results {
        assert_eq!(r.outcome, Outcome::Miss);
        let Detail::Imitate(Some(s)) = &r.detail else { panic!("{:?}", r.detail) };
        assert_eq!(s.differences[0], "Note 3 (E3) was 40 cents flat.", "{:?}", s.differences);
        // The take ended soon after the singer stopped, not at the end of the turn.
        assert!(r.voiced_s > 2.3);
    }
}

#[test]
fn a_song_block_sings_its_phrases_with_their_words() {
    let text = r#"{
      "schema_version": 1, "plan_id": "plan-2026-12-05", "written_by": "coach-skill",
      "written_at": "2026-12-02T21:00:00+01:00", "focus": "First song",
      "blocks": [{"drill_id": "song", "reps": 2,
                  "params": {"song": "german/haenschen-klein", "phrase": 3, "phrases": 2}}]
    }"#;
    let p = plan::parse(text).unwrap();
    let b = &p.blocks[0];
    assert!(b.describe().contains("Hänschen klein phrases 3–4"), "{}", b.describe());
    let results = run_block(b);
    assert_eq!(results.len(), 2);
    for r in &results {
        assert_eq!(r.outcome, Outcome::Hit, "{r:#?}");
        let Task::Song { section } = &r.task else { panic!("{:?}", r.task) };
        assert!(section.text().starts_with("Aber Mutter weinet sehr"), "{}", section.text());
    }
}

#[test]
fn song_blocks_need_a_song_that_has_the_phrases() {
    let block = |params: &str| {
        format!(
            r#"{{"schema_version": 1, "plan_id": "p", "written_by": "coach-skill",
                "written_at": "2026-12-02T21:00:00+01:00", "focus": "f",
                "blocks": [{{"drill_id": "song", "params": {params}}}]}}"#
        )
    };
    let errs = |params: &str| {
        plan::parse(&block(params)).unwrap_err().iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; ")
    };
    assert!(errs("{}").contains("needs a song"), "{}", errs("{}"));
    let e = errs(r#"{"song": "german/haenschen-klein", "phrase": 9}"#);
    assert!(e.contains("has 4 phrases"), "{e}");
    let e = errs(r#"{"song": "Hänschen klein"}"#);
    assert!(e.contains("not a song id"), "{e}");
    let e = errs(r#"{"song": "german/haenschen-klein", "phrases": 9}"#);
    assert!(e.contains("phrases"), "{e}");
    // A song in the data folder is checked when the block starts.
    assert!(plan::parse(&block(r#"{"song": "my/own-song", "verse": 2}"#)).is_ok());
    let e = plan::parse(
        &block(r#"{"song": "german/haenschen-klein"}"#)
            .replace(r#""drill_id": "song""#, r#""drill_id": "pitch-match""#),
    )
    .unwrap_err();
    assert!(e.iter().any(|e| e.to_string().contains("only for the song drill")), "{e:?}");
}
