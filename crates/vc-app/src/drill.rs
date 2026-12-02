//! Drills in the window — pitch matching (P1-12), siren and five-note scale (P1-22): setup card,
//! the running take, the result card with one cue and the singer's ratings (P1-15), and a summary
//! after the last take. The drill logic itself lives in `vc-drills`.

use crate::engine::{Engine, Frame};
use crate::lane::Overlay;
use crate::settings::{PitchMatchSettings, Settings};
use crate::theme;
use eframe::egui::{self, Key, Vec2};
use std::collections::HashMap;
use std::sync::Arc;
use vc_audio::Sound;
use vc_core::Note;
use vc_drills::plan::{Listen, Plan};
use vc_drills::{
    Catalog, CuePicker, CueType, Detail, Drill, DrillDef, DrillEvent, DrillKind, Feedback, Focus, LevelPoint,
    Outcome, Params, Shape, Stage, TakeEvent, TakeResult, Task, Tone, cue, focus_of,
};
use vc_dsp::notes::PitchPoint;
use vc_log::reference::{self, Reference};
use vc_log::{Cue, Ratings};
use vc_synth::{Speaker, reference_tone, siren_tone};

/// Notes offered in the range pickers.
const PICK_LOW: i32 = 36; // C2
const PICK_HIGH: i32 = 84; // C6

/// What the drill area shows.
enum State {
    Closed,
    Setup,
    Running(Box<Running>),
    Summary {
        hits: usize,
        takes: usize,
        median_abs_cents: Option<f32>,
        tolerance_cents: f32,
    },
    /// A listening block of today's plan (the ear check or a quiz) on its own card.
    Listen {
        card: Box<ListenCard>,
        range: (f64, f64),
        finished: bool,
    },
}

/// The card a listening block runs on.
enum ListenCard {
    Ear(crate::ear::EarCheck),
    Quiz(crate::quiz::QuizCard),
}

impl ListenCard {
    fn is_open(&self) -> bool {
        match self {
            ListenCard::Ear(c) => c.is_open(),
            ListenCard::Quiz(c) => c.is_open(),
        }
    }

    fn panel(&mut self, ui: &mut egui::Ui, now: f64, engine: &mut Engine, range: (f64, f64)) {
        match self {
            ListenCard::Ear(c) => c.panel(ui, now, engine, range),
            ListenCard::Quiz(c) => c.panel(ui, now, engine, range),
        }
    }

    fn stop(&mut self, now: f64) {
        match self {
            ListenCard::Ear(c) => c.stop(now),
            ListenCard::Quiz(c) => c.stop(now),
        }
    }

    /// The finished check or quiz, once, for the log.
    fn take_finished(&mut self) -> Option<DrillOutput> {
        match self {
            ListenCard::Ear(c) => c.take_finished().map(|f| DrillOutput::Ear(Box::new(f))),
            ListenCard::Quiz(c) => c.take_finished().map(|f| DrillOutput::Quiz(Box::new(f))),
        }
    }
}

/// What the drill hands to the session log, in order.
#[derive(Clone, Debug)]
pub enum DrillOutput {
    Take(Box<FinishedTake>),
    /// New ratings for the most recent take (sent on every change).
    Rated(Ratings),
    /// Keep part of the most recent take as a reference.
    KeepReference(ReferenceRequest),
    /// Today's plan started (its id goes into the session log).
    PlanStarted(String),
    /// A plan's ear check finished.
    Ear(Box<crate::ear::Finished>),
    /// A plan's listening quiz finished.
    Quiz(Box<crate::quiz::Finished>),
}

/// What to keep as a reference, on the session clock: the held note's stable part for a
/// pitch-matching hit (a model take), otherwise the whole sung part of the take.
#[derive(Clone, Debug, PartialEq)]
pub struct ReferenceRequest {
    pub drill_id: String,
    /// Shown in lists: the drill's name and the date.
    pub name: String,
    pub from_s: f64,
    pub to_s: f64,
    /// Pitch matching: the held note, the target and how far off it was.
    pub sung_midi: Option<f32>,
    pub target_midi: Option<f32>,
    pub cents_error: Option<f32>,
}

/// Loudness of a model take when played back (RMS, dBFS), like the reference tones.
const MODEL_RMS_DBFS: f32 = -18.0;
/// Fade at both ends of a model take, seconds.
const MODEL_FADE_S: f32 = 0.03;

/// A recorded model take made ready to play as a reference: resampled to the output rate,
/// cut to `dur_s`, faded in and out, and brought to the reference tones' loudness.
pub fn prepare_model(samples: &[f32], from_sr: u32, to_sr: u32, dur_s: f32) -> Vec<f32> {
    let ratio = f64::from(from_sr) / f64::from(to_sr);
    let len = (((samples.len() as f64) / ratio) as usize).min((dur_s * to_sr as f32) as usize);
    let mut out: Vec<f32> = (0..len)
        .map(|i| {
            let x = i as f64 * ratio;
            let (k, f) = (x.floor() as usize, (x - x.floor()) as f32);
            let a = samples.get(k).copied().unwrap_or(0.0);
            let b = samples.get(k + 1).copied().unwrap_or(a);
            a + (b - a) * f
        })
        .collect();
    let mean = out.iter().sum::<f32>() / out.len().max(1) as f32;
    out.iter_mut().for_each(|v| *v -= mean);
    let fade = ((MODEL_FADE_S * to_sr as f32) as usize).min(len / 2).max(1);
    for i in 0..fade.min(len) {
        let g = i as f32 / fade as f32;
        out[i] *= g;
        out[len - 1 - i] *= g;
    }
    let rms = (out.iter().map(|v| v * v).sum::<f32>() / len.max(1) as f32).sqrt();
    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if rms > 1e-6 {
        let gain = (10f32.powf(MODEL_RMS_DBFS / 20.0) / rms).min(0.7 / peak);
        out.iter_mut().for_each(|v| *v *= gain);
    }
    out
}

/// A scored take with everything the session log needs.
#[derive(Clone, Debug)]
pub struct FinishedTake {
    pub drill_id: String,
    pub params: Params,
    pub result: TakeResult,
    /// The after-take sentence, if the feedback level showed one.
    pub cue: Option<String>,
    /// The cue the singer was trying during this take.
    pub cue_in_effect: Option<Cue>,
    pub tolerance_change: Option<f32>,
    /// Block of today's plan the take belongs to (from 1), if a plan is running.
    pub plan_block: Option<u32>,
    /// The block's probe, if it is one.
    pub probe: Option<vc_drills::plan::Probe>,
    pub take_start_s: f64,
    pub gap_s: f64,
    pub sing_from_s: f64,
    pub sing_to_s: f64,
    pub scored_at_s: f64,
    pub output_delay_s: f64,
    /// Every frame from the start of the tone to the result, as measured (reference leak included).
    pub frames: Vec<Frame>,
    /// Shake-up blocks: the way this take was sung.
    pub variation: Option<vc_drills::def::Variation>,
    /// The plan block's experiment and the day's condition.
    pub experiment: Option<vc_log::ExperimentTag>,
}

struct Running {
    drill: Drill,
    /// Frames of the take in progress.
    frames: Vec<Frame>,
    stage: Stage,
    index: u32,
    task: Task,
    /// Last scored take and its cue.
    result: Option<(TakeResult, String)>,
    tolerance_change: Option<f32>,
    /// Picks the catalog cues (type chosen in setup, changeable on the result card).
    picker: CuePicker,
    /// The cue this take tries out: picked before it (catalog), or the previous take's result
    /// sentence (result tips).
    cue_in_effect: Option<Cue>,
    /// The cue for the next take, shown on the result card.
    next_cue: Option<Cue>,
    /// The singer's ratings of the take on screen.
    ratings: Ratings,
    /// A plan block's cue: tried in every take, instead of picked ones.
    fixed_cue: Option<Cue>,
    /// Block of today's plan being run (from 1).
    plan_block: Option<u32>,
    /// The block's probe, if it is one.
    probe: Option<vc_drills::plan::Probe>,
    /// Phrase takes: the expression of the last take, in sentences, for the result card.
    expression: Vec<String>,
}

/// Today's plan, as far as it has been run in this session.
pub struct PlanRun {
    pub plan: Plan,
    /// The block running, or next to run.
    pub block: usize,
    /// Blocks finished this session.
    pub done: Vec<bool>,
    /// A block of it is on screen (not a free drill).
    active: bool,
}

#[cfg(test)]
impl PlanRun {
    pub fn for_test(plan: Plan, done: Vec<bool>) -> Self {
        Self { plan, block: 0, done, active: false }
    }
}

pub struct DrillView {
    def: DrillDef,
    state: State,
    low: Note,
    high: Note,
    feedback: Feedback,
    /// The singer's pitch-matching references (model takes), newest first.
    models: Vec<Reference>,
    /// Pitch matching uses the model takes as targets instead of tones.
    use_models: bool,
    /// Outcome of the last "save as model" (text, success), shown on the result card.
    model_status: Option<(String, bool)>,
    /// Why the drill did not start (the drone through the speakers), shown on the setup card.
    blocked: Option<String>,
    /// Phrase drill: the line a plan block asks for, passed to the drill when it starts.
    phrase_text: Option<String>,
    /// Imitate drill: which reference (an id, `latest` or `latest:<drill>`), chosen in the setup
    /// or by the plan block.
    imitate_spec: String,
    /// Imitate drill: the audio of the part being imitated, and its sample rate.
    imitate_audio: Option<(Vec<f32>, u32)>,
    /// Song drill: the song and phrases, chosen in the setup or by the plan block.
    song_choice: vc_drills::plan::SongPick,
    /// The running plan block's experiment and the day's condition (logged on each take).
    experiment: Option<vc_log::ExperimentTag>,
    /// Where references are read from, when not the data folder (headless rehearsals).
    data_root: Option<std::path::PathBuf>,
    /// Take index whose note was saved, so it is offered once.
    saved_take: Option<u32>,
    /// Contrast drill: the measured takes of the current set of three.
    contrast_set: crate::contrast::ContrastSet,
    /// Contrast drill: the three ways, chosen in the setup.
    contrast_pair: vc_drills::def::ContrastPair,
    /// The physical condition for the next run (straw, cork, ...), chosen in the setup.
    condition: vc_drills::def::Condition,
    catalog: Catalog,
    /// Cue type for the next run.
    cue_type: CueType,
    /// Rendered reference sounds by (low or steady MIDI, top MIDI, length in ms).
    tones: HashMap<(i32, i32, u32), Sound>,
    output: Vec<DrillOutput>,
    plan: Option<PlanRun>,
    /// Show the "How did it feel?" rows on result cards (`rate_takes` in settings.toml; off by
    /// default: the user found rating every take a chore).
    rate_takes: bool,
}

impl DrillView {
    pub fn new() -> Self {
        let def = vc_drills::def::find("pitch-match").expect("pitch-match is built in");
        let settings = Settings::load();
        let rate_takes = settings.rate_takes;
        let cue_type = saved_cue_type(settings.cue_type.as_deref());
        let saved = settings.pitch_match;
        let note = |s: Option<&str>, d: Note| s.and_then(|s| s.parse().ok()).unwrap_or(d);
        let (low, high) = (
            note(saved.as_ref().map(|p| p.low.as_str()), def.defaults.low),
            note(saved.as_ref().map(|p| p.high.as_str()), def.defaults.high),
        );
        let feedback = match saved.as_ref().and_then(|p| p.feedback.as_deref()) {
            Some("live") => Feedback::Live,
            Some("after-take") => Feedback::AfterTake,
            Some("summary") => Feedback::Summary,
            Some("none") => Feedback::None,
            _ if saved.as_ref().is_some_and(|p| p.blind) => Feedback::AfterTake,
            _ => def.defaults.feedback,
        };
        Self {
            def,
            state: State::Closed,
            low,
            high,
            feedback,
            models: load_models(),
            rate_takes,
            use_models: false,
            model_status: None,
            blocked: None,
            phrase_text: None,
            imitate_spec: "latest".into(),
            imitate_audio: None,
            song_choice: vc_drills::plan::SongPick {
                id: vc_songs::builtin::ids().first().map_or(String::new(), |s| s.to_string()),
                phrase: 1,
                phrases: 1,
                verse: 1,
            },
            experiment: None,
            data_root: None,
            saved_take: None,
            contrast_set: Default::default(),
            contrast_pair: Default::default(),
            condition: vc_drills::def::Condition::None,
            catalog: Catalog::builtin(),
            cue_type,
            tones: HashMap::new(),
            output: Vec::new(),
            plan: None,
        }
    }

