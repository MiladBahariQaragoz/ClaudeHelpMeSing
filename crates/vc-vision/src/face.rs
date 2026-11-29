//! Face tracking (P1-18), ported from spike S3: BlazeFace finds the face, Face Mesh V2 places 478
//! landmarks in a rotated crop around it, and the blendshape model turns 146 of them into 52
//! expression scores (brows, squint, jaw). ONNX Runtime on the CPU, telemetry off.
//!
//! Pre- and post-processing follow MediaPipe's face landmarker graph (as documented by the ONNX
//! conversion script): letterboxed detector input in [−1, 1]; crop = the detection box made square,
//! scaled 1.5×, rotated so the eyes are level, resampled to 256×256 in [0, 1]; landmarks projected
//! back to image pixels; blendshapes from the pixel x/y of a fixed 146-landmark subset.

use crate::models::{FACE_MODELS, ModelProblem, check};
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Tensor;
use std::path::Path;
use std::time::Instant;

const DET: usize = 128;
const MESH: usize = 256;
/// Detector score needed to treat a box as a face.
const MIN_SCORE: f32 = 0.5;
/// Face-presence probability from the mesh model needed to keep its landmarks.
const MIN_PRESENCE: f32 = 0.5;

pub const LANDMARKS: usize = 478;

/// Blendshape names, in model output order (ARKit naming).
pub const BLENDSHAPE_NAMES: [&str; 52] = [
    "_neutral",
    "browDownLeft",
    "browDownRight",
    "browInnerUp",
    "browOuterUpLeft",
    "browOuterUpRight",
    "cheekPuff",
    "cheekSquintLeft",
    "cheekSquintRight",
    "eyeBlinkLeft",
    "eyeBlinkRight",
    "eyeLookDownLeft",
    "eyeLookDownRight",
    "eyeLookInLeft",
    "eyeLookInRight",
    "eyeLookOutLeft",
    "eyeLookOutRight",
    "eyeLookUpLeft",
    "eyeLookUpRight",
    "eyeSquintLeft",
    "eyeSquintRight",
    "eyeWideLeft",
    "eyeWideRight",
    "jawForward",
    "jawLeft",
    "jawOpen",
    "jawRight",
    "mouthClose",
    "mouthDimpleLeft",
    "mouthDimpleRight",
    "mouthFrownLeft",
    "mouthFrownRight",
    "mouthFunnel",
    "mouthLeft",
    "mouthLowerDownLeft",
    "mouthLowerDownRight",
    "mouthPressLeft",
    "mouthPressRight",
    "mouthPucker",
    "mouthRight",
    "mouthRollLower",
    "mouthRollUpper",
    "mouthShrugLower",
    "mouthShrugUpper",
    "mouthSmileLeft",
    "mouthSmileRight",
    "mouthStretchLeft",
    "mouthStretchRight",
    "mouthUpperUpLeft",
    "mouthUpperUpRight",
    "noseSneerLeft",
    "noseSneerRight",
];

/// Landmarks fed to the blendshape model (MediaPipe `face_blendshapes_graph.cc`).
pub const BLENDSHAPE_SUBSET: [usize; 146] = [
    0, 1, 4, 5, 6, 7, 8, 10, 13, 14, 17, 21, 33, 37, 39, 40, 46, 52, 53, 54, 55, 58, 61, 63, 65, 66, 67, 70,
    78, 80, 81, 82, 84, 87, 88, 91, 93, 95, 103, 105, 107, 109, 127, 132, 133, 136, 144, 145, 146, 148, 149,
    150, 152, 153, 154, 155, 157, 158, 159, 160, 161, 162, 163, 168, 172, 173, 176, 178, 181, 185, 191, 195,
    197, 234, 246, 249, 251, 263, 267, 269, 270, 276, 282, 283, 284, 285, 288, 291, 293, 295, 296, 297, 300,
    308, 310, 311, 312, 314, 317, 318, 321, 323, 324, 332, 334, 336, 338, 356, 361, 362, 365, 373, 374, 375,
    377, 378, 379, 380, 381, 382, 384, 385, 386, 387, 388, 389, 390, 397, 398, 400, 402, 405, 409, 415, 454,
    466, 468, 469, 470, 471, 472, 473, 474, 475, 476, 477,
];

