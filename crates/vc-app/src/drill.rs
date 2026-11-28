//! Pitch-matching drill in the window (P1-12): setup card, the running take, the result card with
//! one cue and the singer's ratings (P1-15), and a summary after the last take. The drill logic
//! itself lives in `vc-drills`.

use crate::engine::{Engine, Frame};
use crate::lane::Overlay;
use crate::settings::{PitchMatchSettings, Settings};
use crate::theme;
use eframe::egui::{self, Key, Vec2};
use std::collections::HashMap;
use std::sync::Arc;
use vc_audio::Sound;
use vc_core::Note;
use vc_drills::{
    DrillDef, DrillEvent, Feedback, Outcome, Params, PitchMatch, Stage, TakeEvent, TakeResult, cue,
};
use vc_dsp::notes::PitchPoint;
use vc_log::Ratings;
use vc_synth::{Speaker, reference_tone};

/// Notes offered in the range pickers.
const PICK_LOW: i32 = 36; // C2
const PICK_HIGH: i32 = 84; // C6

/// What the drill area shows.
enum State {
    Closed,
    Setup,
    Running(Box<Running>),
    Summary { hits: usize, takes: usize, median_abs_cents: Option<f32>, tolerance_cents: f32 },
}

/// What the drill hands to the session log, in order.
#[derive(Clone, Debug)]
pub enum DrillOutput {
    Take(Box<FinishedTake>),
    /// New ratings for the most recent take (sent on every change).
    Rated(Ratings),
}

/// A scored take with everything the session log needs.
#[derive(Clone, Debug)]
pub struct FinishedTake {
    pub drill_id: String,
    pub params: Params,
    pub result: TakeResult,
    pub cue: String,
    pub tolerance_change: Option<f32>,
    pub take_start_s: f64,
    pub gap_s: f64,
    pub sing_from_s: f64,
    pub sing_to_s: f64,
    pub scored_at_s: f64,
    pub output_delay_s: f64,
    /// Every frame from the start of the tone to the result, as measured (reference leak included).
    pub frames: Vec<Frame>,
}

struct Running {
    drill: PitchMatch,
    /// Frames of the take in progress.
    frames: Vec<Frame>,
    stage: Stage,
    index: u32,
    target: f32,
    /// Last scored take and its cue.
    result: Option<(TakeResult, String)>,
    tolerance_change: Option<f32>,
    /// The cue shown after the previous take: the one this take tried out.
    cue_in_effect: Option<String>,
    /// The singer's ratings of the take on screen.
    ratings: Ratings,
}

pub struct DrillView {
    def: DrillDef,
    state: State,
    low: Note,
    high: Note,
    blind: bool,
    tones: HashMap<(i32, u32), Sound>,
    output: Vec<DrillOutput>,
}

impl DrillView {
    pub fn new() -> Self {
        let def = vc_drills::def::find("pitch-match").expect("pitch-match is built in");
        let saved = Settings::load().pitch_match;
        let note = |s: Option<&str>, d: Note| s.and_then(|s| s.parse().ok()).unwrap_or(d);
        let (low, high) = (
            note(saved.as_ref().map(|p| p.low.as_str()), def.defaults.low),
            note(saved.as_ref().map(|p| p.high.as_str()), def.defaults.high),
        );
        let blind = saved.map_or(def.defaults.feedback == Feedback::AfterTake, |p| p.blind);
        Self { def, state: State::Closed, low, high, blind, tones: HashMap::new(), output: Vec::new() }
    }

    pub fn is_open(&self) -> bool {
        !matches!(self.state, State::Closed)
    }

    pub fn open(&mut self) {
        self.state = State::Setup;
    }

    /// While the reference plays (and the gap after it), the mic hears the speaker; keep that off
    /// the pitch lane so it is not mistaken for the singer.
    pub fn hides_frames(&self) -> bool {
        matches!(&self.state, State::Running(r) if matches!(r.stage, Stage::Listen | Stage::Gap))
    }

    pub fn overlay(&self) -> Overlay {
        let State::Running(r) = &self.state else { return Overlay::default() };
        let tolerance = r.take_tolerance();
        let hidden = self.blind && r.stage != Stage::Done;
        Overlay {
            target: Some((r.target, tolerance)),
            hide_line: hidden,
            message: (hidden && r.stage == Stage::Sing)
                .then(|| "Pitch line hidden until the result".to_string()),
        }
    }

