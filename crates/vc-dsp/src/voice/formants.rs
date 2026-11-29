//! Formants per frame (Burg LPC, set up as Praat's "To Formant (burg)") and apparent vocal tract
//! length from their spacing.
//!
//! Formants show the shape of the vocal tract: F1 rises as the jaw opens (research 2.2: mouth
//! opening from sound), F2 follows the tongue front to back. Apparent vocal tract length is a
//! relative measure only: a lowered larynx lengthens the tract and lowers every formant (research
//! 14.6), so a shorter value on high notes than on low ones suggests the larynx rising.

use super::lpc::{burg, formants_from_lpc};
use super::resample::resample;
use super::tone::pre_emphasize;
use crate::notes::PitchPoint;

/// Highest formant looked for, Hz; the signal is resampled to twice this (Praat: 5000 Hz for a
/// male voice, 5500 Hz for a female voice).
pub const MAX_FORMANT_HZ: u32 = 5000;
/// LPC order: two per formant, five formants (Praat's default).
const ORDER: usize = 10;
/// Gaussian window, physical length (Praat: 25 ms effective, doubled).
const WINDOW_S: f64 = 0.05;
/// Widest root still counted as a formant, Hz.
const MAX_BANDWIDTH_HZ: f64 = 600.0;
/// Formants are unreliable above this pitch: the harmonics are too far apart to outline them.
pub const MAX_F0_HZ: f32 = 350.0;
/// Speed of sound in the warm, moist air of the vocal tract, cm/s.
const SPEED_OF_SOUND_CM_S: f64 = 35_000.0;

/// F1–F3 at one moment, Hz (`None` when not found).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FormantFrame {
    pub t: f64,
    pub f1: Option<f32>,
    pub f2: Option<f32>,
    pub f3: Option<f32>,
}

impl FormantFrame {
    /// The three formants, when all were found.
    pub fn all(&self) -> Option<[f32; 3]> {
        Some([self.f1?, self.f2?, self.f3?])
    }
}

/// Measures formants of 10 kHz audio prepared once for a whole take.
#[derive(Debug)]
pub struct FormantAnalyzer {
    y: Vec<f32>,
    window: Vec<f64>,
}

impl FormantAnalyzer {
    /// Resamples and pre-emphasizes `x` (at `sample_rate`).
    pub fn new(x: &[f32], sample_rate: u32) -> Self {
        let rate = 2 * MAX_FORMANT_HZ;
        let mut y = resample(x, sample_rate, rate);
        pre_emphasize(&mut y, rate, 50.0);
        let n = (WINDOW_S * f64::from(rate)) as usize;
        let edge = (-12.0f64).exp();
        let window = (0..n)
            .map(|i| {
                let u = (i as f64 + 0.5) / n as f64;
                ((-12.0 * (u - 0.5).powi(2)).exp() - edge) / (1.0 - edge)
            })
            .collect();
        Self { y, window }
    }

    /// Formants of the frame centered at `t` seconds.
    pub fn at(&self, t: f64) -> FormantFrame {
        let none = FormantFrame { t, f1: None, f2: None, f3: None };
        let rate = f64::from(2 * MAX_FORMANT_HZ);
        let half = self.window.len() / 2;
        let c = (t * rate).round() as usize;
        if c < half || c + half > self.y.len() {
            return none;
        }
        let frame: Vec<f64> = self.y[c - half..c - half + self.window.len()]
            .iter()
            .zip(&self.window)
            .map(|(v, w)| f64::from(*v) * w)
            .collect();
        let Some(a) = burg(&frame, ORDER) else { return none };
        // Like Praat, roots between 50 Hz and the maximum minus 50 Hz, lowest first; unlike Praat,
        // very wide ones are dropped: they shape the overall tilt, not a resonance, and would
        // otherwise be counted as F2 between a real F1 and F2.
        let f: Vec<f32> = formants_from_lpc(&a, rate)
            .into_iter()
            .filter(|f| f.hz < f64::from(MAX_FORMANT_HZ) - 50.0 && f.bandwidth_hz < MAX_BANDWIDTH_HZ)
            .map(|f| f.hz as f32)
            .collect();
        FormantFrame { t, f1: f.first().copied(), f2: f.get(1).copied(), f3: f.get(2).copied() }
    }
}

/// Formants at every voiced point of `pitch` (times in seconds from the start of `x`) whose pitch
/// is at most [`MAX_F0_HZ`].
pub fn formant_track(x: &[f32], sample_rate: u32, pitch: &[PitchPoint]) -> Vec<FormantFrame> {
    let a = FormantAnalyzer::new(x, sample_rate);
    pitch
        .iter()
        .filter(|p| p.midi.is_some_and(|m| 440.0 * 2f32.powf((m - 69.0) / 12.0) <= MAX_F0_HZ))
        .map(|p| a.at(p.t))
        .collect()
}

/// Apparent vocal tract length, cm, from F1–F3 of a uniform tube closed at the glottis
/// (`Fn = (2n − 1)·c / 4L`): the formant spacing is fitted through the origin, then `L = c / 2ΔF`.
pub fn vocal_tract_length_cm(f: [f32; 3]) -> f32 {
    let (num, den) = f.iter().enumerate().fold((0.0f64, 0.0f64), |(n, d), (i, &hz)| {
        let k = i as f64 + 0.5;
        (n + f64::from(hz) * k, d + k * k)
    });
    (SPEED_OF_SOUND_CM_S / (2.0 * num / den)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testsignals::vowel;

    fn median(mut v: Vec<f32>) -> f32 {
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    }

    #[test]
    fn synthetic_vowels_give_their_formants() {
        // /a/, /i/ and /u/ of an adult male on low notes, and /a/ and /i/ on G3. LPC pulls a
        // formant toward the nearest harmonic, so the low F1 of /i/ and /u/ (one or two harmonics
        // below it) and every vowel on G3 (harmonics 196 Hz apart) get a wider tolerance. Praat
        // gives the same F1 on these signals (280 Hz for the /i/ on 130 Hz).
        for (f0, want, tol) in [
            (110.0, [700.0, 1220.0, 2600.0], 0.05),
            (130.0, [300.0, 2250.0, 3000.0], 0.08),
            (98.0, [320.0, 870.0, 2250.0], 0.07),
            (196.0, [700.0, 1220.0, 2600.0], 0.10),
            (196.0, [300.0, 2250.0, 3000.0], 0.10),
        ] {
            let s = vowel(48_000, f0, want, 1.0);
            let pts: Vec<PitchPoint> = (30..100)
                .map(|k| PitchPoint { t: k as f64 * 0.01, midi: Some(69.0 + 12.0 * (f0 / 440.0).log2()) })
                .collect();
            let tr = formant_track(&s, 48_000, &pts);
            for (k, w) in want.iter().enumerate() {
                let got = median(tr.iter().filter_map(|f| [f.f1, f.f2, f.f3][k]).collect());
                assert!((got - w).abs() / w < tol, "F{} at {f0} Hz: {got} vs {w}", k + 1);
            }
        }
    }

    #[test]
    fn a_uniform_tube_has_its_own_length() {
        // A 17.5 cm tube: 500, 1500, 2500 Hz.
        assert!((vocal_tract_length_cm([500.0, 1500.0, 2500.0]) - 17.5).abs() < 0.01);
        // Every formant 10% lower → a 10% longer tract.
        let l = vocal_tract_length_cm([450.0, 1350.0, 2250.0]);
        assert!((l / 17.5 - 1.0 / 0.9).abs() < 0.001, "{l}");
    }
}