#[derive(Debug)]
pub enum FaceError {
    /// A model file is missing or damaged (`vcoach models fetch` repairs it).
    Model {
        file: &'static str,
        problem: ModelProblem,
    },
    Runtime(String),
}

impl std::fmt::Display for FaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FaceError::Model { file, problem: ModelProblem::Missing } => write!(f, "{file} is missing"),
            FaceError::Model { file, problem: ModelProblem::Checksum } => write!(f, "{file} is damaged"),
            FaceError::Model { file, problem: ModelProblem::Unreadable(e) } => write!(f, "{file}: {e}"),
            FaceError::Runtime(e) => write!(f, "face model error: {e}"),
        }
    }
}

impl std::error::Error for FaceError {}

fn rt(e: impl std::fmt::Display) -> FaceError {
    FaceError::Runtime(e.to_string())
}

/// A tracked face.
#[derive(Clone, Debug)]
pub struct Face {
    /// 478 landmarks in image pixels; z in pixels as well (depth, relative to the face center).
    pub landmarks: Vec<[f32; 3]>,
    /// The 52 blendshape scores (0–1), see [`BLENDSHAPE_NAMES`].
    pub blendshapes: [f32; 52],
    /// Detector confidence (0–1).
    pub score: f32,
    /// Mesh model's face-presence probability (0–1).
    pub presence: f32,
    /// Head roll from the eye line, degrees (positive = clockwise in the image).
    pub roll_deg: f32,
}

impl Face {
    pub fn blendshape(&self, name: &str) -> Option<f32> {
        BLENDSHAPE_NAMES.iter().position(|n| *n == name).map(|i| self.blendshapes[i])
    }
}

/// Time spent per stage on the last frame, milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrackTiming {
    pub detect_ms: f32,
    pub mesh_ms: f32,
    pub blendshapes_ms: f32,
}

impl TrackTiming {
    pub fn total_ms(&self) -> f32 {
        self.detect_ms + self.mesh_ms + self.blendshapes_ms
    }
}

/// Detector output in image pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detection {
    pub score: f32,
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    /// Right eye, left eye, nose, mouth, right ear, left ear.
    pub keypoints: [(f32, f32); 6],
}

/// The rotated square the mesh model sees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roi {
    pub cx: f32,
    pub cy: f32,
    pub size: f32,
    /// Radians; the crop is rotated by this so the eyes are level.
    pub angle: f32,
}

impl Roi {
    /// MediaPipe's face ROI: box center, square on the longer side × 1.5, eye line level.
    pub fn from_detection(d: &Detection) -> Self {
        let (r, l) = (d.keypoints[0], d.keypoints[1]);
        Self { cx: d.cx, cy: d.cy, size: d.w.max(d.h) * 1.5, angle: (l.1 - r.1).atan2(l.0 - r.0) }
    }

    /// Image point of crop point (u, v), both in [0, 1].
    pub fn to_image(&self, u: f32, v: f32) -> (f32, f32) {
        let (c, s) = (self.angle.cos(), self.angle.sin());
        let (dx, dy) = ((u - 0.5) * self.size, (v - 0.5) * self.size);
        (self.cx + dx * c - dy * s, self.cy + dx * s + dy * c)
    }
}

/// SSD anchor centers for BlazeFace short range: 16×16 cells × 2, then 8×8 cells × 6 (896).
pub fn anchors() -> Vec<(f32, f32)> {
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

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x.clamp(-100.0, 100.0)).exp())
}

