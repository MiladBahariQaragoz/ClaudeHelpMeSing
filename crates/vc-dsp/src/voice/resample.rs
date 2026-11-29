//! Sample-rate conversion for offline analysis (formants are measured at 10 kHz).

use std::f64::consts::PI;

/// Zero crossings of the sinc kernel on each side.
const HALF_TAPS: f64 = 12.0;

/// Converts `x` from `from` Hz to `to` Hz with a Blackman-windowed sinc low-pass at 95% of the
/// lower Nyquist frequency. When the rates have a small common ratio (48 kHz → 10 kHz is 24:5) the
/// kernels for each output phase are computed once (polyphase); otherwise per output sample.
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let ratio = f64::from(from) / f64::from(to);
    // Cutoff relative to the input rate.
    let fc = 0.5 * 0.95 * (f64::from(to.min(from)) / f64::from(from));
    let half = (HALF_TAPS / (2.0 * fc)).ceil() as i64;
    let out_len = ((x.len() as f64) / ratio).floor() as usize;
    let tap = |d: f64| -> f64 {
        let w = d / (half as f64) * 0.5 + 0.5; // 0..1 across the kernel
        if !(0.0..=1.0).contains(&w) {
            return 0.0;
        }
        let blackman = 0.42 - 0.5 * (2.0 * PI * w).cos() + 0.08 * (4.0 * PI * w).cos();
        let s = if d.abs() < 1e-12 { 2.0 * fc } else { (2.0 * PI * fc * d).sin() / (PI * d) };
        s * blackman
    };
    let g = gcd(from, to);
    let (up, down) = ((to / g) as usize, (from / g) as usize);
    // Taps k = center − half + 1 ..= center + half for each output.
    let width = (2 * half) as usize;
    let apply = |n: usize, kernel: &dyn Fn(usize) -> f64| -> f32 {
        let center = (n * down / up) as i64;
        let mut acc = 0.0;
        for j in 0..width {
            let k = center - half + 1 + j as i64;
            if k >= 0 && (k as usize) < x.len() {
                acc += f64::from(x[k as usize]) * kernel(j);
            }
        }
        acc as f32
    };
    if up <= 1000 {
        let phases: Vec<Vec<f64>> = (0..up)
            .map(|p| {
                let frac = (p * down % up) as f64 / up as f64;
                (0..width).map(|j| tap(frac + half as f64 - 1.0 - j as f64)).collect()
            })
            .collect();
        (0..out_len).map(|n| apply(n, &|j| phases[n % up][j])).collect()
    } else {
        (0..out_len)
            .map(|n| {
                let t = n as f64 * ratio;
                let frac = t - t.floor();
                apply(n, &|j| tap(frac + half as f64 - 1.0 - j as f64))
            })
            .collect()
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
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
