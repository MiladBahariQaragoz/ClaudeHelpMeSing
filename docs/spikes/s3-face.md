# Spike S3 — webcam face tracking

Date: 2026-11-28. Code: `spikes/s3-face`. Status: **done — pass.**

## Question

Can the laptop webcam + MediaPipe face models (ONNX via `ort`) run in real time, and does mouth opening
track a wide-open "ah"? Pass condition: at least 20 fps at 640×480 on CPU; mouth-open ratio rises
steadily from closed to fully open.

## Pipeline

1. Webcam frame 640×480 (MJPEG → RGB).
2. BlazeFace short-range detector: letterbox to 128×128, values in [−1, 1]; 896 SSD anchors
   (strides 8/16/16/16, fixed size); best score above 0.5; box + 6 keypoints.
3. Square face crop 1.5× the box, rotated so the eyes are level, resampled to 256×256 in [0, 1].
4. Face Mesh V2: 478 landmarks in crop pixels + face-presence logit.
5. Metrics, normalized by the outer-eye-corner distance (rigid, unaffected by jaw and brows):
   `mouth_open` (inner lips 13–14), `mouth_width` (corners 61–291), `jaw_drop` (nose tip 1 – chin 152),
   `brow_raise` (brow 105/334 – upper eyelid 159/386), `eye_open` (eyelids 159–145, 386–374), and head
   roll from the eye line.

## Results so far

Model interfaces (as loaded by `ort` 2.0.0-rc.15 / ONNX Runtime 1.31):

| Model | Input | Outputs |
|---|---|---|
| `face_detector.onnx` | `input` (1, 128, 128, 3) | `regressors` (1, 896, 16), `classificators` (1, 896, 1) |
| `face_landmarks.onnx` | `input_12` (N, 256, 256, 3) | `Identity` (N, 1, 1, 1434) landmarks, `Identity_1` (N, 1, 1, 1) presence, `Identity_2` (N, 1) |

CPU timing (i7-10750H, 2 intra-op threads, 60 runs, including preprocessing):

| Stage | Median |
|---|---|
| Detector | 1.2 ms |
| Face mesh | 6.4 ms |
| Both | ~131 fps |

The compute budget passes easily; the webcam's 30 fps will be the limit. The camera run decides the
real fps (including MJPEG decoding) and whether the metrics behave.

## Camera run (guided, laptop webcam, normal room light)

| Face | mouth_open | jaw_drop | mouth width | brow | eye |
|---|---|---|---|---|---|
| closed | 0.004 | 0.860 | 0.549 | 0.285 | 0.115 |
| small "ah" | 0.080 | 0.897 | 0.542 | 0.302 | 0.100 |
| medium "ah" | 0.194 | 0.959 | 0.527 | 0.303 | 0.095 |
| wide "ah" | 0.254 | 0.925 | 0.478 | 0.266 | 0.090 |
| brows up | 0.008 | 0.876 | 0.563 | 0.314 | 0.117 |
| squint | 0.004 | 0.856 | 0.587 | 0.288 | 0.067 |
| relaxed | 0.009 | 0.858 | 0.580 | 0.284 | 0.101 |

- **30.3 fps** (the webcam's limit), face found in **100%** of 848 frames. Median per frame: capture +
  MJPEG decode 22.8 ms, detector 1.3 ms, mesh 6.5 ms.
- **Mouth opening is monotonic**: closed 0.004 → small 0.080 → medium 0.194 → wide 0.254. **Pass.**
- **Eye squint** is clear (−33% eye opening).
- **Brow raise is weak** with this landmark distance (+11%). Phase 1 should use the blendshape model
  (`browInnerUp`, `browOuterUp*`) for brows, plus per-session neutral calibration.
- **Jaw drop is not monotonic** (wide 0.925 < medium 0.959). Either the head tilts back on a wide
  "ah" (chin lift — itself a tension habit worth tracking via head pitch) or the known Face Mesh weakness
  on very wide mouths. Use `mouth_open` as the primary opening metric, add head pitch, and treat jaw drop
  as secondary until checked on more takes.

## Decision

Face tracking is ready for phase 1: MediaPipe detector + Face Mesh V2 (+ blendshapes for brows) via
`ort`, CPU only, 30 fps. Metrics normalized by eye-corner distance and relative to a neutral face.

## Notes

- `ort` builds an ONNX Runtime environment with telemetry **on by default**; the spike sets
  `with_telemetry(false)`. The app must do the same.
- `ort` downloads prebuilt ONNX Runtime binaries at build time (default `download-binaries` feature).
  Acceptable for development; packaging may prefer a system ONNX Runtime later.
- `nokhwa` (planned camera crate) needs `clang` to build its V4L bindings. The spike reads frames from
  an `ffmpeg` pipe instead, so it runs without `clang`. For the app: install `clang` and use `nokhwa`,
  or keep a small V4L2 reader of our own.
- Face Mesh V2 is known to struggle with very wide-open mouths; the guided run checks exactly that.
