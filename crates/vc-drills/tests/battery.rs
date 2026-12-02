//! The battery drills driven with synthetic pitch and loudness frames, the way the app feeds them.

use vc_drills::*;
use vc_dsp::notes::PitchPoint;

/// Runs one take of `drill_id` from t = 0: `voice(t)` gives the sung MIDI pitch (None: silent) and
/// `level(t)` the loudness, both relative to the start of the singer's turn. Returns the result
/// and when the turn ended.
fn run(drill_id: &str, voice: impl Fn(f64) -> Option<f32>, level: impl Fn(f64) -> f32) -> (TakeResult, f64) {
    let def = def::find(drill_id).unwrap();
    let mut params = def.defaults;
    params.low = "C3".parse().unwrap();
    params.high = "C3".parse().unwrap();
    let mut d = Drill::new(def, params, 0.0, 7);
    d.next_take(0.0);
    let (sing_from, _) = d.take().unwrap().sing_window();
    let mut t = 0.0;
    loop {
        t += 0.01;
        let rel = t - sing_from;
        let midi = if rel >= 0.0 { voice(rel) } else { None };
        d.push(&[PitchPoint { t, midi }]);
        d.push_levels(&[LevelPoint { t, dbfs: if rel >= 0.0 { level(rel) } else { -55.0 } }]);
        for e in d.tick(t) {
            if let DrillEvent::Take(TakeEvent::Scored(r)) = e {
                return (r, rel);
            }
        }
        assert!(t < 120.0, "the take never ended");
    }
}

fn quiet(_: f64) -> f32 {
    -55.0
}

#[test]
fn a_three_second_sustain_hits_and_a_short_one_misses() {
    let (r, end) = run(
        "sustain",
        |t| (0.3..3.6).contains(&t).then_some(48.05),
        |t| if (0.3..3.6).contains(&t) { -25.0 } else { -55.0 },
    );
    assert_eq!(r.outcome, Outcome::Hit, "{r:?}");
    let Detail::Sustain(s) = r.detail else { panic!() };
    assert!((s.held_s - 3.3).abs() < 0.05, "{s:?}");
    assert!(end < 4.5, "ended {end}");
    let (r, _) = run("sustain", |t| (0.3..2.0).contains(&t).then_some(48.0), quiet);
    assert_eq!(r.outcome, Outcome::Miss);
}

#[test]
fn the_longest_note_is_timed_with_breaths_of_air_bridged() {
    // 14 s with a 0.1 s catch, then silence: the turn ends 1.5 s later.
    let (r, end) =
        run("max-sustain", |t| ((0.5..14.5).contains(&t) && !(6.0..6.1).contains(&t)).then_some(48.0), quiet);
    let Detail::Sustain(s) = r.detail else { panic!() };
    assert!((s.held_s - 14.0).abs() < 0.05, "{s:?}");
    assert_eq!(r.outcome, Outcome::Hit);
    assert!((end - 16.0).abs() < 0.1, "ended {end}");
}

#[test]
fn an_s_is_timed_from_loudness_alone_and_takes_alternate_s_and_z() {
    let def = def::find("s-z").unwrap();
    let (r, end) = run("s-z", |_| None, |t| if (0.4..9.4).contains(&t) { -30.0 } else { -55.0 });
    let Detail::Hiss(h) = &r.detail else { panic!() };
    assert_eq!(h.sound, "s");
    assert!((h.longest_s - 9.0).abs() < 0.05, "{h:?}");
    assert_eq!(r.outcome, Outcome::Hit);
    assert!((end - 10.9).abs() < 0.1, "ended {end}");
    assert!(r.task.reference(def.timing.listen_s).is_empty());
    // The second take is a "z".
    let mut d = Drill::new(def.clone(), def.defaults, 0.0, 1);
    d.next_take(0.0);
    let (sing_from, _) = d.take().unwrap().sing_window();
    let mut t = 0.0;
    let mut second = None;
    while second.is_none() && t < 60.0 {
        t += 0.01;
        let rel = t - sing_from;
        d.push_levels(&[LevelPoint { t, dbfs: if (0.0..2.0).contains(&rel) { -30.0 } else { -55.0 } }]);
        for e in d.tick(t) {
            if let DrillEvent::Take(TakeEvent::Scored(_)) = e {
                for e in d.next_take(t) {
                    if let DrillEvent::TakeStarted { task, .. } = e {
                        second = Some(task);
                    }
                }
            }
        }
    }
    assert_eq!(second, Some(Task::Hiss { sound: "z".into() }));
}

