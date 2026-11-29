//! Personal noise bands (P2-12, research 14.8): how much each measure normally moves from one
//! session to the next for this singer, and whether the latest session is outside that.
//!
//! Voice measures wobble from day to day (sleep, warm-up, the room). A change only means something
//! when it is bigger than the singer's own usual wobble, so each measure of each drill gets a
//! baseline from earlier sessions: the median of the per-session values and a robust spread (the
//! median absolute deviation, scaled to match a standard deviation). The latest session is flagged
//! when it lies more than `BAND_WIDTH` spreads from the median, and the spread never counts as
//! smaller than the measure's floor (the size of change too small to matter at all).

use crate::digest::{Loaded, drill_stats};
use serde::Serialize;

/// A baseline needs this many earlier sessions with the measure.
pub const MIN_SESSIONS: usize = 5;
/// At most this many earlier sessions make the baseline (the newest ones).
pub const MAX_SESSIONS: usize = 20;
/// Flag beyond this many spreads from the median.
pub const BAND_WIDTH: f64 = 2.5;
/// MAD × this ≈ standard deviation for normally spread values.
const MAD_TO_SD: f64 = 1.4826;

/// One measure: its digest key, the smallest spread that counts, and which way is better (`None`
/// when neither is).
struct Measure {
    key: &'static str,
    floor: f64,
    higher_is_better: Option<bool>,
    get: fn(&crate::digest::DrillStats) -> Option<f64>,
}

const MEASURES: &[Measure] = &[
    Measure { key: "hit_pct", floor: 8.0, higher_is_better: Some(true), get: |d| d.hit_pct },
    Measure {
        key: "abs_cents_median",
        floor: 4.0,
        higher_is_better: Some(false),
        get: |d| d.abs_cents_median,
    },
    Measure {
        key: "steadiness_median",
        floor: 2.0,
        higher_is_better: Some(false),
        get: |d| d.steadiness_median,
    },
    Measure { key: "cpps_db", floor: 0.6, higher_is_better: Some(true), get: |d| d.cpps_db },
    Measure { key: "spr_db", floor: 1.5, higher_is_better: Some(false), get: |d| d.spr_db },
    Measure { key: "h1_h2_db", floor: 1.5, higher_is_better: None, get: |d| d.h1_h2_db },
    Measure { key: "f1_hz", floor: 25.0, higher_is_better: None, get: |d| d.f1_hz },
    Measure { key: "onset_rise_ms", floor: 10.0, higher_is_better: None, get: |d| d.onset_rise_ms },
    Measure { key: "held_max_s", floor: 1.5, higher_is_better: Some(true), get: |d| d.held_max_s },
    Measure { key: "s_z_ratio", floor: 0.15, higher_is_better: None, get: |d| d.s_z_ratio },
    Measure { key: "swell_db", floor: 1.5, higher_is_better: Some(true), get: |d| d.swell_db },
    Measure {
        key: "vowel_space_hz2",
        floor: 30_000.0,
        higher_is_better: Some(true),
        get: |d| d.vowel_space_hz2,
    },
    Measure {
        key: "discrimination_cents",
        floor: 4.0,
        higher_is_better: Some(false),
        get: |d| d.discrimination_cents,
    },
    Measure { key: "mouth_open_median", floor: 0.02, higher_is_better: None, get: |d| d.mouth_open_median },
];

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BandCheck {
    pub drill_id: String,
    /// The `latest.drills[]` key it is about.
    pub measure: String,
    pub latest: f64,
    /// Baseline over `sessions` earlier sessions: median, and the band `low`–`high`.
    pub median: f64,
    pub low: f64,
    pub high: f64,
    pub sessions: u32,
    /// "within", "above" or "below".
    pub status: String,
    /// For measures with a better direction: whether an out-of-band latest value is better.
    pub better: Option<bool>,
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

/// Every measure of every drill in the newest session that has a baseline, drills in the order
/// they were first practised.
pub fn check(all: &[Loaded]) -> Vec<BandCheck> {
    let Some((latest, earlier)) = all.split_last() else { return Vec::new() };
    let mut drills: Vec<&str> = Vec::new();
    for t in &latest.session.takes {
        if !drills.contains(&t.drill_id.as_str()) {
            drills.push(&t.drill_id);
        }
    }
    let stats = |l: &Loaded, drill: &str| {
        let takes: Vec<_> = l.session.takes.iter().filter(|t| t.drill_id == drill).collect();
        (!takes.is_empty()).then(|| drill_stats(drill, &takes))
    };
    let mut out = Vec::new();
    for drill in drills {
        let Some(now) = stats(latest, drill) else { continue };
        let past: Vec<_> = earlier.iter().rev().filter_map(|l| stats(l, drill)).collect();
        for m in MEASURES {
            let Some(value) = (m.get)(&now) else { continue };
            let values: Vec<f64> = past.iter().filter_map(m.get).take(MAX_SESSIONS).collect();
            if values.len() < MIN_SESSIONS {
                continue;
            }
            let mid = median(values.clone());
            let mad = median(values.iter().map(|v| (v - mid).abs()).collect());
            let mut spread = (mad * MAD_TO_SD).max(m.floor);
            if m.key == "hit_pct" {
                // A hit rate over a handful of takes is coarse: never read less than its sampling
                // error (binomial, at the usual rate and the latest session's sung takes).
                let sung = f64::from(now.takes - now.silent).max(1.0);
                let p = (mid / 100.0).clamp(0.05, 0.95);
                spread = spread.max(100.0 * (p * (1.0 - p) / sung).sqrt());
            }
            let half = BAND_WIDTH * spread;
            let status = if value > mid + half {
                "above"
            } else if value < mid - half {
                "below"
            } else {
                "within"
            };
            let r = |x: f64| (x * 100.0).round() / 100.0;
            out.push(BandCheck {
                drill_id: drill.to_string(),
                measure: m.key.to_string(),
                latest: r(value),
                median: r(mid),
                low: r(mid - half),
                high: r(mid + half),
                sessions: values.len() as u32,
                status: status.to_string(),
                better: m.higher_is_better.filter(|_| status != "within").map(|h| h == (status == "above")),
            });
        }
    }
    out
}

/// One line for the digest: the flags, or that everything was within normal variation.
pub fn render(checks: &[BandCheck]) -> Option<String> {
    if checks.is_empty() {
        return None;
    }
    let flagged: Vec<String> = checks
        .iter()
        .filter(|c| c.status != "within")
        .map(|c| {
            let how = match c.better {
                Some(true) => ", better",
                Some(false) => ", worse",
                None => "",
            };
            format!(
                "{} {} {} {} (usual {}, normal {}–{}{how})",
                c.drill_id, c.measure, c.latest, c.status, c.median, c.low, c.high
            )
        })
        .collect();
    let n = checks.iter().map(|c| c.sessions).max().unwrap_or(0);
    Some(if flagged.is_empty() {
        format!(
            "Against the usual (up to {n} earlier sessions): all {} measures of the latest session are within normal variation.",
            checks.len()
        )
    } else {
        format!(
            "Against the usual (up to {n} earlier sessions), outside normal variation: {}. The other {} measures are within it.",
            flagged.join("; "),
            checks.len() - flagged.len()
        )
    })
}