    pub fn is_open(&self) -> bool {
        !matches!(self.state, State::Closed)
    }

    /// Today's plan as run so far, if one was started this session.
    pub fn plan_run(&self) -> Option<&PlanRun> {
        self.plan.as_ref()
    }

    /// Runs today's plan from block `from` (0-based): no setup card; each block uses the plan's
    /// parameters and cue.
    pub fn start_plan(&mut self, plan: Plan, from: usize, now: f64, engine: &mut Engine) {
        let same = self.plan.as_ref().is_some_and(|r| r.plan == plan);
        if !same {
            self.output.push(DrillOutput::PlanStarted(plan.plan_id.clone()));
            let n = plan.blocks.len();
            self.plan = Some(PlanRun { plan, block: 0, done: vec![false; n], active: false });
        }
        if let Some(r) = &mut self.plan {
            r.block = from.min(r.plan.blocks.len().saturating_sub(1));
        }
        self.start_block(now, engine);
    }

    fn start_block(&mut self, now: f64, engine: &mut Engine) {
        if self.start_listen_block() {
            return;
        }
        let Some(run) = &mut self.plan else { return };
        run.active = true;
        let mut b = run.plan.blocks[run.block].clone();
        with_due_items(&mut b);
        let index = run.block as u32 + 1;
        let Some(def) = vc_drills::def::find(&b.drill_id) else { return };
        self.def = def;
        let self_model = b.cue.as_ref().is_some_and(|c| c.kind == CueType::SelfModel);
        // Model takes set their own cue per take; without any, the block falls back to tones.
        let fixed = b.cue.filter(|c| c.kind != CueType::SelfModel).map(|c| Cue {
            kind: c.kind.as_str().into(),
            id: c.id,
            text: c.text,
        });
        self.phrase_text = b.text;
        self.experiment =
            b.experiment.and_then(|e| Some(vc_log::ExperimentTag { id: e.id, condition: e.condition? }));
        if let Some(r) = b.reference {
            self.imitate_spec = r;
        }
        if let Some(s) = b.song {
            self.song_choice = s;
        }
        self.start_with(b.params, self_model, fixed, Some((index, b.probe)), now, engine);
    }

    /// Puts the plan's current block on screen if it is a listening block (the ear check or a
    /// quiz); returns whether it was one. Needs no audio until the card plays its first stimulus.
    fn start_listen_block(&mut self) -> bool {
        let Some(run) = &mut self.plan else { return false };
        let mut b = run.plan.blocks[run.block].clone();
        if b.listen.is_none() {
            return false;
        }
        with_due_items(&mut b);
        let Some(listen) = &b.listen else { return false };
        run.active = true;
        let index = run.block as u32 + 1;
        let card = match listen {
            Listen::Discrimination => {
                let mut c = crate::ear::EarCheck::default();
                c.open_block(index);
                ListenCard::Ear(c)
            }
            Listen::Quiz { family, answers } => {
                let mut c = crate::quiz::QuizCard::default();
                c.open_block(*family, b.params.reps, answers.clone(), index);
                ListenCard::Quiz(c)
            }
        };
        let range = (f64::from(b.params.low.midi()), f64::from(b.params.high.midi()));
        self.state = State::Listen { card: Box::new(card), range, finished: false };
        true
    }

    /// Logs a listening block once its card has finished and marks the block done.
    fn collect_listen(&mut self) {
        let State::Listen { card, finished, .. } = &mut self.state else { return };
        if let Some(out) = card.take_finished() {
            self.output.push(out);
            *finished = true;
            if let Some(run) = self.plan.as_mut().filter(|p| p.active) {
                run.done[run.block] = true;
            }
        }
    }

