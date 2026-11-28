//! Spike S3: can the laptop webcam + MediaPipe face models (ONNX via `ort`) run in real time, and does
//! the mouth-opening metric follow a wide-open "ah"?
//!
//!   cargo run --release -- inspect          print model inputs/outputs and CPU timing (no camera)
//!   cargo run --release -- guided           camera: closed → small "ah" → wide "ah" → brows up → relaxed
//!   cargo run --release -- live [seconds]   camera: print metrics continuously
//!
//! Models: run ./fetch-models.sh first. Nothing from the camera is saved.

use std::io::Read;
use std::process::{Child, ChildStdout, Command, Stdio};
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Tensor;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn models_dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap()).join(".local/share"));
    base.join("vocal-coach/models")
}

fn session(env: &ort::environment::Environment, file: &str) -> Session {
    Session::builder(env)
        .unwrap()
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .unwrap()
        .with_intra_threads(2)
        .unwrap()
        .commit_from_file(models_dir().join(file))
        .unwrap_or_else(|e| panic!("loading {file}: {e} (run ./fetch-models.sh)"))
}

// ---------------------------------------------------------------- BlazeFace

#[derive(Clone, Copy, Debug)]
struct Detection {
    score: f32,
    cx: f32,
    cy: f32,
    w: f32,
    h: f32,
    kp: [(f32, f32); 6], // image pixels
}

/// SSD anchors for BlazeFace short-range: strides [8,16,16,16] on a 128×128 input, fixed size.
fn anchors() -> Vec<(f32, f32)> {
    let mut a = Vec::with_capacity(896);
    for (fm, per_cell) in [(16usize, 2usize), (8, 6)] {
        for y in 0..fm {
            for x in 0..fm {
                for _ in 0..per_cell {
                    a.push(((x as f32 + 0.5) / fm as f32, (y as f32 + 0.5) / fm as f32));
                }
            }
        }
    }
    a
}

struct Detector {
    sess: Session,
    anchors: Vec<(f32, f32)>,
    input: Vec<f32>,
}

impl Detector {
    fn detect(&mut self, rgb: &[u8], w: usize, h: usize) -> Option<Detection> {
        // Letterbox the frame into 128×128, values in [-1, 1].
        let scale = 128.0 / w.max(h) as f32;
        let (nw, nh) = (w as f32 * scale, h as f32 * scale);
        let (px, py) = ((128.0 - nw) / 2.0, (128.0 - nh) / 2.0);
        for v in 0..128 {
            for u in 0..128 {
                let sx = (u as f32 + 0.5 - px) / scale;
                let sy = (v as f32 + 0.5 - py) / scale;
                let o = (v * 128 + u) * 3;
                if sx < 0.0 || sy < 0.0 || sx >= w as f32 || sy >= h as f32 {
                    self.input[o..o + 3].fill(0.0);
                } else {
                    let p = (sy as usize * w + sx as usize) * 3;
                    for c in 0..3 {
                        self.input[o + c] = rgb[p + c] as f32 / 127.5 - 1.0;
                    }
                }
            }
        }
        let t = Tensor::from_array(([1usize, 128, 128, 3], self.input.clone())).unwrap();
        let out = self.sess.run(ort::inputs![t]).unwrap();
        let (_, reg) = out["regressors"].try_extract_tensor::<f32>().unwrap();
        let (_, cls) = out["classificators"].try_extract_tensor::<f32>().unwrap();
        let (best, logit) = cls.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap())?;
        let score = 1.0 / (1.0 + (-logit.clamp(-100.0, 100.0)).exp());
        if score < 0.5 {
            return None;
        }
        let r = &reg[best * 16..best * 16 + 16];
        let (ax, ay) = self.anchors[best];
        // Normalized letterbox coords → image pixels.
        let to_img = |nx: f32, ny: f32| ((nx * 128.0 - px) / scale, (ny * 128.0 - py) / scale);
        let (cx, cy) = to_img(r[0] / 128.0 + ax, r[1] / 128.0 + ay);
        let mut kp = [(0.0, 0.0); 6];
        for (k, p) in kp.iter_mut().enumerate() {
            *p = to_img(r[4 + 2 * k] / 128.0 + ax, r[5 + 2 * k] / 128.0 + ay);
        }
        Some(Detection { score, cx, cy, w: r[2] / scale, h: r[3] / scale, kp })
    }
}

