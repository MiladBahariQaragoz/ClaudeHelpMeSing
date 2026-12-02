//! Personal experiments (P4-12): one question, two or three conditions, one measure.
//!
//! An experiment file (`experiments/<id>.json` in the data folder) says what each condition changes
//! in the plan blocks that name the experiment (`"experiment": "<id>"`), which measure answers the
//! question and on which drill it is read, for how many days, and a seed. The conditions are given
//! to the days in a balanced, shuffled order that the seed reproduces (research 14.9: n-of-1
//! trials), so a good week does not favour one of them. The app applies the day's condition to
//! Today's plan before running it ([`apply`]) and every take of a tagged block logs
//! `experiment {id, condition}`.

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// Folder of the experiment files, in the data folder.
pub const DIR: &str = "experiments";
pub const SCHEMA_VERSION: u32 = 1;
/// Fewest and most days an experiment may run.
pub const MIN_DAYS: u32 = 4;
pub const MAX_DAYS: u32 = 60;

/// What a condition may change in a tagged block.
const CHANGE_KEYS: [&str; 4] = ["feedback_level", "params", "cue", "warm_up"];

/// Measures an experiment can be read on: a take measure (`summary.<id>` in the logs), or
/// `hit_pct`, the share of a day's sung takes that hit. Each says whether higher is better.
pub const MEASURES: [(&str, bool, &str); 16] = [
    ("hit_pct", true, "% of sung takes that hit"),
    ("median_abs_cents", false, "median pitch error, cents"),
    ("within_tolerance_pct", true, "% of the time within tolerance"),
    ("steadiness_cents", false, "pitch wobble on held notes, cents"),
    ("cpps_db", true, "clarity (CPPS), dB"),
    ("h1_h2_db", false, "breathiness (H1–H2), dB"),
    ("onset_rise_ms", false, "onset rise, ms"),
    ("held_s", true, "longest note held, s"),
    ("swell_db", true, "swell size, dB"),
    ("range_high_midi", true, "highest note (MIDI)"),
    ("breaks", false, "register breaks per take"),
    ("interval_error_cents", false, "sung interval error, cents"),
    ("similarity", true, "imitation similarity, %"),
    ("dynamic_range_db", true, "loudness range of a phrase, dB"),
    ("vibrato_extent_cents", true, "vibrato extent, cents"),
    ("loudness_dbfs", true, "level, dBFS"),
];

/// One experiment, as its file holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Experiment {
    pub schema_version: u32,
    /// Lower-case letters, digits and dashes.
    pub id: String,
    /// The question, in the singer's words ("Does a straw warm-up make my tone clearer?").
    pub question: String,
    /// The drill the measure is read on.
    pub drill_id: String,
    /// A measure id from [`MEASURES`].
    pub measure: String,
    pub days: u32,
    pub seed: u64,
    pub conditions: Vec<ExperimentCondition>,
    /// The first day (local date), set by `vcoach experiment start`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_on: Option<String>,
    /// Set by `vcoach experiment stop`: no condition is applied from this day on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_on: Option<String>,
}

/// One arm of an experiment: what it changes in the tagged blocks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExperimentCondition {
    /// Lower-case letters, digits and dashes ("plain", "straw").
    pub id: String,
    /// What the singer is told, if anything ("With a straw warm-up today").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Plan block keys this condition sets: `feedback_level`, `params` (merged key by key), `cue`,
    /// and `warm_up`, a whole block run before the first tagged block. Empty: the block as written.
    #[serde(default)]
    pub change: Map<String, Value>,
}

/// Where an experiment stands on a day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Day {
    /// Not started yet (no start date, or a later one).
    NotStarted,
    /// Day `index` (0-based) of the experiment, with the condition given to it.
    Running {
        index: u32,
        condition: usize,
    },
    /// All days are past.
    Finished,
    Stopped,
}

