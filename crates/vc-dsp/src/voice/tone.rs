//! Tone measures: smoothed cepstral peak prominence (CPPS), singing power ratio (SPR) and H1–H2.
//!
//! - **CPPS** (Hillenbrand's measure, computed the way Praat's `PowerCepstrogram` does it): how far
//!   the cepstral peak at the voice's period stands above the cepstrum's trend line, in dB. A clear,
//!   periodic voice has a tall peak; breathiness, roughness and noise lower it. The most robust
//!   voice-quality measure in an ordinary room (research section 7).
//! - **SPR**: the strongest spectral peak in 0–2 kHz minus the strongest in 2–4 kHz, dB. Smaller
//!   means more energy in the "ring" band. A personal trend, compared on the same note and vowel.
//! - **H1–H2**: level of the first harmonic minus the second, dB. Higher tends to mean a breathier,
//!   lighter phonation; lower a firmer, more pressed one. Within-take contrast only: vowels and
//!   the mic's bass roll-off move it too.

use super::resample::resample;
use super::spectrum::{SpectrumAnalyzer, Window};
use crate::notes::PitchPoint;
use realfft::RealFftPlanner;
use std::f32::consts::PI;

/// Analysis rate for the cepstrum (Praat: maximum frequency 5 kHz).
const CEPSTRUM_RATE: u32 = 10_000;
/// Cepstrum window: Praat's Gaussian, physically twice its analysis width of three periods of
/// 60 Hz.
const CEPSTRUM_WINDOW_S: f64 = 0.1;
/// Cepstrogram time step (Praat: 2 ms).
const CEPSTRUM_HOP_S: f64 = 0.002;
const CEPSTRUM_FFT: usize = 1024;
/// Smoothing: frames on each side in time (±10 ms, Praat's 20 ms) and bins on each side in
/// quefrency (±0.2 ms, Praat's 0.5 ms window).
const SMOOTH_TIME: usize = 5;
const SMOOTH_QUEFRENCY: usize = 2;
/// Trend line fitted from this quefrency up (Praat: 1 ms).
const TREND_FROM_S: f64 = 0.001;

/// Window for SPR and H1–H2 (long enough to separate harmonics of 80 Hz).
const SPECTRUM_WINDOW_S: f64 = 0.04;

/// Beyond these the second band or harmonic is missing rather than weak, dB.
const MAX_SPR_DB: f32 = 60.0;
const MAX_H1_H2_DB: f32 = 40.0;

/// Tone measures at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToneFrame {
    pub t: f64,
    pub cpps_db: Option<f32>,
    pub spr_db: Option<f32>,
    pub h1_h2_db: Option<f32>,
}

/// Power cepstra of a signal, smoothed in time and quefrency, in dB.
#[derive(Clone, Debug)]
pub struct Cepstrogram {
    /// Time of frame 0's center, seconds from the start of the signal.
    pub first_t: f64,
    pub hop_s: f64,
    /// Quefrency of one bin, seconds.
    pub bin_s: f64,
    pub frames: Vec<Vec<f32>>,
}

/// First-order pre-emphasis from `from_hz` (Praat's default for cepstra and formants: 50 Hz).
pub fn pre_emphasize(x: &mut [f32], sample_rate: u32, from_hz: f32) {
    let a = (-2.0 * PI * from_hz / sample_rate as f32).exp();
    for i in (1..x.len()).rev() {
        x[i] -= a * x[i - 1];
    }
}

