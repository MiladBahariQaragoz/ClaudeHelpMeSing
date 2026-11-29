//! Neutral face check (P1-20 acceptance): records three seconds of a relaxed face, then checks
//! that the face measures stay near zero relative to it and that framing advice appears when the
//! face moves off to one side. Each step waits for Enter, and the result is printed at the end as
//! PASS/FAIL lines. Terminal only, silent, nothing is saved.
//!
//! ```text
//! cargo run --release -p vc-vision --example neutral_check
//! ```
//! Passes when, holding the same relaxed face after the recording, the changes stay near zero
//! (`vc_vision::HoldCheck`: 90% of frames, smoothed as the app's meters are, within ±0.02 for the
//! mouth, ±0.05 for the brows and ±3° for the head), and "Move to the middle" appears while the
//! face is off to one side. The app's camera check runs the same first two steps.

use std::io::BufRead;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use vc_vision::{
    Calibrator, CameraFeed, FramingIssue, HOLD_LIMITS, HOLD_S, HoldCheck, VisionFeed, check_framing,
};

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
    let mut hold = HoldCheck::new(neutral);
    let start = Instant::now();
    let mut next = Duration::from_secs(1);
    let result = 'hold: loop {
        for s in vision.samples() {
            if let Some(r) = hold.push(&s) {
                break 'hold r;
            }
        }
        if start.elapsed() >= next {
            next += Duration::from_secs(1);
            match hold.latest {
                Some(v) => {
                    println!("  mouth {:+.3}  brows {:+.3}  head {:+.1}°", v.mouth, v.brows, v.head_deg)
                }
                None => println!("  no face"),
            }
        }
        if start.elapsed() > Duration::from_secs_f64(HOLD_S + 5.0) {
            println!("No camera frames.");
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    };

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
    let [mouth_ok, brows_ok, head_ok] = result.passes();
    match result.within {
        Some(w) => {
            let l = HOLD_LIMITS;
            println!(
                "  {}  mouth  90% of frames within ±{:.3} (limit ±{})",
                verdict(mouth_ok),
                w.mouth,
                l.mouth
            );
            println!(
                "  {}  brows  90% of frames within ±{:.3} (limit ±{})",
                verdict(brows_ok),
                w.brows,
                l.brows
            );
            println!(
                "  {}  head   90% of frames within ±{:.1}° (limit ±{}°)",
                verdict(head_ok),
                w.head_deg,
                l.head_deg
            );
        }
        None => println!("  FAIL  no face frames while holding still"),
    }
    if result.face_lost > 0.1 {
        println!("  note   face lost in {:.0}% of frames while holding still", result.face_lost * 100.0);
    }
    let off_center = advice_seen.contains(&FramingIssue::OffCenter.advice());
    println!(
        "  {}  \"{}\" off to one side (other advice: {})",
        verdict(off_center),
        FramingIssue::OffCenter.advice(),
        if advice_seen.is_empty() { "none".to_string() } else { advice_seen.join(" ") }
    );
}
