//! Face metrics for singing (P1-19): what the coach watches on the face.
//!
//! Distances are divided by the outer-eye-corner distance, which jaw, lips and brows do not move,
//! so the numbers do not change when the singer leans toward or away from the camera. Brows and lip
//! corners come from blendshapes: in spike S3 the brow-to-eyelid distance moved only 11% for raised
//! brows. Head angles come from the 3-D landmarks and catch the chin lifting on high notes.
//!
//! The values are raw; the neutral calibration (P1-20) turns them into changes from a relaxed face.

use crate::face::Face;

/// Landmark indices (MediaPipe Face Mesh).
mod lm {
    pub const RIGHT_EYE_OUTER: usize = 33;
    pub const LEFT_EYE_OUTER: usize = 263;
    pub const UPPER_LIP_INNER: usize = 13;
    pub const LOWER_LIP_INNER: usize = 14;
    pub const MOUTH_RIGHT: usize = 61;
    pub const MOUTH_LEFT: usize = 291;
    pub const NOSE_TIP: usize = 1;
    pub const CHIN: usize = 152;
    pub const FOREHEAD: usize = 10;
    pub const RIGHT_UPPER_LID: usize = 159;
    pub const RIGHT_LOWER_LID: usize = 145;
    pub const LEFT_UPPER_LID: usize = 386;
    pub const LEFT_LOWER_LID: usize = 374;
}

/// Frames the landmark measures are smoothed over (median; about 0.15 s at 30 fps).
pub const SMOOTH_FRAMES: usize = 5;
/// Frames the blendshape measures are smoothed over (median; about 0.5 s at 30 fps).
pub const SMOOTH_FRAMES_SLOW: usize = 15;
/// Positions in [`FaceMetrics::to_array`] of the blendshape measures: squint, brow raise, brow
/// down, lip-corner pull.
const BLENDSHAPE_FIELDS: [usize; 4] = [4, 5, 6, 7];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FaceMetrics {
    /// Gap between the inner lips ÷ eye-corner distance. The main measure of mouth opening.
    pub mouth_open: f32,
    /// Mouth corner to corner ÷ eye-corner distance (wide = spread lips, narrow = rounded).
    pub lip_width: f32,
    /// Nose tip to chin ÷ eye-corner distance. Secondary: not monotonic on very wide mouths (S3).
    pub jaw_drop: f32,
    /// Eyelid gap ÷ eye-corner distance, both eyes averaged. Falls when squinting or blinking.
    pub eye_open: f32,
    /// Squint from blendshapes (0–1), both eyes averaged.
    pub squint: f32,
    /// Brow raise from blendshapes (0–1): inner raise and the outer raises, averaged.
    pub brow_raise: f32,
    /// Brows pulled down and together, from blendshapes (0–1): frowning effort.
    pub brow_down: f32,
    /// Lip-corner pull (smile), from blendshapes (0–1), both sides averaged.
    pub lip_corner_pull: f32,
    /// Head turned toward the singer's left (positive) or right, degrees.
    pub head_yaw_deg: f32,
    /// Chin lifted (positive) or tucked, degrees.
    pub head_pitch_deg: f32,
    /// Head tilted clockwise in the image (positive), degrees.
    pub head_roll_deg: f32,
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1e-9);
    [a[0] / l, a[1] / l, a[2] / l]
}

/// Head angles from the 3-D landmarks (image x right, y down, z away from the camera).
///
/// The face's own axes: x from the right eye's outer corner to the left one, y from forehead to
/// chin (made perpendicular to x). Turning the head gives x a depth component (yaw); lifting the
/// chin brings the chin toward the camera, giving y a negative depth component (pitch); tilting
/// gives x an image-vertical component (roll).
pub fn head_angles(p: &[[f32; 3]]) -> (f32, f32, f32) {
    let x = norm(sub(p[lm::LEFT_EYE_OUTER], p[lm::RIGHT_EYE_OUTER]));
    let down = sub(p[lm::CHIN], p[lm::FOREHEAD]);
    let d = dot(down, x);
    let y = norm([down[0] - d * x[0], down[1] - d * x[1], down[2] - d * x[2]]);
    let yaw = x[2].atan2(x[0].hypot(x[1]));
    let pitch = (-y[2]).atan2(y[0].hypot(y[1]));
    let roll = x[1].atan2(x[0]);
    (yaw.to_degrees(), pitch.to_degrees(), roll.to_degrees())
}

