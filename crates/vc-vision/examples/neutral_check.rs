//! Neutral face check (P1-20 acceptance): records three seconds of a relaxed face, then checks
//! that the face measures stay near zero relative to it and that framing advice appears when the
//! face moves off to one side. Each step waits for Enter, and the result is printed at the end as
//! PASS/FAIL lines. Terminal only, silent, nothing is saved.
//!
//! ```text
//! cargo run --release -p vc-vision --example neutral_check
//! ```
//! Passes when, holding the same relaxed face after the recording, the changes stay near zero
//! (90% of frames, smoothed as the app's meters are: mouth within ±0.02, brows within ±0.05, head
//! within ±3°), and framing advice appears while the face is off to one side.

use std::io::BufRead;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use vc_vision::metrics::SMOOTH_FRAMES_SLOW;
use vc_vision::{Calibrator, CameraFeed, FaceMetrics, VisionFeed, check_framing};

/// How long the relaxed face is held after the recording.
const HOLD_S: u64 = 10;
/// How long the face is kept off to one side.
const OFF_CENTER_S: u64 = 8;

fn wait_for_enter(vision: &VisionFeed, prompt: &str) {
    println!("\n{prompt}\nPress Enter when ready.");
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    // Drop the face results that piled up while waiting.
    let _ = vision.samples();
}

fn countdown(vision: &VisionFeed, seconds: u64) {
    for left in (1..=seconds).rev() {
        println!("  {left}…");
        let until = Instant::now() + Duration::from_secs(1);
        while Instant::now() < until {
            let _ = vision.samples();
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The value that 90% of the samples stay within, ignoring the sign.
fn p90_abs(values: &[f32]) -> Option<f32> {
    let mut v: Vec<f32> = values.iter().map(|x| x.abs()).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    Some(v[(v.len() * 9 / 10).min(v.len() - 1)])
}

fn verdict(ok: bool) -> &'static str {
    if ok { "PASS" } else { "FAIL" }
}

fn main() {
    let models = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").expect("HOME")).join(".local/share"))
        .join("vocal-coach/models");
    let vision = VisionFeed::start(CameraFeed::start(None), Some(models));

    wait_for_enter(
        &vision,
        "Step 1 of 3: sit about an arm's length from the camera, in good light.\n\
         Relax your face, mouth closed, eyes on the camera. Recording starts 3 s after Enter.",
    );
    countdown(&vision, 3);
    println!("Recording the neutral face (3 s). Stay relaxed…");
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
    println!("Recorded.");

    println!(
        "\nStep 2 of 3: keep the same relaxed face for {HOLD_S} s. The changes from neutral \
         should stay near zero:"
    );
    let (mut mouth, mut brows, mut head) = (Vec::new(), Vec::new(), Vec::new());
    let mut no_face = 0usize;
    // The newest frames, smoothed the way the app's meters are (brows over about half a second).
    let mut recent: std::collections::VecDeque<FaceMetrics> = std::collections::VecDeque::new();
    let start = Instant::now();
    let mut next = Duration::from_secs(1);
    let mut last: Option<FaceMetrics> = None;
    while start.elapsed() < Duration::from_secs(HOLD_S) {
        for s in vision.samples() {
            match s.face {
                Some(f) => {
                    recent.push_back(FaceMetrics::from_face(&f));
                    while recent.len() > SMOOTH_FRAMES_SLOW {
                        recent.pop_front();
                    }
                    let Some(m) = FaceMetrics::smoothed(recent.make_contiguous()) else { continue };
                    let d = m.minus(&neutral);
                    mouth.push(d.mouth_open);
                    brows.push(d.brow_raise);
                    head.push(d.head_yaw_deg.abs().max(d.head_pitch_deg.abs()).max(d.head_roll_deg.abs()));
                    last = Some(d);
                }
                None => no_face += 1,
            }
        }
        if start.elapsed() >= next {
            next += Duration::from_secs(1);
            match last {
                Some(d) => println!(
                    "  mouth {:+.3}  brows {:+.3}  yaw {:+.1}°  pitch {:+.1}°  roll {:+.1}°",
                    d.mouth_open, d.brow_raise, d.head_yaw_deg, d.head_pitch_deg, d.head_roll_deg
                ),
                None => println!("  no face"),
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    wait_for_enter(
        &vision,
        &format!(
            "Step 3 of 3: lean or slide sideways so your face is near the edge of the picture, \
             and stay there for {OFF_CENTER_S} s. Framing advice should appear."
        ),
    );
    let mut advice_seen: Vec<&'static str> = Vec::new();
    let start = Instant::now();
    let mut next = Duration::from_secs(1);
    let mut face = None;
    while start.elapsed() < Duration::from_secs(OFF_CENTER_S) {
        for s in vision.samples() {
            face = s.face;
        }
        if start.elapsed() >= next {
            next += Duration::from_secs(1);
            let framing = vision.frame().map(|fr| check_framing(&fr, face.as_ref())).unwrap_or_default();
            let advice: Vec<&'static str> = framing.iter().map(|i| i.advice()).collect();
            println!("  {}", if advice.is_empty() { "(no advice)".to_string() } else { advice.join(" ") });
            for a in advice {
                if !advice_seen.contains(&a) {
                    advice_seen.push(a);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    println!("\nResult");
    let line = |name: &str, p: Option<f32>, limit: f32, unit: &str| match p {
        Some(p) => println!(
            "  {}  {name:<6} 90% of frames within ±{p:.3}{unit} (limit ±{limit}{unit})",
            verdict(p <= limit)
        ),
        None => println!("  FAIL  {name:<6} no face frames"),
    };
    line("mouth", p90_abs(&mouth), 0.02, "");
    line("brows", p90_abs(&brows), 0.05, "");
    line("head", p90_abs(&head), 3.0, "°");
    let total = mouth.len() + no_face;
    if total > 0 && no_face * 10 > total {
        println!("  note   face lost in {no_face} of {total} frames while holding still");
    }
    println!(
        "  {}  framing advice off to one side: {}",
        verdict(!advice_seen.is_empty()),
        if advice_seen.is_empty() { "none".to_string() } else { advice_seen.join(" ") }
    );
}
