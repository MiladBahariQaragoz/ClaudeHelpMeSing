//! Drives drills with synthetic audio, as the app will: the audio goes through the live pitch
//! tracker, pitch points are fed as time passes, and the drill is ticked every 20 ms.

use vc_drills::def::find;
use vc_drills::{DrillEvent, Outcome, PitchMatch, Stage, TakeEvent, TakeResult};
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
fn run(drill: &mut PitchMatch, mic: &Mic, until: f64) -> Vec<DrillEvent> {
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
    let mut drill = PitchMatch::new(def.clone(), params, 0.0, 42);
    let target = {
        let ev = drill.next_take(T0);
        let Some(DrillEvent::TakeStarted { target_midi, .. }) = ev.first() else { panic!() };
        *target_midi
    };
    let (sing_from, _) = drill.take().unwrap().sing_window();
    let mut mic = Mic::new(10.0);
    // The reference tone leaking from the speakers into the mic (spike S4: about as loud as a voice).
    mic.add(T0 - 0.3, leak_gain, def.timing.listen_s, |_| target);
    if sing_dur > 0.0 {
        mic.add(sing_from - 0.1, 1.0, sing_dur, |t| sung(t) + target);
    }
    // Re-run from a fresh drill with the same seed so `run` sees the take start.
    let mut drill = PitchMatch::new(def, params, 0.0, 42);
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
    let mut drill = PitchMatch::new(def, params, 0.0, 1);
    let ev = drill.next_take(T0);
    let Some(DrillEvent::TakeStarted { target_midi, .. }) = ev.first() else { panic!() };
    let target = *target_midi;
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
    let mut probe = PitchMatch::new(def.clone(), params, 0.0, 7);
    let mut mic = Mic::new(80.0);
    let mut targets = Vec::new();
    let mut now = T0;
    for _ in 0..params.reps {
        let ev = probe.next_take(now);
        let Some(DrillEvent::TakeStarted { target_midi, .. }) = ev.first() else { panic!() };
        targets.push(*target_midi);
        let (from, to) = probe.take().unwrap().sing_window();
        let t = *target_midi;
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
    let mut drill = PitchMatch::new(def, params, 0.0, 7);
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
    let (mut a, mut b) = (
        PitchMatch::new(def.clone(), def.defaults, 0.0, 3),
        PitchMatch::new(def.clone(), def.defaults, 0.2, 3),
    );
    a.next_take(T0);
    b.next_take(T0);
    let (fa, _) = a.take().unwrap().sing_window();
    let (fb, _) = b.take().unwrap().sing_window();
    assert!((fb - fa - 0.2).abs() < 1e-9);
}