    /// Takes scored and ratings given since the last call, for the session log.
    pub fn drain_output(&mut self) -> Vec<DrillOutput> {
        std::mem::take(&mut self.output)
    }

    /// Feeds new pitch frames to the running take.
    pub fn feed(&mut self, frames: &[Frame]) {
        if let State::Running(r) = &mut self.state {
            if r.stage != Stage::Done {
                r.frames.extend_from_slice(frames);
            }
            let points: Vec<PitchPoint> = frames
                .iter()
                .map(|f| PitchPoint { t: f.t, midi: f.f0_hz.map(|hz| 69.0 + 12.0 * (hz / 440.0).log2()) })
                .collect();
            r.drill.push(&points);
        }
    }

    /// Advances the running take to `now` (seconds on the capture clock).
    pub fn update(&mut self, now: f64, engine: &mut Engine) {
        let events = match &mut self.state {
            State::Running(r) => r.drill.tick(now),
            _ => return,
        };
        self.handle(events, now, engine);
    }

    /// Starts with the saved setup, skipping the setup card.
    pub fn start_now(&mut self, now: f64, engine: &mut Engine) {
        self.start(now, engine);
    }

    fn start(&mut self, now: f64, engine: &mut Engine) {
        let mut params = self.def.defaults;
        params.low = self.low;
        params.high = self.high;
        params.feedback = if self.blind { Feedback::AfterTake } else { Feedback::Live };
        let _ = Settings::store_pitch_match(PitchMatchSettings {
            low: self.low.to_string(),
            high: self.high.to_string(),
            blind: self.blind,
        });
        let seed = (now * 1000.0) as u64 ^ 0x9E37_79B9_7F4A_7C15;
        let drill = PitchMatch::new(self.def.clone(), params, engine.output_delay_s(), seed);
        self.state = State::Running(Box::new(Running {
            drill,
            frames: Vec::new(),
            stage: Stage::Done,
            index: 0,
            target: self.low.midi() as f32,
            result: None,
            tolerance_change: None,
            cue_in_effect: None,
            ratings: Ratings::default(),
        }));
        self.next(now, engine);
    }

    fn next(&mut self, now: f64, engine: &mut Engine) {
        let events = match &mut self.state {
            State::Running(r) => r.drill.next_take(now),
            _ => return,
        };
        self.handle(events, now, engine);
    }

    fn handle(&mut self, events: Vec<DrillEvent>, now: f64, engine: &mut Engine) {
        let mut scored = false;
        for e in events {
            let State::Running(r) = &mut self.state else { return };
            match e {
                DrillEvent::TakeStarted { index, target_midi } => {
                    r.index = index;
                    r.target = target_midi;
                    r.frames.clear();
                    r.cue_in_effect = r.result.take().map(|(_, cue)| cue);
                    r.tolerance_change = None;
                    r.ratings = Ratings::default();
                }
                DrillEvent::Take(TakeEvent::PlayTone { midi, dur_s }) => {
                    let sound = self.tone(midi, dur_s, engine);
                    engine.play(sound);
                }
                DrillEvent::Take(TakeEvent::Stage(s)) => r.stage = s,
                DrillEvent::Take(TakeEvent::Scored(res)) => {
                    let c = cue::after_take(&res);
                    r.result = Some((res, c));
                    scored = true;
                }
                DrillEvent::ToleranceChanged(c) => r.tolerance_change = Some(c),
                DrillEvent::Finished => {}
            }
        }
        // Logged after the whole batch, so a tolerance change that came with the score is included.
        if let (true, State::Running(r)) = (scored, &mut self.state)
            && let (Some(take), Some((result, cue))) = (r.drill.take(), &r.result)
        {
            let (sing_from_s, sing_to_s) = take.sing_window();
            self.output.push(DrillOutput::Take(Box::new(FinishedTake {
                drill_id: self.def.id.clone(),
                params: *r.drill.params(),
                result: result.clone(),
                cue: cue.clone(),
                tolerance_change: r.tolerance_change,
                take_start_s: take.started(),
                gap_s: take.gap_s(),
                sing_from_s,
                sing_to_s,
                scored_at_s: now,
                output_delay_s: take.output_delay_s(),
                frames: std::mem::take(&mut r.frames),
            })));
        }
    }