    /// Opens the setup card of drill `id` (a built-in drill).
    pub fn open(&mut self, id: &str) {
        if let Some(def) = vc_drills::def::find(id) {
            self.def = def;
        }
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
        let fb = r.drill.params().feedback;
        // Hidden while singing unless live; after the take too when results are held back.
        let hidden = !fb.shows_line() && (r.stage != Stage::Done || !fb.shows_each_result());
        let main = r.task.main_target();
        let mut guides: Vec<f32> = r.task.notes().into_iter().filter(|&n| n != main).collect();
        guides.sort_by(f32::total_cmp);
        guides.dedup();
        Overlay {
            target: Some((main, tolerance)),
            guides,
            hide_line: hidden,
            message: (hidden && r.stage == Stage::Sing).then(|| {
                if fb.shows_each_result() {
                    "Pitch line hidden until the result"
                } else {
                    "Sing by ear: no line this take"
                }
                .to_string()
            }),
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
            let levels: Vec<LevelPoint> =
                frames.iter().map(|f| LevelPoint { t: f.t, dbfs: f.level_dbfs }).collect();
            r.drill.push_levels(&levels);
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

    /// Starts the drill set up on the setup card.
    fn start(&mut self, now: f64, engine: &mut Engine) {
        let mut params = self.def.defaults;
        params.low = self.low;
        params.high = self.high;
        params.feedback = self.feedback;
        params.condition = Some(self.condition).filter(|c| *c != vc_drills::def::Condition::None);
        if self.def.kind == DrillKind::Contrast {
            params.contrast = Some(self.contrast_pair);
        }
        let _ = Settings::store_pitch_match(PitchMatchSettings {
            low: self.low.to_string(),
            high: self.high.to_string(),
            blind: self.feedback != Feedback::Live,
            feedback: Some(self.feedback.as_str().into()),
        });
        if let Some(r) = &mut self.plan {
            r.active = false;
        }
        self.phrase_text = None;
        self.start_with(params, self.use_models, None, None, now, engine);
    }

    /// A take the log writer has measured (voice measures included): kept for the contrast card.
    pub fn measured(&mut self, take: vc_log::TakeSummary) {
        self.contrast_set.add(take);
    }

    fn start_with(
        &mut self,
        params: Params,
        use_models: bool,
        fixed_cue: Option<Cue>,
        plan_block: Option<(u32, Option<vc_drills::plan::Probe>)>,
        now: f64,
        engine: &mut Engine,
    ) {
        let (plan_block, probe) = plan_block.map_or((None, None), |(b, p)| (Some(b), p));
        if plan_block.is_none() {
            self.experiment = None;
        }
        self.blocked = None;
        self.contrast_set.clear();
        // Sound under the voice (the drone, or the reference sung along with) needs headphones,
        // or the echo canceller taking the speakers out of the mic (setting `sing_along`).
        let under_voice = self.def.kind == DrillKind::Drone || (params.along && self.def.kind.has_unison());
        if under_voice
            && !engine.sing_along()
            && let Ok(player) = engine.player()
        {
            let out = player.output();
            let port = vc_audio::active_port(&out.node_name);
            if vc_audio::plays_on_speakers(out, port.as_deref()) == Some(true) {
                let what = if self.def.kind == DrillKind::Drone { "The drone" } else { "Singing along" };
                self.blocked = Some(format!(
                    "{what} needs headphones or the echo canceller: through {} the mic hears the speakers as loud as your voice. Plug in headphones (or pick them with --out), or turn on \"sing_along\" in settings.json, and start again.",
                    out.description
                ));
                self.state = State::Setup;
                return;
            }
        }
        let seed = (now * 1000.0) as u64 ^ 0x9E37_79B9_7F4A_7C15;
        let mut drill = Drill::new(self.def.clone(), params, engine.output_delay_s(), seed)
            .with_text(self.phrase_text.clone());
        if self.def.kind == DrillKind::Imitate {
            let loaded = match &self.data_root {
                Some(root) => load_imitation_from(root, &self.imitate_spec, params.section),
                None => load_imitation(&self.imitate_spec, params.section),
            };
            match loaded {
                Ok((reference, audio, sr)) => {
                    drill = drill.with_reference(reference);
                    self.imitate_audio = Some((audio, sr));
                }
                Err(why) => {
                    self.blocked = Some(why);
                    self.state = State::Setup;
                    return;
                }
            }
        }
        if self.def.kind == DrillKind::Song {
            let s = &self.song_choice;
            let songs = self.songs_dir();
            let section = vc_songs::builtin::find_in(&s.id, songs.as_deref()).and_then(|song| {
                vc_drills::song::section(
                    &song,
                    s.phrase as usize,
                    s.phrases as usize,
                    s.verse as usize,
                    params.low.midi(),
                    params.high.midi(),
                )
            });
            match section {
                Ok(section) => drill = drill.with_song(section),
                Err(why) => {
                    self.blocked = Some(why);
                    self.state = State::Setup;
                    return;
                }
            }
        }
        if use_models && self.def.kind == DrillKind::PitchMatch && !self.models.is_empty() {
            drill = drill.with_models(
                self.models.iter().filter_map(|m| m.pitch.as_ref()).map(|p| p.midi as f32).collect(),
            );
        }
        self.model_status = None;
        self.saved_take = None;
        let mut picker = CuePicker::new(self.cue_type);
        let next_cue = match &fixed_cue {
            Some(_) => None,
            None => catalog_cue(&mut picker, &self.catalog, &self.def.id, Focus::General),
        };
        self.state = State::Running(Box::new(Running {
            drill,
            frames: Vec::new(),
            stage: Stage::Done,
            index: 0,
            task: Task::Single { target: self.low.midi() as f32 },
            result: None,
            tolerance_change: None,
            picker,
            cue_in_effect: None,
            next_cue,
            ratings: Ratings::default(),
            fixed_cue,
            plan_block,
            probe,
            expression: Vec::new(),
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
                DrillEvent::TakeStarted { index, task } => {
                    r.index = index;
                    r.task = task;
                    r.frames.clear();
                    r.result = None;
                    r.cue_in_effect = r.fixed_cue.clone().or_else(|| r.next_cue.take());
                    if let Task::Model { index, .. } = &r.task
                        && let Some(m) = self.models.get(*index as usize)
                    {
                        r.cue_in_effect = Some(Cue {
                            kind: CueType::SelfModel.as_str().into(),
                            id: Some(m.id.clone()),
                            text: format!(
                                "Match your model take ({}, {}).",
                                m.pitch.as_ref().map_or("", |p| p.note.as_str()),
                                short_date(&m.created_at)
                            ),
                        });
                    }
                    r.tolerance_change = None;
                    r.ratings = Ratings::default();
                }
                DrillEvent::Take(TakeEvent::Play(tones)) => {
                    let sound = self.phrase(&tones, engine);
                    engine.play(sound);
                }
                DrillEvent::Take(TakeEvent::Stage(s)) => r.stage = s,
                DrillEvent::Take(TakeEvent::Scored(res)) => {
                    let c = cue::after_take(&res);
                    let shown = r.drill.params().feedback.shows_each_result();
                    r.next_cue = if r.fixed_cue.is_some() {
                        None
                    } else if r.picker.kind == CueType::Result {
                        // The result sentence is only a tip if the singer saw it.
                        shown.then(|| Cue { kind: "result".into(), id: None, text: c.clone() })
                    } else {
                        catalog_cue(&mut r.picker, &self.catalog, &self.def.id, focus_of(Some(&res)))
                    };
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
            r.expression = match &result.detail {
                Detail::Phrase(_) => phrase_expression(&r.frames, sing_from_s, sing_to_s),
                _ => Vec::new(),
            };
            self.output.push(DrillOutput::Take(Box::new(FinishedTake {
                drill_id: self.def.id.clone(),
                params: *r.drill.params(),
                result: result.clone(),
                cue: r.drill.params().feedback.shows_each_result().then(|| cue.clone()),
                cue_in_effect: r.cue_in_effect.clone(),
                tolerance_change: r.tolerance_change,
                plan_block: r.plan_block,
                probe: r.probe.clone(),
                take_start_s: take.started(),
                gap_s: take.gap_s(),
                sing_from_s,
                sing_to_s,
                scored_at_s: now,
                output_delay_s: take.output_delay_s(),
                frames: std::mem::take(&mut r.frames),
                variation: r.drill.variation(),
                experiment: self.experiment.clone(),
            })));
        }
    }

    /// The whole reference as one sound: each tone rendered once per pitch and length (cached),
    /// then placed at its start time.
    fn phrase(&mut self, tones: &[Tone], engine: &Engine) -> Sound {
        let Ok(player) = engine.player() else { return Arc::from(Vec::new()) };
        let speaker = if player.output().is_builtin_analog() { Speaker::Laptop } else { Speaker::FullRange };
        let sr = player.sample_rate();
        let hz = |m: f32| 440.0 * 2f32.powf((m - 69.0) / 12.0);
        let rendered: Vec<(usize, Sound)> = tones
            .iter()
            .map(|t| {
                let ms = (t.dur_s * 1000.0) as u32;
                let sound = match t.shape {
                    Shape::Steady(m) => self
                        .tones
                        .entry((m.round() as i32, m.round() as i32, ms))
                        .or_insert_with(|| reference_tone(hz(m), t.dur_s, sr, speaker).into())
                        .clone(),
                    Shape::Siren { low, top } => self
                        .tones
                        .entry((low.round() as i32, top.round() as i32, ms))
                        .or_insert_with(|| siren_tone(hz(low), hz(top), t.dur_s, sr, speaker).into())
                        .clone(),
                    Shape::Model(i) => self.model_sound(i as usize, t.dur_s, sr),
                    Shape::Recording => match &self.imitate_audio {
                        Some((audio, from_sr)) => prepare_model(audio, *from_sr, sr, t.dur_s).into(),
                        None => Arc::from(Vec::new()),
                    },
                    Shape::Drone(m) => vc_synth::drone(hz(m), t.dur_s, sr, speaker).into(),
                    Shape::Chord { notes, n } => {
                        let f: Vec<f32> = notes[..usize::from(n)].iter().map(|&m| hz(m)).collect();
                        vc_synth::chord(&f, t.dur_s, sr, speaker).into()
                    }
                };
                ((t.start_s * sr as f32).round() as usize, sound)
            })
            .collect();
        if let [(0, only)] = rendered.as_slice() {
            return only.clone();
        }
        let len = rendered.iter().map(|(at, s)| at + s.len()).max().unwrap_or(0);
        let mut out = vec![0.0f32; len];
        for (at, s) in &rendered {
            for (o, v) in out[*at..].iter_mut().zip(s.iter()) {
                *o += v;
            }
        }
        out.into()
    }

    /// Model take `i` ready to play (silence if it cannot be read).
    fn model_sound(&mut self, i: usize, dur_s: f32, sr: u32) -> Sound {
        let (Some(m), Some(root)) = (self.models.get(i), vc_log::paths::data_dir()) else {
            return Arc::from(Vec::new());
        };
        match reference::load_audio(&root, m) {
            Ok((samples, from_sr)) => prepare_model(&samples, from_sr, sr, dur_s).into(),
            Err(e) => {
                eprintln!("vocal-coach: could not read model take {}: {e}", m.id);
                Arc::from(Vec::new())
            }
        }
    }

    /// The app reports how keeping a reference went.
    pub fn reference_saved(&mut self, result: std::io::Result<Reference>) {
        self.model_status = Some(match result {
            Ok(r) => {
                self.models = load_models();
                let how = if r.drill_id == "pitch-match" {
                    "Use it under Target in the setup, or imitate it."
                } else {
                    "Imitate it from a plan, or list it with vcoach reference list."
                };
                (format!("Kept as a reference: {}. {how}", r.name), true)
            }
            Err(e) => (format!("Could not save it: {e}."), false),
        });
    }

    fn finish(&mut self) {
        let State::Running(r) = &self.state else { return };
        let results = r.drill.results();
        let hits = results.iter().filter(|x| x.outcome == Outcome::Hit).count();
        let mut errs: Vec<f32> = results.iter().filter_map(|x| x.cents_error.map(f32::abs)).collect();
        errs.sort_by(|a, b| a.total_cmp(b));
        let median_abs_cents = errs.get(errs.len() / 2).copied();
        let tolerance_cents = r.drill.tolerance_cents();
        if let Some(run) = self.plan.as_mut().filter(|p| p.active) {
            run.done[run.block] = true;
        }
        self.state = State::Summary { hits, takes: results.len(), median_abs_cents, tolerance_cents };
    }

    /// Draws the drill card in the right panel and handles its buttons and keys.
    pub fn panel(&mut self, ui: &mut egui::Ui, now: f64, engine: &mut Engine) {
        let space = ui.input(|i| i.key_pressed(Key::Space));
        let escape = ui.input(|i| i.key_pressed(Key::Escape));
        if matches!(self.state, State::Listen { .. }) {
            let action = self.listen_ui(ui, now, engine, space, escape);
            self.act(action, now, engine);
            return;
        }
        let mut action = None;
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            action = match &self.state {
                State::Closed | State::Listen { .. } => None,
                State::Setup => self.setup_ui(ui),
                State::Running(_) => self.running_ui(ui),
                State::Summary { .. } => self.summary_ui(ui),
            };
        });
        let action = action.or(match (&self.state, space, escape) {
            (_, _, true) => Some(Action::Close),
            (State::Setup, true, _) => Some(Action::Start),
            (State::Running(r), true, _) if r.stage == Stage::Done => Some(Action::Next),
            (State::Summary { .. }, true, _) if self.plan_active() => {
                self.next_block().map(|_| Action::NextBlock).or(Some(Action::Close))
            }
            (State::Summary { .. }, true, _) => Some(Action::Start),
            _ => None,
        });
        self.act(action, now, engine);
    }

    /// A listening block: its card, then the plan's next step once it has finished.
    fn listen_ui(
        &mut self,
        ui: &mut egui::Ui,
        now: f64,
        engine: &mut Engine,
        space: bool,
        escape: bool,
    ) -> Option<Action> {
        if let State::Listen { card, range, .. } = &mut self.state {
            card.panel(ui, now, engine, *range);
        }
        self.collect_listen();
        let State::Listen { card, finished, .. } = &self.state else { return None };
        let (closed, finished) = (!card.is_open(), *finished);
        if closed || escape {
            return Some(Action::Close);
        }
        ui.add_space(12.0);
        let mut action = None;
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(run) = self.plan.as_ref() {
                let b = run.block + 1;
                caption(ui, &format!("PLAN {b}/{} · NOTHING TO SING", run.plan.blocks.len()));
            }
            if finished {
                action = self.plan_next_ui(ui);
            } else {
                ui.label(
                    egui::RichText::new("Answer every question, or stop early: what you answered is kept.")
                        .color(theme::MUTED),
                );
            }
        });
        if finished && space {
            return self.next_block().map(|_| Action::NextBlock).or(Some(Action::Close));
        }
        action
    }

    fn act(&mut self, action: Option<Action>, now: f64, engine: &mut Engine) {
        if matches!(action, Some(Action::Close | Action::NextBlock))
            && let State::Listen { card, .. } = &mut self.state
        {
            // A quiz stopped part way is still logged.
            card.stop(now);
            if let Some(out) = card.take_finished() {
                self.output.push(out);
            }
        }
        match action {
            Some(Action::Start) => self.start(now, engine),
            Some(Action::Next) => {
                if matches!(&self.state, State::Running(r) if r.drill.is_finished()) {
                    self.finish();
                } else {
                    self.next(now, engine);
                }
            }
            Some(Action::NextBlock) => {
                if let Some(next) = self.next_block()
                    && let Some(r) = &mut self.plan
                {
                    r.block = next;
                    self.start_block(now, engine);
                }
            }
            Some(Action::Close) => {
                if let Some(r) = &mut self.plan {
                    r.active = false;
                    // Continue later from the first block not done.
                    r.block = r.done.iter().position(|d| !d).unwrap_or(r.block);
                }
                self.state = State::Closed;
            }
            None => {}
        }
    }

    fn setup_ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        title(ui, &self.def.name);
        ui.label(egui::RichText::new(&self.def.summary).font(theme::font(16.0)).color(theme::TEXT));
        if let Some(why) = &self.blocked {
            ui.add_space(10.0);
            ui.label(egui::RichText::new(why).font(theme::font(15.0)).color(theme::OFF.0));
        }
        ui.add_space(16.0);
        caption(ui, "Range");
        ui.horizontal(|ui| {
            note_picker(ui, "low", &mut self.low);
            ui.label(egui::RichText::new("to").color(theme::MUTED));
            note_picker(ui, "high", &mut self.high);
        });
        if self.low > self.high {
            std::mem::swap(&mut self.low, &mut self.high);
        }
        ui.add_space(14.0);
        caption(ui, "Feedback");
        ui.horizontal_wrapped(|ui| {
            theme::light_hover(ui);
            for f in [Feedback::Live, Feedback::AfterTake, Feedback::Summary, Feedback::None] {
                ui.selectable_value(&mut self.feedback, f, feedback_label(f));
            }
        });
        let every = self.def.defaults.summary_every;
        let explain = match self.feedback {
            Feedback::Live => "Your pitch line and the target band stay visible while you sing.".to_string(),
            Feedback::AfterTake => {
                "The line stays hidden until each result, so you rely on your ear.".to_string()
            }
            Feedback::Summary => {
                format!("No line and no result per take; a short summary every {every} takes.")
            }
            Feedback::None => "No line and no results until the end. Judge each take by feel.".to_string(),
        };
        ui.label(egui::RichText::new(explain).color(theme::MUTED));
        ui.add_space(14.0);
        if self.def.kind == DrillKind::Contrast {
            caption(ui, "Three ways");
            egui::ComboBox::from_id_salt("contrast-pair")
                .selected_text(self.contrast_pair.ways().join(" / "))
                .width(320.0)
                .show_ui(ui, |ui| {
                    for p in vc_drills::def::ContrastPair::ALL {
                        ui.selectable_value(&mut self.contrast_pair, p, p.ways().join(" / "));
                    }
                });
            ui.add_space(14.0);
        }
        caption(ui, "Condition");
        egui::ComboBox::from_id_salt("condition").selected_text(self.condition.label()).width(200.0).show_ui(
            ui,
            |ui| {
                for c in vc_drills::def::Condition::ALL {
                    ui.selectable_value(&mut self.condition, c, c.label());
                }
            },
        );
        if let Some(how) = self.condition.how() {
            ui.label(egui::RichText::new(how).color(theme::MUTED));
        }
        ui.add_space(14.0);
        if self.def.kind == DrillKind::Imitate {
            caption(ui, "Reference");
            let refs = vc_log::paths::data_dir().map(|d| reference::list(&d)).unwrap_or_default();
            if refs.is_empty() {
                ui.label(
                    egui::RichText::new(
                        "No references yet: keep a take with \"Keep as reference\", or import a recording with vcoach reference add.",
                    )
                    .color(theme::MUTED),
                );
            } else {
                let label = |spec: &str| {
                    if spec == "latest" {
                        format!("Newest: {}", refs[0].name)
                    } else {
                        refs.iter().find(|r| r.id == spec).map_or(spec.to_string(), |r| r.name.clone())
                    }
                };
                egui::ComboBox::from_id_salt("imitate-reference")
                    .selected_text(label(&self.imitate_spec))
                    .width(320.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.imitate_spec, "latest".to_string(), label("latest"));
                        for r in &refs {
                            ui.selectable_value(&mut self.imitate_spec, r.id.clone(), &r.name);
                        }
                    });
                ui.label(
                    egui::RichText::new("Its first 15 seconds play, then you copy them.").color(theme::MUTED),
                );
            }
            ui.add_space(14.0);
        }
        if self.def.kind == DrillKind::Song {
            self.song_setup(ui);
            ui.add_space(14.0);
        }
        if self.def.kind == DrillKind::PitchMatch {
            caption(ui, "Target");
            ui.horizontal(|ui| {
                theme::light_hover(ui);
                ui.selectable_value(&mut self.use_models, false, "Piano tone");
                let n = self.models.len();
                ui.add_enabled_ui(n > 0, |ui| {
                    ui.selectable_value(&mut self.use_models, true, format!("My model takes ({n})"));
                });
            });
            let explain = if self.models.is_empty() {
                "No model takes yet: after a good take, choose \"Keep as reference\"."
            } else if self.use_models {
                "Each take plays one of your own good takes; match it."
            } else {
                "A piano-like tone from your range."
            };
            ui.label(egui::RichText::new(explain).color(theme::MUTED));
            ui.add_space(14.0);
        }
        caption(ui, "Tips");
        let types = self.catalog.types_for(&self.def.id);
        if !types.contains(&self.cue_type) {
            self.cue_type = CueType::Result;
        }
        let before = self.cue_type;
        cue_type_picker(ui, "setup-cues", &types, &mut self.cue_type);
        if self.cue_type != before {
            remember_cue_type(self.cue_type);
        }
        let explain = if self.cue_type == CueType::Result {
            "After each take: how it went and one thing to change."
        } else {
            "Before each take: one tip of this kind, picked for what the last take needs."
        };
        ui.label(egui::RichText::new(explain).color(theme::MUTED));
        ui.add_space(14.0);
        let t = self.def.timing;
        let minutes = (f64::from(t.listen_s + t.gap_s + t.sing_s + vc_drills::plan::TAKE_OVERHEAD_S)
            * f64::from(self.def.defaults.reps)
            / 60.0)
            .round()
            .max(1.0);
        ui.label(
            egui::RichText::new(format!("{} takes, about {minutes:.0} minutes.", self.def.defaults.reps))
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
        let types = self.catalog.types_for(&self.def.id);
        let State::Running(r) = &mut self.state else { return None };
        let mut action = None;
        ui.horizontal(|ui| {
            let take = format!("TAKE {} OF {}", r.index, r.drill.params().reps);
            match (r.plan_block, &self.plan) {
                (Some(b), Some(p)) => caption(ui, &format!("PLAN {b}/{} · {take}", p.plan.blocks.len())),
                _ => caption(ui, &take),
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let tol = r.take_tolerance();
                theme::pill(ui, &format!("±{tol:.0} CENTS"), theme::INFO);
                ui.add_space(4.0);
                theme::pill(ui, &feedback_label(r.drill.params().feedback).to_uppercase(), theme::INFO);
            });
        });
        ui.add_space(8.0);
        let fb = r.drill.params().feedback;
        match (r.stage, &r.result) {
            (Stage::Done, Some((res, cue))) => {
                if fb.shows_each_result() {
                    result_ui(ui, res, cue, r.tolerance_change);
                    for line in &r.expression {
                        ui.label(egui::RichText::new(line).font(theme::font(15.0)).color(theme::TEXT));
                    }
                } else {
                    held_back_ui(
                        ui,
                        fb,
                        r.index,
                        r.drill.params().summary_every,
                        r.drill.results(),
                        r.drill.is_finished(),
                    );
                }
                // The third way of a contrast set: all three side by side (always shown: comparing
                // them is the point of the drill).
                if let vc_drills::Task::Contrast { pair, way, .. } = &res.task
                    && *way == pair.ways()[2]
                {
                    ui.add_space(10.0);
                    caption(ui, "The three ways");
                    self.contrast_set.ui(ui);
                }
                // Nothing to rate when nothing was sung.
                let tip = r.cue_in_effect.as_ref().map(|c| c.text.as_str());
                if self.rate_takes && res.outcome != Outcome::Silent && ratings_ui(ui, &mut r.ratings, tip) {
                    self.output.push(DrillOutput::Rated(r.ratings));
                }
                // Any sung take can be kept as a reference to imitate later; a good held note of
                // pitch matching becomes a model take. Only when the result was shown, or the button
                // would give it away.
                if let Some(req) = fb.shows_each_result().then(|| reference_request(&self.def, res)).flatten()
                {
                    ui.add_space(12.0);
                    if self.saved_take == Some(r.index) {
                        if let Some((text, ok)) = &self.model_status {
                            let color = if *ok { theme::GOOD.0 } else { theme::OFF.0 };
                            ui.label(egui::RichText::new(text).font(theme::font(13.0)).color(color));
                        }
                    } else if ui
                        .add(theme::secondary_button("Keep as reference"))
                        .on_hover_text(
                            "Keep this take to imitate later (a good held note becomes a model take).",
                        )
                        .clicked()
                    {
                        self.saved_take = Some(r.index);
                        self.model_status = Some(("Saving…".into(), true));
                        self.output.push(DrillOutput::KeepReference(req));
                    }
                }
                if !r.drill.is_finished()
                    && let Some(c) = &r.fixed_cue
                {
                    ui.add_space(14.0);
                    caption(ui, "Next take");
                    ui.label(
                        egui::RichText::new(format!("Again: {}", c.text))
                            .font(theme::font(15.0))
                            .color(theme::INFO.0),
                    );
                } else if !r.drill.is_finished() {
                    ui.add_space(14.0);
                    caption(ui, "Next take");
                    let mut kind = r.picker.kind;
                    cue_type_picker(ui, "running-cues", &types, &mut kind);
                    if kind != r.picker.kind {
                        // Switched by hand: a cue of the new type for what this take needs.
                        self.cue_type = kind;
                        remember_cue_type(kind);
                        r.picker = CuePicker::new(kind);
                        r.next_cue = if kind == CueType::Result {
                            fb.shows_each_result().then(|| Cue {
                                kind: "result".into(),
                                id: None,
                                text: cue.clone(),
                            })
                        } else {
                            catalog_cue(&mut r.picker, &self.catalog, &self.def.id, focus_of(Some(res)))
                        };
                    }
                    if let Some(c) = r.next_cue.as_ref().filter(|c| c.kind != "result") {
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(format!("Try: {}", c.text))
                                .font(theme::font(15.0))
                                .color(theme::INFO.0),
                        );
                    }
                }
            }
            (stage, _) => {
                let kind = self.def.kind;
                let prompt = self.def.prompt.clone();
                let imagine = r.drill.params().imagine_s.is_some();
                let (title, body): (String, String) = match (stage, kind, &r.task) {
                    (Stage::Gap, DrillKind::IntervalSing, t @ Task::Melody { .. }) if imagine => (
                        t.label(),
                        "Hear the note and the interval in your head, silently. Sing when your turn opens."
                            .into(),
                    ),
                    (Stage::Gap, _, _) if imagine => (
                        "Imagine it".into(),
                        "Hear it again in your head, silently. Sing when your turn opens.".into(),
                    ),
                    (Stage::Listen, DrillKind::PitchMatch, Task::Model { .. }) => {
                        ("Listen".into(), "Hear your model take. Don't sing yet.".into())
                    }
                    (Stage::Listen, DrillKind::Scale, _) => {
                        ("Listen".into(), "Hear the notes go up and back down. Don't sing yet.".into())
                    }
                    (Stage::Listen, DrillKind::Siren, _) => {
                        ("Listen".into(), "Hear the glide up and back down. Don't sing yet.".into())
                    }
                    (Stage::Listen | Stage::Gap, DrillKind::IntervalSing, t @ Task::Melody { .. }) => (
                        t.label(),
                        format!("Hear the first note. Then sing it, and a {} from it.", t.label()),
                    ),
                    (Stage::Listen, DrillKind::IntervalEcho, _) => {
                        ("Listen".into(), "Hear the two notes. Don't sing yet.".into())
                    }
                    (Stage::Listen, DrillKind::MelodyEcho, _) => {
                        ("Listen".into(), "Hear the tune. Don't sing yet.".into())
                    }
                    (Stage::Listen, DrillKind::Drone, _) => {
                        ("Listen".into(), "Hear the drone, then the notes over it. Don't sing yet.".into())
                    }
                    (Stage::Gap, DrillKind::Drone, _) => (
                        "Get ready".into(),
                        "Stay quiet for a moment: the mic is checking it can't hear the drone.".into(),
                    ),
                    (_, DrillKind::Drone, t @ Task::Drone { .. }) => {
                        (t.label(), "Sing the notes against the drone and let each one settle.".into())
                    }
                    (_, DrillKind::IntervalSing, t @ Task::Melody { .. }) => {
                        (t.label(), "Sing the note you heard, then the interval from it.".into())
                    }
                    (_, DrillKind::IntervalEcho, _) => {
                        ("Your turn".into(), "Sing both notes back, one clear step.".into())
                    }
                    (_, DrillKind::MelodyEcho, _) => {
                        ("Your turn".into(), "Sing the tune back, one clear note each.".into())
                    }
                    (Stage::Listen | Stage::Gap, DrillKind::Hiss, Task::Hiss { sound }) => (
                        "Get ready".into(),
                        format!("No tone this time. Take an easy breath; a long \"{sound}\" is next."),
                    ),
                    (Stage::Listen | Stage::Gap, DrillKind::Phrase, Task::Phrase { text, .. }) => (
                        "Get ready".into(),
                        match text {
                            Some(t) => format!("No tone this time. Next: \"{t}\", your way."),
                            None => "No tone this time. Think of the line you will sing and how you want it to go."
                                .into(),
                        },
                    ),
                    (_, DrillKind::Phrase, Task::Phrase { text, max_s }) => (
                        text.as_ref().map_or_else(|| "Your line".into(), |t| format!("\"{t}\"")),
                        format!(
                            "{} Up to {max_s:.0} s; the take ends when you stop.",
                            prompt.clone().unwrap_or_default()
                        ),
                    ),
                    (Stage::Listen | Stage::Gap, DrillKind::Song, Task::Song { section }) => {
                        (section.label.clone(), "Listen and follow the words. Don't sing yet.".into())
                    }
                    (_, DrillKind::Song, Task::Song { section }) => {
                        (section.label.clone(), "Your turn: sing the line back with its words.".into())
                    }
                    (_, DrillKind::Contrast, Task::Contrast { pair, way, .. }) => {
                        let k = pair.ways().iter().position(|w| w == way).unwrap_or(0) + 1;
                        let head = format!("{} ({k} of 3)", way.to_uppercase());
                        let how = vc_drills::def::ContrastPair::prompt(way);
                        match r.stage {
                            Stage::Listen => (head, format!("Hear the note. Then: {how}")),
                            _ => (head, format!("{how} Hold it about two seconds.")),
                        }
                    }
                    (Stage::Listen, _, _) => ("Listen".into(), "Hear the note. Don't sing yet.".into()),
                    (Stage::Gap, _, _) => ("Get ready".into(), "Your turn is next.".into()),
                    (_, DrillKind::PitchMatch, _) => {
                        ("Your turn".into(), "Sing the note back and hold it until it feels settled.".into())
                    }
                    (_, DrillKind::Scale, _) => {
                        ("Your turn".into(), "Sing the notes back, one clear step each.".into())
                    }
                    (_, DrillKind::Siren, _) => (
                        "Your turn".into(),
                        "Glide up to the top and back down, smoothly, on \"oo\" or a lip trill.".into(),
                    ),
                    (_, DrillKind::Hiss, Task::Hiss { sound }) => (
                        format!("\"{}\"", sound.repeat(4)),
                        format!(
                            "A steady \"{sound}\" for as long as is comfortable, like a tyre losing air. Stop before it strains."
                        ),
                    ),
                    (_, DrillKind::VowelLadder, Task::Vowels { vowels, each_s, .. }) => {
                        // The vowel due now, counted from the first sound.
                        let sung = r.drill.take().map_or(0.0, |t| t.voiced_s());
                        let k = ((sung / f64::from(*each_s)) as usize).min(vowels.len().saturating_sub(1));
                        let names: Vec<String> = vowels
                            .iter()
                            .enumerate()
                            .map(|(i, v)| {
                                if i == k {
                                    format!("[{}]", vowel_word(v))
                                } else {
                                    vowel_word(v).to_string()
                                }
                            })
                            .collect();
                        (
                            vowel_word(&vowels[k]).to_uppercase(),
                            format!("One note, no break: {}", names.join(" → ")),
                        )
                    }
                    (_, _, _) => ("Your turn".into(), prompt.unwrap_or_else(|| "Sing the note back.".into())),
                };
                if stage == Stage::Sing && matches!(kind, DrillKind::Sustain | DrillKind::Hiss) {
                    let held = r.drill.take().map_or(0.0, |t| t.holding_s());
                    ui.label(
                        egui::RichText::new(format!("{held:.1} s"))
                            .font(theme::bold(56.0))
                            .color(theme::INFO.0),
                    );
                }
                ui.label(egui::RichText::new(title).font(theme::bold(40.0)).color(theme::TEXT));
                ui.add_space(4.0);
                ui.label(egui::RichText::new(body).font(theme::font(16.0)).color(theme::MUTED));
                if let Task::Song { section } = &r.task {
                    ui.add_space(12.0);
                    caption(ui, &section.title);
                    ui.label(egui::RichText::new(section.text()).font(theme::bold(26.0)).color(theme::TEXT));
                }
                if r.drill.take().is_some_and(|t| t.along()) {
                    ui.add_space(12.0);
                    caption(ui, "Sing along");
                    ui.label(
                        egui::RichText::new(
                            "The reference plays again during your turn: sing with it, in unison.",
                        )
                        .font(theme::font(18.0))
                        .color(theme::TEXT),
                    );
                }
                if let Some(v) = r.drill.variation() {
                    ui.add_space(12.0);
                    caption(ui, &format!("This time: {}", v.label().to_lowercase()));
                    ui.label(egui::RichText::new(v.how()).font(theme::font(18.0)).color(theme::TEXT));
                }
                if let Some(c) = r.drill.params().condition
                    && let Some(how) = c.how()
                {
                    ui.add_space(12.0);
                    caption(ui, c.label());
                    ui.label(egui::RichText::new(how).font(theme::font(16.0)).color(theme::TEXT));
                }
                if let Some(c) = &r.cue_in_effect {
                    ui.add_space(12.0);
                    caption(ui, "This take");
                    ui.label(egui::RichText::new(&c.text).font(theme::font(16.0)).color(theme::INFO.0));
                }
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

    /// Where the singer's own songs are: `songs/` in the data folder (or the rehearsal's).
    fn songs_dir(&self) -> Option<std::path::PathBuf> {
        self.data_root.clone().or_else(vc_log::paths::data_dir).map(|d| d.join("songs"))
    }

    /// Song drill setup: which song, which phrases, which verse.
    fn song_setup(&mut self, ui: &mut egui::Ui) {
        let (songs, _) = vc_songs::builtin::all(self.songs_dir().as_deref());
        caption(ui, "Song");
        let current = songs.iter().find(|s| s.id == self.song_choice.id);
        let name = current.map_or_else(|| self.song_choice.id.clone(), |s| s.title.clone());
        egui::ComboBox::from_id_salt("song").selected_text(name).width(260.0).show_ui(ui, |ui| {
            for s in &songs {
                if ui.selectable_label(s.id == self.song_choice.id, &s.title).clicked() {
                    self.song_choice =
                        vc_drills::plan::SongPick { id: s.id.clone(), phrase: 1, phrases: 1, verse: 1 };
                }
            }
        });
        let Some(song) = songs.iter().find(|s| s.id == self.song_choice.id) else { return };
        let phrases: Vec<String> = song.phrases().map(|(_, ph)| ph.text(0)).collect();
        ui.add_space(8.0);
        caption(ui, "Phrase");
        let k = (self.song_choice.phrase as usize).clamp(1, phrases.len().max(1));
        let short = |i: usize| {
            let t: String = phrases[i - 1].chars().take(32).collect();
            format!("{i}. {t}")
        };
        egui::ComboBox::from_id_salt("song-phrase").selected_text(short(k)).width(260.0).show_ui(ui, |ui| {
            for i in 1..=phrases.len() {
                ui.selectable_value(&mut self.song_choice.phrase, i as u32, short(i));
            }
        });
        ui.horizontal(|ui| {
            ui.label("Phrases in one go");
            for n in 1..=4u32 {
                ui.selectable_value(&mut self.song_choice.phrases, n, n.to_string());
            }
        });
        let verses = song.phrases().map(|(_, ph)| ph.verses).max().unwrap_or(1);
        if verses > 1 {
            ui.horizontal(|ui| {
                ui.label("Verse");
                for v in 1..=verses.min(6) as u32 {
                    ui.selectable_value(&mut self.song_choice.verse, v, v.to_string());
                }
            });
        }
    }

    fn plan_active(&self) -> bool {
        self.plan.as_ref().is_some_and(|p| p.active)
    }

    /// The next block of the running plan not done yet, after the current one.
    fn next_block(&self) -> Option<usize> {
        let r = self.plan.as_ref().filter(|p| p.active)?;
        (r.block + 1..r.plan.blocks.len()).find(|&i| !r.done[i])
    }

    fn summary_ui(&self, ui: &mut egui::Ui) -> Option<Action> {
        let State::Summary { hits, takes, median_abs_cents, tolerance_cents } = &self.state else {
            return None;
        };
        let mut action = None;
        title(ui, &format!("{}: done", self.def.name));
        let what = match self.def.kind {
            DrillKind::PitchMatch => "in tune",
            DrillKind::Scale => "fully in tune",
            DrillKind::Siren => "reached the top",
            DrillKind::Sustain => "held",
            DrillKind::Hiss => "timed",
            DrillKind::VowelLadder => "sung through",
            DrillKind::Messa => "swelled and came back",
            DrillKind::IntervalEcho | DrillKind::IntervalSing | DrillKind::MelodyEcho => {
                "with every step right"
            }
            DrillKind::Drone => "in tune against the drone",
            DrillKind::Phrase => "sung through",
            DrillKind::Imitate => "copied within tolerance",
            DrillKind::Contrast => "held",
            DrillKind::Song => "sung within tolerance",
        };
        ui.label(
            egui::RichText::new(format!("{hits} of {takes} {what}"))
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
        if self.plan_active() {
            return self.plan_next_ui(ui);
        }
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

    /// The plan's next block, with buttons to go on or stop.
    fn plan_next_ui(&self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        if let Some(run) = self.plan.as_ref().filter(|p| p.active) {
            let next = self.next_block();
            match next {
                Some(i) => {
                    let name = vc_drills::plan::drill_name(&run.plan.blocks[i].drill_id);
                    ui.label(
                        egui::RichText::new(format!(
                            "Next in today's plan: {name} (block {} of {}).",
                            i + 1,
                            run.plan.blocks.len()
                        ))
                        .color(theme::MUTED),
                    );
                }
                None => {
                    ui.label(
                        egui::RichText::new("Today's plan is done. Well sung.")
                            .font(theme::font(16.0))
                            .color(theme::GOOD.0),
                    );
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if next.is_some() {
                    if ui.add(theme::primary_button("Next block").min_size(Vec2::new(120.0, 32.0))).clicked()
                    {
                        action = Some(Action::NextBlock);
                    }
                    if ui.add(theme::secondary_button("Stop plan").min_size(Vec2::new(100.0, 32.0))).clicked()
                    {
                        action = Some(Action::Close);
                    }
                } else if ui.add(theme::primary_button("Done").min_size(Vec2::new(100.0, 32.0))).clicked() {
                    action = Some(Action::Close);
                }
            });
            key_hint(ui, if next.is_some() { "for the next block" } else { "to finish" });
        }
        action
    }

    /// A listening block of today's plan is on screen: the pitch lane is hidden, because the mic
    /// hears the stimuli.
    pub fn is_listening(&self) -> bool {
        matches!(self.state, State::Listen { .. })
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
    /// Today's plan: on to the next block.
    NextBlock,
    Close,
}

fn feedback_label(f: Feedback) -> &'static str {
    match f {
        Feedback::Live => "Seen",
        Feedback::AfterTake => "Blind",
        Feedback::Summary => "Summary",
        Feedback::None => "No feedback",
    }
}

/// The result card when results are held back: "take recorded", and in `summary` feedback a
/// summary of the last `every` takes when one is due.
fn held_back_ui(
    ui: &mut egui::Ui,
    fb: Feedback,
    index: u32,
    every: u32,
    results: &[TakeResult],
    finished: bool,
) {
    theme::pill(ui, "TAKE RECORDED", theme::INFO);
    ui.add_space(6.0);
    let due = fb == Feedback::Summary && (index.is_multiple_of(every) || finished);
    if !due {
        let text = match fb {
            Feedback::Summary => {
                let left = every - index % every;
                format!("Summary after {left} more take{}.", if left == 1 { "" } else { "s" })
            }
            _ => "Results come at the end. How did that one feel?".to_string(),
        };
        ui.label(egui::RichText::new(text).font(theme::font(16.0)).color(theme::MUTED));
        return;
    }
    let first = (index - 1) / every * every;
    let block = &results[first as usize..results.len().min(index as usize)];
    let hits = block.iter().filter(|r| r.outcome == Outcome::Hit).count();
    let mut errs: Vec<f32> = block.iter().filter_map(|r| r.cents_error.map(f32::abs)).collect();
    errs.sort_by(f32::total_cmp);
    caption(ui, &format!("TAKES {}–{index}", first + 1));
    ui.label(
        egui::RichText::new(format!("{hits} of {} in tune", block.len()))
            .font(theme::bold(32.0))
            .color(theme::TEXT),
    );
    if let Some(m) = errs.get(errs.len() / 2) {
        ui.label(egui::RichText::new(format!("Typical miss: {m:.0} cents")).font(theme::font(16.0)));
    }
}

/// The pitch-matching model takes, newest first.
/// A due-items block (`items: "due"`): its intervals or answers become the items due for review,
/// from the logs. Without any history the block keeps the plan's own.
fn with_due_items(b: &mut vc_drills::plan::Block) {
    if !b.due_items {
        return;
    }
    let Some(root) = vc_log::paths::data_dir() else { return };
    let (all, _) = vc_log::digest::load_sessions(&root);
    let states = vc_log::ear::states(&vc_log::ear::attempts(&all), vc_log::ear::today());
    let items = vc_log::ear::pick(&states, &b.drill_id, b.due_count());
    b.use_items(&items);
}

/// The kind of tip saved in the settings; result tips when unset or unknown. Model takes are
/// chosen under Target, not here.
fn saved_cue_type(saved: Option<&str>) -> CueType {
    [CueType::Result, CueType::Literal, CueType::External, CueType::Imagery, CueType::Analogy]
        .into_iter()
        .find(|t| Some(t.as_str()) == saved)
        .unwrap_or(CueType::Result)
}

fn remember_cue_type(kind: CueType) {
    if let Err(e) = Settings::store_cue_type(kind.as_str()) {
        eprintln!("vocal-coach: could not remember the tip type: {e}");
    }
}

/// What keeping take `res` as a reference would save, if it can be kept: not silent, not a
/// hiss (no pitch to imitate), and at most [`reference::MAX_S`] long.
fn reference_request(def: &DrillDef, res: &TakeResult) -> Option<ReferenceRequest> {
    if res.outcome == Outcome::Silent || def.kind == DrillKind::Hiss {
        return None;
    }
    let name = format!("{}, {}", def.name, jiff::ZonedDateTime::now().strftime("%b %-d"));
    let pitch_match = def.kind == DrillKind::PitchMatch;
    if let (true, Some(note), Outcome::Hit) = (pitch_match, res.note, res.outcome) {
        let listen = f64::from(def.timing.listen_s);
        return Some(ReferenceRequest {
            drill_id: def.id.clone(),
            name,
            from_s: note.start_s,
            to_s: note.end_s.min(note.start_s + listen),
            sung_midi: Some(note.midi),
            target_midi: Some(res.target_midi),
            cents_error: res.cents_error,
        });
    }
    // The whole sung part: from the first voice to the last, with a little room each side.
    let seg = &res.segmentation;
    let from = seg.notes.iter().map(|n| n.voiced_start_s).chain(seg.glides.iter().map(|g| g.start_s));
    let to = seg.notes.iter().map(|n| n.end_s).chain(seg.glides.iter().map(|g| g.end_s));
    let (from, to) = (from.reduce(f64::min)? - 0.1, to.reduce(f64::max)? + 0.2);
    Some(ReferenceRequest {
        drill_id: def.id.clone(),
        name,
        from_s: from.max(0.0),
        to_s: to.min(from + reference::MAX_S),
        sung_midi: None,
        target_midi: None,
        cents_error: None,
    })
}

/// The reference `spec` names (an id, `latest` or `latest:<drill>`), cut to `section` (default
/// its first [`vc_drills::imitate::MAX_S`] seconds): what the drill scores against, and the audio
/// to play. The error is a sentence for the setup card.
fn load_imitation(
    spec: &str,
    section: Option<[f32; 2]>,
) -> Result<(vc_drills::imitate::ImitateRef, Vec<f32>, u32), String> {
    let root = vc_log::paths::data_dir().ok_or("There is no data folder to read references from.")?;
    load_imitation_from(&root, spec, section)
}

fn load_imitation_from(
    root: &std::path::Path,
    spec: &str,
    section: Option<[f32; 2]>,
) -> Result<(vc_drills::imitate::ImitateRef, Vec<f32>, u32), String> {
    let root = root.to_path_buf();
    let r = reference::find(&root, spec).ok_or_else(|| match spec {
        "latest" => "No references yet: keep a take with \"Keep as reference\", or import a recording with vcoach reference add.".to_string(),
        s if s.starts_with("latest:") => format!("No reference kept from {} yet: keep one of its takes first.", &s[7..]),
        s => format!("There is no reference {s:?} (see vcoach reference list)."),
    })?;
    let fail = |e: std::io::Error| format!("Could not read the reference {}: {e}.", r.name);
    let (audio, sr) = reference::load_audio(&root, &r).map_err(fail)?;
    let track = reference::load_track(&root, &r).map_err(fail)?;
    let len = audio.len() as f32 / sr as f32;
    let [from, to] = section.unwrap_or([0.0, len.min(vc_drills::imitate::MAX_S)]);
    let to = to.min(len);
    if to - from < 0.5 {
        return Err(format!("The section {from:.1}–{to:.1} s is not inside {} ({len:.1} s long).", r.name));
    }
    let frames: Vec<vc_dsp::expression::ExprFrame> = track
        .iter()
        .filter(|f| f.t >= f64::from(from) && f.t < f64::from(to))
        .map(|f| vc_dsp::expression::ExprFrame { t: f.t - f64::from(from), ..*f })
        .collect();
    let cut = audio[(from * sr as f32) as usize..((to * sr as f32) as usize).min(audio.len())].to_vec();
    let imitate =
        vc_drills::imitate::ImitateRef { id: r.id, name: r.name, frames: frames.into(), dur_s: to - from };
    Ok((imitate, cut, sr))
}

/// Pitch-matching references (kept held notes and old model takes): the targets of "my model
/// takes".
fn load_models() -> Vec<Reference> {
    vc_log::paths::data_dir()
        .map(|root| {
            reference::list(&root)
                .into_iter()
                .filter(|m| m.drill_id == "pitch-match" && m.pitch.is_some())
                .collect()
        })
        .unwrap_or_default()
}

/// "Dec 3" from an RFC 3339 time.
fn short_date(rfc3339: &str) -> String {
    rfc3339
        .parse::<jiff::Timestamp>()
        .map(|t| t.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%b %-d").to_string())
        .unwrap_or_else(|_| rfc3339.chars().take(10).collect())
}

/// A catalog cue as logged; `None` with result tips or when the drill has none of the type.
fn catalog_cue(picker: &mut CuePicker, catalog: &Catalog, drill_id: &str, focus: Focus) -> Option<Cue> {
    picker.pick(catalog, drill_id, focus).map(|c| Cue {
        kind: c.kind.as_str().into(),
        id: Some(c.id),
        text: c.text,
    })
}

fn cue_type_picker(ui: &mut egui::Ui, id: &str, types: &[CueType], value: &mut CueType) {
    let shown = egui::RichText::new(value.label()).color(theme::TEXT);
    egui::ComboBox::from_id_salt(id).selected_text(shown).width(200.0).show_ui(ui, |ui| {
        theme::light_hover(ui);
        for &t in types {
            ui.selectable_value(value, t, t.label());
        }
    });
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

/// The card's title: the drill's name.
fn title(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(theme::bold(18.0)).color(theme::TEXT));
}

fn caption(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(theme::bold(13.0)).color(theme::MUTED));
}

fn note_picker(ui: &mut egui::Ui, id: &str, note: &mut Note) {
    let shown = egui::RichText::new(note.to_string()).color(theme::TEXT);
    egui::ComboBox::from_id_salt(id).selected_text(shown).width(70.0).show_ui(ui, |ui| {
        theme::light_hover(ui);
        for m in PICK_LOW..=PICK_HIGH {
            if let Some(n) = Note::from_midi(m) {
                ui.selectable_value(note, n, n.to_string());
            }
        }
    });
}

fn note_name(midi: f32) -> String {
    Note::from_midi(midi.round() as i32).map_or_else(|| "?".into(), |n| n.to_string())
}

/// How a vowel symbol reads to the singer.
fn vowel_word(v: &str) -> &str {
    match v {
        "i" => "ee",
        "e" => "eh",
        "a" => "ah",
        "o" => "oh",
        "u" => "oo",
        other => other,
    }
}

/// The expression of a phrase take's turn, in sentences ([`vc_drills::phrase::describe`]).
fn phrase_expression(frames: &[Frame], from_s: f64, to_s: f64) -> Vec<String> {
    let f: Vec<vc_dsp::expression::ExprFrame> = frames
        .iter()
        .filter(|f| f.t >= from_s && f.t < to_s)
        .map(|f| vc_dsp::expression::ExprFrame {
            t: f.t,
            midi: f.f0_hz.filter(|hz| *hz > 0.0).map(|hz| 69.0 + 12.0 * (hz / 440.0).log2()),
            db: f.level_dbfs,
        })
        .collect();
    vc_dsp::expression::analyze(&f, 0.01).map(|e| vc_drills::phrase::describe(&e)).unwrap_or_default()
}

/// Result card of the battery drills: what was measured, large.
fn battery_result_ui(ui: &mut egui::Ui, res: &TakeResult) {
    let colors = match res.outcome {
        Outcome::Hit => theme::GOOD,
        Outcome::Silent => theme::NEAR,
        _ => theme::NEAR,
    };
    let (pill, big, small): (&str, String, String) = match &res.detail {
        Detail::Sustain(s) => (
            if res.outcome == Outcome::Silent { "NOT HEARD" } else { "HELD" },
            format!("{:.1} s", s.held_s),
            res.cents_error
                .map_or(String::new(), |c| format!("{} {c:+.0} cents", note_name(res.target_midi))),
        ),
        Detail::Contrast(s) => (
            match (&res.task, res.outcome) {
                (_, Outcome::Silent) => "NOT HEARD",
                (vc_drills::Task::Contrast { way, .. }, _) => way,
                _ => "HELD",
            },
            format!("{:.1} s", s.held_s),
            res.cents_error
                .map_or(String::new(), |c| format!("{} {c:+.0} cents", note_name(res.target_midi))),
        ),
        Detail::Hiss(h) => (
            if res.outcome == Outcome::Silent { "NOT HEARD" } else { "TIMED" },
            format!("\"{}\" {:.1} s", h.sound, h.longest_s),
            format!("room {:.0} dBFS", h.floor_dbfs),
        ),
        Detail::Vowels(v) => (
            if res.outcome == Outcome::Hit { "ALL VOWELS" } else { "VOWELS" },
            v.as_ref().map_or("—".into(), |v| format!("{:.0}% sung", v.voiced_share * 100.0)),
            res.cents_error
                .map_or(String::new(), |c| format!("{} {c:+.0} cents", note_name(res.target_midi))),
        ),
        Detail::Messa(m) => (
            if res.outcome == Outcome::Hit { "GOOD SWELL" } else { "SWELL" },
            m.map_or("—".into(), |m| format!("+{:.0} / −{:.0} dB", m.rise_db, m.fall_db)),
            m.map_or(String::new(), |m| {
                let drift =
                    m.cents_per_10db.map_or(String::new(), |c| format!("  ·  pitch {c:+.0} cents per 10 dB"));
                format!("peak at {:.0}%{drift}", m.peak_at * 100.0)
            }),
        ),
        Detail::Phrase(p) => (
            match res.outcome {
                Outcome::Hit => "PHRASE",
                Outcome::Silent => "NOT HEARD",
                _ => "TOO SHORT",
            },
            format!("{:.1} s", p.span_s),
            match (p.low_midi, p.high_midi) {
                (Some(lo), Some(hi)) => {
                    format!("{} to {}  ·  {} notes held", note_name(lo), note_name(hi), p.notes)
                }
                _ => String::new(),
            },
        ),
        _ => ("", String::new(), String::new()),
    };
    theme::pill(ui, pill, colors);
    ui.add_space(6.0);
    ui.label(egui::RichText::new(big).font(theme::bold(40.0)).color(colors.0));
    if !small.is_empty() {
        ui.label(egui::RichText::new(small).font(theme::mono(13.0)).color(theme::MUTED));
    }
}

fn result_ui(ui: &mut egui::Ui, res: &TakeResult, cue: &str, tolerance_change: Option<f32>) {
    if res.leak {
        theme::pill(ui, "MIC HEARD THE SPEAKERS", theme::OFF);
        ui.add_space(6.0);
        ui.label(egui::RichText::new(cue).font(theme::font(16.0)).color(theme::TEXT));
        return;
    }
    match &res.detail {
        Detail::Single => single_result_ui(ui, res),
        Detail::Sustain(_)
        | Detail::Hiss(_)
        | Detail::Vowels(_)
        | Detail::Messa(_)
        | Detail::Phrase(_)
        | Detail::Contrast(_) => battery_result_ui(ui, res),
        Detail::Scale(s) => {
            let n = s.notes.len();
            let colors = match res.outcome {
                Outcome::Hit => theme::GOOD,
                Outcome::Miss if s.hits() * 2 >= n => theme::NEAR,
                Outcome::Miss => theme::OFF,
                _ => theme::NEAR,
            };
            let headline = match res.outcome {
                Outcome::Hit => "ALL IN TUNE".to_string(),
                Outcome::Silent => "NOT HEARD".to_string(),
                Outcome::NoSteadyNote => "NO CLEAR NOTES".to_string(),
                Outcome::Miss => format!("{} OF {n} IN TUNE", s.hits()),
            };
            theme::pill(ui, &headline, colors);
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(format!("{}/{n}", s.hits())).font(theme::bold(40.0)).color(colors.0),
            );
            // Every note: name and cents, green when in tune, dash when not sung.
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 4.0);
                for note in &s.notes {
                    let (text, color) = match note.cents_error {
                        Some(c) => (
                            format!("{} {c:+.0}", note_name(note.target_midi)),
                            if note.hit { theme::GOOD.0 } else { theme::OFF.0 },
                        ),
                        None => (format!("{} –", note_name(note.target_midi)), theme::MUTED),
                    };
                    ui.label(egui::RichText::new(text).font(theme::mono(13.0)).color(color));
                }
            });
        }
        Detail::Melody(m) => melody_result_ui(ui, res, m),
        Detail::Imitate(i) => imitate_result_ui(ui, res, i.as_deref()),
        Detail::Drone(d) => drone_result_ui(ui, res, d),
        Detail::Siren(s) => {
            let (headline, colors) = match res.outcome {
                Outcome::Hit => ("REACHED THE TOP", theme::GOOD),
                Outcome::Silent => ("NOT HEARD", theme::NEAR),
                _ => ("SHORT OF THE TOP", theme::NEAR),
            };
            theme::pill(ui, headline, colors);
            ui.add_space(6.0);
            let high = s.high_midi.map_or_else(|| "—".to_string(), note_name);
            ui.label(egui::RichText::new(high).font(theme::bold(40.0)).color(colors.0));
            let range = match (s.low_midi, s.high_midi) {
                (Some(l), Some(h)) => format!("Range {}–{}", note_name(l), note_name(h)),
                _ => "No range".into(),
            };
            let breaks = match s.breaks.len() {
                0 => "no breaks".to_string(),
                1 => format!("1 break near {}", note_name(s.breaks[0].from_midi.min(s.breaks[0].to_midi))),
                n => format!("{n} breaks"),
            };
            ui.label(
                egui::RichText::new(format!("{range}  ·  target {}  ·  {breaks}", note_name(s.top_midi)))
                    .font(theme::mono(13.0))
                    .color(theme::MUTED),
            );
        }
    }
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