impl Cepstrogram {
    /// Computes the smoothed cepstrogram of `x`.
    pub fn new(x: &[f32], sample_rate: u32) -> Self {
        let mut y = resample(x, sample_rate, CEPSTRUM_RATE);
        pre_emphasize(&mut y, CEPSTRUM_RATE, 50.0);
        let sr = f64::from(CEPSTRUM_RATE);
        let win = (CEPSTRUM_WINDOW_S * sr) as usize;
        let hop = (CEPSTRUM_HOP_S * sr) as usize;
        let mut spec = SpectrumAnalyzer::with_window(Window::Gaussian, win, CEPSTRUM_FFT, CEPSTRUM_RATE);
        let mut planner = RealFftPlanner::<f32>::new();
        let inv = planner.plan_fft_inverse(CEPSTRUM_FFT);
        let mut cin = inv.make_input_vec();
        let mut cout = inv.make_output_vec();
        let mut raw: Vec<Vec<f32>> = Vec::new();
        let trend_from = (TREND_FROM_S * sr).round() as usize;
        let mut start = 0;
        while start + win <= y.len() {
            let s = spec.spectrum(&y[start..start + win]);
            for (c, &db) in cin.iter_mut().zip(&s.power_db) {
                *c = realfft::num_complex::Complex::new(db, 0.0);
            }
            if inv.process(&mut cin, &mut cout).is_err() {
                break;
            }
            // Power cepstrum (squared), then flattened: the dB trend line is subtracted and the
            // result kept as linear power of at least 1 (Praat's "subtract tilt before smoothing").
            let mut c: Vec<f32> = cout[..CEPSTRUM_FFT / 2].iter().map(|v| v * v).collect();
            let db: Vec<f32> = c.iter().map(|v| 10.0 * (v + 1e-30).log10()).collect();
            if let Some((m, b)) = trend_line(&db, trend_from) {
                for (j, v) in c.iter_mut().enumerate() {
                    *v = 10f32.powf((db[j] - (m * j as f32 + b)).max(0.0) / 10.0);
                }
            }
            raw.push(c);
            start += hop;
        }
        // Smooth the linear values over time, then over quefrency (running means), and only then
        // go to dB, as Praat does.
        let n = raw.len();
        let bins = CEPSTRUM_FFT / 2;
        let frames = (0..n)
            .map(|i| {
                let (a, b) = (i.saturating_sub(SMOOTH_TIME), (i + SMOOTH_TIME).min(n - 1));
                let mut t: Vec<f32> = vec![0.0; bins];
                for f in &raw[a..=b] {
                    t.iter_mut().zip(f).for_each(|(s, v)| *s += v);
                }
                let k = (b - a + 1) as f32;
                t.iter_mut().for_each(|s| *s /= k);
                (0..bins)
                    .map(|q| {
                        let (qa, qb) =
                            (q.saturating_sub(SMOOTH_QUEFRENCY), (q + SMOOTH_QUEFRENCY).min(bins - 1));
                        let mean = t[qa..=qb].iter().sum::<f32>() / (qb - qa + 1) as f32;
                        10.0 * (mean + 1e-30).log10()
                    })
                    .collect()
            })
            .collect();
        Self { first_t: win as f64 / 2.0 / sr, hop_s: hop as f64 / sr, bin_s: 1.0 / sr, frames }
    }

    /// CPPS of frame `i`, searching periods of `min_hz..=max_hz`.
    pub fn cpps(&self, i: usize, min_hz: f32, max_hz: f32) -> Option<f32> {
        let c = self.frames.get(i)?;
        let bin = |hz: f32| (1.0 / (f64::from(hz) * self.bin_s)).round() as usize;
        let (lo, hi) = (bin(max_hz).max(2), bin(min_hz).min(c.len() - 2));
        if lo >= hi {
            return None;
        }
        let (p, &peak) = c[lo..=hi].iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
        let p = lo + p;
        let (l, r) = (c[p - 1], c[p + 1]);
        let denom = l - 2.0 * peak + r;
        let shift = if denom.abs() > 1e-9 { (0.5 * (l - r) / denom).clamp(-0.5, 0.5) } else { 0.0 };
        let peak_db = peak - 0.25 * (l - r) * shift;
        let (slope, icept) = trend_line(c, (TREND_FROM_S / self.bin_s).round() as usize)?;
        Some(peak_db - (slope * (p as f32 + shift) + icept))
    }

    /// The frame nearest to time `t`.
    pub fn frame_at(&self, t: f64) -> Option<usize> {
        let i = ((t - self.first_t) / self.hop_s).round();
        (i >= 0.0 && (i as usize) < self.frames.len()).then_some(i as usize)
    }
}

