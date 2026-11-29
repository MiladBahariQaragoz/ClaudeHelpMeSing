//! Neutral face and framing (P1-20).
//!
//! Faces differ, and so do camera angles: a relaxed mouth reads 0.004 on one face and 0.03 on
//! another, a camera below the face reads as a lifted chin. So every session records three seconds
//! of a relaxed face, and the coach works with changes from it. The framing check tells the singer
//! when the camera cannot see them well enough to measure anything.

use crate::camera::CameraFrame;
use crate::face::Face;
use crate::metrics::FaceMetrics;
use crate::vision::FaceSample;

/// Length of the neutral recording, seconds.
pub const NEUTRAL_S: f64 = 3.0;
/// Share of frames that must show a face.
const MIN_FACE_SHARE: f32 = 0.7;

/// How much a metric may wander (90th minus 10th percentile) while "holding still".
const STILL: [(usize, f32, &str); 4] = [
    (0, 0.05, "mouth"),    // mouth_open
    (5, 0.25, "eyebrows"), // brow_raise
    (9, 8.0, "head"),      // head_pitch_deg
    (8, 8.0, "head"),      // head_yaw_deg
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalibrationError {
    /// Too few frames with a face.
    NoFace,
    /// The face moved; the text names what moved.
    Moving(&'static str),
}

impl std::fmt::Display for CalibrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CalibrationError::NoFace => {
                write!(f, "Your face was not in view. Look at the camera and try again.")
            }
            CalibrationError::Moving(what) => {
                write!(f, "Your {what} moved. Hold a relaxed, still face for three seconds and try again.")
            }
        }
    }
}

/// Collects three seconds of face samples and returns the neutral face.
#[derive(Debug, Default)]
pub struct Calibrator {
    start_ns: Option<u128>,
    frames: usize,
    seen: Vec<FaceMetrics>,
}

impl Calibrator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Seconds recorded so far.
    pub fn elapsed_s(&self, latest_ns: u128) -> f64 {
        self.start_ns.map_or(0.0, |s| latest_ns.saturating_sub(s) as f64 / 1e9)
    }

    /// Adds a sample; returns the result once three seconds of frames are in.
    pub fn push(&mut self, sample: &FaceSample) -> Option<Result<FaceMetrics, CalibrationError>> {
        let start = *self.start_ns.get_or_insert(sample.ns);
        self.frames += 1;
        if let Some(f) = &sample.face {
            self.seen.push(FaceMetrics::from_face(f));
        }
        (sample.ns.saturating_sub(start) as f64 / 1e9 >= NEUTRAL_S).then(|| self.result())
    }

    fn result(&self) -> Result<FaceMetrics, CalibrationError> {
        if (self.seen.len() as f32) < MIN_FACE_SHARE * self.frames as f32 || self.seen.len() < 10 {
            return Err(CalibrationError::NoFace);
        }
        let columns: Vec<Vec<f32>> = (0..11)
            .map(|i| {
                let mut c: Vec<f32> = self.seen.iter().map(|m| m.to_array()[i]).collect();
                c.sort_by(f32::total_cmp);
                c
            })
            .collect();
        let at = |c: &[f32], p: f32| c[((c.len() - 1) as f32 * p).round() as usize];
        for (i, limit, what) in STILL {
            if at(&columns[i], 0.9) - at(&columns[i], 0.1) > limit {
                return Err(CalibrationError::Moving(what));
            }
        }
        Ok(FaceMetrics::from_array(std::array::from_fn(|i| at(&columns[i], 0.5))))
    }
}

/// Something about the picture that spoils the face measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramingIssue {
    NoFace,
    /// The face is too dark to measure reliably.
    Dark,
    /// Bright background, dark face: a window or lamp behind the singer.
    Backlit,
    OffCenter,
    TooFar,
    TooClose,
    /// Head turned or tilted far from the camera.
    TurnedAway,
}

