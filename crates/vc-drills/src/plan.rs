//! Practice plans (P1-27, plan section 5.5): `plan/current.json` in the data folder, written by a
//! coach (an agent with the coaching skill, or a person) and run by the app as "Today's plan".
//!
//! The format is described for writers by `skill/vocal-coach/references/plan.schema.json`. This
//! module is the check the app and `vcoach plan validate` use: it reports every problem at once,
//! each with the path of the value (`blocks[1].params.low`), and also checks what a schema cannot
//! (known cue ids, a range that fits the drill).

use crate::catalog::{Catalog, CueType};
use crate::def::{self, DrillDef, DrillKind, Feedback, Params};
use crate::quiz::{Answer, Family};
use crate::theory::{Degrees, Directions, Interval, IntervalSet};
use serde_json::{Map, Value};
use std::fmt;
use vc_core::Note;

pub const PLAN_SCHEMA_VERSION: u64 = 1;

/// Where the plan lives, in the data folder.
pub const CURRENT: &str = "plan/current.json";
/// Earlier plans, as `<plan_id>.json`, in the data folder.
pub const HISTORY: &str = "plan/history";

/// Time per take besides the reference and the turn: reading the result and rating it, seconds.
pub const TAKE_OVERHEAD_S: f32 = 8.0;

/// Limits (also in the schema).
pub const MAX_BLOCKS: usize = 12;
/// Expected length of a battery turn that ends when the sound stops, seconds.
const TYPICAL_HOLD_S: f32 = 15.0;
pub const MAX_REPS: u64 = 50;
/// Notes a plan may use (the app's range pickers): C2 to C6.
pub const LOWEST: i32 = 36;
pub const HIGHEST: i32 = 84;

/// A checked plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub plan_id: String,
    pub written_by: String,
    pub written_at: String,
    /// The one thing the plan works on.
    pub focus: String,
    pub rationale: Option<String>,
    pub blocks: Vec<Block>,
    pub safety_note: Option<String>,
}

/// One drill run of a plan, with everything resolved against the drill's defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub drill_id: String,
    pub params: Params,
    /// The cue tried in every take of the block; `None` uses the app's after-take tips.
    pub cue: Option<PlanCue>,
    /// Why this block (shown to the singer).
    pub note: Option<String>,
    /// The problem this block tests, and which side of the comparison it is.
    pub probe: Option<Probe>,
    /// A listening block (the ear check or a quiz): nothing is sung. `params.reps` is the number
    /// of questions and `params.low`/`high` the range of the stimuli.
    pub listen: Option<Listen>,
    /// `items: "due"`: at block start the app replaces the block's intervals (interval drills) or
    /// answers (quizzes) with the items due for review (`vcoach ear`), topped up with the weakest.
    pub due_items: bool,
    /// Phrase drill: what to sing (`params.text`), shown on the card and logged with each take.
    pub text: Option<String>,
    /// Imitate drill: which reference (`params.reference`: an id, `latest`, or
    /// `latest:<drill id>`); the app looks it up when the block starts.
    pub reference: Option<String>,
    /// The personal experiment the block belongs to (`experiment`): its id, and once the app has
    /// applied the day's condition (`vc_log::experiment::apply`), that condition.
    pub experiment: Option<BlockExperiment>,
    /// Song drill: which song and which of its phrases (`params.song`, `phrase`, `phrases`,
    /// `verse`); the app looks the song up when the block starts.
    pub song: Option<SongPick>,
}

/// The part of a song a song block sings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SongPick {
    /// `<pack>/<id>`: a shipped song, or one in the data folder's `songs/`.
    pub id: String,
    /// First phrase, 1-based.
    pub phrase: u32,
    /// Phrases sung in one take.
    pub phrases: u32,
    /// Verse whose words are sung, 1-based.
    pub verse: u32,
}

/// A block's experiment: the plan names the id; the app adds the day's condition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockExperiment {
    pub id: String,
    pub condition: Option<String>,
}

/// Items a due-items block asks for: intervals for an interval drill, answers for a quiz.
pub const DUE_INTERVALS: usize = 3;
pub const DUE_ANSWERS: usize = 4;

/// Listening drills a plan may name besides the sung ones (phase 5).
pub const LISTEN_DRILLS: [&str; 4] =
    ["pitch-discrimination", "interval-names", "chord-quality", "scale-degrees"];
/// Questions in a quiz block when the plan gives no `reps`.
pub const QUIZ_TRIALS: u32 = 30;
/// Typical length of the ear check, which ends by itself, seconds.
const EAR_CHECK_S: f32 = 180.0;

/// What a listening block runs.
#[derive(Clone, Debug, PartialEq)]
pub enum Listen {
    /// The ear check (pitch discrimination); it ends by itself after eight reversals.
    Discrimination,
    /// A listening quiz; `answers` fixes the answer set instead of growing it.
    Quiz { family: Family, answers: Option<Vec<Answer>> },
}

impl Listen {
    pub fn name(&self) -> &'static str {
        match self {
            Listen::Discrimination => "Ear check",
            Listen::Quiz { family, .. } => family.name(),
        }
    }
}

/// Display name of a block's drill (sung or listening).
pub fn drill_name(drill_id: &str) -> String {
    if drill_id == "pitch-discrimination" {
        return Listen::Discrimination.name().into();
    }
    if let Some(f) = Family::from_id(drill_id) {
        return f.name().into();
    }
    def::find(drill_id).map_or(drill_id.to_string(), |d| d.name)
}

/// A probe block: one arm of a comparison that tests a problem. The `plain` arm sings the drill as
/// usual; the `helped` arm changes one thing that should help if the problem is what it seems
/// (the live pitch line, a relaxed-face cue, a straw). `vcoach problems` compares the two.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    pub problem: String,
    pub arm: ProbeArm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeArm {
    Plain,
    Helped,
}

