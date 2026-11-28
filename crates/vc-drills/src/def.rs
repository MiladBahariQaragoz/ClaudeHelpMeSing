//! Drill definitions, read from `data/drills/*.toml`. The built-in catalog is compiled into the
//! binary so the app works from any directory.

use serde::Deserialize;
use std::fmt;
use vc_core::Note;

/// Built-in drill files: (file name, contents).
const BUILTIN: &[(&str, &str)] =
    &[("pitch-match.toml", include_str!("../../../data/drills/pitch-match.toml"))];

/// Call-and-response timing, seconds.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timing {
    /// Reference tone length.
    pub listen_s: f32,
    /// Silence after the tone before the singer's turn.
    pub gap_s: f32,
    /// Longest singing window.
    pub sing_s: f32,
}

/// How much the singer sees while singing (research section 6: feedback fades as skill grows).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Feedback {
    /// Pitch line visible while singing ("seen").
    Live,
    /// Pitch line hidden until the result ("blind").
    AfterTake,
}

/// Parameters a plan block may set; the drill file holds the defaults.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Params {
    #[serde(deserialize_with = "note")]
    pub low: Note,
    #[serde(deserialize_with = "note")]
    pub high: Note,
    pub reps: u32,
    pub feedback: Feedback,
    /// Fixed tolerance; `None` uses the staged ladder.
    #[serde(default)]
    pub tolerance_cents: Option<f32>,
}

fn note<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Note, D::Error> {
    let s = String::deserialize(d)?;
    s.parse().map_err(|_| serde::de::Error::custom(format!("{s:?} is not a note name like \"A3\"")))
}

/// One drill as defined in its data file.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrillDef {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub timing: Timing,
    pub defaults: Params,
}

/// A drill file that could not be used.
#[derive(Clone, Debug, PartialEq)]
pub struct DefError {
    pub file: String,
    pub message: String,
}

impl fmt::Display for DefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "drill file {}: {}", self.file, self.message)
    }
}

impl std::error::Error for DefError {}

impl DrillDef {
    /// Parses and checks one drill file.
    pub fn parse(file: &str, text: &str) -> Result<Self, DefError> {
        let err = |message: String| DefError { file: file.to_string(), message };
        let def: DrillDef = toml::from_str(text).map_err(|e| err(e.to_string()))?;
        let t = def.timing;
        if !(t.listen_s > 0.0 && t.gap_s >= 0.0 && t.sing_s >= 1.0) {
            return Err(err("timing needs listen_s > 0, gap_s >= 0 and sing_s >= 1".into()));
        }
        let p = def.defaults;
        if p.low > p.high || p.reps == 0 {
            return Err(err("defaults need low <= high and reps >= 1".into()));
        }
        if p.tolerance_cents.is_some_and(|c| !(5.0..=100.0).contains(&c)) {
            return Err(err("tolerance_cents must be between 5 and 100".into()));
        }
        Ok(def)
    }
}

/// The built-in drill catalog.
pub fn builtin() -> Vec<DrillDef> {
    BUILTIN
        .iter()
        .map(|(file, text)| DrillDef::parse(file, text).expect("built-in drill files are valid"))
        .collect()
}

/// A built-in drill by id.
pub fn find(id: &str) -> Option<DrillDef> {
    builtin().into_iter().find(|d| d.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_catalog_parses() {
        let all = builtin();
        assert!(!all.is_empty());
        let pm = find("pitch-match").unwrap();
        assert_eq!(pm.defaults.feedback, Feedback::Live);
        assert_eq!(pm.defaults.tolerance_cents, None);
        assert!(pm.defaults.low < pm.defaults.high);
    }

    #[test]
    fn bad_files_are_refused_with_a_clear_message() {
        let good = BUILTIN[0].1;
        let typo = good.replace("sing_s", "sing_secs");
        assert!(DrillDef::parse("x.toml", &typo).unwrap_err().message.contains("sing_secs"));
        let bad_note = good.replace("low = \"A2\"", "low = \"H2\"");
        assert!(DrillDef::parse("x.toml", &bad_note).unwrap_err().message.contains("H2"));
        let reversed = good.replace("low = \"A2\"", "low = \"C5\"");
        assert!(DrillDef::parse("x.toml", &reversed).is_err());
    }
}
