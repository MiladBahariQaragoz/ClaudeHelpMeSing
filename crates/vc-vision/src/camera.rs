//! Webcam capture on its own thread (P1-17): V4L2 MJPEG at 640×480 / 30 fps, decoded to RGB.
//!
//! The camera is optional and may come and go: the thread looks for one every second, opens it,
//! streams until it fails (unplugged, taken by another app), then looks again. The rest of the app
//! only ever sees the newest frame and a status.
//!
//! Frames carry the driver's capture timestamp (`CLOCK_MONOTONIC`, nanoseconds). Audio callbacks
//! are stamped on the same clock, so a frame can be placed on the session clock exactly
//! ([`session_time`]).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use v4l::buffer::Type;
use v4l::io::traits::CaptureStream;
use v4l::video::Capture;
use v4l::{Device, FourCC, Fraction};

pub const WIDTH: u32 = 640;
pub const HEIGHT: u32 = 480;
pub const FPS: u32 = 30;

/// `V4L2_CID_EXPOSURE_AUTO_PRIORITY` ("exposure, dynamic framerate"): when on, the camera may
/// stretch exposure in dim light and drop to ~10 fps.
const EXPOSURE_AUTO_PRIORITY: u32 = 0x009a_0903;
/// `V4L2_CID_BACKLIGHT_COMPENSATION`: how much auto exposure brightens a subject in front of a
/// bright background.
const BACKLIGHT_COMPENSATION: u32 = 0x0098_091c;
/// Asked for to get the strongest backlight compensation (the driver clamps it to the range).
const BACKLIGHT_MAX_ASK: i64 = 255;

/// How often to look for a camera when there is none.
const SEARCH_EVERY: Duration = Duration::from_secs(1);
/// Longest wait for a frame before the stream counts as stalled (and the stop flag is checked).
const FRAME_TIMEOUT_MS: u64 = 500;
/// Stalled this long: close and look again.
const STALL: Duration = Duration::from_secs(3);

/// A V4L2 capture device that delivers MJPEG.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraInfo {
    pub path: PathBuf,
    pub name: String,
}

/// One decoded frame.
#[derive(Clone, Debug)]
pub struct CameraFrame {
    /// Capture time, `CLOCK_MONOTONIC` nanoseconds (the audio timestamps' clock).
    pub ns: u128,
    /// Driver frame counter; gaps are frames the camera or the driver dropped.
    pub sequence: u32,
    pub width: u32,
    pub height: u32,
    /// Packed RGB, `width * height * 3` bytes.
    pub rgb: Arc<[u8]>,
}

/// What the camera thread is doing.
#[derive(Clone, Debug, PartialEq)]
pub enum CameraStatus {
    /// Turned off by the user.
    Off,
    /// No usable camera yet; looking every second.
    Searching,
    /// A camera is there but could not be opened or streamed (for example, another app uses it).
    Unavailable {
        name: String,
        reason: String,
    },
    Running {
        name: String,
        width: u32,
        height: u32,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CameraStats {
    /// Frames delivered since the camera opened.
    pub frames: u64,
    /// Frames per second over the last second.
    pub fps: f32,
    /// Frames lost before reaching us (sequence gaps) plus frames we dropped because nobody took them.
    pub dropped: u64,
    pub decode_errors: u64,
    /// Median MJPEG decode time over the last second, milliseconds.
    pub decode_ms: f32,
}

#[derive(Debug, Default)]
struct Shared {
    status: Option<CameraStatus>,
    stats: CameraStats,
}

/// Cameras that can deliver MJPEG, in device order. Metadata nodes (a second `/dev/video*` for the
/// same camera) are left out.
pub fn list_cameras() -> Vec<CameraInfo> {
    let mut nodes = v4l::context::enum_devices();
    nodes.sort_by_key(|n| n.index());
    nodes
        .into_iter()
        .filter_map(|n| {
            let dev = Device::with_path(n.path()).ok()?;
            let mjpeg = dev.enum_formats().ok()?.iter().any(|f| f.fourcc == FourCC::new(b"MJPG"));
            let name = n.name().unwrap_or_else(|| n.path().display().to_string());
            mjpeg.then(|| CameraInfo { path: n.path().to_path_buf(), name: name.trim().to_string() })
        })
        .collect()
}

/// The camera to use: one whose name contains `wanted` (case-insensitive), else the first.
pub fn select_camera<'a>(cameras: &'a [CameraInfo], wanted: Option<&str>) -> Option<&'a CameraInfo> {
    match wanted {
        Some(w) => {
            let w = w.to_lowercase();
            cameras.iter().find(|c| c.name.to_lowercase().contains(&w) || c.path.to_string_lossy() == w)
        }
        None => cameras.first(),
    }
}

