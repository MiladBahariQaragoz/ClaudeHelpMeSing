//! Neutral face check (P1-20 acceptance): records three seconds of a relaxed face, then prints the
//! face measures relative to it, plus framing advice, once a second. Terminal only, silent,
//! nothing is saved.
//!
//! ```text
//! cargo run --release -p vc-vision --example neutral_check
//! ```
//! Passes when, holding the same relaxed face after the recording, the changes stay near zero
//! (mouth within ±0.02, brows within ±0.05, head within ±3°), and framing advice appears when the
//! room is dark or the face is off to one side.

use std::path::PathBuf;
use std::time::{Duration, Instant};
use vc_vision::{Calibrator, CameraFeed, FaceMetrics, VisionFeed, check_framing};

fn main() {
    let models = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").expect("HOME")).join(".local/share"))
        .join("vocal-coach/models");
    let vision = VisionFeed::start(CameraFeed::start(None), Some(models));
    println!("Relax your face, mouth closed, eyes on the camera. Recording starts in 3 s.");
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        let _ = vision.samples();
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("Recording the neutral face (3 s)…");
    let mut calibrator = Calibrator::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let neutral = loop {
        if Instant::now() > deadline {
            println!(
                "No camera frames (status: {:?}, face: {:?}).",
                vision.camera_status(),
                vision.face_status()
            );
            return;
        }
        let mut done = None;
        for s in vision.samples() {
            if let Some(r) = calibrator.push(&s) {
                done = Some(r);
                break;
            }
        }
        if let Some(r) = done {
            break r;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let neutral = match neutral {
        Ok(n) => n,
        Err(e) => {
            println!("Not recorded: {e}");
            if let Some(f) = vision.frame() {
                for issue in check_framing(&f, None) {
                    println!("  framing: {}", issue.advice());
                }
            }
            return;
        }
    };
    println!("Neutral face:");
    for (name, v) in neutral.named() {
        println!("  {name:<16} {v:+.3}");
    }
    println!("\nHold the same relaxed face; changes from it for 6 s:");
    let start = Instant::now();
    let mut last: Option<(vc_vision::Face, u128)> = None;
    let mut next = Duration::from_secs(1);
    while start.elapsed() < Duration::from_secs(6) {
        for s in vision.samples() {
            if let Some(f) = s.face {
                last = Some((f, s.ns));
            }
        }
        if start.elapsed() >= next {
            next += Duration::from_secs(1);
            let frame = vision.frame();
            let face = last.as_ref().map(|(f, _)| f);
            let framing = frame.map(|fr| check_framing(&fr, face)).unwrap_or_default();
            let advice: Vec<&str> = framing.iter().map(|i| i.advice()).collect();
            match face {
                Some(f) => {
                    let d = FaceMetrics::from_face(f).minus(&neutral);
                    println!(
                        "  mouth {:+.3}  brows {:+.3}  squint {:+.3}  yaw {:+.1}°  pitch {:+.1}°  roll {:+.1}°  {}",
                        d.mouth_open,
                        d.brow_raise,
                        d.squint,
                        d.head_yaw_deg,
                        d.head_pitch_deg,
                        d.head_roll_deg,
                        advice.join(" ")
                    );
                }
                None => println!("  no face  {}", advice.join(" ")),
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
