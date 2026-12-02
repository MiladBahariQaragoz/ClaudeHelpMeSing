//! Audio engine for the window: microphone capture plus an analysis thread that sets the mic level,
//! measures the room, cleans the input, tracks pitch and streams frames to the UI.
//!
//! Session flow: warm-up → (mic level check, the first time a mic is used) → room measurement →
//! listening. The UI can ask for a new level check or room measurement at any time while listening.

use crate::settings::Settings;
use eframe::egui;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;
use vc_audio::volume::{self, GainStep};
use vc_audio::{
    Capture, CaptureConfig, CaptureReader, CaptureStats, InputInfo, PlaybackConfig, Player, list_inputs,
    list_outputs, select_input, select_output, system_default_output,
};
use vc_dsp::aec::{AecConfig, EchoCanceller};
use vc_dsp::level::peak_dbfs;
use vc_dsp::pitch::PitchTracker;
use vc_dsp::pitch::mpm::{Mpm, MpmConfig};
use vc_dsp::setup::{CLIP_LEVEL, LoudTake, SilenceReport, analyze_loud_take, analyze_silence};
use vc_log::AudioSink;

pub const SAMPLE_RATE: u32 = 48_000;
/// Start-up silence of a resuming PipeWire source, discarded.
const WARMUP_S: f32 = 0.8;
/// Length of the room measurement.
const MEASURE_S: f32 = 2.0;
/// Countdown before each loud take; the first one is longer.
const LEAD_IN_S: [f32; 2] = [3.0, 2.0];
/// Length of one loud take.
const TAKE_S: f32 = 4.0;
/// Most loud takes in one level check.
pub const MAX_ROUNDS: u8 = 3;
/// Audio discarded after a volume change, so the next take starts at the new level.
const SETTLE_S: f32 = 0.5;
/// Pause after a level check before the room is measured.
const AFTER_LEVEL_S: f32 = 1.5;
/// Clipped samples in one read that raise the clipping warning (a lone click does not).
const CLIP_SAMPLES: usize = 3;

/// What the engine is doing.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Starting,
    /// First time with this mic: waiting for the user to start (or skip) the level check.
    NeedsLevel,
    CheckingLevel(LevelStep),
    MeasuringRoom,
    Listening,
    Failed(String),
}

/// Progress of the mic level check.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LevelStep {
    GetReady { round: u8, left_s: f32 },
    Singing { round: u8, left_s: f32 },
    Adjusting { round: u8 },
}

/// How a level check ended.
#[derive(Clone, Debug, PartialEq)]
pub enum LevelOutcome {
    /// Loud peaks now land near the target.
    Set,
    /// The mic is at its highest volume and still quiet.
    AtMaximum,
    /// The mic is at its lowest volume and still too loud.
    AtMinimum,
    /// The volume was changed on the last round and not tested again.
    NotVerified,
    /// No singing was heard.
    NoVoice,
    /// The volume could not be read or changed.
    Unavailable(String),
}

/// Result of a level check.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelResult {
    pub before: Option<f32>,
    pub after: Option<f32>,
    /// The last take that had singing in it.
    pub take: Option<LoudTake>,
    pub outcome: LevelOutcome,
}

/// One analyzed frame, timed in seconds since capture started.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub t: f64,
    pub f0_hz: Option<f32>,
    /// Pitch clarity, 0–1.
    pub clarity: f32,
    pub level_dbfs: f32,
}

/// Messages from the analysis thread.
#[derive(Debug)]
pub enum Event {
    Phase(Phase),
    Room(SilenceReport),
    /// Mic volume now in effect (fraction).
    MicVolume(f32),
    Level(LevelResult),
    /// Input peak level while no pitch is tracked (level check), dBFS.
    Input(f32),
    /// The echo canceller's state (sing-along on), about twice a second.
    Aec(vc_dsp::aec::AecState),
    Frames {
        frames: Vec<Frame>,
        now: f64,
        /// When the sample at `now` was captured, `CLOCK_MONOTONIC` nanoseconds: places camera
        /// frames on the session clock.
        now_ns: Option<u128>,
        clipped: bool,
    },
}

