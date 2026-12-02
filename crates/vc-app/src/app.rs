//! The main window, laid out after the GNOME HIG navigation split view: a sidebar of pages (Today,
//! Exercises, Free singing, Settings) with the microphone's state at its foot, and the open page
//! beside it. An open exercise fills the window (pitch lane and its card) until it is closed.

use crate::drill::{DrillOutput, DrillView};
use crate::engine::SAMPLE_RATE;
use crate::engine::{
    Command, Engine, Event, Frame, LevelOutcome, LevelResult, LevelStep, MAX_ROUNDS, Phase, StartOptions,
};
use crate::face_meters;
use crate::face_setup::{self, FaceSetup};
use crate::icons;
use crate::lane::{PitchLane, SPAN_S};
use crate::library::Pick;
use crate::record;
use crate::settings::Settings;
use crate::theme;
use crate::today::{TodayAction, TodayPlan};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use vc_core::{Note, SessionId};
use vc_dsp::setup::SilenceReport;
use vc_log::{LogWriter, SessionLog, round};
use vc_vision::{CameraFeed, CameraStatus, FaceStatus, VisionFeed};

/// How long the last note stays on the readout after the voice stops.
const HOLD_S: f64 = 0.6;
/// Level meter range in dBFS.
const METER_MIN_DB: f32 = -70.0;
/// How long the clipping warning stays up after the last clipped sample.
const CLIP_HOLD_S: f64 = 2.0;
/// How long a successful level-check message stays up.
const NOTE_HOLD: Duration = Duration::from_secs(8);

/// Width of the column holding an exercise's card or the note readout.
const CARD_COLUMN: f32 = 360.0;
/// Width of the sidebar.
const SIDEBAR_WIDTH: f32 = 220.0;

type Colors = (Color32, Color32);

/// The pages of the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Today,
    Paths,
    Exercises,
    FreeSinging,
    Settings,
}

impl Page {
    const ALL: [Page; 5] = [Page::Today, Page::Paths, Page::Exercises, Page::FreeSinging, Page::Settings];

    fn title(self) -> &'static str {
        match self {
            Page::Today => "Today",
            Page::Paths => "Paths",
            Page::Exercises => "Exercises",
            Page::FreeSinging => "Free singing",
            Page::Settings => "Settings",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Page::Today => icons::TODAY,
            Page::Paths => icons::PATHS,
            Page::Exercises => icons::EXERCISES,
            Page::FreeSinging => icons::FREE_SINGING,
            Page::Settings => icons::SETTINGS,
        }
    }
}

/// A message about the last level check, shown above the pitch lane.
struct LevelNote {
    text: String,
    colors: Colors,
    expires: Option<Instant>,
}

pub struct VocalCoachApp {
    engine: Engine,
    phase: Phase,
    room: Option<SilenceReport>,
    history: VecDeque<Frame>,
    /// Capture time of the newest frame, seconds, and when it arrived.
    now: f64,
    now_at: Instant,
    /// Frames have arrived since listening started (the clock is live).
    clock_live: bool,
    lane: PitchLane,
    last_voiced: Option<(f64, f32)>,
    level_dbfs: f32,
    mic_volume: Option<f32>,
    last_clip: Option<f64>,
    level_note: Option<LevelNote>,
    /// The page open in the sidebar.
    page: Page,
    /// The learning paths and the lessons done.
    paths: crate::paths::PathsView,
    /// The echo canceller's latest state (sing-along on), and what was last written to the log.
    aec: Option<vc_dsp::aec::AecState>,
    aec_logged: Option<vc_log::EchoCancellerRecord>,
    drill: DrillView,
    /// Drill to start once listening (`--drill`).
    autostart: Option<String>,
    /// Phonation time in the singing windows of this session's takes (the logged
    /// `phonation_seconds`), seconds.
    sung_s: f64,
    /// Camera and face tracking.
    vision: VisionFeed,
    /// Whether the newest tracked frame had a face.
    face_found: bool,
    /// Audio-clock nanoseconds of `now`, to place camera frames on the session clock.
    now_ns: Option<u128>,
    /// Session time of the newest camera frame, seconds.
    camera_t: Option<f64>,
    /// Framing advice and the neutral face.
    face_setup: FaceSetup,
    /// The saved neutral face was looked for (once, when the camera first runs).
    saved_neutral_checked: bool,
    /// Tracked camera frames of the last minute, for the take logs.
    face_history: VecDeque<record::FaceFrame>,
    /// The plan in `plan/current.json`.
    today: TodayPlan,
    /// The ear check (pitch discrimination), when open.
    ear: crate::ear::EarCheck,
    /// The listening quiz, when open.
    quiz: crate::quiz::QuizCard,
    /// Session log; declared after `engine` so the engine (and its audio feed) stops first.
    log: Option<SessionLogger>,
}

/// The session log and what the app needs to fill it.
struct SessionLogger {
    writer: LogWriter,
    session_id: String,
    takes: u32,
    devices_logged: bool,
    /// Camera last written to the log (name).
    camera_logged: Option<String>,
    /// A "save as model" in progress: its outcome arrives here.
    model_save: Option<std::sync::mpsc::Receiver<std::io::Result<vc_log::reference::Reference>>>,
}

impl VocalCoachApp {
    pub fn new(cc: &eframe::CreationContext<'_>, opts: &StartOptions) -> Self {
        theme::install(&cc.egui_ctx);
        let log = vc_log::paths::data_dir().map(|root| {
            let session_id = SessionId::random().to_string();
            let started = jiff::ZonedDateTime::now();
            let settings = Settings::load();
            let style = vc_log::styles::or_default(settings.style.as_deref());
            if settings.style.as_deref().is_some_and(|s| s != style.id) {
                eprintln!("vocal-coach: unknown style {:?} in settings; using {}", settings.style, style.id);
            }
            let log = SessionLog::new(root, &session_id, &started, env!("CARGO_PKG_VERSION"), SAMPLE_RATE)
                .with_style(&style.id);
            SessionLogger {
                writer: LogWriter::spawn(log, settings.record_audio),
                session_id,
                takes: 0,
                devices_logged: false,
                camera_logged: None,
                model_save: None,
            }
        });
        let audio = log.as_ref().map(|l| l.writer.audio_sink());
        let engine = Engine::start(cc.egui_ctx.clone(), opts, audio);
        let vision = {
            let camera = match opts.camera.as_deref() {
                Some("off") => CameraFeed::off(),
                wanted => CameraFeed::start(wanted.map(str::to_string)),
            };
            let models = vc_log::paths::data_dir().map(|d| vc_vision::models::models_dir(&d));
            VisionFeed::start(camera, models)
        };
        let face_setup = FaceSetup::new(Settings::load().backlight_ok);
        Self::build(engine, vision, face_setup, TodayPlan::new(), opts.drill.clone(), log)
    }

