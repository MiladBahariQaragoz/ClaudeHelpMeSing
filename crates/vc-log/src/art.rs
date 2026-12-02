//! The digest's phase 4 section: expression of phrases, imitation over time, and contrast sets.
//!
//! Expression and imitation read the take summaries (and, for an imitation's biggest differences,
//! the newest take file of each reference); contrast sets are found in the order the takes were
//! sung: three takes of one pair in a row, the two extremes then the middle.

use crate::digest::Loaded;
use crate::schema::{TakeDetail, TakeSummary, round};
use serde::Serialize;
use std::fmt::Write as _;
use std::path::Path;

/// Phrase-like drills whose takes carry expression measures.
const EXPRESSIVE: [&str; 2] = ["phrase", "imitate"];

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ArtDigest {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub expression: Vec<ExpressionStats>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub imitation: Vec<ImitationStats>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub contrast: Vec<ContrastStats>,
}

/// One expressive drill over the period.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ExpressionStats {
    pub drill_id: String,
    pub takes: u32,
    /// Median loudness range of the phrases, dB, over the period and in its first and last
    /// sessions (to see a change).
    pub dynamic_range_db: Option<f64>,
    pub dynamic_range_first_db: Option<f64>,
    pub dynamic_range_last_db: Option<f64>,
    /// Median time from the start of a long note to its vibrato, seconds.
    pub vibrato_onset_s: Option<f64>,
}

/// One reference imitated over the period.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ImitationStats {
    pub reference_id: String,
    pub reference_name: String,
    pub takes: u32,
    /// Similarity (0–100) of the first and the newest take, and the best.
    pub first: Option<f64>,
    pub last: Option<f64>,
    pub best: Option<f64>,
    /// The newest take's biggest differences, in words.
    pub latest_differences: Vec<String>,
}

/// One contrast pair's sets over the period.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ContrastStats {
    pub pair: String,
    pub sets: u32,
    /// Sets where the pair's measure put the two extremes the right way round.
    pub separated: u32,
    /// Of those, sets where the middle way landed between them (20–80% of the way).
    pub middle_between: u32,
    /// The measure the pair is read on.
    pub measure: String,
}

/// Reads a measure off a take.
pub type TakeMeasure = fn(&TakeSummary) -> Option<f64>;

/// The takes of one imitated reference: (similarity, session, take).
type RefTakes<'a> = Vec<(f64, &'a Loaded, &'a TakeSummary)>;

/// The measure a contrast pair is read on, and its value on a take. The first extreme of each
/// pair should read lower (pressed: lower H1–H2; nearly closed mouth: less open; dark: lower F2;
/// soft: lower level).
pub fn contrast_measure(pair: &str) -> Option<(&'static str, TakeMeasure)> {
    Some(match pair {
        "pressed-breathy" => ("H1–H2", |t| t.summary.h1_h2_db),
        "mouth" => ("the mouth opening", |t| t.summary.mouth_open_median.or(t.summary.f1_hz)),
        "dark-bright" => ("F2", |t| t.summary.f2_hz),
        "soft-loud" => ("the level", |t| t.summary.loudness_dbfs),
        _ => return None,
    })
}

/// Where a set's middle way landed: `None` when the measure is missing on a take; `Some(None)`
/// when the extremes did not separate; otherwise the share of the way from the first extreme to
/// the second (0.2–0.8 is "between").
pub fn contrast_share(pair: &str, set: [&TakeSummary; 3]) -> Option<Option<f64>> {
    let (_, get) = contrast_measure(pair)?;
    let (a, b, mid) = (get(set[0])?, get(set[1])?, get(set[2])?);
    Some((a < b).then(|| (mid - a) / (b - a)))
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 })
}

