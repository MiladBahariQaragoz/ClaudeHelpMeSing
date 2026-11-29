//! Loudness shape of sung notes: onset (how a note starts), steadiness, and decay over a sustain.
//!
//! Levels are relative (the mic is not calibrated): only changes within a take mean anything.

/// Envelope step and window, seconds.
pub const ENVELOPE_HOP_S: f64 = 0.005;
const ENVELOPE_WINDOW_S: f64 = 0.01;
/// The onset is read over the first 300 ms after sound starts.
const ONSET_SPAN_S: f64 = 0.3;
/// Rise times (10% → 90% of the onset's peak amplitude) below this are a hard (glottal) onset,
/// above `SOFT_RISE_MS` a soft one, ms.
const HARD_RISE_MS: f32 = 25.0;
const SOFT_RISE_MS: f32 = 120.0;
/// Sound without pitch for at least this long before the voice starts is a breathy onset, ms.
const BREATHY_LEAD_MS: f32 = 60.0;

/// RMS level every [`ENVELOPE_HOP_S`], dBFS; frame `i` is centered at `i·hop`.
pub fn envelope_db(x: &[f32], sample_rate: u32) -> Vec<f32> {
    let hop = (ENVELOPE_HOP_S * f64::from(sample_rate)) as usize;
    let half = (ENVELOPE_WINDOW_S * f64::from(sample_rate)) as usize / 2;
    (0..x.len().div_ceil(hop))
        .map(|i| {
            let c = i * hop;
            let seg = &x[c.saturating_sub(half)..(c + half).min(x.len())];
            let ms = seg.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / seg.len().max(1) as f64;
            (10.0 * (ms + 1e-12).log10()) as f32
        })
        .collect()
}

/// How a note starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnsetKind {
    /// Very fast rise: the folds close before the air flows (glottal attack).
    Hard,
    /// Neither hard nor breathy.
    Balanced,
    /// Air before the voice, or a very slow rise.
    Breathy,
}

impl OnsetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OnsetKind::Hard => "hard",
            OnsetKind::Balanced => "balanced",
            OnsetKind::Breathy => "breathy",
        }
    }
}

/// The start of one note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Onset {
    /// 10% → 90% of the onset's peak amplitude, ms.
    pub rise_ms: f32,
    /// Sound before the pitch starts, ms (0 when the voice starts with the sound).
    pub unvoiced_lead_ms: f32,
    pub kind: OnsetKind,
}

/// Reads the onset of a note: `env` from [`envelope_db`], `sound_from_s` where the level first
/// rises above the floor, `voiced_from_s` where the pitch starts.
pub fn onset(env: &[f32], sound_from_s: f64, voiced_from_s: f64) -> Option<Onset> {
    let i0 = (sound_from_s / ENVELOPE_HOP_S).round() as usize;
    let i1 = (i0 + (ONSET_SPAN_S / ENVELOPE_HOP_S) as usize).min(env.len());
    if i0 + 4 >= i1 {
        return None;
    }
    let amp: Vec<f32> = env[i0..i1].iter().map(|db| 10f32.powf(db / 20.0)).collect();
    let floor = amp[0];
    let peak = amp.iter().copied().fold(0.0f32, f32::max);
    if peak <= floor * 1.5 {
        return None;
    }
    let at = |frac: f32| -> Option<f32> {
        let level = floor + frac * (peak - floor);
        let k = amp.iter().position(|&a| a >= level)?;
        if k == 0 {
            return Some(0.0);
        }
        // Linear interpolation between the frames around the crossing.
        let (a, b) = (amp[k - 1], amp[k]);
        Some((k - 1) as f32 + (level - a) / (b - a).max(1e-12))
    };
    let rise_ms = (at(0.9)? - at(0.1)?) * (ENVELOPE_HOP_S * 1000.0) as f32;
    let unvoiced_lead_ms = ((voiced_from_s - sound_from_s).max(0.0) * 1000.0) as f32;
    let kind = if unvoiced_lead_ms >= BREATHY_LEAD_MS || rise_ms > SOFT_RISE_MS {
        OnsetKind::Breathy
    } else if rise_ms < HARD_RISE_MS {
        OnsetKind::Hard
    } else {
        OnsetKind::Balanced
    };
    Some(Onset { rise_ms, unvoiced_lead_ms, kind })
}

/// Where the sound of a note starts: walking back from `voiced_from_s`, the first frame of the
/// stretch that stays above `floor_db + 6`.
pub fn sound_start(env: &[f32], voiced_from_s: f64, floor_db: f32) -> f64 {
    let mut i = ((voiced_from_s / ENVELOPE_HOP_S).round() as usize).min(env.len().saturating_sub(1));
    while i > 0 && env[i - 1] > floor_db + 6.0 {
        i -= 1;
    }
    i as f64 * ENVELOPE_HOP_S
}

