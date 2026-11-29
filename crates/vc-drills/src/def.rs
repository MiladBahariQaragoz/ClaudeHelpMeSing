//! Drill definitions, read from `data/drills/*.toml`. The built-in catalog is compiled into the
//! binary so the app works from any directory.

use serde::Deserialize;
use std::fmt;
use vc_core::Note;

/// Built-in drill files: (file name, contents).
const BUILTIN: &[(&str, &str)] = &[
    ("pitch-match.toml", include_str!("../../../data/drills/pitch-match.toml")),
    ("siren.toml", include_str!("../../../data/drills/siren.toml")),
    ("five-note-scale.toml", include_str!("../../../data/drills/five-note-scale.toml")),
    ("sustain.toml", include_str!("../../../data/drills/sustain.toml")),
    ("max-sustain.toml", include_str!("../../../data/drills/max-sustain.toml")),
    ("s-z.toml", include_str!("../../../data/drills/s-z.toml")),
    ("vowel-ladder.toml", include_str!("../../../data/drills/vowel-ladder.toml")),
    ("messa-di-voce.toml", include_str!("../../../data/drills/messa-di-voce.toml")),
];

/// How a drill's takes work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DrillKind {
    /// One note per take, drawn from the range.
    PitchMatch,
    /// A note pattern (`pattern.steps`) from a starting note drawn from the range.
    Scale,
    /// A glide from the bottom of the range up to a target band near the top, and back.
    Siren,
    /// Hear a note, then hold it (`hold.min_s`; without it, as long as is comfortable).
    Sustain,
    /// No reference: a hiss on /s/ or a buzz on /z/ as long as is comfortable (`hold.sounds`).
    Hiss,
    /// Hear a note, then sing it on each vowel of `hold.vowels` in turn, `hold.vowel_s` each.
    VowelLadder,
    /// Hear a note, then sing it soft → loud → soft (messa di voce).
    Messa,
}

impl DrillKind {
    /// The battery kinds measure the voice rather than a melody.
    pub fn is_battery(self) -> bool {
        matches!(self, DrillKind::Sustain | DrillKind::Hiss | DrillKind::VowelLadder | DrillKind::Messa)
    }
}

/// Settings of the battery drill kinds.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hold {
    /// Sustain: hold at least this long for a hit. None: as long as is comfortable.
    #[serde(default)]
    pub min_s: Option<f32>,
    /// The turn ends this long after the sound stops (default 0.8 s).
    #[serde(default)]
    pub end_after_silence_s: Option<f32>,
    /// Hiss: the sounds, alternating take by take ("s", "z").
    #[serde(default)]
    pub sounds: Vec<String>,
    /// Vowel ladder: the vowels in order, and seconds per vowel.
    #[serde(default)]
    pub vowels: Vec<String>,
    #[serde(default)]
    pub vowel_s: Option<f32>,
}

impl Hold {
    /// Silence that ends the turn once the sound has started, seconds.
    pub fn end_after_silence_s(&self) -> f64 {
        f64::from(self.end_after_silence_s.unwrap_or(0.8))
    }
}

/// The note pattern of a scale drill.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pattern {
    /// Semitones above the starting note, in the order sung.
    #[serde(default)]
    pub steps: Vec<i32>,
}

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

/// How much the singer is told (research section 6: feedback fades as skill grows, so the singer
/// learns to judge by ear and feel instead of leaning on the screen).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Feedback {
    /// Pitch line visible while singing, result after every take ("seen").
    Live,
    /// Pitch line hidden while singing, result after every take ("blind").
    AfterTake,
    /// No pitch line and no per-take result; a summary after every `summary_every` takes.
    Summary,
    /// No pitch line and no results until the end of the block.
    None,
}

impl Feedback {
    /// As written in the logs and drill files.
    pub fn as_str(self) -> &'static str {
        match self {
            Feedback::Live => "live",
            Feedback::AfterTake => "after-take",
            Feedback::Summary => "summary",
            Feedback::None => "none",
        }
    }

    /// The pitch line is drawn while singing.
    pub fn shows_line(self) -> bool {
        self == Feedback::Live
    }

    /// Each take's result is shown right after it.
    pub fn shows_each_result(self) -> bool {
        matches!(self, Feedback::Live | Feedback::AfterTake)
    }
}

