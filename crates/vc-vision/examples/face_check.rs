//! Checks face tracking on the webcam (P1-18): tracked frames per second, time per frame, how often
//! a face is found, and a few blendshape scores. Prints numbers only; no picture is saved.
//!
//! ```text
//! cargo run --release -p vc-vision --example face_check -- [--secs 10] [--models <dir>]
//! ```
//! Models default to `$XDG_DATA_HOME/vocal-coach/models` (fetch them with `vcoach models fetch`).
//! `--bench` times the whole pipeline (detector, landmarks, blendshapes) on a synthetic frame
//! instead, no camera needed.

use std::path::PathBuf;
use std::time::{Duration, Instant};
use vc_vision::face::Roi;
use vc_vision::{CameraFeed, FaceStatus, FaceTracker, VisionFeed};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let secs: u64 = arg(&args, "--secs").and_then(|s| s.parse().ok()).unwrap_or(10);
    let models = arg(&args, "--models").map(PathBuf::from).unwrap_or_else(|| {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").expect("HOME")).join(".local/share"));
        base.join("vocal-coach/models")
    });
    if args.iter().any(|a| a == "--bench") {
        bench(&models);
        return;
    }
    let vision = VisionFeed::start(CameraFeed::start(arg(&args, "--camera")), Some(models));
    let start = Instant::now();
    let (mut frames, mut faces) = (0usize, 0usize);
    let mut totals = Vec::new();
    let mut last_print = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_millis(10));
        for s in vision.samples() {
            frames += 1;
            totals.push(s.timing.total_ms());
            if let Some(f) = &s.face {
                faces += 1;
                if last_print.elapsed() > Duration::from_millis(500) {
                    last_print = Instant::now();
                    let b = |n: &str| f.blendshape(n).unwrap_or(f32::NAN);
                    println!(
                        "face  score {:.2}  roll {:+5.1}°  jawOpen {:.2}  browInnerUp {:.2}  eyeBlink {:.2}/{:.2}  smile {:.2}",
                        f.score,
                        f.roll_deg,
                        b("jawOpen"),
                        b("browInnerUp"),
                        b("eyeBlinkLeft"),
                        b("eyeBlinkRight"),
                        b("mouthSmileLeft")
                    );
                }
            }
        }
        if let FaceStatus::Unavailable(why) = vision.face_status() {
            println!("face tracking unavailable: {why}");
            break;
        }
    }
    totals.sort_by(f32::total_cmp);
    let pct =
        |p: f32| totals.get(((totals.len().max(1) - 1) as f32 * p) as usize).copied().unwrap_or(f32::NAN);
    let cam = vision.camera_stats();
    println!("camera: {:?}, {:.1} fps", vision.camera_status(), cam.fps);
    println!(
        "tracked {frames} frames ({:.1} fps), face in {:.0}%, time per frame median {:.1} ms, p95 {:.1} ms",
        frames as f64 / secs as f64,
        100.0 * faces as f64 / frames.max(1) as f64,
        pct(0.5),
        pct(0.95)
    );
}

fn bench(models: &std::path::Path) {
    let mut t = FaceTracker::load(models).expect("load the face models");
    let (w, h) = (640usize, 480usize);
    let rgb: Vec<u8> = (0..w * h * 3).map(|i| (i * 31 % 251) as u8).collect();
    let roi = Roi { cx: 320.0, cy: 240.0, size: 300.0, angle: 0.1 };
    let mut ms = Vec::new();
    for i in 0..120 {
        let start = Instant::now();
        let _ = t.track(&rgb, w, h).expect("detector");
        let face = t.measure(&rgb, w, h, &roi).expect("landmarks and blendshapes");
        assert_eq!(face.landmarks.len(), 478);
        assert!(face.blendshapes.iter().all(|b| b.is_finite()));
        if i >= 20 {
            ms.push(start.elapsed().as_secs_f32() * 1000.0);
        }
    }
    ms.sort_by(f32::total_cmp);
    let med = ms[ms.len() / 2];
    println!(
        "full pipeline (detector + landmarks + blendshapes): median {med:.1} ms, p95 {:.1} ms -> {:.0} fps capacity",
        ms[ms.len() * 95 / 100],
        1000.0 / med
    );
}
