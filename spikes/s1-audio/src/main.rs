//! Spikes S1 + S4: laptop audio I/O, latency, speaker leak, and real-voice pitch checks.
//!
//! Subcommands (run with `cargo run --release -- <cmd>`):
//!   devices                 list audio devices and default configs
//!   duplex [seconds]        run input + output together, count dropouts and callback timing
//!   latency                 play clicks on the speakers and find them in the mic (speakers only)
//!   tap [count]             tap Enter on each click; compare speakers vs. AirPods
//!   leak                    reference-tone leak into the mic vs. your singing level
//!   sing                    guided recordings of your voice (saved locally, never committed)
//!   analyze <wav>...        compare pitch trackers on real recordings

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, StreamConfig};
use pitch_core::{PitchTracker, PyinEstimator};
use pitch_detection::detector::{PitchDetector, mcleod::McLeodDetector, yin::YINDetector};
use std::f32::consts::TAU;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SR: u32 = 48_000;

// ---------------------------------------------------------------- devices

/// Device choice from `--in <text>` / `--out <text>` (substring of the PipeWire node name or description).
static SELECT: std::sync::OnceLock<(Option<String>, Option<String>)> = std::sync::OnceLock::new();

fn host() -> cpal::Host {
    // Native PipeWire host: devices are real PipeWire nodes, so we can name and pick the exact mic.
    cpal::host_from_id(cpal::HostId::PipeWire).unwrap_or_else(|_| cpal::default_host())
}

fn dev_id(d: &Device) -> String {
    d.id().map(|i| i.to_string()).unwrap_or_else(|_| "?".into())
}

fn dev_name(d: &Device) -> String {
    let desc = d.description().map(|x| x.name().to_string()).unwrap_or_else(|_| "?".into());
    format!("{desc} [{}]", dev_id(d))
}

fn matches(d: &Device, want: &str) -> bool {
    let w = want.to_lowercase();
    dev_name(d).to_lowercase().contains(&w)
}

fn input_device() -> Device {
    let h = host();
    let want = SELECT.get().and_then(|s| s.0.clone());
    let devs: Vec<Device> = h.input_devices().expect("inputs").collect();
    let chosen = match want {
        Some(w) => devs.into_iter().find(|d| matches(d, &w)).unwrap_or_else(|| panic!("no input matches '{w}'; run `devices`")),
        // Default: the laptop's built-in analog mic, never a Bluetooth headset mic.
        None => devs
            .iter()
            .find(|d| { let n = dev_name(d); n.contains("alsa_input") && n.contains("analog") })
            .cloned()
            .or_else(|| h.default_input_device())
            .expect("no input device"),
    };
    chosen
}

fn output_device() -> Device {
    let h = host();
    match SELECT.get().and_then(|s| s.1.clone()) {
        Some(w) => h.output_devices().expect("outputs").find(|d| matches(d, &w)).unwrap_or_else(|| panic!("no output matches '{w}'; run `devices`")),
        None => h.default_output_device().expect("no output device"),
    }
}

/// Prints the exact devices in use and warns about Bluetooth headset mics.
fn announce() {
    let (i, o) = (input_device(), output_device());
    println!("Input : {}", dev_name(&i));
    println!("Output: {} (system default unless --out is given)", dev_name(&o));
    if dev_name(&i).to_lowercase().contains("bluez") {
        println!("WARNING: the input is a Bluetooth headset mic (low bandwidth, codec artifacts). Results are not valid for tone or pitch analysis.");
    }
}

fn config_for(d: &Device, input: bool) -> StreamConfig {
    let def = if input { d.default_input_config() } else { d.default_output_config() }.expect("config");
    StreamConfig { channels: def.channels(), sample_rate: SR, buffer_size: cpal::BufferSize::Default }
}

fn cmd_devices() {
    let h = host();
    println!("Host: {:?}", h.id());
    for d in h.input_devices().expect("inputs") {
        println!("  in : {}  default {:?}", dev_name(&d), d.default_input_config().ok());
    }
    for d in h.output_devices().expect("outputs") {
        println!("  out: {}  default {:?}", dev_name(&d), d.default_output_config().ok());
    }
    println!("Selected input : {}", dev_name(&input_device()));
    println!("Selected output: {}", dev_name(&output_device()));
}

