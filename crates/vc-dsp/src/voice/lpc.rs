//! Linear prediction (Burg's method, as Praat's formant analysis uses) and formants from the roots
//! of the prediction polynomial.

use realfft::num_complex::Complex64;
use std::f64::consts::PI;

/// One resonance of the vocal tract.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Formant {
    /// Center frequency, Hz.
    pub hz: f64,
    /// Bandwidth (−3 dB), Hz.
    pub bandwidth_hz: f64,
}

/// Prediction coefficients of `x` by Burg's method: `a[0] = 1`, and `x[n] ≈ −Σ a[k]·x[n−k]`.
/// `None` when the frame is too short or silent.
pub fn burg(x: &[f64], order: usize) -> Option<Vec<f64>> {
    let n = x.len();
    if order == 0 || n <= order * 2 || x.iter().all(|v| *v == 0.0) {
        return None;
    }
    let mut a = vec![0.0; order + 1];
    a[0] = 1.0;
    let mut f = x.to_vec();
    let mut b = x.to_vec();
    for m in 1..=order {
        let (mut num, mut den) = (0.0, 0.0);
        for i in m..n {
            num += f[i] * b[i - 1];
            den += f[i] * f[i] + b[i - 1] * b[i - 1];
        }
        if den <= 0.0 {
            return None;
        }
        let k = -2.0 * num / den;
        let prev = a.clone();
        for j in 1..=m {
            a[j] = prev[j] + k * prev[m - j];
        }
        for i in (m..n).rev() {
            let (fi, bi) = (f[i], b[i - 1]);
            f[i] = fi + k * bi;
            b[i] = bi + k * fi;
        }
    }
    a.iter().all(|v| v.is_finite()).then_some(a)
}

/// Roots of the polynomial `c[0]·z^p + c[1]·z^(p−1) + … + c[p]` (`c[0]` must not be 0), by the
/// Aberth–Ehrlich iteration.
pub fn polynomial_roots(c: &[f64]) -> Vec<Complex64> {
    let p = c.len().saturating_sub(1);
    if p == 0 || c[0] == 0.0 {
        return Vec::new();
    }
    let lead = c[0];
    let c: Vec<f64> = c.iter().map(|v| v / lead).collect();
    // Start on a circle that holds every root (Cauchy bound), off any symmetry axis.
    let radius = 1.0 + c[1..].iter().fold(0.0f64, |m, v| m.max(v.abs()));
    let mut z: Vec<Complex64> = (0..p)
        .map(|i| Complex64::from_polar(radius.min(2.0), 2.0 * PI * i as f64 / p as f64 + 0.4))
        .collect();
    let eval = |x: Complex64| {
        let (mut v, mut d) = (Complex64::new(c[0], 0.0), Complex64::new(0.0, 0.0));
        for &ck in &c[1..] {
            d = d * x + v;
            v = v * x + ck;
        }
        (v, d)
    };
    for _ in 0..500 {
        let mut moved = 0.0f64;
        for i in 0..p {
            let (v, d) = eval(z[i]);
            if v.norm() == 0.0 {
                continue;
            }
            let ratio = v / d;
            let sum: Complex64 =
                (0..p).filter(|&j| j != i).map(|j| Complex64::new(1.0, 0.0) / (z[i] - z[j])).sum();
            let w = ratio / (Complex64::new(1.0, 0.0) - ratio * sum);
            if w.is_finite() {
                z[i] -= w;
                moved = moved.max(w.norm());
            }
        }
        if moved < 1e-13 {
            break;
        }
    }
    z
}

/// Formants from prediction coefficients `a` (from [`burg`]) at `sample_rate`: one per complex root
/// pair, lowest first, without those within 50 Hz of 0 or Nyquist.
pub fn formants_from_lpc(a: &[f64], sample_rate: f64) -> Vec<Formant> {
    let mut out: Vec<Formant> = polynomial_roots(a)
        .into_iter()
        .filter(|z| z.im > 0.0)
        .map(|z| Formant {
            hz: z.im.atan2(z.re) * sample_rate / (2.0 * PI),
            bandwidth_hz: -z.norm().ln() * sample_rate / PI,
        })
        .filter(|f| f.hz > 50.0 && f.hz < sample_rate / 2.0 - 50.0)
        .collect();
    out.sort_by(|x, y| x.hz.total_cmp(&y.hz));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots_of_a_known_polynomial() {
        // (z − 2)(z + 1)(z² + 1) = z⁴ − z³ − z² − z − 2
        let mut r = polynomial_roots(&[1.0, -1.0, -1.0, -1.0, -2.0]);
        r.sort_by(|a, b| (a.re, a.im).partial_cmp(&(b.re, b.im)).unwrap());
        let want = [(-1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (2.0, 0.0)];
        for (z, (re, im)) in r.iter().zip(want) {
            assert!((z.re - re).abs() < 1e-9 && (z.im - im).abs() < 1e-9, "{z}");
        }
    }

    #[test]
    fn burg_recovers_the_resonances_of_a_two_pole_process() {
        // x[n] = 2r·cos(θ)·x[n−1] − r²·x[n−2] + e[n]: one resonance at θ, bandwidth from r.
        let sr = 10_000.0;
        let (hz, bw) = (800.0, 80.0);
        let r = (-PI * bw / sr).exp();
        let th = 2.0 * PI * hz / sr;
        let mut seed = 7u64;
        let mut e = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5
        };
        let mut x = vec![0.0f64; 4000];
        for n in 2..x.len() {
            x[n] = 2.0 * r * th.cos() * x[n - 1] - r * r * x[n - 2] + e();
        }
        let a = burg(&x, 2).unwrap();
        let f = formants_from_lpc(&a, sr);
        assert_eq!(f.len(), 1);
        assert!((f[0].hz - hz).abs() < 10.0, "{f:?}");
        assert!((f[0].bandwidth_hz - bw).abs() < 20.0, "{f:?}");
    }

    #[test]
    fn silence_has_no_prediction() {
        assert!(burg(&[0.0; 500], 10).is_none());
        assert!(burg(&[1.0; 15], 10).is_none());
    }
}
