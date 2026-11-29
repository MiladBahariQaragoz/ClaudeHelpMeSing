//! Sample-rate conversion for offline analysis (formants are measured at 10 kHz).

use std::f64::consts::PI;

/// Zero crossings of the sinc kernel on each side.
const HALF_TAPS: f64 = 12.0;

/// Converts `x` from `from` Hz to `to` Hz with a Blackman-windowed sinc low-pass at 95% of the
/// lower Nyquist frequency. Meant for offline use (a few million multiply-adds per second of audio).
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let ratio = f64::from(from) / f64::from(to);
    // Cutoff relative to the input rate.
    let fc = 0.5 * 0.95 * (f64::from(to.min(from)) / f64::from(from));
    let half = (HALF_TAPS / (2.0 * fc)).ceil() as i64;
    let out_len = ((x.len() as f64) / ratio).floor() as usize;
    (0..out_len)
        .map(|n| {
            let t = n as f64 * ratio;
            let center = t.floor() as i64;
            let mut acc = 0.0;
            for k in (center - half + 1)..=(center + half) {
                if k < 0 || k as usize >= x.len() {
                    continue;
                }
                let d = t - k as f64;
                let w = d / (half as f64) * 0.5 + 0.5; // 0..1 across the kernel
                if !(0.0..=1.0).contains(&w) {
                    continue;
                }
                let blackman = 0.42 - 0.5 * (2.0 * PI * w).cos() + 0.08 * (4.0 * PI * w).cos();
                let s = if d.abs() < 1e-12 { 2.0 * fc } else { (2.0 * PI * fc * d).sin() / (PI * d) };
                acc += f64::from(x[k as usize]) * s * blackman;
            }
            acc as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(f: f64, sr: u32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (2.0 * PI * f * i as f64 / f64::from(sr)).sin() as f32).collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    #[test]
    fn a_tone_below_the_new_nyquist_keeps_its_shape() {
        let y = resample(&sine(1000.0, 48_000, 48_000), 48_000, 10_000);
        assert_eq!(y.len(), 10_000);
        let want = sine(1000.0, 10_000, 10_000);
        let err = y[200..9800].iter().zip(&want[200..9800]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(err < 0.01, "{err}");
    }

    #[test]
    fn a_tone_above_the_new_nyquist_is_removed() {
        let y = resample(&sine(7000.0, 48_000, 48_000), 48_000, 10_000);
        assert!(rms(&y[200..9800]) < 0.003, "{}", rms(&y));
    }
}