    /// The reference tone, rendered once per pitch and length.
    fn tone(&mut self, midi: f32, dur_s: f32, engine: &Engine) -> Sound {
        let Ok(player) = engine.player() else { return Arc::from(Vec::new()) };
        let speaker = if player.output().is_builtin_analog() { Speaker::Laptop } else { Speaker::FullRange };
        let sr = player.sample_rate();
        let key = (midi.round() as i32, (dur_s * 1000.0) as u32);
        self.tones
            .entry(key)
            .or_insert_with(|| {
                let hz = 440.0 * 2f32.powf((midi - 69.0) / 12.0);
                reference_tone(hz, dur_s, sr, speaker).into()
            })
            .clone()
    }

    fn finish(&mut self) {
        let State::Running(r) = &self.state else { return };
        let results = r.drill.results();
        let hits = results.iter().filter(|x| x.outcome == Outcome::Hit).count();
        let mut errs: Vec<f32> = results.iter().filter_map(|x| x.cents_error.map(f32::abs)).collect();
        errs.sort_by(|a, b| a.total_cmp(b));
        let median_abs_cents = errs.get(errs.len() / 2).copied();
        let tolerance_cents = r.drill.tolerance_cents();
        self.state = State::Summary { hits, takes: results.len(), median_abs_cents, tolerance_cents };
    }