    fn build(
        engine: Engine,
        vision: VisionFeed,
        face_setup: FaceSetup,
        today: TodayPlan,
        autostart: Option<String>,
        log: Option<SessionLogger>,
    ) -> Self {
        Self {
            engine,
            phase: Phase::Starting,
            room: None,
            history: VecDeque::new(),
            now: 0.0,
            now_at: Instant::now(),
            clock_live: false,
            lane: PitchLane::default(),
            last_voiced: None,
            level_dbfs: METER_MIN_DB,
            mic_volume: None,
            last_clip: None,
            level_note: None,
            page: Page::Today,
            paths: crate::paths::PathsView::new(vc_log::paths::data_dir()),
            aec: None,
            aec_logged: None,
            drill: DrillView::new(),
            autostart,
            sung_s: 0.0,
            vision,
            face_found: false,
            now_ns: None,
            camera_t: None,
            face_setup,
            saved_neutral_checked: false,
            face_history: VecDeque::new(),
            today,
            ear: crate::ear::EarCheck::default(),
            quiz: crate::quiz::QuizCard::default(),
            log,
        }
    }

    /// The window with no audio device, camera or log, the microphone ready and `plan` as today's
    /// plan: for tests of the layout.
    #[cfg(test)]
    fn preview(ctx: &egui::Context, plan: crate::today::Loaded) -> Self {
        theme::install(ctx);
        let vision = VisionFeed::start(CameraFeed::off(), None);
        let mut app =
            Self::build(Engine::offline(), vision, FaceSetup::new(true), TodayPlan::fixed(plan), None, None);
        app.phase = Phase::Listening;
        app.clock_live = true;
        app.paths = crate::paths::PathsView::new(None);
        app
    }

    fn handle_events(&mut self) {
        for e in self.engine.poll() {
            match e {
                Event::Phase(p) => {
                    if p == Phase::MeasuringRoom {
                        self.history.clear();
                        self.last_voiced = None;
                        self.last_clip = None;
                    }
                    if matches!(p, Phase::CheckingLevel(_)) {
                        self.level_note = None;
                    }
                    if p != Phase::Listening {
                        self.clock_live = false;
                    }
                    self.phase = p;
                }
                Event::Room(r) => {
                    self.room = Some(r);
                    self.log_update(move |s| {
                        s.setup.noise_floor_dbfs = Some(round(f64::from(r.cleaned_floor_dbfs), 1));
                        s.setup.gate_dbfs = Some(round(f64::from(r.gate_dbfs()), 1));
                        s.setup.room_steady = Some(r.is_steady());
                        s.setup.hum_hz = r.hum.map(|h| f64::from(h.mains_hz));
                    });
                }
                Event::MicVolume(v) => {
                    self.mic_volume = Some(v);
                    self.log_update(move |s| s.setup.mic_volume = Some(round(f64::from(v), 3)));
                }
                Event::Level(r) => {
                    if let Some(peak) = r.take.map(|t| round(f64::from(t.peak_dbfs), 1)) {
                        self.log_update(move |s| s.setup.loud_peak_dbfs = Some(peak));
                    }
                    self.level_note = Some(level_note(&r));
                }
                Event::Input(db) => self.level_dbfs = db,
                Event::Aec(a) => {
                    self.aec = Some(a);
                    // Logged when it changes enough to matter (converged, 1 dB, 1 ms).
                    let rec = vc_log::EchoCancellerRecord {
                        converged: a.converged,
                        echo_reduction_db: a.erle_db.map(|v| round(f64::from(v), 0)),
                        delay_ms: a.delay_ms.map(|v| round(f64::from(v), 0)),
                    };
                    if self.aec_logged.as_ref() != Some(&rec) {
                        self.aec_logged = Some(rec.clone());
                        self.log_update(move |s| s.setup.echo_canceller = Some(rec));
                    }
                }
                Event::Frames { frames, now, now_ns, clipped } => {
                    self.now = now;
                    self.now_ns = now_ns;
                    self.now_at = Instant::now();
                    self.clock_live = self.phase == Phase::Listening;
                    if clipped {
                        self.last_clip = Some(now);
                    }
                    self.drill.feed(&frames);
                    // The reference tone heard through the mic is not the singer's line.
                    let hide = self.drill.hides_frames();
                    for f in frames {
                        self.level_dbfs = f.level_dbfs;
                        let f = if hide { Frame { f0_hz: None, ..f } } else { f };
                        if let Some(hz) = f.f0_hz {
                            self.last_voiced = Some((f.t, hz));
                        }
                        self.history.push_back(f);
                    }
                    while self.history.front().is_some_and(|f| f.t < self.now - SPAN_S - 1.0) {
                        self.history.pop_front();
                    }
                }
            }
        }
    }

    fn log_update(&self, f: impl FnOnce(&mut vc_log::Session) + Send + 'static) {
        if let Some(l) = &self.log {
            l.writer.update(f);
        }
    }

    /// Places the newest camera frame on the session clock, takes the face results, and logs the
    /// camera and the neutral face.
    fn poll_camera(&mut self) {
        let frame = self.vision.frame();
        if let (Some(f), Some(ns)) = (&frame, self.now_ns) {
            self.camera_t = Some(vc_vision::camera::session_time(f.ns, self.now, ns));
        }
        let samples = self.vision.samples();
        if let Some(s) = samples.last() {
            self.face_found = s.face.is_some();
        }
        if let Some(ns) = self.now_ns {
            for s in &samples {
                let t = vc_vision::camera::session_time(s.ns, self.now, ns);
                self.face_history.push_back(record::FaceFrame {
                    t,
                    metrics: s.face.as_ref().map(vc_vision::FaceMetrics::from_face),
                });
            }
            while self.face_history.front().is_some_and(|f| f.t < self.now - 60.0) {
                self.face_history.pop_front();
            }
        }
        if self.face_setup.take_backlight_dismissed()
            && let Err(e) = Settings::store_backlight_ok()
        {
            eprintln!("vocal-coach: could not save the settings: {e}");
        }
        // The check takes the pitch lane's place; a drill or a lost camera closes it.
        if self.face_setup.check_open()
            && (self.drill.is_open() || !matches!(self.vision.camera_status(), CameraStatus::Running { .. }))
        {
            self.face_setup.close_check();
        }
        let camera = match self.vision.camera_status() {
            CameraStatus::Running { name, .. } => Some(name),
            _ => None,
        };
        // Once per launch: a neutral face saved with this camera stands in until one is recorded.
        if !self.saved_neutral_checked
            && let Some(cam) = &camera
            && let Some(root) = vc_log::paths::data_dir()
        {
            self.saved_neutral_checked = true;
            if let Some(saved) = vc_log::saved_neutral::load(&root, cam)
                && let Some(n) = face_setup::neutral_from_log(&saved.face)
            {
                self.face_setup.use_saved(n, &saved.recorded_at);
                self.log_update(move |s| {
                    s.setup.neutral_face_recorded = Some(false);
                    s.setup.neutral_face = Some(saved.face);
                    s.setup.neutral_face_saved_at = Some(saved.recorded_at);
                });
            }
        }
        if let Some(n) = self.face_setup.feed(&samples, frame.as_ref()) {
            let logged = face_setup::neutral_log(&n);
            if let (Some(cam), Some(root)) = (&camera, vc_log::paths::data_dir()) {
                let saved = vc_log::saved_neutral::SavedNeutral {
                    recorded_at: jiff::ZonedDateTime::now().strftime("%Y-%m-%dT%H:%M:%S%:z").to_string(),
                    camera: cam.clone(),
                    face: logged.clone(),
                };
                if let Err(e) = vc_log::saved_neutral::save(&root, &saved) {
                    eprintln!("vocal-coach: could not save the neutral face for later sessions: {e}");
                }
            }
            self.log_update(move |s| {
                s.setup.neutral_face_recorded = Some(true);
                s.setup.neutral_face = Some(logged);
                s.setup.neutral_face_saved_at = None;
            });
        }
        let Some(log) = &mut self.log else { return };
        let stats = self.vision.camera_stats();
        if let CameraStatus::Running { name, width, height } = self.vision.camera_status()
            && log.camera_logged.as_ref() != Some(&name)
            // After a few seconds the measured rate is the steady one.
            && stats.frames >= 90
        {
            log.camera_logged = Some(name.clone());
            let camera =
                vc_log::Camera { name, resolution: [width, height], fps: round(f64::from(stats.fps), 1) };
            log.writer.update(move |s| s.devices.camera = Some(camera));
        }
    }

