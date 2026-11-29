//! Scoring for the battery drills (phase 2): sustains, hisses (/s/ and /z/), the vowel ladder
//! and messa di voce. These measure how long, how steady and how controlled a sound is, more
//! than which note it is.

use vc_dsp::notes::{PitchPoint, SungNote};

/// Loudness of one 10 ms frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelPoint {
    pub t: f64,
    pub dbfs: f32,
}

/// Breaks in a held sound shorter than this are bridged (a catch of breath is not an end).
pub const BRIDGE_S: f64 = 0.15;
/// A hiss counts as sound this far above the quiet before it, dB.
pub const HISS_ABOVE_FLOOR_DB: f32 = 10.0;

/// The longest stretch of `on` frames (times in seconds, `hop_s` apart), with gaps up to
/// [`BRIDGE_S`] bridged: `(start, end)`.
pub fn longest_run(frames: impl IntoIterator<Item = (f64, bool)>, hop_s: f64) -> Option<(f64, f64)> {
    let mut best: Option<(f64, f64)> = None;
    let mut cur: Option<(f64, f64)> = None;
    for (t, on) in frames {
        if !on {
            continue;
        }
        cur = match cur {
            Some((a, b)) if t - b <= BRIDGE_S + hop_s * 0.5 => Some((a, t)),
            _ => Some((t, t)),
        };
        let c = cur.expect("just set");
        if best.is_none_or(|(a, b)| c.1 - c.0 > b - a) {
            best = Some(c);
        }
    }
    best.map(|(a, b)| (a, b + hop_s))
}

/// A held note (sustain drills).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SustainScore {
    /// Longest stretch of voice, seconds (the longest phonation for `max-sustain`).
    pub held_s: f32,
    /// Hold asked for, if any (`hold.min_s`).
    pub min_s: Option<f32>,
}

/// Scores a sustain from the singing window's pitch points.
pub fn score_sustain(points: &[PitchPoint], hop_s: f64, min_s: Option<f32>) -> SustainScore {
    let run = longest_run(points.iter().map(|p| (p.t, p.midi.is_some())), hop_s);
    SustainScore { held_s: run.map_or(0.0, |(a, b)| (b - a) as f32), min_s }
}

/// A hiss on /s/ or a buzz on /z/.
#[derive(Clone, Debug, PartialEq)]
pub struct HissScore {
    /// "s" or "z".
    pub sound: String,
    /// Longest stretch above the threshold, seconds.
    pub longest_s: f32,
    /// Level of the quiet before the turn (median of the gap), and the threshold above it, dBFS.
    pub floor_dbfs: f32,
    pub threshold_dbfs: f32,
}

/// Scores a hiss: `before` are levels of the quiet gap before the turn, `levels` those of the turn.
pub fn score_hiss(sound: &str, before: &[LevelPoint], levels: &[LevelPoint], hop_s: f64) -> HissScore {
    let mut q: Vec<f32> = before.iter().map(|l| l.dbfs).collect();
    q.sort_by(f32::total_cmp);
    let floor = q.get(q.len() / 2).copied().unwrap_or(-60.0);
    let threshold = floor + HISS_ABOVE_FLOOR_DB;
    let run = longest_run(levels.iter().map(|l| (l.t, l.dbfs >= threshold)), hop_s);
    HissScore {
        sound: sound.to_string(),
        longest_s: run.map_or(0.0, |(a, b)| (b - a) as f32),
        floor_dbfs: floor,
        threshold_dbfs: threshold,
    }
}

/// Where each vowel of the ladder was due, seconds on the capture clock.
#[derive(Clone, Debug, PartialEq)]
pub struct VowelWindow {
    pub vowel: String,
    pub start_s: f64,
    pub end_s: f64,
}

/// A vowel ladder: one note, the vowels in turn.
#[derive(Clone, Debug, PartialEq)]
pub struct VowelScore {
    /// The vowel windows, from the first voiced frame of the turn.
    pub windows: Vec<VowelWindow>,
    /// Share of the windows' frames that were voiced, 0–1.
    pub voiced_share: f32,
}

