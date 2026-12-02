//! The call-and-response take: listen → gap → sing → result.
//!
//! Laptop speakers leak into the laptop mic about as loud as the voice (spike S4), so the reference
//! and the singing never overlap: the tone plays, a gap lets it die away, then the singer's turn.
//!
//! The machine has no clock or audio of its own. The caller passes the time (seconds on the capture
//! clock) to [`Take::tick`], feeds pitch points with [`Take::push`], and plays the tone when asked.

use crate::def::{Hold, Timing};
use crate::hold::{
    HissScore, LevelPoint, MessaScore, SustainScore, VowelScore, longest_note, score_hiss, score_messa,
    score_sustain, score_vowels,
};
use crate::phrase::{PhraseScore, score_phrase};
use crate::score::{
    DroneScore, MelodyScore, ScaleScore, SirenScore, score_drone, score_melody, score_scale, score_siren,
};
use crate::task::{Shape, Task, Tone};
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
    /// Interval and melody drills: notes, steps between them, and where the singer started.
    Melody(MelodyScore),
    /// Scale degrees against a drone (boxed: it is the largest).
    Drone(Box<DroneScore>),
    Siren(SirenScore),
    Sustain(SustainScore),
    Hiss(HissScore),
    /// `None` when nothing was voiced.
    Vowels(Option<VowelScore>),
    /// `None` with under a second of voice.
    Messa(Option<MessaScore>),
    /// A free phrase: no notes to score against.
    Phrase(PhraseScore),
    /// One take of a contrast set: the held note, as for a sustain.
    Contrast(SustainScore),
    /// An imitation, lined up with its reference (`None`: nothing sung).
    Imitate(Option<Box<crate::imitate::ImitateScore>>),
}

