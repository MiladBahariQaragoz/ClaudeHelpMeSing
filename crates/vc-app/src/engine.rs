//! Audio engine for the window: microphone capture plus an analysis thread that measures the room,
//! cleans the input, tracks pitch and streams frames to the UI.

use eframe::egui;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;
use vc_audio::{Capture, CaptureConfig, CaptureReader, CaptureStats, InputInfo, list_inputs, select_input};
use vc_dsp::pitch::PitchTracker;
use vc_dsp::pitch::mpm::{Mpm, MpmConfig};
use vc_dsp::setup::{SilenceReport, analyze_silence};

pub const SAMPLE_RATE: u32 = 48_000;
/// Start-up silence of a resuming PipeWire source, discarded.
const WARMUP_S: f32 = 0.8;
/// Length of the room measurement.
const MEASURE_S: f32 = 2.0;

/// What the engine is doing.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Starting,
    MeasuringRoom,
    Listening,
    Failed(String),
}

/// One analyzed frame, timed in seconds since capture started.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub t: f64,
    pub f0_hz: Option<f32>,
    pub level_dbfs: f32,
}

/// Messages from the analysis thread.
#[derive(Debug)]
pub enum Event {
    Phase(Phase),
    Room(SilenceReport),
    Frames { frames: Vec<Frame>, now: f64 },
}

pub struct Engine {
    capture: Option<Capture>,
    input: Option<InputInfo>,
    events: Receiver<Event>,
    remeasure: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// Opens the microphone (`wanted` names one, otherwise the built-in mic) and starts analysis.
    pub fn start(ctx: egui::Context, wanted: Option<&str>) -> Self {
        let (tx, rx) = channel();
        let remeasure = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let mut engine = Self {
            capture: None,
            input: None,
            events: rx,
            remeasure: remeasure.clone(),
            stop: stop.clone(),
            thread: None,
        };
        let opened = list_inputs().and_then(|inputs| {
            let input = select_input(&inputs, wanted)?.clone();
            let (capture, reader) = Capture::start(&input, CaptureConfig::default())?;
            Ok((input, capture, reader))
        });
        match opened {
            Ok((input, capture, reader)) => {
                engine.input = Some(input);
                engine.capture = Some(capture);
                engine.thread =
                    Some(std::thread::spawn(move || analysis_loop(reader, tx, ctx, remeasure, stop)));
            }
            Err(e) => {
                let _ = tx.send(Event::Phase(Phase::Failed(e.to_string())));
            }
        }
        engine
    }

    /// All events received since the last call.
    pub fn poll(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    pub fn request_remeasure(&self) {
        self.remeasure.store(true, Ordering::Relaxed);
    }

    pub fn input(&self) -> Option<&InputInfo> {
        self.input.as_ref()
    }

    pub fn stats(&self) -> Option<CaptureStats> {
        self.capture.as_ref().map(Capture::stats)
    }

    pub fn buffer_frames(&self) -> Option<u32> {
        self.capture.as_ref().and_then(Capture::buffer_frames)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn analysis_loop(
    mut reader: CaptureReader,
    tx: Sender<Event>,
    ctx: egui::Context,
    remeasure: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) {
    let send = |e: Event| {
        let _ = tx.send(e);
        ctx.request_repaint();
    };
    let sr = SAMPLE_RATE as f64;
    let mut buf: Vec<f32> = Vec::new();
    let mut pending: Vec<f32> = Vec::new();
    let mut out = Vec::new();

    // Discard start-up silence.
    send(Event::Phase(Phase::Starting));
    while (reader.samples_read() as f64) < WARMUP_S as f64 * sr && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(10));
        buf.clear();
        reader.read(&mut buf);
    }

    'session: while !stop.load(Ordering::Relaxed) {
        // Measure the room.
        send(Event::Phase(Phase::MeasuringRoom));
        pending.clear();
        let need = (MEASURE_S * SAMPLE_RATE as f32) as usize;
        while pending.len() < need {
            if stop.load(Ordering::Relaxed) {
                break 'session;
            }
            std::thread::sleep(Duration::from_millis(10));
            reader.read(&mut pending);
        }
        let (room, mut cleaner) = analyze_silence(&pending, SAMPLE_RATE);
        let mut tracker = Mpm::new(MpmConfig { gate_dbfs: room.gate_dbfs(), ..MpmConfig::default() });
        // The tracker counts samples from zero; offset to absolute capture time.
        let offset = reader.samples_read();
        send(Event::Room(room));
        send(Event::Phase(Phase::Listening));

        // Track pitch.
        while !stop.load(Ordering::Relaxed) {
            if remeasure.swap(false, Ordering::Relaxed) {
                continue 'session;
            }
            std::thread::sleep(Duration::from_millis(5));
            buf.clear();
            if reader.read(&mut buf) == 0 {
                continue;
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
                    level_dbfs: f.level_dbfs,
                })
                .collect();
            send(Event::Frames { frames, now: reader.samples_read() as f64 / sr });
        }
    }
}