// ---------------------------------------------------------------- capture helper

/// Mono capture with callback statistics. Samples go through a lock-free ring buffer.
struct Capture {
    _stream: cpal::Stream,
    rx: rtrb::Consumer<f32>,
    stats: Arc<CbStats>,
    /// (absolute sample index of chunk start, capture instant in ns) per callback.
    chunk_times: Arc<Mutex<Vec<(u64, u128)>>>,
}

#[derive(Default)]
struct CbStats {
    calls: AtomicU64,
    frames_min: AtomicU64,
    frames_max: AtomicU64,
    max_gap_us: AtomicU64,
    errors: AtomicU64,
    dropped: AtomicU64,
    latency_us_sum: AtomicU64,
}

fn start_capture() -> Capture {
    let dev = input_device();
    let cfg = config_for(&dev, true);
    let ch = cfg.channels as usize;
    let (mut tx, rx) = rtrb::RingBuffer::<f32>::new(SR as usize * 120);
    let stats = Arc::new(CbStats { frames_min: AtomicU64::new(u64::MAX), ..Default::default() });
    let chunk_times = Arc::new(Mutex::new(Vec::with_capacity(100_000)));
    let (s2, ct2, s3) = (stats.clone(), chunk_times.clone(), stats.clone());
    let mut last: Option<Instant> = None;
    let mut fed: u64 = 0;
    let stream = dev
        .build_input_stream::<f32, _, _>(
            cfg,
            move |data, info| {
                let now = Instant::now();
                let frames = (data.len() / ch) as u64;
                s2.calls.fetch_add(1, Relaxed);
                s2.frames_min.fetch_min(frames, Relaxed);
                s2.frames_max.fetch_max(frames, Relaxed);
                if let Some(l) = last {
                    s2.max_gap_us.fetch_max(now.duration_since(l).as_micros() as u64, Relaxed);
                }
                last = Some(now);
                let ts = info.timestamp();
                let lat = ts.callback.as_nanos().saturating_sub(ts.capture.as_nanos()) / 1000;
                s2.latency_us_sum.fetch_add(lat as u64, Relaxed);
                if let Ok(mut v) = ct2.try_lock() {
                    v.push((fed, ts.capture.as_nanos()));
                }
                for f in data.chunks(ch) {
                    let m = f.iter().sum::<f32>() / ch as f32;
                    if tx.push(m).is_err() {
                        s2.dropped.fetch_add(1, Relaxed);
                    }
                }
                fed += frames;
            },
            move |e| {
                eprintln!("input stream error: {e}");
                s3.errors.fetch_add(1, Relaxed);
            },
            None,
        )
        .expect("build input stream");
    stream.play().expect("play input");
    // A suspended PipeWire source delivers silence for a moment after it starts; give it time.
    std::thread::sleep(Duration::from_millis(800));
    Capture { _stream: stream, rx, stats, chunk_times }
}

impl Capture {
    fn drain(&mut self, out: &mut Vec<f32>) {
        while let Ok(s) = self.rx.pop() {
            out.push(s);
        }
    }
    fn record(&mut self, secs: f32) -> Vec<f32> {
        let mut v = Vec::new();
        self.drain(&mut v); // discard anything buffered before
        v.clear();
        self.collect(v, secs)
    }
    /// Keep everything since the stream started, so sample i has absolute frame index i.
    fn record_from_start(&mut self, secs: f32) -> Vec<f32> {
        self.collect(Vec::new(), secs)
    }
    fn collect(&mut self, mut v: Vec<f32>, secs: f32) -> Vec<f32> {
        let end = Instant::now() + Duration::from_secs_f32(secs);
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
            self.drain(&mut v);
        }
        v
    }
}

// ---------------------------------------------------------------- playback helper

type Gen = Box<dyn FnMut(u64) -> f32 + Send>;

