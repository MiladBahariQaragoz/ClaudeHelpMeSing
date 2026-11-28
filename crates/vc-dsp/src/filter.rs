//! Input clean-up filters: mains-hum notches and a rumble high-pass.
//!
//! Found on the development laptop: on the charger, the built-in mic picks up 50 Hz mains hum at
//! about −14 dBFS, far above the room noise. Left alone it raises the noise floor (and with it the
//! loudness gate), so soft singing disappears. Narrow notches at the hum frequency and its first
//! harmonics remove it without touching the voice in any audible way.

use std::f32::consts::TAU;

/// A second-order IIR section (RBJ audio-EQ cookbook), direct form I.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    fn from_coeffs(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> Self {
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    /// Notch at `freq` Hz with quality factor `q` (higher = narrower).
    pub fn notch(sample_rate: u32, freq: f32, q: f32) -> Self {
        let w0 = TAU * freq / sample_rate as f32;
        let alpha = w0.sin() / (2.0 * q);
        let c = w0.cos();
        Self::from_coeffs(1.0, -2.0 * c, 1.0, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
    }

    /// Butterworth-style high-pass at `freq` Hz (Q = 0.707).
    pub fn high_pass(sample_rate: u32, freq: f32) -> Self {
        let w0 = TAU * freq / sample_rate as f32;
        let alpha = w0.sin() / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
        let c = w0.cos();
        Self::from_coeffs((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
    }

    /// Band-pass around `freq` Hz with quality factor `q` (0 dB at the center).
    pub fn band_pass(sample_rate: u32, freq: f32, q: f32) -> Self {
        let w0 = TAU * freq / sample_rate as f32;
        let alpha = w0.sin() / (2.0 * q);
        let c = w0.cos();
        Self::from_coeffs(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
    }

    /// Filters one sample.
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// Removes rumble below 40 Hz and, if configured, mains hum at 50 or 60 Hz plus harmonics.
#[derive(Clone, Debug, PartialEq)]
pub struct InputCleaner {
    stages: Vec<Biquad>,
    mains_hz: Option<f32>,
}

impl InputCleaner {
    /// Number of hum harmonics notched (50, 100, 150, 200, 250 Hz for 50 Hz mains).
    pub const HUM_HARMONICS: usize = 5;
    /// Notch quality: about 2 Hz wide at 50 Hz.
    pub const NOTCH_Q: f32 = 25.0;

    /// A cleaner for `sample_rate`; `mains_hz` is `Some(50.0)`, `Some(60.0)` or `None` (no hum).
    pub fn new(sample_rate: u32, mains_hz: Option<f32>) -> Self {
        let mut stages = vec![Biquad::high_pass(sample_rate, 40.0)];
        if let Some(f) = mains_hz {
            for k in 1..=Self::HUM_HARMONICS {
                stages.push(Biquad::notch(sample_rate, f * k as f32, Self::NOTCH_Q * k as f32));
            }
        }
        Self { stages, mains_hz }
    }

    /// The mains frequency being removed, if any.
    pub fn mains_hz(&self) -> Option<f32> {
        self.mains_hz
    }

    /// Filters `samples` in place. State carries over between calls, so stream it chunk by chunk.
    pub fn process(&mut self, samples: &mut [f32]) {
        for s in samples.iter_mut() {
            let mut v = *s;
            for st in self.stages.iter_mut() {
                v = st.tick(v);
            }
            *s = v;
        }
    }
}

/// Result of [`detect_mains_hum`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hum {
    /// 50.0 or 60.0.
    pub mains_hz: f32,
    /// Hum level in dBFS (RMS of the hum component).
    pub level_dbfs: f32,
    /// How far the hum stands above the nearby spectrum, in dB.
    pub prominence_db: f32,
}

/// Looks for mains hum in a stretch of "silent" input (at least 0.5 s recommended).
///
/// Returns the stronger of 50 / 60 Hz if it stands at least 15 dB above the neighboring frequencies.
pub fn detect_mains_hum(samples: &[f32], sample_rate: u32) -> Option<Hum> {
    if samples.len() < sample_rate as usize / 4 {
        return None;
    }
    let power = |f: f32| goertzel_power(samples, sample_rate, f);
    let candidates = [50.0f32, 60.0].map(|f| {
        let p = power(f);
        // Neighborhood: average of points ±7–12 Hz away (between hum harmonics, below 100 Hz).
        let around = [-12.0, -9.0, -7.0, 7.0, 9.0, 12.0].iter().map(|d| power(f + d)).sum::<f32>() / 6.0;
        (f, p, 10.0 * ((p + 1e-20) / (around + 1e-20)).log10())
    });
    let (f, p, prominence) = candidates.into_iter().max_by(|a, b| a.1.partial_cmp(&b.1).unwrap())?;
    (prominence >= 15.0).then(|| {
        // Goertzel power of a sine with amplitude A over N samples ≈ (A·N/2)²; RMS = A/√2.
        let n = samples.len() as f32;
        let amp = 2.0 * p.sqrt() / n;
        Hum {
            mains_hz: f,
            level_dbfs: 20.0 * (amp / std::f32::consts::SQRT_2).max(1e-9).log10(),
            prominence_db: prominence,
        }
    })
}

/// Signal power at one frequency (Goertzel algorithm), Hann-windowed.
fn goertzel_power(x: &[f32], sample_rate: u32, freq: f32) -> f32 {
    let n = x.len();
    let w = TAU * freq / sample_rate as f32;
    let coeff = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate() {
        let win = 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos();
        let s0 = f64::from(*v * win * 2.0) + f64::from(coeff) * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    (s1 * s1 + s2 * s2 - f64::from(coeff) * s1 * s2) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::rms_dbfs;
    use crate::testsignals::{Timbre, noise, tone};

    const SR: u32 = 48_000;

    fn hum(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = i as f32 / SR as f32;
                amp * ((TAU * freq * t).sin()
                    + 0.3 * (TAU * 2.0 * freq * t).sin()
                    + 0.2 * (TAU * 3.0 * freq * t).sin())
            })
            .collect()
    }

    #[test]
    fn detects_50_and_60_hz_hum() {
        let room = noise("room", SR, 2.0, -50.0, false).samples;
        for f in [50.0, 60.0] {
            let x: Vec<f32> = hum(f, 0.2, room.len()).iter().zip(&room).map(|(a, b)| a + b).collect();
            let h = detect_mains_hum(&x, SR).expect("hum");
            assert_eq!(h.mains_hz, f);
            assert!(h.prominence_db > 20.0);
        }
        assert_eq!(detect_mains_hum(&room, SR), None, "plain noise is not hum");
    }

    #[test]
    fn cleaner_removes_hum_but_keeps_the_voice() {
        let voice = tone("A2", SR, Timbre::Voice, 2.0, 40.0, |_| 110.0).samples;
        let humm = hum(50.0, 0.2, voice.len());
        let mut hum_only = humm.clone();
        let mut mixed: Vec<f32> = voice.iter().zip(&humm).map(|(a, b)| a + b).collect();
        let mut voice_only = voice.clone();
        for buf in [&mut hum_only, &mut mixed, &mut voice_only] {
            let mut c = InputCleaner::new(SR, Some(50.0));
            for chunk in buf.chunks_mut(256) {
                c.process(chunk);
            }
        }
        let settle = SR as usize / 2; // skip the filter start-up
        let reduction = rms_dbfs(&humm[settle..]) - rms_dbfs(&hum_only[settle..]);
        assert!(reduction > 30.0, "hum reduced by only {reduction:.1} dB");
        let voice_change = rms_dbfs(&voice[settle..]) - rms_dbfs(&voice_only[settle..]);
        assert!(voice_change.abs() < 1.0, "voice level changed by {voice_change:.1} dB");
    }
}
