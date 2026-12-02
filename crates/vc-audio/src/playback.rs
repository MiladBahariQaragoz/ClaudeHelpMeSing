//! Speaker playback: a cpal output stream whose callback only mixes pre-rendered mono sounds.
//!
//! Sounds are shared buffers ([`Sound`]); the callback never allocates, locks or frees memory.
//! Finished sounds are handed back through a ring buffer and released on the caller's thread.

use crate::devices::{OutputInfo, output_device_for};
use crate::error::AudioError;
use crate::timeline::Timeline;
use cpal::traits::{DeviceTrait, StreamTrait};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// A mono sound at the player's sample rate.
pub type Sound = Arc<[f32]>;

/// Most sounds playing at once; more are ignored.
const MAX_VOICES: usize = 16;
/// Queued commands the callback has not picked up yet.
const COMMAND_SLOTS: usize = 64;
/// Fade applied by [`Player::stop`], so stopping never clicks (10 ms at 48 kHz).
const STOP_FADE_FRAMES: usize = 480;

/// Playback settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaybackConfig {
    pub sample_rate: u32,
    /// Frames per callback; `None` uses the server default. Falls back to the default if refused.
    pub buffer_frames: Option<u32>,
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self { sample_rate: 48_000, buffer_frames: Some(256) }
    }
}

/// Counters describing the output stream.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlaybackStats {
    pub callbacks: u64,
    /// Frames sent to the device since the stream started.
    pub frames_played: u64,
    /// Longest time between two callbacks, in microseconds.
    pub max_callback_gap_us: u64,
    /// Stream errors reported by the backend (including underruns).
    pub stream_errors: u64,
    /// Average delay between callback and playback reported by the backend, in microseconds.
    pub reported_latency_us: u64,
    /// The same delay at the most recent callback. Bluetooth delays change between connections
    /// (166 vs 235 ms in spike S1), so read this every session.
    pub latest_latency_us: u64,
}

#[derive(Debug, Default)]
struct Counters {
    callbacks: AtomicU64,
    frames: AtomicU64,
    max_gap_us: AtomicU64,
    errors: AtomicU64,
    latency_us_sum: AtomicU64,
    latency_us_last: AtomicU64,
}

enum Command {
    /// Play from output frame `at` (or as soon as possible).
    Play {
        sound: Sound,
        at: Option<u64>,
    },
    Stop,
}

struct Voice {
    sound: Sound,
    /// Output frame at which the sound starts.
    start: u64,
    pos: usize,
    /// Frames left in a stop fade.
    fade_left: Option<usize>,
}

impl Voice {
    fn finished(&self) -> bool {
        self.pos >= self.sound.len() || self.fade_left == Some(0)
    }
}

/// Mixes sounds into output buffers. Lives inside the audio callback.
struct Mixer {
    voices: Vec<Voice>,
    commands: rtrb::Consumer<Command>,
    done: rtrb::Producer<Sound>,
    /// Output frame of the next sample rendered.
    frame: u64,
    /// Every rendered (mono) sample, for the echo canceller; dropped when the reader falls behind.
    tap: Option<rtrb::Producer<f32>>,
}

impl Mixer {
    fn new(commands: rtrb::Consumer<Command>, done: rtrb::Producer<Sound>) -> Self {
        Self { voices: Vec::with_capacity(MAX_VOICES), commands, done, frame: 0, tap: None }
    }

