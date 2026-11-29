//! The call-and-response take: listen → gap → sing → result.
//!
//! Laptop speakers leak into the laptop mic about as loud as the voice (spike S4), so the reference
//! and the singing never overlap: the tone plays, a gap lets it die away, then the singer's turn.
//!
//! The machine has no clock or audio of its own. The caller passes the time (seconds on the capture
//! clock) to [`Take::tick`], feeds pitch points with [`Take::push`], and plays the tone when asked.

use crate::def::Timing;
use crate::score::{ScaleScore, SirenScore, score_scale, score_siren};
use crate::task::{Task, Tone};
use vc_dsp::notes::{PitchPoint, Segmentation, SungNote, segment};

/// Pitch points are 10 ms apart (the live tracker's hop).
pub const HOP_S: f64 = 0.01;
/// The singing turn ends early once a note at least this long was held ...
const EARLY_END_NOTE_S: f64 = 0.6;
/// ... and the voice has then been silent this long.
const EARLY_END_SILENCE_S: f64 = 0.6;
/// A siren turn ends early after this much voicing ...
const SIREN_EARLY_VOICED_S: f64 = 1.0;
/// ... once the voice has been silent this long (sirens have short breath-like cut-outs).
const SIREN_EARLY_SILENCE_S: f64 = 0.8;

/// Where a take is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The reference tone is playing.
    Listen,
    /// Silence before the singer's turn.
    Gap,
    /// The singer's turn.
    Sing,
    /// Scored; nothing more happens.
    Done,
}

/// What the singer did in the singing window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    /// Held the note within tolerance (scale: every note; siren: reached the top band).
    Hit,
    /// Sang, but outside tolerance (scale: some notes off or missing; siren: fell short of the top).
    Miss,
    /// Sang, but never held a steady pitch (slid around). Not used for sirens.
    NoSteadyNote,
    /// No voice heard.
    Silent,
}

/// Drill-specific scoring of a take.
#[derive(Clone, Debug, PartialEq)]
pub enum Detail {
    /// Pitch matching: `note` and `cents_error` say it all.
    Single,
    Scale(ScaleScore),
    Siren(SirenScore),
}

/// Result of one take.
#[derive(Clone, Debug, PartialEq)]
pub struct TakeResult {
    /// The note the take is named after ([`Task::main_target`]).
    pub target_midi: f32,
    pub task: Task,
    pub tolerance_cents: f32,
    pub outcome: Outcome,
    /// Pitch matching: the scored note, the longest held note of the turn. `None` for scales and
    /// sirens (see `detail`).
    pub note: Option<SungNote>,
    /// Pitch matching: the scored note against the target. Scale: median error of the matched
    /// notes. Siren: highest pitch reached against the top (negative = fell short). Cents.
    pub cents_error: Option<f32>,
    /// Seconds with a pitch in the singing window.
    pub voiced_s: f32,
    /// Everything found in the singing window, for logging and cues.
    pub segmentation: Segmentation,
    pub detail: Detail,
}

/// Something the caller has to act on.
#[derive(Clone, Debug, PartialEq)]
pub enum TakeEvent {
    /// Play the reference now (tone times are relative to now).
    Play(Vec<Tone>),
    Stage(Stage),
    Scored(TakeResult),
}

/// One call-and-response take.
#[derive(Clone, Debug)]
pub struct Take {
    timing: Timing,
    /// Extra wait for the sound to actually leave the speaker (Bluetooth: ~0.2 s).
    output_delay_s: f64,
    task: Task,
    tolerance_cents: f32,
    stage: Stage,
    started: f64,
    points: Vec<PitchPoint>,
}