impl Experiment {
    /// Problems that make the file unusable, as sentences.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.schema_version != SCHEMA_VERSION {
            out.push(format!("schema_version must be {SCHEMA_VERSION}"));
        }
        if !slug(&self.id) {
            out.push("id must be 1–60 lower-case letters, digits and dashes".into());
        }
        if self.question.trim().is_empty() {
            out.push("question must say what the experiment asks".into());
        }
        if self.drill_id.trim().is_empty() {
            out.push("drill_id must name the drill the measure is read on".into());
        }
        if measure(&self.measure).is_none() {
            let ids: Vec<&str> = MEASURES.iter().map(|m| m.0).collect();
            out.push(format!("measure must be one of {}", ids.join(", ")));
        }
        let k = self.conditions.len();
        if !(2..=3).contains(&k) {
            out.push("conditions: give two or three".into());
        }
        if !(MIN_DAYS..=MAX_DAYS).contains(&self.days) {
            out.push(format!("days must be {MIN_DAYS} to {MAX_DAYS}"));
        } else if k > 0 && (self.days as usize) < 2 * k {
            out.push("days: each condition needs at least two days".into());
        }
        for (i, c) in self.conditions.iter().enumerate() {
            if !slug(&c.id) {
                out.push(format!("conditions[{i}].id must be lower-case letters, digits and dashes"));
            }
            if c.label.as_ref().is_some_and(|l| l.chars().count() > 120) {
                out.push(format!("conditions[{i}].label must be at most 120 characters"));
            }
            if self.conditions[..i].iter().any(|o| o.id == c.id) {
                out.push(format!("conditions[{i}].id {} is used twice", c.id));
            }
            for key in c.change.keys() {
                if !CHANGE_KEYS.contains(&key.as_str()) {
                    out.push(format!(
                        "conditions[{i}].change.{key}: a condition may change {}",
                        CHANGE_KEYS.join(", ")
                    ));
                }
            }
            if c.change.get("params").is_some_and(|p| !p.is_object()) {
                out.push(format!("conditions[{i}].change.params must be an object"));
            }
            if c.change.get("warm_up").is_some_and(|p| !p.is_object()) {
                out.push(format!("conditions[{i}].change.warm_up must be a plan block"));
            }
        }
        if self.conditions.len() >= 2
            && self.conditions.iter().skip(1).all(|c| c.change == self.conditions[0].change)
        {
            out.push("conditions: they all change the same thing, so there is nothing to compare".into());
        }
        if let Some(d) = &self.started_on
            && d.parse::<Date>().is_err()
        {
            out.push("started_on must be a date like 2026-12-03".into());
        }
        out
    }

    /// The condition index for each day, in order: every condition equally often (the first ones
    /// once more when the days do not divide evenly), shuffled with the seed.
    pub fn schedule(&self) -> Vec<usize> {
        let k = self.conditions.len().max(1);
        let mut days: Vec<usize> = (0..self.days as usize).map(|i| i % k).collect();
        let mut rng = SplitMix(self.seed);
        for i in (1..days.len()).rev() {
            let j = (rng.next() % (i as u64 + 1)) as usize;
            days.swap(i, j);
        }
        days
    }

    /// Where the experiment stands on `date`.
    pub fn day(&self, date: Date) -> Day {
        let Some(start) = self.started_on.as_deref().and_then(|d| d.parse::<Date>().ok()) else {
            return Day::NotStarted;
        };
        if self.stopped_on.as_deref().and_then(|d| d.parse::<Date>().ok()).is_some_and(|s| date >= s) {
            return Day::Stopped;
        }
        let Ok(span) = start.until(date) else { return Day::NotStarted };
        let index = span.get_days();
        if index < 0 {
            return Day::NotStarted;
        }
        match self.schedule().get(index as usize) {
            Some(&condition) => Day::Running { index: index as u32, condition },
            None => Day::Finished,
        }
    }

    /// The condition given to `date`, if the experiment runs that day.
    pub fn condition_on(&self, date: Date) -> Option<&ExperimentCondition> {
        match self.day(date) {
            Day::Running { condition, .. } => self.conditions.get(condition),
            _ => None,
        }
    }

    /// Whether the singer can be kept from knowing the condition until the take starts: only
    /// when the conditions differ in nothing but the feedback level.
    pub fn blindable(&self) -> bool {
        self.conditions.iter().all(|c| c.change.keys().all(|k| k == "feedback_level"))
    }

    /// Whether higher values of the measure are better.
    pub fn higher_is_better(&self) -> bool {
        measure(&self.measure).is_none_or(|m| m.1)
    }
}

/// A measure's entry in [`MEASURES`].
pub fn measure(id: &str) -> Option<(&'static str, bool, &'static str)> {
    MEASURES.iter().copied().find(|m| m.0 == id)
}