/// Signed whole cents without a "−0".
fn cents(c: f32) -> String {
    format!("{:+.0}", c.round() + 0.0)
}

/// Result card of drone takes: each degree against the drone.
fn drone_result_ui(ui: &mut egui::Ui, res: &TakeResult, d: &vc_drills::DroneScore) {
    let n = d.melody.expected();
    let hits = d.melody.scale.hits();
    let (headline, colors) = match res.outcome {
        _ if d.leak => ("MIC HEARD THE DRONE".to_string(), theme::OFF),
        Outcome::Hit => ("LOCKED IN".to_string(), theme::GOOD),
        Outcome::Silent => ("NOT HEARD".to_string(), theme::NEAR),
        Outcome::NoSteadyNote => ("NO CLEAR NOTES".to_string(), theme::NEAR),
        Outcome::Miss => (format!("{hits} OF {n} IN TUNE"), theme::NEAR),
    };
    theme::pill(ui, &headline, colors);
    ui.add_space(6.0);
    ui.label(egui::RichText::new(format!("{hits}/{n}")).font(theme::bold(40.0)).color(colors.0));
    ui.label(egui::RichText::new(res.task.label()).font(theme::font(14.0)).color(theme::MUTED));
    // Every degree: tempered error, and the pure interval's in brackets.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(10.0, 4.0);
        for (g, n) in d.degrees.iter().zip(&d.melody.scale.notes) {
            let color = if n.hit { theme::GOOD.0 } else { theme::OFF.0 };
            let (text, color) = match (g.et_cents, g.just_cents) {
                (Some(e), Some(j)) => (format!("{}: {} ({})", g.degree, cents(e), cents(j)), color),
                (Some(e), None) => (format!("{}: {}", g.degree, cents(e)), color),
                _ => (format!("{}: –", g.degree), theme::MUTED),
            };
            ui.label(egui::RichText::new(text).font(theme::mono(13.0)).color(color));
        }
    });
    ui.label(
        egui::RichText::new("cents from the tempered note (from the pure interval)")
            .font(theme::mono(12.0))
            .color(theme::MUTED),
    );
}