/// Takes per summary in `summary` feedback, when the drill file does not say.
pub const SUMMARY_EVERY: u32 = 5;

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
    /// Takes per summary in `summary` feedback.
    #[serde(default = "summary_every")]
    pub summary_every: u32,
}

fn summary_every() -> u32 {
    SUMMARY_EVERY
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
    pub kind: DrillKind,
    pub name: String,
    pub summary: String,
    pub timing: Timing,
    #[serde(default)]
    pub pattern: Pattern,
    /// Settings of the battery kinds.
    #[serde(default)]
    pub hold: Hold,
    /// What to do in the singer's turn, shown while singing (default: per kind).
    #[serde(default)]
    pub prompt: Option<String>,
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
        if !(2..=20).contains(&p.summary_every) {
            return Err(err("summary_every must be between 2 and 20".into()));
        }
        if p.tolerance_cents.is_some_and(|c| !(5.0..=100.0).contains(&c)) {
            return Err(err("tolerance_cents must be between 5 and 100".into()));
        }
        let steps = &def.pattern.steps;
        match def.kind {
            DrillKind::Scale => {
                if steps.is_empty() || steps.len() > 16 || steps.iter().any(|s| !(-12..=24).contains(s)) {
                    return Err(err(
                        "a scale needs pattern.steps: 1 to 16 steps, each -12 to 24 semitones".into()
                    ));
                }
                if t.listen_s / (steps.len() as f32) < 0.25 {
                    return Err(err("listen_s is too short: each pattern note needs at least 0.25 s".into()));
                }
            }
            _ if !steps.is_empty() => {
                return Err(err("pattern.steps is only for scale drills".into()));
            }
            _ => {}
        }
        let h = &def.hold;
        if def.kind == DrillKind::Hiss
            && (h.sounds.is_empty() || h.sounds.iter().any(|s| s != "s" && s != "z"))
        {
            return Err(err("a hiss drill needs hold.sounds, each \"s\" or \"z\"".into()));
        }
        if def.kind == DrillKind::VowelLadder
            && (h.vowels.is_empty()
                || h.vowels.len() > 8
                || !h.vowel_s.is_some_and(|s| (0.8..=5.0).contains(&s)))
        {
            return Err(err("a vowel ladder needs hold.vowels (1 to 8) and hold.vowel_s (0.8–5 s)".into()));
        }
        if h.min_s.is_some_and(|m| !(0.5..=60.0).contains(&m)) {
            return Err(err("hold.min_s must be between 0.5 and 60".into()));
        }
        if (def.kind != DrillKind::Hiss && !h.sounds.is_empty())
            || (def.kind != DrillKind::VowelLadder && !h.vowels.is_empty())
        {
            return Err(
                err("hold.sounds is only for hiss drills, hold.vowels only for vowel ladders".into()),
            );
        }
        if def.kind == DrillKind::Siren && p.high.midi() - p.low.midi() < 5 {
            return Err(err("a siren needs at least 5 semitones between low and high".into()));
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
        assert_eq!(pm.kind, DrillKind::PitchMatch);
        assert_eq!(find("siren").unwrap().kind, DrillKind::Siren);
        assert_eq!(find("five-note-scale").unwrap().pattern.steps, vec![0, 2, 4, 5, 7, 5, 4, 2, 0]);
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
        let scale = BUILTIN[2].1;
        let no_steps = scale.replace("steps = [0, 2, 4, 5, 7, 5, 4, 2, 0]", "steps = []");
        assert!(DrillDef::parse("x.toml", &no_steps).unwrap_err().message.contains("pattern.steps"));
        let summary = good.replace("feedback = \"live\"", "feedback = \"summary\"\nsummary_every = 4");
        let d = DrillDef::parse("x.toml", &summary).unwrap();
        assert_eq!((d.defaults.feedback, d.defaults.summary_every), (Feedback::Summary, 4));
        assert_eq!(find("pitch-match").unwrap().defaults.summary_every, SUMMARY_EVERY);
        let every_take = good.replace("feedback = \"live\"", "feedback = \"none\"\nsummary_every = 1");
        assert!(DrillDef::parse("x.toml", &every_take).unwrap_err().message.contains("summary_every"));
        let rushed = scale.replace("listen_s = 4.05", "listen_s = 1.0");
        assert!(DrillDef::parse("x.toml", &rushed).unwrap_err().message.contains("0.25 s"));
    }
}
