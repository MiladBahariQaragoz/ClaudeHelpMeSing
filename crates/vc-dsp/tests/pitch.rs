//! Live tracker and offline tracker against synthetic signals with known pitch.

use vc_dsp::pitch::mpm::{Mpm, MpmConfig};
use vc_dsp::pitch::offline::pyin_track;
use vc_dsp::pitch::{PitchFrame, PitchTracker};
use vc_dsp::testsignals::{PAD_S, Timbre, standard_suite, tone};

const SR: u32 = 48_000;

fn run(cfg: MpmConfig, samples: &[f32], chunk: usize) -> Vec<PitchFrame> {
    let mut t = Mpm::new(cfg);
    let mut out = Vec::new();
    for c in samples.chunks(chunk) {
        t.push(c, &mut out);
    }
    out
}

fn cents(a: f32, b: f32) -> f32 {
    1200.0 * (a / b).log2()
}

#[test]
fn standard_suite_is_accurate_and_quiet() {
    let (mut voiced, mut hits, mut gross, mut unvoiced, mut false_voiced) = (0, 0, 0, 0, 0);
    let mut errors = Vec::new();
    for s in standard_suite(SR) {
        let tone_start = (PAD_S * SR as f32) as usize;
        let tone_end = s.truth.iter().rposition(|&f| f > 0.0).unwrap_or(0);
        for f in run(MpmConfig::default(), &s.samples, 480) {
            let c = f.center_sample as usize;
            let edge = c.abs_diff(tone_start) < 7200 || c.abs_diff(tone_end) < 4800;
            if edge || c >= s.truth.len() {
                continue;
            }
            let truth = s.truth[c];
            if truth > 0.0 {
                voiced += 1;
                if let Some(f0) = f.f0_hz {
                    hits += 1;
                    let e = cents(f0, truth).abs();
                    if e > 50.0 {
                        gross += 1;
                        eprintln!("gross error in {}: {f0:.1} Hz vs {truth:.1} Hz", s.name);
                    }
                    errors.push(e);
                }
            } else {
                unvoiced += 1;
                if f.f0_hz.is_some() {
                    false_voiced += 1;
                    eprintln!("false voicing in {}", s.name);
                }
            }
        }
    }
    errors.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = errors[errors.len() / 2];
    assert!(hits as f32 / voiced as f32 > 0.99, "voiced recall {hits}/{voiced}");
    assert_eq!(gross, 0, "gross errors");
    assert_eq!(false_voiced, 0, "false voicing in {unvoiced} unvoiced frames");
    assert!(median < 2.0, "median error {median} cents");
}

#[test]
fn chunk_size_does_not_change_results() {
    let s = tone("vibrato", SR, Timbre::Voice, 1.0, 30.0, |t| 220.0 * (1.0 + 0.03 * (t * 30.0).sin()));
    let a = run(MpmConfig::default(), &s.samples, 480);
    let b = run(MpmConfig::default(), &s.samples, 97);
    let c = run(MpmConfig::default(), &s.samples, 4096);
    assert_eq!(a, b);
    assert_eq!(a, c);
}

#[test]
fn first_correct_value_arrives_quickly() {
    let s = tone("A3", SR, Timbre::Voice, 1.0, 30.0, |_| 220.0);
    let onset = (PAD_S * SR as f32) as u64;
    let mut t = Mpm::new(MpmConfig::default());
    let mut out = Vec::new();
    let mut fed = 0u64;
    let mut first_ok = None;
    for c in s.samples.chunks(480) {
        t.push(c, &mut out);
        fed += c.len() as u64;
        if first_ok.is_none() && out.iter().any(|f| f.f0_hz.is_some_and(|f0| cents(f0, 220.0).abs() < 50.0)) {
            first_ok = Some(fed - onset);
        }
    }
    let ms = first_ok.expect("never voiced") as f32 / 48.0;
    assert!(ms <= 50.0, "first correct value after {ms} ms");
}