/// Requests from the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    MeasureRoom,
    CheckLevel,
    /// Skip the first-time level check and keep the current volume.
    SkipLevel,
}

/// What to open at start, from the command line.
#[derive(Clone, Debug, Default)]
pub struct StartOptions {
    /// Microphone name to match; otherwise the built-in mic.
    pub mic: Option<String>,
    /// Output name to match; otherwise the system default output.
    pub out: Option<String>,
    /// Start with a mic level check even if a level is saved.
    pub check_level: bool,
    /// Start this drill as soon as the mic is ready (only "pitch-match" so far).
    pub drill: Option<String>,
    /// Webcam name to match, or "off"; otherwise the first webcam.
    pub camera: Option<String>,
}

pub struct Engine {
    capture: Option<Capture>,
    input: Option<InputInfo>,
    /// Speakers or headphones; the app still listens if no output could be opened.
    player: Result<Player, String>,
    events: Receiver<Event>,
    commands: Sender<Command>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// The echo canceller runs on the mic (sing-along).
    sing_along: bool,
}

impl Engine {
    /// Opens the microphone and the output, and starts analysis. Raw mic audio goes to `audio`
    /// (the session log) while listening.
    pub fn start(ctx: egui::Context, opts: &StartOptions, audio: Option<AudioSink>) -> Self {
        let (wanted, check_level) = (opts.mic.as_deref(), opts.check_level);
        let (tx, rx) = channel();
        let (cmd_tx, cmd_rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let mut engine = Self {
            capture: None,
            player: open_output(opts.out.as_deref()),
            input: None,
            events: rx,
            commands: cmd_tx,
            stop: stop.clone(),
            thread: None,
            sing_along: false,
        };
        // Sing-along: the player hands what it plays to the analysis thread's echo canceller.
        let builtin = engine.player.as_ref().is_ok_and(|p| p.output().is_builtin_analog());
        let tap = match Settings::load().sing_along.unwrap_or(builtin) {
            true => engine.player.as_mut().ok().and_then(Player::take_tap),
            false => None,
        };
        engine.sing_along = tap.is_some();
        let opened = list_inputs().and_then(|inputs| {
            let input = select_input(&inputs, wanted)?.clone();
            // Apply the remembered level before capture starts, so the warm-up already uses it.
            let found = volume::source_volume(&input.node_name);
            let saved = Settings::load().mic_volume.get(&input.node_name).copied();
            let mut current = found.as_ref().ok().copied();
            if let (Some(v), Ok(_)) = (saved, &found) {
                match volume::set_source_volume(&input.node_name, v) {
                    Ok(()) => current = Some(v),
                    Err(e) => eprintln!("vocal-coach: could not apply the saved mic level: {e}"),
                }
            }
            if let Err(e) = &found {
                eprintln!("vocal-coach: mic level control unavailable: {e}");
            }
            let (capture, reader) = Capture::start(&input, CaptureConfig::default())?;
            Ok((input, capture, reader, current, saved.is_none()))
        });
        match opened {
            Ok((input, capture, reader, current, first_time)) => {
                if let Some(v) = current {
                    let _ = tx.send(Event::MicVolume(v));
                }
                let worker = Worker {
                    reader,
                    tx,
                    commands: cmd_rx,
                    ctx,
                    stop,
                    node: input.node_name.clone(),
                    audio,
                    tap,
                };
                // Only offer the level check when the volume can actually be changed.
                let first = if current.is_none() {
                    Next::MeasureRoom
                } else if check_level {
                    Next::CheckLevel
                } else if first_time {
                    Next::WaitForLevel
                } else {
                    Next::MeasureRoom
                };
                engine.thread = Some(std::thread::spawn(move || worker.run(first)));
                engine.input = Some(input);
                engine.capture = Some(capture);
            }
            Err(e) => {
                let _ = tx.send(Event::Phase(Phase::Failed(e.to_string())));
            }
        }
        engine
    }

    /// An engine with no mic and no output, for driving drills headlessly in tests: nothing is
    /// played and the output delay is zero.
    #[cfg(test)]
    pub fn offline() -> Self {
        let (_, events) = channel();
        let (commands, _) = channel();
        Self {
            capture: None,
            input: None,
            player: Err("offline".into()),
            events,
            commands,
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
            sing_along: false,
        }
    }

    /// The echo canceller runs on the mic: the speakers may play while the singer sings.
    pub fn sing_along(&self) -> bool {
        self.sing_along
    }

    /// All events received since the last call.
    pub fn poll(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    pub fn input(&self) -> Option<&InputInfo> {
        self.input.as_ref()
    }

    /// Plays a sound on the output now. Returns false if there is no output.
    pub fn play(&mut self, sound: vc_audio::Sound) -> bool {
        self.player.as_mut().is_ok_and(|p| p.play(sound))
    }

    /// Real delay from "play" to sound in the room, seconds. Bluetooth reports less than it has
    /// (P1-09: about 60 ms more), so a margin is added there.
    pub fn output_delay_s(&self) -> f64 {
        self.player.as_ref().map_or(0.0, |p| {
            let reported = p.stats().latest_latency_us as f64 / 1e6;
            if p.output().is_bluetooth() { reported + 0.07 } else { reported }
        })
    }

    /// The output player, or why it could not be opened.
    pub fn player(&self) -> Result<&Player, &str> {
        self.player.as_ref().map_err(String::as_str)
    }

    pub fn stats(&self) -> Option<CaptureStats> {
        self.capture.as_ref().map(Capture::stats)
    }
}

/// What to do with the remembered output after choosing one.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Remember {
    /// Keep the setting as it is.
    Keep,
    /// Remember this node (an output picked with `--out`).
    Node(String),
    /// Forget it (`--out default`).
    Forget,
}

/// Picks the output: `--out <text>` (remembered for next time), `--out default` (the system default,
/// forgetting the remembered one), else the remembered output when it is present, else the system
/// default. A remembered output that is missing (headphones unplugged) is kept for later.
fn choose_output<'a>(
    outputs: &'a [vc_audio::OutputInfo],
    flag: Option<&str>,
    saved: Option<&str>,
    system_default: Option<&str>,
) -> Result<(&'a vc_audio::OutputInfo, Remember), vc_audio::AudioError> {
    match flag {
        Some(f) if f.eq_ignore_ascii_case("default") => {
            Ok((select_output(outputs, None, system_default)?, Remember::Forget))
        }
        Some(f) => {
            let o = select_output(outputs, Some(f), system_default)?;
            Ok((o, Remember::Node(o.node_name.clone())))
        }
        None => match saved.and_then(|n| outputs.iter().find(|o| o.node_name == n)) {
            Some(o) => Ok((o, Remember::Keep)),
            None => Ok((select_output(outputs, None, system_default)?, Remember::Keep)),
        },
    }
}

