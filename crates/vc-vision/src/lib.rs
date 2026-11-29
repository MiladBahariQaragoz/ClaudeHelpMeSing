//! Webcam capture and face metrics (mouth opening, tension) for Vocal Coach.
//!
//! Features: `camera` (capture) and `face` (tracking, needs ONNX Runtime); both on by default.
//! Without them only [`models`] remains: the model list and checksum checks, for `vcoach`.

#[cfg(feature = "face")]
pub mod calibration;
#[cfg(feature = "camera")]
pub mod camera;
#[cfg(feature = "face")]
pub mod face;
#[cfg(feature = "face")]
pub mod metrics;
pub mod models;
#[cfg(feature = "face")]
pub mod vision;

#[cfg(feature = "face")]
pub use calibration::{
    CalibrationError, Calibrator, FramingIssue, HOLD_LIMITS, HOLD_S, HoldCheck, HoldResult, HoldValues,
    NEUTRAL_S, check_framing, face_box,
};
#[cfg(feature = "camera")]
pub use camera::{
    CameraFeed, CameraFrame, CameraHandle, CameraInfo, CameraStats, CameraStatus, list_cameras, select_camera,
};
#[cfg(feature = "face")]
pub use face::{Face, FaceError, FaceTracker, TrackTiming};
#[cfg(feature = "face")]
pub use metrics::FaceMetrics;
#[cfg(feature = "face")]
pub use vision::{FaceSample, FaceStats, FaceStatus, VisionFeed};
