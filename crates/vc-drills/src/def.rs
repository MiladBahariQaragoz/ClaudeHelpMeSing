//! Drill definitions, read from `data/drills/*.toml`. The built-in catalog is compiled into the
//! binary so the app works from any directory.

use crate::theory::{Degrees, Directions, IntervalSet};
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
    ("interval-echo.toml", include_str!("../../../data/drills/interval-echo.toml")),
    ("interval-sing.toml", include_str!("../../../data/drills/interval-sing.toml")),
    ("melody-echo.toml", include_str!("../../../data/drills/melody-echo.toml")),
    ("drone.toml", include_str!("../../../data/drills/drone.toml")),
    ("phrase.toml", include_str!("../../../data/drills/phrase.toml")),
    ("imitate.toml", include_str!("../../../data/drills/imitate.toml")),
    ("contrast.toml", include_str!("../../../data/drills/contrast.toml")),
    ("song.toml", include_str!("../../../data/drills/song.toml")),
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
    /// Hear two notes an interval apart (`params.intervals`, `params.direction`), sing both back.
    IntervalEcho,
    /// Hear the first note and see the interval named, then sing both notes.
    IntervalSing,
    /// Hear a short generated melody (`params.length`, `params.max_leap`), sing it back.
    MelodyEcho,
    /// Sing scale degrees (`params.degrees`) against a drone on the tonic. Needs headphones.
    Drone,
    /// No reference: sing a free line (the plan's `text`, or one of the singer's choice) for up to
    /// `params.max_s` seconds; measured for expression, not scored against notes.
    Phrase,
    /// Hear a reference (`params.reference`, a section of it with `params.section`), sing it back;
    /// compared with the reference after lining the two up.
    Imitate,
    /// Hear a note, then hold it three ways in a row (`params.contrast`), compared side by side.
    Contrast,
    /// Hear phrases of a song (the plan block's `song`, `phrase`, `phrases`, `verse`), sing them
    /// back with their words; scored like a melody echo.
    Song,
}

/// One way to sing a take in a shake-up block (P4-08).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variation {
    Sad,
    Happy,
    Tender,
    Angry,
    Slow,
    Fast,
    Soft,
    Loud,
    Oo,
    Ah,
    Ee,
}

impl Variation {
    pub const ALL: [Variation; 11] = [
        Variation::Sad,
        Variation::Happy,
        Variation::Tender,
        Variation::Angry,
        Variation::Slow,
        Variation::Fast,
        Variation::Soft,
        Variation::Loud,
        Variation::Oo,
        Variation::Ah,
        Variation::Ee,
    ];

    /// As written in plans and logs.
    pub fn as_str(self) -> &'static str {
        match self {
            Variation::Sad => "sad",
            Variation::Happy => "happy",
            Variation::Tender => "tender",
            Variation::Angry => "angry",
            Variation::Slow => "slow",
            Variation::Fast => "fast",
            Variation::Soft => "soft",
            Variation::Loud => "loud",
            Variation::Oo => "oo",
            Variation::Ah => "ah",
            Variation::Ee => "ee",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }

    /// The card's heading for the take.
    pub fn label(self) -> &'static str {
        match self {
            Variation::Sad => "Sad",
            Variation::Happy => "Happy",
            Variation::Tender => "Tender",
            Variation::Angry => "Angry",
            Variation::Slow => "Slow",
            Variation::Fast => "Fast",
            Variation::Soft => "Soft",
            Variation::Loud => "Loud",
            Variation::Oo => "On \"oo\"",
            Variation::Ah => "On \"ah\"",
            Variation::Ee => "On \"ee\"",
        }
    }

    /// How to sing it, for the card.
    pub fn how(self) -> &'static str {
        match self {
            Variation::Sad => "Sing it sad, as if saying goodbye.",
            Variation::Happy => "Sing it happy, with a smile you can hear.",
            Variation::Tender => "Sing it tenderly, as to a sleeping child.",
            Variation::Angry => "Sing it with an edge of anger, firm but never shouted.",
            Variation::Slow => "Take your time: everything a little slower and longer.",
            Variation::Fast => "Keep it light and quick; notes shorter.",
            Variation::Soft => "Soft, but still a clear note.",
            Variation::Loud => "Loud and free, never pushed.",
            Variation::Oo => "Sing it all on \"oo\", lips rounded.",
            Variation::Ah => "Sing it all on \"ah\", jaw easy.",
            Variation::Ee => "Sing it all on \"ee\", tongue forward.",
        }
    }
}

