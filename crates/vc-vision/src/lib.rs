//! Webcam capture and face metrics (mouth opening, tension) for Vocal Coach.

pub mod camera;
pub mod face;
pub mod models;
pub mod vision;

pub use camera::{
    CameraFeed, CameraFrame, CameraHandle, CameraInfo, CameraStats, CameraStatus, list_cameras, select_camera,
};
pub use face::{Face, FaceError, FaceTracker, TrackTiming};
pub use vision::{FaceSample, FaceStats, FaceStatus, VisionFeed};