    /// Logs the devices once both are known, and every finished take.
    fn log_takes(&mut self) {
        let output = self.drill.drain_output();
        for o in &output {
            if let DrillOutput::Take(t) = o {
                // Rounded per take like the session file, so the two always agree.
                self.sung_s = round(self.sung_s + round(f64::from(t.result.voiced_s), 2), 2);
            }
        }
        let Some(log) = &mut self.log else { return };
        if let Some(f) = self.ear.take_finished() {
            log.takes += 1;
            log.writer.take(crate::ear::take_record(log.takes, &log.session_id, &f));
        }
        if let Some(f) = self.quiz.take_finished() {
            log.takes += 1;
            log.writer.take(crate::quiz::take_record(log.takes, &log.session_id, &f));
        }
        for s in log.writer.measured() {
            self.drill.measured(s);
        }
        if let Some(rx) = &log.model_save
            && let Ok(r) = rx.try_recv()
        {
            log.model_save = None;
            self.drill.reference_saved(r);
        }
        if !log.devices_logged && self.phase == Phase::Listening {
            log.devices_logged = true;
            let input = self.engine.input().map(|i| vc_log::InputDevice {
                name: i.description.clone(),
                node: i.node_name.clone(),
                sample_rate: SAMPLE_RATE,
                bluetooth: i.is_bluetooth(),
            });
            let output = self.engine.player().ok().map(|p| vc_log::OutputDevice {
                name: p.output().description.clone(),
                node: p.output().node_name.clone(),
                bluetooth: p.output().is_bluetooth(),
                reported_latency_ms: round(p.stats().latest_latency_us as f64 / 1000.0, 1),
                measured_latency_ms: None,
            });
            // Echo cancelling, noise suppression or auto gain on the mic change level and tone.
            let processing = self.engine.input().map_or_else(Vec::new, |i| {
                let props = vc_audio::processing::source_properties(&i.node_name);
                vc_audio::processing::detect(&i.node_name, &i.description, &props)
            });
            if !processing.is_empty() {
                let what: Vec<&str> = processing.iter().map(|p| p.label()).collect();
                self.level_note = Some(LevelNote {
                    text: format!(
                        "This mic input runs through {} before the app hears it, which changes loudness and tone. For accurate measures, pick the raw microphone (--mic) or turn that filter off.",
                        what.join(" and ")
                    ),
                    colors: theme::NEAR,
                    expires: None,
                });
            }
            let processing: Vec<String> = processing.iter().map(|p| p.as_str().to_string()).collect();
            log.writer.update(move |s| {
                s.devices.input = input;
                s.devices.output = output;
                s.setup.input_processing = (!processing.is_empty()).then_some(processing);
            });
        }
        for o in output {
            match o {
                DrillOutput::Take(t) => {
                    log.takes += 1;
                    let face: Vec<_> = self.face_history.iter().copied().collect();
                    let neutral = self.face_setup.neutral();
                    log.writer.take(record::take_record(log.takes, &log.session_id, &t, &face, neutral));
                }
                // Ratings always belong to the take on screen: the last one logged.
                DrillOutput::Rated(r) if log.takes > 0 => log.writer.rate(log.takes, r),
                DrillOutput::Rated(_) => {}
                DrillOutput::KeepReference(req) if log.takes > 0 => {
                    let r = reference_for(&req, &log.session_id, log.takes);
                    let sr = f64::from(SAMPLE_RATE);
                    let window = ((req.from_s * sr) as u64, (req.to_s * sr) as u64);
                    log.model_save = Some(log.writer.save_reference(r, window));
                }
                DrillOutput::KeepReference(_) => {}
                DrillOutput::PlanStarted(id) => log.writer.update(move |s| s.plan_id = Some(id)),
                DrillOutput::Ear(f) => {
                    log.takes += 1;
                    log.writer.take(crate::ear::take_record(log.takes, &log.session_id, &f));
                }
                DrillOutput::Quiz(f) => {
                    log.takes += 1;
                    log.writer.take(crate::quiz::take_record(log.takes, &log.session_id, &f));
                }
            }
        }
    }

    /// Whether an exercise, a listening check or the camera check is open. It fills the window,
    /// and the sidebar waits until it is closed.
    fn activity_open(&self) -> bool {
        self.drill.is_open() || self.ear.is_open() || self.quiz.is_open() || self.face_setup.check_open()
    }

    /// Whether exercises may start: the mic is set up and its clock is running.
    fn ready(&self) -> bool {
        self.phase == Phase::Listening && self.clock_live
    }

    /// The microphone's state in a few words, with its colors.
    fn status(&self) -> (&'static str, Colors) {
        match &self.phase {
            Phase::Starting => ("Starting", theme::INFO),
            Phase::NeedsLevel => ("Set the mic level", theme::INFO),
            Phase::CheckingLevel(_) => ("Setting the mic level", theme::NEAR),
            Phase::MeasuringRoom => ("Measuring the room: stay quiet", theme::NEAR),
            Phase::Listening => ("Listening", theme::GOOD),
            Phase::Failed(_) => ("No microphone", theme::OFF),
        }
    }