impl Detail {
    /// The note-by-note score of a take that has a pattern: scales, melodies and drone takes.
    pub fn pattern(&self) -> Option<&ScaleScore> {
        match self {
            Detail::Scale(s) => Some(s),
            Detail::Melody(m) => Some(&m.scale),
            Detail::Drone(d) => Some(&d.melody.scale),
            _ => None,
        }
    }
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
    /// Sing-along takes: the mic heard the reference while it played alone, so the turn, sung
    /// over it, cannot be trusted (the echo canceller has not learned the room, or it is off).
    pub leak: bool,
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
    /// Battery drill settings.
    hold: Hold,
    /// Loudness frames from the start of the take (the gap's give the room level for hisses).
    levels: Vec<LevelPoint>,
    /// Drone takes: pitch points of the gap, where only the drone plays (the leak check).
    gap_points: Vec<PitchPoint>,
    /// Sing along: the reference plays again during the turn.
    along: bool,
    /// Sing-along takes: pitch points while the reference plays alone (the leak check).
    listen_points: Vec<PitchPoint>,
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
        let timing = task.timing(timing);
        let events = vec![TakeEvent::Play(task.tones(timing)), TakeEvent::Stage(Stage::Listen)];
        let take = Self {
            timing,
            output_delay_s,
            task,
            tolerance_cents,
            stage: Stage::Listen,
            started: now,
            points: Vec::new(),
            hold: Hold::default(),
            levels: Vec::new(),
            gap_points: Vec::new(),
            along: false,
            listen_points: Vec::new(),
        };
        (take, events)
    }

    /// The battery settings of the drill (`[hold]` in its file).
    pub fn with_hold(mut self, hold: Hold) -> Self {
        self.hold = hold;
        self
    }

    /// Sing along: the reference plays again from the start of the turn ([`Take::unison_tones`]),
    /// and the reference's first playing is checked for leaking into the mic.
    pub fn with_along(mut self, on: bool) -> Self {
        self.along = on && !self.unison_tones().is_empty();
        self
    }

    pub fn along(&self) -> bool {
        self.along
    }

    /// The reference again, placed at the start of the turn (times relative to the take's start):
    /// a melody plays all of its notes. Empty for takes without a pitched reference.
    pub fn unison_tones(&self) -> Vec<Tone> {
        let t = self.timing;
        let at = t.listen_s + t.gap_s;
        let tones = match &self.task {
            Task::Melody { notes, note_s, .. } => notes
                .iter()
                .enumerate()
                .map(|(i, &m)| Tone { start_s: i as f32 * note_s, dur_s: *note_s, shape: Shape::Steady(m) })
                .collect(),
            Task::Scale { .. } | Task::Imitate { .. } | Task::Song { .. } => self.task.reference(t.listen_s),
            _ => Vec::new(),
        };
        tones.into_iter().map(|x| Tone { start_s: x.start_s + at, ..x }).collect()
    }

    /// The note the reference plays at time `t` (the capture clock), its first playing only.
    pub fn reference_at(&self, t: f64) -> Option<f32> {
        self.playing_at(t - self.started - self.output_delay_s)
    }

    /// The note the reference plays `rel_s` seconds after it started leaving the speaker.
    fn playing_at(&self, rel_s: f64) -> Option<f32> {
        if let Task::Imitate { reference } = &self.task {
            let i = (rel_s / HOP_S).round();
            return (i >= 0.0).then(|| reference.frames.get(i as usize).and_then(|f| f.midi)).flatten();
        }
        let rel = rel_s as f32;
        self.task.reference(self.timing.listen_s).iter().find_map(|x| match x.shape {
            Shape::Steady(m) if rel >= x.start_s && rel < x.start_s + x.dur_s => Some(m),
            _ => None,
        })
    }

    /// Feeds loudness frames (needed by hisses and swells). Frames from the start of the take to
    /// the end of the singing window are kept.
    pub fn push_levels(&mut self, levels: &[LevelPoint]) {
        let (_, to) = self.sing_window();
        let from = self.started;
        self.levels.extend(levels.iter().filter(|l| l.t >= from && l.t < to));
    }

    /// Loudness frames inside the singing window.
    fn turn_levels(&self) -> Vec<LevelPoint> {
        let (from, _) = self.sing_window();
        self.levels.iter().copied().filter(|l| l.t >= from).collect()
    }

    /// Seconds with a pitch so far in the singing window.
    pub fn voiced_s(&self) -> f64 {
        self.points.iter().filter(|p| p.midi.is_some()).count() as f64 * HOP_S
    }

    /// How long the current sound has lasted (short breaks bridged), for the hold timer: voice,
    /// or for a hiss, loudness above the room level.
    pub fn holding_s(&self) -> f64 {
        match &self.task {
            Task::Hiss { sound } => {
                let (from, _) = self.sing_window();
                let before: Vec<LevelPoint> = self.levels.iter().copied().filter(|l| l.t < from).collect();
                f64::from(score_hiss(sound, &before, &self.turn_levels(), HOP_S).longest_s)
            }
            _ => f64::from(score_sustain(&self.points, HOP_S, None).held_s),
        }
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
        if matches!(self.task, Task::Drone { .. }) {
            // The gap after the first 0.2 s (the last reference note dying away).
            let gap_from = from - f64::from(self.timing.gap_s) + 0.2;
            self.gap_points.extend(points.iter().filter(|p| p.t >= gap_from && p.t < from));
        }
        if self.along {
            // While the reference plays alone, after its first 0.3 s (the canceller settling).
            let listen_from = self.started + self.output_delay_s + 0.3;
            let listen_to = from - f64::from(self.timing.gap_s);
            self.listen_points.extend(points.iter().filter(|p| p.t >= listen_from && p.t < listen_to));
        }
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
        let quiet_for = self.hold.end_after_silence_s();
        if let Task::Hiss { sound } = &self.task {
            // The hiss has no pitch: it ends once the level has been back at the room's for a while.
            let (from, _) = self.sing_window();
            let before: Vec<LevelPoint> = self.levels.iter().copied().filter(|l| l.t < from).collect();
            let h = score_hiss(sound, &before, &self.turn_levels(), HOP_S);
            let last_loud = self.turn_levels().iter().rev().find(|l| l.dbfs >= h.threshold_dbfs).map(|l| l.t);
            return h.longest_s >= 1.0 && last_loud.is_some_and(|t| now - t >= quiet_for);
        }
        let Some(last) = self.points.iter().rev().find(|p| p.midi.is_some()).map(|p| p.t) else {
            return false;
        };
        let silent = now - last;
        match &self.task {
            Task::Single { .. } | Task::Model { .. } => {
                silent >= EARLY_END_SILENCE_S
                    && segment(&self.points, HOP_S).notes.iter().any(|n| n.duration_s() >= EARLY_END_NOTE_S)
            }
            Task::Scale { notes } | Task::Melody { notes, .. } => {
                silent >= EARLY_END_SILENCE_S && segment(&self.points, HOP_S).notes.len() >= notes.len()
            }
            // A song line has breaths between its words: wait for a longer silence, and most of
            // the line sung.
            Task::Song { section } => {
                let voiced = self.points.iter().filter(|p| p.midi.is_some()).count() as f64 * HOP_S;
                silent >= quiet_for.max(1.2) && voiced >= 0.6 * f64::from(section.voiced_s())
            }
            Task::Siren { .. } => {
                let voiced = self.points.iter().filter(|p| p.midi.is_some()).count() as f64 * HOP_S;
                silent >= SIREN_EARLY_SILENCE_S && voiced >= SIREN_EARLY_VOICED_S
            }
            Task::Sustain { .. } => {
                let need = self.hold.min_s.map_or(1.0, f64::from);
                silent >= quiet_for && self.holding_s() >= need
            }
            Task::Vowels { vowels, each_s, .. } => {
                silent >= quiet_for && self.voiced_s() >= (vowels.len() as f64 - 0.5) * f64::from(*each_s)
            }
            Task::Messa { .. } => silent >= quiet_for && self.voiced_s() >= 4.0,
            Task::Contrast { .. } => silent >= quiet_for && self.holding_s() >= 1.5,
            Task::Phrase { .. } => {
                silent >= quiet_for && self.voiced_s() >= f64::from(crate::phrase::MIN_VOICED_S)
            }
            Task::Imitate { reference } => {
                silent >= 1.0 && self.voiced_s() >= 0.6 * f64::from(reference.voiced_s()).max(0.5)
            }
            // The drone was rendered for the whole turn: the take runs to its end.
            Task::Hiss { .. } | Task::Drone { .. } => false,
        }
    }

    /// Scores the battery drills.
    fn score_battery(
        &self,
        seg: &Segmentation,
        sang: bool,
    ) -> (Outcome, Option<SungNote>, Option<f32>, Detail) {
        let tol = self.tolerance_cents;
        let note = longest_note(&seg.notes);
        let err = |target: f32| note.map(|n| n.cents_error(target));
        let pitched = |target: f32, ok: bool| match err(target) {
            Some(c) if c.abs() <= tol && ok => Outcome::Hit,
            Some(_) => Outcome::Miss,
            None if sang => Outcome::NoSteadyNote,
            None => Outcome::Silent,
        };
        match &self.task {
            Task::Sustain { target } => {
                let s = score_sustain(&self.points, HOP_S, self.hold.min_s);
                // A timed sustain needs the note held that long; the longest note only needs a
                // second of voice (it is a measurement, not a target).
                let ok = match s.min_s {
                    Some(m) => note.is_some_and(|n| n.duration_s() + 0.05 >= f64::from(m)),
                    None => s.held_s >= 1.0,
                };
                (pitched(*target, ok), note, err(*target), Detail::Sustain(s))
            }
            Task::Contrast { target, .. } => {
                // The note held in the asked way: a hit is 1.5 s held, at any pitch accuracy
                // within tolerance (the point is the way, not the note).
                let s = score_sustain(&self.points, HOP_S, Some(1.5));
                let ok = s.held_s >= 1.5;
                (pitched(*target, ok), note, err(*target), Detail::Contrast(s))
            }
            Task::Vowels { target, vowels, each_s } => {
                let v = score_vowels(&self.points, vowels, *each_s);
                let ok = v.as_ref().is_some_and(|v| v.voiced_share >= 0.7);
                (pitched(*target, ok), note, err(*target), Detail::Vowels(v))
            }
            Task::Messa { target } => {
                let m = score_messa(&self.points, &self.turn_levels(), *target);
                let ok =
                    m.is_some_and(|m| m.rise_db.min(m.fall_db) >= 6.0 && (0.2..=0.8).contains(&m.peak_at));
                let c = m.and_then(|m| m.cents_error).or(err(*target));
                let outcome = match (m, sang) {
                    (_, false) => Outcome::Silent,
                    (None, true) => Outcome::NoSteadyNote,
                    (Some(_), true) if c.is_some_and(|c| c.abs() <= tol) && ok => Outcome::Hit,
                    (Some(_), true) => Outcome::Miss,
                };
                (outcome, note, c, Detail::Messa(m))
            }
            Task::Hiss { sound } => {
                let (from, _) = self.sing_window();
                let before: Vec<LevelPoint> = self.levels.iter().copied().filter(|l| l.t < from).collect();
                let h = score_hiss(sound, &before, &self.turn_levels(), HOP_S);
                let outcome = if h.longest_s >= 1.0 { Outcome::Hit } else { Outcome::Silent };
                (outcome, None, None, Detail::Hiss(h))
            }
            _ => (Outcome::Silent, None, None, Detail::Single),
        }
    }

    fn score(&self) -> TakeResult {
        let segmentation = segment(&self.points, HOP_S);
        let voiced_s = self.points.iter().filter(|p| p.midi.is_some()).count() as f32 * HOP_S as f32;
        let tol = self.tolerance_cents;
        let sang = voiced_s >= 0.2;
        let (outcome, note, cents_error, detail) = match &self.task {
            Task::Sustain { .. }
            | Task::Hiss { .. }
            | Task::Vowels { .. }
            | Task::Messa { .. }
            | Task::Contrast { .. } => {
                // Scored in `score_battery` below.
                (Outcome::Silent, None, None, Detail::Single)
            }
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
                let outcome = if s.passed() {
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
            Task::Drone { tonic, notes, .. } => {
                let d = score_drone(*tonic, notes, &segmentation.notes, &self.gap_points, tol);
                let mut errs: Vec<f32> = d.melody.scale.notes.iter().filter_map(|n| n.cents_error).collect();
                errs.sort_by(f32::total_cmp);
                let outcome = if d.passed() {
                    Outcome::Hit
                } else if !errs.is_empty() {
                    Outcome::Miss
                } else if sang {
                    Outcome::NoSteadyNote
                } else {
                    Outcome::Silent
                };
                (outcome, None, errs.get(errs.len() / 2).copied(), Detail::Drone(Box::new(d)))
            }
            // A song line is compared with the song as an imitation is: lined up in time, so short
            // and legato notes count, then note by note. Loudness is not compared.
            Task::Song { section } => {
                let reference = section.reference();
                let s = crate::imitate::score_imitation(&reference, &self.points, &[], tol);
                let outcome = match &s {
                    Some(s) if s.passed(tol) => Outcome::Hit,
                    Some(_) => Outcome::Miss,
                    None if sang => Outcome::NoSteadyNote,
                    None => Outcome::Silent,
                };
                let err = s.as_ref().map(|s| s.key_offset_cents);
                (outcome, None, err, Detail::Imitate(s.map(Box::new)))
            }
            Task::Melody { .. } => {
                let notes = self.task.notes();
                let m = score_melody(&notes, &segmentation.notes, tol);
                let mut errs: Vec<f32> = m.scale.notes.iter().filter_map(|n| n.cents_error).collect();
                errs.sort_by(f32::total_cmp);
                let outcome = if m.passed() {
                    Outcome::Hit
                } else if !errs.is_empty() {
                    Outcome::Miss
                } else if sang {
                    Outcome::NoSteadyNote
                } else {
                    Outcome::Silent
                };
                (outcome, None, errs.get(errs.len() / 2).copied(), Detail::Melody(m))
            }
            Task::Imitate { reference } => {
                let s = crate::imitate::score_imitation(reference, &self.points, &self.turn_levels(), tol);
                let outcome = match &s {
                    Some(s) if s.passed(tol) => Outcome::Hit,
                    Some(_) => Outcome::Miss,
                    None if sang => Outcome::NoSteadyNote,
                    None => Outcome::Silent,
                };
                let err = s.as_ref().map(|s| s.key_offset_cents);
                (outcome, None, err, Detail::Imitate(s.map(Box::new)))
            }
            Task::Phrase { text, .. } => {
                let p = score_phrase(&self.points, &segmentation, HOP_S, text.as_deref());
                let outcome = match (p.sung(), sang) {
                    (true, _) => Outcome::Hit,
                    (false, true) => Outcome::Miss,
                    (false, false) => Outcome::Silent,
                };
                (outcome, None, None, Detail::Phrase(p))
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
        let (outcome, note, cents_error, detail) = match (outcome, detail) {
            (o, Detail::Single) => match &self.task {
                Task::Single { .. } | Task::Model { .. } => (o, note, cents_error, Detail::Single),
                _ => self.score_battery(&segmentation, sang),
            },
            other => (other.0, note, cents_error, other.1),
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
            leak: self.along
                && crate::score::heard_reference(&self.listen_points, |t| {
                    self.playing_at(t - self.started - self.output_delay_s)
                }),
        }
    }
}
