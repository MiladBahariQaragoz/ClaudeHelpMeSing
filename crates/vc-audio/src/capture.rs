//! Microphone capture: a cpal input stream whose callback only downmixes to mono and copies samples
//! (plus one timestamp per callback) into lock-free ring buffers. A [`CaptureReader`] drains them on
//! any thread and keeps a [`Timeline`] of capture times.

use crate::devices::{InputInfo, device_for};
use crate::error::AudioError;
use crate::timeline::Timeline;
use cpal::traits::{DeviceTrait, StreamTrait};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// Capture settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureConfig {
    /// Sample rate in Hz. PipeWire resamples if the hardware runs at another rate.
    pub sample_rate: u32,
    /// Frames per callback. `None` uses the server default (1024 in spike S1). Smaller buffers lower
    /// the delay of the live pitch line; if the request is refused, the default is used.
    pub buffer_frames: Option<u32>,
    /// Ring buffer length in seconds; samples are dropped (and counted) if the reader falls behind.
    pub ring_seconds: f32,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self { sample_rate: 48_000, buffer_frames: Some(256), ring_seconds: 10.0 }
    }
}

/// When the first sample of one callback's chunk was captured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ChunkTime {
    /// Index of the chunk's first sample, counted from the start of the stream.
    first_sample: u64,
    /// Capture instant reported by the audio backend, in nanoseconds on the stream clock.
    capture_ns: u128,
}

/// Counters describing stream health.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CaptureStats {
    pub callbacks: u64,
    pub frames_per_callback_min: u64,
    pub frames_per_callback_max: u64,
    /// Longest time between two callbacks, in microseconds.
    pub max_callback_gap_us: u64,
    /// Stream errors reported by the backend (including overruns).
    pub stream_errors: u64,
    /// Samples lost because the reader did not keep up.
    pub dropped_samples: u64,
    /// Average delay between capture and callback reported by the backend, in microseconds.
    pub reported_latency_us: u64,
}

#[derive(Debug, Default)]
struct Counters {
    callbacks: AtomicU64,
    frames_min: AtomicU64,
    frames_max: AtomicU64,
    max_gap_us: AtomicU64,
    errors: AtomicU64,
    dropped: AtomicU64,
    latency_us_sum: AtomicU64,
}

/// A running capture stream. Keep it alive while reading; dropping it stops the stream.
///
/// The stream handle may not be `Send` on every backend, so keep this on the thread that created it
/// and move the [`CaptureReader`] to the analysis thread instead.
pub struct Capture {
    _stream: cpal::Stream,
    input: InputInfo,
    counters: Arc<Counters>,
    channels: u16,
    buffer_frames: Option<u32>,
}

impl std::fmt::Debug for Capture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Capture")
            .field("input", &self.input)
            .field("channels", &self.channels)
            .field("buffer_frames", &self.buffer_frames)
            .finish_non_exhaustive()
    }
}

/// Reads captured mono samples and keeps their capture times. `Send`, so it can live on another
/// thread.
#[derive(Debug)]
pub struct CaptureReader {
    samples: rtrb::Consumer<f32>,
    times: rtrb::Consumer<ChunkTime>,
    timeline: Timeline,
    samples_read: u64,
}

impl Capture {
    /// Opens `input` and starts capturing.
    ///
    /// Note: a PipeWire source that was suspended can deliver silence for a moment after starting.
    /// Callers measuring a noise floor should discard roughly the first 0.5–1 s.
    pub fn start(input: &InputInfo, cfg: CaptureConfig) -> Result<(Capture, CaptureReader), AudioError> {
        let device = device_for(&input.node_name)?;
        let default = device.default_input_config().map_err(|e| AudioError::Stream(e.to_string()))?;
        let channels = default.channels();
        let counters = Arc::new(Counters { frames_min: AtomicU64::new(u64::MAX), ..Counters::default() });
        // Try the requested buffer size first, then fall back to the server default.
        let attempts = [cfg.buffer_frames.map(cpal::BufferSize::Fixed), Some(cpal::BufferSize::Default)];
        let mut last_err = String::new();
        for buffer in attempts.into_iter().flatten() {
            match open_stream(&device, &cfg, channels, buffer, counters.clone()) {
                Ok((stream, reader)) => {
                    stream.play().map_err(|e| AudioError::Stream(e.to_string()))?;
                    let buffer_frames = match buffer {
                        cpal::BufferSize::Fixed(n) => Some(n),
                        cpal::BufferSize::Default => None,
                    };
                    let cap =
                        Capture { _stream: stream, input: input.clone(), counters, channels, buffer_frames };
                    return Ok((cap, reader));
                }
                Err(e) => last_err = e.to_string(),
            }
        }
        Err(AudioError::Stream(last_err))
    }

