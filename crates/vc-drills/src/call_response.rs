//! The call-and-response take: listen → gap → sing → result.
//!
//! Laptop speakers leak into the laptop mic about as loud as the voice (spike S4), so the reference
//! and the singing never overlap: the tone plays, a gap lets it die away, then the singer's turn.
//!
//! The machine has no clock or audio of its own. The caller passes the time (seconds on the capture
//! clock) to [`Take::tick`], feeds pitch points with [`Take::push`], and plays the tone when asked.

use crate::def::Timing;
use vc_dsp::notes::{PitchPoint, Segmentation, SungNote, segment};

/// Pitch points are 10 ms apart (the live tracker's hop).
pub const HOP_S: f64 = 0.01;
/// The singing turn ends early once a note at least this long was held ...
const EARLY_END_NOTE_S: f64 = 0.6;
/// ... and the voice has then been silent this long.
const EARLY_END_SILENCE_S: f64 = 0.6;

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
    /// Held a note within tolerance.
    Hit,
    /// Held a note outside tolerance.
    Miss,
    /// Sang, but never held a steady pitch (slid around).
    NoSteadyNote,
    /// No voice heard.
    Silent,
}

/// Result of one take.
#[derive(Clone, Debug, PartialEq)]
pub struct TakeResult {
    pub target_midi: f32,
    pub tolerance_cents: f32,
    pub outcome: Outcome,
    /// The note that was scored: the longest held note of the turn.
    pub note: Option<SungNote>,
    /// Cents from the target (positive = sharp).
    pub cents_error: Option<f32>,
    /// Seconds with a pitch in the singing window.
    pub voiced_s: f32,
    /// Everything found in the singing window, for logging and cues.
    pub segmentation: Segmentation,
}

/// Something the caller has to act on.
#[derive(Clone, Debug, PartialEq)]
pub enum TakeEvent {
    /// Play the reference now, for this long.
    PlayTone {
        midi: f32,
        dur_s: f32,
    },
    Stage(Stage),
    Scored(TakeResult),
}

/// One call-and-response take.
#[derive(Clone, Debug)]
pub struct Take {
    timing: Timing,
    /// Extra wait for the sound to actually leave the speaker (Bluetooth: ~0.2 s).
    output_delay_s: f64,
    target_midi: f32,
    tolerance_cents: f32,
    stage: Stage,
    started: f64,
    points: Vec<PitchPoint>,
}

impl Take {
    /// Starts a take at time `now`: the tone plays immediately.
    pub fn start(
        timing: Timing,
        output_delay_s: f64,
        target_midi: f32,
        tolerance_cents: f32,
        now: f64,
    ) -> (Self, Vec<TakeEvent>) {
        let take = Self {
            timing,
            output_delay_s,
            target_midi,
            tolerance_cents,
            stage: Stage::Listen,
            started: now,
            points: Vec::new(),
        };
        let events = vec![
            TakeEvent::PlayTone { midi: target_midi, dur_s: timing.listen_s },
            TakeEvent::Stage(Stage::Listen),
        ];
        (take, events)
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    pub fn target_midi(&self) -> f32 {
        self.target_midi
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

    /// A note was held long enough and the singer has stopped.
    fn finished_early(&self, now: f64) -> bool {
        let last_voiced = self.points.iter().rev().find(|p| p.midi.is_some()).map(|p| p.t);
        match last_voiced {
            Some(t) if now - t >= EARLY_END_SILENCE_S => {
                segment(&self.points, HOP_S).notes.iter().any(|n| n.duration_s() >= EARLY_END_NOTE_S)
            }
            _ => false,
        }
    }

    fn score(&self) -> TakeResult {
        let segmentation = segment(&self.points, HOP_S);
        let voiced_s = self.points.iter().filter(|p| p.midi.is_some()).count() as f32 * HOP_S as f32;
        let note =
            segmentation.notes.iter().copied().max_by(|a, b| a.duration_s().total_cmp(&b.duration_s()));
        let cents_error = note.map(|n| n.cents_error(self.target_midi));
        let outcome = match cents_error {
            Some(c) if c.abs() <= self.tolerance_cents => Outcome::Hit,
            Some(_) => Outcome::Miss,
            None if voiced_s >= 0.2 => Outcome::NoSteadyNote,
            None => Outcome::Silent,
        };
        TakeResult {
            target_midi: self.target_midi,
            tolerance_cents: self.tolerance_cents,
            outcome,
            note,
            cents_error,
            voiced_s,
            segmentation,
        }
    }
}
