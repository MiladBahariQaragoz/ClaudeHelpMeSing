//! The cue catalog (P1-23, research 14.15–14.16): cue variants per drill, tagged by type, read from
//! `data/cues/*.toml` (compiled in). The app picks one cue per take; the take log records which.

use crate::call_response::{Detail, Outcome, TakeResult};
use serde::Deserialize;
use std::collections::HashMap;
use std::fmt;

const BUILTIN: &[(&str, &str)] = &[
    ("pitch.toml", include_str!("../../../data/cues/pitch.toml")),
    ("siren.toml", include_str!("../../../data/cues/siren.toml")),
    ("probe.toml", include_str!("../../../data/cues/probe.toml")),
];

/// The kind of instruction a cue gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CueType {
    /// The built-in sentence after each take (knowledge of results plus one thing to change); not
    /// in the catalog files.
    Result,
    /// A body instruction ("relax your jaw").
    Literal,
    /// Aim at something outside the body ("send it to the far wall").
    External,
    /// A picture of the sound ("a golden thread").
    Imagery,
    /// One picture that replaces several rules ("like parking a car").
    Analogy,
    /// Match your own model take (P1-24).
    SelfModel,
}

impl CueType {
    /// As written in the logs.
    pub fn as_str(self) -> &'static str {
        match self {
            CueType::Result => "result",
            CueType::Literal => "literal",
            CueType::External => "external",
            CueType::Imagery => "imagery",
            CueType::Analogy => "analogy",
            CueType::SelfModel => "self-model",
        }
    }

    /// For menus.
    pub fn label(self) -> &'static str {
        match self {
            CueType::Result => "Result tips",
            CueType::Literal => "Body (literal)",
            CueType::External => "Aim outside (external)",
            CueType::Imagery => "Pictures (imagery)",
            CueType::Analogy => "Analogies",
            CueType::SelfModel => "Your model take",
        }
    }
}

/// What a cue helps with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Focus {
    General,
    Volume,
    Steadiness,
    /// Singing flat.
    PitchLow,
    /// Singing sharp.
    PitchHigh,
    /// Scooping into notes.
    Onset,
    /// Losing notes in a scale.
    Pattern,
    /// Siren: turning back before the top.
    Range,
    /// Siren: flips or cut-outs.
    Breaks,
    /// The helped arm of a probe block: only named by plans, never picked by the app.
    Probe,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CueDef {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: CueType,
    pub drills: Vec<String>,
    pub focus: Vec<Focus>,
    pub text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    cue: Vec<CueDef>,
}

/// A cue file that could not be used.
#[derive(Clone, Debug, PartialEq)]
pub struct CatalogError {
    pub file: String,
    pub message: String,
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cue file {}: {}", self.file, self.message)
    }
}

impl std::error::Error for CatalogError {}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    pub cues: Vec<CueDef>,
}

impl Catalog {
    /// Parses and checks cue files: (file name, contents). `drills`: the known drill ids.
    pub fn parse(files: &[(&str, &str)], drills: &[&str]) -> Result<Self, CatalogError> {
        let mut cues: Vec<CueDef> = Vec::new();
        for (file, text) in files {
            let err = |message: String| CatalogError { file: (*file).to_string(), message };
            let f: File = toml::from_str(text).map_err(|e| err(e.to_string()))?;
            for c in f.cue {
                if cues.iter().any(|o| o.id == c.id) {
                    return Err(err(format!("cue id {:?} is used twice", c.id)));
                }
                if c.kind == CueType::Result {
                    return Err(err(format!(
                        "cue {:?}: type \"result\" is built in, not a catalog cue",
                        c.id
                    )));
                }
                if let Some(d) = c.drills.iter().find(|d| !drills.contains(&d.as_str())) {
                    return Err(err(format!("cue {:?}: unknown drill {d:?}", c.id)));
                }
                if c.drills.is_empty() || c.focus.is_empty() || c.text.trim().is_empty() {
                    return Err(err(format!("cue {:?} needs drills, focus and text", c.id)));
                }
                cues.push(c);
            }
        }
        Ok(Self { cues })
    }

    /// The built-in catalog.
    pub fn builtin() -> Self {
        let drills: Vec<String> = crate::def::builtin().into_iter().map(|d| d.id).collect();
        let ids: Vec<&str> = drills.iter().map(String::as_str).collect();
        Self::parse(BUILTIN, &ids).expect("built-in cue files are valid")
    }

    /// Cue types a drill has cues for, with [`CueType::Result`] first.
    pub fn types_for(&self, drill_id: &str) -> Vec<CueType> {
        let mut out = vec![CueType::Result];
        for c in self.cues.iter().filter(|c| c.drills.iter().any(|d| d == drill_id)) {
            if !out.contains(&c.kind) {
                out.push(c.kind);
            }
        }
        out
    }

    pub fn get(&self, id: &str) -> Option<&CueDef> {
        self.cues.iter().find(|c| c.id == id)
    }
}