/// Output stream driven by a sample generator; records the playback instant of frame 0 offsets.
struct Playback {
    _stream: cpal::Stream,
    stats: Arc<CbStats>,
    /// (absolute frame index of buffer start, predicted playback instant in ns) per callback.
    buf_times: Arc<Mutex<Vec<(u64, u128)>>>,
    /// Mapping from the stream clock to the system clock: (Instant, stream ns) at one callback.
    clock_map: Arc<Mutex<Option<(Instant, u128)>>>,
    generator: Arc<Mutex<Gen>>,
}

fn start_playback(generator: Gen) -> Playback {
    let dev = output_device();
    let cfg = config_for(&dev, false);
    let ch = cfg.channels as usize;
    let stats = Arc::new(CbStats { frames_min: AtomicU64::new(u64::MAX), ..Default::default() });
    let buf_times = Arc::new(Mutex::new(Vec::with_capacity(100_000)));
    let clock_map = Arc::new(Mutex::new(None));
    let generator = Arc::new(Mutex::new(generator));
    let (s2, bt2, cm2, g2, s3) = (stats.clone(), buf_times.clone(), clock_map.clone(), generator.clone(), stats.clone());
    let mut frame: u64 = 0;
    let mut last: Option<Instant> = None;
    let stream = dev
        .build_output_stream::<f32, _, _>(
            cfg,
            move |data, info| {
                let now = Instant::now();
                let frames = (data.len() / ch) as u64;
                s2.calls.fetch_add(1, Relaxed);
                s2.frames_min.fetch_min(frames, Relaxed);
                s2.frames_max.fetch_max(frames, Relaxed);
                if let Some(l) = last {
                    s2.max_gap_us.fetch_max(now.duration_since(l).as_micros() as u64, Relaxed);
                }
                last = Some(now);
                let ts = info.timestamp();
                let lat = ts.playback.as_nanos().saturating_sub(ts.callback.as_nanos()) / 1000;
                s2.latency_us_sum.fetch_add(lat as u64, Relaxed);
                if let Ok(mut m) = cm2.try_lock() {
                    *m = Some((now, ts.callback.as_nanos()));
                }
                if let Ok(mut v) = bt2.try_lock() {
                    v.push((frame, ts.playback.as_nanos()));
                }
                let mut g = g2.lock().unwrap();
                for f in data.chunks_mut(ch) {
                    let s = g(frame);
                    f.iter_mut().for_each(|x| *x = s);
                    frame += 1;
                }
            },
            move |e| {
                eprintln!("output stream error: {e}");
                s3.errors.fetch_add(1, Relaxed);
            },
            None,
        )
        .expect("build output stream");
    stream.play().expect("play output");
    Playback { _stream: stream, stats, buf_times, clock_map, generator }
}

impl Playback {
    fn set(&self, g: Gen) {
        *self.generator.lock().unwrap() = g;
    }
    /// Predicted playback instant (stream clock, ns) of an absolute output frame.
    fn playback_ns(&self, frame: u64) -> Option<u128> {
        let v = self.buf_times.lock().unwrap();
        let idx = v.partition_point(|(f, _)| *f <= frame);
        if idx == 0 {
            return None;
        }
        let (f0, t0) = v[idx - 1];
        Some(t0 + (frame - f0) as u128 * 1_000_000_000 / SR as u128)
    }
    fn to_instant(&self, stream_ns: u128) -> Option<Instant> {
        let (inst, ns) = (*self.clock_map.lock().unwrap())?;
        if stream_ns >= ns {
            Some(inst + Duration::from_nanos((stream_ns - ns) as u64))
        } else {
            inst.checked_sub(Duration::from_nanos((ns - stream_ns) as u64))
        }
    }
}

fn print_stats(label: &str, s: &CbStats) {
    let calls = s.calls.load(Relaxed).max(1);
    println!(
        "  {label}: callbacks {calls}, frames/callback {}–{}, max gap {:.1} ms, avg reported latency {:.1} ms, errors {}, ring drops {}",
        s.frames_min.load(Relaxed),
        s.frames_max.load(Relaxed),
        s.max_gap_us.load(Relaxed) as f64 / 1000.0,
        s.latency_us_sum.load(Relaxed) as f64 / calls as f64 / 1000.0,
        s.errors.load(Relaxed),
        s.dropped.load(Relaxed),
    );
}

