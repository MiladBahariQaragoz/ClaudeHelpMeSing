//! The ear check (P2-17): two tones, "was the second higher or lower?", answered with the arrow
//! keys or two buttons. A 2-down/1-up staircase (`vc_drills::discrimination`) finds the smallest
//! difference heard about 71% of the time. Nothing is sung; the result is logged as a take.

use crate::engine::Engine;
use crate::theme;
use eframe::egui;
use std::sync::Arc;
use vc_drills::discrimination::{GAP_S, Staircase, TONE_S};
use vc_log::{
    DiscriminationRecord, DiscriminationTrial, SCHEMA_VERSION, TakeDetail, TakeMetrics, TakeRecord,
    TakeSummary, TakeTiming, round,
};
use vc_synth::{Speaker, reference_tone};

pub const DRILL_ID: &str = "pitch-discrimination";
/// A short pause after each answer before the next pair, seconds.
const NEXT_AFTER_S: f64 = 0.8;

enum Stage {
    /// The pair is playing; answers count from `answer_from`.
    Playing {
        answer_from: f64,
    },
    Waiting,
    /// Answered; the next pair plays at `next_at`.
    Answered {
        right: bool,
        next_at: f64,
    },
}

struct Running {
    staircase: Staircase,
    stage: Stage,
    started_s: f64,
}

/// A finished check, for the session log.
#[derive(Clone, Debug)]
pub struct Finished {
    pub staircase: Staircase,
    pub started_s: f64,
    pub ended_s: f64,
    /// Block of today's plan the check ran in (from 1).
    pub plan_block: Option<u32>,
}

#[derive(Default)]
pub struct EarCheck {
    running: Option<Running>,
    /// The last result, shown until the check is closed.
    last: Option<Option<f64>>,
    open: bool,
    finished: Option<Finished>,
    /// Block of today's plan this check runs in (from 1).
    plan_block: Option<u32>,
}