#[test]
fn a_vowel_ladder_lays_its_vowels_from_the_first_sound() {
    let (r, end) = run("vowel-ladder", |t| (0.4..8.0).contains(&t).then_some(48.0), quiet);
    let Detail::Vowels(Some(v)) = &r.detail else { panic!("{r:?}") };
    assert_eq!(v.windows.iter().map(|w| w.vowel.as_str()).collect::<Vec<_>>(), ["i", "e", "a", "o", "u"]);
    assert!(v.voiced_share > 0.95);
    assert_eq!(r.outcome, Outcome::Hit);
    assert!(end < 9.0, "ended {end}");
}

#[test]
fn a_swell_hits_and_a_flat_level_misses() {
    let level = |t: f64| (-40.0 + 22.0 * (1.0 - ((t - 4.5) / 4.0).abs()).max(0.0)) as f32;
    let (r, _) = run("messa-di-voce", |t| (0.5..8.5).contains(&t).then_some(48.0), level);
    let Detail::Messa(Some(m)) = r.detail else { panic!("{r:?}") };
    assert!(m.rise_db > 15.0 && m.fall_db > 15.0, "{m:?}");
    assert_eq!(r.outcome, Outcome::Hit);
    let (r, _) = run("messa-di-voce", |t| (0.5..8.5).contains(&t).then_some(48.0), |_| -30.0);
    assert_eq!(r.outcome, Outcome::Miss, "{r:?}");
}

#[test]
fn every_battery_drill_has_a_sentence_after_the_take() {
    for id in ["sustain", "max-sustain", "s-z", "vowel-ladder", "messa-di-voce"] {
        let (r, _) = run(
            id,
            |t| (0.3..4.0).contains(&t).then_some(48.0),
            |t| if (0.3..4.0).contains(&t) { -30.0 } else { -55.0 },
        );
        assert!(!cue::after_take(&r).is_empty(), "{id}");
        assert!(def::find(id).unwrap().kind.is_battery());
    }
}

#[test]
fn contrast_takes_come_in_sets_of_three_ways_on_one_note() {
    let def = def::find("contrast").unwrap();
    let mut params = def.defaults;
    params.contrast = Some(def::ContrastPair::SoftLoud);
    params.reps = 6;
    let mut d = Drill::new(def, params, 0.0, 3);
    let mut tasks = Vec::new();
    let mut t = 0.0;
    let mut events = d.next_take(t);
    while tasks.len() < 6 {
        for e in events.drain(..) {
            if let DrillEvent::TakeStarted { task, .. } = e {
                tasks.push(task);
            }
        }
        let take = d.take().unwrap();
        let (sing_from, _) = take.sing_window();
        let Task::Contrast { target, .. } = take.task().clone() else { panic!() };
        loop {
            t += 0.01;
            let rel = t - sing_from;
            let midi = (0.3..2.6).contains(&rel).then_some(target);
            d.push(&[PitchPoint { t, midi }]);
            d.push_levels(&[LevelPoint { t, dbfs: if midi.is_some() { -25.0 } else { -55.0 } }]);
            let scored = d.tick(t).into_iter().find_map(|e| match e {
                DrillEvent::Take(TakeEvent::Scored(r)) => Some(r),
                _ => None,
            });
            if let Some(r) = scored {
                assert_eq!(r.outcome, Outcome::Hit, "{r:?}");
                break;
            }
            assert!(t < 200.0, "the take never ended");
        }
        if tasks.len() < 6 {
            events = d.next_take(t);
        }
    }
    let ways: Vec<&str> =
        tasks.iter().map(|t| if let Task::Contrast { way, .. } = t { *way } else { "" }).collect();
    assert_eq!(ways, ["soft", "loud", "medium", "soft", "loud", "medium"]);
    let notes: Vec<f32> =
        tasks.iter().map(|t| if let Task::Contrast { target, .. } = t { *target } else { 0.0 }).collect();
    assert!(
        notes[0] == notes[1] && notes[1] == notes[2] && notes[3] == notes[4] && notes[4] == notes[5],
        "{notes:?}"
    );
    assert_ne!(notes[0], notes[3], "{notes:?}");
}
