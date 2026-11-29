//! A drill run: a series of call-and-response takes (pitch matching, scales or sirens) on targets
//! drawn from a range, with staged (or fixed) tolerance.

use crate::call_response::{Outcome, Take, TakeEvent, TakeResult};
use crate::def::{DrillDef, DrillKind, Params};
use crate::hold::LevelPoint;
use crate::task::Task;
use crate::theory::{Interval, MelodyRules, Mode, melody};
use crate::tolerance::Tolerance;
use vc_dsp::notes::PitchPoint;

/// Something the caller has to act on.
#[derive(Clone, Debug, PartialEq)]
pub enum DrillEvent {
    /// Take `index` (from 1) started.
    TakeStarted {
        index: u32,
        task: Task,
    },
    Take(TakeEvent),
    /// The staged tolerance moved; the next take uses this.
    ToleranceChanged(f32),
    /// All reps done.
    Finished,
}

/// A running drill.
#[derive(Debug)]
pub struct Drill {
    def: DrillDef,
    params: Params,
    output_delay_s: f64,
    tolerance: Tolerance,
    rng: u64,
    take: Option<Take>,
    results: Vec<TakeResult>,
    last_target: Option<i32>,
    /// Pitches of the singer's model takes to match instead of tones (pitch matching only).
    models: Vec<f32>,
    last_model: Option<u32>,
    last_interval: Option<Interval>,
}

impl Drill {
    /// `params` usually come from `def.defaults` or a plan block; `seed` makes the target order
    /// repeatable in tests; `output_delay_s` is the output's real delay (P1-09).
    pub fn new(def: DrillDef, params: Params, output_delay_s: f64, seed: u64) -> Self {
        Self {
            def,
            params,
            output_delay_s,
            tolerance: Tolerance::from_param(params.tolerance_cents),
            rng: seed | 1,
            take: None,
            results: Vec::new(),
            last_target: None,
            models: Vec::new(),
            last_model: None,
            last_interval: None,
        }
    }

    /// Pitch matching against the singer's own model takes (their sung pitches, MIDI) instead of
    /// tones from the range; each take picks one, never the same twice in a row when there are
    /// more. Ignored for other drill kinds.
    pub fn with_models(mut self, pitches: Vec<f32>) -> Self {
        self.models = pitches;
        self
    }

    pub fn def(&self) -> &DrillDef {
        &self.def
    }

    pub fn params(&self) -> &Params {
        &self.params
    }

    /// Tolerance the next take will use, cents.
    pub fn tolerance_cents(&self) -> f32 {
        self.tolerance.cents()
    }

    pub fn results(&self) -> &[TakeResult] {
        &self.results
    }

    /// The take in progress, if any.
    pub fn take(&self) -> Option<&Take> {
        self.take.as_ref()
    }

    pub fn is_finished(&self) -> bool {
        self.results.len() as u32 >= self.params.reps
    }

    /// Starts the next take at `now`. Does nothing while a take is running or when finished.
    pub fn next_take(&mut self, now: f64) -> Vec<DrillEvent> {
        if self.is_finished() || self.take.as_ref().is_some_and(|t| t.stage() != crate::Stage::Done) {
            return Vec::new();
        }
        let task = self.pick_task();
        // "Imagine first" lengthens the silence before the turn.
        let mut timing = self.def.timing;
        timing.gap_s += self.params.imagine_s.unwrap_or(0.0);
        let (take, events) =
            Take::start(timing, self.output_delay_s, task.clone(), self.tolerance.cents(), now);
        self.take = Some(take.with_hold(self.def.hold.clone()));
        let index = self.results.len() as u32 + 1;
        let mut out = vec![DrillEvent::TakeStarted { index, task }];
        out.extend(events.into_iter().map(DrillEvent::Take));
        out
    }

    pub fn push(&mut self, points: &[PitchPoint]) {
        if let Some(t) = &mut self.take {
            t.push(points);
        }
    }

    /// Feeds loudness frames (hisses and swells use them).
    pub fn push_levels(&mut self, levels: &[LevelPoint]) {
        if let Some(t) = &mut self.take {
            t.push_levels(levels);
        }
    }

    /// Advances to `now`; scores the take when its turn ends.
    pub fn tick(&mut self, now: f64) -> Vec<DrillEvent> {
        let Some(take) = &mut self.take else { return Vec::new() };
        let mut out = Vec::new();
        for e in take.tick(now) {
            let mut changed = None;
            if let TakeEvent::Scored(r) = &e {
                // Silence says nothing about tuning, so it does not move the ladder.
                if r.outcome != Outcome::Silent {
                    changed = self.tolerance.record(r.outcome == Outcome::Hit);
                }
                self.results.push(r.clone());
            }
            out.push(DrillEvent::Take(e));
            if let Some(c) = changed {
                out.push(DrillEvent::ToleranceChanged(c));
            }
        }
        if self.is_finished() && out.iter().any(|e| matches!(e, DrillEvent::Take(TakeEvent::Scored(_)))) {
            out.push(DrillEvent::Finished);
        }
        out
    }