/// Opens the chosen output (see [`choose_output`]). The Bluetooth delay changes between
/// connections and even between streams (spike S1, P1-09), so it is read from this session's stream.
fn open_output(flag: Option<&str>) -> Result<Player, String> {
    let outputs = list_outputs().map_err(|e| e.to_string())?;
    let saved = Settings::load().output;
    let (output, remember) =
        choose_output(&outputs, flag, saved.as_deref(), system_default_output().as_deref())
            .map_err(|e| e.to_string())?;
    let stored = match remember {
        Remember::Keep => Ok(()),
        Remember::Node(n) => Settings::store_output(Some(&n)),
        Remember::Forget => Settings::store_output(None),
    };
    if let Err(e) = stored {
        eprintln!("vocal-coach: could not remember the output: {e}");
    }
    Player::start(output, PlaybackConfig::default()).map_err(|e| e.to_string())
}

impl Engine {
    /// Stops the analysis thread and the audio streams (it drops its feed to the session log).
    /// Safe to call more than once.
    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// The user quit; unwinds the analysis thread.
struct Stopped;

enum Next {
    WaitForLevel,
    CheckLevel,
    MeasureRoom,
}

struct Worker {
    reader: CaptureReader,
    tx: Sender<Event>,
    commands: Receiver<Command>,
    ctx: egui::Context,
    stop: Arc<AtomicBool>,
    node: String,
    /// Raw mic audio for the session log.
    audio: Option<AudioSink>,
    /// What the speakers play, for the echo canceller (sing-along on).
    tap: Option<vc_audio::PlaybackTap>,
}

impl Worker {
    fn send(&self, e: Event) {
        let _ = self.tx.send(e);
        self.ctx.request_repaint();
    }