/// Robust straight line through `c[from..]`: the "incomplete" Theil–Sen fit Praat uses for its
/// robust trend line (median slope of point pairs half the range apart, then the median intercept),
/// so the cepstral peak itself does not tilt the line.
fn trend_line(c: &[f32], from: usize) -> Option<(f32, f32)> {
    let ys = c.get(from..)?;
    let n = ys.len();
    if n < 4 {
        return None;
    }
    let half = n / 2;
    let mut slopes: Vec<f32> = (0..n - half).map(|i| (ys[i + half] - ys[i]) / half as f32).collect();
    slopes.sort_by(f32::total_cmp);
    let m = slopes[slopes.len() / 2];
    let mut icepts: Vec<f32> = ys.iter().enumerate().map(|(i, &y)| y - m * (from + i) as f32).collect();
    icepts.sort_by(f32::total_cmp);
    Some((m, icepts[n / 2]))
}

/// CPPS of a whole stretch of voice: the mean over its frames (as Praat's "Get CPPS"), searching
/// periods of `min_hz..=max_hz`.
pub fn cpps(x: &[f32], sample_rate: u32, min_hz: f32, max_hz: f32) -> Option<f32> {
    let c = Cepstrogram::new(x, sample_rate);
    let v: Vec<f32> = (0..c.frames.len()).filter_map(|i| c.cpps(i, min_hz, max_hz)).collect();
    (!v.is_empty()).then(|| v.iter().sum::<f32>() / v.len() as f32)
}

/// SPR and H1–H2 of one frame centered at sample `center`, given its F0.
fn spectral_measures(
    x: &[f32],
    center: usize,
    f0: f32,
    spec: &mut SpectrumAnalyzer,
) -> (Option<f32>, Option<f32>) {
    let half = spec.frame_len() / 2;
    if center < half || center + half > x.len() {
        return (None, None);
    }
    let s = spec.spectrum(&x[center - half..center + half]);
    // Voices give roughly 10–45 dB; far beyond that the band holds no voice energy to compare
    // (a pure tone, or a heavily filtered mic), so there is nothing to measure.
    let spr = match (s.peak_in(50.0, 2000.0), s.peak_in(2000.0, 4000.0)) {
        (Some((_, lo)), Some((_, hi))) if lo - hi <= MAX_SPR_DB => Some(lo - hi),
        _ => None,
    };
    let h1h2 = if f0 >= 80.0 {
        match (s.harmonic(f0, 1), s.harmonic(f0, 2)) {
            (Some((_, h1)), Some((_, h2))) if (h1 - h2).abs() <= MAX_H1_H2_DB => Some(h1 - h2),
            _ => None,
        }
    } else {
        None
    };
    (spr, h1h2)
}

