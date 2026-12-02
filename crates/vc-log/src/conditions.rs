//! Constraints (P4-07): takes sung under a physical condition (straw, cork, lying down, hand on
//! belly, candle) compared with the same drill's plain takes over the digest period.

use crate::digest::{DrillStats, drill_stats};
use crate::schema::TakeSummary;
use serde::Serialize;

/// Fewest takes on each side for a comparison.
const MIN_TAKES: usize = 2;

/// One drill's takes under one condition against its plain takes.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ConditionCompare {
    pub drill_id: String,
    pub condition: String,
    pub with_takes: u32,
    pub without_takes: u32,
    /// Measures both sides have, as (name, with, without).
    pub measures: Vec<(String, f64, f64)>,
}

/// The drill's main measures, by name, with their unit (for the rendered line).
const MEASURES: [(&str, &str); 8] = [
    ("hit_pct", "%"),
    ("abs_cents_median", " c"),
    ("held_max_s", " s"),
    ("cpps_db", " dB"),
    ("h1_h2_db", " dB"),
    ("onset_rise_ms", " ms"),
    ("mouth_open_median", ""),
    ("breaks_per_take", ""),
];

fn measure(s: &DrillStats, name: &str) -> Option<f64> {
    match name {
        "hit_pct" => s.hit_pct,
        "abs_cents_median" => s.abs_cents_median,
        "held_max_s" => s.held_max_s,
        "cpps_db" => s.cpps_db,
        "h1_h2_db" => s.h1_h2_db,
        "onset_rise_ms" => s.onset_rise_ms,
        "mouth_open_median" => s.mouth_open_median,
        "breaks_per_take" => s.breaks_per_take,
        _ => None,
    }
}

/// Every (drill, condition) with at least two takes under the condition and two plain ones.
/// Takes logged with `condition: "none"` count as plain.
pub fn compare(takes: &[&TakeSummary]) -> Vec<ConditionCompare> {
    let plain = |t: &&&TakeSummary| t.condition.as_deref().is_none_or(|c| c == "none");
    let mut pairs: Vec<(String, String)> = Vec::new();
    for t in takes {
        if let Some(c) = t.condition.as_deref().filter(|c| *c != "none") {
            let key = (t.drill_id.clone(), c.to_string());
            if !pairs.contains(&key) {
                pairs.push(key);
            }
        }
    }
    pairs
        .into_iter()
        .filter_map(|(drill, cond)| {
            let with: Vec<&TakeSummary> = takes
                .iter()
                .filter(|t| t.drill_id == drill && t.condition.as_deref() == Some(cond.as_str()))
                .copied()
                .collect();
            let without: Vec<&TakeSummary> =
                takes.iter().filter(|t| t.drill_id == drill).filter(plain).copied().collect();
            if with.len() < MIN_TAKES || without.len() < MIN_TAKES {
                return None;
            }
            let (a, b) = (drill_stats(&drill, &with), drill_stats(&drill, &without));
            let measures = MEASURES
                .iter()
                .filter_map(|(m, _)| Some((m.to_string(), measure(&a, m)?, measure(&b, m)?)))
                .collect();
            Some(ConditionCompare {
                drill_id: drill,
                condition: cond,
                with_takes: with.len() as u32,
                without_takes: without.len() as u32,
                measures,
            })
        })
        .collect()
}

/// One line per comparison, or `None` when there is nothing to compare.
pub fn render(c: &[ConditionCompare]) -> Option<String> {
    if c.is_empty() {
        return None;
    }
    let mut o = String::from("With a condition against plain takes (with vs without):");
    for x in c {
        let parts: Vec<String> = x
            .measures
            .iter()
            .map(|(m, a, b)| {
                let unit = MEASURES.iter().find(|(n, _)| n == m).map_or("", |(_, u)| u);
                let digits = if unit.is_empty() {
                    2
                } else if unit == " dB" {
                    1
                } else {
                    0
                };
                format!("{} {a:.digits$}{unit} vs {b:.digits$}{unit}", label(m))
            })
            .collect();
        o.push_str(&format!(
            "\n- {} {} ({} vs {} takes): {}",
            x.drill_id,
            x.condition,
            x.with_takes,
            x.without_takes,
            if parts.is_empty() { "no shared measures".into() } else { parts.join(", ") }
        ));
    }
    Some(o)
}

fn label(m: &str) -> &'static str {
    match m {
        "hit_pct" => "hit",
        "abs_cents_median" => "error",
        "held_max_s" => "longest",
        "cpps_db" => "CPPS",
        "h1_h2_db" => "H1–H2",
        "onset_rise_ms" => "onset",
        "mouth_open_median" => "mouth",
        "breaks_per_take" => "breaks",
        _ => "",
    }
}
