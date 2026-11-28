//! Every reference tone in the drill range must be heard at exactly its pitch by our own tracker,
//! including the laptop voicing whose fundamental is mostly removed.

use vc_core::{cents_between, midi_to_hz};
use vc_dsp::pitch::PitchTracker;
use vc_dsp::pitch::mpm::{Mpm, MpmConfig};
use vc_synth::{Speaker, reference_tone};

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