/// Bilinear sample of an RGB image; black outside (MediaPipe pads with zeros).
fn bilinear(rgb: &[u8], w: usize, h: usize, x: f32, y: f32) -> [f32; 3] {
    if x < 0.0 || y < 0.0 || x >= (w - 1) as f32 || y >= (h - 1) as f32 {
        return [0.0; 3];
    }
    let (x0, y0) = (x as usize, y as usize);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let i00 = (y0 * w + x0) * 3;
    let i10 = i00 + 3;
    let i01 = i00 + w * 3;
    let i11 = i01 + 3;
    let mut out = [0.0; 3];
    for (k, o) in out.iter_mut().enumerate() {
        let p = |i: usize| f32::from(rgb[i + k]);
        *o = p(i00) * (1.0 - fx) * (1.0 - fy)
            + p(i10) * fx * (1.0 - fy)
            + p(i01) * (1.0 - fx) * fy
            + p(i11) * fx * fy;
    }
    out
}

fn session(env: &ort::environment::Environment, dir: &Path, index: usize) -> Result<Session, FaceError> {
    let file = &FACE_MODELS[index];
    let bytes = check(dir, file).map_err(|problem| FaceError::Model { file: file.name, problem })?;
    Session::builder(env)
        .map_err(rt)?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(rt)?
        .with_intra_threads(2)
        .map_err(rt)?
        .commit_from_memory(&bytes)
        .map_err(rt)
}

pub struct FaceTracker {
    /// ONNX Runtime environment, built with telemetry off (it is on by default).
    _env: ort::environment::Environment,
    detector: Session,
    mesh: Session,
    blendshapes: Session,
    mesh_output: String,
    presence_output: Option<String>,
    anchors: Vec<(f32, f32)>,
    det_input: Vec<f32>,
    mesh_input: Vec<f32>,
    pub timing: TrackTiming,
}

impl std::fmt::Debug for FaceTracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FaceTracker").field("timing", &self.timing).finish_non_exhaustive()
    }
}

impl FaceTracker {
    /// Loads the three models from `dir`, checking their checksums first.
    pub fn load(dir: &Path) -> Result<Self, FaceError> {
        let env = ort::init().with_name("vocal-coach").with_telemetry(false).build().map_err(rt)?;
        let detector = session(&env, dir, 0)?;
        let mesh = session(&env, dir, 1)?;
        let blendshapes = session(&env, dir, 2)?;
        // The landmark output is the 1434-value one; a one-value output is the presence logit.
        let outs: Vec<(String, String)> =
            mesh.outputs().iter().map(|o| (o.name().to_string(), o.dtype().to_string())).collect();
        let mesh_output = outs
            .iter()
            .find(|(_, t)| t.contains("1434"))
            .map(|(n, _)| n.clone())
            .ok_or_else(|| rt("the landmark model has no 1434-value output"))?;
        let presence_output =
            outs.iter().find(|(n, t)| *n != mesh_output && t.contains("1, 1, 1, 1")).map(|(n, _)| n.clone());
        Ok(Self {
            _env: env,
            detector,
            mesh,
            blendshapes,
            mesh_output,
            presence_output,
            anchors: anchors(),
            det_input: vec![0.0; DET * DET * 3],
            mesh_input: vec![0.0; MESH * MESH * 3],
            timing: TrackTiming::default(),
        })
    }

    /// Finds and measures the face in a packed RGB image. `Ok(None)`: no face.
    pub fn track(&mut self, rgb: &[u8], w: usize, h: usize) -> Result<Option<Face>, FaceError> {
        self.timing = TrackTiming::default();
        let t0 = Instant::now();
        let det = self.detect(rgb, w, h)?;
        self.timing.detect_ms = t0.elapsed().as_secs_f32() * 1000.0;
        let Some(det) = det else { return Ok(None) };
        let face = self.measure(rgb, w, h, &Roi::from_detection(&det))?;
        Ok((face.presence >= MIN_PRESENCE).then_some(Face { score: det.score, ..face }))
    }

