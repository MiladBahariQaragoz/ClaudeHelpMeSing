//! Guided face check (P1-19 acceptance, as in spike S3): hold a series of faces in front of the
//! webcam; the metrics are compared at the end. Terminal only, silent, nothing is saved.
//!
//! ```text
//! cargo run --release -p vc-vision --example face_guided
//! ```
//! Passes when mouth opening rises closed → small → medium → wide, and raised brows and a squint
//! each move their metric by at least 30% from the relaxed face.

use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use vc_vision::{CameraFeed, FaceMetrics, VisionFeed};

const PHASES: [(&str, &str); 9] = [
    ("relaxed", "Relaxed face, mouth closed, looking at the camera."),
    ("small-ah", "A small, almost closed 'ah'."),
    ("medium-ah", "A normal 'ah'."),
    ("wide-ah", "A wide-open 'ah', jaw dropped as far as is comfortable."),
    ("brows-up", "Mouth closed, eyebrows raised high."),
    ("squint", "Mouth closed, squint your eyes."),
    ("smile", "A big smile, lips closed."),
    ("chin-up", "Relaxed face, lift your chin as if reaching for a high note."),
    ("relaxed-2", "Relaxed face again."),
];

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(f32::NAN)
}

fn main() {
    let models = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").expect("HOME")).join(".local/share"))
        .join("vocal-coach/models");
    let vision = VisionFeed::start(CameraFeed::start(None), Some(models));
    println!("Guided face check: hold each face for 4 seconds (the first second is not counted).");
    let mut rows: Vec<(&str, FaceMetrics, usize, usize)> = Vec::new();
    for (name, instruction) in PHASES {
        print!("\n{instruction}  Starting in 2 s… ");
        std::io::stdout().flush().ok();
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            let _ = vision.samples();
            std::thread::sleep(Duration::from_millis(20));
        }
        println!("HOLD");
        let start = Instant::now();
        let (mut seen, mut frames) = (Vec::new(), 0usize);
        while start.elapsed() < Duration::from_secs(4) {
            for s in vision.samples() {
                if start.elapsed() < Duration::from_secs(1) {
                    continue;
                }
                frames += 1;
                if let Some(f) = &s.face {
                    seen.push(FaceMetrics::from_face(f));
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut m = FaceMetrics::default();
        let pick = |g: fn(&FaceMetrics) -> f32| median(seen.iter().map(g).collect());
        m.mouth_open = pick(|m| m.mouth_open);
        m.lip_width = pick(|m| m.lip_width);
        m.jaw_drop = pick(|m| m.jaw_drop);
        m.eye_open = pick(|m| m.eye_open);
        m.squint = pick(|m| m.squint);
        m.brow_raise = pick(|m| m.brow_raise);
        m.brow_down = pick(|m| m.brow_down);
        m.lip_corner_pull = pick(|m| m.lip_corner_pull);
        m.head_yaw_deg = pick(|m| m.head_yaw_deg);
        m.head_pitch_deg = pick(|m| m.head_pitch_deg);
        m.head_roll_deg = pick(|m| m.head_roll_deg);
        println!(
            "  {name:<10} mouth {:.3}  width {:.3}  jaw {:.3}  eye {:.3}  squint {:.2}  brow↑ {:.2}  brow↓ {:.2}  smile {:.2}  yaw {:+.0}°  pitch {:+.0}°  roll {:+.0}°  [face in {}/{} frames]",
            m.mouth_open,
            m.lip_width,
            m.jaw_drop,
            m.eye_open,
            m.squint,
            m.brow_raise,
            m.brow_down,
            m.lip_corner_pull,
            m.head_yaw_deg,
            m.head_pitch_deg,
            m.head_roll_deg,
            seen.len(),
            frames
        );
        rows.push((name, m, seen.len(), frames));
    }

    let get = |n: &str| rows.iter().find(|r| r.0 == n).expect("phase").1;
    let relaxed = get("relaxed");
    let change = |a: f32, b: f32| if a.abs() > 1e-6 { (b / a - 1.0) * 100.0 } else { f32::INFINITY };
    let mouth = ["relaxed", "small-ah", "medium-ah", "wide-ah"].map(|n| get(n).mouth_open);
    let monotonic = mouth.windows(2).all(|w| w[1] > w[0]);
    let brows = change(relaxed.brow_raise.max(0.01), get("brows-up").brow_raise);
    let eye = change(relaxed.eye_open, get("squint").eye_open);
    // The squint meter uses the blendshape; the landmark eye opening is shown for reference (it fell
    // only 23% on a clear squint in the user's run, 2026-11-29, while the blendshape rose 157%).
    let squint = change(relaxed.squint.max(0.01), get("squint").squint);
    println!("\nSummary");
    println!(
        "  mouth opening relaxed → small → medium → wide: {:.3} → {:.3} → {:.3} → {:.3}  {}",
        mouth[0],
        mouth[1],
        mouth[2],
        mouth[3],
        if monotonic { "PASS" } else { "FAIL" }
    );
    println!(
        "  brow raise relaxed {:.2} → brows-up {:.2} ({brows:+.0}%)  {}",
        relaxed.brow_raise,
        get("brows-up").brow_raise,
        if brows >= 30.0 { "PASS" } else { "FAIL" }
    );
    println!(
        "  squint blendshape relaxed {:.2} → squint {:.2} ({squint:+.0}%)  {}   (eye opening {:.3} → {:.3}, {eye:+.0}%)",
        relaxed.squint,
        get("squint").squint,
        if squint >= 30.0 { "PASS" } else { "FAIL" },
        relaxed.eye_open,
        get("squint").eye_open,
    );
    println!(
        "  smile (lip-corner pull) {:.2} → {:.2};  chin lift: head pitch {:+.0}° → {:+.0}°",
        relaxed.lip_corner_pull,
        get("smile").lip_corner_pull,
        relaxed.head_pitch_deg,
        get("chin-up").head_pitch_deg
    );
    println!(
        "  relaxed again: mouth {:.3} (first {:.3}), brow raise {:.2} (first {:.2})",
        get("relaxed-2").mouth_open,
        relaxed.mouth_open,
        get("relaxed-2").brow_raise,
        relaxed.brow_raise
    );
}
