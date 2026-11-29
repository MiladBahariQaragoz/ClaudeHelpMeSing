//! Listening quiz (P5-08, research section 5): a trial plays a stimulus and the singer names it.
//! Three families: interval names (two notes), chord quality (one chord) and scale degrees (a
//! cadence sets the key, then one note).
//!
//! The answer set grows like a staircase: it starts with the easiest contrast and adds the next
//! answer in a fixed order when the last eight trials on the current set were at least 80% right,
//! and drops the newest one when they fell below 50%. That keeps accuracy near 70–80%, and each
//! trial logs the set it was asked with, so accuracy is only compared within the same set.

use crate::task::{Shape, Tone};
use crate::theory::{Interval, Mode, Quality, cadence};

/// Notes of a quiz stimulus, seconds.
pub const NOTE_S: f32 = 0.8;
pub const CHORD_S: f32 = 1.4;
pub const CADENCE_CHORD_S: f32 = 0.6;
/// Silence between the cadence and the note to name.
pub const CADENCE_GAP_S: f32 = 0.4;
/// Trials judged when deciding whether to grow or shrink the answer set.
const WINDOW: usize = 8;
const GROW_AT: f32 = 0.8;
const SHRINK_BELOW: f32 = 0.5;

/// A quiz family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    IntervalNames,
    ChordQuality,
    ScaleDegrees,
}

impl Family {
    pub const ALL: [Family; 3] = [Family::IntervalNames, Family::ChordQuality, Family::ScaleDegrees];

    /// Drill id, as used in plans and logs.
    pub fn id(self) -> &'static str {
        match self {
            Family::IntervalNames => "interval-names",
            Family::ChordQuality => "chord-quality",
            Family::ScaleDegrees => "scale-degrees",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Family::IntervalNames => "Name the interval",
            Family::ChordQuality => "Chord quality",
            Family::ScaleDegrees => "Scale degrees",
        }
    }

    pub fn question(self) -> &'static str {
        match self {
            Family::IntervalNames => "Which interval was that?",
            Family::ChordQuality => "Which kind of chord was that?",
            Family::ScaleDegrees => "Which degree of the key was the last note?",
        }
    }

    /// Every answer, in the order they are added to the set (easiest contrast first).
    pub fn ladder(self) -> Vec<Answer> {
        match self {
            Family::IntervalNames => [
                Interval::PerfectFifth,
                Interval::MajorSecond,
                Interval::Octave,
                Interval::MajorThird,
                Interval::PerfectFourth,
                Interval::MinorThird,
                Interval::MajorSixth,
                Interval::MinorSecond,
                Interval::MinorSeventh,
                Interval::MinorSixth,
                Interval::MajorSeventh,
                Interval::Tritone,
            ]
            .map(Answer::Interval)
            .to_vec(),
            Family::ChordQuality => Quality::ALL.map(Answer::Quality).to_vec(),
            Family::ScaleDegrees => [1, 5, 3, 4, 2, 6, 7].map(Answer::Degree).to_vec(),
        }
    }

    /// Answers the set starts with.
    pub fn start_size(self) -> usize {
        2
    }

    /// Typical time per question: the stimulus, answering and the pause after it, seconds.
    pub fn trial_s(self) -> f32 {
        let stimulus = match self {
            Family::IntervalNames => 2.0 * NOTE_S,
            Family::ChordQuality => CHORD_S,
            Family::ScaleDegrees => 4.0 * CADENCE_CHORD_S + CADENCE_GAP_S + NOTE_S + 0.2,
        };
        stimulus + 3.0
    }

    /// The answer of this family with short form `key` (`P5`, `minor`, `5`).
    pub fn answer(self, key: &str) -> Option<Answer> {
        self.ladder().into_iter().find(|a| a.key() == key)
    }
}

/// One possible answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Answer {
    Interval(Interval),
    Quality(Quality),
    /// Major-scale degree 1–7.
    Degree(i32),
}

impl Answer {
    /// Short form for logs and keys: `P5`, `minor`, `5`.
    pub fn key(self) -> String {
        match self {
            Answer::Interval(i) => i.short().into(),
            Answer::Quality(q) => q.as_str().into(),
            Answer::Degree(d) => d.to_string(),
        }
    }

    /// Button text.
    pub fn label(self) -> String {
        match self {
            Answer::Interval(i) => i.long().into(),
            Answer::Quality(q) => q.as_str().into(),
            Answer::Degree(d) => format!("degree {d}"),
        }
    }
}