    /// Landmarks and blendshapes inside a given ROI, skipping the detector (whatever the presence).
    /// Used for timing; later also for tracking from the previous frame's landmarks.
    pub fn measure(&mut self, rgb: &[u8], w: usize, h: usize, roi: &Roi) -> Result<Face, FaceError> {
        let t1 = Instant::now();
        let (landmarks, presence) = self.landmarks(rgb, w, h, roi)?;
        self.timing.mesh_ms = t1.elapsed().as_secs_f32() * 1000.0;
        let t2 = Instant::now();
        let blendshapes = self.blendshapes(&landmarks)?;
        self.timing.blendshapes_ms = t2.elapsed().as_secs_f32() * 1000.0;
        Ok(Face { landmarks, blendshapes, score: 1.0, presence, roll_deg: roi.angle.to_degrees() })
    }

    fn detect(&mut self, rgb: &[u8], w: usize, h: usize) -> Result<Option<Detection>, FaceError> {
        // Letterbox into 128×128, values in [−1, 1].
        let scale = DET as f32 / w.max(h) as f32;
        let (px, py) = ((DET as f32 - w as f32 * scale) / 2.0, (DET as f32 - h as f32 * scale) / 2.0);
        for v in 0..DET {
            for u in 0..DET {
                let sx = (u as f32 + 0.5 - px) / scale;
                let sy = (v as f32 + 0.5 - py) / scale;
                let o = (v * DET + u) * 3;
                if sx < 0.0 || sy < 0.0 || sx >= w as f32 || sy >= h as f32 {
                    self.det_input[o..o + 3].fill(0.0);
                } else {
                    let p = (sy as usize * w + sx as usize) * 3;
                    for c in 0..3 {
                        self.det_input[o + c] = f32::from(rgb[p + c]) / 127.5 - 1.0;
                    }
                }
            }
        }
        let input = Tensor::from_array(([1usize, DET, DET, 3], self.det_input.clone())).map_err(rt)?;
        let out = self.detector.run(ort::inputs![input]).map_err(rt)?;
        let (_, reg) = out["regressors"].try_extract_tensor::<f32>().map_err(rt)?;
        let (_, cls) = out["classificators"].try_extract_tensor::<f32>().map_err(rt)?;
        let Some((best, &logit)) = cls.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)) else {
            return Ok(None);
        };
        let score = sigmoid(logit);
        if score < MIN_SCORE {
            return Ok(None);
        }
        let r = &reg[best * 16..best * 16 + 16];
        let (ax, ay) = self.anchors[best];
        let to_img = |nx: f32, ny: f32| ((nx * DET as f32 - px) / scale, (ny * DET as f32 - py) / scale);
        let (cx, cy) = to_img(r[0] / DET as f32 + ax, r[1] / DET as f32 + ay);
        let mut keypoints = [(0.0, 0.0); 6];
        for (k, p) in keypoints.iter_mut().enumerate() {
            *p = to_img(r[4 + 2 * k] / DET as f32 + ax, r[5 + 2 * k] / DET as f32 + ay);
        }
        Ok(Some(Detection { score, cx, cy, w: r[2] / scale, h: r[3] / scale, keypoints }))
    }

    fn landmarks(
        &mut self,
        rgb: &[u8],
        w: usize,
        h: usize,
        roi: &Roi,
    ) -> Result<(Vec<[f32; 3]>, f32), FaceError> {
        for v in 0..MESH {
            for u in 0..MESH {
                let (x, y) = roi.to_image((u as f32 + 0.5) / MESH as f32, (v as f32 + 0.5) / MESH as f32);
                let px = bilinear(rgb, w, h, x, y);
                let o = (v * MESH + u) * 3;
                for k in 0..3 {
                    self.mesh_input[o + k] = px[k] / 255.0;
                }
            }
        }
        let input = Tensor::from_array(([1usize, MESH, MESH, 3], self.mesh_input.clone())).map_err(rt)?;
        let out = self.mesh.run(ort::inputs![input]).map_err(rt)?;
        let (_, lm) = out[self.mesh_output.as_str()].try_extract_tensor::<f32>().map_err(rt)?;
        let presence = match &self.presence_output {
            Some(n) => {
                let (_, p) = out[n.as_str()].try_extract_tensor::<f32>().map_err(rt)?;
                sigmoid(p[0])
            }
            None => 1.0,
        };
        let landmarks = lm
            .as_chunks::<3>()
            .0
            .iter()
            .take(LANDMARKS)
            .map(|p| {
                let (x, y) = roi.to_image(p[0] / MESH as f32, p[1] / MESH as f32);
                [x, y, p[2] / MESH as f32 * roi.size]
            })
            .collect();
        Ok((landmarks, presence))
    }

    fn blendshapes(&mut self, landmarks: &[[f32; 3]]) -> Result<[f32; 52], FaceError> {
        let input: Vec<f32> =
            BLENDSHAPE_SUBSET.iter().flat_map(|&i| [landmarks[i][0], landmarks[i][1]]).collect();
        let input = Tensor::from_array(([1usize, BLENDSHAPE_SUBSET.len(), 2], input)).map_err(rt)?;
        let out = self.blendshapes.run(ort::inputs![input]).map_err(rt)?;
        let (_, scores) = out[0].try_extract_tensor::<f32>().map_err(rt)?;
        let mut b = [0.0; 52];
        for (o, s) in b.iter_mut().zip(scores) {
            *o = *s;
        }
        Ok(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_have_the_model_sizes() {
        assert_eq!(anchors().len(), 896);
        assert_eq!(BLENDSHAPE_SUBSET.len(), 146);
        assert!(BLENDSHAPE_SUBSET.windows(2).all(|w| w[0] < w[1]), "sorted, no repeats");
        assert!(BLENDSHAPE_SUBSET.iter().all(|&i| i < LANDMARKS));
        assert_eq!(BLENDSHAPE_NAMES[3], "browInnerUp");
        assert_eq!(BLENDSHAPE_NAMES[25], "jawOpen");
    }

    #[test]
    fn roi_is_square_scaled_and_level_with_the_eyes() {
        // Eyes tilted 45°: the right eye (image left) lower than the left eye... rotated crop.
        let d = Detection {
            score: 0.9,
            cx: 320.0,
            cy: 240.0,
            w: 100.0,
            h: 80.0,
            keypoints: [(300.0, 230.0), (340.0, 270.0), (0.0, 0.0), (0.0, 0.0), (0.0, 0.0), (0.0, 0.0)],
        };
        let roi = Roi::from_detection(&d);
        assert!((roi.size - 150.0).abs() < 1e-4);
        assert!((roi.angle.to_degrees() - 45.0).abs() < 1e-3);
        // The crop center is the box center; the crop's x axis runs along the eye line.
        let (x, y) = roi.to_image(0.5, 0.5);
        assert!((x - 320.0).abs() < 1e-4 && (y - 240.0).abs() < 1e-4);
        let (x1, y1) = roi.to_image(1.0, 0.5);
        let along = (y1 - 240.0).atan2(x1 - 320.0).to_degrees();
        assert!((along - 45.0).abs() < 1e-3);
        assert!(((x1 - 320.0).hypot(y1 - 240.0) - 75.0).abs() < 1e-3);
    }

    #[test]
    fn bilinear_interpolates_and_pads_with_black() {
        // 2×2 image, red channel 0, 100 / 200, 255.
        let rgb = [0, 0, 0, 100, 0, 0, 200, 0, 0, 255, 0, 0];
        assert_eq!(bilinear(&rgb, 2, 2, -1.0, 0.0), [0.0; 3]);
        // Only the top-left cell is inside (x, y < w − 1), so sample within it.
        let v = bilinear(&rgb, 3, 1, 0.5, 0.0);
        assert_eq!(v, [0.0; 3], "y must be below h − 1");
        let rgb3 = [0u8, 0, 0, 100, 0, 0, 0, 0, 0, 200, 0, 0, 255, 0, 0, 0, 0, 0];
        let v = bilinear(&rgb3, 3, 2, 0.5, 0.5);
        assert!((v[0] - (0.0 + 100.0 + 200.0 + 255.0) / 4.0).abs() < 1e-3);
    }
}
