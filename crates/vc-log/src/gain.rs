//! Mic gain moving on its own (P2-18). With automatic gain control the input gets quieter after
//! loud singing and louder in silence, so the room floor between takes follows the singing. Each
//! take's frame CSV has quiet frames (the room) and the singing itself; across a session, a floor
//! that spreads widely and falls after louder takes means the gain is moving.

use crate::digest::Loaded;
use crate::schema::FrameRow;
use serde::Serialize;
use std::path::Path;

/// Takes needed before judging.
const MIN_TAKES: usize = 6;
/// The floor must spread at least this much (p90 − p10, dB) ...
const MIN_SPREAD_DB: f64 = 6.0;
/// ... and fall after louder takes at least this strongly (Pearson r, previous loudness → floor).
const MAX_R: f64 = -0.5;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GainDrift {
    pub takes: u32,
    /// Spread of the between-take floor (p90 − p10), dB.
    pub floor_spread_db: f64,
    /// Correlation of each take's singing level with the floor before the next take.
    pub r: f64,
    /// The floor moves with the singing: the gain is probably adjusting itself.
    pub flagged: bool,
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(v[v.len() / 2])
}

/// Unvoiced frames a take needs for its room level.
const MIN_QUIET_FRAMES: usize = 20;

/// The room level of a take and the level of its voiced singing, dBFS. The room level is the 10th
/// percentile of the frames without pitch: the gap alone is not enough, because singers often
/// start early and the reference can leak into it.
pub fn levels(rows: &[FrameRow]) -> (Option<f64>, Option<f64>) {
    let mut quiet: Vec<f64> = rows.iter().filter(|r| r.f0_hz.is_none()).map(|r| r.loudness_dbfs).collect();
    quiet.sort_by(f64::total_cmp);
    let floor = (quiet.len() >= MIN_QUIET_FRAMES).then(|| quiet[(quiet.len() - 1) / 10]);
    let sung = median(
        rows.iter().filter(|r| r.stage == "sing" && r.f0_hz.is_some()).map(|r| r.loudness_dbfs).collect(),
    );
    (floor, sung)
}

fn pearson(xy: &[(f64, f64)]) -> f64 {
    let n = xy.len() as f64;
    let (mx, my) = (xy.iter().map(|p| p.0).sum::<f64>() / n, xy.iter().map(|p| p.1).sum::<f64>() / n);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in xy {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx).powi(2);
        syy += (y - my).powi(2);
    }
    if sxx <= 0.0 || syy <= 0.0 { 0.0 } else { sxy / (sxx * syy).sqrt() }
}

/// Judges a session's takes in order: `(floor, sung)` per take.
pub fn judge(takes: &[(Option<f64>, Option<f64>)]) -> Option<GainDrift> {
    let floors: Vec<f64> = takes.iter().filter_map(|t| t.0).collect();
    // Each take's singing against the floor before the next one.
    let pairs: Vec<(f64, f64)> = takes.windows(2).filter_map(|w| Some((w[0].1?, w[1].0?))).collect();
    if floors.len() < MIN_TAKES || pairs.len() < MIN_TAKES - 1 {
        return None;
    }
    let mut f = floors.clone();
    f.sort_by(f64::total_cmp);
    let at = |q: f64| f[((f.len() - 1) as f64 * q).round() as usize];
    let spread = at(0.9) - at(0.1);
    let r = pearson(&pairs);
    let round = |x: f64, k: f64| (x * k).round() / k;
    Some(GainDrift {
        takes: floors.len() as u32,
        floor_spread_db: round(spread, 10.0),
        r: round(r, 100.0),
        flagged: spread >= MIN_SPREAD_DB && r <= MAX_R,
    })
}

/// The check over one session's frame CSVs.
pub fn check_session(root: &Path, l: &Loaded) -> Option<GainDrift> {
    let dir = root.join("sessions").join(&l.folder);
    let takes: Vec<(Option<f64>, Option<f64>)> = l
        .session
        .takes
        .iter()
        .filter_map(|t| t.frames_csv.as_ref())
        .filter_map(|csv| std::fs::read_to_string(dir.join(csv)).ok())
        .map(|text| levels(&crate::voice::read_frames_csv(&text)))
        .collect();
    judge(&takes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_floor_that_falls_after_loud_takes_is_flagged() {
        // Loud and soft takes alternate; with auto gain the floor drops after each loud one.
        let loud = |i: usize| if i.is_multiple_of(2) { -8.0 } else { -24.0 };
        let agc: Vec<_> = (0..10)
            .map(|i| {
                let floor = if i == 0 {
                    -50.0
                } else if loud(i - 1) > -10.0 {
                    -60.0
                } else {
                    -48.0
                };
                (Some(floor), Some(loud(i)))
            })
            .collect();
        let d = judge(&agc).unwrap();
        assert!(d.flagged && d.r < -0.9 && d.floor_spread_db >= 10.0, "{d:?}");

        // A steady gain: the floor wobbles a little whatever the singing does.
        let steady: Vec<_> = (0..10).map(|i| (Some(-52.0 + (i % 3) as f64 * 0.7), Some(loud(i)))).collect();
        assert!(!judge(&steady).unwrap().flagged);
        assert_eq!(judge(&steady[..4]), None, "too few takes");
    }
}
