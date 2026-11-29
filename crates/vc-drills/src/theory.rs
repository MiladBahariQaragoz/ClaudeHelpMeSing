//! Music theory for the ear drills (P5-01): intervals, scales and degrees, chord qualities, a
//! cadence that sets a key, and a seeded melody generator. Notes are MIDI numbers.

use std::fmt;
use std::str::FromStr;

/// An interval up to an octave.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Interval {
    MinorSecond,
    MajorSecond,
    MinorThird,
    MajorThird,
    PerfectFourth,
    Tritone,
    PerfectFifth,
    MinorSixth,
    MajorSixth,
    MinorSeventh,
    MajorSeventh,
    Octave,
}

impl Interval {
    pub const ALL: [Interval; 12] = [
        Interval::MinorSecond,
        Interval::MajorSecond,
        Interval::MinorThird,
        Interval::MajorThird,
        Interval::PerfectFourth,
        Interval::Tritone,
        Interval::PerfectFifth,
        Interval::MinorSixth,
        Interval::MajorSixth,
        Interval::MinorSeventh,
        Interval::MajorSeventh,
        Interval::Octave,
    ];

    pub fn semitones(self) -> i32 {
        self as i32 + 1
    }

    pub fn from_semitones(semitones: i32) -> Option<Self> {
        Self::ALL.get(usize::try_from(semitones - 1).ok()?).copied()
    }

    /// Short name as used in plans and logs: `m2`, `M2`, `m3`, `M3`, `P4`, `TT`, `P5`, `m6`, `M6`,
    /// `m7`, `M7`, `P8`.
    pub fn short(self) -> &'static str {
        ["m2", "M2", "m3", "M3", "P4", "TT", "P5", "m6", "M6", "m7", "M7", "P8"][self as usize]
    }

    /// Name for the singer: "minor second", "perfect fifth", "octave".
    pub fn long(self) -> &'static str {
        [
            "minor second",
            "major second",
            "minor third",
            "major third",
            "perfect fourth",
            "tritone",
            "perfect fifth",
            "minor sixth",
            "major sixth",
            "minor seventh",
            "major seventh",
            "octave",
        ][self as usize]
    }

    fn bit(self) -> u16 {
        1 << (self as u16)
    }
}

impl fmt::Display for Interval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short())
    }
}

impl Interval {
    /// Spaced-repetition item of an interval sung in one direction: `P5 up`, `m3 down`.
    pub fn item(self, up: bool) -> String {
        format!("{} {}", self.short(), if up { "up" } else { "down" })
    }

    /// Reads an item written by [`Interval::item`]: the interval and whether it goes up.
    pub fn from_item(item: &str) -> Option<(Self, bool)> {
        let (name, dir) = item.split_once(' ')?;
        let up = match dir {
            "up" => true,
            "down" => false,
            _ => return None,
        };
        Some((name.parse().ok()?, up))
    }
}

impl FromStr for Interval {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL.into_iter().find(|i| i.short() == s).ok_or_else(|| {
            format!("{s:?} is not an interval name (m2, M2, m3, M3, P4, TT, P5, m6, M6, m7, M7, P8)")
        })
    }
}

/// Which way an interval goes from the first note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Up,
    Down,
}

impl Direction {
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::Up => "up",
            Direction::Down => "down",
        }
    }

    pub fn sign(self) -> i32 {
        match self {
            Direction::Up => 1,
            Direction::Down => -1,
        }
    }
}

/// The directions a drill may ask for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Directions {
    #[default]
    Up,
    Down,
    Both,
}

impl Directions {
    pub fn list(self) -> &'static [Direction] {
        match self {
            Directions::Up => &[Direction::Up],
            Directions::Down => &[Direction::Down],
            Directions::Both => &[Direction::Up, Direction::Down],
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Directions::Up => "up",
            Directions::Down => "down",
            Directions::Both => "both",
        }
    }
}

/// A set of intervals (a plan's `intervals` list), small enough to copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IntervalSet(u16);

impl IntervalSet {
    pub const EMPTY: IntervalSet = IntervalSet(0);

    pub fn all() -> Self {
        Self::of(&Interval::ALL)
    }

    pub fn of(intervals: &[Interval]) -> Self {
        IntervalSet(intervals.iter().fold(0, |b, i| b | i.bit()))
    }

    pub fn contains(self, i: Interval) -> bool {
        self.0 & i.bit() != 0
    }