impl FramingIssue {
    /// A short instruction for the singer.
    pub fn advice(self) -> &'static str {
        match self {
            FramingIssue::NoFace => "No face in view. Sit facing the camera.",
            FramingIssue::Dark => "Too dark. Add light in front of you.",
            FramingIssue::Backlit => "Light behind you. Face the light, or close the curtain behind you.",
            FramingIssue::OffCenter => "Move to the middle of the picture.",
            FramingIssue::TooFar => "Move closer to the camera.",
            FramingIssue::TooClose => "Move back a little; the whole face should fit.",
            FramingIssue::TurnedAway => "Face the camera straight on.",
        }
    }
}

/// Mean luma (0–255, Rec. 601) of the pixels in a box, sampled on a grid.
fn luma(frame: &CameraFrame, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let clamp = |v: f32, hi: usize| (v.max(0.0) as usize).min(hi.saturating_sub(1));
    let (x0, x1, y0, y1) = (clamp(x0, w), clamp(x1, w), clamp(y0, h), clamp(y1, h));
    let (mut sum, mut n) = (0.0f32, 0u32);
    for y in (y0..=y1).step_by(((y1 - y0) / 24).max(1)) {
        for x in (x0..=x1).step_by(((x1 - x0) / 24).max(1)) {
            let i = (y * w + x) * 3;
            let p = &frame.rgb[i..i + 3];
            sum += 0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]);
            n += 1;
        }
    }
    sum / n.max(1) as f32
}

