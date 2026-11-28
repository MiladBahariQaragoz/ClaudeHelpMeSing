//! Note segmentation on audio: synthetic sung phrases go through the live pitch tracker and the
//! segmenter, as in the app.

use vc_dsp::notes::{GlideKind, points_from_frames, segment};
use vc_dsp::pitch::PitchTracker;
use vc_dsp::pitch::mpm::{Mpm, MpmConfig};
use vc_dsp::testsignals::{PAD_S, Timbre, tone};

const SR: u32 = 48_000;

fn midi_hz(m: f32) -> f32 {
    440.0 * 2f32.powf((m - 69.0) / 12.0)
}

/// Runs a pitch curve (MIDI over seconds) through synthesis, MPM and segmentation.
fn sing(dur_s: f32, curve: impl Fn(f32) -> f32) -> vc_dsp::notes::Segmentation {
    let sig = tone("phrase", SR, Timbre::Voice, dur_s, 35.0, |t| midi_hz(curve(t)));
    let mut mpm = Mpm::new(MpmConfig::default());
    let mut frames = Vec::new();
    mpm.push(&sig.samples, &mut frames);
    segment(&points_from_frames(&frames, SR), 0.01)
}

#[test]
fn scooped_legato_phrase_with_vibrato() {
    // Scoop into A3 (+8 cents) with vibrato, legato glide up to C#4 (−12 cents), held, small fall.
    let s = sing(2.6, |t| {
        let vib = 0.4 * (std::f32::consts::TAU * 5.8 * t).sin();
        match t {
            t if t < 0.18 => 57.08 - 1.2 * (1.0 - t / 0.18),
            t if t < 1.2 => 57.08 + vib * ((t - 0.18) / 0.3).min(1.0),
            t if t < 1.45 => 57.08 + 3.8 * ((t - 1.2) / 0.25),
            t if t < 2.4 => 60.88,
            t => 60.88 - 1.5 * ((t - 2.4) / 0.2),
        }
    });
    assert_eq!(s.notes.len(), 2, "{s:#?}");
    let (a, b) = (s.notes[0], s.notes[1]);
    assert!((a.cents_error(57.0) - 8.0).abs() < 6.0, "A3 error {}", a.cents_error(57.0));
    assert!((b.cents_error(61.0) + 12.0).abs() < 4.0, "C#4 error {}", b.cents_error(61.0));
    assert!(a.onset_cents.unwrap() < -30.0, "scoop shows in onset: {:?}", a.onset_cents);
    let kinds: Vec<GlideKind> = s.glides.iter().map(|g| g.kind).collect();
    assert_eq!(kinds, [GlideKind::Attack, GlideKind::Transition, GlideKind::Release], "{:#?}", s.glides);
    // Times are on the signal's clock (tone() pads 0.3 s of silence in front).
    assert!((a.voiced_start_s - f64::from(PAD_S)).abs() < 0.06, "voice starts at {}", a.voiced_start_s);
}

#[test]
fn frame_jitter_does_not_split_a_note() {
    // ±12 cents of fast random wobble, like a real untrained voice on a held note.
    let mut seed = 7u32;
    let jitter: Vec<f32> = (0..200)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) as f32 / 16_777_216.0 - 0.5) * 0.24
        })
        .collect();
    let s = sing(1.5, |t| 52.0 + jitter[((t * 100.0) as usize).min(199)]);
    assert_eq!(s.notes.len(), 1, "{s:#?}");
    assert!(s.notes[0].cents_error(52.0).abs() < 5.0);
}