/// The ways of a shake-up block, 2 to 6 of them, no repeats. Small enough to copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vary {
    len: u8,
    ways: [Variation; 6],
}

impl Vary {
    pub fn new(ways: &[Variation]) -> Result<Self, String> {
        if !(2..=6).contains(&ways.len()) {
            return Err("needs 2 to 6 ways".into());
        }
        if ways.iter().enumerate().any(|(i, w)| ways[..i].contains(w)) {
            return Err("lists a way twice".into());
        }
        let mut a = [Variation::Sad; 6];
        a[..ways.len()].copy_from_slice(ways);
        Ok(Vary { len: ways.len() as u8, ways: a })
    }

    pub fn ways(&self) -> &[Variation] {
        &self.ways[..self.len as usize]
    }
}

impl<'de> Deserialize<'de> for Vary {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let names = Vec::<String>::deserialize(d)?;
        let ways = names
            .iter()
            .map(|n| Variation::parse(n).ok_or_else(|| format!("unknown way \"{n}\"")))
            .collect::<Result<Vec<_>, _>>()
            .map_err(serde::de::Error::custom)?;
        Vary::new(&ways).map_err(serde::de::Error::custom)
    }
}

/// A physical condition a block is sung under (P4-07).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Condition {
    Straw,
    Cork,
    LyingDown,
    HandOnBelly,
    Candle,
    /// Said explicitly: plain takes, for comparison.
    None,
}

impl Condition {
    pub const ALL: [Condition; 6] = [
        Condition::None,
        Condition::Straw,
        Condition::Cork,
        Condition::LyingDown,
        Condition::HandOnBelly,
        Condition::Candle,
    ];

    /// As written in plans and logs.
    pub fn as_str(self) -> &'static str {
        match self {
            Condition::Straw => "straw",
            Condition::Cork => "cork",
            Condition::LyingDown => "lying-down",
            Condition::HandOnBelly => "hand-on-belly",
            Condition::Candle => "candle",
            Condition::None => "none",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == s)
    }

    /// Short name for menus and the card heading.
    pub fn label(self) -> &'static str {
        match self {
            Condition::Straw => "With a straw",
            Condition::Cork => "With a cork",
            Condition::LyingDown => "Lying down",
            Condition::HandOnBelly => "Hand on belly",
            Condition::Candle => "With a candle",
            Condition::None => "No condition",
        }
    }

    /// What to do, for the card. `None` for plain takes.
    pub fn how(self) -> Option<&'static str> {
        Some(match self {
            Condition::Straw => {
                "Sing through a thin straw, lips sealed around it. The sound comes out small; that is the point."
            }
            Condition::Cork => {
                "Hold a wine cork (or a finger knuckle) lightly between the front teeth and sing around it, words as clear as you can."
            }
            Condition::LyingDown => {
                "Lie on your back, knees bent, head supported. Let the belly rise as you breathe in."
            }
            Condition::HandOnBelly => {
                "One hand on the belly, below the ribs: feel it move out as you breathe in and slowly in as you sing."
            }
            Condition::Candle => {
                "Hold a candle (or a fingertip) a hand's width from your lips: the flame should hardly flicker while you sing."
            }
            Condition::None => return None,
        })
    }
}

/// The ways a contrast set is sung, three per pair: two extremes and the middle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContrastPair {
    /// Pressed, breathy, balanced.
    #[default]
    PressedBreathy,
    /// Mouth nearly closed, wide open, in between.
    Mouth,
    /// Dark, bright, middle.
    DarkBright,
    /// Soft, loud, medium.
    SoftLoud,
}

impl ContrastPair {
    pub const ALL: [ContrastPair; 4] =
        [ContrastPair::PressedBreathy, ContrastPair::Mouth, ContrastPair::DarkBright, ContrastPair::SoftLoud];