    pub fn insert(&mut self, i: Interval) {
        self.0 |= i.bit();
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    /// The intervals, smallest first.
    pub fn list(self) -> Vec<Interval> {
        Interval::ALL.into_iter().filter(|i| self.contains(*i)).collect()
    }

    /// Short names, smallest first.
    pub fn names(self) -> Vec<&'static str> {
        self.list().into_iter().map(Interval::short).collect()
    }
}

impl<'de> serde::Deserialize<'de> for IntervalSet {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let names = Vec::<String>::deserialize(d)?;
        let mut set = IntervalSet::EMPTY;
        for n in &names {
            set.insert(n.parse().map_err(serde::de::Error::custom)?);
        }
        if set.is_empty() {
            return Err(serde::de::Error::custom("the interval list is empty"));
        }
        Ok(set)
    }
}

/// A scale mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    #[default]
    Major,
    Minor,
}

impl Mode {
    /// Semitones of scale degrees 1–7 above the tonic.
    pub fn steps(self) -> [i32; 7] {
        match self {
            Mode::Major => [0, 2, 4, 5, 7, 9, 11],
            Mode::Minor => [0, 2, 3, 5, 7, 8, 10],
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Major => "major",
            Mode::Minor => "minor",
        }
    }

    /// Semitones above the tonic of a scale step counted from 0 (the tonic). Negative steps go
    /// below the tonic and steps of 7 or more into the next octave: step 7 is the octave, step −1
    /// the leading tone below.
    pub fn semitones_of_step(self, step: i32) -> i32 {
        let octave = step.div_euclid(7);
        self.steps()[step.rem_euclid(7) as usize] + 12 * octave
    }
}

/// Scale degree (1–7) of a step counted from 0.
pub fn degree_of_step(step: i32) -> i32 {
    step.rem_euclid(7) + 1
}

/// Cents above the tonic of major-scale degrees 1–8 in just intonation (8 = the octave), for
/// comparing a note sung against a drone with the pure interval the ear may lock onto.
pub fn just_cents(degree: i32) -> Option<f32> {
    const JUST: [f32; 8] = [0.0, 203.9, 386.3, 498.0, 702.0, 884.4, 1088.3, 1200.0];
    JUST.get(usize::try_from(degree - 1).ok()?).copied()
}

/// An ordered list of major-scale degrees (1–8, 8 = the octave), up to eight of them: a plan's
/// `degrees` for the drone drill. Small enough to copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Degrees {
    len: u8,
    d: [u8; 8],
}

impl Degrees {
    pub fn new(degrees: &[i32]) -> Result<Self, String> {
        if degrees.is_empty() || degrees.len() > 8 {
            return Err("needs 1 to 8 degrees".into());
        }
        let mut d = [0u8; 8];
        for (slot, &x) in d.iter_mut().zip(degrees) {
            if !(1..=8).contains(&x) {
                return Err(format!("{x} is not a scale degree from 1 to 8"));
            }
            *slot = x as u8;
        }
        Ok(Degrees { len: degrees.len() as u8, d })
    }

    pub fn list(&self) -> Vec<i32> {
        self.d[..self.len as usize].iter().map(|&x| i32::from(x)).collect()
    }
}

impl<'de> serde::Deserialize<'de> for Degrees {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Degrees::new(&Vec::<i32>::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// Chord qualities for the chord quiz, as stacked thirds over the root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Quality {
    Major,
    Minor,
    Diminished,
    Augmented,
}

impl Quality {
    pub const ALL: [Quality; 4] = [Quality::Major, Quality::Minor, Quality::Diminished, Quality::Augmented];

    /// Semitones above the root.
    pub fn stack(self) -> [i32; 3] {
        match self {
            Quality::Major => [0, 4, 7],
            Quality::Minor => [0, 3, 7],
            Quality::Diminished => [0, 3, 6],
            Quality::Augmented => [0, 4, 8],
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Quality::Major => "major",
            Quality::Minor => "minor",
            Quality::Diminished => "diminished",
            Quality::Augmented => "augmented",
        }
    }
}

impl FromStr for Quality {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|q| q.as_str() == s)
            .ok_or_else(|| format!("{s:?} is not a chord quality (major, minor, diminished, augmented)"))
    }
}

