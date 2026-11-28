//! Checks the webcam feed (P1-17): frame rate, decode time, drops, and whether frame timestamps share
//! the audio clock. The mic runs alongside; each frame's timestamp is compared with the capture time
//! of the newest audio sample when the frame arrives. On one clock that "age" is small, positive and
//! steady (the camera's exposure and transfer time).
//!
//! ```text
//! cargo run --release -p vc-vision --example camera_check -- [--secs 10] [--camera <name>]
//! ```
//! Prints image statistics only; no picture is saved.

use std::time::{Duration, Instant};
use vc_audio::{Capture, CaptureConfig, list_inputs, select_input};
use vc_vision::{CameraFeed, CameraStatus, list_cameras};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let secs: u64 = arg(&args, "--secs").and_then(|s| s.parse().ok()).unwrap_or(10);
    for c in list_cameras() {
        println!("camera: {} ({})", c.name, c.path.display());
    }
    let inputs = list_inputs().expect("list mics");
    let input = select_input(&inputs, None).expect("a mic");
    let (_capture, mut mic) = Capture::start(input, CaptureConfig::default()).expect("start the mic");
    let mut samples = Vec::new();
    let feed = CameraFeed::start(arg(&args, "--camera"));
    let start = Instant::now();
    let mut ages_ms = Vec::new();
    let mut gaps_ms = Vec::new();
    let mut last_ns: Option<u128> = None;
    let mut brightness = Vec::new();
    let mut first_running = None;
    while start.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_millis(5));
        if first_running.is_none() && matches!(feed.status(), CameraStatus::Running { .. }) {
            first_running = Some(start.elapsed());
        }
        samples.clear();
        mic.read(&mut samples);
        let Some(f) = feed.latest() else { continue };
        let Some(audio_ns) = mic.timeline().ns_at(mic.samples_read()) else { continue };
        ages_ms.push((audio_ns as f64 - f.ns as f64) / 1e6);
        if let Some(l) = last_ns {
            gaps_ms.push((f.ns - l) as f64 / 1e6);
        }
        last_ns = Some(f.ns);
        let sum: u64 = f.rgb.iter().step_by(97).map(|&v| u64::from(v)).sum();
        brightness.push(sum as f64 / (f.rgb.len() / 97) as f64);
    }
    let stats = feed.stats();
    println!("status: {:?}", feed.status());
    println!("opened after {:.2} s", first_running.map_or(f64::NAN, |d| d.as_secs_f64()));
    println!(
        "frames {}  fps {:.1}  dropped {}  decode errors {}  decode {:.1} ms",
        stats.frames, stats.fps, stats.dropped, stats.decode_errors, stats.decode_ms
    );
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
    };
    let (lo, hi) = (
        ages_ms.iter().copied().fold(f64::INFINITY, f64::min),
        ages_ms.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    );
    println!("frame age vs audio clock: median {:.1} ms (min {lo:.1}, max {hi:.1})", median(&mut ages_ms));
    println!("timestamp spacing: median {:.2} ms", median(&mut gaps_ms));
    println!("mean brightness (0-255): {:.0}", median(&mut brightness));
}