// ---------------------------------------------------------------- Face mesh

struct Mesh {
    sess: Session,
    input: Vec<f32>,
    lm_name: String,
    presence_name: Option<String>,
}

/// 478 landmarks in 256×256 crop pixels (crop is rotation-normalized, so ratios need no back-projection).
struct Landmarks {
    pts: Vec<(f32, f32, f32)>,
    presence: f32,
    roll_deg: f32,
}

impl Mesh {
    fn run(&mut self, rgb: &[u8], w: usize, h: usize, d: &Detection) -> Landmarks {
        // ROI: square, 1.5× the longer box side, rotated so the eyes are level.
        let (e0, e1) = (d.kp[0], d.kp[1]);
        let rot = (e1.1 - e0.1).atan2(e1.0 - e0.0);
        let size = d.w.max(d.h) * 1.5;
        let (c, s) = (rot.cos(), rot.sin());
        for v in 0..256 {
            for u in 0..256 {
                let dx = ((u as f32 + 0.5) / 256.0 - 0.5) * size;
                let dy = ((v as f32 + 0.5) / 256.0 - 0.5) * size;
                let x = d.cx + dx * c - dy * s;
                let y = d.cy + dx * s + dy * c;
                let o = (v * 256 + u) * 3;
                let px = bilinear(rgb, w, h, x, y);
                for k in 0..3 {
                    self.input[o + k] = px[k] / 255.0;
                }
            }
        }
        let t = Tensor::from_array(([1usize, 256, 256, 3], self.input.clone())).unwrap();
        let out = self.sess.run(ort::inputs![t]).unwrap();
        let (_, lm) = out[self.lm_name.as_str()].try_extract_tensor::<f32>().unwrap();
        let presence = self
            .presence_name
            .as_ref()
            .map(|n| {
                let (_, p) = out[n.as_str()].try_extract_tensor::<f32>().unwrap();
                1.0 / (1.0 + (-p[0]).exp())
            })
            .unwrap_or(1.0);
        let pts = lm.chunks(3).take(478).map(|p| (p[0], p[1], p[2])).collect();
        Landmarks { pts, presence, roll_deg: rot.to_degrees() }
    }
}

fn bilinear(rgb: &[u8], w: usize, h: usize, x: f32, y: f32) -> [f32; 3] {
    if x < 0.0 || y < 0.0 || x >= (w - 1) as f32 || y >= (h - 1) as f32 {
        return [0.0; 3];
    }
    let (x0, y0) = (x as usize, y as usize);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let mut out = [0.0; 3];
    for (k, o) in out.iter_mut().enumerate() {
        let p = |xx: usize, yy: usize| rgb[(yy * w + xx) * 3 + k] as f32;
        *o = p(x0, y0) * (1.0 - fx) * (1.0 - fy) + p(x0 + 1, y0) * fx * (1.0 - fy) + p(x0, y0 + 1) * (1.0 - fx) * fy + p(x0 + 1, y0 + 1) * fx * fy;
    }
    out
}

// ---------------------------------------------------------------- metrics

/// Face metrics normalized by the outer-eye-corner distance (rigid, unaffected by jaw or brows).
#[derive(Clone, Copy, Debug, Default)]
struct FaceMetrics {
    mouth_open: f32,
    mouth_width: f32,
    jaw_drop: f32,
    brow_raise: f32,
    eye_open: f32,
}

