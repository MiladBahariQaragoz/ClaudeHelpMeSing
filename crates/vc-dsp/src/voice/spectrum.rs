//! Windowed power spectra and harmonic levels.

use realfft::{RealFftPlanner, RealToComplex};
use std::f32::consts::PI;
use std::sync::Arc;

/// Power spectrum of one frame, in dB (10·log10 of the squared magnitude; the window's gain is
/// taken out, so a full-scale sine reads about 0 dB at its peak).
#[derive(Clone, Debug, PartialEq)]
pub struct Spectrum {
    /// Width of one bin, Hz.
    pub bin_hz: f32,
    /// Level per bin from 0 Hz to Nyquist, dB.
    pub power_db: Vec<f32>,
}

impl Spectrum {
    /// The bin nearest to `hz`.
    pub fn bin(&self, hz: f32) -> usize {
        ((hz / self.bin_hz).round().max(0.0) as usize).min(self.power_db.len().saturating_sub(1))
    }

    /// The strongest peak within `[lo_hz, hi_hz]`: its frequency and level, refined by parabolic
    /// interpolation over the neighboring bins. `None` when the band is empty.
    pub fn peak_in(&self, lo_hz: f32, hi_hz: f32) -> Option<(f32, f32)> {
        let (a, b) = (self.bin(lo_hz.max(0.0)), self.bin(hi_hz));
        if a > b {
            return None;
        }
        let (i, &db) = self.power_db[a..=b].iter().enumerate().max_by(|x, y| x.1.total_cmp(y.1))?;
        let i = a + i;
        if i == 0 || i + 1 >= self.power_db.len() {
            return Some((i as f32 * self.bin_hz, db));
        }
        let (l, c, r) = (self.power_db[i - 1], db, self.power_db[i + 1]);
        let denom = l - 2.0 * c + r;
        let shift = if denom.abs() > 1e-9 { (0.5 * (l - r) / denom).clamp(-0.5, 0.5) } else { 0.0 };
        Some(((i as f32 + shift) * self.bin_hz, c - 0.25 * (l - r) * shift))
    }

    /// Level of harmonic `k` of `f0`: the strongest peak within a quarter of `f0` of `k·f0`.
    pub fn harmonic(&self, f0: f32, k: u32) -> Option<(f32, f32)> {
        let f = f0 * k as f32;
        self.peak_in(f - f0 / 4.0, f + f0 / 4.0)
    }
}

/// Analysis window shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Hann,
    /// Praat's Gaussian window (`exp(−12·(t/T − 0.5)²)`, edges lifted to zero): about half as wide
    /// in effect as its physical length, with very low side lobes.
    Gaussian,
}

/// Computes windowed power spectra of frames of one length, reusing the FFT plan.
pub struct SpectrumAnalyzer {
    frame_len: usize,
    fft_len: usize,
    sample_rate: u32,
    window: Vec<f32>,
    /// Sum of the window, to take its gain out.
    window_sum: f32,
    fft: Arc<dyn RealToComplex<f32>>,
    input: Vec<f32>,
    output: Vec<realfft::num_complex::Complex<f32>>,
}

impl std::fmt::Debug for SpectrumAnalyzer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpectrumAnalyzer")
            .field("frame_len", &self.frame_len)
            .field("fft_len", &self.fft_len)
            .field("sample_rate", &self.sample_rate)
            .finish()
    }
}

impl SpectrumAnalyzer {
    /// Hann-windowed frames of `frame_len` samples, zero-padded to the next power of two at least
    /// `min_fft_len`.
    pub fn new(frame_len: usize, min_fft_len: usize, sample_rate: u32) -> Self {
        Self::with_window(Window::Hann, frame_len, min_fft_len, sample_rate)
    }

    /// Like [`SpectrumAnalyzer::new`] with another window shape.
    pub fn with_window(shape: Window, frame_len: usize, min_fft_len: usize, sample_rate: u32) -> Self {
        let fft_len = frame_len.max(min_fft_len).next_power_of_two();
        let edge = (-12.0f32).exp();
        let window: Vec<f32> = (0..frame_len)
            .map(|i| {
                let u = (i as f32 + 0.5) / frame_len as f32;
                match shape {
                    Window::Hann => 0.5 - 0.5 * (2.0 * PI * u).cos(),
                    Window::Gaussian => ((-12.0 * (u - 0.5).powi(2)).exp() - edge) / (1.0 - edge),
                }
            })
            .collect();
        let window_sum = window.iter().sum();
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(fft_len);
        let input = fft.make_input_vec();
        let output = fft.make_output_vec();
        Self { frame_len, fft_len, sample_rate, window, window_sum, fft, input, output }
    }

    /// Frame length in samples.
    pub fn frame_len(&self) -> usize {
        self.frame_len
    }

    /// The power spectrum of `frame` (its first `frame_len` samples; shorter frames are zero-padded).
    pub fn spectrum(&mut self, frame: &[f32]) -> Spectrum {
        self.input.iter_mut().for_each(|v| *v = 0.0);
        for (i, (&x, &w)) in frame.iter().zip(&self.window).enumerate() {
            self.input[i] = x * w;
        }
        self.fft.process(&mut self.input, &mut self.output).expect("buffer sizes match the plan");
        // A sine of amplitude A gives |X| = A·Σw/2 at its bin: scale so it reads 20·log10(A).
        let scale = 2.0 / self.window_sum;
        let power_db = self
            .output
            .iter()
            .map(|c| 10.0 * ((c.norm_sqr() * scale * scale) as f64).max(1e-20).log10() as f32)
            .collect();
        Spectrum { bin_hz: self.sample_rate as f32 / self.fft_len as f32, power_db }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(f: f32, amp: f32, n: usize, sr: u32) -> Vec<f32> {
        (0..n).map(|i| amp * (2.0 * PI * f * i as f32 / sr as f32).sin()).collect()
    }

    #[test]
    fn a_sine_peaks_at_its_frequency_and_level() {
        let sr = 48_000;
        let mut a = SpectrumAnalyzer::new(1920, 4096, sr);
        let s = a.spectrum(&sine(1234.5, 0.5, 1920, sr));
        let (f, db) = s.peak_in(1000.0, 1500.0).unwrap();
        assert!((f - 1234.5).abs() < 2.0, "{f}");
        assert!((db - 20.0 * 0.5f32.log10()).abs() < 0.3, "{db}");
    }

    #[test]
    fn harmonics_are_found_near_their_multiples() {
        let sr = 48_000;
        let n = 1920;
        let x: Vec<f32> =
            sine(150.0, 0.4, n, sr).iter().zip(sine(300.0, 0.1, n, sr)).map(|(a, b)| a + b).collect();
        let mut a = SpectrumAnalyzer::new(n, 8192, sr);
        let s = a.spectrum(&x);
        let (f1, h1) = s.harmonic(150.0, 1).unwrap();
        let (f2, h2) = s.harmonic(150.0, 2).unwrap();
        assert!((f1 - 150.0).abs() < 2.0 && (f2 - 300.0).abs() < 2.0, "{f1} {f2}");
        assert!(((h1 - h2) - 12.04).abs() < 0.5, "{}", h1 - h2);
    }
}
