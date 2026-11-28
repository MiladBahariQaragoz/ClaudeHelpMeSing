#!/usr/bin/env bash
# Downloads the pinned MediaPipe face models (Apache-2.0) used by spike S3.
# See docs/spikes/s5-model-licenses.md for provenance.
set -euo pipefail
REV=7cd04bae7aa3121f44f98b0fc710f483e3457aa9
BASE="https://huggingface.co/fernandotonon/QtMeshEditor-models/resolve/$REV"
DEST="${XDG_DATA_HOME:-$HOME/.local/share}/vocal-coach/models"
mkdir -p "$DEST"
fetch() {
  local path=$1 sha=$2 out="$DEST/$(basename "$1")"
  if [[ -f $out ]] && echo "$sha  $out" | sha256sum -c --quiet 2>/dev/null; then
    echo "ok      $out"; return
  fi
  curl -fsSL "$BASE/$path" -o "$out.part"
  echo "$sha  $out.part" | sha256sum -c --quiet
  mv "$out.part" "$out"
  echo "fetched $out"
}
fetch mocap/face/face_detector.onnx    02a04d5d37c3558dc4d5274f7f8f0f0f01ac94e46c5ffb2cee82395d47e23181
fetch mocap/face/face_landmarks.onnx   d16e5a55e6a480284d468ee32469692464049518c311662ab3956681de31e3e9
fetch mocap/face/face_blendshapes.onnx 37cf54d3ccf671f8936427437a1a0b627799e16f20439de3cc35aa189ad40c66
curl -fsSL "$BASE/mocap/NOTICE.txt" -o "$DEST/NOTICE-mediapipe.txt"