/// The section for `period` (oldest session first); `None` when nothing in it is phase 4 work.
pub fn digest(root: &Path, period: &[&Loaded]) -> Option<ArtDigest> {
    let mut out = ArtDigest::default();
    for drill in EXPRESSIVE {
        let per_session: Vec<Vec<&TakeSummary>> = period
            .iter()
            .map(|l| {
                l.session
                    .takes
                    .iter()
                    .filter(|t| t.drill_id == drill && t.summary.outcome != "silent")
                    .collect()
            })
            .filter(|v: &Vec<&TakeSummary>| !v.is_empty())
            .collect();
        let all: Vec<&TakeSummary> = per_session.iter().flatten().copied().collect();
        let ranges =
            |v: &[&TakeSummary]| median(v.iter().filter_map(|t| t.summary.dynamic_range_db).collect());
        let r1 = |x: Option<f64>| x.map(|v| round(v, 1));
        if all.iter().any(|t| t.summary.dynamic_range_db.is_some()) {
            out.expression.push(ExpressionStats {
                drill_id: drill.into(),
                takes: all.len() as u32,
                dynamic_range_db: r1(ranges(&all)),
                dynamic_range_first_db: r1(per_session.first().and_then(|s| ranges(s))),
                dynamic_range_last_db: r1(per_session.last().and_then(|s| ranges(s))),
                vibrato_onset_s: median(all.iter().filter_map(|t| t.summary.vibrato_onset_s).collect())
                    .map(|v| round(v, 2)),
            });
        }
    }
    // Imitation: per reference, in the order first imitated.
    let mut refs: Vec<(String, String, RefTakes)> = Vec::new();
    for l in period {
        // Song takes are compared with their song the same way, per section.
        for t in l.session.takes.iter().filter(|t| t.drill_id == "imitate" || t.drill_id == "song") {
            let Some(sim) = t.summary.similarity else { continue };
            let Some(detail) = read_detail(root, l, t) else { continue };
            let Some(im) = detail.imitation else { continue };
            match refs.iter_mut().find(|r| r.0 == im.reference_id) {
                Some(r) => r.2.push((sim, l, t)),
                None => refs.push((im.reference_id.clone(), im.reference_name.clone(), vec![(sim, l, t)])),
            }
        }
    }
    for (id, name, takes) in refs {
        let latest = takes.last().and_then(|(_, l, t)| read_detail(root, l, t)).and_then(|d| d.imitation);
        out.imitation.push(ImitationStats {
            reference_id: id,
            reference_name: name,
            takes: takes.len() as u32,
            first: takes.first().map(|x| round(x.0, 0)),
            last: takes.last().map(|x| round(x.0, 0)),
            best: takes.iter().map(|x| x.0).max_by(f64::total_cmp).map(|v| round(v, 0)),
            latest_differences: latest.map(|i| i.differences).unwrap_or_default(),
        });
    }
    // Contrast sets: three takes of one pair in a row within a session, the first way first.
    for l in period {
        let takes: Vec<&TakeSummary> = l.session.takes.iter().filter(|t| t.contrast.is_some()).collect();
        let mut i = 0;
        while i + 3 <= takes.len() {
            let pair = takes[i].contrast.clone().unwrap_or_default();
            let set = [takes[i], takes[i + 1], takes[i + 2]];
            if set.iter().any(|t| t.contrast.as_deref() != Some(pair.as_str())) {
                i += 1;
                continue;
            }
            i += 3;
            let Some((what, _)) = contrast_measure(&pair) else { continue };
            let stats = match out.contrast.iter_mut().find(|c| c.pair == pair) {
                Some(s) => s,
                None => {
                    out.contrast.push(ContrastStats {
                        pair: pair.clone(),
                        sets: 0,
                        separated: 0,
                        middle_between: 0,
                        measure: what.into(),
                    });
                    out.contrast.last_mut().expect("just pushed")
                }
            };
            stats.sets += 1;
            if let Some(Some(share)) = contrast_share(&pair, set) {
                stats.separated += 1;
                stats.middle_between += u32::from((0.2..=0.8).contains(&share));
            }
        }
    }
    (!out.expression.is_empty() || !out.imitation.is_empty() || !out.contrast.is_empty()).then_some(out)
}

fn read_detail(root: &Path, l: &Loaded, t: &TakeSummary) -> Option<TakeDetail> {
    let bytes = std::fs::read(root.join("sessions").join(&l.folder).join(&t.file)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The section as text.
pub fn render(a: &ArtDigest) -> String {
    let mut o = String::new();
    let num = |v: Option<f64>, unit: &str| v.map_or("–".to_string(), |v| format!("{v}{unit}"));
    if !a.expression.is_empty() {
        let _ = writeln!(o, "Expression:");
        for e in &a.expression {
            let change = match (e.dynamic_range_first_db, e.dynamic_range_last_db) {
                (Some(f), Some(l)) if f != l => format!(" (first session {f} dB, last {l} dB)"),
                _ => String::new(),
            };
            let _ = writeln!(
                o,
                "  {}: {} takes, loudness range {}{change}, vibrato onset {}",
                e.drill_id,
                e.takes,
                num(e.dynamic_range_db, " dB"),
                num(e.vibrato_onset_s, " s")
            );
        }
    }
    if !a.imitation.is_empty() {
        let _ = writeln!(o, "Imitation:");
        for i in &a.imitation {
            let _ = writeln!(
                o,
                "  {} ({}): {} takes, similarity {} → {} (best {})",
                i.reference_name,
                i.reference_id,
                i.takes,
                num(i.first, ""),
                num(i.last, ""),
                num(i.best, "")
            );
            if !i.latest_differences.is_empty() {
                let _ = writeln!(o, "    latest: {}", i.latest_differences.join(" "));
            }
        }
    }
    if !a.contrast.is_empty() {
        let _ = writeln!(o, "Contrast sets:");
        for c in &a.contrast {
            let _ = writeln!(
                o,
                "  {}: {} sets; {} separated on {}, the middle between them in {}",
                c.pair, c.sets, c.separated, c.measure, c.middle_between
            );
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(pair: &str, way: &str, h1h2: f64) -> TakeSummary {
        let mut t: TakeSummary = serde_json::from_value(serde_json::json!({
            "index": 1, "drill_id": "contrast", "file": "", "started_s": 0.0, "ended_s": 1.0,
            "feedback_level": "after-take",
            "summary": {"outcome": "hit", "tolerance_cents": 50.0, "notes": 1, "phonation_s": 2.0},
        }))
        .unwrap();
        t.contrast = Some(pair.into());
        t.way = Some(way.into());
        t.summary.h1_h2_db = Some(h1h2);
        t
    }

    #[test]
    fn contrast_sets_are_read_in_threes() {
        let set = [take("pressed-breathy", "pressed", 1.0), take("pressed-breathy", "breathy", 12.0)];
        let mid = take("pressed-breathy", "balanced", 6.0);
        assert_eq!(contrast_share("pressed-breathy", [&set[0], &set[1], &mid]), Some(Some(5.0 / 11.0)));
        let flat = take("pressed-breathy", "breathy", 0.5);
        assert_eq!(contrast_share("pressed-breathy", [&set[0], &flat, &mid]), Some(None));
        assert_eq!(contrast_share("kazoo", [&set[0], &set[1], &mid]), None);
    }
}
