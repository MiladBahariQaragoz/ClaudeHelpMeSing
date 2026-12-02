//! The listening quiz card (P5-08): a stimulus plays, the singer names it with the number keys or
//! the buttons. The quiz logic and the growing answer set are in `vc_drills::quiz`. Nothing is
//! sung, so the pitch lane is hidden while the card is open; the result is logged as a take.

use crate::engine::Engine;
use crate::theme;
use eframe::egui;
use std::sync::Arc;
use vc_drills::quiz::{Answer, Family, Quiz};
use vc_drills::task::{Shape, Tone};
use vc_log::{
    ItemResult, QuizRecord, QuizTrial, SCHEMA_VERSION, TakeDetail, TakeMetrics, TakeRecord, TakeSummary,
    TakeTiming, round,
};
use vc_synth::{Speaker, reference_tone};

/// Questions in one quiz.
pub const TRIALS: u32 = 30;
/// A short pause after each answer before the next stimulus, seconds.
const NEXT_AFTER_S: f64 = 0.9;

enum Stage {
    /// Before the first stimulus.
    Waiting,
    /// The stimulus is playing; answers count from `answer_from`.
    Playing { answer_from: f64 },
    /// Answered; the next stimulus plays at `next_at`.
    Answered { right: bool, asked: Answer, next_at: f64 },
}

struct Running {
    quiz: Quiz,
    stage: Stage,
    started_s: f64,
}

/// A finished quiz, for the session log.
#[derive(Clone, Debug)]
pub struct Finished {
    pub quiz: Quiz,
    pub started_s: f64,
    pub ended_s: f64,
    /// Questions asked for (the quiz is `done` once they are all answered).
    pub trials: u32,
    /// Block of today's plan the quiz ran in (from 1).
    pub plan_block: Option<u32>,
}

#[derive(Default)]
pub struct QuizCard {
    family: Option<Family>,
    running: Option<Running>,
    /// Accuracy and final set of the last quiz, shown until the card is closed.
    last: Option<(Option<f32>, usize)>,
    finished: Option<Finished>,
    /// Set by a plan block: questions, a fixed answer set and the block (from 1).
    plan: Option<PlanQuiz>,
}

struct PlanQuiz {
    trials: u32,
    answers: Option<Vec<Answer>>,
    block: u32,
}

impl QuizCard {
    pub fn is_open(&self) -> bool {
        self.family.is_some()
    }

    pub fn open(&mut self, family: Family) {
        self.family = Some(family);
        self.last = None;
        self.plan = None;
    }

    /// Opens the quiz as block `block` of today's plan.
    pub fn open_block(&mut self, family: Family, trials: u32, answers: Option<Vec<Answer>>, block: u32) {
        self.open(family);
        self.plan = Some(PlanQuiz { trials, answers, block });
    }

    /// Ends a running quiz (its answers are kept for the log).
    pub fn stop(&mut self, now: f64) {
        self.finish(now);
    }

    fn trials(&self) -> u32 {
        self.plan.as_ref().map_or(TRIALS, |p| p.trials)
    }

    /// A finished quiz to log, once.
    pub fn take_finished(&mut self) -> Option<Finished> {
        self.finished.take()
    }

    fn start(&mut self, low: f64, high: f64, now: f64) {
        let Some(family) = self.family else { return };
        let seed = (now * 1000.0) as u64 ^ 0x9E37_79B9_7F4A_7C15;
        let mut quiz = Quiz::new(family, low.round() as i32, high.round() as i32, self.trials(), seed);
        if let Some(a) = self.plan.as_ref().and_then(|p| p.answers.clone()) {
            quiz = quiz.with_answers(a);
        }
        self.running = Some(Running { quiz, stage: Stage::Waiting, started_s: now });
        self.last = None;
    }