// ---------------------------------------------------------------- synthesis

fn midi_hz(m: f32) -> f32 {
    440.0 * 2f32.powf((m - 69.0) / 12.0)
}

/// Harmonic-rich reference tone (piano-like decay is not needed for the spike).
fn tone(hz: f32, start: u64, len: u64, amp: f32) -> Gen {
    Box::new(move |f| {
        if f < start || f >= start + len {
            return 0.0;
        }
        let t = (f - start) as f32 / SR as f32;
        let env = (t / 0.02).min(1.0).min(((start + len - f) as f32 / SR as f32) / 0.02);
        let mut x = 0.0;
        for k in 1..=8 {
            x += (TAU * hz * k as f32 * t).sin() / k as f32;
        }
        amp * env * x / 2.2
    })
}

// ---------------------------------------------------------------- analysis helpers

fn rms_db(x: &[f32]) -> f32 {
    let r = (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt();
    20.0 * r.max(1e-9).log10()
}

fn frame_db(x: &[f32], hop: usize) -> Vec<f32> {
    x.chunks(hop).map(rms_db).collect()
}

fn pct(v: &mut Vec<f32>, p: f32) -> f32 {
    if v.is_empty() {
        return f32::NAN;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f32 * p).round() as usize]
}

/// Live-style McLeod track: 2048 window, 10 ms hop. Returns per-hop Option<Hz>.
fn mcleod_track(x: &[f32]) -> Vec<Option<f32>> {
    let mut det = McLeodDetector::new(2048, 1024);
    (0..x.len().saturating_sub(2048) / 480)
        .map(|i| det.get_pitch(&x[i * 480..i * 480 + 2048], SR as usize, 0.5, 0.6).map(|p| p.frequency))
        .collect()
}

fn yin_track(x: &[f32]) -> Vec<Option<f32>> {
    let mut det = YINDetector::new(2048, 1024);
    (0..x.len().saturating_sub(2048) / 480)
        .map(|i| det.get_pitch(&x[i * 480..i * 480 + 2048], SR as usize, 0.5, 0.6).map(|p| p.frequency))
        .collect()
}

/// Offline pYIN reference, resampled onto the same 10 ms grid (window centers).
fn pyin_track(x: &[f32], n: usize) -> Vec<Option<f32>> {
    let mut tr = PitchTracker::new(PyinEstimator::new().unwrap(), SR, 4800).unwrap();
    let mut frames = Vec::new();
    for c in x.chunks(4800) {
        frames.extend(tr.process(c).unwrap());
    }
    frames.extend(tr.process(&vec![0.0; SR as usize]).unwrap()); // flush
    (0..n)
        .map(|i| {
            let t = (i * 480 + 1024) as f32 / SR as f32;
            frames
                .iter()
                .min_by(|a, b| (a.time_s - t).abs().partial_cmp(&(b.time_s - t).abs()).unwrap())
                .filter(|f| (f.time_s - t).abs() < 0.015 && f.pitch_hz > 0.0 && f.confidence > 0.3)
                .map(|f| f.pitch_hz)
        })
        .collect()
}

fn note_name(hz: f32) -> String {
    let m = 69.0 + 12.0 * (hz / 440.0).log2();
    let r = m.round();
    let names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{} {:+.0}c", names[(r as i32).rem_euclid(12) as usize], (r as i32) / 12 - 1, (m - r) * 100.0)
}

fn prompt(msg: &str) {
    print!("{msg} [Enter] ");
    std::io::stdout().flush().ok();
    let mut s = String::new();
    std::io::stdin().read_line(&mut s).ok();
}

fn countdown() {
    for i in (1..=3).rev() {
        print!("{i}… ");
        std::io::stdout().flush().ok();
        std::thread::sleep(Duration::from_millis(700));
    }
    println!("GO");
}