/// Result card of interval and melody takes: the steps first (their size does not depend on where
/// the singer started), then how many notes were kept.
/// Result card of an imitation: how close, the two pitch lines over each other, and the biggest
/// differences in words.
fn imitate_result_ui(ui: &mut egui::Ui, res: &TakeResult, s: Option<&vc_drills::imitate::ImitateScore>) {
    let Some(s) = s else {
        let text = if res.outcome == Outcome::Silent { "NOT HEARD" } else { "NO CLEAR NOTES" };
        theme::pill(ui, text, theme::NEAR);
        return;
    };
    let colors = match res.outcome {
        Outcome::Hit => theme::GOOD,
        _ if s.similarity >= 70.0 => theme::NEAR,
        _ => theme::OFF,
    };
    theme::pill(ui, if res.outcome == Outcome::Hit { "CLOSE COPY" } else { "COPY" }, colors);
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new(format!("{:.0} / 100", s.similarity)).font(theme::bold(40.0)).color(colors.0),
    );
    ui.label(
        egui::RichText::new(format!(
            "{}  ·  key {:+.0} cents  ·  {:.0}% of its length",
            s.reference_name,
            s.key_offset_cents,
            s.tempo * 100.0
        ))
        .font(theme::mono(13.0))
        .color(theme::MUTED),
    );
    pitch_lines(ui, &s.ref_line, &s.take_line);
    for d in &s.differences {
        ui.label(egui::RichText::new(format!("• {d}")).font(theme::font(15.0)).color(theme::TEXT));
    }
}