/// What the next take should work on, from the last result.
pub fn focus_of(r: Option<&TakeResult>) -> Focus {
    let Some(r) = r else { return Focus::General };
    match (&r.detail, r.outcome) {
        (_, Outcome::Silent) => Focus::Volume,
        (Detail::Siren(s), _) if !s.reached => Focus::Range,
        (Detail::Siren(s), _) if !s.breaks.is_empty() => Focus::Breaks,
        (Detail::Siren(_), _) => Focus::General,
        (Detail::Scale(s), Outcome::Miss) if s.notes.iter().any(|n| n.note.is_none()) => Focus::Pattern,
        (Detail::Melody(m), Outcome::Miss) if m.kept() < m.expected() || !m.contour_ok() => Focus::Pattern,
        (Detail::Drone(d), Outcome::Miss) if d.melody.kept() < d.melody.expected() => Focus::Pattern,
        (Detail::Melody(m), Outcome::Miss) => match m.interval_error_cents() {
            Some(e) if e < 0.0 => Focus::PitchLow,
            Some(_) => Focus::PitchHigh,
            None => Focus::General,
        },
        (_, Outcome::NoSteadyNote) => Focus::Steadiness,
        (_, Outcome::Miss) => match r.cents_error {
            Some(c) if c < 0.0 => Focus::PitchLow,
            Some(_) => Focus::PitchHigh,
            None => Focus::General,
        },
        (_, Outcome::Hit) => match r.note {
            Some(n) if n.onset_cents.is_some_and(|c| c < -60.0) => Focus::Onset,
            Some(n) if n.steadiness_cents > 35.0 => Focus::Steadiness,
            _ => Focus::General,
        },
    }
}

/// Picks cues of one type for one drill, rotating so the same cue is not repeated while others
/// fit.
#[derive(Clone, Debug)]
pub struct CuePicker {
    pub kind: CueType,
    used: HashMap<String, u32>,
}

impl CuePicker {
    pub fn new(kind: CueType) -> Self {
        Self { kind, used: HashMap::new() }
    }

    /// The least-used cue of this type for `drill_id` that helps with `focus`; else one for general
    /// use; else any of the type. `None` for [`CueType::Result`] or when the drill has none.
    pub fn pick(&mut self, catalog: &Catalog, drill_id: &str, focus: Focus) -> Option<CueDef> {
        let of_kind: Vec<&CueDef> = catalog
            .cues
            .iter()
            .filter(|c| c.kind == self.kind && c.drills.iter().any(|d| d == drill_id))
            .collect();
        let with =
            |f: Focus| -> Vec<&CueDef> { of_kind.iter().copied().filter(|c| c.focus.contains(&f)).collect() };
        let mut pool = with(focus);
        if pool.is_empty() {
            pool = with(Focus::General);
        }
        if pool.is_empty() {
            pool = of_kind;
        }
        let best = pool.into_iter().min_by_key(|c| self.used.get(&c.id).copied().unwrap_or(0))?.clone();
        *self.used.entry(best.id.clone()).or_default() += 1;
        Some(best)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builtin_catalog_covers_every_drill_and_type() {
        let c = Catalog::builtin();
        for drill in ["pitch-match", "five-note-scale", "siren"] {
            let types = c.types_for(drill);
            for t in
                [CueType::Result, CueType::Literal, CueType::External, CueType::Imagery, CueType::Analogy]
            {
                assert!(types.contains(&t), "{drill} has no {t:?} cue");
            }
        }
    }

    #[test]
    fn picks_fit_the_problem_and_rotate() {
        let c = Catalog::builtin();
        let mut p = CuePicker::new(CueType::External);
        let flat = p.pick(&c, "pitch-match", Focus::PitchLow).unwrap();
        assert!(flat.focus.contains(&Focus::PitchLow), "{flat:?}");
        let again = p.pick(&c, "pitch-match", Focus::PitchLow).unwrap();
        assert_ne!(flat.id, again.id, "a second flat take gets another cue while one fits");
        // No siren cue is about scooping: fall back to general ones.
        let s = p.pick(&c, "siren", Focus::Onset).unwrap();
        assert!(s.drills.contains(&"siren".to_string()) && s.focus.contains(&Focus::General), "{s:?}");
        assert!(CuePicker::new(CueType::Result).pick(&c, "siren", Focus::General).is_none());
    }

    #[test]
    fn bad_cue_files_are_refused_with_a_clear_message() {
        let good = "[[cue]]\nid = \"a\"\ntype = \"literal\"\ndrills = [\"siren\"]\nfocus = [\"general\"]\ntext = \"x\"\n";
        assert!(Catalog::parse(&[("a.toml", good)], &["siren"]).is_ok());
        let twice = format!("{good}{good}");
        assert!(Catalog::parse(&[("a.toml", &twice)], &["siren"]).unwrap_err().message.contains("twice"));
        let drill = good.replace("siren", "yodel");
        assert!(Catalog::parse(&[("a.toml", &drill)], &["siren"]).unwrap_err().message.contains("yodel"));
        let kind = good.replace("literal", "result");
        assert!(Catalog::parse(&[("a.toml", &kind)], &["siren"]).unwrap_err().message.contains("built in"));
        let typo = good.replace("focus", "focuses");
        assert!(Catalog::parse(&[("a.toml", &typo)], &["siren"]).is_err());
    }
}