fn recordings_dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap()).join(".local/share"));
    let d = base.join("vocal-coach/spike-recordings");
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn save_wav(path: &PathBuf, x: &[f32]) {
    let spec = hound::WavSpec { channels: 1, sample_rate: SR, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for s in x {
        w.write_sample(*s).unwrap();
    }
    w.finalize().unwrap();
    println!("  saved {}", path.display());
}

fn load_wav(path: &str) -> Vec<f32> {
    let mut r = hound::WavReader::open(path).expect("open wav");
    let spec = r.spec();
    assert_eq!(spec.sample_rate, SR, "expected 48 kHz");
    let ch = spec.channels as usize;
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(|s| s.unwrap()).collect(),
        hound::SampleFormat::Int => {
            let scale = (1u64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|s| s.unwrap() as f32 / scale).collect()
        }
    };
    raw.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect()
}

// ---------------------------------------------------------------- commands

fn cmd_duplex(secs: u64) {
    println!("Duplex test for {secs} s");
    announce();
    println!("Nothing is recorded or saved. Output plays silence.");
    let mut cap = start_capture();
    let pb = start_playback(Box::new(|_| 0.0));
    let mut sink = Vec::new();
    let start = Instant::now();
    let mut next = 10;
    while start.elapsed().as_secs() < secs {
        std::thread::sleep(Duration::from_millis(50));
        sink.clear();
        cap.drain(&mut sink);
        if start.elapsed().as_secs() >= next {
            println!("  {next:>4} s  in errors {}  out errors {}  ring drops {}", cap.stats.errors.load(Relaxed), pb.stats.errors.load(Relaxed), cap.stats.dropped.load(Relaxed));
            next += 10;
        }
    }
    println!("Summary:");
    print_stats("input ", &cap.stats);
    print_stats("output", &pb.stats);
}

fn cmd_latency() {
    println!("Click latency test.");
    announce();
    println!("Use the LAPTOP SPEAKERS for this test (Bluetooth earbuds cannot be heard by the mic).");
    println!("Keep the room quiet; 20 clicks follow, one every 0.5 s.");
    prompt("Ready?");
    let mut cap = start_capture();
    let click_frames: Vec<u64> = (0..20).map(|k| SR as u64 + k * SR as u64 / 2).collect();
    let cf = click_frames.clone();
    let pb = start_playback(Box::new(move |f| {
        cf.iter().find(|&&c| f >= c && f < c + 48).map(|&c| if (f - c) % 2 == 0 { 0.6 } else { -0.6 }).unwrap_or(0.0)
    }));
    let x = cap.record_from_start(12.0);
    let chunks = cap.chunk_times.lock().unwrap().clone();
    // Detect clicks: first-difference energy above a noise-relative threshold.
    let d: Vec<f32> = x.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
    let mut sorted = d.clone();
    let noise = pct(&mut sorted, 0.99);
    let thr = (noise * 8.0).max(0.01);
    let mut onsets = Vec::new();
    let mut i = 0;
    while i < d.len() {
        if d[i] > thr {
            onsets.push(i);
            i += SR as usize / 5;
        } else {
            i += 1;
        }
    }
    // x was captured from the first input frame, so x[i] has absolute frame index i.
    let mut delays = Vec::new();
    for &o in &onsets {
        let abs = o as u64;
        let idx = chunks.partition_point(|(f, _)| *f <= abs);
        if idx == 0 {
            continue;
        }
        let (f0, t0) = chunks[idx - 1];
        let cap_ns = t0 + (abs - f0) as u128 * 1_000_000_000 / SR as u128;
        if let Some(pb_ns) = click_frames.iter().filter_map(|&c| pb.playback_ns(c)).filter(|&p| p <= cap_ns + 50_000_000).last() {
            delays.push((cap_ns as f64 - pb_ns as f64) / 1e6);
        }
    }
    println!("Detected {} of 20 clicks (threshold {:.4}).", onsets.len(), thr);
    print_stats("input ", &cap.stats);
    print_stats("output", &pb.stats);
    if delays.is_empty() {
        println!("No clicks matched. Is the output the laptop speakers, and is the volume up?");
        return;
    }
    let mut dd: Vec<f32> = delays.iter().map(|&v| v as f32).collect();
    println!(
        "Timestamp-based acoustic delay (capture instant − predicted playback instant): median {:.1} ms, min {:.1}, max {:.1}",
        pct(&mut dd.clone(), 0.5),
        pct(&mut dd.clone(), 0.0),
        pct(&mut dd, 1.0)
    );
    println!("Ideal is about 1 ms (sound travel). A large or unstable value means the backend's timestamps");
    println!("cannot be trusted and the app must calibrate an offset empirically.");
}