    /// The microphone being captured.
    pub fn input(&self) -> &InputInfo {
        &self.input
    }

    /// Channels delivered by the device (downmixed to mono before reaching the reader).
    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Requested frames per callback, or `None` if the server default is in use.
    pub fn buffer_frames(&self) -> Option<u32> {
        self.buffer_frames
    }

    /// Current stream health counters.
    pub fn stats(&self) -> CaptureStats {
        let c = &self.counters;
        let calls = c.callbacks.load(Relaxed);
        let min = c.frames_min.load(Relaxed);
        CaptureStats {
            callbacks: calls,
            frames_per_callback_min: if min == u64::MAX { 0 } else { min },
            frames_per_callback_max: c.frames_max.load(Relaxed),
            max_callback_gap_us: c.max_gap_us.load(Relaxed),
            stream_errors: c.errors.load(Relaxed),
            dropped_samples: c.dropped.load(Relaxed),
            reported_latency_us: c.latency_us_sum.load(Relaxed) / calls.max(1),
        }
    }
}

/// Builds one input stream with fresh ring buffers.
fn open_stream(
    device: &cpal::Device,
    cfg: &CaptureConfig,
    channels: u16,
    buffer: cpal::BufferSize,
    counters: Arc<Counters>,
) -> Result<(cpal::Stream, CaptureReader), cpal::Error> {
    let ring_len = ((cfg.sample_rate as f32 * cfg.ring_seconds) as usize).max(4096);
    let (mut tx, rx) = rtrb::RingBuffer::<f32>::new(ring_len);
    let (mut ttx, trx) = rtrb::RingBuffer::<ChunkTime>::new(8192);
    let stream_cfg = cpal::StreamConfig { channels, sample_rate: cfg.sample_rate, buffer_size: buffer };
    let c_err = counters.clone();
    let ch = channels as usize;
    let mut fed: u64 = 0;
    let mut last: Option<Instant> = None;
    let stream = device.build_input_stream::<f32, _, _>(
        stream_cfg,
        move |data, info| {
            let now = Instant::now();
            let frames = (data.len() / ch) as u64;
            counters.callbacks.fetch_add(1, Relaxed);
            counters.frames_min.fetch_min(frames, Relaxed);
            counters.frames_max.fetch_max(frames, Relaxed);
            if let Some(l) = last {
                counters.max_gap_us.fetch_max(now.duration_since(l).as_micros() as u64, Relaxed);
            }
            last = Some(now);
            let ts = info.timestamp();
            let lat_us = ts.callback.as_nanos().saturating_sub(ts.capture.as_nanos()) / 1000;
            counters.latency_us_sum.fetch_add(lat_us as u64, Relaxed);
            let _ = ttx.push(ChunkTime { first_sample: fed, capture_ns: ts.capture.as_nanos() });
            let mut dropped = 0;
            for frame in data.chunks(ch) {
                if tx.push(frame.iter().sum::<f32>() / ch as f32).is_err() {
                    dropped += 1;
                }
            }
            if dropped > 0 {
                counters.dropped.fetch_add(dropped, Relaxed);
            }
            fed += frames;
        },
        move |_err| {
            c_err.errors.fetch_add(1, Relaxed);
        },
        None,
    )?;
    let timeline = Timeline::new(cfg.sample_rate);
    Ok((stream, CaptureReader { samples: rx, times: trx, timeline, samples_read: 0 }))
}

impl CaptureReader {
    /// Appends all available mono samples to `out`; returns how many were added.
    pub fn read(&mut self, out: &mut Vec<f32>) -> usize {
        while let Ok(t) = self.times.pop() {
            self.timeline.push(t.first_sample, t.capture_ns);
        }
        let n = self.samples.slots();
        if n == 0 {
            return 0;
        }
        let chunk = self.samples.read_chunk(n).expect("slots were available");
        let (a, b) = chunk.as_slices();
        out.extend_from_slice(a);
        out.extend_from_slice(b);
        chunk.commit_all();
        self.samples_read += n as u64;
        n
    }

    /// Capture times of the samples read so far (sample index → audio clock).
    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// Total samples read so far (the index of the next sample `read` will return).
    pub fn samples_read(&self) -> u64 {
        self.samples_read
    }
}