#[test]
fn loudness_gate_follows_the_noise_floor() {
    let s = tone("quiet A3", SR, Timbre::Voice, 1.0, 40.0, |_| 220.0);
    let quiet: Vec<f32> = s.samples.iter().map(|v| v * 0.01).collect(); // about −52 dBFS RMS
    let voiced = |gate| {
        run(MpmConfig { gate_dbfs: gate, ..MpmConfig::default() }, &quiet, 480)
            .iter()
            .filter(|f| f.f0_hz.is_some())
            .count()
    };
    assert!(voiced(-70.0) > 50, "should track above a low gate");
    assert_eq!(voiced(-40.0), 0, "should be silent below a high gate");
}

#[test]
fn zero_nsdf_margin_would_cause_sub_octave_errors() {
    // Guards the reason the default margin is above zero.
    let s = tone("steady A3", SR, Timbre::Voice, 1.0, 30.0, |_| 220.0);
    // Without the continuity check, which would otherwise hide the plain margin.
    let cfg = MpmConfig { octave_nsdf_margin: Some(0.0), octave_hold_margin: None, ..MpmConfig::default() };
    let low = run(cfg, &s.samples, 480).iter().filter(|f| f.f0_hz.is_some_and(|f0| f0 < 150.0)).count();
    let fixed = run(MpmConfig::default(), &s.samples, 480)
        .iter()
        .filter(|f| f.f0_hz.is_some_and(|f0| f0 < 150.0))
        .count();
    assert_eq!(fixed, 0);
    assert!(low > 0, "expected margin 0.0 to halve some frames");
}

#[test]
fn offline_pyin_finds_the_pitch() {
    let s = tone("D3", SR, Timbre::Voice, 1.5, 30.0, |_| 146.8);
    let frames = pyin_track(&s.samples, SR).unwrap();
    let voiced: Vec<f32> = frames.iter().filter_map(|f| f.f0_hz).collect();
    assert!(voiced.len() > 40, "only {} voiced frames", voiced.len());
    let bad = voiced.iter().filter(|f| cents(**f, 146.8).abs() > 50.0).count();
    assert!(bad * 20 < voiced.len(), "{bad} of {} frames off", voiced.len());
}

/// A steady sung note whose cycles alternate very slightly (a faint subharmonic at half the pitch,
/// as in a slightly rough voice): the NSDF peaks at the period and at twice the period are both
/// near 1, and the chosen octave used to flicker down for single frames (the user's held G#3,
/// 2026-11-29). With the continuity check the note stays in its octave.
#[test]
fn a_held_note_with_a_faint_subharmonic_stays_in_its_octave() {
    let sr = 48_000.0f32;
    let f0 = 207.65; // G#3
    let n = (2.0 * sr) as usize;
    let mut x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            let mut v = 0.0;
            for k in 1..=12 {
                v += (std::f32::consts::TAU * f0 * k as f32 * t).sin() / k as f32;
            }
            // Subharmonic strength wanders between 0 and 15% of the fundamental. At 20% and more
            // (period doubling, as in vocal fry) the lower octave is a fair answer, and the check
            // keeps whichever octave the note started in.
            let a = 0.15 * (0.5 + 0.5 * (std::f32::consts::TAU * 1.3 * t).sin());
            v + a * (std::f32::consts::TAU * f0 / 2.0 * t).sin()
        })
        .collect();
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    x.iter_mut().for_each(|v| *v *= 0.25 / peak);
    let octave_down = |cfg: MpmConfig| {
        let mut t = Mpm::new(cfg);
        let mut out = Vec::new();
        t.push(&x, &mut out);
        let voiced: Vec<f32> = out.iter().filter_map(|f| f.f0_hz).collect();
        voiced.iter().filter(|&&f| (1200.0 * (f / f0).log2() + 1200.0).abs() < 100.0).count() as f32
            / voiced.len() as f32
    };
    let without = octave_down(MpmConfig { octave_hold_margin: None, ..MpmConfig::default() });
    let with = octave_down(MpmConfig::default());
    eprintln!("octave-down frames: without continuity {:.1}%, with {:.1}%", without * 100.0, with * 100.0);
    assert!(without > 0.05, "the signal should provoke the flicker: {without}");
    assert!(with < 0.01, "{with}");
}