    /// Draws the drill card in the right panel and handles its buttons and keys.
    pub fn panel(&mut self, ui: &mut egui::Ui, now: f64, engine: &mut Engine) {
        let space = ui.input(|i| i.key_pressed(Key::Space));
        let escape = ui.input(|i| i.key_pressed(Key::Escape));
        let mut action = None;
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            action = match &self.state {
                State::Closed => None,
                State::Setup => self.setup_ui(ui),
                State::Running(_) => self.running_ui(ui),
                State::Summary { .. } => self.summary_ui(ui),
            };
        });
        let action = action.or(match (&self.state, space, escape) {
            (_, _, true) => Some(Action::Close),
            (State::Setup, true, _) => Some(Action::Start),
            (State::Running(r), true, _) if r.stage == Stage::Done => Some(Action::Next),
            (State::Summary { .. }, true, _) => Some(Action::Start),
            _ => None,
        });
        match action {
            Some(Action::Start) => self.start(now, engine),
            Some(Action::Next) => {
                if matches!(&self.state, State::Running(r) if r.drill.is_finished()) {
                    self.finish();
                } else {
                    self.next(now, engine);
                }
            }
            Some(Action::Close) => self.state = State::Closed,
            None => {}
        }
    }

    fn setup_ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        caption(ui, "PITCH MATCHING");
        ui.label(egui::RichText::new(&self.def.summary).font(theme::font(16.0)).color(theme::TEXT));
        ui.add_space(16.0);
        caption(ui, "RANGE");
        ui.horizontal(|ui| {
            note_picker(ui, "low", &mut self.low);
            ui.label(egui::RichText::new("to").color(theme::MUTED));
            note_picker(ui, "high", &mut self.high);
        });
        if self.low > self.high {
            std::mem::swap(&mut self.low, &mut self.high);
        }
        ui.add_space(14.0);
        caption(ui, "MODE");
        ui.horizontal(|ui| {
            theme::light_hover(ui);
            ui.selectable_value(&mut self.blind, false, "Seen");
            ui.selectable_value(&mut self.blind, true, "Blind");
        });
        let explain = if self.blind {
            "The line stays hidden until each result, so you rely on your ear."
        } else {
            "Your pitch line and the target band stay visible while you sing."
        };
        ui.label(egui::RichText::new(explain).color(theme::MUTED));
        ui.add_space(14.0);
        ui.label(
            egui::RichText::new(format!("{} takes, about two minutes.", self.def.defaults.reps))
                .color(theme::MUTED),
        );
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            if ui.add(theme::primary_button("Start").min_size(Vec2::new(100.0, 32.0))).clicked() {
                action = Some(Action::Start);
            }
            if ui.add(theme::secondary_button("Cancel").min_size(Vec2::new(90.0, 32.0))).clicked() {
                action = Some(Action::Close);
            }
        });
        key_hint(ui, "to start");
        action
    }

    fn running_ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let State::Running(r) = &mut self.state else { return None };
        let mut action = None;
        ui.horizontal(|ui| {
            caption(ui, &format!("TAKE {} OF {}", r.index, r.drill.params().reps));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let tol = r.take_tolerance();
                theme::pill(ui, &format!("±{tol:.0} CENTS"), theme::INFO);
            });
        });
        ui.add_space(8.0);
        match (r.stage, &r.result) {
            (Stage::Done, Some((res, cue))) => {
                result_ui(ui, res, cue, r.tolerance_change);
                // Nothing to rate when nothing was sung.
                if res.outcome != Outcome::Silent
                    && ratings_ui(ui, &mut r.ratings, r.cue_in_effect.as_deref())
                {
                    self.output.push(DrillOutput::Rated(r.ratings));
                }
            }
            (stage, _) => {
                let (title, body) = match stage {
                    Stage::Listen => ("Listen", "Hear the note. Don't sing yet."),
                    Stage::Gap => ("Get ready", "Your turn is next."),
                    _ => ("Your turn", "Sing the note back and hold it until it feels settled."),
                };
                ui.label(egui::RichText::new(title).font(theme::bold(40.0)).color(theme::TEXT));
                ui.add_space(4.0);
                ui.label(egui::RichText::new(body).font(theme::font(16.0)).color(theme::MUTED));
            }
        }
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            if r.stage == Stage::Done {
                let label = if r.drill.is_finished() { "See summary" } else { "Next" };
                if ui.add(theme::primary_button(label).min_size(Vec2::new(110.0, 32.0))).clicked() {
                    action = Some(Action::Next);
                }
            }
            if ui.add(theme::secondary_button("Stop").min_size(Vec2::new(80.0, 32.0))).clicked() {
                action = Some(Action::Close);
            }
        });
        if r.stage == Stage::Done {
            key_hint(ui, if r.drill.is_finished() { "for the summary" } else { "for the next take" });
        }
        action
    }

    fn summary_ui(&self, ui: &mut egui::Ui) -> Option<Action> {
        let State::Summary { hits, takes, median_abs_cents, tolerance_cents } = &self.state else {
            return None;
        };
        let mut action = None;
        caption(ui, "PITCH MATCHING — DONE");
        ui.label(
            egui::RichText::new(format!("{hits} of {takes} in tune"))
                .font(theme::bold(36.0))
                .color(theme::TEXT),
        );
        ui.add_space(6.0);
        if let Some(m) = median_abs_cents {
            ui.label(egui::RichText::new(format!("Typical miss: {m:.0} cents")).font(theme::font(16.0)));
        }
        ui.label(
            egui::RichText::new(format!("Tolerance for next time: ±{tolerance_cents:.0} cents"))
                .color(theme::MUTED),
        );
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            if ui.add(theme::primary_button("Again").min_size(Vec2::new(100.0, 32.0))).clicked() {
                action = Some(Action::Start);
            }
            if ui.add(theme::secondary_button("Done").min_size(Vec2::new(90.0, 32.0))).clicked() {
                action = Some(Action::Close);
            }
        });
        action
    }
}

impl Running {
    /// Tolerance of the take on screen (the next take's, once the ladder has moved).
    fn take_tolerance(&self) -> f32 {
        self.drill.take().map_or_else(|| self.drill.tolerance_cents(), |t| t.tolerance_cents())
    }
}

enum Action {
    Start,
    Next,
    Close,
}

/// "Press [Space] …" under the buttons.
fn key_hint(ui: &mut egui::Ui, what: &str) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(egui::RichText::new("Press").color(theme::MUTED));
        theme::kbd(ui, "Space");
        ui.label(egui::RichText::new(what).color(theme::MUTED));
    });
}

fn caption(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(theme::font(12.0)).color(theme::MUTED));
}

fn note_picker(ui: &mut egui::Ui, id: &str, note: &mut Note) {
    // Closed pickers use the dark button style, so their text must be light.
    let shown = egui::RichText::new(note.to_string()).color(theme::SURFACE);
    egui::ComboBox::from_id_salt(id).selected_text(shown).width(70.0).show_ui(ui, |ui| {
        theme::light_hover(ui);
        for m in PICK_LOW..=PICK_HIGH {
            if let Some(n) = Note::from_midi(m) {
                ui.selectable_value(note, n, n.to_string());
            }
        }
    });
}