fn metrics(l: &Landmarks) -> FaceMetrics {
    let p = |i: usize| l.pts[i];
    let d = |a: usize, b: usize| {
        let (pa, pb) = (p(a), p(b));
        ((pa.0 - pb.0).powi(2) + (pa.1 - pb.1).powi(2)).sqrt()
    };
    let iod = d(33, 263).max(1e-3);
    FaceMetrics {
        mouth_open: d(13, 14) / iod,
        mouth_width: d(61, 291) / iod,
        jaw_drop: d(1, 152) / iod,
        brow_raise: (d(105, 159) + d(334, 386)) / 2.0 / iod,
        eye_open: (d(159, 145) + d(386, 374)) / 2.0 / iod,
    }
}

// ---------------------------------------------------------------- pipeline

struct Pipeline {
    det: Detector,
    mesh: Mesh,
}

#[derive(Default)]
struct Timing {
    capture: Vec<f32>,
    detect: Vec<f32>,
    mesh: Vec<f32>,
    total: Vec<f32>,
}

fn build(env: &ort::environment::Environment, verbose: bool) -> Pipeline {
    let det_sess = session(env, "face_detector.onnx");
    let mesh_sess = session(env, "face_landmarks.onnx");
    if verbose {
        for (n, s) in [("face_detector", &det_sess), ("face_landmarks", &mesh_sess)] {
            println!("{n}:");
            for i in s.inputs() {
                println!("  in  {} : {}", i.name(), i.dtype());
            }
            for o in s.outputs() {
                println!("  out {} : {}", o.name(), o.dtype());
            }
        }
    }
    // The landmark output is the large one; a single-value output is the face-presence logit.
    let outs: Vec<(String, String)> = mesh_sess.outputs().iter().map(|o| (o.name().to_string(), o.dtype().to_string())).collect();
    let lm_name = outs.iter().find(|(_, t)| t.contains("1434")).map(|(n, _)| n.clone()).unwrap_or_else(|| outs[0].0.clone());
    let presence_name = outs.iter().find(|(n, _)| *n != lm_name).map(|(n, _)| n.clone());
    Pipeline {
        det: Detector { sess: det_sess, anchors: anchors(), input: vec![0.0; 128 * 128 * 3] },
        mesh: Mesh { sess: mesh_sess, input: vec![0.0; 256 * 256 * 3], lm_name, presence_name },
    }
}

fn env() -> ort::environment::Environment {
    ort::init().with_name("vocal-coach-s3").with_telemetry(false).build().expect("ort env")
}

fn pct(v: &mut Vec<f32>, p: f32) -> f32 {
    if v.is_empty() {
        return f32::NAN;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f32 * p).round() as usize]
}

fn cmd_inspect() {
    let env = env();
    let mut p = build(&env, true);
    // Synthetic 640×480 frame: timing only (no face, so the mesh runs on a fixed fake box).
    let (w, h) = (640, 480);
    let rgb: Vec<u8> = (0..w * h * 3).map(|i| (i * 31 % 251) as u8).collect();
    let fake = Detection { score: 1.0, cx: 320.0, cy: 240.0, w: 200.0, h: 200.0, kp: [(280.0, 220.0), (360.0, 220.0), (320.0, 250.0), (320.0, 290.0), (230.0, 230.0), (410.0, 230.0)] };
    let (mut td, mut tm) = (Vec::new(), Vec::new());
    for _ in 0..60 {
        let t = Instant::now();
        let _ = p.det.detect(&rgb, w, h);
        td.push(t.elapsed().as_secs_f32() * 1000.0);
        let t = Instant::now();
        let _ = p.mesh.run(&rgb, w, h, &fake);
        tm.push(t.elapsed().as_secs_f32() * 1000.0);
    }
    println!(
        "CPU timing over 60 runs (incl. preprocessing): detector median {:.1} ms, mesh median {:.1} ms → about {:.0} fps for both",
        pct(&mut td.clone(), 0.5),
        pct(&mut tm.clone(), 0.5),
        1000.0 / (pct(&mut td, 0.5) + pct(&mut tm, 0.5))
    );
}