    fn stopped(&self) -> Result<(), Stopped> {
        if self.stop.load(Ordering::Relaxed) { Err(Stopped) } else { Ok(()) }
    }

    fn sample_index(&self) -> u64 {
        self.reader.samples_read()
    }

    /// Reads `seconds` of audio, calling `tick` with the seconds left and the newest samples about
    /// every 50 ms.
    fn record(
        &mut self,
        seconds: f32,
        mut tick: impl FnMut(&Self, f32, &[f32]),
    ) -> Result<Vec<f32>, Stopped> {
        let need = (seconds * SAMPLE_RATE as f32) as usize;
        let mut out = Vec::with_capacity(need + SAMPLE_RATE as usize / 10);
        let mut last_tick = 0;
        while out.len() < need {
            self.stopped()?;
            std::thread::sleep(Duration::from_millis(10));
            self.reader.read(&mut out);
            if out.len() - last_tick >= SAMPLE_RATE as usize / 20 {
                let left = need.saturating_sub(out.len()) as f32 / SAMPLE_RATE as f32;
                tick(self, left, &out[last_tick..]);
                last_tick = out.len();
            }
        }
        out.truncate(need);
        Ok(out)
    }

    fn run(mut self, first: Next) {
        let _ = self.session(first);
    }

    fn session(&mut self, first: Next) -> Result<(), Stopped> {
        self.send(Event::Phase(Phase::Starting));
        self.record(WARMUP_S, |_, _, _| ())?;
        let mut next = first;
        loop {
            next = match next {
                Next::WaitForLevel => self.wait_for_level()?,
                Next::CheckLevel => {
                    self.check_level()?;
                    // Give the singer a moment to stop before the room is measured.
                    self.send(Event::Phase(Phase::MeasuringRoom));
                    self.record(AFTER_LEVEL_S, |_, _, _| ())?;
                    Next::MeasureRoom
                }
                Next::MeasureRoom => self.listen()?,
            };
        }
    }

    /// Waits for the user to start or skip the first level check, discarding audio meanwhile.
    fn wait_for_level(&mut self) -> Result<Next, Stopped> {
        self.send(Event::Phase(Phase::NeedsLevel));
        let mut buf = Vec::new();
        loop {
            self.stopped()?;
            match self.commands.try_recv() {
                Ok(Command::CheckLevel) => return Ok(Next::CheckLevel),
                Ok(Command::SkipLevel | Command::MeasureRoom) => return Ok(Next::MeasureRoom),
                Err(_) => {}
            }
            std::thread::sleep(Duration::from_millis(20));
            buf.clear();
            self.reader.read(&mut buf);
            if !buf.is_empty() {
                self.send(Event::Input(peak_dbfs(&buf)));
            }
        }
    }