impl FaceMetrics {
    pub fn from_face(face: &Face) -> Self {
        let p = &face.landmarks;
        let b = |n: &str| face.blendshape(n).unwrap_or(0.0);
        let iod = dist2(p[lm::RIGHT_EYE_OUTER], p[lm::LEFT_EYE_OUTER]).max(1e-3);
        let d = |a: usize, c: usize| dist2(p[a], p[c]) / iod;
        let (head_yaw_deg, head_pitch_deg, head_roll_deg) = head_angles(p);
        Self {
            mouth_open: d(lm::UPPER_LIP_INNER, lm::LOWER_LIP_INNER),
            lip_width: d(lm::MOUTH_RIGHT, lm::MOUTH_LEFT),
            jaw_drop: d(lm::NOSE_TIP, lm::CHIN),
            eye_open: (d(lm::RIGHT_UPPER_LID, lm::RIGHT_LOWER_LID)
                + d(lm::LEFT_UPPER_LID, lm::LEFT_LOWER_LID))
                / 2.0,
            squint: (b("eyeSquintLeft") + b("eyeSquintRight")) / 2.0,
            brow_raise: (b("browInnerUp") + (b("browOuterUpLeft") + b("browOuterUpRight")) / 2.0) / 2.0,
            brow_down: (b("browDownLeft") + b("browDownRight")) / 2.0,
            lip_corner_pull: (b("mouthSmileLeft") + b("mouthSmileRight")) / 2.0,
            head_yaw_deg,
            head_pitch_deg,
            head_roll_deg,
        }
    }

    /// The values in [`FaceMetrics::named`] order.
    pub fn to_array(&self) -> [f32; 11] {
        self.named().map(|(_, v)| v)
    }

    /// The median of the newest frames, metric by metric (`recent`: oldest first). Landmark
    /// measures use the last [`SMOOTH_FRAMES`]; the blendshape measures (squint, brows, lip-corner
    /// pull), which jitter more, especially in a backlit picture, use the last
    /// [`SMOOTH_FRAMES_SLOW`]. `None` when `recent` is empty.
    pub fn smoothed(recent: &[FaceMetrics]) -> Option<FaceMetrics> {
        if recent.is_empty() {
            return None;
        }
        Some(Self::from_array(std::array::from_fn(|i| {
            let n = if BLENDSHAPE_FIELDS.contains(&i) { SMOOTH_FRAMES_SLOW } else { SMOOTH_FRAMES };
            let mut c: Vec<f32> = recent.iter().rev().take(n).map(|m| m.to_array()[i]).collect();
            c.sort_by(f32::total_cmp);
            c[c.len() / 2]
        })))
    }

    /// Inverse of [`FaceMetrics::to_array`].
    pub fn from_array(v: [f32; 11]) -> Self {
        Self {
            mouth_open: v[0],
            lip_width: v[1],
            jaw_drop: v[2],
            eye_open: v[3],
            squint: v[4],
            brow_raise: v[5],
            brow_down: v[6],
            lip_corner_pull: v[7],
            head_yaw_deg: v[8],
            head_pitch_deg: v[9],
            head_roll_deg: v[10],
        }
    }

    /// Change from a neutral face, metric by metric (0 = as relaxed).
    pub fn minus(&self, neutral: &FaceMetrics) -> FaceMetrics {
        let (a, b) = (self.to_array(), neutral.to_array());
        Self::from_array(std::array::from_fn(|i| a[i] - b[i]))
    }