    /// Fills `out` (interleaved, `channels` per frame) with the mix of all playing sounds.
    fn render(&mut self, out: &mut [f32], channels: usize) {
        while let Ok(cmd) = self.commands.pop() {
            match cmd {
                Command::Play { sound, at } if self.voices.len() < MAX_VOICES => {
                    // A start time already past plays at once (late, not lost).
                    let start = at.unwrap_or(0).max(self.frame);
                    self.voices.push(Voice { sound, start, pos: 0, fade_left: None });
                }
                Command::Play { sound, .. } => self.retire(sound),
                Command::Stop => {
                    for v in &mut self.voices {
                        v.fade_left.get_or_insert(STOP_FADE_FRAMES);
                    }
                }
            }
        }
        for frame in out.chunks_mut(channels) {
            let mut acc = 0.0f32;
            for v in &mut self.voices {
                if v.finished() || self.frame < v.start {
                    continue;
                }
                let mut s = v.sound[v.pos];
                if let Some(left) = &mut v.fade_left {
                    s *= *left as f32 / STOP_FADE_FRAMES as f32;
                    *left -= 1;
                }
                acc += s;
                v.pos += 1;
            }
            let v = acc.clamp(-1.0, 1.0);
            frame.fill(v);
            if let Some(t) = &mut self.tap {
                let _ = t.push(v);
            }
            self.frame += 1;
        }
        let mut i = 0;
        while i < self.voices.len() {
            if self.voices[i].finished() {
                let v = self.voices.swap_remove(i);
                self.retire(v.sound);
            } else {
                i += 1;
            }
        }
    }

    /// Hands a sound back to be freed outside the callback.
    fn retire(&mut self, sound: Sound) {
        // If the return ring is full the sound is freed here; rare and harmless.
        let _ = self.done.push(sound);
    }
}

/// A running output stream. Dropping it stops playback.
pub struct Player {
    _stream: cpal::Stream,
    output: OutputInfo,
    sample_rate: u32,
    channels: u16,
    buffer_frames: Option<u32>,
    commands: rtrb::Producer<Command>,
    done: rtrb::Consumer<Sound>,
    times: rtrb::Consumer<(u64, u128)>,
    timeline: Timeline,
    counters: Arc<Counters>,
    tap: Option<PlaybackTap>,
}

/// Samples played, oldest kept, for lining up with the mic: 4 s at 48 kHz.
const TAP_SAMPLES: usize = 4 * 48_000;

/// What the player sent to the speakers, with when each sample leaves them (P4-10), for the echo
/// canceller on the capture side. Take it once with [`Player::take_tap`].
pub struct PlaybackTap {
    samples: rtrb::Consumer<f32>,
    times: rtrb::Consumer<(u64, u128)>,
    timeline: Timeline,
    /// Played samples, the first at output frame `start`.
    kept: std::collections::VecDeque<f32>,
    start: u64,
}

impl std::fmt::Debug for PlaybackTap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlaybackTap").field("start", &self.start).field("kept", &self.kept.len()).finish()
    }
}

impl PlaybackTap {
    fn new(samples: rtrb::Consumer<f32>, times: rtrb::Consumer<(u64, u128)>, sample_rate: u32) -> Self {
        Self { samples, times, timeline: Timeline::new(sample_rate), kept: Default::default(), start: 0 }
    }

    /// Takes in what was played since the last call.
    fn pull(&mut self) {
        while let Ok((f, ns)) = self.times.pop() {
            self.timeline.push(f, ns);
        }
        let n = self.samples.slots();
        if n > 0
            && let Ok(chunk) = self.samples.read_chunk(n)
        {
            self.kept.extend(chunk);
        }
        let excess = self.kept.len().saturating_sub(TAP_SAMPLES);
        self.kept.drain(..excess);
        self.start += excess as u64;
    }

    /// Fills `out` with what left the speakers while the mic captured its samples `first..`:
    /// `capture` is the mic's timeline. Silence where nothing was played (or it is not known yet).
    pub fn played_during(&mut self, capture: &Timeline, first: u64, out: &mut [f32]) {
        self.pull();
        out.fill(0.0);
        let Some(ns) = capture.ns_at(first) else { return };
        let Some(frame) = self.timeline.position_at(ns) else { return };
        for (i, o) in out.iter_mut().enumerate() {
            let f = frame + i as u64;
            if f >= self.start
                && let Some(v) = self.kept.get((f - self.start) as usize)
            {
                *o = *v;
            }
        }
    }
}

impl std::fmt::Debug for Player {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Player")
            .field("output", &self.output)
            .field("channels", &self.channels)
            .field("buffer_frames", &self.buffer_frames)
            .finish_non_exhaustive()
    }
}