    /// Loud takes until the loudest peaks land near the target, up to [`MAX_ROUNDS`].
    fn check_level(&mut self) -> Result<(), Stopped> {
        let before = match volume::source_volume(&self.node) {
            Ok(v) => v,
            Err(e) => {
                let outcome = LevelOutcome::Unavailable(e.to_string());
                self.send(Event::Level(LevelResult { before: None, after: None, take: None, outcome }));
                return Ok(());
            }
        };
        let mut vol = before;
        let mut heard: Option<LoudTake> = None;
        let mut outcome = LevelOutcome::NoVoice;
        for round in 1..=MAX_ROUNDS {
            let lead = LEAD_IN_S[usize::from(round > 1)];
            self.record(lead, |w, left_s, _| {
                w.send(Event::Phase(Phase::CheckingLevel(LevelStep::GetReady { round, left_s })));
            })?;
            let samples = self.record(TAKE_S, |w, left_s, recent| {
                w.send(Event::Phase(Phase::CheckingLevel(LevelStep::Singing { round, left_s })));
                w.send(Event::Input(peak_dbfs(recent)));
            })?;
            let take = analyze_loud_take(&samples, SAMPLE_RATE);
            if !take.heard_voice() {
                continue;
            }
            eprintln!(
                "vocal-coach: level round {round}: volume {:.0}%, peak {:.1} dBFS, clipped {:.3}%, voiced {:.1} s",
                vol * 100.0,
                take.peak_dbfs,
                take.clipped_fraction * 100.0,
                take.voiced_s
            );
            heard = Some(take);
            match volume::next_volume(vol, take.peak_dbfs, take.clipped_fraction) {
                GainStep::Keep => outcome = LevelOutcome::Set,
                GainStep::TooQuiet => outcome = LevelOutcome::AtMaximum,
                GainStep::TooLoud => outcome = LevelOutcome::AtMinimum,
                GainStep::Set(v) => {
                    self.send(Event::Phase(Phase::CheckingLevel(LevelStep::Adjusting { round })));
                    if let Err(e) = volume::set_source_volume(&self.node, v) {
                        outcome = LevelOutcome::Unavailable(e.to_string());
                        break;
                    }
                    vol = v;
                    self.send(Event::MicVolume(v));
                    self.record(SETTLE_S, |_, _, _| ())?;
                    outcome = LevelOutcome::NotVerified;
                    continue;
                }
            }
            break;
        }
        if heard.is_some()
            && !matches!(outcome, LevelOutcome::Unavailable(_))
            && let Err(e) = Settings::store_mic_volume(&self.node, vol)
        {
            eprintln!("vocal-coach: could not save the mic level: {e}");
        }
        self.send(Event::Level(LevelResult { before: Some(before), after: Some(vol), take: heard, outcome }));
        Ok(())
    }

