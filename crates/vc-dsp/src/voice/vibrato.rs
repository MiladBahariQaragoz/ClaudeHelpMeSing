//! Vibrato rate, extent and regularity of a held note, from its pitch track.

use crate::notes::PitchPoint;

/// Vibrato rates searched, Hz.
const MIN_RATE_HZ: f64 = 3.0;
const MAX_RATE_HZ: f64 = 9.0;
/// Shortest stretch analyzed (a few cycles), seconds.
pub const MIN_NOTE_S: f64 = 0.6;
/// Below this extent or regularity there is no vibrato to speak of.
const MIN_EXTENT_CENTS: f32 = 12.0;
const MIN_REGULARITY: f32 = 0.4;

/// Vibrato of one held note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vibrato {
    /// Cycles per second.
    pub rate_hz: f32,
    /// Half the peak-to-peak swing, cents (a ±50-cent vibrato reads 50).
    pub extent_cents: f32,
    /// How periodic the swing is: the autocorrelation at one cycle, 0–1.
    pub regularity: f32,
}

/// What the pitch of a held note does around its trend.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VibratoReading {
    /// A periodic swing.
    Vibrato(Vibrato),
    /// Straight tone (no periodic swing large enough to count).
    Straight,
}

/// Reads the vibrato of a held note from its voiced points (equally spaced, `hop_s` apart).
/// `None` when the note is shorter than [`MIN_NOTE_S`].
pub fn vibrato(points: &[PitchPoint], hop_s: f64) -> Option<VibratoReading> {
    let pts: Vec<(f64, f64)> =
        points.iter().filter_map(|p| p.midi.map(|m| (p.t, f64::from(m) * 100.0))).collect();
    let span = pts.last()?.0 - pts.first()?.0;
    if span < MIN_NOTE_S || pts.len() < 8 {
        return None;
    }
    // Take out the slow course of the note (a quadratic fit), leaving the swing.
    let t0 = pts[0].0;
    let rel: Vec<(f64, f64)> = pts.iter().map(|&(t, c)| (t - t0, c)).collect();
    let fit = quadratic_fit(&rel)?;
    let d: Vec<f64> = pts.iter().map(|&(t, c)| c - fit(t - t0)).collect();
    let n = d.len();
    let energy: f64 = d.iter().map(|v| v * v).sum();
    if energy <= 0.0 {
        return Some(VibratoReading::Straight);
    }
    let extent = ((energy / n as f64).sqrt() * std::f64::consts::SQRT_2) as f32;
    // Normalized autocorrelation over one-cycle lags; the first clear maximum is the period.
    let ac = |lag: usize| -> f64 {
        let s: f64 = (0..n - lag).map(|i| d[i] * d[i + lag]).sum();
        s / energy * n as f64 / (n - lag) as f64
    };
    let lo = (1.0 / MAX_RATE_HZ / hop_s).floor().max(2.0) as usize;
    let hi = ((1.0 / MIN_RATE_HZ / hop_s).ceil() as usize).min(n / 2);
    if lo >= hi {
        return Some(VibratoReading::Straight);
    }
    let vals: Vec<f64> = (lo - 1..=hi + 1).map(ac).collect();
    let best = (1..vals.len() - 1)
        .filter(|&i| vals[i] >= vals[i - 1] && vals[i] >= vals[i + 1])
        .max_by(|&a, &b| vals[a].total_cmp(&vals[b]));
    let Some(i) = best else { return Some(VibratoReading::Straight) };
    let (l, c, r) = (vals[i - 1], vals[i], vals[i + 1]);
    let denom = l - 2.0 * c + r;
    let shift = if denom.abs() > 1e-12 { (0.5 * (l - r) / denom).clamp(-0.5, 0.5) } else { 0.0 };
    let lag = (lo - 1 + i) as f64 + shift;
    let regularity = c.clamp(0.0, 1.0) as f32;
    if extent < MIN_EXTENT_CENTS || regularity < MIN_REGULARITY {
        return Some(VibratoReading::Straight);
    }
    Some(VibratoReading::Vibrato(Vibrato {
        rate_hz: (1.0 / (lag * hop_s)) as f32,
        extent_cents: extent,
        regularity,
    }))
}

/// Least-squares quadratic through `(x, y)` points.
fn quadratic_fit(p: &[(f64, f64)]) -> Option<impl Fn(f64) -> f64 + use<>> {
    // Normal equations for y = a + b·x + c·x².
    let mut m = [[0.0f64; 4]; 3];
    for &(x, y) in p {
        let xs = [1.0, x, x * x];
        for r in 0..3 {
            for c in 0..3 {
                m[r][c] += xs[r] * xs[c];
            }
            m[r][3] += xs[r] * y;
        }
    }
    for col in 0..3 {
        let piv = (col..3).max_by(|&a, &b| m[a][col].abs().total_cmp(&m[b][col].abs()))?;
        m.swap(col, piv);
        if m[col][col].abs() < 1e-12 {
            return None;
        }
        for r in 0..3 {
            if r != col {
                let f = m[r][col] / m[col][col];
                for c in col..4 {
                    m[r][c] -= f * m[col][c];
                }
            }
        }
    }
    let (a, b, c) = (m[0][3] / m[0][0], m[1][3] / m[1][1], m[2][3] / m[2][2]);
    Some(move |x: f64| a + b * x + c * x * x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn note(mut f: impl FnMut(f64) -> f64, dur: f64) -> Vec<PitchPoint> {
        (0..(dur / 0.01) as usize)
            .map(|i| {
                let t = i as f64 * 0.01;
                PitchPoint { t, midi: Some(f(t) as f32) }
            })
            .collect()
    }

    #[test]
    fn a_regular_vibrato_is_measured() {
        for (rate, extent) in [(5.5, 50.0), (4.5, 30.0), (6.8, 80.0)] {
            // On a slowly rising note (10 cents over the note), so the trend must come out.
            let p = note(|t| 57.0 + 0.1 * t + extent / 100.0 * (TAU * rate * t).sin(), 1.5);
            let Some(VibratoReading::Vibrato(v)) = vibrato(&p, 0.01) else { panic!("no vibrato") };
            assert!((f64::from(v.rate_hz) / rate - 1.0).abs() < 0.05, "{v:?}");
            assert!((f64::from(v.extent_cents) / extent - 1.0).abs() < 0.05, "{v:?}");
            assert!(v.regularity > 0.8, "{v:?}");
        }
    }

    #[test]
    fn a_straight_tone_has_no_vibrato() {
        let mut seed = 3u64;
        let p = note(
            |_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                57.0 + ((seed >> 40) as f64 / (1u64 << 24) as f64 - 0.5) * 0.06
            },
            1.5,
        );
        assert_eq!(vibrato(&p, 0.01), Some(VibratoReading::Straight));
        assert_eq!(vibrato(&p[..40], 0.01), None);
    }
}