/// Loudness over a held stretch `[from_s, to_s)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoudnessShape {
    /// Median level, dBFS.
    pub median_db: f32,
    /// Standard deviation of the level around its straight-line trend, dB (wobble).
    pub steadiness_db: f32,
    /// Slope of the straight-line trend, dB per second (negative: fading).
    pub slope_db_per_s: f32,
}

/// Loudness shape of `[from_s, to_s)` of `env`. `None` under 0.3 s.
pub fn loudness_shape(env: &[f32], from_s: f64, to_s: f64) -> Option<LoudnessShape> {
    let a = (from_s / ENVELOPE_HOP_S).round() as usize;
    let b = ((to_s / ENVELOPE_HOP_S).round() as usize).min(env.len());
    if b <= a || (b - a) as f64 * ENVELOPE_HOP_S < 0.3 {
        return None;
    }
    let ys = &env[a..b];
    let n = ys.len() as f64;
    let mx = (n - 1.0) / 2.0;
    let my = ys.iter().map(|v| f64::from(*v)).sum::<f64>() / n;
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for (i, &y) in ys.iter().enumerate() {
        let dx = i as f64 - mx;
        sxy += dx * (f64::from(y) - my);
        sxx += dx * dx;
    }
    let m = sxy / sxx;
    let resid =
        ys.iter().enumerate().map(|(i, &y)| (f64::from(y) - (my + m * (i as f64 - mx))).powi(2)).sum::<f64>();
    let mut sorted = ys.to_vec();
    sorted.sort_by(f32::total_cmp);
    Some(LoudnessShape {
        median_db: sorted[sorted.len() / 2],
        steadiness_db: (resid / n).sqrt() as f32,
        slope_db_per_s: (m / ENVELOPE_HOP_S) as f32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const SR: u32 = 48_000;

    /// A 200 Hz tone whose amplitude follows `amp(t)`, after 0.2 s of quiet noise.
    fn shaped(amp: impl Fn(f32) -> f32, dur: f32) -> Vec<f32> {
        let pre = (0.2 * SR as f32) as usize;
        let mut seed = 1u32;
        (0..pre + (dur * SR as f32) as usize)
            .map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 1e-4;
                if i < pre {
                    noise
                } else {
                    let t = (i - pre) as f32 / SR as f32;
                    amp(t) * (TAU * 200.0 * t).sin() + noise
                }
            })
            .collect()
    }

    #[test]
    fn rise_time_and_onset_kind() {
        for (attack_s, want) in
            [(0.005f32, OnsetKind::Hard), (0.06, OnsetKind::Balanced), (0.2, OnsetKind::Breathy)]
        {
            let x = shaped(|t| 0.3 * (t / attack_s).min(1.0), 1.0);
            let env = envelope_db(&x, SR);
            let start = sound_start(&env, 0.2 + f64::from(attack_s), -70.0);
            let o = onset(&env, start, start).unwrap();
            // A linear ramp rises from 10% to 90% in 80% of the attack, plus the 10 ms window.
            let expect = 0.8 * attack_s * 1000.0;
            assert!((o.rise_ms - expect).abs() < 12.0, "{attack_s}: {o:?}");
            assert_eq!(o.kind, want, "{attack_s}: {o:?}");
        }
    }

    #[test]
    fn air_before_the_voice_is_a_breathy_onset() {
        let x = shaped(|t| 0.3 * (t / 0.04).min(1.0), 1.0);
        let env = envelope_db(&x, SR);
        let o = onset(&env, 0.2, 0.3).unwrap();
        assert_eq!(o.kind, OnsetKind::Breathy);
        assert!((o.unvoiced_lead_ms - 100.0).abs() < 1.0);
    }

    #[test]
    fn a_fading_sustain_has_its_slope_and_a_steady_one_none() {
        // −4 dB per second.
        let x = shaped(|t| 0.3 * 10f32.powf(-4.0 * t / 20.0), 3.0);
        let env = envelope_db(&x, SR);
        let s = loudness_shape(&env, 0.5, 3.0).unwrap();
        assert!((s.slope_db_per_s + 4.0).abs() < 0.1, "{s:?}");
        assert!(s.steadiness_db < 0.2, "{s:?}");
        // ±3 dB wobble at 2 Hz on a steady level.
        let x = shaped(|t| 0.3 * 10f32.powf(3.0 * (TAU * 2.0 * t).sin() / 20.0), 3.0);
        let s = loudness_shape(&envelope_db(&x, SR), 0.5, 3.0).unwrap();
        assert!(s.slope_db_per_s.abs() < 0.5, "{s:?}");
        assert!((s.steadiness_db - 3.0 / 2f32.sqrt()).abs() < 0.3, "{s:?}");
    }
}