    /// The camera and face tracking in a few words.
    fn camera_text(&self) -> String {
        match self.vision.camera_status() {
            CameraStatus::Running { name, .. } => {
                let face = match self.vision.face_status() {
                    FaceStatus::Ready if self.face_found => "face tracked",
                    FaceStatus::Ready => "no face in view",
                    FaceStatus::Loading => "loading face models",
                    FaceStatus::Unavailable(why) if why.contains("missing") || why.contains("damaged") => {
                        "face models missing (run vcoach models fetch)"
                    }
                    FaceStatus::Unavailable(_) => "no face tracking",
                };
                format!("{}: {face}", short_name(&name))
            }
            CameraStatus::Unavailable { name, .. } => format!("{}: busy in another app", short_name(&name)),
            CameraStatus::Searching => "No camera found".into(),
            CameraStatus::Off => "Turned off".into(),
        }
    }

    /// The left sidebar: the pages, then the microphone's state at the bottom.
    fn sidebar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("sidebar-status")
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: 0, right: 0, top: 8, bottom: 18 }))
            .show(ui, |ui| self.sidebar_status(ui));
        ui.add_space(22.0);
        ui.label(egui::RichText::new("Vocal Coach").font(theme::bold(20.0)).color(theme::TEXT));
        ui.add_space(18.0);
        let activity = self.activity_open();
        let locked = activity || matches!(self.phase, Phase::NeedsLevel | Phase::CheckingLevel(_));
        theme::light_hover(ui);
        for page in Page::ALL {
            let selected = self.page == page && !activity;
            let r = ui
                .add_enabled_ui(!locked, |ui| theme::nav_item(ui, page.icon(), page.title(), selected))
                .inner;
            if r.clicked() {
                self.page = page;
            }
        }
        if activity {
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("Close the exercise (Esc) to switch pages.")
                    .font(theme::font(13.0))
                    .color(theme::MUTED),
            );
        }
    }

    /// The foot of the sidebar: the microphone's state, its level and its name.
    fn sidebar_status(&self, ui: &mut egui::Ui) {
        let (text, colors) = self.status();
        theme::pill(ui, text, colors);
        if self.last_clip.is_some_and(|t| self.now - t < CLIP_HOLD_S) {
            ui.add_space(4.0);
            theme::pill(ui, "Too loud: clipping", theme::OFF);
        }
        if self.engine.input().is_some_and(|i| i.is_bluetooth()) {
            ui.add_space(4.0);
            theme::pill(ui, "Bluetooth mic: pitch only", theme::OFF);
        }
        ui.add_space(8.0);
        level_meter(ui, self.level_dbfs, self.room.as_ref());
        ui.add_space(4.0);
        let mic = self.engine.input().map_or("No microphone".to_string(), |i| i.description.clone());
        ui.add(
            egui::Label::new(
                egui::RichText::new(format!("{}  {mic}", icons::MICROPHONE))
                    .font(theme::font(12.5))
                    .color(theme::MUTED),
            )
            .truncate(),
        );
    }

    /// Messages about the last level check and the room, above a page or the pitch lane.
    fn banners(&self, ui: &mut egui::Ui) {
        if let Some(n) = self.level_note.as_ref().filter(|n| n.expires.is_none_or(|t| Instant::now() < t)) {
            banner(ui, &n.text, n.colors);
            ui.add_space(10.0);
        }
        if let Some(r) = self.room.filter(|r| !r.is_steady()) {
            banner(
                ui,
                &format!(
                    "The room was not quiet while measuring (levels varied by {:.0} dB), so soft singing may not \
                     register. Measure again when it is quiet (Settings).",
                    r.spread_db
                ),
                theme::NEAR,
            );
            ui.add_space(10.0);
        }
    }

    /// The Today page: the coach's plan, or what to do without one.
    fn today_page(&mut self, ui: &mut egui::Ui, clock: f64) {
        theme::page_header(
            ui,
            "Today",
            "Your coach's plan for today. Start it, or pick an exercise yourself.",
        );
        self.today.refresh();
        if self.today.loaded == crate::today::Loaded::None {
            let mut browse = false;
            theme::group(ui, "Today's plan", "", |ui| {
                theme::status_page(
                    ui,
                    icons::TODAY,
                    "No plan for today",
                    "Ask your coach for one (the vocal-coach skill writes it), or choose an exercise.",
                );
                ui.vertical_centered(|ui| {
                    browse = ui.add(theme::primary_button("Browse exercises")).clicked()
                });
                ui.add_space(20.0);
            });
            if browse {
                self.page = Page::Exercises;
            }
        } else {
            if let Some(TodayAction::Start(plan, from)) =
                self.today.card(ui, self.drill.plan_run(), self.ready())
            {
                self.drill.start_plan(plan, from, clock, &mut self.engine);
            }
            ui.add_space(24.0);
        }
        if self.sung_s > 0.0 {
            let s = self.sung_s.round() as u64;
            theme::group(ui, "This session", "", |ui| {
                theme::row(ui, true, "Time sung", "Only the time your voice was sounding counts.", |ui| {
                    ui.label(
                        egui::RichText::new(format!("{}:{:02}", s / 60, s % 60)).font(theme::mono(16.0)),
                    );
                });
            });
        }
    }

    /// The Settings page: microphone, sound output, camera, and the technical numbers.
    fn settings_page(&mut self, ui: &mut egui::Ui) -> Option<Command> {
        let mut command = None;
        theme::page_header(
            ui,
            "Settings",
            "The app sets these up by itself. Come here when the pitch line or the sound seems wrong.",
        );
        let can_check = self.phase == Phase::Listening && !self.drill.is_open();
        theme::group(ui, "Microphone", "", |ui| {
            let input = self.engine.input();
            let name = input.map_or("None found".to_string(), |i| i.description.clone());
            theme::row(ui, true, "Device", &name, |ui| {
                if input.is_some_and(|i| i.is_bluetooth()) {
                    theme::pill(ui, "Bluetooth: pitch only", theme::OFF);
                }
            });
            let level = match self.mic_volume {
                Some(v) => format!("Mic volume {:.0}%: your loudest singing does not distort.", v * 100.0),
                None => "Not set yet.".into(),
            };
            if theme::row(ui, false, "Mic level", &level, |ui| {
                ui.add_enabled(can_check, theme::secondary_button("Set again")).clicked()
            }) {
                command = Some(Command::CheckLevel);
            }
            let room = match &self.room {
                Some(r) => {
                    let hum = r.hum.map_or(String::new(), |h| format!(", {:.0} Hz hum removed", h.mains_hz));
                    format!("Background noise {:.0} dBFS{hum}.", r.cleaned_floor_dbfs)
                }
                None => "Not measured yet.".into(),
            };
            if theme::row(ui, false, "Room", &room, |ui| {
                ui.add_enabled(can_check, theme::secondary_button("Measure again")).clicked()
            }) {
                command = Some(Command::MeasureRoom);
            }
            theme::row(
                ui,
                false,
                "Input level",
                "The green mark is where the app starts to hear a voice.",
                |ui| {
                    ui.allocate_ui(Vec2::new(200.0, 18.0), |ui| {
                        level_meter(ui, self.level_dbfs, self.room.as_ref())
                    });
                },
            );
        });
        theme::group(ui, "Sound", "", |ui| {
            let out = match self.engine.player() {
                Ok(p) => p.output().description.clone(),
                Err(_) => "No output found".into(),
            };
            theme::row(ui, true, "Output", &out, |_| {});
            let along = if self.engine.sing_along() {
                match self.aec {
                    Some(a) if a.converged => {
                        format!(
                            "On: the echo canceller removes {:.0} dB of the speakers.",
                            a.erle_db.unwrap_or(0.0)
                        )
                    }
                    Some(a) if a.far_active => "On: learning the room…".to_string(),
                    _ => "On: waiting for sound from the speakers.".to_string(),
                }
            } else {
                "Off: use headphones for the drone and the sing-along exercises.".to_string()
            };
            theme::row(ui, false, "Sing along on the speakers", &along, |_| {});
        });
        let camera_running = matches!(self.vision.camera_status(), CameraStatus::Running { .. });
        theme::group(ui, "Camera", "Optional. Everything works without it.", |ui| {
            theme::row(ui, true, "Camera", &self.camera_text(), |_| {});
        });
        if camera_running {
            self.face_setup.card(ui, &self.vision.face_status());
            ui.add_space(24.0);
        }
        egui::CollapsingHeader::new(egui::RichText::new("Technical details").font(theme::bold(15.0)))
            .id_salt("technical")
            .show(ui, |ui| {
                for line in self.tech_stats() {
                    ui.label(egui::RichText::new(line).font(theme::mono(13.0)).color(theme::MUTED));
                }
            });
        ui.add_space(32.0);
        command
    }

    /// Latencies, dropouts and the camera's rate, for the Technical details section.
    fn tech_stats(&self) -> Vec<String> {
        let mut parts = Vec::new();
        if let Some(r) = &self.room {
            parts.push(format!(
                "Noise floor {:.0} dBFS, voice gate {:.0} dBFS",
                r.cleaned_floor_dbfs,
                r.gate_dbfs()
            ));
        }
        if let Some(s) = self.engine.stats() {
            parts.push(format!("Input latency {:.0} ms", s.reported_latency_us as f64 / 1000.0));
        }
        if let Ok(p) = self.engine.player() {
            // Bluetooth reports less than the real delay (P1-09: 150 ms reported, ~210 measured).
            let ms = p.stats().latest_latency_us as f64 / 1000.0;
            let approx = if p.output().is_bluetooth() { "at least " } else { "" };
            parts.push(format!("Output latency {approx}{ms:.0} ms"));
        }
        if let Some(s) = self.engine.stats() {
            let out_errors = self.engine.player().map_or(0, |p| p.stats().stream_errors);
            parts.push(format!("Dropouts {}", s.dropped_samples + s.stream_errors + out_errors));
        }
        if matches!(self.vision.camera_status(), CameraStatus::Running { .. }) {
            let c = self.vision.camera_stats();
            // How far the newest frame trails the audio: the camera's own delay, ~30 ms.
            let lag = self.camera_t.map(|t| (self.now - t) * 1000.0);
            parts.push(match lag {
                Some(ms) => format!("Camera {:.0} fps, {ms:.0} ms behind the audio", c.fps),
                None => format!("Camera {:.0} fps", c.fps),
            });
            if self.vision.face_status() == FaceStatus::Ready {
                parts.push(format!("Face tracking {:.0} ms a frame", self.vision.face_stats().track_ms));
            }
        }
        if parts.is_empty() {
            parts.push("Nothing measured yet.".into());
        }
        parts
    }

    fn readout(&self, ui: &mut egui::Ui) {
        let current = self.last_voiced.filter(|(t, _)| self.now - t < HOLD_S);
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new("Note").font(theme::bold(13.0)).color(theme::MUTED));
            match current.and_then(|(_, hz)| Note::nearest(f64::from(hz)).map(|n| (hz, n))) {
                Some((hz, (note, cents))) => {
                    let cents = cents as f32;
                    ui.label(
                        egui::RichText::new(note.to_string()).font(theme::bold(88.0)).color(theme::TEXT),
                    );
                    ui.label(
                        egui::RichText::new(format!("{:+.0} cents", cents))
                            .font(theme::bold(22.0))
                            .color(theme::cents_color(cents)),
                    );
                    ui.add_space(10.0);
                    cents_meter(ui, Some(cents));
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!("{hz:.1} Hz"))
                            .font(theme::mono(14.0))
                            .color(theme::MUTED),
                    );
                }
                None => {
                    // Same height as the note layout, so the card does not jump.
                    ui.label(egui::RichText::new(" ").font(theme::bold(88.0)));
                    ui.label(
                        egui::RichText::new("Waiting for your voice")
                            .font(theme::font(18.0))
                            .color(theme::MUTED),
                    );
                    ui.add_space(10.0);
                    cents_meter(ui, None);
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(" ").font(theme::mono(14.0)));
                }
            }
        });
    }

    fn input_card(&self, ui: &mut egui::Ui) {
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new("Input").font(theme::bold(13.0)).color(theme::MUTED));
            ui.add_space(6.0);
            level_meter(ui, self.level_dbfs, self.room.as_ref());
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(format!("{:.0} dBFS", self.level_dbfs.max(METER_MIN_DB)))
                    .font(theme::mono(14.0))
                    .color(theme::MUTED),
            );
            if self.engine.sing_along() {
                let text = match self.aec {
                    Some(a) if a.converged => {
                        format!("Echo canceller: removes {:.0} dB of the speakers", a.erle_db.unwrap_or(0.0))
                    }
                    Some(a) if a.far_active => "Echo canceller: learning the room…".to_string(),
                    _ => "Echo canceller: on, waiting for sound from the speakers".to_string(),
                };
                ui.add_space(4.0);
                ui.label(egui::RichText::new(text).font(theme::font(12.0)).color(theme::MUTED));
            }
        });
    }

    /// The capture clock right now: the newest frame's time plus the time since it arrived. Drill
    /// timing must use this, not the newest frame's time, which goes stale between measurements.
    fn clock(&self) -> f64 {
        self.now + self.now_at.elapsed().as_secs_f64()
    }

    /// Card offering the drills, under the input card.
    fn level_panel(&self, ui: &mut egui::Ui) -> Option<Command> {
        let mut command = None;
        let (title, body, big): (&str, String, Option<String>) = match &self.phase {
            Phase::NeedsLevel => (
                "Set the mic level",
                "First time with this microphone. Sing a long, loud “ah” for four seconds — as loud as \
                 you would ever sing while practicing, like calling to a friend across a big hall. The \
                 app sets the mic so your loudest singing never distorts and soft singing still \
                 registers, and remembers it for this mic."
                    .into(),
                None,
            ),
            Phase::CheckingLevel(LevelStep::GetReady { round, left_s }) => (
                "Get ready",
                if *round == 1 {
                    "Take a breath. When the count ends, sing a long, loud “ah”.".into()
                } else {
                    format!("Once more at the new level (round {round} of {MAX_ROUNDS}). Same loud “ah”.")
                },
                Some(format!("{}", left_s.ceil().max(1.0))),
            ),
            Phase::CheckingLevel(LevelStep::Singing { round, left_s }) => (
                "Sing loud: “ahhh…”",
                format!("Keep going until the count ends. Round {round} of {MAX_ROUNDS}."),
                Some(format!("{}", left_s.ceil().max(1.0))),
            ),
            Phase::CheckingLevel(LevelStep::Adjusting { .. }) => {
                ("Adjusting the mic…", "You can rest for a moment.".into(), None)
            }
            _ => return None,
        };
        ui.add_space((ui.available_height() * 0.18).max(0.0));
        ui.vertical_centered(|ui| {
            ui.set_max_width(560.0);
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new(title).font(theme::bold(28.0)).color(theme::TEXT));
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new(body).font(theme::font(16.0)).color(theme::MUTED));
                    if let Some(n) = big {
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(n).font(theme::bold(88.0)).color(theme::TEXT));
                    }
                    if self.phase == Phase::NeedsLevel {
                        ui.add_space(18.0);
                        ui.horizontal(|ui| {
                            // Center the two buttons.
                            ui.add_space((ui.available_width() - 250.0).max(0.0) / 2.0);
                            if ui
                                .add(theme::primary_button("Start").min_size(Vec2::new(120.0, 34.0)))
                                .clicked()
                            {
                                command = Some(Command::CheckLevel);
                            }
                            ui.add_space(10.0);
                            if ui
                                .add(theme::secondary_button("Skip for now").min_size(Vec2::new(120.0, 34.0)))
                                .clicked()
                            {
                                command = Some(Command::SkipLevel);
                            }
                        });
                    }
                });
            });
        });
        command
    }
}