fn cmd_tap(count: usize) {
    println!("Tap-along test.");
    announce();
    println!("A click plays every 0.75 s. Press Enter exactly on each click, {count} times.");
    println!("Run this once on the laptop speakers and once on the AirPods; the difference is the Bluetooth delay.");
    prompt("Ready?");
    let start_frame = SR as u64;
    let period = SR as u64 * 3 / 4;
    let clicks: Vec<u64> = (0..count as u64 + 4).map(|k| start_frame + k * period).collect();
    let cl = clicks.clone();
    let pb = start_playback(Box::new(move |f| {
        cl.iter().find(|&&c| f >= c && f < c + 240).map(|&c| 0.7 * (TAU * 1500.0 * (f - c) as f32 / SR as f32).sin()).unwrap_or(0.0)
    }));
    let stop = Arc::new(AtomicBool::new(false));
    let mut taps = Vec::new();
    for _ in 0..count + 2 {
        let mut s = String::new();
        std::io::stdin().read_line(&mut s).ok();
        taps.push(Instant::now());
    }
    stop.store(true, Relaxed);
    let heard: Vec<Instant> = clicks.iter().filter_map(|&c| pb.playback_ns(c).and_then(|ns| pb.to_instant(ns))).collect();
    let mut diffs: Vec<f32> = taps
        .iter()
        .skip(2) // warm-up taps
        .filter_map(|t| {
            heard
                .iter()
                .map(|h| if *t >= *h { t.duration_since(*h).as_secs_f32() } else { -h.duration_since(*t).as_secs_f32() })
                .min_by(|a, b| a.abs().partial_cmp(&b.abs()).unwrap())
        })
        .map(|s| s * 1000.0)
        .collect();
    println!(
        "Tap minus predicted click time: median {:.0} ms, spread (p10–p90) {:.0} to {:.0} ms over {} taps",
        pct(&mut diffs.clone(), 0.5),
        pct(&mut diffs.clone(), 0.1),
        pct(&mut diffs, 0.9),
        count
    );
    print_stats("output", &pb.stats);
}