fn slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 60
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Applies the conditions of `experiments` on `date` to a plan's JSON: every block naming a
/// running experiment (`"experiment": "<id>"`) gets the day's change and is tagged
/// `{"id", "condition"}`; a condition's warm-up block goes before the first tagged block. A block
/// naming an experiment that is not running that day loses the name and runs as written.
pub fn apply(plan: &mut Value, experiments: &[Experiment], date: Date) {
    let Some(blocks) = plan.get_mut("blocks").and_then(Value::as_array_mut) else { return };
    let mut out: Vec<Value> = Vec::with_capacity(blocks.len());
    let mut warmed: Vec<String> = Vec::new();
    for mut block in std::mem::take(blocks) {
        let named = block.get("experiment").and_then(Value::as_str).map(str::to_string);
        let Some(id) = named else {
            out.push(block);
            continue;
        };
        let exp = experiments.iter().find(|e| e.id == id);
        let running = exp.and_then(|e| e.condition_on(date));
        let blind = exp.is_some_and(Experiment::blindable);
        let Some(obj) = block.as_object_mut() else {
            out.push(block);
            continue;
        };
        let Some(cond) = running else {
            obj.remove("experiment");
            out.push(block);
            continue;
        };
        let tag = serde_json::json!({ "id": id, "condition": cond.id });
        for (key, value) in &cond.change {
            match key.as_str() {
                "params" => {
                    let params = obj.entry("params").or_insert_with(|| Value::Object(Map::new()));
                    if let (Some(p), Some(add)) = (params.as_object_mut(), value.as_object()) {
                        for (k, v) in add {
                            p.insert(k.clone(), v.clone());
                        }
                    }
                }
                "warm_up" => {
                    if !warmed.contains(&id)
                        && let Some(mut w) = value.as_object().cloned()
                    {
                        w.insert("experiment".into(), tag.clone());
                        out.push(Value::Object(w));
                        warmed.push(id.clone());
                    }
                }
                _ => {
                    obj.insert(key.clone(), value.clone());
                }
            }
        }
        // The singer is told the condition, unless it can be kept blind.
        if let (Some(label), false) = (&cond.label, blind) {
            let note = match obj.get("note").and_then(Value::as_str) {
                Some(n) => format!("{n} ({label})"),
                None => label.clone(),
            };
            obj.insert("note".into(), Value::String(note));
        }
        obj.insert("experiment".into(), tag);
        out.push(block);
    }
    *blocks = out;
}

/// Path of experiment `id` under the data folder.
pub fn path(root: &Path, id: &str) -> PathBuf {
    root.join(DIR).join(format!("{id}.json"))
}

/// Every readable experiment file, sorted by id; unreadable ones are named in the second list.
pub fn load_all(root: &Path) -> (Vec<Experiment>, Vec<String>) {
    let (mut found, mut bad) = (Vec::new(), Vec::new());
    let Ok(entries) = std::fs::read_dir(root.join(DIR)) else { return (found, bad) };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "json") {
            continue;
        }
        match std::fs::read(&p).ok().and_then(|b| serde_json::from_slice::<Experiment>(&b).ok()) {
            Some(x) => found.push(x),
            None => bad.push(p.display().to_string()),
        }
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    (found, bad)
}

/// Writes an experiment file (pretty JSON).
pub fn save(root: &Path, e: &Experiment) -> std::io::Result<PathBuf> {
    let p = path(root, &e.id);
    std::fs::create_dir_all(root.join(DIR))?;
    let text = serde_json::to_string_pretty(e).map_err(std::io::Error::other)?;
    std::fs::write(&p, text + "\n")?;
    Ok(p)
}

/// The local date today.
pub fn today() -> Date {
    jiff::ZonedDateTime::now().date()
}