impl ProbeArm {
    pub fn as_str(self) -> &'static str {
        match self {
            ProbeArm::Plain => "plain",
            ProbeArm::Helped => "helped",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanCue {
    pub kind: CueType,
    /// A catalog cue (`data/cues/*.toml`), if the plan named one.
    pub id: Option<String>,
    pub text: String,
}

/// One problem with a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanError {
    /// Where: `blocks[0].cue.type`, or empty for the whole file.
    pub path: String,
    pub message: String,
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            write!(f, "{}", self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

pub const TOP_KEYS: [&str; 8] =
    ["schema_version", "plan_id", "written_by", "written_at", "focus", "rationale", "blocks", "safety_note"];
pub const BLOCK_KEYS: [&str; 9] =
    ["drill_id", "reps", "params", "cue", "feedback_level", "note", "probe", "items", "experiment"];
/// Problems a probe block may test (the ids of `vcoach problems`).
pub const PROBE_PROBLEMS: [&str; 18] = [
    "inaccurate-pitch",
    "scooping",
    "flat-endings",
    "sharp-endings",
    "weak-breath",
    "mouth-closed",
    "face-tension",
    "breathy-tone",
    "pressed-tone",
    "register-break",
    "little-ring",
    "vibrato",
    "pitch-hearing",
    "pitch-mapping",
    "melody-memory",
    "interval-size",
    "flat-dynamics",
    "late-vibrato",
];
const PROBE_KEYS: [&str; 2] = ["problem", "arm"];
pub const PARAM_KEYS: [&str; 23] = [
    "low",
    "high",
    "tolerance_cents",
    "summary_every",
    "intervals",
    "direction",
    "length",
    "max_leap",
    "imagine_s",
    "degrees",
    "answers",
    "max_s",
    "text",
    "reference",
    "section",
    "contrast",
    "condition",
    "vary",
    "along",
    "song",
    "phrase",
    "phrases",
    "verse",
];
pub const CUE_KEYS: [&str; 3] = ["type", "id", "text"];
/// Cue types a plan may ask for (result tips are the app's own, not a plan cue).
pub const PLAN_CUE_TYPES: [CueType; 5] =
    [CueType::Literal, CueType::External, CueType::Imagery, CueType::Analogy, CueType::SelfModel];
pub const FEEDBACK_LEVELS: [Feedback; 4] =
    [Feedback::Live, Feedback::AfterTake, Feedback::Summary, Feedback::None];

struct Check {
    errors: Vec<PlanError>,
}

impl Check {
    fn err(&mut self, path: &str, message: impl Into<String>) {
        self.errors.push(PlanError { path: path.to_string(), message: message.into() });
    }

    fn keys(&mut self, path: &str, obj: &Map<String, Value>, allowed: &[&str]) {
        for k in obj.keys().filter(|k| !allowed.contains(&k.as_str())) {
            let at = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
            self.err(&at, format!("unknown key (allowed: {})", allowed.join(", ")));
        }
    }

    /// A required, non-empty string of at most `max` characters.
    fn text(&mut self, path: &str, v: Option<&Value>, max: usize) -> Option<String> {
        match v {
            None | Some(Value::Null) => {
                self.err(path, "required");
                None
            }
            Some(v) => self.opt_text(path, Some(v), max),
        }
    }

    /// A string of 1 to `max` characters, or null / missing.
    fn opt_text(&mut self, path: &str, v: Option<&Value>, max: usize) -> Option<String> {
        match v {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if s.trim().is_empty() => {
                self.err(path, "must not be empty");
                None
            }
            Some(Value::String(s)) if s.chars().count() > max => {
                self.err(path, format!("too long ({} characters, at most {max})", s.chars().count()));
                None
            }
            Some(Value::String(s)) => Some(s.trim().to_string()),
            Some(other) => {
                self.err(path, format!("must be a string, not {}", kind(other)));
                None
            }
        }
    }

    /// An integer in `range`, or missing.
    fn int(&mut self, path: &str, v: Option<&Value>, range: std::ops::RangeInclusive<u64>) -> Option<u64> {
        let v = v?;
        match v.as_u64() {
            Some(n) if range.contains(&n) => Some(n),
            _ => {
                self.err(path, format!("must be a whole number from {} to {}", range.start(), range.end()));
                None
            }
        }
    }

    fn note(&mut self, path: &str, v: Option<&Value>) -> Option<Note> {
        let v = v?;
        let parsed = v.as_str().and_then(|s| s.parse::<Note>().ok());
        match parsed {
            Some(n) if (LOWEST..=HIGHEST).contains(&n.midi()) => Some(n),
            Some(n) => {
                self.err(path, format!("{n} is outside the notes the app offers (C2 to C6)"));
                None
            }
            None => {
                self.err(path, format!("{v} is not a note name like \"A3\" or \"F#4\""));
                None
            }
        }
    }
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "true/false",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

/// Checks a plan file against the built-in drills and cues.
pub fn parse(text: &str) -> Result<Plan, Vec<PlanError>> {
    parse_with(text, &def::builtin(), &Catalog::builtin())
}

pub fn parse_with(text: &str, drills: &[DrillDef], catalog: &Catalog) -> Result<Plan, Vec<PlanError>> {
    let v: Value = serde_json::from_str(text).map_err(|e| {
        vec![PlanError {
            path: String::new(),
            message: format!("not valid JSON (line {}, column {}): {e}", e.line(), e.column()),
        }]
    })?;
    let Value::Object(top) = &v else {
        return Err(vec![PlanError {
            path: String::new(),
            message: "the plan must be a JSON object".into(),
        }]);
    };
    let mut c = Check { errors: Vec::new() };
    c.keys("", top, &TOP_KEYS);
    match top.get("schema_version") {
        Some(n) if n.as_u64() == Some(PLAN_SCHEMA_VERSION) => {}
        None => c.err("schema_version", "required (1)"),
        Some(other) => c.err("schema_version", format!("{other} is not supported; this app reads version 1")),
    }
    let plan_id = c.text("plan_id", top.get("plan_id"), 64);
    if let Some(id) = &plan_id
        && !id.chars().all(|ch| ch.is_ascii_alphanumeric() || "._-".contains(ch))
    {
        c.err("plan_id", "use only letters, digits, '.', '_' and '-' (it becomes a file name)");
    }
    let written_by = c.text("written_by", top.get("written_by"), 100);
    let written_at = c.text("written_at", top.get("written_at"), 40);
    if let Some(t) = &written_at
        && t.parse::<jiff::Timestamp>().is_err()
    {
        c.err("written_at", format!("{t:?} is not an RFC 3339 time like \"2026-12-02T21:00:00+01:00\""));
    }
    let focus = c.text("focus", top.get("focus"), 200);
    let rationale = c.opt_text("rationale", top.get("rationale"), 1000);
    let safety_note = c.opt_text("safety_note", top.get("safety_note"), 1000);
    let mut blocks = Vec::new();
    match top.get("blocks") {
        None => c.err("blocks", "required: a list of 1 to 12 drill blocks"),
        Some(Value::Array(list)) if list.is_empty() || list.len() > MAX_BLOCKS => {
            c.err("blocks", format!("needs 1 to {MAX_BLOCKS} blocks, has {}", list.len()))
        }
        Some(Value::Array(list)) => {
            for (i, b) in list.iter().enumerate() {
                if let Some(b) = block(&mut c, &format!("blocks[{i}]"), b, drills, catalog) {
                    blocks.push(b);
                }
            }
        }
        Some(other) => c.err("blocks", format!("must be a list, not {}", kind(other))),
    }
    if !c.errors.is_empty() {
        return Err(c.errors);
    }
    Ok(Plan {
        plan_id: plan_id.unwrap_or_default(),
        written_by: written_by.unwrap_or_default(),
        written_at: written_at.unwrap_or_default(),
        focus: focus.unwrap_or_default(),
        rationale,
        blocks,
        safety_note,
    })
}

fn block(c: &mut Check, path: &str, v: &Value, drills: &[DrillDef], catalog: &Catalog) -> Option<Block> {
    let Value::Object(b) = v else {
        c.err(path, format!("must be an object, not {}", kind(v)));
        return None;
    };
    if let Some(id) = b.get("drill_id").and_then(Value::as_str)
        && LISTEN_DRILLS.contains(&id)
    {
        return listen_block(c, path, id, b, drills);
    }
    let before = c.errors.len();
    c.keys(path, b, &BLOCK_KEYS);
    let at = |k: &str| format!("{path}.{k}");
    let ids: Vec<&str> = drills.iter().map(|d| d.id.as_str()).chain(LISTEN_DRILLS).collect();
    let def = match b.get("drill_id") {
        None => {
            c.err(&at("drill_id"), format!("required (one of: {})", ids.join(", ")));
            None
        }
        Some(Value::String(id)) => {
            let d = drills.iter().find(|d| &d.id == id);
            if d.is_none() {
                c.err(&at("drill_id"), format!("unknown drill {id:?} (known: {})", ids.join(", ")));
            }
            d
        }
        Some(other) => {
            c.err(&at("drill_id"), format!("must be a string, not {}", kind(other)));
            None
        }
    };
    let mut params = def.map(|d| d.defaults);
    let mut text = None;
    let mut reference = None;
    let mut song: Option<SongPick> = None;
    if let Some(n) = c.int(&at("reps"), b.get("reps"), 1..=MAX_REPS)
        && let Some(p) = &mut params
    {
        p.reps = n as u32;
    }
    match b.get("feedback_level") {
        None | Some(Value::Null) => {}
        Some(v) => match FEEDBACK_LEVELS.iter().find(|f| v.as_str() == Some(f.as_str())) {
            Some(&f) => {
                if let Some(p) = &mut params {
                    p.feedback = f;
                }
            }
            None => c.err(
                &at("feedback_level"),
                format!(
                    "{v} is not a feedback level (one of: {})",
                    FEEDBACK_LEVELS.map(|f| f.as_str()).join(", ")
                ),
            ),
        },
    }
    match b.get("params") {
        None | Some(Value::Null) => {}
        Some(Value::Object(p)) => {
            let pp = at("params");
            c.keys(&pp, p, &PARAM_KEYS);
            let low = c.note(&format!("{pp}.low"), p.get("low"));
            let high = c.note(&format!("{pp}.high"), p.get("high"));
            let tol = match p.get("tolerance_cents") {
                None => None,
                Some(Value::Null) => Some(None),
                Some(v) => match v.as_f64() {
                    Some(x) if (5.0..=100.0).contains(&x) => Some(Some(x as f32)),
                    _ => {
                        c.err(&format!("{pp}.tolerance_cents"), "must be a number from 5 to 100, or null");
                        None
                    }
                },
            };
            let every = c.int(&format!("{pp}.summary_every"), p.get("summary_every"), 2..=20);
            let kind_of = def.map(|d| d.kind);
            let only = |c: &mut Check, key: &str, ok: bool, what: &str| {
                if p.contains_key(key) && kind_of.is_some() && !ok {
                    c.err(&format!("{pp}.{key}"), format!("only for {what}"));
                }
            };
            let interval = kind_of.is_some_and(DrillKind::is_interval);
            let melody = kind_of == Some(DrillKind::MelodyEcho);
            only(c, "intervals", interval, "interval drills (interval-echo, interval-sing)");
            only(c, "direction", interval, "interval drills (interval-echo, interval-sing)");
            only(c, "length", melody, "melody-echo");
            only(c, "max_leap", melody, "melody-echo");
            let intervals = match p.get("intervals") {
                None => None,
                Some(v) => match serde_json::from_value::<IntervalSet>(v.clone()) {
                    Ok(set) => Some(set),
                    Err(e) => {
                        c.err(&format!("{pp}.intervals"), format!("must be a list of interval names: {e}"));
                        None
                    }
                },
            };
            let direction = match p.get("direction") {
                None => None,
                Some(v) => match serde_json::from_value::<Directions>(v.clone()) {
                    Ok(d) => Some(d),
                    Err(_) => {
                        c.err(&format!("{pp}.direction"), format!("{v} is not a direction (up, down, both)"));
                        None
                    }
                },
            };
            let phrase = kind_of == Some(DrillKind::Phrase);
            only(
                c,
                "imagine_s",
                !matches!(kind_of, Some(DrillKind::Hiss | DrillKind::Phrase)),
                "drills with a reference (not s-z or phrase)",
            );
            only(c, "max_s", phrase, "the phrase drill");
            only(c, "text", phrase, "the phrase drill");
            let max_s = match p.get("max_s") {
                None | Some(Value::Null) => None,
                Some(v) => match v.as_f64() {
                    Some(x) if (3.0..=30.0).contains(&x) => Some(x as f32),
                    _ => {
                        c.err(&format!("{pp}.max_s"), "must be a number of seconds from 3 to 30");
                        None
                    }
                },
            };
            text = c.opt_text(&format!("{pp}.text"), p.get("text"), 200);
            let imitate = kind_of == Some(DrillKind::Imitate);
            only(c, "reference", imitate, "the imitate drill");
            only(c, "section", imitate, "the imitate drill");
            reference = c.opt_text(&format!("{pp}.reference"), p.get("reference"), 120);
            let song_kind = kind_of == Some(DrillKind::Song);
            for key in ["song", "phrase", "phrases", "verse"] {
                only(c, key, song_kind, "the song drill");
            }
            let id = c.opt_text(&format!("{pp}.song"), p.get("song"), 120);
            let phrase = c.int(&format!("{pp}.phrase"), p.get("phrase"), 1..=500).unwrap_or(1) as u32;
            let phrases = c.int(&format!("{pp}.phrases"), p.get("phrases"), 1..=8).unwrap_or(1) as u32;
            let verse = c.int(&format!("{pp}.verse"), p.get("verse"), 1..=20).unwrap_or(1) as u32;
            if let Some(id) = id {
                song = song_pick(c, &format!("{pp}.song"), id, phrase, phrases, verse);
            }
            let section = match p.get("section") {
                None | Some(Value::Null) => None,
                Some(v) => {
                    let nums: Option<Vec<f64>> =
                        v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect());
                    match nums.as_deref() {
                        Some(&[a, b]) if a >= 0.0 && b > a && b - a <= f64::from(crate::imitate::MAX_S) => {
                            Some([a as f32, b as f32])
                        }
                        _ => {
                            c.err(
                                &format!("{pp}.section"),
                                "must be [from, to] in seconds of the reference, from < to, at most 15 s long",
                            );
                            None
                        }
                    }
                }
            };
            let condition = match p.get("condition") {
                None | Some(Value::Null) => None,
                Some(v) => match v.as_str().and_then(crate::def::Condition::parse) {
                    Some(x) => Some(x),
                    None => {
                        c.err(
                            &format!("{pp}.condition"),
                            "must be one of straw, cork, lying-down, hand-on-belly, candle, none",
                        );
                        None
                    }
                },
            };
            only(
                c,
                "vary",
                !matches!(kind_of, Some(DrillKind::Contrast | DrillKind::Hiss)),
                "sung drills other than contrast and s-z",
            );
            let vary = match p.get("vary") {
                None | Some(Value::Null) => None,
                Some(v) => match serde_json::from_value::<crate::def::Vary>(v.clone()) {
                    Ok(x) => Some(x),
                    Err(e) => {
                        c.err(
                            &format!("{pp}.vary"),
                            format!(
                                "must list 2 to 6 different ways from sad, happy, tender, angry, slow, fast, soft, loud, oo, ah, ee: {e}"
                            ),
                        );
                        None
                    }
                },
            };
            only(
                c,
                "along",
                kind_of.is_some_and(DrillKind::has_unison),
                "scales, melodies, intervals and imitate",
            );
            let along = match p.get("along") {
                None | Some(Value::Null) => None,
                Some(Value::Bool(b)) => Some(*b),
                Some(_) => {
                    c.err(&format!("{pp}.along"), "must be true or false");
                    None
                }
            };
            only(c, "contrast", kind_of == Some(DrillKind::Contrast), "the contrast drill");
            let contrast = match p.get("contrast") {
                None | Some(Value::Null) => None,
                Some(v) => match v.as_str().and_then(crate::def::ContrastPair::parse) {
                    Some(pair) => Some(pair),
                    None => {
                        c.err(
                            &format!("{pp}.contrast"),
                            "must be one of pressed-breathy, mouth, dark-bright, soft-loud",
                        );
                        None
                    }
                },
            };
            only(c, "degrees", kind_of == Some(DrillKind::Drone), "the drone drill");
            only(c, "answers", false, "quiz drills (interval-names, chord-quality, scale-degrees)");
            let degrees = match p.get("degrees") {
                None => None,
                Some(v) => match serde_json::from_value::<Degrees>(v.clone()) {
                    Ok(d) => Some(d),
                    Err(e) => {
                        c.err(
                            &format!("{pp}.degrees"),
                            format!("must be a list of 1 to 8 scale degrees (1–8): {e}"),
                        );
                        None
                    }
                },
            };
            let imagine = match p.get("imagine_s") {
                None | Some(Value::Null) => None,
                Some(v) => match v.as_f64() {
                    Some(x) if (1.0..=5.0).contains(&x) => Some(x as f32),
                    _ => {
                        c.err(&format!("{pp}.imagine_s"), "must be a number of seconds from 1 to 5");
                        None
                    }
                },
            };
            let length = c.int(&format!("{pp}.length"), p.get("length"), 2..=8);
            let max_leap = c.int(&format!("{pp}.max_leap"), p.get("max_leap"), 2..=12);
            if let Some(params) = &mut params {
                if intervals.is_some() {
                    params.intervals = intervals;
                }
                if direction.is_some() {
                    params.direction = direction;
                }
                if let Some(n) = length {
                    params.length = Some(n as u32);
                }
                if let Some(n) = max_leap {
                    params.max_leap = Some(n as u32);
                }
                if imagine.is_some() {
                    params.imagine_s = imagine;
                }
                if degrees.is_some() {
                    params.degrees = degrees;
                }
                if max_s.is_some() {
                    params.max_s = max_s;
                }
                if section.is_some() {
                    params.section = section;
                }
                if contrast.is_some() {
                    params.contrast = contrast;
                }
                if condition.is_some() {
                    params.condition = condition;
                }
                if vary.is_some() {
                    params.vary = vary;
                }
                if let Some(a) = along {
                    params.along = a;
                }
                params.low = low.unwrap_or(params.low);
                params.high = high.unwrap_or(params.high);
                if let Some(t) = tol {
                    params.tolerance_cents = t;
                }
                if let Some(e) = every {
                    params.summary_every = e as u32;
                }
            }
        }
        Some(other) => c.err(&at("params"), format!("must be an object, not {}", kind(other))),
    }
    if let (Some(d), Some(p)) = (def, &params) {
        if p.low > p.high {
            c.err(&at("params"), format!("low ({}) is above high ({})", p.low, p.high));
        } else if d.kind == DrillKind::Siren && p.high.midi() - p.low.midi() < 5 {
            c.err(&at("params"), "a siren needs at least 5 semitones between low and high");
        }
    }
    let cue = match b.get("cue") {
        None | Some(Value::Null) => None,
        Some(Value::Object(q)) => plan_cue(c, &at("cue"), q, def, catalog),
        Some(other) => {
            c.err(&at("cue"), format!("must be an object or null, not {}", kind(other)));
            None
        }
    };
    let note = c.opt_text(&at("note"), b.get("note"), 300);
    let probe = match b.get("probe") {
        None | Some(Value::Null) => None,
        Some(Value::Object(q)) => probe(c, &at("probe"), q),
        Some(other) => {
            c.err(&at("probe"), format!("must be an object or null, not {}", kind(other)));
            None
        }
    };
    let due_items = items(c, &at("items"), b.get("items"), def.is_some_and(|d| d.kind.is_interval()));
    let experiment = block_experiment(c, &at("experiment"), b.get("experiment"));
    if c.errors.len() > before {
        return None;
    }
    if def.is_some_and(|d| d.kind == DrillKind::Song) && song.is_none() && c.errors.len() == before {
        c.err(&at("params.song"), "the song drill needs a song (an id like german/haenschen-klein)");
        return None;
    }
    // An imitate block without a reference imitates the newest one.
    let reference = match def.map(|d| d.kind) {
        Some(DrillKind::Imitate) => Some(reference.unwrap_or_else(|| "latest".into())),
        _ => None,
    };
    Some(Block {
        drill_id: def?.id.clone(),
        params: params?,
        cue,
        note,
        probe,
        listen: None,
        due_items,
        text,
        reference,
        experiment,
        song,
    })
}

/// Checks a song block's song: the id's form, and for a shipped song that the phrases exist.
fn song_pick(
    c: &mut Check,
    path: &str,
    id: String,
    phrase: u32,
    phrases: u32,
    verse: u32,
) -> Option<SongPick> {
    let slug = |s: &str| {
        !s.is_empty() && s.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
    };
    match id.split_once('/') {
        Some((pack, name)) if slug(pack) && slug(name) => {}
        _ => {
            c.err(path, format!("{id:?} is not a song id like german/haenschen-klein"));
            return None;
        }
    }
    if let Some(s) = vc_songs::builtin::find(&id) {
        let total = s.phrases().count() as u32;
        if phrase > total {
            c.err(path, format!("{} has {total} phrases, so phrase {phrase} does not exist", s.title));
            return None;
        }
    }
    Some(SongPick { id, phrase, phrases, verse })
}

/// The block's `experiment` key: an experiment id, or (after the app applied the day's
/// condition) `{"id", "condition"}`.
fn block_experiment(c: &mut Check, path: &str, v: Option<&Value>) -> Option<BlockExperiment> {
    let slug = |s: &str| {
        !s.is_empty()
            && s.len() <= 60
            && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let id = |c: &mut Check, s: Option<&str>| match s {
        Some(s) if slug(s) => Some(s.to_string()),
        _ => {
            c.err(path, "must be an experiment id (lower-case letters, digits and dashes)");
            None
        }
    };
    match v {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => id(c, Some(s)).map(|id| BlockExperiment { id, condition: None }),
        Some(Value::Object(o)) => {
            let found = id(c, o.get("id").and_then(Value::as_str))?;
            let condition = o.get("condition").and_then(Value::as_str).map(str::to_string);
            Some(BlockExperiment { id: found, condition })
        }
        Some(other) => {
            c.err(path, format!("must be an experiment id, not {}", kind(other)));
            None
        }
    }
}

/// A listening block: the ear check or a quiz. Only `reps` (quizzes), the range and the answer set
/// apply; cues, feedback levels and probes are for sung drills.
fn listen_block(
    c: &mut Check,
    path: &str,
    id: &str,
    b: &Map<String, Value>,
    drills: &[DrillDef],
) -> Option<Block> {
    let before = c.errors.len();
    let at = |k: &str| format!("{path}.{k}");
    c.keys(path, b, &BLOCK_KEYS);
    for k in ["cue", "feedback_level", "probe", "experiment"] {
        if b.get(k).is_some_and(|v| !v.is_null()) {
            c.err(&at(k), "not used by listening drills (nothing is sung)");
        }
    }
    let family = Family::from_id(id);
    let mut params = drills.iter().find(|d| d.id == "pitch-match").map(|d| d.defaults)?;
    params.reps = QUIZ_TRIALS;
    match (family, c.int(&at("reps"), b.get("reps"), 1..=MAX_REPS)) {
        (Some(_), Some(n)) => params.reps = n as u32,
        (None, Some(_)) => {
            c.err(&at("reps"), "the ear check ends by itself (eight reversals, at most 60 pairs)")
        }
        (_, None) => {}
    }
    let mut answers = None;
    match b.get("params") {
        None | Some(Value::Null) => {}
        Some(Value::Object(p)) => {
            let pp = at("params");
            c.keys(&pp, p, &PARAM_KEYS);
            for k in p.keys().filter(|k| PARAM_KEYS.contains(&k.as_str())) {
                if !["low", "high", "answers"].contains(&k.as_str()) {
                    c.err(&format!("{pp}.{k}"), "not used by listening drills (low, high and answers are)");
                }
            }
            if let Some(n) = c.note(&format!("{pp}.low"), p.get("low")) {
                params.low = n;
            }
            if let Some(n) = c.note(&format!("{pp}.high"), p.get("high")) {
                params.high = n;
            }
            match (p.get("answers"), family) {
                (None, _) => {}
                (Some(_), None) => c.err(&format!("{pp}.answers"), "only for quiz drills"),
                (Some(v), Some(f)) => answers = quiz_answers(c, &format!("{pp}.answers"), v, f),
            }
        }
        Some(other) => c.err(&at("params"), format!("must be an object, not {}", kind(other))),
    }
    if params.low > params.high {
        c.err(&at("params"), format!("low ({}) is above high ({})", params.low, params.high));
    }
    let note = c.opt_text(&at("note"), b.get("note"), 300);
    let due_items = items(c, &at("items"), b.get("items"), family.is_some());
    if c.errors.len() > before {
        return None;
    }
    let listen = match family {
        Some(family) => Listen::Quiz { family, answers },
        None => Listen::Discrimination,
    };
    Some(Block {
        drill_id: id.into(),
        params,
        cue: None,
        note,
        probe: None,
        listen: Some(listen),
        due_items,
        text: None,
        reference: None,
        experiment: None,
        song: None,
    })
}

/// The block's `items` key: `"due"` (only where `allowed`), or absent / null.
fn items(c: &mut Check, path: &str, v: Option<&Value>, allowed: bool) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(v) if v.as_str() == Some("due") => {
            if !allowed {
                c.err(path, "only for interval drills (interval-echo, interval-sing) and quizzes");
            }
            allowed
        }
        Some(v) => {
            c.err(path, format!("{v} is not an items choice (only \"due\")"));
            false
        }
    }
}

/// A quiz's fixed answer set: 2 or more different answers of the family, by short form.
fn quiz_answers(c: &mut Check, path: &str, v: &Value, family: Family) -> Option<Vec<Answer>> {
    let known = family.ladder().iter().map(|a| a.key()).collect::<Vec<_>>().join(", ");
    let Some(list) = v.as_array() else {
        c.err(path, format!("must be a list of answers ({known})"));
        return None;
    };
    let mut out: Vec<Answer> = Vec::new();
    for (i, x) in list.iter().enumerate() {
        match x.as_str().and_then(|k| family.answer(k)) {
            Some(a) if out.contains(&a) => {
                c.err(&format!("{path}[{i}]"), format!("{} is listed twice", a.key()))
            }
            Some(a) => out.push(a),
            None => {
                c.err(&format!("{path}[{i}]"), format!("{x} is not an answer of {} ({known})", family.id()))
            }
        }
    }
    if list.len() < 2 {
        c.err(path, "needs at least 2 answers to choose from");
        return None;
    }
    (out.len() == list.len()).then_some(out)
}

fn probe(c: &mut Check, path: &str, q: &Map<String, Value>) -> Option<Probe> {
    c.keys(path, q, &PROBE_KEYS);
    let problem = match q.get("problem") {
        Some(Value::String(p)) if PROBE_PROBLEMS.contains(&p.as_str()) => Some(p.clone()),
        Some(Value::String(p)) => {
            c.err(
                &format!("{path}.problem"),
                format!("unknown problem {p:?} (known: {})", PROBE_PROBLEMS.join(", ")),
            );
            None
        }
        _ => {
            c.err(&format!("{path}.problem"), "required: a problem id from `vcoach problems`");
            None
        }
    };
    let arm = match q.get("arm").and_then(Value::as_str) {
        Some("plain") => Some(ProbeArm::Plain),
        Some("helped") => Some(ProbeArm::Helped),
        _ => {
            c.err(&format!("{path}.arm"), "required: \"plain\" or \"helped\"");
            None
        }
    };
    Some(Probe { problem: problem?, arm: arm? })
}

fn plan_cue(
    c: &mut Check,
    path: &str,
    q: &Map<String, Value>,
    def: Option<&DrillDef>,
    catalog: &Catalog,
) -> Option<PlanCue> {
    c.keys(path, q, &CUE_KEYS);
    let names = PLAN_CUE_TYPES.map(|t| t.as_str()).join(", ");
    let kind = match q.get("type") {
        None => {
            c.err(&format!("{path}.type"), format!("required (one of: {names})"));
            None
        }
        Some(v) if v.as_str() == Some("result") => {
            c.err(
                &format!("{path}.type"),
                "\"result\" tips are the app's own: leave the cue out to use them",
            );
            None
        }
        Some(v) => {
            let t = PLAN_CUE_TYPES.into_iter().find(|t| v.as_str() == Some(t.as_str()));
            if t.is_none() {
                c.err(&format!("{path}.type"), format!("{v} is not a cue type (one of: {names})"));
            }
            t
        }
    };
    let id = c.opt_text(&format!("{path}.id"), q.get("id"), 100);
    let text = c.opt_text(&format!("{path}.text"), q.get("text"), 300);
    let (kind, def) = (kind?, def?);
    if kind == CueType::SelfModel && def.kind != DrillKind::PitchMatch {
        c.err(&format!("{path}.type"), "self-model cues are for pitch-match blocks only");
        return None;
    }
    if let Some(id) = &id {
        let Some(found) = catalog.get(id) else {
            c.err(&format!("{path}.id"), format!("no catalog cue {id:?} (see references/cues.md)"));
            return None;
        };
        if !found.drills.contains(&def.id) || found.kind != kind {
            c.err(
                &format!("{path}.id"),
                format!("cue {id:?} is a {} cue for {}", found.kind.as_str(), found.drills.join(", ")),
            );
            return None;
        }
        return Some(PlanCue {
            kind,
            id: Some(id.clone()),
            text: text.unwrap_or_else(|| found.text.clone()),
        });
    }
    match (kind, text) {
        (_, Some(text)) => Some(PlanCue { kind, id: None, text }),
        (CueType::SelfModel, None) => {
            Some(PlanCue { kind, id: None, text: "Match your own model take.".into() })
        }
        (_, None) => {
            c.err(&format!("{path}.text"), "required unless the cue names a catalog id");
            None
        }
    }
}

impl Block {
    /// How many items a due-items block asks for.
    pub fn due_count(&self) -> usize {
        if self.listen.is_some() { DUE_ANSWERS } else { DUE_INTERVALS }
    }

    /// Puts `items` (from `vc_log::ear::pick`, due first) in place of the block's own intervals or
    /// answers. Returns whether they were used: a family with no history keeps the plan's own.
    pub fn use_items(&mut self, items: &[String]) -> bool {
        match &mut self.listen {
            Some(Listen::Quiz { family, answers }) => {
                let picked: Vec<Answer> = items.iter().filter_map(|k| family.answer(k)).collect();
                if picked.len() < 2 {
                    return false;
                }
                *answers = Some(picked);
                true
            }
            Some(Listen::Discrimination) => false,
            None => {
                let picked: Vec<(Interval, bool)> =
                    items.iter().filter_map(|i| Interval::from_item(i)).collect();
                if picked.is_empty() {
                    return false;
                }
                let set: Vec<Interval> = picked.iter().map(|p| p.0).collect();
                self.params.intervals = Some(IntervalSet::of(&set));
                self.params.direction =
                    Some(match (picked.iter().all(|p| p.1), picked.iter().any(|p| p.1)) {
                        (true, _) => Directions::Up,
                        (false, false) => Directions::Down,
                        (false, true) => Directions::Both,
                    });
                true
            }
        }
    }

    /// One line for lists: drill, takes, range, feedback, cue.
    pub fn describe(&self) -> String {
        let p = &self.params;
        let range = if p.low == p.high { p.low.to_string() } else { format!("{}–{}", p.low, p.high) };
        match &self.listen {
            Some(Listen::Discrimination) => {
                return format!("Ear check: until it settles (about 3 minutes), {range}, nothing to sing");
            }
            Some(Listen::Quiz { family, answers }) => {
                let set = match answers {
                    _ if self.due_items => "due answers first".into(),
                    Some(a) => format!("answers {}", a.iter().map(|a| a.key()).collect::<Vec<_>>().join(" ")),
                    None => "answer set grows with you".into(),
                };
                return format!("{}: {} questions, {range}, {set}, nothing to sing", family.name(), p.reps);
            }
            None => {}
        }
        let name = drill_name(&self.drill_id);
        let takes = if p.reps == 1 { "1 take".to_string() } else { format!("{} takes", p.reps) };
        // One note (a sustain or swell) reads as the note, not as a range.
        let notes = if p.low == p.high { p.low.to_string() } else { format!("{}–{}", p.low, p.high) };
        let mut s = format!("{name}: {takes}, {notes}, feedback {}", p.feedback.as_str());
        if let Some(t) = p.tolerance_cents {
            s.push_str(&format!(", ±{t:.0} cents"));
        }
        if let Some(i) = p.imagine_s {
            s.push_str(&format!(", imagine {i:.0} s first"));
        }
        if let Some(d) = def::find(&self.drill_id) {
            if d.kind.is_interval() {
                s.push_str(&format!(", {} {}", p.interval_set().names().join(" "), p.directions().as_str()));
            }
            if d.kind == DrillKind::MelodyEcho {
                s.push_str(&format!(
                    ", {} notes, leaps up to {} semitones",
                    p.melody_length(),
                    p.melody_max_leap()
                ));
            }
            if d.kind == DrillKind::Drone {
                let degrees: Vec<String> = p.drone_degrees().iter().map(i32::to_string).collect();
                s.push_str(&format!(
                    ", degrees {} over a drone (headphones or the echo canceller)",
                    degrees.join("-")
                ));
            }
            if d.kind == DrillKind::Imitate {
                s = format!("{name}: {takes}, feedback {}", p.feedback.as_str());
                s.push_str(&format!(", reference {}", self.reference.as_deref().unwrap_or("latest")));
                if let Some([a, b]) = p.section {
                    s.push_str(&format!(" ({a:.1}–{b:.1} s)"));
                }
            }
            if d.kind == DrillKind::Contrast {
                let pair = p.contrast.unwrap_or_default();
                s.push_str(&format!(", ways {}", pair.ways().join(" / ")));
            }
            if let (DrillKind::Song, Some(song)) = (d.kind, &self.song) {
                let title = vc_songs::builtin::find(&song.id).map_or(song.id.clone(), |s| s.title);
                let which = if song.phrases > 1 {
                    format!("phrases {}–{}", song.phrase, song.phrase + song.phrases - 1)
                } else {
                    format!("phrase {}", song.phrase)
                };
                s = format!("{name}: {takes}, feedback {}, {title} {which}", p.feedback.as_str());
                if song.verse > 1 {
                    s.push_str(&format!(" (verse {})", song.verse));
                }
            }
            if d.kind == DrillKind::Phrase {
                s = format!(
                    "{name}: {takes}, up to {:.0} s each, feedback {}",
                    p.max_s.unwrap_or(d.timing.sing_s),
                    p.feedback.as_str()
                );
                if let Some(t) = &self.text {
                    s.push_str(&format!(", sing \"{t}\""));
                }
            }
        }
        if let Some(v) = self.params.vary {
            let names: Vec<&str> = v.ways().iter().map(|w| w.as_str()).collect();
            s.push_str(&format!(", shake-up: {}", names.join(" / ")));
        }
        if self.params.along {
            s.push_str(", sung along with the reference");
        }
        if let Some(c) = self.params.condition.filter(|c| *c != def::Condition::None) {
            s.push_str(&format!(", {}", c.label().to_lowercase()));
        }
        if self.due_items {
            s.push_str(", due items first");
        }
        if let Some(x) = &self.experiment {
            match &x.condition {
                Some(c) => s.push_str(&format!(", experiment {} ({c} today)", x.id)),
                None => s.push_str(&format!(", experiment {}", x.id)),
            }
        }
        if let Some(p) = &self.probe {
            s.push_str(&format!("; probe {} ({})", p.problem, p.arm.as_str()));
        }
        if let Some(c) = &self.cue {
            s.push_str(&format!("; cue ({}): {}", c.kind.as_str(), c.text));
        }
        s
    }
}

impl Plan {
    /// Rough length, minutes: each take's listen, gap and longest sing time, plus
    /// [`TAKE_OVERHEAD_S`] to read and rate the result.
    pub fn minutes(&self) -> f64 {
        self.blocks
            .iter()
            .filter_map(|b| {
                match &b.listen {
                    Some(Listen::Discrimination) => return Some(f64::from(EAR_CHECK_S)),
                    Some(Listen::Quiz { family, .. }) => {
                        return Some(f64::from(family.trial_s()) * f64::from(b.params.reps));
                    }
                    None => {}
                }
                let d = def::find(&b.drill_id)?;
                let t = d.take_timing(&b.params);
                // Battery turns end when the sound stops; their long windows are a ceiling.
                let sing = if d.kind.is_battery() { t.sing_s.min(TYPICAL_HOLD_S) } else { t.sing_s };
                Some(f64::from(t.listen_s + t.gap_s + sing + TAKE_OVERHEAD_S) * f64::from(b.params.reps))
            })
            .sum::<f64>()
            / 60.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_block(block: &str) -> Result<Plan, Vec<PlanError>> {
        parse(&format!(
            r#"{{"schema_version": 1, "plan_id": "plan-x", "written_by": "t", "written_at": "2026-12-01T10:00:00Z",
                "focus": "f", "rationale": "r", "blocks": [{block}], "safety_note": null}}"#
        ))
    }

    #[test]
    fn interval_and_melody_params_are_checked_per_drill() {
        let p = one_block(
            r#"{"drill_id": "interval-echo", "params": {"intervals": ["P5", "M3"], "direction": "both"}}"#,
        )
        .unwrap();
        let b = &p.blocks[0];
        assert_eq!(b.params.interval_set().names(), ["M3", "P5"]);
        assert_eq!(b.params.directions(), Directions::Both);
        assert!(b.describe().contains("M3 P5 both"), "{}", b.describe());
        let p = one_block(r#"{"drill_id": "melody-echo", "params": {"length": 6, "max_leap": 5}}"#).unwrap();
        assert_eq!((p.blocks[0].params.melody_length(), p.blocks[0].params.melody_max_leap()), (6, 5));
        assert!(
            p.blocks[0].describe().contains("6 notes, leaps up to 5 semitones"),
            "{}",
            p.blocks[0].describe()
        );
        let errs = |b: &str| one_block(b).unwrap_err().iter().map(|e| e.to_string()).collect::<Vec<_>>();
        assert_eq!(
            errs(r#"{"drill_id": "pitch-match", "params": {"intervals": ["P5"]}}"#),
            ["blocks[0].params.intervals: only for interval drills (interval-echo, interval-sing)"]
        );
        assert_eq!(
            errs(r#"{"drill_id": "interval-sing", "params": {"length": 5}}"#),
            ["blocks[0].params.length: only for melody-echo"]
        );
        assert!(errs(r#"{"drill_id": "interval-echo", "params": {"intervals": ["P9"]}}"#)[0].contains("P9"));
        assert!(
            errs(r#"{"drill_id": "interval-echo", "params": {"direction": "sideways"}}"#)[0]
                .contains("direction")
        );
        assert!(errs(r#"{"drill_id": "melody-echo", "params": {"length": 9}}"#)[0].contains("2 to 8"));
        let p = one_block(
            r#"{"drill_id": "five-note-scale", "reps": 6, "params": {"vary": ["sad", "happy", "oo"]}}"#,
        )
        .unwrap();
        assert_eq!(p.blocks[0].params.vary.unwrap().ways().len(), 3);
        assert!(p.blocks[0].describe().contains("shake-up: sad / happy / oo"), "{}", p.blocks[0].describe());
        assert!(errs(r#"{"drill_id": "sustain", "params": {"vary": ["sad"]}}"#)[0].contains("2 to 6"));
        assert!(errs(r#"{"drill_id": "sustain", "params": {"vary": ["sad", "sad"]}}"#)[0].contains("twice"));
        assert!(errs(r#"{"drill_id": "s-z", "params": {"vary": ["sad", "oo"]}}"#)[0].contains("only for"));
        let p =
            one_block(r#"{"drill_id": "five-note-scale", "reps": 4, "params": {"along": true}}"#).unwrap();
        assert!(p.blocks[0].params.along);
        assert!(
            p.blocks[0].describe().contains("sung along with the reference"),
            "{}",
            p.blocks[0].describe()
        );
        assert!(errs(r#"{"drill_id": "sustain", "params": {"along": true}}"#)[0].contains("only for scales"));
        assert!(errs(r#"{"drill_id": "imitate", "params": {"along": "yes"}}"#)[0].contains("true or false"));
        let p = one_block(r#"{"drill_id": "phrase", "experiment": "belly-dynamics"}"#).unwrap();
        assert!(
            p.blocks[0].describe().ends_with(", experiment belly-dynamics"),
            "{}",
            p.blocks[0].describe()
        );
        assert!(errs(r#"{"drill_id": "phrase", "experiment": "Belly!"}"#)[0].contains("experiment id"));
        let p = one_block(r#"{"drill_id": "sustain", "reps": 4, "params": {"condition": "straw"}}"#).unwrap();
        assert_eq!(p.blocks[0].params.condition, Some(def::Condition::Straw));
        assert!(p.blocks[0].describe().ends_with(", with a straw"), "{}", p.blocks[0].describe());
        assert!(
            errs(r#"{"drill_id": "sustain", "params": {"condition": "kazoo"}}"#)[0].contains("lying-down")
        );
        let p = one_block(r#"{"drill_id": "melody-echo", "reps": 4, "params": {"imagine_s": 2}}"#).unwrap();
        assert_eq!(p.blocks[0].params.imagine_s, Some(2.0));
        assert!(p.blocks[0].describe().contains("imagine 2 s first"));
        let plain = one_block(r#"{"drill_id": "melody-echo", "reps": 4}"#).unwrap();
        assert!((p.minutes() - plain.minutes() - 8.0 / 60.0).abs() < 1e-9);
        assert!(errs(r#"{"drill_id": "s-z", "params": {"imagine_s": 2}}"#)[0].contains("not s-z"));
        assert!(errs(r#"{"drill_id": "siren", "params": {"imagine_s": 9}}"#)[0].contains("1 to 5"));
        let p = one_block(r#"{"drill_id": "drone", "params": {"degrees": [1, 2, 3, 2, 1]}}"#).unwrap();
        assert_eq!(p.blocks[0].params.drone_degrees(), [1, 2, 3, 2, 1]);
        assert!(
            p.blocks[0]
                .describe()
                .contains("degrees 1-2-3-2-1 over a drone (headphones or the echo canceller)")
        );
        assert!(
            errs(r#"{"drill_id": "melody-echo", "params": {"degrees": [1]}}"#)[0]
                .contains("only for the drone")
        );
        assert!(errs(r#"{"drill_id": "drone", "params": {"degrees": [9]}}"#)[0].contains("degrees"));
        // A longer melody makes the estimate longer.
        let short = one_block(r#"{"drill_id": "melody-echo", "reps": 4, "params": {"length": 3}}"#).unwrap();
        let long = one_block(r#"{"drill_id": "melody-echo", "reps": 4, "params": {"length": 8}}"#).unwrap();
        assert!(long.minutes() > short.minutes());
    }

    pub(crate) const EXAMPLE: &str = r#"{
      "schema_version": 1,
      "plan_id": "plan-2026-12-03",
      "written_by": "coach-skill",
      "written_at": "2026-12-02T21:00:00+01:00",
      "focus": "Open the mouth more on rising notes",
      "rationale": "Mouth opening stays flat above A3 while pitch rises (last 3 sessions).",
      "blocks": [
        {"drill_id": "siren", "reps": 3, "params": {"low": "A2", "high": "E4"},
         "cue": {"type": "imagery", "text": "Let the jaw fall like a yawn as you go up"},
         "feedback_level": "live"},
        {"drill_id": "pitch-match", "reps": 10, "params": {"low": "C3", "high": "G4", "tolerance_cents": 30},
         "cue": {"type": "external", "id": "pitch-external-far-wall"},
         "feedback_level": "after-take"},
        {"drill_id": "five-note-scale"}
      ],
      "safety_note": null
    }"#;

    #[test]
    fn the_example_plan_is_resolved_against_the_drills() {
        let p = parse(EXAMPLE).unwrap();
        assert_eq!(p.blocks.len(), 3);
        let s = &p.blocks[0];
        assert_eq!(
            (s.params.reps, s.params.low.to_string(), s.params.high.to_string()),
            (3, "A2".into(), "E4".into())
        );
        let m = &p.blocks[1];
        assert_eq!((m.params.feedback, m.params.tolerance_cents), (Feedback::AfterTake, Some(30.0)));
        let cue = m.cue.as_ref().unwrap();
        assert!(cue.text.contains("far wall"), "the catalog text fills in: {cue:?}");
        // No overrides: the drill's defaults.
        assert_eq!(p.blocks[2].params, def::find("five-note-scale").unwrap().defaults);
        assert!(p.minutes() > 4.5 && p.minutes() < 5.5, "{}", p.minutes());
    }

    fn errors(text: &str) -> Vec<String> {
        parse(text).unwrap_err().iter().map(ToString::to_string).collect()
    }

    #[test]
    fn probe_blocks_name_a_problem_and_an_arm() {
        let probe = |p: &str| {
            EXAMPLE.replace(
                "{\"drill_id\": \"five-note-scale\"}",
                &format!("{{\"drill_id\": \"siren\", \"probe\": {p}}}"),
            )
        };
        let ok = parse(&probe(r#"{"problem": "face-tension", "arm": "helped"}"#)).unwrap();
        assert_eq!(ok.blocks[2].probe, Some(Probe { problem: "face-tension".into(), arm: ProbeArm::Helped }));
        let bad = errors(&probe(r#"{"problem": "nerves", "arm": "both", "why": 1}"#));
        for want in [
            "blocks[2].probe.why: unknown key",
            "blocks[2].probe.problem: unknown problem \"nerves\"",
            "blocks[2].probe.arm: required: \"plain\" or \"helped\"",
        ] {
            assert!(bad.iter().any(|e| e.starts_with(want)), "missing {want:?} in {bad:#?}");
        }
    }

    #[test]
    fn every_problem_is_reported_with_its_place() {
        let bad = EXAMPLE
            .replace("\"siren\", \"reps\": 3", "\"yodel\", \"reps\": 0")
            .replace("\"high\": \"G4\"", "\"high\": \"H4\"")
            .replace("\"after-take\"", "\"blind\"")
            .replace("\"id\": \"pitch-external-far-wall\"", "\"id\": \"siren-imagery-slide\"")
            .replace("\"safety_note\": null", "\"safety_note\": null, \"mood\": \"good\"");
        let e = errors(&bad);
        for want in [
            "mood: unknown key",
            "blocks[0].drill_id: unknown drill \"yodel\"",
            "blocks[0].reps: must be a whole number from 1 to 50",
            "blocks[1].params.high: \"H4\" is not a note name",
            "blocks[1].feedback_level: \"blind\" is not a feedback level",
        ] {
            assert!(e.iter().any(|x| x.starts_with(want)), "missing {want:?} in {e:#?}");
        }
        // The cue check needs a valid block; fix the others and it shows.
        let e = errors(
            &EXAMPLE.replace("\"id\": \"pitch-external-far-wall\"", "\"id\": \"siren-imagery-slide\""),
        );
        assert!(
            e[0].starts_with("blocks[1].cue.id: cue \"siren-imagery-slide\" is a imagery cue for siren"),
            "{e:?}"
        );
    }

    #[test]
    fn ranges_cues_and_versions_are_checked() {
        let e = errors(
            &EXAMPLE.replace("\"low\": \"A2\", \"high\": \"E4\"", "\"low\": \"A3\", \"high\": \"C4\""),
        );
        assert_eq!(e, ["blocks[0].params: a siren needs at least 5 semitones between low and high"]);
        let e = errors(&EXAMPLE.replace("\"high\": \"G4\"", "\"high\": \"G1\""));
        assert_eq!(e, ["blocks[1].params.high: G1 is outside the notes the app offers (C2 to C6)"]);
        let e = errors(&EXAMPLE.replace("\"type\": \"imagery\"", "\"type\": \"result\""));
        assert!(e[0].contains("app's own"), "{e:?}");
        let e = errors(&EXAMPLE.replace("\"type\": \"imagery\"", "\"type\": \"self-model\""));
        assert_eq!(e, ["blocks[0].cue.type: self-model cues are for pitch-match blocks only"]);
        let e = errors(&EXAMPLE.replace("\"schema_version\": 1", "\"schema_version\": 2"));
        assert!(e[0].starts_with("schema_version: 2 is not supported"), "{e:?}");
        let e = errors(&EXAMPLE.replace("plan-2026-12-03", "../evil"));
        assert!(e[0].starts_with("plan_id: use only letters"), "{e:?}");
        assert!(errors("[1, 2")[0].starts_with("not valid JSON (line 1"));
        assert_eq!(errors("{}").len(), 6, "{:?}", errors("{}"));
    }

    #[test]
    fn listening_blocks_mix_with_sung_ones() {
        let p = parse(
            r#"{"schema_version": 1, "plan_id": "plan-ear", "written_by": "t", "written_at": "2026-12-01T10:00:00Z",
                "focus": "Hear the thirds", "blocks": [
                {"drill_id": "pitch-discrimination", "note": "How fine is your hearing today?"},
                {"drill_id": "interval-names", "reps": 20, "params": {"answers": ["m3", "M3"], "low": "C3", "high": "C4"}},
                {"drill_id": "chord-quality"},
                {"drill_id": "interval-echo", "reps": 4, "params": {"intervals": ["m3", "M3"]}}
            ]}"#,
        )
        .unwrap();
        assert_eq!(p.blocks[0].listen, Some(Listen::Discrimination));
        let thirds = vec![Answer::Interval(Interval::MinorThird), Answer::Interval(Interval::MajorThird)];
        assert_eq!(
            p.blocks[1].listen,
            Some(Listen::Quiz { family: Family::IntervalNames, answers: Some(thirds) })
        );
        assert_eq!((p.blocks[1].params.reps, p.blocks[1].params.low.to_string().as_str()), (20, "C3"));
        assert_eq!(p.blocks[2].params.reps, QUIZ_TRIALS);
        assert_eq!(p.blocks[3].listen, None);
        assert!(p.blocks[1].describe().starts_with("Name the interval: 20 questions, C3–C4, answers m3 M3"));
        assert!(p.blocks[2].describe().contains("answer set grows"));
        // Ear check about 3 min, 20 + 30 questions at about 4.6 and 4.4 s, plus four sung takes.
        let m = p.minutes();
        assert!((7.0..10.0).contains(&m), "{m}");
        assert_eq!(drill_name("scale-degrees"), "Scale degrees");
    }

    #[test]
    fn listening_blocks_refuse_what_only_singing_uses() {
        let errors =
            |b: &str| one_block(b).unwrap_err().into_iter().map(|e| e.to_string()).collect::<Vec<_>>();
        assert_eq!(
            errors(r#"{"drill_id": "pitch-discrimination", "reps": 10}"#),
            ["blocks[0].reps: the ear check ends by itself (eight reversals, at most 60 pairs)"]
        );
        let e = errors(
            r#"{"drill_id": "chord-quality", "feedback_level": "live", "params": {"tolerance_cents": 20}}"#,
        );
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(e[0].contains("feedback_level: not used by listening drills"), "{e:?}");
        assert!(e[1].contains("tolerance_cents: not used by listening drills"), "{e:?}");
        let e = errors(r#"{"drill_id": "chord-quality", "params": {"answers": ["major", "P5", "major"]}}"#);
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(
            e[0].starts_with("blocks[0].params.answers[1]: \"P5\" is not an answer of chord-quality"),
            "{e:?}"
        );
        assert!(e[1].contains("major is listed twice"), "{e:?}");
        assert!(
            errors(r#"{"drill_id": "scale-degrees", "params": {"answers": ["5"]}}"#)[0]
                .contains("at least 2")
        );
        assert!(
            errors(r#"{"drill_id": "pitch-discrimination", "params": {"answers": ["m3", "M3"]}}"#)[0]
                .contains("only for quiz drills")
        );
        assert!(
            errors(r#"{"drill_id": "pitch-match", "params": {"answers": ["m3", "M3"]}}"#)[0]
                .contains("only for quiz drills")
        );
    }

    #[test]
    fn due_items_replace_the_blocks_own_targets() {
        let mut p = parse(
            r#"{"schema_version": 1, "plan_id": "plan-due", "written_by": "t", "written_at": "2026-12-01T10:00:00Z",
                "focus": "Review", "blocks": [
                {"drill_id": "interval-echo", "reps": 6, "items": "due"},
                {"drill_id": "interval-names", "reps": 20, "items": "due"},
                {"drill_id": "interval-sing", "items": null}
            ]}"#,
        )
        .unwrap();
        assert!(p.blocks[0].due_items && p.blocks[1].due_items && !p.blocks[2].due_items);
        assert!(p.blocks[0].describe().ends_with("due items first"), "{}", p.blocks[0].describe());
        assert!(p.blocks[1].describe().contains("due answers first"));
        assert_eq!((p.blocks[0].due_count(), p.blocks[1].due_count()), (DUE_INTERVALS, DUE_ANSWERS));
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let b = &mut p.blocks[0];
        assert!(b.use_items(&s(&["P4 up", "m3 down"])));
        assert_eq!(b.params.interval_set().names(), ["m3", "P4"]);
        assert_eq!(b.params.directions(), Directions::Both);
        assert!(b.use_items(&s(&["M2 down"])));
        assert_eq!((b.params.interval_set().names(), b.params.directions()), (vec!["M2"], Directions::Down));
        assert!(!b.use_items(&[]), "no history: keep the plan's own");
        let q = &mut p.blocks[1];
        assert!(!q.use_items(&s(&["m3"])), "one answer is no choice");
        assert!(q.use_items(&s(&["m3", "M3", "P5"])));
        let thirds =
            [Interval::MinorThird, Interval::MajorThird, Interval::PerfectFifth].map(Answer::Interval);
        assert_eq!(
            q.listen,
            Some(Listen::Quiz { family: Family::IntervalNames, answers: Some(thirds.to_vec()) })
        );
        let errors =
            |b: &str| one_block(b).unwrap_err().into_iter().map(|e| e.to_string()).collect::<Vec<_>>();
        assert_eq!(
            errors(r#"{"drill_id": "melody-echo", "items": "due"}"#),
            ["blocks[0].items: only for interval drills (interval-echo, interval-sing) and quizzes"]
        );
        assert_eq!(
            errors(r#"{"drill_id": "chord-quality", "items": "all"}"#),
            ["blocks[0].items: \"all\" is not an items choice (only \"due\")"]
        );
        assert!(
            errors(r#"{"drill_id": "pitch-discrimination", "items": "due"}"#)[0]
                .contains("only for interval drills")
        );
    }
}