impl EarCheck {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        self.last = None;
    }

    /// Opens the check as block `block` of today's plan.
    pub fn open_block(&mut self, block: u32) {
        self.open();
        self.plan_block = Some(block);
    }

    /// Ends a running check (its answers are kept for the log).
    pub fn stop(&mut self, now: f64) {
        self.finish(now);
    }

    /// A finished check to log, once.
    pub fn take_finished(&mut self) -> Option<Finished> {
        self.finished.take()
    }

    fn start(&mut self, low: f64, high: f64, now: f64) {
        let seed = (now * 1000.0) as u64 ^ 0x5DEE_CE66_D1CE_4E5B;
        self.running = Some(Running {
            staircase: Staircase::new(low, high, seed),
            stage: Stage::Waiting,
            started_s: now,
        });
        self.last = None;
    }

    /// The two tones of a trial as one sound.
    fn pair(engine: &Engine, first_midi: f64, second_midi: f64) -> Option<vc_audio::Sound> {
        let player = engine.player().ok()?;
        let speaker = if player.output().is_builtin_analog() { Speaker::Laptop } else { Speaker::FullRange };
        let sr = player.sample_rate();
        let hz = |m: f64| (440.0 * 2f64.powf((m - 69.0) / 12.0)) as f32;
        let a = reference_tone(hz(first_midi), TONE_S, sr, speaker);
        let b = reference_tone(hz(second_midi), TONE_S, sr, speaker);
        let gap = (GAP_S * sr as f32) as usize;
        let mut out = a;
        out.extend(std::iter::repeat_n(0.0, gap));
        out.extend(b);
        Some(Arc::from(out))
    }

    /// Advances the check: plays the next pair when due. Call every frame while open.
    fn tick(&mut self, now: f64, engine: &mut Engine) {
        let Some(r) = &mut self.running else { return };
        let due = match r.stage {
            Stage::Answered { next_at, .. } => now >= next_at,
            Stage::Waiting => r.staircase.answered.is_empty() && now - r.started_s > 0.5,
            Stage::Playing { .. } => false,
        };
        if !due {
            return;
        }
        match r.staircase.trial() {
            Some(t) => {
                if let Some(sound) = Self::pair(engine, t.base_midi, t.second_midi()) {
                    engine.play(sound);
                }
                let length = f64::from(2.0 * TONE_S + GAP_S);
                r.stage = Stage::Playing { answer_from: now + length * 0.6 + engine.output_delay_s() };
            }
            None => self.finish(now),
        }
    }

    /// Takes an answer (true = higher). Returns whether it was right.
    fn answer(&mut self, higher: bool, now: f64) -> Option<bool> {
        let r = self.running.as_mut()?;
        match r.stage {
            Stage::Playing { answer_from } if now >= answer_from => {}
            Stage::Waiting if !r.staircase.answered.is_empty() => {}
            _ => return None,
        }
        let right = r.staircase.answer(higher)?;
        r.stage = Stage::Answered { right, next_at: now + NEXT_AFTER_S };
        if r.staircase.is_done() {
            self.finish(now);
        }
        Some(right)
    }

    fn finish(&mut self, now: f64) {
        if let Some(r) = self.running.take() {
            self.last = Some(r.staircase.threshold());
            if !r.staircase.answered.is_empty() {
                self.finished = Some(Finished {
                    staircase: r.staircase,
                    started_s: r.started_s,
                    ended_s: now,
                    plan_block: self.plan_block,
                });
            }
        }
    }

    /// The card in the left column while the check is open.
    pub fn panel(&mut self, ui: &mut egui::Ui, now: f64, engine: &mut Engine, range: (f64, f64)) {
        self.tick(now, engine);
        // Keys: up/down arrows or H/L.
        let (up, down) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp) || i.key_pressed(egui::Key::H),
                i.key_pressed(egui::Key::ArrowDown) || i.key_pressed(egui::Key::L),
            )
        });
        if up {
            self.answer(true, now);
        } else if down {
            self.answer(false, now);
        }
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new("EAR CHECK").font(theme::font(12.0)).color(theme::MUTED));
            ui.add_space(8.0);
            match &self.running {
                None => {
                    match self.last {
                        Some(Some(t)) => {
                            ui.label(
                                egui::RichText::new(format!("{t:.0} cents"))
                                    .font(theme::font(40.0))
                                    .color(theme::TEXT),
                            );
                            ui.label(format!(
                                "You told notes {t:.0} cents apart (a {} of a semitone) the right way round about 7 times in 10. Most untrained listeners land between 10 and 50 cents; hearing and singing are separate skills, so this is read next to pitch matching.",
                                fraction(t)
                            ));
                        }
                        Some(None) => {
                            ui.label("Stopped before there was enough to work out a threshold.");
                        }
                        None => {
                            ui.label("You will hear two short tones. Say whether the second one was higher or lower, with the up and down arrow keys or the buttons. The difference gets smaller as you get them right. About 3 minutes; nothing to sing.");
                        }
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::primary_button("Start")).clicked() {
                            self.start(range.0, range.1, now);
                        }
                        if ui.add(theme::primary_button("Close")).clicked() {
                            self.open = false;
                        }
                    });
                }
                Some(r) => {
                    let n = r.staircase.answered.len();
                    ui.label(
                        egui::RichText::new(format!("PAIR {}", n + 1)).font(theme::mono(13.0)).color(theme::MUTED),
                    );
                    ui.add_space(6.0);
                    let (text, colors) = match r.stage {
                        Stage::Playing { answer_from } if now < answer_from => ("Listen…", theme::INFO),
                        Stage::Answered { right: true, .. } => ("Right", theme::GOOD),
                        Stage::Answered { right: false, .. } => ("Not that time", theme::NEAR),
                        _ => ("Second one higher or lower?", theme::INFO),
                    };
                    theme::pill(ui, text, colors);
                    ui.add_space(12.0);
                    let mut clicked = None;
                    ui.horizontal(|ui| {
                        if ui.add(theme::primary_button("↓  Lower")).clicked() {
                            clicked = Some(false);
                        }
                        if ui.add(theme::primary_button("↑  Higher")).clicked() {
                            clicked = Some(true);
                        }
                    });
                    ui.add_space(10.0);
                    let stop = ui.add(theme::primary_button("Stop")).clicked();
                    if let Some(h) = clicked {
                        self.answer(h, now);
                    }
                    if stop {
                        self.finish(now);
                    }
                }
            }
        });
        if self.running.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
        }
    }
}

#[cfg(test)]
impl EarCheck {
    /// Starts the check and answers every pair right down to 20 cents, then guesses "higher",
    /// without audio (for tests).
    pub(crate) fn answer_all(&mut self, range: (f64, f64)) {
        self.start(range.0, range.1, 0.0);
        let mut now = 1.0;
        while let Some(r) = self.running.as_mut() {
            let Some(t) = r.staircase.trial() else { break };
            r.stage = Stage::Playing { answer_from: now };
            self.answer(if t.cents >= 20.0 { t.second_higher } else { true }, now);
            now += 3.0;
        }
    }
}

fn fraction(cents: f64) -> &'static str {
    match cents {
        c if c < 15.0 => "small fraction",
        c if c < 35.0 => "quarter",
        c if c < 65.0 => "half",
        _ => "good part",
    }
}