impl eframe::App for VocalCoachApp {
    /// Closes the session log (its end time) whichever way the window closes, so the digest does
    /// not report the session as unclosed. The engine stops first: the log thread ends only once
    /// the audio feed is gone.
    fn on_exit(&mut self) {
        self.engine.shutdown();
        self.log = None;
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.handle_events();
        self.paths.update(self.drill.plan_run());
        self.poll_camera();
        let clock = self.clock();
        if self.clock_live
            && let Some(id) = self.autostart.take()
            && vc_drills::def::find(&id).is_some()
        {
            self.drill.open(&id);
            self.drill.start_now(clock, &mut self.engine);
        }
        self.drill.update(clock, &mut self.engine);
        self.log_takes();
        let mut command = None;

        egui::Panel::left("sidebar")
            .exact_size(SIDEBAR_WIDTH)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(theme::SIDEBAR).inner_margin(egui::Margin::symmetric(14, 0)))
            .show(ui, |ui| self.sidebar(ui));
        // A hairline along the sidebar's edge (egui's own separator is drawn darker).
        let edge = ui.max_rect().left() + SIDEBAR_WIDTH - 0.5;
        ui.painter().vline(edge, ui.max_rect().y_range(), Stroke::new(1.0, theme::BORDER));

        let canvas = |left: i8, right: i8| {
            egui::Frame::new().fill(theme::CANVAS).inner_margin(egui::Margin {
                left,
                right,
                top: 0,
                bottom: 0,
            })
        };
        let listening = self.phase == Phase::Listening;
        let setting_level = matches!(self.phase, Phase::NeedsLevel | Phase::CheckingLevel(_));
        let failed = matches!(self.phase, Phase::Failed(_));
        let exercise = listening && (self.drill.is_open() || self.ear.is_open() || self.quiz.is_open());
        let free_singing = !exercise && self.page == Page::FreeSinging && !self.face_setup.check_open();