fn cmd_leak() {
    println!("Speaker leak test.");
    announce();
    announce();
    println!("Set the system volume to the level you would practice with. Use the laptop speakers.");
    println!("Audio is analyzed in memory only; nothing is saved.");
    prompt("Step 1: stay silent for 3 s to measure the noise floor.");
    let mut cap = start_capture();
    let floor = cap.record(3.0);
    let fd_all = frame_db(&floor, 480);
    let zero_frames = fd_all.iter().filter(|d| **d < -150.0).count();
    let mut fd: Vec<f32> = fd_all.into_iter().filter(|d| *d >= -150.0).collect();
    let floor_db = pct(&mut fd, 0.5);
    println!("  noise floor (median 10 ms frames): {floor_db:.1} dBFS ({zero_frames} digitally silent frames ignored)");

    let notes = [45.0f32, 57.0, 69.0]; // A2, A3, A4
    let pb = start_playback(Box::new(|_| 0.0));
    println!("Step 2: stay silent while three reference tones play (A2, A3, A4).");
    prompt("Ready?");
    let mut leak = Vec::new();
    for &m in &notes {
        // The generator anchors the tone at the first frame it is asked for.
        let base = Arc::new(Mutex::new(None::<u64>));
        let b2 = base.clone();
        let hz = midi_hz(m);
        pb.set(Box::new(move |f| {
            let mut b = b2.lock().unwrap();
            let s = *b.get_or_insert(f);
            tone(hz, s, SR as u64 * 2, 0.5)(f)
        }));
        let x = cap.record(2.0);
        let core = &x[SR as usize / 4..(SR as usize * 7 / 4).min(x.len())];
        let tr = mcleod_track(core);
        let voiced = tr.iter().filter(|p| p.is_some()).count() as f32 / tr.len().max(1) as f32 * 100.0;
        let mut hz_v: Vec<f32> = tr.iter().flatten().copied().collect();
        let med = pct(&mut hz_v, 0.5);
        println!(
            "  {}: leak level {:.1} dBFS ({:+.1} dB over floor), pitch detected in {voiced:.0}% of frames{}",
            note_name(hz),
            rms_db(core),
            rms_db(core) - floor_db,
            if med.is_finite() { format!(", heard as {}", note_name(med)) } else { String::new() }
        );
        leak.push(rms_db(core));
        pb.set(Box::new(|_| 0.0));
        std::thread::sleep(Duration::from_millis(400));
    }

    println!("Step 3: listen to each tone, then sing it back on 'ah' at a comfortable level for 3 s.");
    println!("(If a note is out of your range, sing it an octave up or down.)");
    for (i, &m) in notes.iter().enumerate() {
        let hz = midi_hz(m);
        prompt(&format!("  Next: {}.", note_name(hz)));
        let base = Arc::new(Mutex::new(None::<u64>));
        let b2 = base.clone();
        pb.set(Box::new(move |f| {
            let mut b = b2.lock().unwrap();
            let s = *b.get_or_insert(f);
            tone(hz, s, SR as u64 * 3 / 2, 0.5)(f)
        }));
        std::thread::sleep(Duration::from_millis(1700));
        pb.set(Box::new(|_| 0.0));
        println!("  SING now");
        let x = cap.record(3.0);
        let core = &x[SR as usize / 2..(SR as usize * 5 / 2).min(x.len())];
        let tr = mcleod_track(core);
        let mut hz_v: Vec<f32> = tr.iter().flatten().copied().collect();
        let med = pct(&mut hz_v, 0.5);
        let voice_db = rms_db(core);
        println!(
            "    voice {:.1} dBFS, sung {}, leak is {:.1} dB below your voice",
            voice_db,
            if med.is_finite() { note_name(med) } else { "unvoiced?".into() },
            voice_db - leak[i]
        );
    }
    print_stats("input ", &cap.stats);
    print_stats("output", &pb.stats);
}

fn cmd_sing() {
    let dir = recordings_dir();
    println!("Guided recordings for the real-voice pitch check (S2 on real audio) and the AGC check.");
    announce();
    println!("Files are saved to {} — local only, never committed.", dir.display());
    let mut cap = start_capture();
    let takes: [(&str, &str, f32); 5] = [
        ("silence", "Stay silent (room and fan noise).", 4.0),
        ("sustain", "Sing one comfortable note on 'ah' and hold it steady.", 6.0),
        ("messa", "One note: start very soft, swell to loud, back to very soft.", 8.0),
        ("siren", "Siren on 'oo' from your lowest comfortable note to your highest and back.", 8.0),
        ("phrase", "Sing a short phrase of any song you like.", 10.0),
    ];
    for (name, instr, secs) in takes {
        prompt(&format!("\n[{name}] {instr} ({secs:.0} s)"));
        countdown();
        let x = cap.record(secs);
        save_wav(&dir.join(format!("{name}.wav")), &x);
    }
    print_stats("input", &cap.stats);
    println!("\nNext: cargo run --release -- analyze {}/*.wav", dir.display());
}

