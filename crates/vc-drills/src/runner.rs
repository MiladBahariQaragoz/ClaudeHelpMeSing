//! A drill run: a series of call-and-response takes (pitch matching, scales or sirens) on targets
//! drawn from a range, with staged (or fixed) tolerance.

use crate::call_response::{Outcome, Take, TakeEvent, TakeResult};
use crate::def::{DrillDef, DrillKind, Params};
use crate::hold::LevelPoint;
use crate::task::Task;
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
        let (take, events) =
            Take::start(self.def.timing, self.output_delay_s, task.clone(), self.tolerance.cents(), now);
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
