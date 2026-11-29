//! The face model files: where they come from, their checksums, and where they live.
//!
//! MediaPipe Face Landmarker models (Apache-2.0), as ONNX conversions pinned to one revision of
//! `fernandotonon/QtMeshEditor-models` on Hugging Face (spike S5, `docs/spikes/s5-model-licenses.md`).
//! Models are never committed: `vcoach models fetch` downloads them into
//! `$XDG_DATA_HOME/vocal-coach/models/`, and the app checks every checksum before loading.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const REPO: &str = "fernandotonon/QtMeshEditor-models";
pub const REVISION: &str = "7cd04bae7aa3121f44f98b0fc710f483e3457aa9";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelFile {
    /// File name in the models folder.
    pub name: &'static str,
    /// Path inside the repository.
    pub repo_path: &'static str,
    pub sha256: &'static str,
}

/// Face detector (BlazeFace short range), Face Mesh V2 landmarks, and blendshapes.
pub const FACE_MODELS: [ModelFile; 3] = [
    ModelFile {
        name: "face_detector.onnx",
        repo_path: "mocap/face/face_detector.onnx",
        sha256: "02a04d5d37c3558dc4d5274f7f8f0f0f01ac94e46c5ffb2cee82395d47e23181",
    },
    ModelFile {
        name: "face_landmarks.onnx",
        repo_path: "mocap/face/face_landmarks.onnx",
        sha256: "d16e5a55e6a480284d468ee32469692464049518c311662ab3956681de31e3e9",
    },
    ModelFile {
        name: "face_blendshapes.onnx",
        repo_path: "mocap/face/face_blendshapes.onnx",
        sha256: "37cf54d3ccf671f8936427437a1a0b627799e16f20439de3cc35aa189ad40c66",
    },
];

/// The Apache-2.0 notice that comes with the models; stored next to them.
pub const NOTICE: (&str, &str) = ("mocap/NOTICE.txt", "NOTICE-mediapipe.txt");

/// Download URL of a file in the pinned revision.
pub fn url(repo_path: &str) -> String {
    format!("https://huggingface.co/{REPO}/resolve/{REVISION}/{repo_path}")
}

/// The models folder inside the data folder (`$XDG_DATA_HOME/vocal-coach`).
pub fn models_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("models")
}

/// SHA-256 of `bytes` as lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Why a model file cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelProblem {
    Missing,
    /// The file is there but its checksum differs (damaged, or another version).
    Checksum,
    Unreadable(String),
}

/// Checks one file in `dir`: present and with the pinned checksum.
pub fn check(dir: &Path, file: &ModelFile) -> Result<Vec<u8>, ModelProblem> {
    let path = dir.join(file.name);
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(ModelProblem::Missing),
        Err(e) => return Err(ModelProblem::Unreadable(e.to_string())),
    };
    if sha256_hex(&bytes) == file.sha256 { Ok(bytes) } else { Err(ModelProblem::Checksum) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_presence_and_checksum() {
        let dir = std::env::temp_dir().join(format!("vc-vision-models-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = ModelFile { name: "x.onnx", repo_path: "x", sha256: "" };
        assert_eq!(check(&dir, &file), Err(ModelProblem::Missing));
        std::fs::write(dir.join("x.onnx"), b"abc").unwrap();
        assert_eq!(check(&dir, &file), Err(ModelProblem::Checksum));
        // SHA-256 of "abc".
        let ok =
            ModelFile { sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", ..file };
        assert_eq!(check(&dir, &ok), Ok(b"abc".to_vec()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn urls_are_pinned_to_the_revision() {
        assert_eq!(
            url(FACE_MODELS[0].repo_path),
            format!("https://huggingface.co/{REPO}/resolve/{REVISION}/mocap/face/face_detector.onnx")
        );
    }
}