        // The right column: the exercise's card, or the note readout while singing freely.
        if !setting_level && !failed && (exercise || free_singing) {
            egui::Panel::right("card")
                .exact_size(CARD_COLUMN)
                .resizable(false)
                .show_separator_line(false)
                .frame(canvas(0, 24))
                .show(ui, |ui| {
                    ui.add_space(20.0);
                    let range = vc_drills::def::find("pitch-match").map_or((45.0, 57.0), |d| {
                        (f64::from(d.defaults.low.midi()), f64::from(d.defaults.high.midi()))
                    });
                    if self.drill.is_open() && listening {
                        self.drill.panel(ui, clock, &mut self.engine);
                        ui.add_space(12.0);
                        self.input_card(ui);
                    } else if self.ear.is_open() && listening {
                        self.ear.panel(ui, clock, &mut self.engine, range);
                    } else if self.quiz.is_open() && listening {
                        self.quiz.panel(ui, clock, &mut self.engine, range);
                    } else {
                        self.readout(ui);
                        ui.add_space(12.0);
                        self.input_card(ui);
                    }
                });
            let face_on = listening
                && matches!(self.vision.camera_status(), CameraStatus::Running { .. })
                && self.vision.face_status() == FaceStatus::Ready;
            if face_on {
                egui::Panel::right("face")
                    .exact_size(face_meters::WIDTH)
                    .resizable(false)
                    .show_separator_line(false)
                    .frame(canvas(0, 12))
                    .show(ui, |ui| {
                        ui.add_space(20.0);
                        let neutral = self.face_setup.neutral();
                        let face = face_meters::current(&self.face_history, neutral);
                        face_meters::show(ui, face.as_ref(), neutral.is_some());
                    });
            }
        }

