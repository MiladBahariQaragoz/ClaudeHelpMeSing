//! Every reference tone in the drill range must be heard at exactly its pitch by our own tracker,
//! including the laptop voicing whose fundamental is mostly removed.

use vc_core::{cents_between, midi_to_hz};
use vc_dsp::pitch::PitchTracker;
use vc_dsp::pitch::mpm::{Mpm, MpmConfig};
use vc_synth::{Speaker, reference_tone, siren_hz, siren_tone};

#[test]
fn a2_to_c6_track_within_three_cents() {
    // A2 = MIDI 45, C6 = MIDI 84.
    for speaker in [Speaker::Laptop, Speaker::FullRange] {
        for midi in 45..=84 {
            let hz = midi_to_hz(f64::from(midi)) as f32;
            let tone = reference_tone(hz, 1.0, 48_000, speaker);
            let mut mpm = Mpm::new(MpmConfig::default());
            let mut frames = Vec::new();
            mpm.push(&tone, &mut frames);
            let mut f0: Vec<f32> = frames.iter().filter_map(|f| f.f0_hz).collect();
            assert!(f0.len() > 60, "{speaker:?} MIDI {midi}: only {} voiced frames", f0.len());
            f0.sort_by(|a, b| a.total_cmp(b));
            let median = f0[f0.len() / 2];
            let err = cents_between(f64::from(hz), f64::from(median)).expect("positive frequencies");
            assert!(err.abs() < 3.0, "{speaker:?} MIDI {midi}: {median} Hz is {err:+.1} cents off");
        }
    }
}

#[test]
fn a_siren_is_tracked_along_its_whole_glide() {
    // A2 up to A3 and back in 4 s, voiced for the laptop speakers.
    let (low, top) = (110.0, 220.0);
    let tone = siren_tone(low, top, 4.0, 48_000, Speaker::Laptop);
    let mut mpm = Mpm::new(MpmConfig::default());
    let mut frames = Vec::new();
    mpm.push(&tone, &mut frames);
    let mut checked = 0;
    for f in &frames {
        let Some(hz) = f.f0_hz else { continue };
        let t = f.center_sample as f32 / 48_000.0;
        if !(0.2..3.8).contains(&t) {
            continue;
        }
        let want = siren_hz(low, top, t / 4.0);
        let err = cents_between(f64::from(want), f64::from(hz)).unwrap();
        assert!(err.abs() < 25.0, "at {t:.2} s: {hz:.1} Hz, want {want:.1} ({err:+.0} cents)");
        checked += 1;
    }
    assert!(checked > 300, "only {checked} voiced frames");
    assert!((siren_hz(low, top, 0.5) - top).abs() < 1e-3 && (siren_hz(low, top, 1.0) - low).abs() < 1e-3);
}
