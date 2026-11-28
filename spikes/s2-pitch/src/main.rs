//! Spike S2: is a streaming pitch tracker fast and accurate enough for a live singing display?
//!
//! Feeds synthetic signals with known pitch to several backends in 10 ms chunks (like an audio
//! callback) and reports accuracy, voicing, false voicing, latency and CPU cost.

use pitch_core::{PitchEstimator, PitchTracker, PraatAcEstimator, PyinEstimator, SwipeEstimator};
use pitch_detection::detector::{PitchDetector, mcleod::McLeodDetector, yin::YINDetector};
use std::f32::consts::TAU;
use std::time::Instant;

const SR: u32 = 48_000;
const CHUNK: usize = 480; // 10 ms
const PRE: f32 = 0.3; // silence before the tone
const TONE: f32 = 2.5;
const POST: f32 = 0.3;

/// One pitch estimate with the time of the audio it describes and the time it became available.
struct Est {
    content_t: f32,
    emitted_t: f32,
    f0: Option<f32>,
}

trait Backend {
    fn name(&self) -> String;
    /// Feed a chunk; `fed_t` is the stream time after this chunk.
    fn feed(&mut self, chunk: &[f32], fed_t: f32, out: &mut Vec<Est>);
    fn reset(&mut self);
}

struct CoreBackend {
    label: &'static str,
    make: fn() -> Box<dyn PitchEstimator>,
    tracker: PitchTracker,
    conf: f32,
}

impl CoreBackend {
    fn new(label: &'static str, make: fn() -> Box<dyn PitchEstimator>, conf: f32) -> Self {
        let tracker = PitchTracker::from_boxed(make(), SR, CHUNK).expect("tracker");
        Self { label, make, tracker, conf }
    }
}

impl Backend for CoreBackend {
    fn name(&self) -> String {
        format!("pitch-core/{}", self.label)
    }
    fn feed(&mut self, chunk: &[f32], fed_t: f32, out: &mut Vec<Est>) {
        for f in self.tracker.process(chunk).expect("process") {
            if f.is_preliminary {
                continue;
            }
            let voiced = f.pitch_hz > 0.0 && f.confidence >= self.conf;
            out.push(Est { content_t: f.time_s, emitted_t: fed_t, f0: voiced.then_some(f.pitch_hz) });
        }
    }
    fn reset(&mut self) {
        self.tracker = PitchTracker::from_boxed((self.make)(), SR, CHUNK).expect("tracker");
    }
}

/// Sliding-window wrapper for the `pitch-detection` crate (no internal buffering of its own).
struct WindowBackend {
    label: &'static str,
    window: usize,
    buf: Vec<f32>,
    fed: usize,
    det: Box<dyn PitchDetector<f32>>,
}

impl Backend for WindowBackend {
    fn name(&self) -> String {
        format!("pitch-detection/{} w{}", self.label, self.window)
    }
    fn feed(&mut self, chunk: &[f32], fed_t: f32, out: &mut Vec<Est>) {
        self.buf.extend_from_slice(chunk);
        self.fed += chunk.len();
        if self.buf.len() > self.window {
            let excess = self.buf.len() - self.window;
            self.buf.drain(..excess);
        }
        if self.buf.len() < self.window {
            return;
        }
        let p = self.det.get_pitch(&self.buf, SR as usize, 0.5, 0.6);
        let content_t = (self.fed - self.window / 2) as f32 / SR as f32;
        out.push(Est { content_t, emitted_t: fed_t, f0: p.map(|p| p.frequency) });
    }
    fn reset(&mut self) {
        self.buf.clear();
        self.fed = 0;
    }
}

// ---------- synthetic signals ----------

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
    }
}

#[derive(Clone, Copy)]
enum Timbre {
    Sine,
    Voice,
    VoiceNoFundamental,
}

struct Signal {
    name: String,
    samples: Vec<f32>,
    truth: Box<dyn Fn(f32) -> f32>, // 0 = unvoiced
}

fn formant_gain(f: f32) -> f32 {
    let r = |c: f32, b: f32| 1.0 / (1.0 + ((f - c) / b).powi(2));
    0.08 + r(700.0, 130.0) + 0.7 * r(1200.0, 150.0) + 0.3 * r(2600.0, 250.0)
}