/// A small seeded generator (splitmix64): the same seed gives the same schedule everywhere.
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn straw(days: u32, seed: u64) -> Experiment {
        serde_json::from_value(serde_json::json!({
            "schema_version": 1, "id": "straw-warm-up", "question": "Does a straw warm-up make my tone clearer?",
            "drill_id": "sustain", "measure": "cpps_db", "days": days, "seed": seed,
            "conditions": [
                {"id": "plain", "change": {}},
                {"id": "straw", "label": "Straw warm-up today",
                 "change": {"params": {"condition": "straw"},
                            "warm_up": {"drill_id": "siren", "reps": 2, "params": {"condition": "straw"}}}}
            ],
            "started_on": "2026-12-03"
        }))
        .unwrap()
    }

    #[test]
    fn ten_days_give_each_of_two_conditions_five_in_an_order_the_seed_reproduces() {
        let e = straw(10, 7);
        assert!(e.problems().is_empty(), "{:?}", e.problems());
        let s = e.schedule();
        assert_eq!(s.len(), 10);
        assert_eq!(s.iter().filter(|&&c| c == 0).count(), 5);
        assert_eq!(s, straw(10, 7).schedule(), "the same seed, the same order");
        assert_ne!(s, (0..10).map(|i| i % 2).collect::<Vec<_>>(), "shuffled, not alternating");
        // Different seeds give different orders (most of the time; these two do).
        let others: Vec<Vec<usize>> = (0..20).map(|seed| straw(10, seed).schedule()).collect();
        assert!(others.iter().any(|o| *o != s));
        // An uneven split: the extra day goes to the first condition.
        let odd = straw(9, 3).schedule();
        assert_eq!(odd.iter().filter(|&&c| c == 0).count(), 5);
    }

    #[test]
    fn the_day_follows_the_start_date_and_ends() {
        let e = straw(10, 7);
        let d = |s: &str| s.parse::<Date>().unwrap();
        assert_eq!(e.day(d("2026-12-02")), Day::NotStarted);
        assert_eq!(e.day(d("2026-12-03")), Day::Running { index: 0, condition: e.schedule()[0] });
        assert_eq!(e.day(d("2026-12-12")), Day::Running { index: 9, condition: e.schedule()[9] });
        assert_eq!(e.day(d("2026-12-13")), Day::Finished);
        let mut stopped = e.clone();
        stopped.stopped_on = Some("2026-12-05".into());
        assert_eq!(stopped.day(d("2026-12-04")), Day::Running { index: 1, condition: e.schedule()[1] });
        assert_eq!(stopped.day(d("2026-12-05")), Day::Stopped);
        assert!(!e.blindable());
    }

    #[test]
    fn tagged_blocks_get_the_days_change_and_others_are_left_alone() {
        let e = straw(10, 7);
        let plan = || {
            serde_json::json!({"blocks": [
                {"drill_id": "pitch-match"},
                {"drill_id": "sustain", "reps": 4, "params": {"low": "A2"}, "experiment": "straw-warm-up"},
                {"drill_id": "sustain", "reps": 2, "experiment": "straw-warm-up"}
            ]})
        };
        let day_of = |c: usize| {
            let i = e.schedule().iter().position(|&x| x == c).unwrap() as i64;
            "2026-12-03".parse::<Date>().unwrap().checked_add(jiff::Span::new().days(i)).unwrap()
        };
        let mut p = plan();
        apply(&mut p, std::slice::from_ref(&e), day_of(1));
        let b = p["blocks"].as_array().unwrap();
        assert_eq!(b.len(), 4, "the warm-up goes in once");
        assert_eq!(b[0], serde_json::json!({"drill_id": "pitch-match"}));
        assert_eq!(b[1]["drill_id"], "siren");
        assert_eq!(b[1]["experiment"], serde_json::json!({"id": "straw-warm-up", "condition": "straw"}));
        assert_eq!(b[2]["params"], serde_json::json!({"low": "A2", "condition": "straw"}));
        assert_eq!(b[3]["params"]["condition"], "straw");
        assert_eq!(b[3]["experiment"]["condition"], "straw");
        assert_eq!(b[2]["note"], "Straw warm-up today");

        let mut p = plan();
        apply(&mut p, std::slice::from_ref(&e), day_of(0));
        let b = p["blocks"].as_array().unwrap();
        assert_eq!(b.len(), 3);
        assert_eq!(b[1]["params"], serde_json::json!({"low": "A2"}));
        assert_eq!(b[1]["experiment"]["condition"], "plain");

        // Before the start: the name is dropped and the block runs as written.
        let mut p = plan();
        apply(&mut p, std::slice::from_ref(&e), "2026-11-30".parse().unwrap());
        assert!(p["blocks"][1].get("experiment").is_none());
    }

    #[test]
    fn bad_files_are_explained() {
        let mut e = straw(10, 7);
        e.measure = "loudness".into();
        e.conditions[1].change.insert("drill_id".into(), "siren".into());
        e.days = 3;
        let p = e.problems().join("\n");
        assert!(p.contains("measure must be one of hit_pct"), "{p}");
        assert!(p.contains("change.drill_id"), "{p}");
        assert!(p.contains("days must be 4 to 60"), "{p}");
        let mut same = straw(10, 7);
        same.conditions[1].change.clear();
        assert!(same.problems().join(" ").contains("nothing to compare"));
    }
}