/// A I–IV–V–I cadence in close position around `tonic` (MIDI), each chord as MIDI notes. The
/// chords move by the smallest steps, so the key is clear without large jumps: I in root position,
/// IV in second inversion and V in first inversion over the same tonic area.
pub fn cadence(tonic: i32, mode: Mode) -> Vec<Vec<i32>> {
    let s = |step: i32| tonic + mode.semitones_of_step(step);
    vec![
        vec![s(0), s(2), s(4)],  // I: 1 3 5
        vec![s(0), s(3), s(5)],  // IV (second inversion): 1 4 6
        vec![s(-1), s(1), s(4)], // V (first inversion): 7 2 5
        vec![s(0), s(2), s(4)],  // I
    ]
}

/// A generated melody.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Melody {
    /// Tonic, MIDI.
    pub tonic: i32,
    pub mode: Mode,
    /// Scale steps from the tonic (0 = tonic), in order.
    pub steps: Vec<i32>,
    /// The notes, MIDI.
    pub notes: Vec<i32>,
}

/// Settings for [`melody`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MelodyRules {
    /// Number of notes (2–12).
    pub length: usize,
    /// Largest jump allowed, semitones (at most one jump bigger than a third per melody).
    pub max_leap: i32,
    pub mode: Mode,
}

impl Default for MelodyRules {
    fn default() -> Self {
        MelodyRules { length: 4, max_leap: 7, mode: Mode::Major }
    }
}

