//! The face thread: takes the newest camera frame, tracks the face, and hands each result to the
//! app. Without models (or with a model error) the camera keeps running and frames are still
//! offered for display; only face results are missing.

use crate::camera::{CameraFeed, CameraFrame, CameraHandle, CameraStats, CameraStatus};
use crate::face::{Face, FaceTracker, TrackTiming};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// One tracked camera frame.
#[derive(Clone, Debug)]
pub struct FaceSample {
    /// Capture time of the frame, `CLOCK_MONOTONIC` nanoseconds (see [`crate::camera::session_time`]).
    pub ns: u128,
    pub sequence: u32,
    /// `None`: no face in this frame (out of view, turned away, covered, too dark).
    pub face: Option<Face>,
    pub timing: TrackTiming,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FaceStatus {
    /// Loading and checking the models.
    Loading,
    Ready,
    /// No face tracking: models missing or damaged, or no data folder. The text says why.
    Unavailable(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FaceStats {
    /// Frames tracked per second over the last second.
    pub fps: f32,
    /// Median tracking time per frame over the last second, milliseconds.
    pub track_ms: f32,
    /// Share of last second's frames with a face, 0–1.
    pub found: f32,
}

#[derive(Debug)]
struct Shared {
    status: FaceStatus,
    stats: FaceStats,
    frame: Option<CameraFrame>,
}

/// Camera plus face tracking. Dropping it stops both threads.
#[derive(Debug)]
pub struct VisionFeed {
    camera: CameraHandle,
    samples: Receiver<FaceSample>,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl VisionFeed {
    /// Tracks faces in `camera`'s frames with the models in `models_dir` (`None`: camera only).
    pub fn start(camera: CameraFeed, models_dir: Option<PathBuf>) -> Self {
        let handle = camera.handle();
        let (tx, samples) = sync_channel(8);
        let status = if models_dir.is_some() {
            FaceStatus::Loading
        } else {
            FaceStatus::Unavailable("no data folder for the face models".into())
        };
        let shared = Arc::new(Mutex::new(Shared { status, stats: FaceStats::default(), frame: None }));
        let stop = Arc::new(AtomicBool::new(false));
        let (s, st) = (shared.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("face".into())
            .spawn(move || run(camera, models_dir, tx, s, st))
            .expect("spawn the face thread");
        Self { camera: handle, samples, shared, stop, thread: Some(thread) }
    }

    /// Face results since the last call, oldest first (at most a few; older ones are dropped).
    pub fn samples(&self) -> Vec<FaceSample> {
        self.samples.try_iter().collect()
    }

    /// The newest camera frame, for a preview.
    pub fn frame(&self) -> Option<CameraFrame> {
        self.shared.lock().ok()?.frame.clone()
    }

    pub fn face_status(&self) -> FaceStatus {
        self.shared.lock().map_or(FaceStatus::Loading, |s| s.status.clone())
    }

    pub fn face_stats(&self) -> FaceStats {
        self.shared.lock().map(|s| s.stats).unwrap_or_default()
    }

    pub fn camera_status(&self) -> CameraStatus {
        self.camera.status()
    }

    pub fn camera_stats(&self) -> CameraStats {
        self.camera.stats()
    }
}

impl Drop for VisionFeed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(
    camera: CameraFeed,
    models_dir: Option<PathBuf>,
    tx: SyncSender<FaceSample>,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
) {
    let mut tracker = models_dir.and_then(|dir| match FaceTracker::load(&dir) {
        Ok(t) => {
            set(&shared, |s| s.status = FaceStatus::Ready);
            Some(t)
        }
        Err(e) => {
            set(&shared, |s| s.status = FaceStatus::Unavailable(e.to_string()));
            None
        }
    });
    let mut window = Instant::now();
    let (mut frames, mut found) = (0u32, 0u32);
    let mut times: Vec<f32> = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        let Some(frame) = camera.latest() else {
            std::thread::sleep(Duration::from_millis(3));
            continue;
        };
        set(&shared, |s| s.frame = Some(frame.clone()));
        let Some(t) = tracker.as_mut() else { continue };
        let face = match t.track(&frame.rgb, frame.width as usize, frame.height as usize) {
            Ok(f) => f,
            Err(e) => {
                set(&shared, |s| s.status = FaceStatus::Unavailable(e.to_string()));
                tracker = None;
                continue;
            }
        };
        frames += 1;
        found += u32::from(face.is_some());
        times.push(t.timing.total_ms());
        let sample = FaceSample { ns: frame.ns, sequence: frame.sequence, face, timing: t.timing };
        if let Err(TrySendError::Disconnected(_)) = tx.try_send(sample) {
            break;
        }
        let elapsed = window.elapsed();
        if elapsed >= Duration::from_secs(1) {
            times.sort_by(f32::total_cmp);
            let stats = FaceStats {
                fps: frames as f32 / elapsed.as_secs_f32(),
                track_ms: times[times.len() / 2],
                found: found as f32 / frames as f32,
            };
            set(&shared, |s| s.stats = stats);
            (frames, found) = (0, 0);
            times.clear();
            window = Instant::now();
        }
    }
}

fn set(shared: &Mutex<Shared>, f: impl FnOnce(&mut Shared)) {
    if let Ok(mut s) = shared.lock() {
        f(&mut s);
    }
}