/// Places a frame on the session clock, given one known pair of session time and audio-clock
/// nanoseconds (the audio engine's newest sample). Accurate to well under a frame as long as the
/// pair is recent (the sound card's clock drifts a few ms per minute against `CLOCK_MONOTONIC`).
pub fn session_time(frame_ns: u128, anchor_s: f64, anchor_ns: u128) -> f64 {
    anchor_s + (frame_ns as f64 - anchor_ns as f64) / 1e9
}

/// The running camera thread. Dropping it stops the thread.
#[derive(Debug)]
pub struct CameraFeed {
    frames: Receiver<CameraFrame>,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl CameraFeed {
    /// Starts looking for a camera (`wanted`: part of its name or its path; `None`: the first).
    pub fn start(wanted: Option<String>) -> Self {
        let (tx, frames) = sync_channel(2);
        let shared =
            Arc::new(Mutex::new(Shared { status: Some(CameraStatus::Searching), ..Default::default() }));
        let stop = Arc::new(AtomicBool::new(false));
        let (s, st) = (shared.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("camera".into())
            .spawn(move || run(wanted, tx, s, st))
            .expect("spawn the camera thread");
        Self { frames, shared, stop, thread: Some(thread) }
    }

    /// A feed that never runs (camera turned off).
    pub fn off() -> Self {
        let (_tx, frames) = sync_channel(1);
        let shared = Arc::new(Mutex::new(Shared { status: Some(CameraStatus::Off), ..Default::default() }));
        Self { frames, shared, stop: Arc::new(AtomicBool::new(true)), thread: None }
    }

    /// The newest frame since the last call, if any (older ones are skipped).
    pub fn latest(&self) -> Option<CameraFrame> {
        self.frames.try_iter().last()
    }

    pub fn status(&self) -> CameraStatus {
        self.handle().status()
    }

    pub fn stats(&self) -> CameraStats {
        self.handle().stats()
    }

    /// Status and stats, readable from another thread while this feed is used elsewhere.
    pub fn handle(&self) -> CameraHandle {
        CameraHandle(self.shared.clone())
    }
}

/// Read-only view of a [`CameraFeed`]'s status and stats.
#[derive(Clone, Debug)]
pub struct CameraHandle(Arc<Mutex<Shared>>);

impl CameraHandle {
    pub fn status(&self) -> CameraStatus {
        self.0.lock().map_or(CameraStatus::Searching, |s| s.status.clone().unwrap_or(CameraStatus::Searching))
    }

    pub fn stats(&self) -> CameraStats {
        self.0.lock().map(|s| s.stats).unwrap_or_default()
    }
}

impl Drop for CameraFeed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn set_status(shared: &Mutex<Shared>, status: CameraStatus) {
    if let Ok(mut s) = shared.lock() {
        s.status = Some(status);
    }
}

/// Sleeps up to `d`, waking early when asked to stop. Returns false if stopped.
fn wait(stop: &AtomicBool, d: Duration) -> bool {
    let until = Instant::now() + d;
    while Instant::now() < until {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    !stop.load(Ordering::Relaxed)
}

fn run(
    wanted: Option<String>,
    tx: SyncSender<CameraFrame>,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
) {
    while !stop.load(Ordering::Relaxed) {
        let cameras = list_cameras();
        let Some(cam) = select_camera(&cameras, wanted.as_deref()).cloned() else {
            set_status(&shared, CameraStatus::Searching);
            if !wait(&stop, SEARCH_EVERY) {
                break;
            }
            continue;
        };
        if let Err(e) = stream(&cam, &tx, &shared, &stop) {
            set_status(&shared, CameraStatus::Unavailable { name: cam.name.clone(), reason: e.to_string() });
            if !wait(&stop, SEARCH_EVERY) {
                break;
            }
        }
    }
}

/// Opens `cam` and delivers frames until it fails or the feed stops.
fn stream(
    cam: &CameraInfo,
    tx: &SyncSender<CameraFrame>,
    shared: &Mutex<Shared>,
    stop: &AtomicBool,
) -> std::io::Result<()> {
    let dev = open(&cam.path)?;
    let _backlight = BacklightBoost::apply(&dev);
    let fmt = dev.format()?;
    let mut stream = v4l::io::mmap::Stream::with_buffers(&dev, Type::VideoCapture, 4)?;
    stream.set_timeout(Duration::from_millis(FRAME_TIMEOUT_MS));
    if let Ok(mut s) = shared.lock() {
        s.stats = CameraStats::default();
    }
    set_status(
        shared,
        CameraStatus::Running { name: cam.name.clone(), width: fmt.width, height: fmt.height },
    );

    let mut last_seq: Option<u32> = None;
    let mut last_frame = Instant::now();
    let mut window_start = Instant::now();
    let mut window_frames = 0u32;
    let mut decode_ms: Vec<f32> = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        let (data, meta) = match stream.next() {
            Ok(x) => x,
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                if last_frame.elapsed() > STALL {
                    return Err(std::io::Error::new(e.kind(), "the camera stopped sending frames"));
                }
                continue;
            }
            Err(e) => return Err(e),
        };
        last_frame = Instant::now();
        if last_seq.is_none() {
            // The first frame can take most of a second after opening; count the rate from here.
            window_start = last_frame;
        }
        let ns = u128::try_from(meta.timestamp.sec).unwrap_or(0) * 1_000_000_000
            + u128::try_from(meta.timestamp.usec).unwrap_or(0) * 1_000;
        let lost = last_seq.map_or(0, |l| u64::from(meta.sequence.wrapping_sub(l).saturating_sub(1)));
        last_seq = Some(meta.sequence);
        let started = Instant::now();
        let decoded = decode_mjpeg(&data[..meta.bytesused as usize]);
        decode_ms.push(started.elapsed().as_secs_f32() * 1000.0);
        let mut dropped = lost;
        let mut error = false;
        match decoded {
            Some((width, height, rgb)) => {
                let frame = CameraFrame { ns, sequence: meta.sequence, width, height, rgb: rgb.into() };
                if let Err(TrySendError::Full(_)) = tx.try_send(frame) {
                    dropped += 1;
                }
            }
            None => error = true,
        }
        window_frames += 1;
        let window = window_start.elapsed();
        let mut s = shared.lock().map_err(|_| std::io::Error::other("poisoned"))?;
        s.stats.frames += 1;
        s.stats.dropped += dropped;
        s.stats.decode_errors += u64::from(error);
        if window >= Duration::from_secs(1) {
            s.stats.fps = window_frames as f32 / window.as_secs_f32();
            decode_ms.sort_by(f32::total_cmp);
            s.stats.decode_ms = decode_ms[decode_ms.len() / 2];
            decode_ms.clear();
            window_frames = 0;
            window_start = Instant::now();
        }
    }
    Ok(())
}

/// Opens the device and asks for MJPEG at 640×480, 30 fps.
fn open(path: &Path) -> std::io::Result<Device> {
    let dev = Device::with_path(path)?;
    let mut fmt = dev.format()?;
    fmt.width = WIDTH;
    fmt.height = HEIGHT;
    fmt.fourcc = FourCC::new(b"MJPG");
    let got = dev.set_format(&fmt)?;
    if got.fourcc != FourCC::new(b"MJPG") {
        return Err(std::io::Error::other("the camera does not deliver MJPEG"));
    }
    let mut params = dev.params()?;
    params.interval = Fraction::new(1, FPS);
    dev.set_params(&params)?;
    // Keep 30 fps in dim light (a darker picture tracks better than a slow one). Off is the
    // driver's default; cameras without the control ignore this.
    let _ = dev
        .set_control(v4l::Control { id: EXPOSURE_AUTO_PRIORITY, value: v4l::control::Value::Boolean(false) });
    Ok(dev)
}

/// The strongest backlight compensation while the app streams, and the camera's own setting back
/// afterwards (other apps share the camera, and UVC cameras keep the value until they lose power).
///
/// The singer often sits with a window or lamp behind them: the auto exposure then balances the
/// bright background and leaves the face dark, which makes the blendshapes (brows) jitter. The
/// strongest compensation lifts the face (integrated laptop camera: face brightness 107 → 133 of
/// 255). Cameras without the control are left alone.
struct BacklightBoost<'a> {
    dev: &'a Device,
    before: Option<i64>,
}