    /// As written in plans and logs.
    pub fn as_str(self) -> &'static str {
        match self {
            ContrastPair::PressedBreathy => "pressed-breathy",
            ContrastPair::Mouth => "mouth",
            ContrastPair::DarkBright => "dark-bright",
            ContrastPair::SoftLoud => "soft-loud",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == s)
    }

    /// The three ways, in the order sung: one extreme, the other, then the middle.
    pub fn ways(self) -> [&'static str; 3] {
        match self {
            ContrastPair::PressedBreathy => ["pressed", "breathy", "balanced"],
            ContrastPair::Mouth => ["closed", "wide", "between"],
            ContrastPair::DarkBright => ["dark", "bright", "middle"],
            ContrastPair::SoftLoud => ["soft", "loud", "medium"],
        }
    }

    /// What to do for `way`, for the card.
    pub fn prompt(way: &str) -> &'static str {
        match way {
            "pressed" => "Squeezed and tight, like lifting something heavy. Only for a moment, and gently.",
            "breathy" => "Lots of air in the sound, like a sigh or a whisper with a note in it.",
            "balanced" => "Now in between: clear, easy, no extra air and no squeeze.",
            "closed" => "Mouth nearly closed, lips just apart.",
            "wide" => "Mouth wide open, jaw dropped, as in a yawn.",
            "between" => "Now in between: as open as feels free.",
            "dark" => "Dark and round, like an owl's \"hoo\".",
            "bright" => "Bright and forward, like calling \"hey!\" across a street.",
            "middle" => "Now in between: warm but clear.",
            "soft" => "As soft as you can while it still sounds.",
            "loud" => "Loud but easy, as if to the back of a hall. Never shout.",
            "medium" => "Now in between: a comfortable middle.",
            _ => "Hold the note.",
        }
    }
}

impl DrillKind {
    /// The battery kinds measure the voice rather than a melody.
    pub fn is_battery(self) -> bool {
        matches!(self, DrillKind::Sustain | DrillKind::Hiss | DrillKind::VowelLadder | DrillKind::Messa)
    }

    /// The interval kinds take `params.intervals` and `params.direction`.
    /// The kinds whose reference can play again during the turn for unison singing (`along`).
    pub fn has_unison(self) -> bool {
        matches!(
            self,
            DrillKind::Scale
                | DrillKind::IntervalEcho
                | DrillKind::IntervalSing
                | DrillKind::MelodyEcho
                | DrillKind::Imitate
                | DrillKind::Song
        )
    }

    pub fn is_interval(self) -> bool {
        matches!(self, DrillKind::IntervalEcho | DrillKind::IntervalSing)
    }

    /// The kinds whose takes are melodies ([`crate::Task::Melody`]): `pattern.note_s` sets the
    /// length of each note.
    pub fn is_melody(self) -> bool {
        matches!(
            self,
            DrillKind::IntervalEcho | DrillKind::IntervalSing | DrillKind::MelodyEcho | DrillKind::Drone
        )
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
    /// Interval and melody drills: length of each reference note, seconds.
    #[serde(default)]
    pub note_s: Option<f32>,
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
    /// Interval drills: the intervals to ask for (all of them when not set).
    #[serde(default)]
    pub intervals: Option<IntervalSet>,
    /// Interval drills: which way the second note goes (default up).
    #[serde(default)]
    pub direction: Option<Directions>,
    /// Melody echo: notes per melody (2–8; default 4).
    #[serde(default)]
    pub length: Option<u32>,
    /// Melody echo: largest jump in a melody, semitones (2–12; default 7).
    #[serde(default)]
    pub max_leap: Option<u32>,
    /// "Imagine first": a silent pause of this many seconds (1–5) after the reference, to hear it
    /// in the head before the turn (research 14.11). Not for hisses, which have no reference.
    #[serde(default)]
    pub imagine_s: Option<f32>,
    /// A physical condition for every take (straw, cork, lying down, ...), shown on the card and
    /// logged, so its effect can be compared with plain takes.
    #[serde(default)]
    pub condition: Option<Condition>,
    /// Shake-up: 2–6 ways to sing, one per take in shuffled order (every way before a repeat).
    #[serde(default)]
    pub vary: Option<Vary>,
    /// Drone drill: the major-scale degrees to sing, in order (1–8; default 1-3-5-3-1).
    #[serde(default)]
    pub degrees: Option<Degrees>,
    /// Phrase drill: the longest turn, seconds (3–30; default the drill's `sing_s`).
    #[serde(default)]
    pub max_s: Option<f32>,
    /// Imitate drill: the part of the reference to play, seconds from its start (at most 15 s
    /// long; default its first 15 s).
    #[serde(default)]
    pub section: Option<[f32; 2]>,
    /// Contrast drill: the three ways to sing (default pressed / breathy / balanced).
    #[serde(default)]
    pub contrast: Option<ContrastPair>,
    /// Sing along: the reference plays again during the turn, in unison with the singer (scales,
    /// melodies, intervals, imitation). Needs headphones or the echo canceller.
    #[serde(default)]
    pub along: bool,
}

/// Default drone pattern: 1-3-5-3-1.
pub const DRONE_DEGREES: [i32; 5] = [1, 3, 5, 3, 1];

/// Default notes per melody echo.
pub const MELODY_LENGTH: u32 = 4;
/// Default largest jump in a melody echo, semitones (a perfect fifth).
pub const MELODY_MAX_LEAP: u32 = 7;

impl Params {
    /// The intervals an interval drill asks for.
    pub fn interval_set(&self) -> IntervalSet {
        self.intervals.unwrap_or_else(IntervalSet::all)
    }