        egui::CentralPanel::default().frame(canvas(28, 24)).show(ui, |ui| {
            if let Phase::Failed(msg) = &self.phase {
                ui.add_space(28.0);
                banner(ui, msg, theme::OFF);
                return;
            }
            if setting_level {
                command = command.or(self.level_panel(ui));
                return;
            }
            if self.face_setup.check_open() {
                ui.add_space(20.0);
                self.face_setup.check_view(ui);
                return;
            }
            if exercise || free_singing {
                ui.add_space(20.0);
                self.banners(ui);
                let hidden = self.ear.is_open() || self.quiz.is_open() || self.drill.is_listening();
                if exercise && hidden {
                    // The mic hears the check's tones, so the pitch lane would show which one was
                    // higher (or which notes a chord had) and give the answer away. Hide it until
                    // the check or quiz is closed.
                    ear_lane_hidden(ui);
                    return;
                }
                self.lane.show(ui, &self.history, self.now, &self.drill.overlay());
                return;
            }
            // A page: one centered column that scrolls.
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let side = ((ui.available_width() - theme::PAGE_WIDTH) / 2.0).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(side);
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width().min(theme::PAGE_WIDTH));
                        ui.add_space(8.0);
                        self.banners(ui);
                        match self.page {
                            Page::Today => self.today_page(ui, clock),
                            Page::Paths => {
                                if let Some(plan) = self.paths.show(ui, self.ready()) {
                                    self.drill.start_plan(plan, 0, clock, &mut self.engine);
                                }
                            }
                            Page::Exercises => {
                                if let Some(pick) = crate::library::show(ui, self.ready()) {
                                    match pick {
                                        Pick::Drill(id) => self.drill.open(id),
                                        Pick::EarCheck => self.ear.open(),
                                        Pick::Quiz(f) => self.quiz.open(f),
                                    }
                                }
                            }
                            Page::Settings => command = command.or(self.settings_page(ui)),
                            Page::FreeSinging => {}
                        }
                    });
                });
            });
        });
        if let Some(c) = command {
            self.engine.send(c);
        }
        // Keep animating smoothly while listening; otherwise only on events.
        if self.phase == Phase::Listening {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        }
    }
}

/// The description of a reference kept from take `take` of this session.
fn reference_for(
    req: &crate::drill::ReferenceRequest,
    session_id: &str,
    take: u32,
) -> vc_log::reference::Reference {
    use vc_log::reference::{Reference, Source, pitch};
    let now = jiff::ZonedDateTime::now();
    let id = format!("{}_{session_id}_{take:03}", now.strftime("%Y-%m-%dT%H-%M-%S"));
    let created = now.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string();
    let mut r = Reference::new(id, req.name.clone(), req.drill_id.clone(), Source::Take, created);
    r.pitch = req.sung_midi.map(|m| pitch(f64::from(m)));
    r.target = req.target_midi.map(|m| pitch(f64::from(m)));
    r.cents_error = req.cents_error.map(|c| round(f64::from(c), 1));
    r.duration_s = round(req.to_s - req.from_s, 3);
    r.session_id = Some(session_id.into());
    r.take_index = Some(take);
    r
}

/// Plain-language message for a finished level check.
fn level_note(r: &LevelResult) -> LevelNote {
    let pct = |v: Option<f32>| v.map_or("?".to_string(), |v| format!("{:.0}%", v * 100.0));
    let peak = r.take.map_or(String::new(), |t| format!("{:.0} dBFS", t.peak_dbfs));
    let (text, colors, expires) = match &r.outcome {
        LevelOutcome::Set => (
            format!(
                "Mic level set to {}. Your loudest singing peaks at {peak}, with room to spare.",
                pct(r.after)
            ),
            theme::GOOD,
            Some(Instant::now() + NOTE_HOLD),
        ),
        LevelOutcome::AtMaximum => (
            format!(
                "The mic is at its highest level and your loud singing only reaches {peak}. Sit closer to \
                 the laptop or sing out more, then set the level again."
            ),
            theme::NEAR,
            None,
        ),
        LevelOutcome::AtMinimum => (
            "Even at the lowest mic level your voice distorts. Move further from the laptop, then set the \
             level again."
                .to_string(),
            theme::NEAR,
            None,
        ),
        LevelOutcome::NotVerified => (
            format!(
                "Mic level changed to {}, but there was no round left to confirm it. Set the level again to \
                 check.",
                pct(r.after)
            ),
            theme::NEAR,
            None,
        ),
        LevelOutcome::NoVoice => (
            format!(
                "No singing was heard, so the mic level stayed at {}. Try again with a long, loud “ah”.",
                pct(r.after)
            ),
            theme::NEAR,
            None,
        ),
        LevelOutcome::Unavailable(e) => (
            format!("Could not change the mic volume ({e}). Set it by hand in the system sound settings."),
            theme::OFF,
            None,
        ),
    };
    LevelNote { text, colors, expires }
}

fn banner(ui: &mut egui::Ui, text: &str, (fg, bg): Colors) {
    egui::Frame::new().fill(bg).corner_radius(theme::RADIUS).inner_margin(14).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(text).color(fg));
    });
}

/// What the central area shows during the ear check and the listening quiz, in place of the pitch lane.
fn ear_lane_hidden(ui: &mut egui::Ui) {
    ui.add_space(ui.available_height() * 0.4);
    ui.vertical_centered(|ui| {
        ui.label(
            egui::RichText::new("Listen with your ears only").font(theme::font(22.0)).color(theme::TEXT),
        );
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(
                "The pitch line is hidden during ear training, because the mic hears the tones too.",
            )
            .color(theme::MUTED),
        );
    });
}

/// Horizontal −50…+50 cent meter with a green in-tune zone.
fn cents_meter(ui: &mut egui::Ui, cents: Option<f32>) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
    let p = ui.painter_at(rect);
    let x = |c: f32| rect.center().x + c.clamp(-50.0, 50.0) / 50.0 * rect.width() / 2.0;
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 6.0));
    p.rect_filled(track, CornerRadius::same(3), theme::GRID_NATURAL);
    let zone = Rect::from_x_y_ranges(x(-theme::IN_TUNE_CENTS)..=x(theme::IN_TUNE_CENTS), track.y_range());
    p.rect_filled(zone, CornerRadius::same(3), theme::GOOD.1);
    p.vline(rect.center().x, rect.y_range(), Stroke::new(1.5, theme::TEXT));
    if let Some(c) = cents {
        p.circle_filled(Pos2::new(x(c), rect.center().y), 7.0, theme::cents_color(c));
    }
}

/// Input level bar with the noise floor and the voicing gate marked.
fn level_meter(ui: &mut egui::Ui, level: f32, room: Option<&SilenceReport>) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0), Sense::hover());
    let p = ui.painter_at(rect);
    let x = |db: f32| rect.left() + ((db - METER_MIN_DB) / -METER_MIN_DB).clamp(0.0, 1.0) * rect.width();
    p.rect_filled(rect, CornerRadius::same(3), theme::GRID_NATURAL);
    let voiced_color = match room {
        Some(r) if level >= r.gate_dbfs() => theme::TEXT,
        _ => theme::MUTED,
    };
    let fill = Rect::from_x_y_ranges(rect.left()..=x(level), rect.y_range());
    p.rect_filled(fill, CornerRadius::same(3), if level > -3.0 { theme::OFF.0 } else { voiced_color });
    if let Some(r) = room {
        p.vline(x(r.gate_dbfs()), rect.expand(3.0).y_range(), Stroke::new(2.0, theme::GOOD.0));
    }
    p.rect_stroke(rect, CornerRadius::same(3), Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
}