/// One asked question.
#[derive(Clone, Debug, PartialEq)]
pub struct Trial {
    pub asked: Answer,
    /// Lowest note of the stimulus (interval: first note; chord: root; degrees: tonic), MIDI.
    pub base_midi: i32,
    /// The answers offered.
    pub set: Vec<Answer>,
    /// What to play, from the start of the trial.
    pub tones: Vec<Tone>,
}

impl Trial {
    /// When the stimulus has finished playing, seconds from its start.
    pub fn length_s(&self) -> f32 {
        self.tones.iter().map(|t| t.start_s + t.dur_s).fold(0.0, f32::max)
    }
}

/// An answered trial.
#[derive(Clone, Debug, PartialEq)]
pub struct Answered {
    pub trial: Trial,
    pub answered: Answer,
}

impl Answered {
    pub fn correct(&self) -> bool {
        self.trial.asked == self.answered
    }
}

/// A running quiz.
#[derive(Clone, Debug)]
pub struct Quiz {
    pub family: Family,
    low: i32,
    high: i32,
    trials: u32,
    set_size: usize,
    /// Trials answered since the set last changed.
    since_change: usize,
    rng: u64,
    pending: Option<Trial>,
    pub answered: Vec<Answered>,
    /// A fixed answer set (a plan asked for these): it never grows or shrinks.
    fixed: Option<Vec<Answer>>,
}

impl Quiz {
    /// A quiz of `trials` questions on notes between `low` and `high` (MIDI).
    pub fn new(family: Family, low: i32, high: i32, trials: u32, seed: u64) -> Self {
        Quiz {
            family,
            low: low.min(high),
            high: high.max(low),
            trials: trials.max(1),
            set_size: family.start_size(),
            since_change: 0,
            rng: seed | 1,
            pending: None,
            answered: Vec::new(),
            fixed: None,
        }
    }

    /// Asks only `answers` (at least two of this family), with no growing or shrinking.
    pub fn with_answers(mut self, answers: Vec<Answer>) -> Self {
        if answers.len() >= 2 {
            self.fixed = Some(answers);
        }
        self
    }

    /// The answer set is fixed by a plan.
    pub fn is_fixed(&self) -> bool {
        self.fixed.is_some()
    }

    pub fn is_done(&self) -> bool {
        self.answered.len() as u32 >= self.trials
    }

    /// The answers offered now.
    pub fn set(&self) -> Vec<Answer> {
        if let Some(f) = &self.fixed {
            return f.clone();
        }
        self.family.ladder().into_iter().take(self.set_size).collect()
    }

    /// Share answered right, 0–1 (`None` before the first answer).
    pub fn accuracy(&self) -> Option<f32> {
        (!self.answered.is_empty())
            .then(|| self.answered.iter().filter(|a| a.correct()).count() as f32 / self.answered.len() as f32)
    }

    /// The current question (made once, then the same until it is answered).
    pub fn trial(&mut self) -> Option<&Trial> {
        if self.is_done() {
            return None;
        }
        if self.pending.is_none() {
            let set = self.set();
            let asked = set[(self.next() % set.len() as u64) as usize];
            self.pending = Some(self.make(asked, set));
        }
        self.pending.as_ref()
    }

    /// Answers the current question; returns whether it was right.
    pub fn answer(&mut self, answer: Answer) -> Option<bool> {
        let trial = self.pending.take()?;
        let a = Answered { trial, answered: answer };
        let right = a.correct();
        self.answered.push(a);
        self.since_change += 1;
        if self.since_change >= WINDOW && self.fixed.is_none() {
            let last = &self.answered[self.answered.len() - WINDOW..];
            let acc = last.iter().filter(|a| a.correct()).count() as f32 / WINDOW as f32;
            let max = self.family.ladder().len();
            if acc >= GROW_AT && self.set_size < max {
                self.set_size += 1;
                self.since_change = 0;
            } else if acc < SHRINK_BELOW && self.set_size > self.family.start_size() {
                self.set_size -= 1;
                self.since_change = 0;
            }
        }
        Some(right)
    }