/// Tone measures at every voiced point of `pitch` (times in seconds from the start of `x`).
/// CPPS searches periods from 60 Hz up to 1.3 × the highest pitch sung (at least 330 Hz).
pub fn tone_track(x: &[f32], sample_rate: u32, pitch: &[PitchPoint]) -> Vec<ToneFrame> {
    let voiced: Vec<(f64, f32)> =
        pitch.iter().filter_map(|p| p.midi.map(|m| (p.t, 440.0 * 2f32.powf((m - 69.0) / 12.0)))).collect();
    if voiced.is_empty() {
        return Vec::new();
    }
    let top = voiced.iter().fold(0.0f32, |m, v| m.max(v.1));
    let max_hz = (top * 1.3).clamp(330.0, 1000.0);
    let ceps = Cepstrogram::new(x, sample_rate);
    let mut spec =
        SpectrumAnalyzer::new((SPECTRUM_WINDOW_S * f64::from(sample_rate)) as usize, 4096, sample_rate);
    voiced
        .iter()
        .map(|&(t, f0)| {
            let cpps_db = ceps.frame_at(t).and_then(|i| ceps.cpps(i, 60.0, max_hz));
            let center = (t * f64::from(sample_rate)).round() as usize;
            let (spr_db, h1_h2_db) = spectral_measures(x, center, f0, &mut spec);
            ToneFrame { t, cpps_db, spr_db, h1_h2_db }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testsignals::{Timbre, tone};

    fn noisy(snr: f32) -> Vec<f32> {
        tone("t", 48_000, Timbre::Voice, 1.5, snr, |_| 150.0).samples
    }

    #[test]
    fn cpps_falls_as_noise_rises() {
        let v: Vec<f32> = [40.0, 25.0, 15.0, 5.0, -5.0]
            .iter()
            .map(|&snr| {
                let x = noisy(snr);
                cpps(&x[24_000..72_000], 48_000, 60.0, 330.0).unwrap()
            })
            .collect();
        assert!(v.windows(2).all(|w| w[0] > w[1]), "{v:?}");
        assert!(v[0] > 15.0 && v[4] < 10.0, "{v:?}");
    }

    /// The contrast drill (P4-06) reads pressed / breathy / balanced from these measures: a pressed
    /// voice has strong upper harmonics (H1–H2 low), a breathy one a strong fundamental and air
    /// noise (H1–H2 high, CPPS low), a balanced one sits between.
    #[test]
    fn pressed_breathy_and_balanced_order_on_h1_h2_and_cpps() {
        let sr = 48_000u32;
        let f0 = 196.0f32;
        let way = |tilt_db: f32, noise: f32| -> (f32, f32) {
            let mut seed = 7u32;
            let x: Vec<f32> = (0..sr as usize)
                .map(|i| {
                    let t = i as f32 / sr as f32;
                    let h: f32 = (1..=20)
                        .map(|n| {
                            10f32.powf(-tilt_db * (n as f32).log2() / 20.0)
                                * (2.0 * PI * f0 * n as f32 * t).sin()
                        })
                        .sum();
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    0.1 * h + noise * ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5)
                })
                .collect();
            let pts: Vec<PitchPoint> =
                (20..80).map(|k| PitchPoint { t: k as f64 * 0.01, midi: Some(55.0) }).collect();
            let tr = tone_track(&x, sr, &pts);
            let med = |mut v: Vec<f32>| {
                v.sort_by(f32::total_cmp);
                v[v.len() / 2]
            };
            (
                med(tr.iter().filter_map(|f| f.h1_h2_db).collect()),
                med(tr.iter().filter_map(|f| f.cpps_db).collect()),
            )
        };
        let pressed = way(2.0, 0.002);
        let breathy = way(14.0, 0.05);
        let balanced = way(7.0, 0.005);
        assert!(pressed.0 < balanced.0 && balanced.0 < breathy.0, "{pressed:?} {balanced:?} {breathy:?}");
        assert!(breathy.1 < balanced.1 && breathy.1 < pressed.1, "{pressed:?} {balanced:?} {breathy:?}");
    }

    #[test]
    fn spr_and_h1_h2_read_a_known_spectrum() {
        // Harmonics of 200 Hz: H1 −6 dB, H2 −12 dB, a peak at 2.8 kHz −30 dB (others far below).
        let sr = 48_000;
        let amp = |db: f32| 10f32.powf(db / 20.0);
        let x: Vec<f32> = (0..sr as usize)
            .map(|i| {
                let t = i as f32 / sr as f32;
                amp(-6.0) * (2.0 * PI * 200.0 * t).sin()
                    + amp(-12.0) * (2.0 * PI * 400.0 * t).sin()
                    + amp(-30.0) * (2.0 * PI * 2800.0 * t).sin()
            })
            .collect();
        let pts: Vec<PitchPoint> = (20..80)
            .map(|k| PitchPoint { t: k as f64 * 0.01, midi: Some(55.0 + 12.0 * (200f32 / 196.0).log2()) })
            .collect();
        let tr = tone_track(&x, sr, &pts);
        let f = tr[30];
        assert!((f.h1_h2_db.unwrap() - 6.0).abs() < 0.3, "{f:?}");
        assert!((f.spr_db.unwrap() - 24.0).abs() < 0.3, "{f:?}");
    }
}