impl Player {
    /// Opens `output` and starts a (silent) output stream.
    pub fn start(output: &OutputInfo, cfg: PlaybackConfig) -> Result<Player, AudioError> {
        let device = output_device_for(&output.node_name)?;
        let default = device.default_output_config().map_err(|e| AudioError::Stream(e.to_string()))?;
        let channels = default.channels();
        let attempts = [cfg.buffer_frames.map(cpal::BufferSize::Fixed), Some(cpal::BufferSize::Default)];
        let mut last_err = String::new();
        for buffer in attempts.into_iter().flatten() {
            let counters = Arc::new(Counters::default());
            let (cmd_tx, cmd_rx) = rtrb::RingBuffer::new(COMMAND_SLOTS);
            let (done_tx, done_rx) = rtrb::RingBuffer::new(COMMAND_SLOTS + MAX_VOICES);
            let (times_tx, times_rx) = rtrb::RingBuffer::new(8192);
            let (tap_tx, tap_rx) = rtrb::RingBuffer::new(TAP_SAMPLES);
            let (tap_times_tx, tap_times_rx) = rtrb::RingBuffer::new(8192);
            let mut mixer = Mixer::new(cmd_rx, done_tx);
            mixer.tap = Some(tap_tx);
            let times = (times_tx, tap_times_tx);
            match open_stream(&device, &cfg, channels, buffer, mixer, times, counters.clone()) {
                Ok(stream) => {
                    stream.play().map_err(|e| AudioError::Stream(e.to_string()))?;
                    let buffer_frames = match buffer {
                        cpal::BufferSize::Fixed(n) => Some(n),
                        cpal::BufferSize::Default => None,
                    };
                    return Ok(Player {
                        _stream: stream,
                        output: output.clone(),
                        sample_rate: cfg.sample_rate,
                        channels,
                        buffer_frames,
                        commands: cmd_tx,
                        done: done_rx,
                        times: times_rx,
                        timeline: Timeline::new(cfg.sample_rate),
                        counters,
                        tap: Some(PlaybackTap::new(tap_rx, tap_times_rx, cfg.sample_rate)),
                    });
                }
                Err(e) => last_err = e.to_string(),
            }
        }
        Err(AudioError::Stream(last_err))
    }

    /// Starts playing `sound` (mono, at [`Player::sample_rate`]) as soon as possible, mixed with
    /// anything already playing. Returns `false` if the command queue is full.
    pub fn play(&mut self, sound: Sound) -> bool {
        self.collect_finished();
        self.commands.push(Command::Play { sound, at: None }).is_ok()
    }

    /// Starts playing `sound` at output frame `frame` (see [`Player::frames_played`]), for sounds
    /// whose timing matters. Schedule at least one buffer ahead; a frame already past plays at once.
    pub fn play_at(&mut self, sound: Sound, frame: u64) -> bool {
        self.collect_finished();
        self.commands.push(Command::Play { sound, at: Some(frame) }).is_ok()
    }

    /// Output frames rendered so far: the frame index the next callback starts at.
    pub fn frames_played(&self) -> u64 {
        self.counters.frames.load(Relaxed)
    }

    /// When output frame `frame` leaves the speaker (or headphones), in nanoseconds on the audio
    /// clock shared with [`crate::CaptureReader::timeline`]. Includes the delay the backend reports,
    /// which for Bluetooth is most of the total.
    pub fn playback_ns(&mut self, frame: u64) -> Option<u128> {
        while let Ok((f, ns)) = self.times.pop() {
            self.timeline.push(f, ns);
        }
        self.timeline.ns_at(frame)
    }

    /// What is played, for the echo canceller (once; `None` after).
    pub fn take_tap(&mut self) -> Option<PlaybackTap> {
        self.tap.take()
    }

    /// Fades out everything that is playing.
    pub fn stop(&mut self) {
        self.collect_finished();
        let _ = self.commands.push(Command::Stop);
    }

    fn collect_finished(&mut self) {
        while self.done.pop().is_ok() {}
    }