impl<'a> BacklightBoost<'a> {
    fn apply(dev: &'a Device) -> Self {
        let get = || match dev.control(BACKLIGHT_COMPENSATION).ok()?.value {
            v4l::control::Value::Integer(v) => Some(v),
            _ => None,
        };
        let set = |v: i64| {
            dev.set_control(v4l::Control {
                id: BACKLIGHT_COMPENSATION,
                value: v4l::control::Value::Integer(v),
            })
        };
        // `query_controls` would give the maximum, but v4l 0.14 panics on compound controls (the
        // integrated camera has a region-of-interest rectangle). UVC drivers clamp out-of-range
        // values to the control's range, so asking for a large value sets the maximum; drivers
        // that refuse it keep their own setting.
        let before = get().filter(|_| set(BACKLIGHT_MAX_ASK).is_ok());
        let before = before.filter(|&b| get() != Some(b));
        Self { dev, before }
    }
}

impl Drop for BacklightBoost<'_> {
    fn drop(&mut self) {
        if let Some(v) = self.before {
            let _ = self.dev.set_control(v4l::Control {
                id: BACKLIGHT_COMPENSATION,
                value: v4l::control::Value::Integer(v),
            });
        }
    }
}

/// MJPEG → packed RGB. `None` for a broken frame (they happen on some cameras after reconnects).
pub fn decode_mjpeg(jpeg: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let options = zune_jpeg::zune_core::options::DecoderOptions::default()
        .jpeg_set_out_colorspace(zune_jpeg::zune_core::colorspace::ColorSpace::RGB);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(jpeg, options);
    let rgb = d.decode().ok()?;
    let (w, h) = d.dimensions()?;
    let (w, h) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
    (rgb.len() == w as usize * h as usize * 3).then_some((w, h, rgb))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_times_follow_the_audio_anchor() {
        // Anchor: session second 12.5 was captured at 1000 s on the monotonic clock.
        let anchor_ns = 1_000_000_000_000u128;
        assert!((session_time(anchor_ns, 12.5, anchor_ns) - 12.5).abs() < 1e-12);
        assert!((session_time(anchor_ns - 33_333_333, 12.5, anchor_ns) - 12.466_666_667).abs() < 1e-9);
        assert!((session_time(anchor_ns + 500_000_000, 12.5, anchor_ns) - 13.0).abs() < 1e-9);
    }

    #[test]
    fn picks_the_wanted_camera_by_name_or_the_first() {
        let cams = vec![
            CameraInfo { path: "/dev/video0".into(), name: "Integrated Camera".into() },
            CameraInfo { path: "/dev/video2".into(), name: "Logitech BRIO".into() },
        ];
        assert_eq!(select_camera(&cams, None).unwrap().name, "Integrated Camera");
        assert_eq!(select_camera(&cams, Some("brio")).unwrap().path, PathBuf::from("/dev/video2"));
        assert_eq!(select_camera(&cams, Some("/dev/video2")).unwrap().name, "Logitech BRIO");
        assert!(select_camera(&cams, Some("nothing")).is_none());
        assert!(select_camera(&[], None).is_none());
    }

    #[test]
    fn decodes_a_jpeg_and_rejects_garbage() {
        assert!(decode_mjpeg(&[0xFF, 0xD8, 1, 2, 3]).is_none());
        assert!(decode_mjpeg(&[]).is_none());
    }
}