/// Two pitch lines over the same time axis: the reference (grey, in the take's key) and the take.
fn pitch_lines(ui: &mut egui::Ui, reference: &[(f64, f32)], take: &[(f64, f32)]) {
    let all = reference.iter().chain(take);
    let (t1, lo, hi) =
        all.fold((0.0f64, f32::MAX, f32::MIN), |(t, lo, hi), &(x, m)| (t.max(x), lo.min(m), hi.max(m)));
    if take.is_empty() || t1 <= 0.0 {
        return;
    }
    let (lo, hi) = (lo - 1.0, hi.max(lo + 4.0) + 1.0);
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width().min(520.0), 120.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, theme::RADIUS, theme::SURFACE);
    let at = |t: f64, m: f32| {
        egui::pos2(
            rect.left() + (t / t1) as f32 * rect.width(),
            rect.bottom() - (m - lo) / (hi - lo) * rect.height(),
        )
    };
    let draw = |line: &[(f64, f32)], color: egui::Color32, width: f32| {
        for w in line.windows(2) {
            // Gaps (silence, or a jump of more than a semitone in one frame) break the line.
            if w[1].0 - w[0].0 <= 0.03 && (w[1].1 - w[0].1).abs() < 1.0 {
                p.line_segment([at(w[0].0, w[0].1), at(w[1].0, w[1].1)], egui::Stroke::new(width, color));
            }
        }
    };
    draw(reference, theme::GRID_C, 4.0);
    draw(take, theme::INFO.0, 2.0);
    ui.label(
        egui::RichText::new("grey: the reference  ·  blue: you").font(theme::font(12.0)).color(theme::MUTED),
    );
}