    pub fn output(&self) -> &OutputInfo {
        &self.output
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Requested frames per callback, or `None` if the server default is in use.
    pub fn buffer_frames(&self) -> Option<u32> {
        self.buffer_frames
    }

    pub fn stats(&self) -> PlaybackStats {
        let c = &self.counters;
        let calls = c.callbacks.load(Relaxed);
        PlaybackStats {
            callbacks: calls,
            frames_played: c.frames.load(Relaxed),
            max_callback_gap_us: c.max_gap_us.load(Relaxed),
            stream_errors: c.errors.load(Relaxed),
            reported_latency_us: c.latency_us_sum.load(Relaxed) / calls.max(1),
            latest_latency_us: c.latency_us_last.load(Relaxed),
        }
    }
}

/// Where the output callback reports (frame position, ns) pairs.
type TimesOut = rtrb::Producer<(u64, u128)>;

fn open_stream(
    device: &cpal::Device,
    cfg: &PlaybackConfig,
    channels: u16,
    buffer: cpal::BufferSize,
    mut mixer: Mixer,
    (mut times, mut tap_times): (TimesOut, TimesOut),
    counters: Arc<Counters>,
) -> Result<cpal::Stream, cpal::Error> {
    let stream_cfg = cpal::StreamConfig { channels, sample_rate: cfg.sample_rate, buffer_size: buffer };
    let c_err = counters.clone();
    let ch = channels as usize;
    let mut last: Option<Instant> = None;
    device.build_output_stream::<f32, _, _>(
        stream_cfg,
        move |data, info| {
            let now = Instant::now();
            counters.callbacks.fetch_add(1, Relaxed);
            if let Some(l) = last {
                counters.max_gap_us.fetch_max(now.duration_since(l).as_micros() as u64, Relaxed);
            }
            last = Some(now);
            let ts = info.timestamp();
            let lat_us = ts.playback.as_nanos().saturating_sub(ts.callback.as_nanos()) / 1000;
            counters.latency_us_sum.fetch_add(lat_us as u64, Relaxed);
            counters.latency_us_last.store(lat_us as u64, Relaxed);
            let _ = times.push((mixer.frame, ts.playback.as_nanos()));
            let _ = tap_times.push((mixer.frame, ts.playback.as_nanos()));
            mixer.render(data, ch);
            counters.frames.fetch_add((data.len() / ch) as u64, Relaxed);
        },
        move |_err| {
            c_err.errors.fetch_add(1, Relaxed);
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rig {
        mixer: Mixer,
        cmds: rtrb::Producer<Command>,
        done: rtrb::Consumer<Sound>,
    }

    fn rig() -> Rig {
        let (cmds, cmd_rx) = rtrb::RingBuffer::new(COMMAND_SLOTS);
        let (done_tx, done) = rtrb::RingBuffer::new(COMMAND_SLOTS + MAX_VOICES);
        Rig { mixer: Mixer::new(cmd_rx, done_tx), cmds, done }
    }

    fn sound(v: f32, len: usize) -> Sound {
        vec![v; len].into()
    }

    #[test]
    fn mixes_overlapping_sounds_into_every_channel() {
        let mut r = rig();
        r.cmds.push(Command::Play { sound: sound(0.25, 3), at: None }).ok();
        r.cmds.push(Command::Play { sound: sound(0.5, 2), at: None }).ok();
        let mut out = vec![9.0f32; 8]; // 4 stereo frames
        r.mixer.render(&mut out, 2);
        assert_eq!(out, [0.75, 0.75, 0.75, 0.75, 0.25, 0.25, 0.0, 0.0]);
        // Both finished sounds come back to be freed outside the callback.
        assert_eq!(r.done.slots(), 2);
    }

    #[test]
    fn sounds_continue_across_buffers_and_clamp() {
        let mut r = rig();
        r.cmds.push(Command::Play { sound: sound(0.8, 4), at: None }).ok();
        r.cmds.push(Command::Play { sound: sound(0.8, 4), at: None }).ok();
        let mut a = vec![0.0f32; 2];
        let mut b = vec![0.0f32; 4];
        r.mixer.render(&mut a, 1);
        r.mixer.render(&mut b, 1);
        assert_eq!(a, [1.0, 1.0]);
        assert_eq!(b, [1.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn scheduled_sounds_start_on_their_frame() {
        let mut r = rig();
        r.cmds.push(Command::Play { sound: sound(0.5, 2), at: Some(5) }).ok();
        let mut a = vec![0.0f32; 4];
        r.mixer.render(&mut a, 1);
        let mut b = vec![0.0f32; 4];
        r.mixer.render(&mut b, 1);
        assert_eq!(a, [0.0; 4]);
        assert_eq!(b, [0.0, 0.5, 0.5, 0.0]);
        // A start already in the past plays immediately.
        r.cmds.push(Command::Play { sound: sound(0.25, 1), at: Some(2) }).ok();
        let mut c = vec![0.0f32; 2];
        r.mixer.render(&mut c, 1);
        assert_eq!(c, [0.25, 0.0]);
    }

    #[test]
    fn stop_fades_out_instead_of_cutting() {
        let mut r = rig();
        r.cmds.push(Command::Play { sound: sound(0.5, 10_000), at: None }).ok();
        let mut out = vec![0.0f32; 100];
        r.mixer.render(&mut out, 1);
        r.cmds.push(Command::Stop).ok();
        let mut out = vec![0.0f32; STOP_FADE_FRAMES + 10];
        r.mixer.render(&mut out, 1);
        assert!((out[0] - 0.5).abs() < 1e-6);
        // Falls smoothly: no step larger than one fade increment.
        let step = 0.5 / STOP_FADE_FRAMES as f32 + 1e-6;
        assert!(out.windows(2).all(|w| (w[0] - w[1]).abs() <= step));
        assert!(out[STOP_FADE_FRAMES..].iter().all(|&v| v == 0.0));
        assert!(r.mixer.voices.is_empty());
    }

    /// P4-10: what the tap hands the capture side lines up with the mic on the shared clock, so the
    /// only delay left is the room's.
    #[test]
    fn the_tap_lines_played_samples_up_with_the_mic() {
        let sr = 48_000u64;
        let ns = |frames: u64| u128::from(frames) * 1_000_000_000 / u128::from(sr);
        let (mut tx, rx) = rtrb::RingBuffer::new(TAP_SAMPLES);
        let (mut ttx, trx) = rtrb::RingBuffer::new(8192);
        let mut tap = PlaybackTap::new(rx, trx, sr as u32);
        // Played: noise from output frame 0; each 256-frame callback leaves the speaker 30 ms after
        // a base time.
        let mut seed = 5u32;
        let played: Vec<f32> = (0..sr)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect();
        let base = 2_000_000_000u128;
        for (k, chunk) in played.chunks(256).enumerate() {
            let f = k as u64 * 256;
            ttx.push((f, base + 30_000_000 + ns(f))).unwrap();
            for v in chunk {
                tx.push(*v).unwrap();
            }
        }
        // Capture started 7 ms after the base; the room adds 211 samples (4.4 ms) on the way.
        let room = 211u64;
        let mut capture = Timeline::new(sr as u32);
        for k in 0..200u64 {
            capture.push(k * 256, base + 7_000_000 + ns(k * 256));
        }
        let mic = |pos: u64| -> f32 {
            // The mic sample at `pos` is what left the speaker `room` samples earlier.
            let t = base + 7_000_000 + ns(pos) - ns(room);
            let frame = ((t - base - 30_000_000) * u128::from(sr) / 1_000_000_000) as usize;
            played.get(frame).copied().unwrap_or(0.0)
        };
        let first = 10_000u64;
        let mut far = vec![0.0f32; 4096];
        tap.played_during(&capture, first, &mut far);
        let mic: Vec<f32> = (first..first + 4096).map(mic).collect();
        let lag = (0..400usize)
            .max_by(|&a, &b| {
                let c = |l: usize| mic[l..].iter().zip(&far).map(|(x, y)| x * y).sum::<f32>();
                c(a).total_cmp(&c(b))
            })
            .unwrap();
        assert!(lag.abs_diff(room as usize) <= 1, "lag {lag}");
    }
}
