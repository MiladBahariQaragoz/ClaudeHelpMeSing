//! Webcam capture and face metrics (mouth opening, tension) for Vocal Coach.

pub mod camera;

pub use camera::{
    CameraFeed, CameraFrame, CameraInfo, CameraStats, CameraStatus, list_cameras, select_camera,
};