/// Checks lighting and framing; the most important issue first. Empty: all good.
pub fn check_framing(frame: &CameraFrame, face: Option<&Face>) -> Vec<FramingIssue> {
    let (w, h) = (frame.width as f32, frame.height as f32);
    let all_luma = luma(frame, 0.0, 0.0, w, h);
    let Some(face) = face else {
        // In a dark room the tracker loses the face; the darkness is the thing to fix.
        return if all_luma < 45.0 {
            vec![FramingIssue::Dark, FramingIssue::NoFace]
        } else {
            vec![FramingIssue::NoFace]
        };
    };
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in &face.landmarks {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    }
    let mut issues = Vec::new();
    let face_luma = luma(frame, x0, y0, x1, y1);
    if face_luma < 55.0 {
        issues.push(if all_luma - face_luma > 40.0 { FramingIssue::Backlit } else { FramingIssue::Dark });
    } else if all_luma - face_luma > 60.0 {
        issues.push(FramingIssue::Backlit);
    }
    let m = FaceMetrics::from_face(face);
    if m.head_yaw_deg.abs() > 25.0 || m.head_pitch_deg.abs() > 25.0 {
        issues.push(FramingIssue::TurnedAway);
    }
    if y1 - y0 > 0.8 * h {
        issues.push(FramingIssue::TooClose);
    } else if x1 - x0 < 0.18 * w {
        issues.push(FramingIssue::TooFar);
    }
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    if (cx - w / 2.0).abs() > 0.22 * w || (cy - h / 2.0).abs() > 0.25 * h {
        issues.push(FramingIssue::OffCenter);
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::LANDMARKS;
    use crate::face::TrackTiming;
    use std::sync::Arc;

    /// A face whose landmarks fill a box; mouth gap and head turn set on the metric landmarks.
    fn face_in(x0: f32, y0: f32, x1: f32, y1: f32, mouth: f32) -> Face {
        let mut p = vec![[(x0 + x1) / 2.0, (y0 + y1) / 2.0, 0.0]; LANDMARKS];
        let (cx, iod) = ((x0 + x1) / 2.0, (x1 - x0) * 0.6);
        p[234] = [x0, y0, 0.0]; // face edge points span the box
        p[454] = [x1, y1, 0.0];
        p[33] = [cx - iod / 2.0, y0 + 0.3 * (y1 - y0), 0.0];
        p[263] = [cx + iod / 2.0, y0 + 0.3 * (y1 - y0), 0.0];
        p[10] = [cx, y0, 0.0];
        p[152] = [cx, y1, 0.0];
        p[13] = [cx, y0 + 0.75 * (y1 - y0), 0.0];
        p[14] = [cx, y0 + 0.75 * (y1 - y0) + mouth * iod, 0.0];
        Face { landmarks: p, blendshapes: [0.0; 52], score: 1.0, presence: 1.0, roll_deg: 0.0 }
    }

    fn frame(face_luma: u8, background: u8, face_box: (usize, usize, usize, usize)) -> CameraFrame {
        let (w, h) = (640usize, 480usize);
        let mut rgb = vec![background; w * h * 3];
        let (x0, y0, x1, y1) = face_box;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * w + x) * 3;
                rgb[i..i + 3].fill(face_luma);
            }
        }
        CameraFrame { ns: 0, sequence: 0, width: w as u32, height: h as u32, rgb: Arc::from(rgb) }
    }

    fn sample(ns: u128, face: Option<Face>) -> FaceSample {
        FaceSample { ns, sequence: 0, face, timing: TrackTiming::default() }
    }

    #[test]
    fn a_still_face_gives_its_median_as_neutral() {
        let mut c = Calibrator::new();
        let mut result = None;
        for i in 0..100u32 {
            let wobble = if i % 2 == 0 { 0.002 } else { -0.002 };
            let r = c.push(&sample(
                u128::from(i) * 33_333_333,
                Some(face_in(220.0, 120.0, 420.0, 380.0, 0.02 + wobble)),
            ));
            if r.is_some() {
                result = r;
                break;
            }
        }
        let n = result.expect("done after three seconds").expect("still face");
        assert!((n.mouth_open - 0.02).abs() < 0.003, "{}", n.mouth_open);
        // Relative to itself, the neutral face is zero.
        assert!(n.minus(&n).to_array().iter().all(|v| v.abs() < 1e-6));
    }

    #[test]
    fn moving_or_missing_faces_are_refused() {
        let mut c = Calibrator::new();
        let mut r = None;
        for i in 0..100u32 {
            let mouth = if (i / 15) % 2 == 0 { 0.01 } else { 0.2 }; // talking
            r = c.push(&sample(u128::from(i) * 33_333_333, Some(face_in(220.0, 120.0, 420.0, 380.0, mouth))));
            if r.is_some() {
                break;
            }
        }
        assert_eq!(r, Some(Err(CalibrationError::Moving("mouth"))));

        let mut c = Calibrator::new();
        let mut r = None;
        for i in 0..100u32 {
            let face = (i % 2 == 0).then(|| face_in(220.0, 120.0, 420.0, 380.0, 0.02)); // half the time
            r = c.push(&sample(u128::from(i) * 33_333_333, face));
            if r.is_some() {
                break;
            }
        }
        assert_eq!(r, Some(Err(CalibrationError::NoFace)));
    }

    #[test]
    fn framing_flags_dark_backlit_off_center_and_distance() {
        let good = face_in(220.0, 120.0, 420.0, 380.0, 0.02);
        assert!(check_framing(&frame(140, 120, (220, 120, 420, 380)), Some(&good)).is_empty());
        assert_eq!(check_framing(&frame(140, 120, (0, 0, 1, 1)), None), vec![FramingIssue::NoFace]);
        assert_eq!(
            check_framing(&frame(10, 12, (0, 0, 1, 1)), None),
            vec![FramingIssue::Dark, FramingIssue::NoFace]
        );
        assert_eq!(
            check_framing(&frame(30, 35, (220, 120, 420, 380)), Some(&good)),
            vec![FramingIssue::Dark]
        );
        assert_eq!(
            check_framing(&frame(40, 230, (220, 120, 420, 380)), Some(&good)),
            vec![FramingIssue::Backlit]
        );
        let left = face_in(10.0, 120.0, 210.0, 380.0, 0.02);
        assert_eq!(
            check_framing(&frame(140, 120, (10, 120, 210, 380)), Some(&left)),
            vec![FramingIssue::OffCenter]
        );
        let small = face_in(290.0, 200.0, 350.0, 280.0, 0.02);
        assert_eq!(
            check_framing(&frame(140, 120, (290, 200, 350, 280)), Some(&small)),
            vec![FramingIssue::TooFar]
        );
        let big = face_in(100.0, 0.0, 540.0, 470.0, 0.02);
        assert_eq!(
            check_framing(&frame(140, 120, (100, 0, 540, 470)), Some(&big)),
            vec![FramingIssue::TooClose]
        );
    }
}