/// A random melody between `low` and `high` (MIDI, inclusive): it starts on degree 1, 3 or 5 and
/// ends on the tonic, moves mostly by scale steps, never repeats a note or trills (A-B-A-B), and has
/// at most one leap
/// (more than 4 semitones), no larger than `rules.max_leap` and never a tritone. From four notes on it uses at least
/// three different notes. `next` gives random numbers. `None`
/// when the range is too small for the rules.
pub fn melody(low: i32, high: i32, rules: MelodyRules, next: &mut dyn FnMut() -> u64) -> Option<Melody> {
    let length = rules.length.clamp(2, 12);
    let max_leap = rules.max_leap.clamp(2, 12);
    if high < low {
        return None;
    }
    let mode = rules.mode;
    let pitch = |tonic: i32, step: i32| tonic + mode.semitones_of_step(step);
    // Step moves, weighted toward seconds: ±1 often, ±2 sometimes, larger moves for the one leap.
    const MOVES: [i32; 10] = [1, -1, 1, -1, 1, -1, 2, -2, 3, -3];
    for _ in 0..4000 {
        let tonic = low + (next() % (high - low + 1) as u64) as i32;
        let start = [0, 2, 4][(next() % 3) as usize];
        if !(low..=high).contains(&pitch(tonic, start)) {
            continue;
        }
        let mut steps = vec![start];
        let mut leaped = false;
        let mut ok = true;
        for i in 1..length {
            let last = *steps.last().expect("steps start with one note");
            let candidates: Vec<i32> = if i == length - 1 {
                // End on the tonic in the octave nearest the last note.
                vec![
                    7 * ((last as f32) / 7.0).round() as i32,
                    7 * (last.div_euclid(7)),
                    7 * (last.div_euclid(7) + 1),
                ]
            } else {
                vec![last + MOVES[(next() % MOVES.len() as u64) as usize]]
            };
            let pick = candidates.into_iter().find(|&step| {
                let jump = (pitch(tonic, step) - pitch(tonic, last)).abs();
                let trill = i >= 3 && step == steps[i - 2] && last == steps[i - 3];
                step != last
                    && !trill
                    && (low..=high).contains(&pitch(tonic, step))
                    && jump <= max_leap
                    && jump != 6
                    && (jump <= 4 || !leaped)
            });
            match pick {
                Some(step) => {
                    leaped |= (pitch(tonic, step) - pitch(tonic, last)).abs() > 4;
                    steps.push(step);
                }
                None => {
                    ok = false;
                    break;
                }
            }
        }
        // From four notes on, at least three different notes, so it is a tune and not a trill.
        let distinct = steps.iter().collect::<std::collections::BTreeSet<_>>().len();
        if ok && (length < 4 || distinct >= 3) {
            let notes = steps.iter().map(|&s| pitch(tonic, s)).collect();
            return Some(Melody { tonic, mode, steps, notes });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng(seed: u64) -> impl FnMut() -> u64 {
        let mut s = seed | 1;
        move || {
            s ^= s >> 12;
            s ^= s << 25;
            s ^= s >> 27;
            s.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33
        }
    }

    #[test]
    fn interval_names_round_trip() {
        for i in Interval::ALL {
            assert_eq!(i.short().parse::<Interval>(), Ok(i));
            assert_eq!(Interval::from_semitones(i.semitones()), Some(i));
        }
        assert_eq!(Interval::PerfectFifth.semitones(), 7);
        assert_eq!(Interval::Octave.long(), "octave");
        assert!("P9".parse::<Interval>().is_err());
        let set = IntervalSet::of(&[Interval::PerfectFifth, Interval::MajorSecond]);
        assert_eq!(set.names(), ["M2", "P5"]);
        assert_eq!(set.len(), 2);
        let parsed: IntervalSet = serde_json::from_str(r#"["M2","P5"]"#).unwrap();
        assert_eq!(parsed, set);
        assert!(serde_json::from_str::<IntervalSet>("[]").is_err());
        assert!(serde_json::from_str::<IntervalSet>(r#"["fifth"]"#).is_err());
    }

    #[test]
    fn scale_steps_cross_octaves() {
        assert_eq!(Mode::Major.semitones_of_step(7), 12);
        assert_eq!(Mode::Major.semitones_of_step(-1), -1);
        assert_eq!(Mode::Minor.semitones_of_step(2), 3);
        assert_eq!(Mode::Major.semitones_of_step(-3), -5);
        assert_eq!(degree_of_step(-1), 7);
        assert_eq!(degree_of_step(9), 3);
    }

    #[test]
    fn degrees_and_just_intonation() {
        let d: Degrees = serde_json::from_str("[1, 3, 5, 3, 1]").unwrap();
        assert_eq!(d.list(), [1, 3, 5, 3, 1]);
        assert!(serde_json::from_str::<Degrees>("[0]").is_err());
        assert!(serde_json::from_str::<Degrees>("[]").is_err());
        assert_eq!(just_cents(5), Some(702.0));
        assert_eq!(just_cents(9), None);
        // The just major third is 14 cents below the tempered one.
        assert!((just_cents(3).unwrap() - 400.0 + 13.7).abs() < 0.1);
    }

    #[test]
    fn cadence_is_one_four_five_one() {
        let c = cadence(48, Mode::Major);
        assert_eq!(c, vec![vec![48, 52, 55], vec![48, 53, 57], vec![47, 50, 55], vec![48, 52, 55]]);
        assert_eq!(Quality::Diminished.stack(), [0, 3, 6]);
        assert_eq!("augmented".parse::<Quality>(), Ok(Quality::Augmented));
    }

    #[test]
    fn melodies_stay_in_range_and_key_and_end_on_the_tonic() {
        let (low, high) = (45, 57); // A2–A3, the user's range
        for length in 3..=8 {
            for seed in 0..1000 {
                let rules = MelodyRules { length, max_leap: 7, mode: Mode::Major };
                let m = melody(low, high, rules, &mut rng(seed)).expect("an octave fits every length");
                assert_eq!(m.notes.len(), length);
                assert!(m.notes.iter().all(|n| (low..=high).contains(n)), "{m:?}");
                assert!([0, 2, 4].contains(&m.steps[0]), "{m:?}");
                assert_eq!(m.steps.last().unwrap().rem_euclid(7), 0, "{m:?}");
                let major = Mode::Major.steps();
                assert!(m.notes.iter().all(|n| major.contains(&(n - m.tonic).rem_euclid(12))), "{m:?}");
                let jumps: Vec<i32> = m.notes.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
                assert!(jumps.iter().all(|&j| (1..=7).contains(&j) && j != 6), "{m:?}");
                assert!(jumps.iter().filter(|&&j| j > 4).count() <= 1, "{m:?}");
                assert!(!m.notes.windows(4).any(|w| w[0] == w[2] && w[1] == w[3]), "trill: {m:?}");
            }
        }
    }

    #[test]
    fn melodies_vary_and_a_tiny_range_gives_none() {
        let a = melody(45, 57, MelodyRules::default(), &mut rng(1)).unwrap();
        let b = melody(45, 57, MelodyRules::default(), &mut rng(2)).unwrap();
        assert_ne!(a, b);
        assert_eq!(melody(45, 46, MelodyRules { length: 5, ..Default::default() }, &mut rng(3)), None);
        // The same seed gives the same melody.
        assert_eq!(melody(45, 57, MelodyRules::default(), &mut rng(1)).unwrap(), a);
    }
}