    /// Plays the next stimulus when due. Call every frame while open.
    fn tick(&mut self, now: f64, engine: &mut Engine) {
        let Some(r) = &mut self.running else { return };
        let due = match r.stage {
            Stage::Answered { next_at, .. } => now >= next_at,
            Stage::Waiting => now - r.started_s > 0.5,
            Stage::Playing { .. } => false,
        };
        if !due {
            return;
        }
        match r.quiz.trial() {
            Some(t) => {
                if let Some(sound) = render(&t.tones, engine) {
                    engine.play(sound);
                }
                let length = f64::from(t.length_s());
                r.stage = Stage::Playing { answer_from: now + length * 0.8 + engine.output_delay_s() };
            }
            None => self.finish(now),
        }
    }

    /// Takes an answer. Returns whether it was right; `None` while the stimulus is still playing.
    fn answer(&mut self, answer: Answer, now: f64) -> Option<bool> {
        let r = self.running.as_mut()?;
        match r.stage {
            Stage::Playing { answer_from } if now >= answer_from => {}
            _ => return None,
        }
        let asked = r.quiz.trial()?.asked;
        let right = r.quiz.answer(answer)?;
        r.stage = Stage::Answered { right, asked, next_at: now + NEXT_AFTER_S };
        if r.quiz.is_done() {
            self.finish(now);
        }
        Some(right)
    }

    fn finish(&mut self, now: f64) {
        if let Some(r) = self.running.take() {
            self.last = Some((r.quiz.accuracy(), r.quiz.set().len()));
            if !r.quiz.answered.is_empty() {
                self.finished = Some(Finished {
                    quiz: r.quiz,
                    started_s: r.started_s,
                    ended_s: now,
                    trials: self.trials(),
                    plan_block: self.plan.as_ref().map(|p| p.block),
                });
            }
        }
    }

