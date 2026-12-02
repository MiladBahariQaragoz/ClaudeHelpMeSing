//! Pitch and loudness track of a whole recording (P4-04): the same 10 ms frames the app logs for a
//! take, made offline from audio. Used for references (a kept take, an imported recording, an old
//! model take) and to check that an imported recording is a single voice.

use crate::expression::ExprFrame;
use crate::pitch::PitchTracker;
use crate::pitch::mpm::{Mpm, MpmConfig};
use crate::voice::resample;

/// The tracker's sample rate.
pub const RATE: u32 = 48_000;
/// Frames are this far apart, seconds.
pub const HOP_S: f64 = 0.01;
/// Frames more than this far below the loudest stretch are left unvoiced (room noise, reverb).
const GATE_BELOW_PEAK_DB: f32 = 40.0;

/// Tracks `samples` (mono, any rate): one frame every 10 ms, time from the start of the audio.
pub fn track(samples: &[f32], sample_rate: u32) -> Vec<ExprFrame> {
    let x = if sample_rate == RATE { samples.to_vec() } else { resample(samples, sample_rate, RATE) };
    let mut mpm = Mpm::new(MpmConfig::default());
    let mut frames = Vec::new();
    mpm.push(&x, &mut frames);
    let peak = frames.iter().map(|f| f.level_dbfs).fold(f32::MIN, f32::max);
    mpm.set_gate_dbfs(peak - GATE_BELOW_PEAK_DB);
    mpm.reset();
    let mut frames = Vec::new();
    mpm.push(&x, &mut frames);
    frames
        .iter()
        .map(|f| ExprFrame {
            t: f.center_sample as f64 / f64::from(RATE),
            midi: f.f0_hz.map(|hz| 69.0 + 12.0 * (hz / 440.0).log2()),
            db: f.level_dbfs,
        })
        .collect()
}

/// Least share of harmonic energy in the first three harmonics for a voice. The user's 102 recorded
/// sung takes (laptop mic, every vowel) read 0.17 or more; a chord tracked at its missing common
/// fundamental reads almost 0.
pub const MIN_LOW_HARMONICS: f32 = 0.1;

/// How much a recording looks like one voice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceCheck {
    /// Seconds with a pitch.
    pub voiced_s: f32,
    /// Share of the loud frames (within 20 dB of the loudest) that have a pitch, 0–1.
    pub voiced_share: f32,
    /// Median share of the energy of the first ten harmonics that sits in the first three, 0–1.
    /// A voice puts most of its energy low in its own harmonic series; a chord tracked at its
    /// common (missing) fundamental has almost nothing there.
    pub low_harmonics: f32,
}

impl VoiceCheck {
    /// Enough clear voice to use as a reference.
    pub fn is_voice(&self) -> bool {
        self.voiced_s >= 1.0 && self.voiced_share >= 0.4 && self.low_harmonics >= MIN_LOW_HARMONICS
    }
}

/// Checks a recording (mono, any rate) against its track (from [`track`]).
pub fn voice_check(samples: &[f32], sample_rate: u32, frames: &[ExprFrame]) -> VoiceCheck {
    let x = if sample_rate == RATE { samples.to_vec() } else { resample(samples, sample_rate, RATE) };
    let peak = frames.iter().map(|f| f.db).fold(f32::MIN, f32::max);
    let loud: Vec<&ExprFrame> = frames.iter().filter(|f| f.db >= peak - 20.0).collect();
    let voiced: Vec<&ExprFrame> = frames.iter().filter(|f| f.midi.is_some()).collect();
    // Every fifth voiced frame is plenty for the harmonic check.
    let mut shares: Vec<f32> = voiced
        .iter()
        .step_by(5)
        .filter_map(|f| {
            let hz = 440.0 * 2f32.powf((f.midi? - 69.0) / 12.0);
            low_harmonic_share(&x, (f.t * f64::from(RATE)) as usize, hz)
        })
        .collect();
    shares.sort_by(f32::total_cmp);
    VoiceCheck {
        voiced_s: (voiced.len() as f64 * HOP_S) as f32,
        voiced_share: loud.iter().filter(|f| f.midi.is_some()).count() as f32 / loud.len().max(1) as f32,
        low_harmonics: shares.get(shares.len() / 2).copied().unwrap_or(0.0),
    }
}

/// Energy of harmonics 1–3 of `f0` over that of harmonics 1–10, in a 2048-sample Hann window
/// centered on `center` (single-bin DFTs at each harmonic). `None` at the edges.
fn low_harmonic_share(x: &[f32], center: usize, f0: f32) -> Option<f32> {
    const N: usize = 2048;
    let start = center.checked_sub(N / 2)?;
    let w = x.get(start..start + N)?;
    let power = |hz: f32| -> f32 {
        let k = std::f32::consts::TAU * hz / RATE as f32;
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, &v) in w.iter().enumerate() {
            let hann = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos();
            re += v * hann * (k * i as f32).cos();
            im -= v * hann * (k * i as f32).sin();
        }
        re * re + im * im
    };
    let h: Vec<f32> =
        (1..=10).map(|n| n as f32 * f0).filter(|&hz| hz < RATE as f32 / 2.0).map(power).collect();
    let total: f32 = h.iter().sum();
    (total > 0.0).then(|| h.iter().take(3).sum::<f32>() / total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    /// A sung-like tone: harmonics falling 6 dB per octave, a slight vibrato, `dur` seconds.
    fn voice(midi: impl Fn(f32) -> f32, dur: f32, sr: u32) -> Vec<f32> {
        let mut phase = 0.0f32;
        (0..(dur * sr as f32) as usize)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let hz = 440.0 * 2f32.powf((midi(t) + 0.2 * (TAU * 5.5 * t).sin() - 69.0) / 12.0);
                phase += TAU * hz / sr as f32;
                0.3 * (1..=12).map(|n| (phase * n as f32).sin() / n as f32).sum::<f32>()
            })
            .collect()
    }

    #[test]
    fn a_voice_is_tracked_and_passes_the_check() {
        // A falling third at 44.1 kHz: resampled, tracked every 10 ms.
        let x = voice(|t| if t < 1.0 { 57.0 } else { 53.0 }, 2.0, 44_100);
        let f = track(&x, 44_100);
        // The last window does not fit: a few frames short of 200.
        assert!((190..=200).contains(&f.len()), "{}", f.len());
        let at = |t: f64| f.iter().find(|x| (x.t - t).abs() < 0.006).and_then(|x| x.midi).unwrap();
        assert!((at(0.5) - 57.0).abs() < 0.3 && (at(1.5) - 53.0).abs() < 0.3, "{} {}", at(0.5), at(1.5));
        let c = voice_check(&x, 44_100, &f);
        assert!(c.is_voice(), "{c:?}");
    }

    #[test]
    fn a_chord_and_noise_are_not_a_voice() {
        let sr = 48_000;
        // C major triad, equal tempered, sine tones.
        let chord: Vec<f32> = (0..sr * 2)
            .map(|i| {
                let t = i as f32 / sr as f32;
                [60.0f32, 64.0, 67.0]
                    .iter()
                    .map(|m| 0.2 * (TAU * 440.0 * 2f32.powf((m - 69.0) / 12.0) * t).sin())
                    .sum::<f32>()
            })
            .collect();
        let c = voice_check(&chord, sr, &track(&chord, sr));
        assert!(!c.is_voice(), "{c:?}");
        let mut seed = 1u32;
        let noise: Vec<f32> = (0..sr * 2)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect();
        let c = voice_check(&noise, sr, &track(&noise, sr));
        assert!(!c.is_voice(), "{c:?}");
    }
}