fn melody_result_ui(ui: &mut egui::Ui, res: &TakeResult, m: &vc_drills::MelodyScore) {
    let (kept, n) = (m.kept(), m.expected());
    let colors = match res.outcome {
        Outcome::Hit => theme::GOOD,
        Outcome::Miss if m.steps_passed() || (kept == n && m.contour_ok()) => theme::NEAR,
        Outcome::Miss => theme::OFF,
        _ => theme::NEAR,
    };
    let headline = match res.outcome {
        Outcome::Hit => "STEPS RIGHT".to_string(),
        Outcome::Silent => "NOT HEARD".to_string(),
        Outcome::NoSteadyNote => "NO CLEAR NOTES".to_string(),
        Outcome::Miss if kept < n => format!("KEPT {kept} OF {n}"),
        Outcome::Miss if !m.contour_ok() => "SHAPE OFF".to_string(),
        Outcome::Miss if m.steps_passed() => "STARTED OFF THE NOTE".to_string(),
        Outcome::Miss => "STEPS OFF".to_string(),
    };
    theme::pill(ui, &headline, colors);
    ui.add_space(6.0);
    let big = m.interval_error_cents().map_or_else(|| format!("{kept}/{n}"), |e| format!("{e:+.0} cents"));
    ui.label(egui::RichText::new(big).font(theme::bold(40.0)).color(colors.0));
    if matches!(res.task, vc_drills::Task::Melody { .. }) {
        ui.label(egui::RichText::new(res.task.label()).font(theme::font(14.0)).color(theme::MUTED));
    }
    // Every step: asked size and its error, green when in tolerance, dash when not sung.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(10.0, 4.0);
        for st in &m.steps {
            let asked = format!("{:+.0}", st.expected_semitones);
            let (text, color) = match st.error_cents {
                Some(e) => (format!("{asked}: {e:+.0}"), if st.hit { theme::GOOD.0 } else { theme::OFF.0 }),
                None => (format!("{asked}: –"), theme::MUTED),
            };
            ui.label(egui::RichText::new(text).font(theme::mono(13.0)).color(color));
        }
    });
    let start = m.start_cents().map_or(String::new(), |o| format!("  ·  first note {o:+.0} cents"));
    ui.label(
        egui::RichText::new(format!("{kept} of {n} notes sung  ·  {} in tune{start}", m.scale.hits()))
            .font(theme::mono(13.0))
            .color(theme::MUTED),
    );
}

fn single_result_ui(ui: &mut egui::Ui, res: &TakeResult) {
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
}

/// "How did it feel?": effort, ease and (when a tip was in effect) whether the tip helped, each a
/// row of 0–10 cells. Optional; clicking the chosen value again clears it. Returns true on a change.
fn ratings_ui(ui: &mut egui::Ui, ratings: &mut Ratings, tip: Option<&str>) -> bool {
    ui.add_space(18.0);
    caption(ui, "How did it feel? (optional)");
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use eframe::egui::{Pos2, Rect};
    use vc_drills::{Break, BreakKind, ScaleNote, ScaleScore, SirenScore};
    use vc_dsp::notes::Segmentation;

    fn result(task: Task, outcome: Outcome, cents_error: Option<f32>, detail: Detail) -> TakeResult {
        TakeResult {
            target_midi: task.main_target(),
            task,
            tolerance_cents: 50.0,
            outcome,
            note: None,
            cents_error,
            voiced_s: 3.0,
            segmentation: Segmentation::default(),
            detail,
            leak: false,
        }
    }

    #[test]
    fn an_imitation_loads_its_reference_section_from_the_data_folder() {
        let root = std::env::temp_dir().join(format!("vc-app-imitate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let none = load_imitation_from(&root, "latest:five-note-scale", None).unwrap_err();
        assert!(none.contains("No reference kept from five-note-scale"), "{none}");
        // Two seconds of a sung-like C3 then D3.
        let mut phase = 0.0f32;
        let audio: Vec<f32> = (0..96_000)
            .map(|i| {
                let m = if i < 48_000 { 48.0 } else { 50.0 };
                phase += std::f32::consts::TAU * 440.0 * 2f32.powf((m - 69.0) / 12.0) / 48_000.0;
                0.3 * (1..=8).map(|n| (phase * n as f32).sin() / n as f32).sum::<f32>()
            })
            .collect();
        let r = vc_log::reference::Reference::new(
            "2026-12-04T10-00-00_a1b2c3_002".into(),
            "Scale, Dec 4".into(),
            "five-note-scale".into(),
            vc_log::reference::Source::Take,
            "2026-12-04T10:00:00+01:00".into(),
        );
        vc_log::reference::save(&root, &r, &audio, 48_000).unwrap();
        let (whole, cut, _) = load_imitation_from(&root, "latest:five-note-scale", None).unwrap();
        assert_eq!((whole.dur_s, cut.len()), (2.0, 96_000));
        let (part, cut, _) = load_imitation_from(&root, &r.id, Some([1.0, 1.8])).unwrap();
        assert!((part.dur_s - 0.8).abs() < 1e-6 && cut.len() == 38_400);
        assert!(part.frames.iter().all(|f| f.t < 0.8));
        assert!(part.frames.iter().filter_map(|f| f.midi).all(|m| (m - 50.0).abs() < 0.3));
        assert!(load_imitation_from(&root, &r.id, Some([5.0, 6.0])).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn any_sung_take_can_be_kept_as_a_reference() {
        use vc_dsp::notes::{Glide, GlideKind, SungNote};
        let note = |start: f64, end: f64, midi: f32| SungNote {
            voiced_start_s: start - 0.05,
            start_s: start,
            end_s: end,
            midi,
            steadiness_cents: 5.0,
            drift_cents: 0.0,
            onset_cents: None,
        };
        // A scale: the whole sung part, from the first voice to the last, with room each side.
        let mut scale =
            result(Task::Scale { notes: vec![48.0, 50.0] }, Outcome::Miss, Some(30.0), Detail::Single);
        scale.segmentation.notes = vec![note(10.0, 10.4, 48.0), note(10.5, 11.0, 50.3)];
        scale.segmentation.glides = vec![Glide {
            kind: GlideKind::Release,
            start_s: 11.0,
            end_s: 11.2,
            from_midi: 50.3,
            to_midi: 49.0,
        }];
        let def = vc_drills::def::find("five-note-scale").unwrap();
        let r = reference_request(&def, &scale).unwrap();
        assert!((r.from_s - 9.85).abs() < 1e-9 && (r.to_s - 11.4).abs() < 1e-9, "{r:?}");
        assert_eq!((r.sung_midi, r.drill_id.as_str()), (None, "five-note-scale"));
        assert!(r.name.starts_with("Five-note scale, "), "{}", r.name);
        // A pitch-matching hit: its held note, as a model take.
        let mut hit = result(Task::Single { target: 45.0 }, Outcome::Hit, Some(8.0), Detail::Single);
        hit.note = Some(note(20.0, 23.0, 45.08));
        let def = vc_drills::def::find("pitch-match").unwrap();
        let r = reference_request(&def, &hit).unwrap();
        assert_eq!((r.from_s, r.sung_midi, r.target_midi), (20.0, Some(45.08), Some(45.0)));
        assert!((r.to_s - 20.0 - f64::from(def.timing.listen_s)).abs() < 1e-9);
        // Nothing sung, or a hiss: nothing to keep.
        let silent = result(Task::Single { target: 45.0 }, Outcome::Silent, None, Detail::Single);
        assert_eq!(reference_request(&def, &silent), None);
        let hiss = result(Task::Hiss { sound: "s".into() }, Outcome::Hit, None, Detail::Single);
        assert_eq!(reference_request(&vc_drills::def::find("s-z").unwrap(), &hiss), None);
    }

    /// Texts of one headless frame of the result card.
    fn drawn(res: &TakeResult) -> Vec<String> {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(330.0, 800.0))),
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| result_ui(ui, res, &cue::after_take(res), None));
        let texts = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        out.drop_without_applying_deltas();
        texts
    }

    pub(crate) fn texts_of(f: impl FnMut(&mut egui::Ui)) -> Vec<String> {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(330.0, 800.0))),
            ..Default::default()
        };
        let out = ctx.run_ui(input, f);
        let texts = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        out.drop_without_applying_deltas();
        texts
    }

    #[test]
    fn held_back_feedback_shows_a_summary_only_when_due() {
        let take = |hit: bool, c: f32| {
            result(
                Task::Single { target: 57.0 },
                if hit { Outcome::Hit } else { Outcome::Miss },
                Some(c),
                Detail::Single,
            )
        };
        let results: Vec<TakeResult> =
            vec![take(true, 5.0), take(false, -80.0), take(true, 10.0), take(true, -20.0), take(false, 60.0)];
        let t = texts_of(|ui| held_back_ui(ui, Feedback::Summary, 3, 5, &results[..3], false));
        assert!(t.iter().any(|s| s == "Summary after 2 more takes."), "{t:?}");
        assert!(!t.iter().any(|s| s.contains("in tune")), "no result leaks: {t:?}");
        let t = texts_of(|ui| held_back_ui(ui, Feedback::Summary, 5, 5, &results, false));
        assert!(t.iter().any(|s| s == "TAKES 1–5") && t.iter().any(|s| s == "3 of 5 in tune"), "{t:?}");
        assert!(t.iter().any(|s| s == "Typical miss: 20 cents"), "{t:?}");
        let t = texts_of(|ui| held_back_ui(ui, Feedback::None, 5, 5, &results, false));
        assert!(t.iter().any(|s| s.starts_with("Results come at the end")), "{t:?}");
        // A run that ends between summaries still gets one for its last takes.
        let t = texts_of(|ui| {
            held_back_ui(
                ui,
                Feedback::Summary,
                7,
                5,
                &[results.clone(), results[..2].to_vec()].concat(),
                true,
            )
        });
        assert!(t.iter().any(|s| s == "TAKES 6–7") && t.iter().any(|s| s == "1 of 2 in tune"), "{t:?}");
    }

    #[test]
    fn a_model_take_is_made_ready_to_play() {
        // A quiet 1.5 s recording at 44.1 kHz with a DC offset, played at 48 kHz in a 1.2 s slot.
        let rec: Vec<f32> = (0..66_150).map(|i| 0.02 + 0.01 * (i as f32 * 0.0157).sin()).collect();
        let out = prepare_model(&rec, 44_100, 48_000, 1.2);
        assert_eq!(out.len(), 57_600, "cut to the slot");
        assert!(out[0].abs() < 1e-6 && out[out.len() - 1].abs() < 1e-4, "faded");
        let rms = (out.iter().map(|v| v * v).sum::<f32>() / out.len() as f32).sqrt();
        assert!((20.0 * rms.log10() - MODEL_RMS_DBFS).abs() < 1.0, "as loud as the tones: {rms}");
        assert!(out.iter().all(|v| v.abs() <= 0.7 + 1e-6));
        // A short recording keeps its length.
        assert_eq!(prepare_model(&rec[..24_000], 48_000, 48_000, 1.2).len(), 24_000);
    }

    #[test]
    fn scale_and_siren_results_show_their_details() {
        let notes = [48.0, 50.0, 52.0];
        let scale = ScaleScore {
            notes: notes
                .iter()
                .enumerate()
                .map(|(i, &m)| ScaleNote {
                    target_midi: m,
                    note: None,
                    cents_error: (i < 2).then_some(if i == 1 { -80.0 } else { 6.0 }),
                    hit: i == 0,
                })
                .collect(),
            extra_notes: 0,
        };
        let t = drawn(&result(
            Task::Scale { notes: notes.to_vec() },
            Outcome::Miss,
            Some(-37.0),
            Detail::Scale(scale),
        ));
        for want in ["1 OF 3 IN TUNE", "1/3", "C3 +6", "D3 -80", "E3 –"] {
            assert!(t.iter().any(|s| s == want), "{want} missing from {t:?}");
        }

        let siren = SirenScore {
            top_midi: 57.0,
            low_midi: Some(45.2),
            high_midi: Some(57.1),
            reached: true,
            breaks: vec![Break { t: 1.0, from_midi: 52.0, to_midi: 55.0, kind: BreakKind::Jump }],
        };
        let t = drawn(&result(
            Task::Siren { low: 45.0, top: 57.0 },
            Outcome::Hit,
            Some(10.0),
            Detail::Siren(siren),
        ));
        assert!(t.iter().any(|s| s == "REACHED THE TOP"), "{t:?}");
        assert!(t.iter().any(|s| s.contains("Range A2–A3") && s.contains("1 break near E3")), "{t:?}");
        assert!(t.iter().any(|s| s.contains("flip near E3")), "{t:?}");
    }
}