/// Webcam frames via an ffmpeg pipe (the spike avoids nokhwa, whose V4L bindings need clang to build).
struct Camera {
    child: Child,
    out: ChildStdout,
    w: usize,
    h: usize,
    buf: Vec<u8>,
}

impl Camera {
    fn frame(&mut self) -> &[u8] {
        self.out.read_exact(&mut self.buf).expect("camera frame");
        &self.buf
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn open_camera() -> Camera {
    let (w, h) = (640, 480);
    let mut child = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-f", "v4l2", "-input_format", "mjpeg", "-video_size", "640x480", "-framerate", "30", "-i", "/dev/video0"])
        .args(["-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
        .stdout(Stdio::piped())
        .stdin(Stdio::null())
        .spawn()
        .expect("start ffmpeg");
    let out = child.stdout.take().unwrap();
    println!("Camera: /dev/video0 at {w}x{h} MJPEG 30 fps (via ffmpeg)");
    Camera { child, out, w, h, buf: vec![0; w * h * 3] }
}

/// Runs the pipeline for `secs`, calling `on` with metrics per frame. Returns timing stats.
fn run_for(p: &mut Pipeline, cam: &mut Camera, secs: f32, mut on: impl FnMut(Option<(FaceMetrics, &Landmarks, &Detection)>)) -> (Timing, usize, usize) {
    let mut tm = Timing::default();
    let (mut frames, mut faces) = (0, 0);
    let end = Instant::now() + Duration::from_secs_f32(secs);
    while Instant::now() < end {
        let t0 = Instant::now();
        let (w, h) = (cam.w, cam.h);
        let rgb = cam.frame().to_vec();
        let rgb = rgb.as_slice();
        let t1 = Instant::now();
        let det = p.det.detect(rgb, w, h);
        let t2 = Instant::now();
        frames += 1;
        match det {
            Some(d) => {
                let lm = p.mesh.run(rgb, w, h, &d);
                let t3 = Instant::now();
                tm.mesh.push((t3 - t2).as_secs_f32() * 1000.0);
                if lm.presence > 0.5 {
                    faces += 1;
                    on(Some((metrics(&lm), &lm, &d)));
                } else {
                    on(None);
                }
            }
            None => on(None),
        }
        tm.capture.push((t1 - t0).as_secs_f32() * 1000.0);
        tm.detect.push((t2 - t1).as_secs_f32() * 1000.0);
        tm.total.push(t0.elapsed().as_secs_f32() * 1000.0);
    }
    (tm, frames, faces)
}

fn print_timing(tm: &mut Timing, frames: usize, faces: usize, secs: f32) {
    println!(
        "Frames {frames} in {secs:.0} s ({:.1} fps), face found in {:.0}%. Median ms: capture+decode {:.1}, detect {:.1}, mesh {:.1}, total {:.1}",
        frames as f32 / secs,
        100.0 * faces as f32 / frames.max(1) as f32,
        pct(&mut tm.capture, 0.5),
        pct(&mut tm.detect, 0.5),
        pct(&mut tm.mesh, 0.5),
        pct(&mut tm.total, 0.5)
    );
}

fn cmd_live(secs: f32) {
    let env = env();
    let mut p = build(&env, false);
    let mut cam = open_camera();
    let mut n = 0;
    let (mut tm, frames, faces) = run_for(&mut p, &mut cam, secs, |m| {
        n += 1;
        if n % 3 == 0 {
            match m {
                Some((m, lm, d)) => print!(
                    "\rmouth_open {:.3}  jaw_drop {:.3}  width {:.3}  brow {:.3}  eye {:.3}  roll {:+5.1}°  score {:.2}   ",
                    m.mouth_open, m.jaw_drop, m.mouth_width, m.brow_raise, m.eye_open, lm.roll_deg, d.score
                ),
                None => print!("\rno face{:70}", ""),
            }
            use std::io::Write;
            std::io::stdout().flush().ok();
        }
    });
    println!();
    print_timing(&mut tm, frames, faces, secs);
}

fn cmd_guided() {
    let env = env();
    let mut p = build(&env, false);
    let mut cam = open_camera();
    let phases = [
        ("closed", "Relaxed face, mouth closed."),
        ("small-ah", "Sing or say a small, almost closed 'ah'."),
        ("medium-ah", "A normal 'ah'."),
        ("wide-ah", "A wide-open 'ah', jaw dropped as far as is comfortable."),
        ("brows-up", "Mouth closed, raise your eyebrows high."),
        ("squint", "Mouth closed, squint your eyes."),
        ("relaxed", "Relaxed face again."),
    ];
    println!("Guided check: hold each face for 4 seconds (the first second is ignored). Nothing is saved.");
    let mut results = Vec::new();
    let mut all_tm = Timing::default();
    let (mut all_frames, mut all_faces) = (0, 0);
    for (name, instr) in phases {
        print!("\n{instr} Starting in 2 s… ");
        use std::io::Write;
        std::io::stdout().flush().ok();
        // Keep pulling frames so the camera does not buffer stale ones.
        let _ = run_for(&mut p, &mut cam, 2.0, |_| {});
        println!("HOLD");
        let start = Instant::now();
        let mut vals: Vec<FaceMetrics> = Vec::new();
        let (tm, f, fc) = run_for(&mut p, &mut cam, 4.0, |m| {
            if let Some((m, _, _)) = m {
                if start.elapsed().as_secs_f32() > 1.0 {
                    vals.push(m);
                }
            }
        });
        all_tm.capture.extend(tm.capture);
        all_tm.detect.extend(tm.detect);
        all_tm.mesh.extend(tm.mesh);
        all_tm.total.extend(tm.total);
        all_frames += f;
        all_faces += fc;
        let med = |g: fn(&FaceMetrics) -> f32| pct(&mut vals.iter().map(g).collect(), 0.5);
        let sd = |g: fn(&FaceMetrics) -> f32| {
            let v: Vec<f32> = vals.iter().map(g).collect();
            let m = v.iter().sum::<f32>() / v.len().max(1) as f32;
            (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len().max(1) as f32).sqrt()
        };
        let row = (name, med(|m| m.mouth_open), sd(|m| m.mouth_open), med(|m| m.jaw_drop), med(|m| m.mouth_width), med(|m| m.brow_raise), med(|m| m.eye_open), vals.len());
        println!(
            "  {:<10} mouth_open {:.3} (±{:.3})  jaw_drop {:.3}  width {:.3}  brow {:.3}  eye {:.3}  [{} frames]",
            row.0, row.1, row.2, row.3, row.4, row.5, row.6, row.7
        );
        results.push(row);
    }
    println!("\nSummary");
    print_timing(&mut all_tm, all_frames, all_faces, 4.0 * phases.len() as f32);
    let get = |n: &str| results.iter().find(|r| r.0 == n).unwrap();
    let mo = ["closed", "small-ah", "medium-ah", "wide-ah"].map(|n| get(n).1);
    let monotonic = mo.windows(2).all(|w| w[1] > w[0]);
    println!("Mouth opening closed → small → medium → wide: {:.3} → {:.3} → {:.3} → {:.3}  monotonic: {}", mo[0], mo[1], mo[2], mo[3], if monotonic { "YES" } else { "NO" });
    println!(
        "Brow raise relaxed {:.3} vs brows-up {:.3} ({:+.0}%) | eye opening relaxed {:.3} vs squint {:.3} ({:+.0}%)",
        get("relaxed").5,
        get("brows-up").5,
        100.0 * (get("brows-up").5 / get("relaxed").5 - 1.0),
        get("relaxed").6,
        get("squint").6,
        100.0 * (get("squint").6 / get("relaxed").6 - 1.0)
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("inspect") => cmd_inspect(),
        Some("live") => cmd_live(args.get(1).and_then(|s| s.parse().ok()).unwrap_or(20.0)),
        Some("guided") => cmd_guided(),
        _ => eprintln!("usage: s3-face inspect | live [seconds] | guided"),
    }
}