    pub fn directions(&self) -> Directions {
        self.direction.unwrap_or_default()
    }

    pub fn melody_length(&self) -> u32 {
        self.length.unwrap_or(MELODY_LENGTH)
    }

    pub fn melody_max_leap(&self) -> u32 {
        self.max_leap.unwrap_or(MELODY_MAX_LEAP)
    }

    pub fn drone_degrees(&self) -> Vec<i32> {
        self.degrees.map_or_else(|| DRONE_DEGREES.to_vec(), |d| d.list())
    }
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

impl DrillDef {
    /// Timing of a typical take with `params`: the drill's, except for interval and melody drills,
    /// whose reference and turn follow the notes (see [`crate::Task::timing`]).
    pub fn take_timing(&self, params: &Params) -> Timing {
        let mut t = self.melody_timing(params);
        if let Some(m) = params.max_s.filter(|_| self.kind == DrillKind::Phrase) {
            t.sing_s = m;
        }
        t.gap_s += params.imagine_s.unwrap_or(0.0);
        t
    }

    fn melody_timing(&self, params: &Params) -> Timing {
        let Some(note_s) = self.pattern.note_s.filter(|_| self.kind.is_melody()) else { return self.timing };
        let (notes, heard) = match self.kind {
            DrillKind::IntervalEcho => (2, 2),
            DrillKind::IntervalSing => (2, 1),
            DrillKind::Drone => {
                let n = params.drone_degrees().len();
                return crate::Task::Drone { tonic: 0.0, notes: vec![0.0; n], note_s }.timing(self.timing);
            }
            _ => (params.melody_length(), params.melody_length()),
        };
        crate::Task::Melody { notes: vec![0.0; notes as usize], note_s, heard }.timing(self.timing)
    }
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
        match (def.kind.is_melody(), def.pattern.note_s) {
            (true, Some(n)) if (0.3..=1.5).contains(&n) => {}
            (true, _) => {
                return Err(err("interval and melody drills need pattern.note_s from 0.3 to 1.5".into()));
            }
            (false, Some(_)) => {
                return Err(err("pattern.note_s is only for interval and melody drills".into()));
            }
            (false, None) => {}
        }
        if !def.kind.is_interval() && (p.intervals.is_some() || p.direction.is_some()) {
            return Err(err("intervals and direction are only for interval drills".into()));
        }
        if p.imagine_s.is_some_and(|s| !(1.0..=5.0).contains(&s))
            || (matches!(def.kind, DrillKind::Hiss | DrillKind::Phrase) && p.imagine_s.is_some())
        {
            return Err(err("imagine_s must be 1 to 5 seconds, and not on a hiss or a phrase".into()));
        }
        if def.kind != DrillKind::Drone && p.degrees.is_some() {
            return Err(err("degrees are only for the drone drill".into()));
        }
        if p.max_s.is_some_and(|s| !(3.0..=30.0).contains(&s))
            || (def.kind != DrillKind::Phrase && p.max_s.is_some())
        {
            return Err(err("max_s must be 3 to 30 seconds, and only on the phrase drill".into()));
        }
        if matches!(def.kind, DrillKind::Contrast | DrillKind::Hiss) && p.vary.is_some() {
            return Err(err("vary is not for the contrast drill or s-z (they set the way already)".into()));
        }
        if def.kind != DrillKind::Contrast && p.contrast.is_some() {
            return Err(err("contrast is only for the contrast drill".into()));
        }
        if def.kind != DrillKind::Imitate && p.section.is_some() {
            return Err(err("section is only for the imitate drill".into()));
        }
        if def.kind != DrillKind::MelodyEcho && (p.length.is_some() || p.max_leap.is_some()) {
            return Err(err("length and max_leap are only for the melody echo".into()));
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