fn cmd_analyze(paths: &[String]) {
    for p in paths {
        let x = load_wav(p);
        let mc = mcleod_track(&x);
        let yi = yin_track(&x);
        let py = pyin_track(&x, mc.len());
        let mut db = frame_db(&x, 480);
        let floor = pct(&mut db.clone(), 0.05);
        let voiced_db: Vec<f32> = py.iter().zip(db.iter()).filter(|(p, _)| p.is_some()).map(|(_, d)| *d).collect();
        let mut vd = voiced_db.clone();
        println!("\n{p}  ({:.1} s)", x.len() as f32 / SR as f32);
        println!("  level: floor (p5) {floor:.1} dBFS, peak frame {:.1} dBFS", pct(&mut db, 1.0));
        if !vd.is_empty() {
            println!(
                "  voiced loudness range (p5–p95): {:.1} dB  ← for the 'messa' take, under ~15 dB suggests automatic gain control",
                pct(&mut vd.clone(), 0.95) - pct(&mut vd, 0.05)
            );
        }
        if let Ok(dir) = std::env::var("S1_DUMP") {
            let name = std::path::Path::new(p).file_stem().unwrap().to_string_lossy().to_string();
            let mut out = String::from("t_s,mcleod_hz,yin_hz,pyin_hz,db\n");
            let f = |v: &Option<f32>| v.map(|x| format!("{x:.2}")).unwrap_or_default();
            for i in 0..mc.len() {
                out += &format!("{:.3},{},{},{},{:.1}\n", (i * 480 + 1024) as f32 / SR as f32, f(&mc[i]), f(&yi[i]), f(&py[i]), db.get(i).copied().unwrap_or(f32::NAN));
            }
            std::fs::write(format!("{dir}/{name}.csv"), out).unwrap();
        }
        let ref_voiced = py.iter().filter(|p| p.is_some()).count();
        println!("  pYIN reference: {} voiced frames of {}", ref_voiced, py.len());
        for (name, tr) in [("McLeod 2048 (live)", &mc), ("YIN 2048", &yi)] {
            let (mut agree, mut gross, mut octave, mut miss, mut extra) = (0, 0, 0, 0, 0);
            let mut cents = Vec::new();
            for (a, r) in tr.iter().zip(py.iter()) {
                match (a, r) {
                    (Some(a), Some(r)) => {
                        let c = 1200.0 * (a / r).log2();
                        cents.push(c.abs());
                        if c.abs() <= 50.0 {
                            agree += 1
                        } else {
                            gross += 1;
                            if (c.abs() - 1200.0).abs() < 100.0 {
                                octave += 1
                            }
                        }
                    }
                    (None, Some(_)) => miss += 1,
                    (Some(_), None) => extra += 1,
                    _ => {}
                }
            }
            let jumps = tr.windows(2).filter(|w| matches!(w, [Some(a), Some(b)] if (1200.0 * (b / a).log2()).abs() > 300.0)).count();
            println!(
                "  {name:<20} agree ≤50c {:>5.1}%  median |Δ| {:>5.1}c  gross {:>4}  octave {:>4}  missed {:>4}  extra-voiced {:>4}  jumps>3st {:>3}",
                100.0 * agree as f32 / ref_voiced.max(1) as f32,
                pct(&mut cents, 0.5),
                gross,
                octave,
                miss,
                extra,
                jumps
            );
        }
    }
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take = |flag: &str| {
        let i = args.iter().position(|a| a == flag)?;
        let v = args.get(i + 1).cloned();
        args.drain(i..(i + 2).min(args.len()));
        v
    };
    let (inp, out) = (take("--in"), take("--out"));
    SELECT.set((inp, out)).ok();
    match args.first().map(String::as_str) {
        Some("devices") => cmd_devices(),
        Some("duplex") => cmd_duplex(args.get(1).and_then(|s| s.parse().ok()).unwrap_or(600)),
        Some("latency") => cmd_latency(),
        Some("tap") => cmd_tap(args.get(1).and_then(|s| s.parse().ok()).unwrap_or(16)),
        Some("leak") => cmd_leak(),
        Some("sing") => cmd_sing(),
        Some("analyze") => cmd_analyze(&args[1..]),
        _ => eprintln!("usage: s1-audio devices | duplex [s] | latency | tap [n] | leak | sing | analyze <wav>..."),
    }
}
