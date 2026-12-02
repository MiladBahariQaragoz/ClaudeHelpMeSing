//! Drives drills with synthetic audio, as the app will: the audio goes through the live pitch
//! tracker, pitch points are fed as time passes, and the drill is ticked every 20 ms.

use vc_drills::def::find;
use vc_drills::{BreakKind, Detail, Drill, DrillEvent, Outcome, Stage, TakeEvent, TakeResult, Task};
use vc_dsp::notes::{PitchPoint, points_from_frames};
use vc_dsp::pitch::PitchTracker;
use vc_dsp::pitch::mpm::{Mpm, MpmConfig};
use vc_dsp::testsignals::{Timbre, noise, tone};

const SR: u32 = 48_000;
/// Drill clock time at which the recording starts.
const T0: f64 = 100.0;

fn hz(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

/// A recording on the drill clock: room noise plus sounds placed at given times.
struct Mic {
    samples: Vec<f32>,
}

impl Mic {
    fn new(dur_s: f32) -> Self {
        Self { samples: noise("room", SR, dur_s, -55.0, false).samples }
    }

    /// Adds a sung or played sound starting at drill time `at` (tone() puts 0.3 s of silence first).
    fn add(&mut self, at: f64, gain: f32, dur_s: f32, curve: impl Fn(f32) -> f32) {
        let s = tone("v", SR, Timbre::Voice, dur_s, 40.0, |t| hz(curve(t))).samples;
        let start = ((at - T0) * f64::from(SR)) as usize;
        for (i, v) in s.iter().enumerate() {
            if let Some(x) = self.samples.get_mut(start + i) {
                *x += v * gain;
            }
        }
    }

    fn points(&self) -> Vec<PitchPoint> {
        let mut mpm = Mpm::new(MpmConfig::default());
        let mut frames = Vec::new();
        mpm.push(&self.samples, &mut frames);
        points_from_frames(&frames, SR).into_iter().map(|p| PitchPoint { t: p.t + T0, ..p }).collect()
    }
}

/// Runs the drill over the recording, starting each take when the previous one is done.
fn run(drill: &mut Drill, mic: &Mic, until: f64) -> Vec<DrillEvent> {
    let points = mic.points();
    let mut fed = 0;
    let mut events = drill.next_take(T0);
    let mut now = T0;
    while now < until && !drill.is_finished() {
        now += 0.02;
        while fed < points.len() && points[fed].t <= now {
            drill.push(&points[fed..=fed]);
            fed += 1;
        }
        let ev = drill.tick(now);
        let scored = ev.iter().any(|e| matches!(e, DrillEvent::Take(TakeEvent::Scored(_))));
        events.extend(ev);
        if scored {
            events.extend(drill.next_take(now));
        }
    }
    events
}

fn scored(events: &[DrillEvent]) -> Vec<TakeResult> {
    events
        .iter()
        .filter_map(|e| match e {
            DrillEvent::Take(TakeEvent::Scored(r)) => Some(r.clone()),
            _ => None,
        })
        .collect()
}

/// One take on a fixed target, the singer's curve starting `react_s` after the turn opens.
fn one_take(sung: impl Fn(f32) -> f32, sing_dur: f32, leak_gain: f32) -> (f32, TakeResult) {
    let def = find("pitch-match").unwrap();
    let mut params = def.defaults;
    params.reps = 1;
    let mut drill = Drill::new(def.clone(), params, 0.0, 42);
    let target = {
        let ev = drill.next_take(T0);
        let Some(DrillEvent::TakeStarted { task, .. }) = ev.first() else { panic!() };
        task.main_target()
    };
    let (sing_from, _) = drill.take().unwrap().sing_window();
    let mut mic = Mic::new(10.0);
    // The reference tone leaking from the speakers into the mic (spike S4: about as loud as a voice).
    mic.add(T0 - 0.3, leak_gain, def.timing.listen_s, |_| target);
    if sing_dur > 0.0 {
        mic.add(sing_from - 0.1, 1.0, sing_dur, |t| sung(t) + target);
    }
    // Re-run from a fresh drill with the same seed so `run` sees the take start.
    let mut drill = Drill::new(def, params, 0.0, 42);
    let events = run(&mut drill, &mic, T0 + 9.0);
    let r = scored(&events).pop().expect("the take was scored");
    (target, r)
}

#[test]
fn in_tune_take_is_a_hit_with_the_right_error_despite_a_scoop() {
    // Scoop from 80 cents flat over 150 ms, then hold 12 cents sharp.
    let (_, r) = one_take(|t| if t < 0.15 { 0.12 - 0.8 * (1.0 - t / 0.15) } else { 0.12 }, 1.5, 0.5);
    assert_eq!(r.outcome, Outcome::Hit, "{r:#?}");
    assert!((r.cents_error.unwrap() - 12.0).abs() < 4.0, "error {:?}", r.cents_error);
    assert_eq!(r.tolerance_cents, 50.0);
}

#[test]
fn a_semitone_flat_is_a_miss() {
    let (_, r) = one_take(|_| -1.0, 1.5, 0.5);
    assert_eq!(r.outcome, Outcome::Miss);
    assert!((r.cents_error.unwrap() + 100.0).abs() < 5.0, "error {:?}", r.cents_error);
}

#[test]
fn the_reference_leaking_into_the_mic_is_never_scored() {
    let (_, r) = one_take(|_| 0.0, 0.0, 1.0);
    assert_eq!(r.outcome, Outcome::Silent, "{r:#?}");
}

#[test]
fn sliding_around_without_holding_is_no_steady_note() {
    let (_, r) = one_take(|t| -3.0 + 4.0 * t, 1.5, 0.5);
    assert_eq!(r.outcome, Outcome::NoSteadyNote, "{r:#?}");
}

#[test]
fn turn_ends_early_after_a_held_note_and_silence() {
    let def = find("pitch-match").unwrap();
    let mut params = def.defaults;
    params.reps = 1;
    let mut drill = Drill::new(def, params, 0.0, 1);
    let ev = drill.next_take(T0);
    let Some(DrillEvent::TakeStarted { task, .. }) = ev.first() else { panic!() };
    let target = task.main_target();
    let (sing_from, sing_to) = drill.take().unwrap().sing_window();
    drill.tick(sing_from);
    assert_eq!(drill.take().unwrap().stage(), Stage::Sing);
    // 1 s held, then silence.
    let pts: Vec<PitchPoint> = (0..250)
        .map(|i| {
            let t = sing_from + i as f64 * 0.01;
            PitchPoint { t, midi: (i < 100).then_some(target) }
        })
        .collect();
    drill.push(&pts);
    let ev = drill.tick(sing_from + 1.8);
    assert!(ev.iter().any(|e| matches!(e, DrillEvent::Take(TakeEvent::Scored(_)))), "{ev:?}");
    assert!(sing_from + 1.8 < sing_to);
}

#[test]
fn ten_good_takes_finish_the_drill_and_tighten_the_tolerance() {
    let def = find("pitch-match").unwrap();
    let params = def.defaults;
    // Pre-compute the targets and windows by running the same seed without audio.
    let mut probe = Drill::new(def.clone(), params, 0.0, 7);
    let mut mic = Mic::new(80.0);
    let mut targets = Vec::new();
    let mut now = T0;
    for _ in 0..params.reps {
        let ev = probe.next_take(now);
        let Some(DrillEvent::TakeStarted { task, .. }) = ev.first() else { panic!() };
        targets.push(task.main_target());
        let (from, to) = probe.take().unwrap().sing_window();
        let t = task.main_target();
        mic.add(from - 0.1, 1.0, 1.4, move |_| t + 0.08);
        // Feed the probe a held note so its takes end at the same times as the real run.
        let pts: Vec<PitchPoint> = (0..((to - from) * 100.0) as usize)
            .map(|i| PitchPoint { t: from + i as f64 * 0.01, midi: (20..160).contains(&i).then_some(t) })
            .collect();
        probe.push(&pts);
        while !matches!(probe.take().unwrap().stage(), Stage::Done) {
            now += 0.02;
            probe.tick(now);
        }
    }
    let mut drill = Drill::new(def, params, 0.0, 7);
    let events = run(&mut drill, &mic, T0 + 79.0);
    let results = scored(&events);
    assert_eq!(results.len(), 10);
    assert!(
        results.iter().all(|r| r.outcome == Outcome::Hit),
        "{:#?}",
        results.iter().map(|r| r.cents_error).collect::<Vec<_>>()
    );
    assert!(events.contains(&DrillEvent::ToleranceChanged(30.0)));
    assert_eq!(events.last(), Some(&DrillEvent::Finished));
    assert!(drill.is_finished());
    let (lo, hi) = (params.low.midi() as f32, params.high.midi() as f32);
    assert!(targets.iter().all(|&t| (lo..=hi).contains(&t)));
    assert!(targets.windows(2).all(|w| w[0] != w[1]), "no target repeats twice in a row");
}

#[test]
fn output_delay_shifts_the_singing_turn() {
    let def = find("pitch-match").unwrap();
    let (mut a, mut b) =
        (Drill::new(def.clone(), def.defaults, 0.0, 3), Drill::new(def.clone(), def.defaults, 0.2, 3));
    a.next_take(T0);
    b.next_take(T0);
    let (fa, _) = a.take().unwrap().sing_window();
    let (fb, _) = b.take().unwrap().sing_window();
    assert!((fb - fa - 0.2).abs() < 1e-9);
}

/// One take of `drill_id`: the singer's pitch curve `sung(t, task)` (seconds into their singing),
/// starting just after the turn opens. No reference leak: the window already excludes it.
fn one_take_of(drill_id: &str, sing_dur: f32, sung: impl Fn(f32, &Task) -> f32 + Copy) -> (Task, TakeResult) {
    let def = find(drill_id).unwrap();
    let mut params = def.defaults;
    params.reps = 1;
    let mut probe = Drill::new(def.clone(), params, 0.0, 42);
    let ev = probe.next_take(T0);
    let Some(DrillEvent::TakeStarted { task, .. }) = ev.first() else { panic!() };
    let task = task.clone();
    let (sing_from, _) = probe.take().unwrap().sing_window();
    let mut mic = Mic::new(20.0);
    let t2 = task.clone();
    mic.add(sing_from - 0.1, 1.0, sing_dur, move |t| sung(t, &t2));
    let mut drill = Drill::new(def, params, 0.0, 42);
    let events = run(&mut drill, &mic, T0 + 19.0);
    (task, scored(&events).pop().expect("the take was scored"))
}

/// The scale's notes, 0.45 s each, with a 40 ms slide into each new note.
fn sing_scale(t: f32, task: &Task, wrong: Option<(usize, f32)>) -> f32 {
    let Task::Scale { notes } = task else { panic!() };
    let each = 0.45;
    let i = ((t / each) as usize).min(notes.len() - 1);
    let fix = |k: usize| notes[k] + wrong.filter(|w| w.0 == k).map_or(0.0, |w| w.1);
    let into = t - i as f32 * each;
    if i > 0 && into < 0.04 { fix(i - 1) + (fix(i) - fix(i - 1)) * into / 0.04 } else { fix(i) }
}

#[test]
fn a_sung_scale_is_scored_note_by_note() {
    let (task, r) = one_take_of("five-note-scale", 4.05, |t, task| sing_scale(t, task, None) + 0.05);
    let Task::Scale { notes } = &task else { panic!() };
    let (lo, hi) = (
        find("five-note-scale").unwrap().defaults.low.midi() as f32,
        find("five-note-scale").unwrap().defaults.high.midi() as f32,
    );
    assert!(notes.iter().all(|n| (lo..=hi).contains(n)), "pattern stays in range: {notes:?}");
    let Detail::Scale(s) = &r.detail else { panic!("{r:?}") };
    assert_eq!(s.hits(), 9, "{:#?}", s.notes.iter().map(|n| n.cents_error).collect::<Vec<_>>());
    assert_eq!(r.outcome, Outcome::Hit);
    assert!((r.cents_error.unwrap() - 5.0).abs() < 6.0, "{:?}", r.cents_error);
}

#[test]
fn a_flat_top_note_in_a_scale_is_found() {
    let (_, r) = one_take_of("five-note-scale", 4.05, |t, task| sing_scale(t, task, Some((4, -1.0))));
    let Detail::Scale(s) = &r.detail else { panic!() };
    assert_eq!(s.hits(), 8, "{:#?}", s.notes.iter().map(|n| n.cents_error).collect::<Vec<_>>());
    assert!((s.notes[4].cents_error.unwrap() + 100.0).abs() < 10.0, "{:?}", s.notes[4]);
    // 8 of 9 is a pass (7 of 9 needed); the tip names the note still off.
    assert_eq!(r.outcome, Outcome::Hit);
    let top = vc_drills::cue::note_name(s.notes[4].target_midi);
    let tip = vc_drills::cue::after_take(&r);
    assert!(tip.contains("a pass") && tip.contains(&top), "{tip}");
}

/// Up from the siren's low to its top in `half` seconds and back; `flip` semitones added from
/// `flip_at` seconds until the same height on the way down.
fn sing_siren(t: f32, task: &Task, reach: f32, flip: Option<(f32, f32)>) -> f32 {
    let Task::Siren { low, top } = task else { panic!() };
    let half = 1.6;
    let x = if t < half { t / half } else { (2.0 - t / half).max(0.0) };
    let m = low + (top + reach - low) * x;
    match flip {
        Some((at, size)) if t >= at && t <= 2.0 * half - at => m + size,
        _ => m,
    }
}

#[test]
fn a_smooth_siren_to_the_top_is_a_hit() {
    let (task, r) = one_take_of("siren", 3.2, |t, task| sing_siren(t, task, 0.2, None));
    let Detail::Siren(s) = &r.detail else { panic!() };
    assert_eq!(r.outcome, Outcome::Hit, "{s:?}");
    assert!((s.high_midi.unwrap() - task.main_target() - 0.2).abs() < 0.3, "{s:?}");
    assert!(s.breaks.iter().all(|b| b.kind != BreakKind::Jump), "{:?}", s.breaks);
}

#[test]
fn a_siren_that_turns_back_early_or_flips_is_reported() {
    let (_, r) = one_take_of("siren", 3.2, |t, task| sing_siren(t, task, -2.0, None));
    assert_eq!(r.outcome, Outcome::Miss);
    assert!((r.cents_error.unwrap() + 200.0).abs() < 30.0, "{:?}", r.cents_error);
    assert!(vc_drills::cue::after_take(&r).contains("2 semitones"), "{}", vc_drills::cue::after_take(&r));

    let (_, r) = one_take_of("siren", 3.2, |t, task| sing_siren(t, task, -3.0, Some((0.8, 3.0))));
    let Detail::Siren(s) = &r.detail else { panic!() };
    let jumps: Vec<_> = s.breaks.iter().filter(|b| b.kind == BreakKind::Jump).collect();
    assert!(!jumps.is_empty(), "{:?}", s.breaks);
    assert!((jumps[0].to_midi - jumps[0].from_midi - 3.0).abs() < 1.0, "{jumps:?}");
}

#[test]
fn pitch_matching_against_model_takes_plays_them_and_scores_against_their_pitch() {
    let def = find("pitch-match").unwrap();
    let mut params = def.defaults;
    params.reps = 4;
    let models = vec![45.1, 47.0, 50.2];
    let mut drill = Drill::new(def, params, 0.0, 3).with_models(models.clone());
    let mut picked = Vec::new();
    let mut now = T0;
    for _ in 0..4 {
        let ev = drill.next_take(now);
        let Some(DrillEvent::TakeStarted { task: Task::Model { index, target }, .. }) = ev.first() else {
            panic!("{ev:?}")
        };
        assert_eq!(*target, models[*index as usize]);
        let tones = ev.iter().find_map(|e| match e {
            DrillEvent::Take(TakeEvent::Play(t)) => Some(t.clone()),
            _ => None,
        });
        assert_eq!(tones.unwrap()[0].shape, vc_drills::Shape::Model(*index));
        picked.push(*index);
        // Sing the model's pitch 10 cents sharp.
        let (from, _) = drill.take().unwrap().sing_window();
        let t = *target + 0.1;
        let pts: Vec<PitchPoint> = (0..250)
            .map(|i| PitchPoint { t: from + i as f64 * 0.01, midi: (i < 100).then_some(t) })
            .collect();
        drill.push(&pts);
        now = from + 2.0;
        let ev = drill.tick(now);
        let r = scored(&ev).pop().expect("scored");
        assert_eq!(r.outcome, Outcome::Hit);
        assert!((r.cents_error.unwrap() - 10.0).abs() < 1.0);
    }
    assert!(picked.windows(2).all(|w| w[0] != w[1]), "{picked:?}");
}

/// Runs one melody take on the drill clock without a drill file: the singer sings `sung` (MIDI per
/// note, 0.55 s each with a short slide in) in the turn.
fn melody_take(task: Task, sung: Vec<f32>) -> TakeResult {
    use vc_drills::{Take, Timing};
    let timing = Timing { listen_s: 1.0, gap_s: 0.5, sing_s: 4.0 };
    let (mut take, _) = Take::start(timing, 0.0, task, 50.0, T0);
    let (sing_from, _) = take.sing_window();
    let mut mic = Mic::new(20.0);
    let each = 0.55;
    let dur = sung.len() as f32 * each;
    mic.add(sing_from - 0.1, 1.0, dur, move |t| {
        let i = ((t / each) as usize).min(sung.len() - 1);
        let into = t - i as f32 * each;
        if i > 0 && into < 0.04 { sung[i - 1] + (sung[i] - sung[i - 1]) * into / 0.04 } else { sung[i] }
    });
    let points = mic.points();
    let mut fed = 0;
    let mut now = T0;
    while now < T0 + 19.0 {
        now += 0.02;
        while fed < points.len() && points[fed].t <= now {
            take.push(&points[fed..=fed]);
            fed += 1;
        }
        for e in take.tick(now) {
            if let TakeEvent::Scored(r) = e {
                return r;
            }
        }
    }
    panic!("the melody take was not scored");
}

#[test]
fn a_melody_sung_a_bit_flat_with_the_right_steps_is_a_hit() {
    let notes = vec![50.0, 52.0, 54.0, 50.0, 45.0];
    let task = Task::Melody { notes: notes.clone(), note_s: 0.5, heard: 5 };
    // 30 cents flat throughout: still the notes heard, every step right.
    let r = melody_take(task.clone(), notes.iter().map(|m| m - 0.3).collect());
    let Detail::Melody(m) = &r.detail else { panic!("{r:?}") };
    assert_eq!((m.kept(), m.expected()), (5, 5), "{m:#?}");
    assert!(m.interval_error_cents().unwrap().abs() < 15.0, "{:?}", m.interval_error_cents());
    assert!((m.offset_cents.unwrap() + 30.0).abs() < 15.0, "{:?}", m.offset_cents);
    assert_eq!(r.outcome, Outcome::Hit);
    let tip = vc_drills::cue::after_take(&r);
    assert!(tip.contains("Every step landed"), "{tip}");

    // 80 cents flat: every step right, but the tune began on another note.
    let r = melody_take(task, notes.iter().map(|m| m - 0.8).collect());
    let Detail::Melody(m) = &r.detail else { panic!("{r:?}") };
    assert!(m.steps_passed() && !m.started_on_note(), "{m:#?}");
    assert!((m.start_cents().unwrap() + 80.0).abs() < 15.0, "{:?}", m.start_cents());
    assert_eq!(r.outcome, Outcome::Miss);
    let tip = vc_drills::cue::after_take(&r);
    assert!(tip.starts_with("You started about 8") && tip.contains("cents low"), "{tip}");
    assert!(tip.contains("every step was the right size"), "{tip}");
}

#[test]
fn a_melody_with_two_notes_forgotten_keeps_the_rest() {
    let notes = vec![48.0, 50.0, 52.0, 53.0, 55.0, 48.0];
    let task = Task::Melody { notes: notes.clone(), note_s: 0.5, heard: 6 };
    let r = melody_take(task, notes[..4].to_vec());
    let Detail::Melody(m) = &r.detail else { panic!("{r:?}") };
    assert_eq!(m.kept(), 4, "{m:#?}");
    assert!(m.contour_ok());
    assert_eq!(r.outcome, Outcome::Miss);
    let tip = vc_drills::cue::after_take(&r);
    assert!(tip.contains("kept 4 of 6"), "{tip}");
}

#[test]
fn a_fifth_sung_forty_cents_small_shows_on_its_step() {
    let task = Task::Melody { notes: vec![48.0, 55.0], note_s: 0.7, heard: 2 };
    let r = melody_take(task, vec![48.0, 54.6]);
    let Detail::Melody(m) = &r.detail else { panic!("{r:?}") };
    let e = m.steps[0].error_cents.unwrap();
    assert!((e + 40.0).abs() < 12.0, "{e}");
}

/// The notes of a melody task, `each` seconds apiece with a 40 ms slide into each new note.
fn sing_melody(t: f32, task: &Task, each: f32, shift: f32) -> f32 {
    let Task::Melody { notes, .. } = task else { panic!("{task:?}") };
    let i = ((t / each) as usize).min(notes.len() - 1);
    let into = t - i as f32 * each;
    let n = |k: usize| notes[k] + shift;
    if i > 0 && into < 0.04 { n(i - 1) + (n(i) - n(i - 1)) * into / 0.04 } else { n(i) }
}

#[test]
fn interval_echo_draws_from_its_set_and_scores_the_step() {
    let (task, r) = one_take_of("interval-echo", 1.2, |t, task| sing_melody(t, task, 0.6, 0.3));
    let Task::Melody { notes, heard, .. } = &task else { panic!() };
    assert_eq!((notes.len(), *heard), (2, 2));
    let semis = (notes[1] - notes[0]) as i32;
    assert!([2, 3, 4, 5, 7].contains(&semis), "{notes:?}");
    assert!(notes.iter().all(|n| (45.0..=57.0).contains(n)), "{notes:?}");
    let Detail::Melody(m) = &r.detail else { panic!("{r:?}") };
    assert!(m.steps[0].error_cents.unwrap().abs() < 15.0, "{m:#?}");
    assert_eq!(r.outcome, Outcome::Hit);
}

#[test]
fn interval_from_its_name_plays_only_the_first_note() {
    let def = find("interval-sing").unwrap();
    let mut d = Drill::new(def, find("interval-sing").unwrap().defaults, 0.0, 9);
    let ev = d.next_take(T0);
    let tones = ev.iter().find_map(|e| match e {
        DrillEvent::Take(TakeEvent::Play(t)) => Some(t.clone()),
        _ => None,
    });
    assert_eq!(tones.unwrap().len(), 1);
    let (task, r) = one_take_of("interval-sing", 1.2, |t, task| sing_melody(t, task, 0.6, 0.0));
    assert!(task.label().ends_with(" up"), "{}", task.label());
    assert_eq!(r.outcome, Outcome::Hit, "{r:?}");
}

#[test]
fn melody_echo_sings_back_a_generated_tune() {
    let (task, r) = one_take_of("melody-echo", 2.4, |t, task| sing_melody(t, task, 0.6, -0.7));
    let Task::Melody { notes, .. } = &task else { panic!() };
    assert_eq!(notes.len(), 4);
    let Detail::Melody(m) = &r.detail else { panic!("{r:?}") };
    assert_eq!(m.kept(), 4, "{m:#?}");
    // 70 cents flat throughout: every step right, but it started too far from the note heard.
    assert_eq!(m.scale.hits(), 0);
    assert!(m.steps_passed(), "{m:#?}");
    assert_eq!(r.outcome, Outcome::Miss);
    // 25 cents flat: a hit.
    let (_, r) = one_take_of("melody-echo", 2.4, |t, task| sing_melody(t, task, 0.6, -0.25));
    assert_eq!(r.outcome, Outcome::Hit, "{r:?}");
}

#[test]
fn imagine_first_opens_the_turn_later() {
    let def = find("pitch-match").unwrap();
    let mut params = def.defaults;
    let mut plain = Drill::new(def.clone(), params, 0.0, 3);
    plain.next_take(T0);
    params.imagine_s = Some(2.0);
    let mut imagine = Drill::new(def.clone(), params, 0.0, 3);
    imagine.next_take(T0);
    let (a, _) = plain.take().unwrap().sing_window();
    let (b, _) = imagine.take().unwrap().sing_window();
    assert!((b - a - 2.0).abs() < 1e-9, "{a} {b}");
    // And the singer's turn, sung after the pause, is scored as usual.
    let target = plain.take().unwrap().target_midi();
    let mut mic = Mic::new(12.0);
    mic.add(b - 0.1, 1.0, 1.2, |_| target);
    let mut d = Drill::new(def, params, 0.0, 3);
    let r = scored(&run(&mut d, &mic, T0 + 11.0)).pop().unwrap();
    assert_eq!(r.outcome, Outcome::Hit);
}

/// One drone take: the drone in the mic at `leak_gain` for the whole take (0 = headphones), the
/// singer on the pattern.
fn drone_take(leak_gain: f32) -> TakeResult {
    let def = find("drone").unwrap();
    let mut params = def.defaults;
    params.reps = 1;
    let mut probe = Drill::new(def.clone(), params, 0.0, 5);
    probe.next_take(T0);
    let take = probe.take().unwrap();
    let task = take.task().clone();
    let Task::Drone { tonic, notes, .. } = task.clone() else { panic!() };
    let (sing_from, sing_to) = take.sing_window();
    let mut mic = Mic::new(25.0);
    if leak_gain > 0.0 {
        mic.add(T0 - 0.3, leak_gain, (sing_to - T0) as f32, move |_| tonic);
    }
    let each = 0.6;
    let dur = notes.len() as f32 * each;
    mic.add(sing_from - 0.1, 1.0, dur, move |t| notes[((t / each) as usize).min(notes.len() - 1)]);
    let mut d = Drill::new(def, params, 0.0, 5);
    scored(&run(&mut d, &mic, T0 + 24.0)).pop().expect("the drone take was scored")
}

#[test]
fn a_drone_take_on_headphones_is_scored_degree_by_degree() {
    let r = drone_take(0.0);
    let Detail::Drone(d) = &r.detail else { panic!("{r:?}") };
    assert!(!d.leak);
    assert_eq!(d.degrees.iter().map(|g| g.degree).collect::<Vec<_>>(), [1, 3, 5, 3, 1]);
    assert!(d.degrees.iter().all(|g| g.et_cents.is_some_and(|c| c.abs() < 15.0)), "{:?}", d.degrees);
    assert_eq!(r.outcome, Outcome::Hit);
    assert!(r.task.label().starts_with("1-3-5-3-1"), "{}", r.task.label());
}

#[test]
fn the_mic_hearing_the_drone_marks_the_take() {
    let r = drone_take(0.8);
    let Detail::Drone(d) = &r.detail else { panic!("{r:?}") };
    assert!(d.leak);
    assert_ne!(r.outcome, Outcome::Hit);
    assert!(vc_drills::cue::after_take(&r).contains("headphones"));
}
