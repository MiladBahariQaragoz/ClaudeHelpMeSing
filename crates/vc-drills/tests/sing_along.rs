//! Sing-along takes through a simulated laptop speaker and room (P4-11): what the take plays goes
//! through a distorting speaker, a 20 ms path and a few reflections into the mic, on top of the
//! singer; the mic then goes through the echo canceller (or not) and the live pitch tracker.

use std::f32::consts::TAU;
use vc_drills::{Detail, Outcome, Shape, Take, TakeEvent, TakeResult, Task, Timing, Tone};
use vc_dsp::aec::{AecConfig, EchoCanceller};
use vc_dsp::notes::{PitchPoint, points_from_frames};
use vc_dsp::pitch::PitchTracker;
use vc_dsp::pitch::mpm::{Mpm, MpmConfig};
use vc_dsp::testsignals::{Timbre, noise, tone};

const SR: u32 = 48_000;
/// Take clock time at which the recording starts.
const T0: f64 = 100.0;

fn hz(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

/// What the speakers play: each tone as six harmonics with 10 ms fades (the drone a little softer).
fn render(tones: &[Tone], dur_s: f64) -> Vec<f32> {
    let mut out = vec![0.0f32; (dur_s * f64::from(SR)) as usize];
    for t in tones {
        let (midi, gain) = match t.shape {
            Shape::Steady(m) => (m, 0.05),
            Shape::Drone(m) => (m, 0.04),
            _ => continue,
        };
        let f0 = hz(midi);
        let start = (t.start_s * SR as f32) as usize;
        let len = (t.dur_s * SR as f32) as usize;
        for i in 0..len {
            let Some(o) = out.get_mut(start + i) else { break };
            let s = i as f32 / SR as f32;
            let fade = (s / 0.01).min((t.dur_s - s) / 0.01).clamp(0.0, 1.0);
            let v: f32 = (1..=6).map(|k| (TAU * f0 * k as f32 * s).sin() / k as f32).sum();
            *o += v * gain * fade;
        }
    }
    out
}

/// The speaker → mic path: soft clipping, 20 ms, then reflections over 60 ms, times `gain`.
fn speaker_path(far: &[f32], gain: f32) -> Vec<f32> {
    let taps = [(960usize, 1.0f32), (1300, 0.35), (1750, -0.2), (2400, 0.12), (3800, 0.06)];
    let driven: Vec<f32> = far.iter().map(|v| (2.0 * v).tanh() / 2.0).collect();
    let mut out = vec![0.0f32; far.len()];
    for (d, g) in taps {
        for (o, v) in out[d..].iter_mut().zip(&driven) {
            *o += v * g * gain;
        }
    }
    out
}

/// The singer: `notes` (MIDI) 0.6 s each from take time `at`, at `gain` of −12 dBFS.
fn singer(mic: &mut [f32], at: f64, notes: &[f32], gain: f32) {
    let notes = notes.to_vec();
    let dur = notes.len() as f32 * 0.6;
    let s =
        tone(
            "v",
            SR,
            Timbre::Voice,
            dur,
            40.0,
            move |t| hz(notes[((t / 0.6) as usize).min(notes.len() - 1)]),
        )
        .samples;
    // tone() starts with 0.3 s of silence.
    let start = ((at - 0.3 - T0) * f64::from(SR)) as usize;
    for (o, v) in mic[start..].iter_mut().zip(&s) {
        *o += v * gain;
    }
}

/// The mic as the pitch tracker gets it: through the canceller (fed what was played) or not.
fn points(mic: &[f32], far: &[f32], cancel: bool) -> Vec<PitchPoint> {
    let mut clean = Vec::new();
    if cancel {
        let mut aec = EchoCanceller::new(AecConfig::default());
        for (m, f) in mic.chunks(480).zip(far.chunks(480)) {
            aec.process(m, f, &mut clean);
        }
        clean.drain(..aec.latency().min(clean.len()));
    } else {
        clean = mic.to_vec();
    }
    let mut mpm = Mpm::new(MpmConfig::default());
    let mut frames = Vec::new();
    mpm.push(&clean, &mut frames);
    points_from_frames(&frames, SR).into_iter().map(|p| PitchPoint { t: p.t + T0, ..p }).collect()
}

/// Feeds the points as time passes and returns the score.
fn run(mut take: Take, points: &[PitchPoint]) -> TakeResult {
    let mut fed = 0;
    let mut now = T0;
    while now < T0 + 40.0 {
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
    panic!("the take was not scored");
}

/// Everything the take asks to be played, unison tones included.
fn played(take: &Take, events: &[TakeEvent]) -> Vec<Tone> {
    let mut tones: Vec<Tone> = events
        .iter()
        .filter_map(|e| match e {
            TakeEvent::Play(t) => Some(t.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    if take.along() {
        tones.extend(take.unison_tones());
    }
    tones
}

#[test]
fn a_drone_take_over_the_speakers_scores_the_singer_and_not_the_drone() {
    let degrees = vec![48.0, 52.0, 55.0, 52.0, 48.0];
    let task = Task::Drone { tonic: 48.0, notes: degrees.clone(), note_s: 0.6 };
    let timing = Timing { listen_s: 0.0, gap_s: 1.5, sing_s: 5.0 };
    let (take, events) = Take::start(timing, 0.0, task, 50.0, T0);
    let (sing_from, sing_to) = take.sing_window();
    let dur = sing_to - T0 + 1.0;
    let far = render(&played(&take, &events), dur);
    let mut mic = noise("room", SR, dur as f32, -60.0, false).samples;
    mic.truncate(far.len());
    for (m, e) in mic.iter_mut().zip(speaker_path(&far, 1.0)) {
        *m += e;
    }
    singer(&mut mic, sing_from + 0.2, &degrees, 0.8);

    // Without the canceller the mic hears the drone in the gap: the take is marked.
    let raw = run(take.clone(), &points(&mic, &far, false));
    let Detail::Drone(d) = &raw.detail else { panic!("{:?}", raw.detail) };
    assert!(d.leak, "the uncancelled drone should be heard in the gap");

    // With it, the gap is quiet and every degree the singer sang is scored.
    let r = run(take, &points(&mic, &far, true));
    let Detail::Drone(d) = &r.detail else { panic!("{:?}", r.detail) };
    assert!(!d.leak, "the canceller left the drone in the gap");
    assert_eq!(d.melody.kept(), d.melody.expected(), "{:?}", d.melody);
    assert_eq!(r.outcome, Outcome::Hit, "{:?}", d.degrees);
}

#[test]
fn a_unison_scale_with_a_strong_leak_is_marked_and_a_clean_one_is_scored() {
    let notes = vec![48.0, 50.0, 52.0, 53.0, 55.0];
    let timing = Timing { listen_s: 3.0, gap_s: 1.0, sing_s: 6.0 };
    let (take, events) = Take::start(timing, 0.0, Task::Scale { notes: notes.clone() }, 50.0, T0);
    let take = take.with_along(true);
    assert!(take.along());
    let unison = take.unison_tones();
    assert_eq!(unison.len(), 5);
    assert!((unison[0].start_s - 4.0).abs() < 1e-6, "the reference again from the start of the turn");
    let (sing_from, sing_to) = take.sing_window();
    let dur = sing_to - T0 + 1.0;
    let far = render(&played(&take, &events), dur);
    let room = noise("room", SR, dur as f32, -60.0, false).samples;

    // Speakers as loud as the voice and no canceller: the reference is heard while it plays alone.
    let mut mic: Vec<f32> = room.iter().zip(speaker_path(&far, 2.5)).map(|(n, e)| n + e).collect();
    singer(&mut mic, sing_from + 0.1, &notes, 0.8);
    let leaky = run(take.clone(), &points(&mic, &far, false));
    assert!(leaky.leak, "a strong leak must mark the take");

    // The same speakers through the canceller: the singer is scored, singing over the reference.
    let cancelled = run(take.clone(), &points(&mic, &far, true));
    assert!(!cancelled.leak, "the canceller left the reference in the mic");
    assert_eq!(cancelled.outcome, Outcome::Hit, "{:?}", cancelled.detail);

    // Headphones (the mic hears only the singer): the same singing is scored, not marked.
    let mut mic = room.clone();
    mic.truncate(far.len());
    singer(&mut mic, sing_from + 0.1, &notes, 0.8);
    let clean = run(take, &points(&mic, &far, false));
    assert!(!clean.leak);
    assert_eq!(clean.outcome, Outcome::Hit, "{:?}", clean.detail);
}
