//! The main window: top bar (app name, mic, status), pitch lane, note readout or drill card, input
//! level, footer.

use crate::drill::{DrillOutput, DrillView};
use crate::engine::SAMPLE_RATE;
use crate::engine::{
    Command, Engine, Event, Frame, LevelOutcome, LevelResult, LevelStep, MAX_ROUNDS, Phase, StartOptions,
};
use crate::face_meters;
use crate::face_setup::{self, FaceSetup};
use crate::lane::{PitchLane, SPAN_S};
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

type Colors = (Color32, Color32);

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
        Self {
            engine: Engine::start(cc.egui_ctx.clone(), opts, audio),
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
            aec: None,
            aec_logged: None,
            drill: DrillView::new(),
            autostart: opts.drill.clone(),
            sung_s: 0.0,
            vision: {
                let camera = match opts.camera.as_deref() {
                    Some("off") => CameraFeed::off(),
                    wanted => CameraFeed::start(wanted.map(str::to_string)),
                };
                let models = vc_log::paths::data_dir().map(|d| vc_vision::models::models_dir(&d));
                VisionFeed::start(camera, models)
            },
            face_found: false,
            now_ns: None,
            camera_t: None,
            face_setup: FaceSetup::new(Settings::load().backlight_ok),
            saved_neutral_checked: false,
            face_history: VecDeque::new(),
            today: TodayPlan::new(),
            ear: crate::ear::EarCheck::default(),
            quiz: crate::quiz::QuizCard::default(),
            log,
        }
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

    fn top_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Vocal Coach").font(theme::bold(20.0)).color(theme::TEXT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (text, colors) = match &self.phase {
                    Phase::Starting => ("STARTING".to_string(), theme::INFO),
                    Phase::NeedsLevel => ("SET MIC LEVEL".to_string(), theme::INFO),
                    Phase::CheckingLevel(_) => ("SETTING MIC LEVEL".to_string(), theme::NEAR),
                    Phase::MeasuringRoom => ("MEASURING ROOM — STAY QUIET".to_string(), theme::NEAR),
                    Phase::Listening => ("LISTENING".to_string(), theme::GOOD),
                    Phase::Failed(_) => ("NO MICROPHONE".to_string(), theme::OFF),
                };
                theme::pill(ui, &text, colors);
                if self.last_clip.is_some_and(|t| self.now - t < CLIP_HOLD_S) {
                    ui.add_space(6.0);
                    theme::pill(ui, "TOO LOUD — CLIPPING", theme::OFF);
                }
                let cam = match self.vision.camera_status() {
                    CameraStatus::Running { name, .. } => {
                        let face = match self.vision.face_status() {
                            FaceStatus::Ready if self.face_found => "face tracked",
                            FaceStatus::Ready => "no face in view",
                            FaceStatus::Loading => "loading face models",
                            FaceStatus::Unavailable(why)
                                if why.contains("missing") || why.contains("damaged") =>
                            {
                                "face models missing (vcoach models fetch)"
                            }
                            FaceStatus::Unavailable(_) => "no face tracking",
                        };
                        format!("Cam: {} · {face}", short_name(&name))
                    }
                    CameraStatus::Unavailable { name, .. } => format!("Cam: {} (busy)", short_name(&name)),
                    CameraStatus::Searching => "No camera".into(),
                    CameraStatus::Off => "Camera off".into(),
                };
                ui.add_space(8.0);
                ui.label(egui::RichText::new(cam).color(theme::MUTED));
                if let Ok(p) = self.engine.player() {
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(format!("Out: {}", p.output().description)).color(theme::MUTED),
                    );
                }
                if let Some(i) = self.engine.input() {
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(format!("Mic: {}", i.description)).color(theme::MUTED));
                    if i.is_bluetooth() {
                        theme::pill(ui, "BLUETOOTH MIC — PITCH ONLY", theme::OFF);
                    }
                }
            });
        });
    }

    fn readout(&self, ui: &mut egui::Ui) {
        let current = self.last_voiced.filter(|(t, _)| self.now - t < HOLD_S);
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new("NOTE").font(theme::font(12.0)).color(theme::MUTED));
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
            ui.label(egui::RichText::new("INPUT").font(theme::font(12.0)).color(theme::MUTED));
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
    fn practice_card(&mut self, ui: &mut egui::Ui) {
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new("PRACTICE").font(theme::font(12.0)).color(theme::MUTED));
            ui.add_space(8.0);
            let enabled = self.phase == Phase::Listening && self.clock_live;
            ui.horizontal_wrapped(|ui| {
                for (id, label) in
                    [("pitch-match", "Pitch matching"), ("five-note-scale", "Scale"), ("siren", "Siren")]
                {
                    if ui.add_enabled(enabled, theme::primary_button(label)).clicked() {
                        self.drill.open(id);
                    }
                }
                if ui.add_enabled(enabled, theme::primary_button("Ear check")).clicked() {
                    self.ear.open();
                }
                for family in vc_drills::quiz::Family::ALL {
                    if ui.add_enabled(enabled, theme::primary_button(family.name())).clicked() {
                        self.quiz.open(family);
                    }
                }
            });
            if self.sung_s > 0.0 {
                ui.add_space(10.0);
                let s = self.sung_s.round() as u64;
                ui.label(
                    egui::RichText::new(format!("Sung this session  {}:{:02}", s / 60, s % 60))
                        .font(theme::mono(13.0))
                        .color(theme::MUTED),
                );
            }
        });
    }

    fn footer(&self, ui: &mut egui::Ui) -> Option<Command> {
        let mut command = None;
        ui.horizontal(|ui| {
            let mut parts = Vec::new();
            if let Some(v) = self.mic_volume {
                parts.push(format!("mic {:.0}%", v * 100.0));
            }
            if let Some(r) = &self.room {
                parts.push(format!("floor {:.0} · gate {:.0} dBFS", r.cleaned_floor_dbfs, r.gate_dbfs()));
                if let Some(h) = r.hum {
                    parts.push(format!("{:.0} Hz hum removed", h.mains_hz));
                }
            }
            if let Some(s) = self.engine.stats() {
                parts.push(format!("in {:.0} ms", s.reported_latency_us as f64 / 1000.0));
            }
            match self.engine.player() {
                Ok(p) => {
                    // Bluetooth reports less than the real delay (P1-09: 150 ms reported, ~210 measured).
                    let ms = p.stats().latest_latency_us as f64 / 1000.0;
                    let approx = if p.output().is_bluetooth() { "≥ " } else { "" };
                    parts.push(format!("out {approx}{ms:.0} ms"));
                }
                Err(_) => parts.push("no output".into()),
            }
            if let Some(s) = self.engine.stats() {
                let out_errors = self.engine.player().map_or(0, |p| p.stats().stream_errors);
                parts.push(format!("dropouts {}", s.dropped_samples + s.stream_errors + out_errors));
            }
            if matches!(self.vision.camera_status(), CameraStatus::Running { .. }) {
                let c = self.vision.camera_stats();
                // How far the newest frame trails the audio: the camera's own delay, ~30 ms.
                let lag = self.camera_t.map(|t| (self.now - t) * 1000.0);
                parts.push(match lag {
                    Some(ms) => format!("cam {:.0} fps, {ms:.0} ms", c.fps),
                    None => format!("cam {:.0} fps", c.fps),
                });
                if self.vision.face_status() == FaceStatus::Ready {
                    parts.push(format!("face {:.0} ms", self.vision.face_stats().track_ms));
                }
            }
            ui.label(egui::RichText::new(parts.join("  ·  ")).font(theme::mono(12.0)).color(theme::MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let enabled = self.phase == Phase::Listening && !self.drill.is_open();
                if ui.add_enabled(enabled, theme::primary_button("Measure room again")).clicked() {
                    command = Some(Command::MeasureRoom);
                }
                if ui.add_enabled(enabled, theme::primary_button("Set mic level")).clicked() {
                    command = Some(Command::CheckLevel);
                }
            });
        });
        command
    }

    /// The level check screen, in place of the pitch lane.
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
        self.poll_camera();
        let bar = egui::Frame::new().fill(theme::CANVAS).inner_margin(egui::Margin::symmetric(24, 14));

        egui::Panel::top("top").frame(bar).show_separator_line(false).show(ui, |ui| self.top_bar(ui));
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
        egui::Panel::bottom("footer")
            .frame(bar)
            .show_separator_line(false)
            .show(ui, |ui| command = self.footer(ui));
        egui::Panel::right("readout")
            .exact_size(330.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(theme::CANVAS).inner_margin(egui::Margin {
                left: 0,
                right: 24,
                top: 0,
                bottom: 0,
            }))
            .show(ui, |ui| {
                if self.drill.is_open() && self.phase == Phase::Listening {
                    self.drill.panel(ui, clock, &mut self.engine);
                    ui.add_space(12.0);
                    self.input_card(ui);
                } else if self.ear.is_open() && self.phase == Phase::Listening {
                    let range = vc_drills::def::find("pitch-match").map_or((45.0, 57.0), |d| {
                        (f64::from(d.defaults.low.midi()), f64::from(d.defaults.high.midi()))
                    });
                    self.ear.panel(ui, clock, &mut self.engine, range);
                } else if self.quiz.is_open() && self.phase == Phase::Listening {
                    let range = vc_drills::def::find("pitch-match").map_or((45.0, 57.0), |d| {
                        (f64::from(d.defaults.low.midi()), f64::from(d.defaults.high.midi()))
                    });
                    self.quiz.panel(ui, clock, &mut self.engine, range);
                } else {
                    // Scrolls when the cards are taller than the window, so the camera card is
                    // never cut off.
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        self.readout(ui);
                        ui.add_space(12.0);
                        self.input_card(ui);
                        ui.add_space(12.0);
                        self.today.refresh();
                        let enabled = self.phase == Phase::Listening && self.clock_live;
                        if let Some(TodayAction::Start(plan, from)) =
                            self.today.card(ui, self.drill.plan_run(), enabled)
                        {
                            self.drill.start_plan(plan, from, clock, &mut self.engine);
                        }
                        if self.today.loaded != crate::today::Loaded::None {
                            ui.add_space(12.0);
                        }
                        self.practice_card(ui);
                        if matches!(self.vision.camera_status(), CameraStatus::Running { .. }) {
                            ui.add_space(12.0);
                            self.face_setup.card(ui, &self.vision.face_status());
                        }
                        ui.add_space(12.0);
                    });
                }
            });
        let face_on = self.phase == Phase::Listening
            && matches!(self.vision.camera_status(), CameraStatus::Running { .. })
            && self.vision.face_status() == FaceStatus::Ready;
        if face_on {
            egui::Panel::right("face")
                .exact_size(face_meters::WIDTH)
                .resizable(false)
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(theme::CANVAS).inner_margin(egui::Margin {
                    left: 0,
                    right: 12,
                    top: 0,
                    bottom: 0,
                }))
                .show(ui, |ui| {
                    let neutral = self.face_setup.neutral();
                    let face = face_meters::current(&self.face_history, neutral);
                    face_meters::show(ui, face.as_ref(), neutral.is_some());
                });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::CANVAS).inner_margin(egui::Margin { left: 24, right: 16, top: 0, bottom: 0 }))
            .show(ui, |ui| {
                if let Phase::Failed(msg) = &self.phase {
                    banner(ui, msg, theme::OFF);
                    return;
                }
                if matches!(self.phase, Phase::NeedsLevel | Phase::CheckingLevel(_)) {
                    command = command.or(self.level_panel(ui));
                    return;
                }
                if let Some(n) = self.level_note.as_ref().filter(|n| n.expires.is_none_or(|t| Instant::now() < t)) {
                    banner(ui, &n.text, n.colors);
                    ui.add_space(10.0);
                }
                if let Some(r) = self.room.filter(|r| !r.is_steady()) {
                    banner(
                        ui,
                        &format!(
                            "The room was not quiet while measuring (levels varied by {:.0} dB), so soft singing may not register. Measure again when it is quiet.",
                            r.spread_db
                        ),
                        theme::NEAR,
                    );
                    ui.add_space(10.0);
                }
                if self.face_setup.check_open() {
                    self.face_setup.check_view(ui);
                    return;
                }
                let listening = self.ear.is_open() || self.quiz.is_open() || self.drill.is_listening();
                if listening && self.phase == Phase::Listening {
                    // The mic hears the check's tones, so the pitch lane would show which one was
                    // higher (or which notes a chord had) and give the answer away. Hide it until
                    // the check or quiz is closed.
                    ear_lane_hidden(ui);
                    return;
                }
                self.lane.show(ui, &self.history, self.now, &self.drill.overlay());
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