    /// The card in the left column while the quiz is open.
    pub fn panel(&mut self, ui: &mut egui::Ui, now: f64, engine: &mut Engine, range: (f64, f64)) {
        let Some(family) = self.family else { return };
        let trials = self.trials();
        self.tick(now, engine);
        // Keys 1–9 pick the answers in the order they are shown.
        let set = self.running.as_ref().map(|r| r.quiz.set()).unwrap_or_default();
        let pressed =
            ui.input(|i| NUMBER_KEYS.iter().take(set.len()).position(|k| i.key_pressed(*k)).map(|k| set[k]));
        if let Some(a) = pressed {
            self.answer(a, now);
        }
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(family.name().to_uppercase()).font(theme::font(12.0)).color(theme::MUTED));
            ui.add_space(8.0);
            match &self.running {
                None => {
                    match self.last {
                        Some((Some(acc), size)) => {
                            ui.label(
                                egui::RichText::new(format!("{:.0}%", acc * 100.0))
                                    .font(theme::font(40.0))
                                    .color(theme::TEXT),
                            );
                            ui.label(format!(
                                "Right on {:.0}% of the questions, ending with {size} answers to choose from. The set grows when you get most of the last eight right and shrinks when you miss more than half, so around 70–80% is where it should settle.",
                                acc * 100.0
                            ));
                        }
                        Some((None, _)) => {
                            ui.label("Stopped before the first answer.");
                        }
                        None => {
                            ui.label(intro(family, trials, self.plan.as_ref().is_some_and(|p| p.answers.is_some())));
                        }
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::primary_button("Start")).clicked() {
                            self.start(range.0, range.1, now);
                        }
                        if ui.add(theme::primary_button("Close")).clicked() {
                            self.family = None;
                        }
                    });
                }
                Some(r) => {
                    let n = r.quiz.answered.len();
                    ui.label(
                        egui::RichText::new(format!("QUESTION {} OF {trials}", (n + 1).min(trials as usize)))
                            .font(theme::mono(13.0))
                            .color(theme::MUTED),
                    );
                    ui.add_space(6.0);
                    let text = match r.stage {
                        Stage::Playing { answer_from } if now < answer_from => "Listen…".to_string(),
                        Stage::Waiting => "Listen…".to_string(),
                        Stage::Answered { right: true, .. } => "Right".to_string(),
                        Stage::Answered { right: false, asked, .. } => format!("It was {}", asked.label()),
                        Stage::Playing { .. } => family.question().to_string(),
                    };
                    let colors = match r.stage {
                        Stage::Answered { right: true, .. } => theme::GOOD,
                        Stage::Answered { right: false, .. } => theme::NEAR,
                        _ => theme::INFO,
                    };
                    theme::pill(ui, &text, colors);
                    ui.add_space(12.0);
                    let mut clicked = None;
                    ui.horizontal_wrapped(|ui| {
                        for (k, a) in set.iter().enumerate() {
                            let label = if k < NUMBER_KEYS.len() {
                                format!("{}  {}", k + 1, a.label())
                            } else {
                                a.label()
                            };
                            if ui.add(theme::primary_button(&label)).clicked() {
                                clicked = Some(*a);
                            }
                        }
                    });
                    ui.add_space(10.0);
                    let stop = ui.add(theme::primary_button("Stop")).clicked();
                    if let Some(a) = clicked {
                        self.answer(a, now);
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
impl QuizCard {
    /// Starts the quiz and answers `right` of the questions correctly, the rest wrong, without
    /// audio (for tests).
    pub(crate) fn answer_all(&mut self, range: (f64, f64), right: usize) {
        self.start(range.0, range.1, 0.0);
        let mut now = 1.0;
        let mut k = 0;
        while let Some(r) = self.running.as_mut() {
            let Some(t) = r.quiz.trial().cloned() else { break };
            r.stage = Stage::Playing { answer_from: now };
            let a = if k < right { t.asked } else { *t.set.iter().find(|a| **a != t.asked).unwrap() };
            self.answer(a, now);
            now += 5.0;
            k += 1;
        }
    }
}

const NUMBER_KEYS: [egui::Key; 9] = [
    egui::Key::Num1,
    egui::Key::Num2,
    egui::Key::Num3,
    egui::Key::Num4,
    egui::Key::Num5,
    egui::Key::Num6,
    egui::Key::Num7,
    egui::Key::Num8,
    egui::Key::Num9,
];

fn intro(family: Family, trials: u32, fixed: bool) -> String {
    let what = match family {
        Family::IntervalNames => {
            "You will hear two notes, one after the other. Name the distance between them with the number keys or the buttons."
        }
        Family::ChordQuality => {
            "You will hear one chord. Say what kind it is: major (bright), minor (darker), diminished (tense, squeezed) or augmented (unsettled, stretched)."
        }
        Family::ScaleDegrees => {
            "Four chords set the key, then one note plays. Say which degree of the major scale that note is (1 is home)."
        }
    };
    let set = if fixed {
        "Today's plan picked the answers to choose from."
    } else {
        "It starts with two answers that sound very different and adds the next one when you get most of them right."
    };
    let minutes = (family.trial_s() * trials as f32 / 60.0).round().max(1.0);
    format!("{what} {set} {trials} questions, about {minutes:.0} minutes; nothing to sing.")
}

/// A quiz stimulus as one sound: steady notes and chords placed at their start times.
fn render(tones: &[Tone], engine: &Engine) -> Option<vc_audio::Sound> {
    let player = engine.player().ok()?;
    let speaker = if player.output().is_builtin_analog() { Speaker::Laptop } else { Speaker::FullRange };
    let sr = player.sample_rate();
    let hz = |m: f32| 440.0 * 2f32.powf((m - 69.0) / 12.0);
    let mut out: Vec<f32> = Vec::new();
    for t in tones {
        let sound = match t.shape {
            Shape::Steady(m) => reference_tone(hz(m), t.dur_s, sr, speaker),
            Shape::Chord { notes, n } => {
                let f: Vec<f32> = notes[..usize::from(n)].iter().map(|&m| hz(m)).collect();
                vc_synth::chord(&f, t.dur_s, sr, speaker)
            }
            _ => continue,
        };
        let at = (t.start_s * sr as f32).round() as usize;
        if out.len() < at + sound.len() {
            out.resize(at + sound.len(), 0.0);
        }
        for (o, v) in out[at..].iter_mut().zip(&sound) {
            *o += v;
        }
    }
    Some(Arc::from(out))
}

/// The quiz as a take for the session log.
pub fn take_record(index: u32, session_id: &str, f: &Finished) -> TakeRecord {
    let q = &f.quiz;
    let keys = |set: &[Answer]| set.iter().map(|a| a.key()).collect::<Vec<_>>();
    let trials: Vec<QuizTrial> = q
        .answered
        .iter()
        .map(|a| QuizTrial {
            asked: a.trial.asked.key(),
            answered: a.answered.key(),
            set: keys(&a.trial.set),
            base_midi: a.trial.base_midi,
            correct: a.correct(),
        })
        .collect();
    let drill_id = q.family.id();
    let summary = TakeSummary {
        index,
        drill_id: drill_id.into(),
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
            outcome: if q.answered.len() as u32 >= f.trials { "done" } else { "stopped" }.into(),
            notes: trials.len() as u32,
            within_tolerance_pct: q.accuracy().map(|a| round(100.0 * f64::from(a), 1)),
            ..TakeMetrics::default()
        },
        plan_block: f.plan_block,
        probe: None,
        experiment: None,
        imagine_s: None,
        contrast: None,
        way: None,
        condition: None,
        items: q
            .answered
            .iter()
            .map(|a| ItemResult { item: a.trial.asked.key(), right: a.correct() })
            .collect(),
        ratings: None,
    };
    let detail = TakeDetail {
        schema_version: SCHEMA_VERSION,
        session_id: session_id.into(),
        index,
        drill_id: drill_id.into(),
        params: if q.is_fixed() {
            serde_json::json!({"trials": f.trials, "answers": keys(&q.set())})
        } else {
            serde_json::json!({"trials": f.trials, "rule": "grow at 80% over 8, shrink below 50%"})
        },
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
        discrimination: None,
        melody: None,
        drone: None,
        quiz: Some(QuizRecord { family: drill_id.into(), final_set: keys(&q.set()), trials }),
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
    fn a_finished_quiz_is_logged_with_every_question() {
        let mut q = Quiz::new(Family::ChordQuality, 45, 57, 12, 3);
        // Right on everything but the first question.
        let mut first = true;
        while let Some(t) = q.trial().cloned() {
            let a = if first { *t.set.iter().find(|a| **a != t.asked).unwrap() } else { t.asked };
            first = false;
            q.answer(a);
        }
        let f = Finished { quiz: q, started_s: 10.0, ended_s: 200.0, trials: 12, plan_block: None };
        let r = take_record(2, "a1b2c3", &f);
        let d = r.detail.quiz.as_ref().unwrap();
        assert_eq!(d.trials.len(), 12);
        assert!(!d.trials[0].correct && d.trials[1].correct);
        assert_eq!(d.trials[0].set, ["major", "minor"]);
        assert_eq!(r.summary.summary.within_tolerance_pct, Some(91.7));
        assert_eq!(
            (r.summary.drill_id.as_str(), r.summary.summary.outcome.as_str()),
            ("chord-quality", "done")
        );
        let json = serde_json::to_value(&r.detail).unwrap();
        assert_eq!(json["quiz"]["family"], "chord-quality");
    }

    #[test]
    fn answers_count_only_after_the_stimulus_has_played() {
        let mut c = QuizCard::default();
        c.open(Family::IntervalNames);
        c.start(48.0, 60.0, 0.0);
        let r = c.running.as_mut().unwrap();
        let asked = r.quiz.trial().unwrap().asked;
        r.stage = Stage::Playing { answer_from: 2.0 };
        assert_eq!(c.answer(asked, 1.0), None, "too early");
        assert_eq!(c.answer(asked, 2.1), Some(true));
        assert_eq!(c.answer(asked, 2.2), None, "one answer per question");
    }
}