/// The check as a take for the session log.
pub fn take_record(index: u32, session_id: &str, f: &Finished) -> TakeRecord {
    let s = &f.staircase;
    let threshold = s.threshold();
    let trials: Vec<DiscriminationTrial> = s
        .answered
        .iter()
        .map(|a| DiscriminationTrial {
            base_midi: a.trial.base_midi,
            cents: round(a.trial.cents, 1),
            second_higher: a.trial.second_higher,
            answered_higher: a.answered_higher,
        })
        .collect();
    let right = s.answered.iter().filter(|a| a.correct()).count();
    let summary = TakeSummary {
        index,
        drill_id: DRILL_ID.into(),
        file: String::new(),
        frames_csv: None,
        audio_flac: None,
        face_csv: None,
        started_s: round(f.started_s, 3),
        ended_s: round(f.ended_s, 3),
        feedback_level: "after-take".into(),
        cue: None,
        cue_in_effect: None,
        summary: TakeMetrics {
            outcome: if threshold.is_some() { "done" } else { "stopped" }.into(),
            notes: trials.len() as u32,
            within_tolerance_pct: (!trials.is_empty())
                .then(|| round(100.0 * right as f64 / trials.len() as f64, 1)),
            discrimination_cents: threshold,
            ..TakeMetrics::default()
        },
        plan_block: f.plan_block,
        probe: None,
        experiment: None,
        imagine_s: None,
        contrast: None,
        way: None,
        condition: None,
        items: Vec::new(),
        ratings: None,
    };
    let detail = TakeDetail {
        schema_version: SCHEMA_VERSION,
        session_id: session_id.into(),
        index,
        drill_id: DRILL_ID.into(),
        params: serde_json::json!({"start_cents": vc_drills::discrimination::START_CENTS, "rule": "2-down/1-up"}),
        timing: TakeTiming {
            take_start_s: round(f.started_s, 3),
            sing_from_s: round(f.started_s, 3),
            sing_to_s: round(f.ended_s, 3),
            scored_at_s: round(f.ended_s, 3),
            output_delay_s: 0.0,
        },
        target: None,
        tolerance_cents: 0.0,
        outcome: summary.summary.outcome.clone(),
        scored_note: None,
        notes: Vec::new(),
        glides: Vec::new(),
        cue: None,
        cue_in_effect: None,
        tolerance_changed_to: None,
        pattern_notes: Vec::new(),
        siren: None,
        face_baseline: None,
        sustain: None,
        hiss: None,
        vowels: None,
        messa: None,
        discrimination: Some(DiscriminationRecord {
            threshold_cents: threshold,
            reversals: s.reversals().iter().map(|c| round(*c, 1)).collect(),
            trials,
        }),
        melody: None,
        drone: None,
        quiz: None,
        voice: None,
        phrase: None,
        expression: None,
        imitation: None,
    };
    TakeRecord { summary, detail, frames: Vec::new(), face: Vec::new(), audio_window: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_check_is_logged_with_every_trial_and_its_threshold() {
        let mut s = Staircase::new(45.0, 57.0, 11);
        // A listener who hears 20 cents and up, and guesses "higher" below that.
        while let Some(t) = s.trial() {
            s.answer(if t.cents >= 20.0 { t.second_higher } else { true });
        }
        let f = Finished { staircase: s, started_s: 100.0, ended_s: 260.0, plan_block: Some(2) };
        let r = take_record(4, "a1b2c3", &f);
        let d = r.detail.discrimination.as_ref().unwrap();
        let t = d.threshold_cents.unwrap();
        assert!((8.0..40.0).contains(&t), "{t}");
        assert_eq!(r.summary.summary.discrimination_cents, Some(t));
        assert_eq!(d.trials.len() as u32, r.summary.summary.notes);
        assert_eq!(d.trials[0].cents, 100.0);
        assert_eq!(r.summary.plan_block, Some(2));
        assert_eq!((r.summary.drill_id.as_str(), r.summary.summary.outcome.as_str()), (DRILL_ID, "done"));
    }

    #[test]
    fn answers_count_only_after_the_pair_has_played() {
        let mut e = EarCheck::default();
        e.open();
        e.start(48.0, 48.0, 0.0);
        let r = e.running.as_mut().unwrap();
        r.staircase.trial();
        r.stage = Stage::Playing { answer_from: 2.0 };
        assert_eq!(e.answer(true, 1.0), None, "too early");
        assert!(e.answer(true, 2.1).is_some());
        assert!(matches!(e.running.as_ref().unwrap().stage, Stage::Answered { .. }));
        assert_eq!(e.answer(true, 2.2), None, "one answer per pair");
    }
}