/// "Integrated Camera: Integrated C" → "Integrated Camera" (V4L2 names repeat the card name).
fn short_name(name: &str) -> &str {
    name.split(':').next().unwrap_or(name).trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    fn window(plan: crate::today::Loaded) -> Harness<'static, VocalCoachApp> {
        Harness::builder()
            .with_size(Vec2::new(1280.0, 820.0))
            .with_theme(egui::Theme::Light)
            .build_eframe(|cc| VocalCoachApp::preview(&cc.egui_ctx, plan))
    }

    fn example_plan() -> crate::today::Loaded {
        let text = include_str!("../../../skill/vocal-coach/references/example-plan.json");
        crate::today::load_on(text, &[], "2026-12-02".parse().unwrap())
    }

    /// Steps the window a few frames (it repaints all the time while listening, so it never settles).
    fn settle(h: &mut Harness<'_, VocalCoachApp>) {
        h.run_steps(12);
    }

    #[test]
    fn the_sidebar_opens_each_page() {
        let mut h = window(crate::today::Loaded::None);
        settle(&mut h);
        assert!(h.query_by_label("No plan for today").is_some());
        h.get_by_label("Browse exercises").click();
        settle(&mut h);
        for d in vc_drills::def::builtin() {
            assert!(h.query_by_label(&d.name).is_some(), "{} is not on the Exercises page", d.name);
        }
        assert!(h.query_by_label("Ear check").is_some());
        h.get_by_label_contains("Settings").click();
        settle(&mut h);
        assert!(h.query_by_label_contains("Technical details").is_some());
        assert!(h.query_by_label("Mic level").is_some());
        h.get_by_label_contains("Free singing").click();
        settle(&mut h);
        assert!(h.query_by_label("Waiting for your voice").is_some());
    }

    #[test]
    fn an_exercise_fills_the_window_until_it_is_closed() {
        let mut h = window(crate::today::Loaded::None);
        settle(&mut h);
        h.get_by_label_contains("Exercises").click();
        settle(&mut h);
        // The first Start is pitch matching's.
        let start = format!("{}  Start", icons::PLAY);
        h.get_all_by_label(&start).next().expect("a Start button").click();
        settle(&mut h);
        assert!(h.state().drill.is_open());
        assert!(h.query_by_label_contains("Close the exercise").is_some());
        // The sidebar waits: Settings does not open over the exercise.
        h.get_by_label_contains("Settings").click();
        settle(&mut h);
        assert_eq!(h.state().page, Page::Exercises);
        h.key_press(egui::Key::Escape);
        settle(&mut h);
        assert!(!h.state().drill.is_open());
        assert!(h.query_by_label("Pitch matching").is_some(), "back on the Exercises page");
    }

    #[test]
    fn a_path_lesson_runs_as_a_plan() {
        let mut h = window(crate::today::Loaded::None);
        settle(&mut h);
        h.get_by_label_contains("Paths").click();
        settle(&mut h);
        assert!(h.query_by_label("1. Wake the voice").is_some());
        assert!(h.query_by_label_contains("Hänschen klein: lines 1–2").is_some());
        assert_eq!(h.get_all_by_label("Next").count(), 2, "each path marks its next lesson");
        let start = format!("{}  Start", icons::PLAY);
        h.get_all_by_label(&start).next().expect("a Start button").click();
        settle(&mut h);
        assert!(h.state().drill.is_open());
        let run = h.state().drill.plan_run().expect("the lesson runs as a plan");
        assert_eq!(run.plan.plan_id, "path-voice-basics-1");
    }

    #[test]
    fn today_shows_the_plan() {
        let mut h = window(example_plan());
        settle(&mut h);
        assert!(h.query_by_label("No plan for today").is_none());
        assert!(h.query_by_label_contains("Today's plan").is_some());
    }

    /// Renders each page to a PNG in `$VC_UI_SHOTS` (needs a GPU or a software Vulkan driver):
    /// `VC_UI_SHOTS=/tmp/shots cargo test -p vc-app ui_screenshots -- --ignored`.
    #[test]
    #[ignore = "renders with wgpu; run by hand to look at the layout"]
    fn ui_screenshots() {
        let dir = std::path::PathBuf::from(std::env::var("VC_UI_SHOTS").expect("set VC_UI_SHOTS"));
        std::fs::create_dir_all(&dir).unwrap();
        let shoot = |plan, clicks: &[&str], name: &str| {
            let mut h = Harness::builder()
                .with_size(Vec2::new(1280.0, 820.0))
                .with_theme(egui::Theme::Light)
                .wgpu()
                .build_eframe(|cc| VocalCoachApp::preview(&cc.egui_ctx, plan));
            settle(&mut h);
            for c in clicks {
                let c = if *c == "Start" { format!("{}  Start", icons::PLAY) } else { c.to_string() };
                h.get_all_by_label_contains(&c).next().unwrap_or_else(|| panic!("no {c}")).click();
                settle(&mut h);
            }
            h.render().expect("render").save(dir.join(format!("{name}.png"))).unwrap();
        };
        shoot(crate::today::Loaded::None, &[], "today-empty");
        shoot(example_plan(), &[], "today-plan");
        shoot(crate::today::Loaded::None, &["Paths"], "paths");
        shoot(crate::today::Loaded::None, &["Exercises"], "exercises");
        shoot(crate::today::Loaded::None, &["Settings"], "settings");
        shoot(crate::today::Loaded::None, &["Free singing"], "free-singing");
        shoot(crate::today::Loaded::None, &["Exercises", "Start"], "exercise-open");
    }

    #[test]
    fn a_kept_reference_describes_the_note_and_where_it_came_from() {
        let req = crate::drill::ReferenceRequest {
            drill_id: "pitch-match".into(),
            name: "Pitch match, Dec 3".into(),
            from_s: 12.34,
            to_s: 13.54,
            sung_midi: Some(45.08),
            target_midi: Some(45.0),
            cents_error: Some(8.04),
        };
        let m = reference_for(&req, "a1b2c3", 7);
        assert!(m.id.ends_with("_a1b2c3_007"), "{}", m.id);
        assert_eq!(m.audio, format!("{}.flac", m.id));
        let note = |p: &Option<vc_log::Pitch>| p.as_ref().unwrap().note.clone();
        assert_eq!((note(&m.pitch), note(&m.target)), ("A2".to_string(), "A2".to_string()));
        assert_eq!((m.duration_s, m.cents_error, m.take_index), (1.2, Some(8.0), Some(7)));
        assert!(m.created_at.parse::<jiff::Timestamp>().is_ok(), "{}", m.created_at);
    }
}