    fn make(&mut self, asked: Answer, set: Vec<Answer>) -> Trial {
        let (lo, hi) = (self.low, self.high);
        let mut pick = |from: i32, to: i32| {
            if from >= to { from } else { from + (self.next() % (to - from + 1) as u64) as i32 }
        };
        let steady =
            |m: i32, start_s: f32, dur_s: f32| Tone { start_s, dur_s, shape: Shape::Steady(m as f32) };
        let (base_midi, tones) = match asked {
            Answer::Interval(i) => {
                let first = pick(lo, (hi - i.semitones()).max(lo));
                (first, vec![steady(first, 0.0, NOTE_S), steady(first + i.semitones(), NOTE_S, NOTE_S)])
            }
            Answer::Quality(q) => {
                let root = pick(lo, (hi - 8).max(lo));
                (
                    root,
                    vec![Tone {
                        start_s: 0.0,
                        dur_s: CHORD_S,
                        shape: Shape::chord(&q.stack().map(|s| root + s)),
                    }],
                )
            }
            Answer::Degree(d) => {
                let tonic = pick(lo, (hi - 11).max(lo));
                let mut tones: Vec<Tone> = cadence(tonic, Mode::Major)
                    .iter()
                    .enumerate()
                    .map(|(k, c)| Tone {
                        start_s: k as f32 * CADENCE_CHORD_S,
                        dur_s: CADENCE_CHORD_S,
                        shape: Shape::chord(c),
                    })
                    .collect();
                let at = 4.0 * CADENCE_CHORD_S + CADENCE_GAP_S;
                tones.push(steady(tonic + Mode::Major.semitones_of_step(d - 1), at, NOTE_S + 0.2));
                (tonic, tones)
            }
        };
        Trial { asked, base_midi, set, tones }
    }

    /// xorshift64*
    fn next(&mut self) -> u64 {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A listener who is right on everything except `confused` pairs, where they pick at random.
    fn listen(q: &mut Quiz, confused: &[(Answer, Answer)], coin: &mut impl FnMut() -> bool) -> Answer {
        let t = q.trial().unwrap().clone();
        for &(a, b) in confused {
            if (t.asked == a || t.asked == b) && t.set.contains(&a) && t.set.contains(&b) {
                return if coin() { a } else { b };
            }
        }
        t.asked
    }

    fn coin(seed: u64) -> impl FnMut() -> bool {
        let mut s = seed | 1;
        move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s & 1 == 0
        }
    }

    #[test]
    fn a_perfect_listener_climbs_the_whole_ladder() {
        let mut q = Quiz::new(Family::ChordQuality, 45, 57, 40, 1);
        let mut c = coin(3);
        while !q.is_done() {
            let a = listen(&mut q, &[], &mut c);
            assert_eq!(q.answer(a), Some(true));
        }
        assert_eq!(q.set().len(), 4);
        assert_eq!(q.accuracy(), Some(1.0));
    }

    #[test]
    fn a_listener_who_mixes_up_thirds_stays_near_the_confusion() {
        let m3 = Answer::Interval(Interval::MinorThird);
        let maj3 = Answer::Interval(Interval::MajorThird);
        let mut q = Quiz::new(Family::IntervalNames, 45, 57, 120, 7);
        let mut c = coin(11);
        while !q.is_done() {
            let a = listen(&mut q, &[(m3, maj3)], &mut c);
            q.answer(a);
        }
        let set = q.set();
        assert!(set.contains(&m3) && set.contains(&maj3), "{set:?}");
        // Once both thirds are in, accuracy over the last trials sits where the confusion puts it:
        // about half of the third trials are wrong.
        let last: Vec<&Answered> = q.answered.iter().rev().take(40).collect();
        let acc = last.iter().filter(|a| a.correct()).count() as f32 / last.len() as f32;
        assert!((0.6..=0.95).contains(&acc), "{acc}");
    }

    #[test]
    fn stimuli_fit_the_range_and_take_their_time() {
        for family in Family::ALL {
            let mut q = Quiz::new(family, 45, 57, 30, 5);
            while let Some(t) = q.trial().cloned() {
                assert!(t.set.contains(&t.asked));
                assert!(t.length_s() > 1.0, "{family:?}");
                q.answer(t.asked);
            }
        }
        let mut q = Quiz::new(Family::ScaleDegrees, 45, 57, 1, 2);
        let t = q.trial().unwrap().clone();
        assert_eq!(t.tones.len(), 5);
        assert!((t.length_s() - (4.0 * CADENCE_CHORD_S + CADENCE_GAP_S + NOTE_S + 0.2)).abs() < 1e-5);
        assert_eq!(Family::from_id("chord-quality"), Some(Family::ChordQuality));
        assert_eq!(Answer::Degree(5).key(), "5");
        assert_eq!(Family::IntervalNames.answer("m3"), Some(Answer::Interval(Interval::MinorThird)));
        assert_eq!(Family::ChordQuality.answer("m3"), None);
    }

    #[test]
    fn a_fixed_set_never_changes() {
        let set = vec![Answer::Interval(Interval::MinorThird), Answer::Interval(Interval::MajorThird)];
        let mut q = Quiz::new(Family::IntervalNames, 45, 57, 30, 4).with_answers(set.clone());
        while let Some(t) = q.trial().cloned() {
            assert_eq!(t.set, set);
            q.answer(t.asked);
        }
        assert_eq!(q.set(), set);
    }
}