    /// The next take's task. Pitch matching: a note in range. Scale: a starting note that keeps the
    /// pattern in range when it fits. Siren: from the bottom of the range to a top in its upper few
    /// semitones. Never the same note twice in a row when the range allows.
    fn pick_task(&mut self) -> Task {
        let (lo, hi) = (self.params.low.midi(), self.params.high.midi());
        match self.def.kind {
            DrillKind::PitchMatch if !self.models.is_empty() => {
                let n = self.models.len() as u32;
                let mut index = self.next_random() as u32 % n;
                if n > 1 && Some(index) == self.last_model {
                    index = (index + 1) % n;
                }
                self.last_model = Some(index);
                Task::Model { index, target: self.models[index as usize] }
            }
            DrillKind::PitchMatch => Task::Single { target: self.pick(lo, hi) as f32 },
            DrillKind::Scale => {
                let steps = &self.def.pattern.steps;
                let (down, up) =
                    (steps.iter().min().copied().unwrap_or(0), steps.iter().max().copied().unwrap_or(0));
                let (from, to) = (lo - down.min(0), hi - up.max(0));
                let start = if from <= to { self.pick(from, to) } else { lo - down.min(0) };
                let steps = self.def.pattern.steps.clone();
                Task::Scale { notes: steps.iter().map(|s| (start + s) as f32).collect() }
            }
            DrillKind::Siren => {
                let top = self.pick((lo + 5).max(hi - 4), hi);
                Task::Siren { low: lo as f32, top: top as f32 }
            }
            DrillKind::Sustain => Task::Sustain { target: self.pick(lo, hi) as f32 },
            DrillKind::Messa => Task::Messa { target: self.pick(lo, hi) as f32 },
            DrillKind::VowelLadder => Task::Vowels {
                target: self.pick(lo, hi) as f32,
                vowels: self.def.hold.vowels.clone(),
                each_s: self.def.hold.vowel_s.unwrap_or(1.5),
            },
            DrillKind::IntervalEcho | DrillKind::IntervalSing => self.pick_interval(lo, hi),
            DrillKind::Drone => {
                // A tonic that keeps every degree in range when it can.
                let steps: Vec<i32> = self
                    .params
                    .drone_degrees()
                    .iter()
                    .map(|d| Mode::Major.semitones_of_step(d - 1))
                    .collect();
                let (down, up) = (*steps.iter().min().unwrap_or(&0), *steps.iter().max().unwrap_or(&0));
                let (from, to) = (lo - down.min(0), hi - up.max(0));
                let tonic = if from <= to { self.pick(from, to) } else { lo };
                Task::Drone {
                    tonic: tonic as f32,
                    notes: steps.iter().map(|s| (tonic + s) as f32).collect(),
                    note_s: self.def.pattern.note_s.unwrap_or(0.6),
                }
            }
            DrillKind::MelodyEcho => {
                let rules = MelodyRules {
                    length: self.params.melody_length() as usize,
                    max_leap: self.params.melody_max_leap() as i32,
                    mode: Mode::Major,
                };
                let note_s = self.def.pattern.note_s.unwrap_or(0.55);
                let mut next = || self.next_random();
                match melody(lo, hi, rules, &mut next) {
                    Some(m) => {
                        let n = m.notes.len() as u32;
                        Task::Melody { notes: m.notes.iter().map(|&x| x as f32).collect(), note_s, heard: n }
                    }
                    // The range is too small for the melody: a step up and back instead.
                    None => Task::Melody {
                        notes: vec![lo as f32, (lo + 2).min(hi) as f32, lo as f32],
                        note_s,
                        heard: 3,
                    },
                }
            }
            DrillKind::Hiss => {
                let sounds = &self.def.hold.sounds;
                let sound = sounds
                    .get(self.results.len() % sounds.len().max(1))
                    .cloned()
                    .unwrap_or_else(|| "s".into());
                Task::Hiss { sound }
            }
        }
    }

    /// An interval take: an interval from the set (never the previous one when there are more) and
    /// a direction, on a first note that keeps both notes in range. Intervals wider than the range
    /// are skipped; when none fits, the smallest is used from the bottom of the range.
    fn pick_interval(&mut self, lo: i32, hi: i32) -> Task {
        let set = self.params.interval_set();
        let dirs = self.params.directions().list();
        let fits: Vec<Interval> = set.list().into_iter().filter(|i| i.semitones() <= hi - lo).collect();
        let pool = if fits.is_empty() { set.list().into_iter().take(1).collect() } else { fits };
        let mut i = pool[(self.next_random() % pool.len() as u64) as usize];
        if pool.len() > 1 && Some(i) == self.last_interval {
            let k = pool.iter().position(|x| *x == i).unwrap_or(0);
            i = pool[(k + 1 + (self.next_random() % (pool.len() as u64 - 1)) as usize) % pool.len()];
        }
        self.last_interval = Some(i);
        let dir = dirs[(self.next_random() % dirs.len() as u64) as usize];
        let semis = i.semitones() * dir.sign();
        // First notes that keep the second in range.
        let (from, to) = if semis > 0 { (lo, hi - semis) } else { (lo - semis, hi) };
        let first = if from <= to { self.pick(from, to) } else { lo };
        let note_s = self.def.pattern.note_s.unwrap_or(0.8);
        let heard = if self.def.kind == DrillKind::IntervalSing { 1 } else { 2 };
        Task::Melody { notes: vec![first as f32, (first + semis) as f32], note_s, heard }
    }

    /// A random whole note in `lo..=hi`, never the previous one (when the range allows).
    fn pick(&mut self, lo: i32, hi: i32) -> i32 {
        let span = (hi - lo + 1).max(1) as u64;
        loop {
            let m = lo + (self.next_random() % span) as i32;
            if span == 1 || Some(m) != self.last_target {
                self.last_target = Some(m);
                return m;
            }
        }
    }

    /// xorshift64*
    fn next_random(&mut self) -> u64 {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33
    }
}