fn synth(name: &str, timbre: Timbre, f0_at: impl Fn(f32) -> f32 + 'static, snr_db: f32) -> Signal {
    let total = ((PRE + TONE + POST) * SR as f32) as usize;
    let mut s = vec![0.0f32; total];
    let mut phase = 0.0f32;
    let mut rng = Rng(0x9E3779B97F4A7C15);
    let f0_box: Box<dyn Fn(f32) -> f32> = Box::new(f0_at);
    for (i, v) in s.iter_mut().enumerate() {
        let t = i as f32 / SR as f32;
        if t < PRE || t >= PRE + TONE {
            continue;
        }
        let f0 = f0_box(t - PRE);
        phase = (phase + f0 / SR as f32).fract();
        // 20 ms fade in/out to avoid clicks.
        let env = ((t - PRE) / 0.02).min(1.0).min((PRE + TONE - t) / 0.02);
        let mut x = 0.0;
        match timbre {
            Timbre::Sine => x = (TAU * phase).sin(),
            Timbre::Voice | Timbre::VoiceNoFundamental => {
                let first = if matches!(timbre, Timbre::VoiceNoFundamental) { 2 } else { 1 };
                let mut k = first;
                while (k as f32) * f0 < 8000.0 {
                    let mut a = formant_gain(k as f32 * f0) / (k as f32).powf(1.2);
                    if matches!(timbre, Timbre::VoiceNoFundamental) && k == 2 {
                        a *= 0.5;
                    }
                    x += a * (TAU * phase * k as f32).sin();
                    k += 1;
                }
            }
        }
        *v = x * env;
    }
    // Normalize tone to -12 dBFS peak, then add white noise at the requested SNR.
    let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-9);
    let gain = 0.25 / peak;
    let rms = (s.iter().map(|v| (v * gain).powi(2)).sum::<f32>() / ((TONE * SR as f32) as f32)).sqrt();
    let noise_amp = rms / 10f32.powf(snr_db / 20.0) * 3f32.sqrt();
    for v in s.iter_mut() {
        *v = *v * gain + noise_amp * rng.next();
    }
    let f0_truth = f0_box;
    Signal {
        name: name.to_string(),
        samples: s,
        truth: Box::new(move |t| if t >= PRE && t < PRE + TONE { f0_truth(t - PRE) } else { 0.0 }),
    }
}

fn noise_only(name: &str, level_dbfs: f32, brown: bool) -> Signal {
    let total = ((PRE + TONE + POST) * SR as f32) as usize;
    let mut rng = Rng(12345);
    let amp = 10f32.powf(level_dbfs / 20.0);
    let mut acc = 0.0f32;
    let mut s: Vec<f32> = (0..total)
        .map(|_| {
            let w = rng.next();
            if brown {
                acc = 0.98 * acc + 0.2 * w; // fan-like low-frequency noise
                acc
            } else {
                w
            }
        })
        .collect();
    let rms = (s.iter().map(|v| v * v).sum::<f32>() / total as f32).sqrt().max(1e-9);
    for v in s.iter_mut() {
        *v *= amp / rms;
    }
    Signal { name: name.to_string(), samples: s, truth: Box::new(|_| 0.0) }
}

fn signals() -> Vec<Signal> {
    let mut v = Vec::new();
    for f in [70.0f32, 110.0, 220.0, 440.0, 880.0, 1046.5] {
        v.push(synth(&format!("sine {f:.0} Hz"), Timbre::Sine, move |_| f, 40.0));
    }
    for f in [82.4f32, 98.0, 146.8, 220.0, 329.6, 523.3, 784.0] {
        v.push(synth(&format!("voice {f:.0} Hz"), Timbre::Voice, move |_| f, 30.0));
    }
    for f in [82.4f32, 110.0] {
        v.push(synth(&format!("voice {f:.0} Hz, no fundamental"), Timbre::VoiceNoFundamental, move |_| f, 30.0));
    }
    v.push(synth("voice 220 Hz, noisy (15 dB SNR)", Timbre::Voice, |_| 220.0, 15.0));
    v.push(synth("vibrato 220 Hz ±50c 5.5 Hz", Timbre::Voice, |t| 220.0 * 2f32.powf(50.0 * (TAU * 5.5 * t).sin() / 1200.0), 30.0));
    v.push(synth("glide 110→440 Hz", Timbre::Voice, |t| 110.0 * 4f32.powf(t / TONE), 30.0));
    v.push(noise_only("silence (-70 dBFS white)", -70.0, false));
    v.push(noise_only("fan noise (-40 dBFS brown)", -40.0, true));
    v.push(noise_only("room noise (-45 dBFS white)", -45.0, false));
    v
}

// ---------- evaluation ----------

#[derive(Default)]
struct Stats {
    voiced_frames: usize,
    voiced_hits: usize,
    gross: usize,
    octave: usize,
    abs_cents: Vec<f32>,
    unvoiced_frames: usize,
    false_voiced: usize,
    latency: Vec<f32>,
    onset: Vec<f32>,
    cpu_s: f64,
    audio_s: f64,
}

fn percentile(v: &mut [f32], p: f32) -> f32 {
    if v.is_empty() {
        return f32::NAN;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f32 * p).round() as usize]
}