/// Lays the vowel windows from the first voiced point of the turn and scores how much of them
/// was sung. `None` when nothing was voiced.
pub fn score_vowels(points: &[PitchPoint], vowels: &[String], each_s: f32) -> Option<VowelScore> {
    let first = points.iter().find(|p| p.midi.is_some())?.t;
    let windows: Vec<VowelWindow> = vowels
        .iter()
        .enumerate()
        .map(|(i, v)| VowelWindow {
            vowel: v.clone(),
            start_s: first + i as f64 * f64::from(each_s),
            end_s: first + (i + 1) as f64 * f64::from(each_s),
        })
        .collect();
    let end = windows.last().map_or(first, |w| w.end_s);
    let inside: Vec<&PitchPoint> = points.iter().filter(|p| p.t >= first && p.t < end).collect();
    let expected = ((end - first) / 0.01).round().max(1.0) as f32;
    let voiced = inside.iter().filter(|p| p.midi.is_some()).count() as f32;
    Some(VowelScore { windows, voiced_share: (voiced / expected).min(1.0) })
}

/// A messa di voce: soft → loud → soft on one note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MessaScore {
    /// Seconds of voice.
    pub voiced_s: f32,
    /// Loudest level above the start and above the end (smoothed), dB.
    pub rise_db: f32,
    pub fall_db: f32,
    /// Where the loudest point fell, 0 (start) to 1 (end); about 0.5 is a symmetric swell.
    pub peak_at: f32,
    /// Unevenness: RMS distance of the smoothed level from a smooth arch, dB.
    pub unevenness_db: f32,
    /// How the pitch moves with loudness: cents per 10 dB louder (negative = goes flat when loud).
    pub cents_per_10db: Option<f32>,
    /// Median pitch against the target, cents.
    pub cents_error: Option<f32>,
}

/// Smoothing for the swell's loudness curve, frames (150 ms).
const MESSA_SMOOTH: usize = 15;

/// Scores a messa di voce from the turn's pitch points and levels (same 10 ms frames).
pub fn score_messa(points: &[PitchPoint], levels: &[LevelPoint], target: f32) -> Option<MessaScore> {
    // Voiced frames with their level, matched by time.
    let mut v: Vec<(f64, f32, f32)> = Vec::new();
    for p in points {
        let Some(m) = p.midi else { continue };
        if let Some(l) = levels.iter().find(|l| (l.t - p.t).abs() < 0.005) {
            v.push((p.t, m, l.dbfs));
        }
    }
    if v.len() < 100 {
        return None;
    }
    let n = v.len();
    let smooth: Vec<f32> = (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(MESSA_SMOOTH / 2), (i + MESSA_SMOOTH / 2 + 1).min(n));
            v[a..b].iter().map(|x| x.2).sum::<f32>() / (b - a) as f32
        })
        .collect();
    let edge = (n / 10).max(5);
    let start = median(smooth[..edge].to_vec());
    let end = median(smooth[n - edge..].to_vec());
    let (ip, &peak) = smooth.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    // A smooth arch: the least-squares quadratic through the smoothed level.
    let xs: Vec<f64> = (0..n).map(|i| i as f64 / (n - 1) as f64).collect();
    let fit = quad(&xs, &smooth.iter().map(|&y| f64::from(y)).collect::<Vec<_>>());
    let uneven = fit.map(|(a, b, c)| {
        let ss: f64 =
            xs.iter().zip(&smooth).map(|(&x, &y)| (f64::from(y) - (a + b * x + c * x * x)).powi(2)).sum();
        (ss / n as f64).sqrt() as f32
    });
    let cents: Vec<f32> = v.iter().map(|x| (x.1 - target) * 100.0).collect();
    let slope = {
        let ml = v.iter().map(|x| f64::from(x.2)).sum::<f64>() / n as f64;
        let mc = cents.iter().map(|&c| f64::from(c)).sum::<f64>() / n as f64;
        let (mut sxy, mut sxx) = (0.0, 0.0);
        for (x, &c) in v.iter().zip(&cents) {
            sxy += (f64::from(x.2) - ml) * (f64::from(c) - mc);
            sxx += (f64::from(x.2) - ml).powi(2);
        }
        (sxx > 1.0).then(|| (sxy / sxx * 10.0) as f32)
    };
    Some(MessaScore {
        voiced_s: n as f32 * 0.01,
        rise_db: peak - start,
        fall_db: peak - end,
        peak_at: ip as f32 / (n - 1) as f32,
        unevenness_db: uneven.unwrap_or(0.0),
        cents_per_10db: slope,
        cents_error: Some(median(cents)),
    })
}

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