impl Take {
    /// Starts a take at time `now`: the reference plays immediately.
    pub fn start(
        timing: Timing,
        output_delay_s: f64,
        task: Task,
        tolerance_cents: f32,
        now: f64,
    ) -> (Self, Vec<TakeEvent>) {
        let events = vec![TakeEvent::Play(task.reference(timing.listen_s)), TakeEvent::Stage(Stage::Listen)];
        let take = Self {
            timing,
            output_delay_s,
            task,
            tolerance_cents,
            stage: Stage::Listen,
            started: now,
            points: Vec::new(),
        };
        (take, events)
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    pub fn target_midi(&self) -> f32 {
        self.task.main_target()
    }

    pub fn task(&self) -> &Task {
        &self.task
    }

    /// When the take (and its reference tone) started, seconds.
    pub fn started(&self) -> f64 {
        self.started
    }

    /// Output delay the singing window was shifted by, seconds.
    pub fn output_delay_s(&self) -> f64 {
        self.output_delay_s
    }

    /// Gap between the tone and the singing turn, seconds.
    pub fn gap_s(&self) -> f64 {
        f64::from(self.timing.gap_s)
    }

    /// Tolerance this take is scored with, cents.
    pub fn tolerance_cents(&self) -> f32 {
        self.tolerance_cents
    }

    /// When the singer's turn starts and ends at the latest.
    pub fn sing_window(&self) -> (f64, f64) {
        let t = self.timing;
        let start = self.started + self.output_delay_s + f64::from(t.listen_s + t.gap_s);
        (start, start + f64::from(t.sing_s))
    }

    /// Feeds pitch points. Only points inside the singing window are kept, so the reference tone
    /// leaking into the mic is never scored.
    pub fn push(&mut self, points: &[PitchPoint]) {
        let (from, to) = self.sing_window();
        self.points.extend(points.iter().filter(|p| p.t >= from && p.t < to));
    }

    /// Advances to time `now`.
    pub fn tick(&mut self, now: f64) -> Vec<TakeEvent> {
        let mut events = Vec::new();
        let (sing_from, sing_to) = self.sing_window();
        let gap_from = sing_from - f64::from(self.timing.gap_s);
        if self.stage == Stage::Listen && now >= gap_from {
            self.stage = Stage::Gap;
            events.push(TakeEvent::Stage(Stage::Gap));
        }
        if self.stage == Stage::Gap && now >= sing_from {
            self.stage = Stage::Sing;
            events.push(TakeEvent::Stage(Stage::Sing));
        }
        if self.stage == Stage::Sing && (now >= sing_to || self.finished_early(now)) {
            self.stage = Stage::Done;
            events.push(TakeEvent::Stage(Stage::Done));
            events.push(TakeEvent::Scored(self.score()));
        }
        events
    }

    /// The singer has done what was asked and stopped: held a note (pitch matching), sung as
    /// many notes as the pattern has (scale), or sung a siren (siren).
    fn finished_early(&self, now: f64) -> bool {
        let Some(last) = self.points.iter().rev().find(|p| p.midi.is_some()).map(|p| p.t) else {
            return false;
        };
        let silent = now - last;
        match &self.task {
            Task::Single { .. } | Task::Model { .. } => {
                silent >= EARLY_END_SILENCE_S
                    && segment(&self.points, HOP_S).notes.iter().any(|n| n.duration_s() >= EARLY_END_NOTE_S)
            }
            Task::Scale { notes } => {
                silent >= EARLY_END_SILENCE_S && segment(&self.points, HOP_S).notes.len() >= notes.len()
            }
            Task::Siren { .. } => {
                let voiced = self.points.iter().filter(|p| p.midi.is_some()).count() as f64 * HOP_S;
                silent >= SIREN_EARLY_SILENCE_S && voiced >= SIREN_EARLY_VOICED_S
            }
        }
    }

    fn score(&self) -> TakeResult {
        let segmentation = segment(&self.points, HOP_S);
        let voiced_s = self.points.iter().filter(|p| p.midi.is_some()).count() as f32 * HOP_S as f32;
        let tol = self.tolerance_cents;
        let sang = voiced_s >= 0.2;
        let (outcome, note, cents_error, detail) = match &self.task {
            Task::Single { target } | Task::Model { target, .. } => {
                let note = segmentation
                    .notes
                    .iter()
                    .copied()
                    .max_by(|a, b| a.duration_s().total_cmp(&b.duration_s()));
                let cents_error = note.map(|n| n.cents_error(*target));
                let outcome = match cents_error {
                    Some(c) if c.abs() <= tol => Outcome::Hit,
                    Some(_) => Outcome::Miss,
                    None if sang => Outcome::NoSteadyNote,
                    None => Outcome::Silent,
                };
                (outcome, note, cents_error, Detail::Single)
            }
            Task::Scale { notes } => {
                let s = score_scale(notes, &segmentation.notes, tol);
                let mut errs: Vec<f32> = s.notes.iter().filter_map(|n| n.cents_error).collect();
                errs.sort_by(f32::total_cmp);
                let outcome = if s.hits() == notes.len() {
                    Outcome::Hit
                } else if !errs.is_empty() {
                    Outcome::Miss
                } else if sang {
                    Outcome::NoSteadyNote
                } else {
                    Outcome::Silent
                };
                (outcome, None, errs.get(errs.len() / 2).copied(), Detail::Scale(s))
            }
            Task::Siren { top, .. } => {
                let s = score_siren(&self.points, *top, tol, HOP_S);
                let outcome = match (sang, s.reached) {
                    (false, _) => Outcome::Silent,
                    (true, true) => Outcome::Hit,
                    (true, false) => Outcome::Miss,
                };
                let err = s.high_midi.filter(|_| sang).map(|h| (h - top) * 100.0);
                (outcome, None, err, Detail::Siren(s))
            }
        };
        TakeResult {
            target_midi: self.task.main_target(),
            task: self.task.clone(),
            tolerance_cents: tol,
            outcome,
            note,
            cents_error,
            voiced_s,
            segmentation,
            detail,
        }
    }
}