    /// The metrics by name, in a fixed order (for logs and tables).
    pub fn named(&self) -> [(&'static str, f32); 11] {
        [
            ("mouth_open", self.mouth_open),
            ("lip_width", self.lip_width),
            ("jaw_drop", self.jaw_drop),
            ("eye_open", self.eye_open),
            ("squint", self.squint),
            ("brow_raise", self.brow_raise),
            ("brow_down", self.brow_down),
            ("lip_corner_pull", self.lip_corner_pull),
            ("head_yaw_deg", self.head_yaw_deg),
            ("head_pitch_deg", self.head_pitch_deg),
            ("head_roll_deg", self.head_roll_deg),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::{BLENDSHAPE_NAMES, LANDMARKS};

    /// A flat, frontal face: eyes 100 px apart, forehead to chin 180 px, centered at the origin.
    fn frontal() -> Vec<[f32; 3]> {
        let mut p = vec![[0.0f32; 3]; LANDMARKS];
        p[lm::RIGHT_EYE_OUTER] = [-50.0, -20.0, 0.0];
        p[lm::LEFT_EYE_OUTER] = [50.0, -20.0, 0.0];
        p[lm::FOREHEAD] = [0.0, -90.0, 0.0];
        p[lm::CHIN] = [0.0, 90.0, 0.0];
        p[lm::NOSE_TIP] = [0.0, 10.0, -30.0];
        p[lm::UPPER_LIP_INNER] = [0.0, 45.0, 0.0];
        p[lm::LOWER_LIP_INNER] = [0.0, 55.0, 0.0];
        p[lm::MOUTH_RIGHT] = [-25.0, 50.0, 0.0];
        p[lm::MOUTH_LEFT] = [25.0, 50.0, 0.0];
        p[lm::RIGHT_UPPER_LID] = [-30.0, -24.0, 0.0];
        p[lm::RIGHT_LOWER_LID] = [-30.0, -16.0, 0.0];
        p[lm::LEFT_UPPER_LID] = [30.0, -24.0, 0.0];
        p[lm::LEFT_LOWER_LID] = [30.0, -16.0, 0.0];
        p
    }

    /// Rotates points: yaw about the image y axis, then pitch about x, then roll about z (degrees).
    fn rotate(p: &[[f32; 3]], yaw: f32, pitch: f32, roll: f32) -> Vec<[f32; 3]> {
        let (sy, cy) = yaw.to_radians().sin_cos();
        let (sp, cp) = pitch.to_radians().sin_cos();
        let (sr, cr) = roll.to_radians().sin_cos();
        p.iter()
            .map(|&[x, y, z]| {
                // Yaw: x toward depth (the left eye moves away when turning to the singer's left).
                let (x, z) = (x * cy - z * sy, x * sy + z * cy);
                // Pitch: chin lifted = chin (positive y) toward the camera (negative z).
                let (y, z) = (y * cp + z * sp, -y * sp + z * cp);
                // Roll: clockwise in the image.
                let (x, y) = (x * cr - y * sr, x * sr + y * cr);
                [x, y, z]
            })
            .collect()
    }

    fn face(landmarks: Vec<[f32; 3]>, shapes: &[(&str, f32)]) -> Face {
        let mut blendshapes = [0.0; 52];
        for (n, v) in shapes {
            blendshapes[BLENDSHAPE_NAMES.iter().position(|b| b == n).unwrap()] = *v;
        }
        Face { landmarks, blendshapes, score: 1.0, presence: 1.0, roll_deg: 0.0 }
    }

    #[test]
    fn distances_are_relative_to_the_eye_corners() {
        let m = FaceMetrics::from_face(&face(frontal(), &[]));
        assert!((m.mouth_open - 0.1).abs() < 1e-5);
        assert!((m.lip_width - 0.5).abs() < 1e-5);
        assert!((m.eye_open - 0.08).abs() < 1e-5);
        // Twice as close to the camera: same numbers.
        let near: Vec<[f32; 3]> = frontal().iter().map(|p| [p[0] * 2.0, p[1] * 2.0, p[2] * 2.0]).collect();
        let n = FaceMetrics::from_face(&face(near, &[]));
        assert!((n.mouth_open - m.mouth_open).abs() < 1e-5 && (n.jaw_drop - m.jaw_drop).abs() < 1e-5);
    }

    #[test]
    fn head_angles_come_back_from_rotated_faces() {
        let (y, p, r) = head_angles(&frontal());
        assert!(y.abs() < 1e-3 && p.abs() < 1e-3 && r.abs() < 1e-3);
        for (yaw, pitch, roll) in [(20.0, 0.0, 0.0), (0.0, 15.0, 0.0), (0.0, -10.0, 0.0), (0.0, 0.0, 12.0)] {
            let (y, p, r) = head_angles(&rotate(&frontal(), yaw, pitch, roll));
            assert!((y - yaw).abs() < 0.5, "yaw {yaw}: got {y}");
            assert!((p - pitch).abs() < 0.5, "pitch {pitch}: got {p}");
            assert!((r - roll).abs() < 0.5, "roll {roll}: got {r}");
        }
        // Combined: each angle still within a degree or two.
        let (y, p, r) = head_angles(&rotate(&frontal(), 10.0, 8.0, 5.0));
        assert!((y - 10.0).abs() < 2.0 && (p - 8.0).abs() < 2.0 && (r - 5.0).abs() < 2.0, "{y} {p} {r}");
    }

    #[test]
    fn brows_squint_and_smile_come_from_blendshapes() {
        let m = FaceMetrics::from_face(&face(
            frontal(),
            &[
                ("browInnerUp", 0.8),
                ("browOuterUpLeft", 0.4),
                ("browOuterUpRight", 0.6),
                ("eyeSquintLeft", 0.3),
                ("eyeSquintRight", 0.5),
                ("mouthSmileLeft", 0.2),
                ("mouthSmileRight", 0.4),
                ("browDownLeft", 0.1),
                ("browDownRight", 0.3),
            ],
        ));
        assert!((m.brow_raise - 0.65).abs() < 1e-5);
        assert!((m.squint - 0.4).abs() < 1e-5);
        assert!((m.lip_corner_pull - 0.3).abs() < 1e-5);
        assert!((m.brow_down - 0.2).abs() < 1e-5);
        assert_eq!(m.named()[0], ("mouth_open", m.mouth_open));
    }

    #[test]
    fn smoothing_is_longer_for_blendshape_measures() {
        // 15 frames: brows jitter ±0.12 around 0.1; the mouth opens in the last 5 frames.
        let frames: Vec<FaceMetrics> = (0..15)
            .map(|i| FaceMetrics {
                brow_raise: if i % 2 == 0 { 0.22 } else { -0.02 },
                mouth_open: if i >= 10 { 0.4 } else { 0.0 },
                ..FaceMetrics::default()
            })
            .collect();
        let s = FaceMetrics::smoothed(&frames).unwrap();
        // The mouth follows the newest 5 frames at once.
        assert_eq!(s.mouth_open, 0.4);
        // Brows: median of 15 alternating frames (8 high, 7 low) stays on one value, never a spike
        // from the newest frame alone.
        assert_eq!(s.brow_raise, 0.22);
        let jitter: Vec<FaceMetrics> =
            [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.14, 0.14, 0.14]
                .iter()
                .map(|&b| FaceMetrics { brow_raise: b, ..FaceMetrics::default() })
                .collect();
        // Three jumpy frames in a row would move a 5-frame median; the 15-frame one holds.
        assert_eq!(FaceMetrics::smoothed(&jitter).unwrap().brow_raise, 0.0);
        assert!(FaceMetrics::smoothed(&[]).is_none());
    }
}