fn result_ui(ui: &mut egui::Ui, res: &TakeResult, cue: &str, tolerance_change: Option<f32>) {
    let (headline, colors) = match res.outcome {
        Outcome::Hit => ("In tune", theme::GOOD),
        Outcome::Miss if res.cents_error.is_some_and(|c| c > 0.0) => ("Too high", theme::OFF),
        Outcome::Miss => ("Too low", theme::OFF),
        Outcome::NoSteadyNote => ("No steady note", theme::NEAR),
        Outcome::Silent => ("Not heard", theme::NEAR),
    };
    theme::pill(ui, &headline.to_uppercase(), colors);
    ui.add_space(6.0);
    match res.cents_error {
        Some(c) => {
            ui.label(egui::RichText::new(format!("{c:+.0} cents")).font(theme::bold(40.0)).color(colors.0));
        }
        None => {
            ui.label(egui::RichText::new("—").font(theme::bold(40.0)).color(theme::MUTED));
        }
    }
    let target = Note::from_midi(res.target_midi.round() as i32).map_or(String::new(), |n| n.to_string());
    let sung = if res.voiced_s > 0.0 { format!("  ·  sung {:.1} s", res.voiced_s) } else { String::new() };
    ui.label(
        egui::RichText::new(format!("Target {target}{sung}")).font(theme::mono(13.0)).color(theme::MUTED),
    );
    ui.add_space(10.0);
    ui.label(egui::RichText::new(cue).font(theme::font(16.0)).color(theme::TEXT));
    if let Some(c) = tolerance_change {
        ui.add_space(8.0);
        let text = if c < res.tolerance_cents {
            format!("Nice run. The target tightens to ±{c:.0} cents.")
        } else {
            format!("The target loosens to ±{c:.0} cents for now.")
        };
        ui.label(egui::RichText::new(text).color(theme::INFO.0));
    }
}

/// "How did it feel?": effort, ease and (when a tip was in effect) whether the tip helped, each a
/// row of 0–10 cells. Optional; clicking the chosen value again clears it. Returns true on a change.
fn ratings_ui(ui: &mut egui::Ui, ratings: &mut Ratings, tip: Option<&str>) -> bool {
    ui.add_space(18.0);
    caption(ui, "HOW DID IT FEEL?  (OPTIONAL)");
    ui.add_space(2.0);
    let mut changed = rating_row(ui, "Effort", "0 none · 10 max", &mut ratings.effort);
    changed |= rating_row(ui, "Ease", "0 stuck · 10 free", &mut ratings.ease);
    if let Some(tip) = tip {
        changed |= rating_row(ui, "Last tip helped", "0 no · 10 clicked", &mut ratings.cue_clicked);
        ui.label(
            egui::RichText::new(format!("\u{201C}{tip}\u{201D}")).font(theme::font(12.0)).color(theme::MUTED),
        );
    }
    changed
}

fn rating_row(ui: &mut egui::Ui, label: &str, anchors: &str, value: &mut Option<u8>) -> bool {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).font(theme::font(13.0)).color(theme::TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(anchors).font(theme::font(11.0)).color(theme::MUTED));
        });
    });
    let gap = 3.0;
    let cell = ((ui.available_width() - 10.0 * gap) / 11.0).floor();
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for v in 0..=10u8 {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(cell, 24.0), egui::Sense::click());
            let chosen = *value == Some(v);
            let (fill, stroke, text) = if chosen {
                (theme::INFO.1, theme::INFO.0, theme::INFO.0)
            } else if resp.hovered() {
                (theme::GRID_NATURAL, theme::BORDER, theme::TEXT)
            } else {
                (theme::SURFACE, theme::BORDER, theme::MUTED)
            };
            let p = ui.painter();
            p.rect(
                rect,
                egui::CornerRadius::same(4),
                fill,
                egui::Stroke::new(1.0, stroke),
                egui::StrokeKind::Inside,
            );
            p.text(rect.center(), egui::Align2::CENTER_CENTER, v.to_string(), theme::mono(12.0), text);
            if resp.clicked() {
                *value = if chosen { None } else { Some(v) };
                changed = true;
            }
        }
    });
    changed
}
