//! Self-model takes (P1-24, research 14.15): the singer's own good takes, saved so a later take can
//! use them as the target. Imitating your own good version is a target that is always reachable.
//!
//! ```text
//! ~/.local/share/vocal-coach/self-models/
//!   <id>.json   what was sung, and where it came from
//!   <id>.flac   the held note, raw mic audio (mono, 24-bit)
//! ```

use crate::schema::{Pitch, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// Folder of the models, in the data folder.
pub const DIR: &str = "self-models";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SelfModel {
    pub schema_version: u32,
    /// `<session folder>_<take index>`, for example `2026-12-03T19-05-12_a1b2c3_004`.
    pub id: String,
    pub drill_id: String,
    /// The note that was sung (median of the held note).
    pub pitch: Pitch,
    /// What the take asked for.
    pub target: Pitch,
    /// Cents from the target when it was sung.
    pub cents_error: Option<f64>,
    pub duration_s: f64,
    pub created_at: String,
    pub session_id: String,
    pub take_index: u32,
    /// Audio file name, in the models folder.
    pub audio: String,
}

pub fn dir(root: &Path) -> PathBuf {
    root.join(DIR)
}

/// Saves a model: its audio (FLAC) and description. Overwrites a model with the same id.
pub fn save(root: &Path, model: &SelfModel, samples: &[f32], sample_rate: u32) -> io::Result<()> {
    let d = dir(root);
    std::fs::create_dir_all(&d)?;
    let bytes = crate::flac::encode(samples, sample_rate).map_err(io::Error::other)?;
    write_atomic(&d.join(&model.audio), &bytes)?;
    let mut json = serde_json::to_vec_pretty(model).map_err(io::Error::other)?;
    json.push(b'\n');
    write_atomic(&d.join(format!("{}.json", model.id)), &json)
}

/// All readable models, newest first; files that do not parse or have another schema version are
/// left out.
pub fn list(root: &Path) -> Vec<SelfModel> {
    let Ok(entries) = std::fs::read_dir(dir(root)) else { return Vec::new() };
    let mut out: Vec<SelfModel> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| serde_json::from_slice::<SelfModel>(&std::fs::read(p).ok()?).ok())
        .filter(|m| m.schema_version == SCHEMA_VERSION && dir(root).join(&m.audio).is_file())
        .collect();
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.id.cmp(&a.id)));
    out
}

/// The model's audio as `f32` samples, and its sample rate.
pub fn load_audio(root: &Path, model: &SelfModel) -> io::Result<(Vec<f32>, u32)> {
    let mut reader = claxon::FlacReader::open(dir(root).join(&model.audio)).map_err(io::Error::other)?;
    let info = reader.streaminfo();
    let full = (1i64 << (info.bits_per_sample - 1)) as f32 - 1.0;
    let samples = reader.samples().map(|s| s.map(|v| v as f32 / full)).collect::<Result<Vec<f32>, _>>();
    Ok((samples.map_err(io::Error::other)?, info.sample_rate))
}

/// Removes a model's files.
pub fn delete(root: &Path, model: &SelfModel) -> io::Result<()> {
    let d = dir(root);
    std::fs::remove_file(d.join(&model.audio))?;
    std::fs::remove_file(d.join(format!("{}.json", model.id)))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pitch(note: &str, midi: f64) -> Pitch {
        Pitch { note: note.into(), hz: 440.0 * 2f64.powf((midi - 69.0) / 12.0), midi }
    }

    pub(crate) fn model(id: &str, created_at: &str) -> SelfModel {
        SelfModel {
            schema_version: SCHEMA_VERSION,
            id: id.into(),
            drill_id: "pitch-match".into(),
            pitch: pitch("A2", 45.08),
            target: pitch("A2", 45.0),
            cents_error: Some(8.0),
            duration_s: 1.0,
            created_at: created_at.into(),
            session_id: "a1b2c3".into(),
            take_index: 4,
            audio: format!("{id}.flac"),
        }
    }

    #[test]
    fn models_round_trip_newest_first() {
        let root = std::env::temp_dir().join(format!("vc-log-models-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let audio: Vec<f32> =
            (0..48_000).map(|i| 0.3 * (i as f32 * 110.0 * std::f32::consts::TAU / 48_000.0).sin()).collect();
        let old = model("s1_001", "2026-12-01T10:00:00+01:00");
        let new = model("s2_003", "2026-12-03T10:00:00+01:00");
        save(&root, &old, &audio, 48_000).unwrap();
        save(&root, &new, &audio, 48_000).unwrap();
        std::fs::write(dir(&root).join("junk.json"), "{").unwrap();
        let all = list(&root);
        assert_eq!(all.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["s2_003", "s1_001"]);
        let (back, sr) = load_audio(&root, &all[0]).unwrap();
        assert_eq!((back.len(), sr), (audio.len(), 48_000));
        assert!(back.iter().zip(&audio).all(|(a, b)| (a - b).abs() < 1e-5));
        delete(&root, &old).unwrap();
        assert_eq!(list(&root).len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}