/// Least-squares `y = a + b·x + c·x²`.
fn quad(xs: &[f64], ys: &[f64]) -> Option<(f64, f64, f64)> {
    let mut m = [[0.0f64; 4]; 3];
    for (&x, &y) in xs.iter().zip(ys) {
        let p = [1.0, x, x * x];
        for r in 0..3 {
            for c in 0..3 {
                m[r][c] += p[r] * p[c];
            }
            m[r][3] += p[r] * y;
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
    Some((m[0][3] / m[0][0], m[1][3] / m[1][1], m[2][3] / m[2][2]))
}

/// The longest held note of a segmentation, if any.
pub fn longest_note(notes: &[SungNote]) -> Option<SungNote> {
    notes.iter().copied().max_by(|a, b| a.duration_s().total_cmp(&b.duration_s()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pts(f: impl Fn(f64) -> Option<f32>, from: f64, to: f64) -> Vec<PitchPoint> {
        (0..((to - from) / 0.01).round() as usize)
            .map(|i| from + i as f64 * 0.01)
            .map(|t| PitchPoint { t, midi: f(t) })
            .collect()
    }

    #[test]
    fn short_breaks_are_bridged_and_long_ones_end_the_run() {
        // Voice 0–3 s with a 0.1 s catch at 1.5 s, then a 0.5 s pause and 1 s more.
        let p = pts(|t| (!(1.5..1.6).contains(&t) && !(3.0..3.5).contains(&t)).then_some(48.0), 0.0, 4.5);
        let s = score_sustain(&p, 0.01, None);
        assert!((s.held_s - 3.0).abs() < 0.02, "{s:?}");
    }

    #[test]
    fn a_hiss_is_timed_against_the_room() {
        let lv = |f: &dyn Fn(f64) -> f32, a: f64, b: f64| -> Vec<LevelPoint> {
            (0..((b - a) / 0.01).round() as usize)
                .map(|i| a + i as f64 * 0.01)
                .map(|t| LevelPoint { t, dbfs: f(t) })
                .collect()
        };
        let before = lv(&|_| -55.0, 0.0, 1.0);
        let turn = lv(&|t| if (2.0..14.3).contains(&t) { -30.0 } else { -55.0 }, 1.0, 20.0);
        let h = score_hiss("s", &before, &turn, 0.01);
        assert!((h.longest_s - 12.3).abs() < 0.05, "{h:?}");
        assert_eq!(h.floor_dbfs, -55.0);
    }

    #[test]
    fn vowel_windows_start_with_the_voice() {
        let p = pts(|t| (t >= 0.5).then_some(48.0), 0.0, 8.5);
        let v: Vec<String> = ["i", "e", "a", "o", "u"].iter().map(|s| s.to_string()).collect();
        let s = score_vowels(&p, &v, 1.5).unwrap();
        assert_eq!(s.windows.len(), 5);
        assert!((s.windows[2].start_s - 3.5).abs() < 1e-9 && s.windows[2].vowel == "a");
        assert!(s.voiced_share > 0.98, "{s:?}");
    }

    #[test]
    fn a_swell_is_measured_and_a_sagging_pitch_is_reported() {
        // 8 s: −40 dB → −20 dB at the middle → −40 dB; the pitch sags 3 cents per dB louder.
        let level = |t: f64| (-40.0 + 20.0 * (1.0 - ((t - 4.0) / 4.0).abs())) as f32;
        let p = pts(|t| Some(48.0 - 0.03 * (level(t) + 40.0)), 0.0, 8.0);
        let l: Vec<LevelPoint> = p.iter().map(|p| LevelPoint { t: p.t, dbfs: level(p.t) }).collect();
        let m = score_messa(&p, &l, 48.0).unwrap();
        assert!((m.rise_db - 19.0).abs() < 1.5 && (m.fall_db - 19.0).abs() < 1.5, "{m:?}");
        assert!((m.peak_at - 0.5).abs() < 0.05, "{m:?}");
        assert!((m.cents_per_10db.unwrap() + 30.0).abs() < 1.0, "{m:?}");
        // A flat level is no swell.
        let flat: Vec<LevelPoint> = p.iter().map(|p| LevelPoint { t: p.t, dbfs: -30.0 }).collect();
        let f = score_messa(&p, &flat, 48.0).unwrap();
        assert!(f.rise_db.abs() < 0.1 && f.cents_per_10db.is_none(), "{f:?}");
    }
}