fn run(b: &mut dyn Backend, sig: &Signal, st: &mut Stats, verbose: bool) {
    b.reset();
    let mut out = Vec::new();
    let t0 = Instant::now();
    let mut fed = 0usize;
    for chunk in sig.samples.chunks(CHUNK) {
        fed += chunk.len();
        b.feed(chunk, fed as f32 / SR as f32, &mut out);
    }
    st.cpu_s += t0.elapsed().as_secs_f64();
    st.audio_s += sig.samples.len() as f64 / SR as f64;

    let mut local = Stats::default();
    let mut onset_found = false;
    for e in &out {
        local.latency.push(e.emitted_t - e.content_t);
        let truth = (sig.truth)(e.content_t);
        let near_edge = (e.content_t - PRE).abs() < 0.15 || (e.content_t - PRE - TONE).abs() < 0.1;
        if truth > 0.0 {
            if let Some(f) = e.f0 {
                let c = 1200.0 * (f / truth).log2();
                if !onset_found && c.abs() < 50.0 {
                    onset_found = true;
                    local.onset.push(e.emitted_t - PRE);
                }
            }
            if near_edge {
                continue;
            }
            local.voiced_frames += 1;
            if let Some(f) = e.f0 {
                local.voiced_hits += 1;
                let c = 1200.0 * (f / truth).log2();
                if c.abs() > 50.0 {
                    local.gross += 1;
                }
                if (c.abs() - 1200.0).abs() < 100.0 {
                    local.octave += 1;
                }
                local.abs_cents.push(c.abs());
            }
        } else if !near_edge {
            local.unvoiced_frames += 1;
            if e.f0.is_some() {
                local.false_voiced += 1;
            }
        }
    }
    if verbose {
        let mut ac = local.abs_cents.clone();
        println!(
            "    {:<36} voiced {:>5.1}%  median {:>6.1}c  gross {:>5.1}%  false-voiced {:>5.1}%  onset {}",
            sig.name,
            pct(local.voiced_hits, local.voiced_frames),
            percentile(&mut ac, 0.5),
            pct(local.gross, local.voiced_hits),
            pct(local.false_voiced, local.unvoiced_frames),
            local.onset.first().map(|o| format!("{:.0} ms", o * 1000.0)).unwrap_or("-".into()),
        );
    }
    st.voiced_frames += local.voiced_frames;
    st.voiced_hits += local.voiced_hits;
    st.gross += local.gross;
    st.octave += local.octave;
    st.abs_cents.extend(local.abs_cents);
    st.unvoiced_frames += local.unvoiced_frames;
    st.false_voiced += local.false_voiced;
    st.latency.extend(local.latency);
    st.onset.extend(local.onset);
}

fn pct(a: usize, b: usize) -> f32 {
    if b == 0 { f32::NAN } else { 100.0 * a as f32 / b as f32 }
}

fn main() {
    let verbose = std::env::args().any(|a| a == "-v");
    let sigs = signals();
    let mut backends: Vec<Box<dyn Backend>> = vec![
        Box::new(CoreBackend::new("praat_ac", || Box::new(PraatAcEstimator::new(true).unwrap()), 0.3)),
        Box::new(CoreBackend::new("swipe", || Box::new(SwipeEstimator::new().unwrap()), 0.3)),
        Box::new(CoreBackend::new("pyin", || Box::new(PyinEstimator::new().unwrap()), 0.3)),
        Box::new(WindowBackend { label: "mcleod", window: 2048, buf: vec![], fed: 0, det: Box::new(McLeodDetector::new(2048, 1024)) }),
        Box::new(WindowBackend { label: "mcleod", window: 1024, buf: vec![], fed: 0, det: Box::new(McLeodDetector::new(1024, 512)) }),
        Box::new(WindowBackend { label: "yin", window: 2048, buf: vec![], fed: 0, det: Box::new(YINDetector::new(2048, 1024)) }),
    ];
    println!("Spike S2 — {} signals, 10 ms chunks at {} Hz\n", sigs.len(), SR);
    println!(
        "{:<28} {:>8} {:>9} {:>9} {:>7} {:>7} {:>11} {:>9} {:>9} {:>8}",
        "backend", "voiced%", "med|c|", "p90|c|", "gross%", "oct%", "falseVoic%", "lat med", "onset med", "CPU%"
    );
    for b in backends.iter_mut() {
        let mut st = Stats::default();
        if verbose {
            println!("  {}", b.name());
        }
        for s in &sigs {
            run(b.as_mut(), s, &mut st, verbose);
        }
        println!(
            "{:<28} {:>8.1} {:>9.1} {:>9.1} {:>7.1} {:>7.1} {:>11.1} {:>7.0}ms {:>7.0}ms {:>8.2}",
            b.name(),
            pct(st.voiced_hits, st.voiced_frames),
            percentile(&mut st.abs_cents.clone(), 0.5),
            percentile(&mut st.abs_cents.clone(), 0.9),
            pct(st.gross, st.voiced_hits),
            pct(st.octave, st.voiced_hits),
            pct(st.false_voiced, st.unvoiced_frames),
            percentile(&mut st.latency, 0.5) * 1000.0,
            percentile(&mut st.onset, 0.5) * 1000.0,
            100.0 * st.cpu_s / st.audio_s,
        );
    }
}
