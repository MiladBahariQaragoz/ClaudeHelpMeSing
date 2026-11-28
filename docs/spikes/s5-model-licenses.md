# Spike S5 — face and pose model sources and licenses

Date: 2026-11-28.

## Question

Which face landmark and detector models can the app download and use legally, from where, under which
license, and with which checksums?

## Findings

Google's MediaPipe Face Landmarker bundle contains three models: the BlazeFace short-range face
detector, the Face Mesh V2 landmark model (478 3-D landmarks) and a blendshape model (52 expression
scores). MediaPipe code and weights are released under Apache-2.0. The official bundle is
`face_landmarker.task` (TFLite), downloadable from Google storage.

The Rust app needs ONNX files for `ort`. The QtMeshEditor project publishes ONNX conversions of exactly
these MediaPipe models on Hugging Face, with Apache-2.0 notices, the conversion script, and a
numerical-parity check against the Python `mediapipe` reference.

## Chosen files

Source: Hugging Face repo `fernandotonon/QtMeshEditor-models`, folder `mocap/`, pinned to revision
`7cd04bae7aa3121f44f98b0fc710f483e3457aa9`. License: Apache-2.0 (see `mocap/NOTICE.txt` in that repo).

| File | Purpose | Size | SHA-256 | Phase |
|---|---|---|---|---|
| `mocap/face/face_detector.onnx` | BlazeFace short-range: input 128×128 RGB in [−1, 1]; 896 anchors, box + 6 keypoints | 418 KB | `02a04d5d37c3558dc4d5274f7f8f0f0f01ac94e46c5ffb2cee82395d47e23181` | 1 |
| `mocap/face/face_landmarks.onnx` | Face Mesh V2: input 256×256 RGB in [0, 1] (rotated face crop); 478 × (x, y, z) + face-presence logit | 4.9 MB | `d16e5a55e6a480284d468ee32469692464049518c311662ab3956681de31e3e9` | 1 |
| `mocap/face/face_blendshapes.onnx` | 52 blendshape scores from a 146-landmark subset | 1.1 MB | `37cf54d3ccf671f8936427437a1a0b627799e16f20439de3cc35aa189ad40c66` | 1 (optional) / 4 |
| `mocap/pose/pose_detector.onnx` | Pose detector (shoulders, upper body) | 11.9 MB | `389df409fbf7f6b163fcc1dfbea307ac30f21b75e6c84d96f5b41c7b732ffde4` | 4 |
| `mocap/pose/pose_landmarks.onnx` | Pose landmarks | 12.8 MB | `528137735df0bf09f491de38d67532f85cf0962d01e8dd28dcf95709c66479d9` | 4 |

The same face files are mirrored in the standalone repos `fernandotonon/QtMeshEditor-blazeface-onnx`
(revision `50f2c66ffbdf84beae8c267df2b49e5c5a5162e9`) and `fernandotonon/QtMeshEditor-facemesh-onnx`
(revision `32714088ed9830a98df6ee653ad406a3b83ef014`), with identical hashes.

## Rules for the app

- Models are never committed. `vcoach models fetch` downloads the pinned revision, checks SHA-256, and
  stores files under `$XDG_DATA_HOME/vocal-coach/models/` together with the Apache-2.0 notice.
- The app shows model sources and licenses on an "About / licenses" screen.
- Hands are not covered by these files; a MediaPipe hand landmarker conversion is a phase-4 question.

## Fallback

If the third-party conversions disappear or fail the parity check on our side: download the official
`face_landmarker.task` from Google
(`https://storage.googleapis.com/mediapipe-models/face_landmarker/face_landmarker/float16/1/face_landmarker.task`,
reachable on 2026-11-28) and convert it with the same public script (`scripts/export-facecap-onnx.py`
in the QtMeshEditor repository), pinning our own hashes.

## Avoid

InsightFace-derived models (for example SCRFD): their weights are for non-commercial research only.