#[cfg(test)]
mod battery_tests {
    use super::tests::texts_of;
    use super::*;
    use vc_drills::{HissScore, MessaScore, SustainScore};
    use vc_dsp::notes::Segmentation;

    fn res(task: Task, outcome: Outcome, detail: Detail) -> TakeResult {
        TakeResult {
            target_midi: task.main_target(),
            task,
            tolerance_cents: 50.0,
            outcome,
            note: None,
            cents_error: Some(-12.0),
            voiced_s: 3.0,
            segmentation: Segmentation::default(),
            detail,
            leak: false,
        }
    }

    #[test]
    fn melody_results_lead_with_the_steps() {
        let sung = |m: f32, at: f64| vc_dsp::notes::SungNote {
            voiced_start_s: at,
            start_s: at,
            end_s: at + 0.4,
            midi: m,
            steadiness_cents: 5.0,
            drift_cents: 0.0,
            onset_cents: None,
        };
        let task = Task::Melody { notes: vec![48.0, 55.0], note_s: 0.8, heard: 2 };
        let m = vc_drills::score::score_melody(&[48.0, 55.0], &[sung(47.0, 0.0), sung(53.6, 0.6)], 30.0);
        let r = res(task, Outcome::Miss, Detail::Melody(m));
        let t = texts_of(|ui| result_ui(ui, &r, &cue::after_take(&r), None));
        assert!(t.iter().any(|s| s == "STEPS OFF"), "{t:?}");
        assert!(t.iter().any(|s| s == "-40 cents"), "{t:?}");
        assert!(t.iter().any(|s| s == "perfect fifth up"), "{t:?}");
        assert!(t.iter().any(|s| s.contains("first note -100 cents")), "{t:?}");
        let tip = cue::after_take(&r);
        assert!(tip.starts_with("You started about 1 semitone low") && tip.contains("too narrow"), "{tip}");

        // Every step right, but a semitone low from the start: the card says so.
        let m = vc_drills::score::score_melody(&[48.0, 55.0], &[sung(47.0, 0.0), sung(54.0, 0.6)], 30.0);
        let r = res(
            Task::Melody { notes: vec![48.0, 55.0], note_s: 0.8, heard: 2 },
            Outcome::Miss,
            Detail::Melody(m),
        );
        let t = texts_of(|ui| result_ui(ui, &r, &cue::after_take(&r), None));
        assert!(t.iter().any(|s| s == "STARTED OFF THE NOTE"), "{t:?}");
        assert!(cue::after_take(&r).contains("every step was the right size"), "{}", cue::after_take(&r));
    }

    #[test]
    fn drone_results_show_each_degree_and_a_leak() {
        let sung = |m: f32, at: f64| vc_dsp::notes::SungNote {
            voiced_start_s: at,
            start_s: at,
            end_s: at + 0.4,
            midi: m,
            steadiness_cents: 5.0,
            drift_cents: 0.0,
            onset_cents: None,
        };
        let notes = [48.0, 52.0, 55.0];
        let task = Task::Drone { tonic: 48.0, notes: notes.to_vec(), note_s: 0.6 };
        let d = vc_drills::score::score_drone(
            48.0,
            &notes,
            &[sung(48.0, 0.0), sung(51.86, 0.6), sung(55.0, 1.2)],
            &[],
            20.0,
        );
        let r = res(task.clone(), Outcome::Hit, Detail::Drone(Box::new(d)));
        let t = texts_of(|ui| result_ui(ui, &r, &cue::after_take(&r), None));
        assert!(t.iter().any(|s| s == "LOCKED IN") && t.iter().any(|s| s == "3: -14 (+0)"), "{t:?}");
        let gap: Vec<vc_dsp::notes::PitchPoint> =
            (0..50).map(|i| vc_dsp::notes::PitchPoint { t: f64::from(i) * 0.01, midi: Some(48.0) }).collect();
        let d = vc_drills::score::score_drone(48.0, &notes, &[sung(48.0, 0.0)], &gap, 20.0);
        let r = res(task, Outcome::Miss, Detail::Drone(Box::new(d)));
        let t = texts_of(|ui| result_ui(ui, &r, &cue::after_take(&r), None));
        assert!(t.iter().any(|s| s == "MIC HEARD THE DRONE"), "{t:?}");
    }

    #[test]
    fn battery_results_show_what_was_measured() {
        let r = res(
            Task::Sustain { target: 48.0 },
            Outcome::Hit,
            Detail::Sustain(SustainScore { held_s: 12.4, min_s: None }),
        );
        let t = texts_of(|ui| result_ui(ui, &r, &cue::after_take(&r), None));
        assert!(t.iter().any(|s| s == "12.4 s") && t.iter().any(|s| s == "HELD"), "{t:?}");
        let r = res(
            Task::Hiss { sound: "s".into() },
            Outcome::Hit,
            Detail::Hiss(HissScore {
                sound: "s".into(),
                longest_s: 18.2,
                floor_dbfs: -52.0,
                threshold_dbfs: -42.0,
            }),
        );
        let t = texts_of(|ui| result_ui(ui, &r, &cue::after_take(&r), None));
        assert!(t.iter().any(|s| s == "\"s\" 18.2 s"), "{t:?}");
        let m = MessaScore {
            voiced_s: 8.0,
            rise_db: 14.0,
            fall_db: 12.0,
            peak_at: 0.48,
            unevenness_db: 1.0,
            cents_per_10db: Some(-22.0),
            cents_error: Some(-5.0),
        };
        let r = res(Task::Messa { target: 48.0 }, Outcome::Hit, Detail::Messa(Some(m)));
        let t = texts_of(|ui| result_ui(ui, &r, &cue::after_take(&r), None));
        assert!(t.iter().any(|s| s == "+14 / −12 dB"), "{t:?}");
        assert!(t.iter().any(|s| s.contains("pitch -22 cents per 10 dB")), "{t:?}");
        assert!(cue::after_take(&r).contains("flat"));
    }

    #[test]
    fn the_saved_tip_type_comes_back_and_unknown_ones_fall_back_to_result_tips() {
        assert_eq!(saved_cue_type(Some("imagery")), CueType::Imagery);
        assert_eq!(saved_cue_type(Some("external")), CueType::External);
        assert_eq!(saved_cue_type(Some("self-model")), CueType::Result);
        assert_eq!(saved_cue_type(Some("shouting")), CueType::Result);
        assert_eq!(saved_cue_type(None), CueType::Result);
    }

    #[test]
    fn a_plan_runs_its_listening_blocks_between_sung_ones() {
        let plan = vc_drills::plan::parse(
            r#"{"schema_version": 1, "plan_id": "plan-ear", "written_by": "t", "written_at": "2026-12-01T10:00:00Z",
                "focus": "Hear the thirds", "blocks": [
                {"drill_id": "interval-names", "reps": 6, "params": {"answers": ["m3", "M3"]}},
                {"drill_id": "pitch-discrimination"},
                {"drill_id": "pitch-match", "reps": 2}
            ]}"#,
        )
        .unwrap();
        let mut v = DrillView::new();
        v.plan = Some(PlanRun { plan, block: 0, done: vec![false; 3], active: false });
        assert!(v.start_listen_block());
        assert!(v.is_open() && v.is_listening());
        let State::Listen { card, range, .. } = &mut v.state else { panic!() };
        let ListenCard::Quiz(q) = card.as_mut() else { panic!("the first block is the quiz") };
        q.answer_all(*range, 5);
        v.collect_listen();
        assert!(matches!(v.state, State::Listen { finished: true, .. }));
        assert_eq!(v.plan.as_ref().unwrap().done, [true, false, false]);
        assert_eq!(v.next_block(), Some(1));

        v.plan.as_mut().unwrap().block = 1;
        assert!(v.start_listen_block());
        let State::Listen { card, range, .. } = &mut v.state else { panic!() };
        let ListenCard::Ear(e) = card.as_mut() else { panic!("the second block is the ear check") };
        e.answer_all(*range);
        v.collect_listen();
        assert_eq!(v.plan.as_ref().unwrap().done, [true, true, false]);
        assert_eq!(v.next_block(), Some(2));
        // The sung block is not a listening one: it goes through the drill runner (with audio).
        v.plan.as_mut().unwrap().block = 2;
        assert!(!v.start_listen_block());

        let records: Vec<vc_log::TakeRecord> = v
            .drain_output()
            .into_iter()
            .enumerate()
            .map(|(i, o)| match o {
                DrillOutput::Quiz(f) => crate::quiz::take_record(i as u32 + 1, "s1", &f),
                DrillOutput::Ear(f) => crate::ear::take_record(i as u32 + 1, "s1", &f),
                _ => panic!("only listening takes"),
            })
            .collect();
        let got: Vec<(&str, Option<u32>, &str)> = records
            .iter()
            .map(|r| (r.summary.drill_id.as_str(), r.summary.plan_block, r.summary.summary.outcome.as_str()))
            .collect();
        assert_eq!(got, [("interval-names", Some(1), "done"), ("pitch-discrimination", Some(2), "done")]);
        let quiz = records[0].detail.quiz.as_ref().unwrap();
        assert_eq!(quiz.final_set, ["m3", "M3"]);
        assert_eq!(quiz.trials.iter().filter(|t| t.correct).count(), 5);
        assert_eq!(records[0].detail.params["answers"], serde_json::json!(["m3", "M3"]));
    }
}

#[cfg(test)]
#[path = "rehearsal.rs"]
mod rehearsal;