    /// Measures the room, then tracks pitch until the UI asks for something else.
    fn listen(&mut self) -> Result<Next, Stopped> {
        self.send(Event::Phase(Phase::MeasuringRoom));
        // Another app may have changed the mic volume; show what is really in effect.
        if let Ok(v) = volume::source_volume(&self.node) {
            self.send(Event::MicVolume(v));
        }
        let silence = self.record(MEASURE_S, |w, _, recent| w.send(Event::Input(peak_dbfs(recent))))?;
        let (room, mut cleaner) = analyze_silence(&silence, SAMPLE_RATE);
        let mut tracker = Mpm::new(MpmConfig { gate_dbfs: room.gate_dbfs(), ..MpmConfig::default() });
        // The tracker counts samples from zero; offset to absolute capture time. The echo
        // canceller's output runs one block behind the mic.
        let mut aec = self.tap.as_ref().map(|_| EchoCanceller::new(AecConfig::default()));
        let offset = self.sample_index() - aec.as_ref().map_or(0, |a| a.latency() as u64);
        let mut far = Vec::new();
        let mut cleaned = Vec::new();
        let mut last_state = 0u64;
        self.send(Event::Room(room));
        self.send(Event::Phase(Phase::Listening));
        // Commands sent while measuring are stale.
        while self.commands.try_recv().is_ok() {}

        let sr = f64::from(SAMPLE_RATE);
        let mut buf = Vec::new();
        let mut out = Vec::new();
        let mut clipped = false;
        loop {
            self.stopped()?;
            match self.commands.try_recv() {
                Ok(Command::MeasureRoom) => return Ok(Next::MeasureRoom),
                Ok(Command::CheckLevel) => return Ok(Next::CheckLevel),
                Ok(Command::SkipLevel) | Err(_) => {}
            }
            std::thread::sleep(Duration::from_millis(5));
            buf.clear();
            if self.reader.read(&mut buf) == 0 {
                continue;
            }
            if let Some(a) = &self.audio {
                a.send(self.reader.samples_read() - buf.len() as u64, &buf);
            }
            // Clipping is judged on the raw input, before filtering changes the waveform.
            clipped |= buf.iter().filter(|v| v.abs() >= CLIP_LEVEL).count() >= CLIP_SAMPLES;
            if let (Some(a), Some(tap)) = (&mut aec, &mut self.tap) {
                let first = self.reader.samples_read() - buf.len() as u64;
                far.resize(buf.len(), 0.0);
                tap.played_during(self.reader.timeline(), first, &mut far);
                cleaned.clear();
                a.process(&buf, &far, &mut cleaned);
                std::mem::swap(&mut buf, &mut cleaned);
                if self.reader.samples_read() - last_state >= u64::from(SAMPLE_RATE) / 2 {
                    last_state = self.reader.samples_read();
                    self.send(Event::Aec(a.state()));
                }
                if buf.is_empty() {
                    continue;
                }
            }
            cleaner.process(&mut buf);
            out.clear();
            tracker.push(&buf, &mut out);
            if out.is_empty() {
                continue;
            }
            let frames = out
                .iter()
                .map(|f| Frame {
                    t: (offset + f.center_sample) as f64 / sr,
                    f0_hz: f.f0_hz,
                    clarity: f.clarity,
                    level_dbfs: f.level_dbfs,
                })
                .collect();
            let now = self.sample_index() as f64 / sr;
            let now_ns = self.reader.timeline().ns_at(self.sample_index());
            self.send(Event::Frames { frames, now, now_ns, clipped: std::mem::take(&mut clipped) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vc_audio::OutputInfo;

    fn outputs() -> Vec<OutputInfo> {
        vec![
            OutputInfo {
                node_name: "alsa_output.pci-0000_00_1f.3.analog-stereo".into(),
                description: "Built-in Audio Analog Stereo".into(),
            },
            OutputInfo { node_name: "bluez_output.11_22.1".into(), description: "Echo Dot".into() },
        ]
    }

    #[test]
    fn the_output_picked_once_is_used_until_default_is_asked_for() {
        let outs = outputs();
        let echo = Some("bluez_output.11_22.1");
        let builtin = "alsa_output.pci-0000_00_1f.3.analog-stereo";
        let name =
            |r: Result<(&OutputInfo, Remember), _>| r.map(|(o, m)| (o.description.clone(), m)).unwrap();
        // Nothing remembered: the system default (the Echo Dot).
        assert_eq!(name(choose_output(&outs, None, None, echo)), ("Echo Dot".into(), Remember::Keep));
        // `--out Built-in` once: used and remembered by node name.
        assert_eq!(
            name(choose_output(&outs, Some("Built-in"), None, echo)),
            ("Built-in Audio Analog Stereo".into(), Remember::Node(builtin.into()))
        );
        // Next run without `--out`: the remembered one, not the system default.
        assert_eq!(
            name(choose_output(&outs, None, Some(builtin), echo)),
            ("Built-in Audio Analog Stereo".into(), Remember::Keep)
        );
        // Remembered headphones unplugged: the system default for now, the setting kept.
        assert_eq!(
            name(choose_output(&outs, None, Some("bluez_output.AA_BB.1"), echo)),
            ("Echo Dot".into(), Remember::Keep)
        );
        // `--out default`: back to the system default, forgetting the remembered output.
        assert_eq!(
            name(choose_output(&outs, Some("default"), Some(builtin), echo)),
            ("Echo Dot".into(), Remember::Forget)
        );
        assert!(choose_output(&outs, Some("AirPods"), None, echo).is_err());
    }
}
