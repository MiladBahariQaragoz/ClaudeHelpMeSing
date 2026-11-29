//! The last neutral face recorded with each camera, reused when a session starts without one.
//!
//! A neutral face is recorded per session (P1-20), but singers do not record one every time: a run
//! of Today's plan in a new app launch then had raw face values only. The app saves each recorded
//! neutral face here and, in a later session with the same camera, uses it until a new one is
//! recorded. The session log says so (`setup.neutral_face_saved_at`).
//!
//! ```text
//! ~/.local/share/vocal-coach/neutral-face.json
//! ```

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// File name under the data folder.
pub const FILE: &str = "neutral-face.json";

/// A neutral face as saved for later sessions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedNeutral {
    /// When it was recorded, RFC 3339.
    pub recorded_at: String,
    /// The camera it was recorded with (its name as the app shows it).
    pub camera: String,
    /// Face metric name → value, as in `setup.neutral_face`.
    pub face: BTreeMap<String, f64>,
}

fn path(root: &Path) -> PathBuf {
    root.join(FILE)
}

/// Saves `n` as the latest neutral face (write, then rename).
pub fn save(root: &Path, n: &SavedNeutral) -> std::io::Result<()> {
    std::fs::create_dir_all(root)?;
    let text = serde_json::to_string_pretty(n).map_err(std::io::Error::other)?;
    let tmp = path(root).with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, path(root))
}

/// The saved neutral face for `camera`, if there is one (a missing or unreadable file gives none).
pub fn load(root: &Path, camera: &str) -> Option<SavedNeutral> {
    let text = std::fs::read_to_string(path(root)).ok()?;
    serde_json::from_str::<SavedNeutral>(&text).ok().filter(|n| n.camera == camera)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_for_the_same_camera_only() {
        let dir = std::env::temp_dir().join(format!("vc-neutral-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load(&dir, "Integrated Camera"), None);
        let n = SavedNeutral {
            recorded_at: "2026-11-29T13:12:00+01:00".into(),
            camera: "Integrated Camera".into(),
            face: BTreeMap::from([("mouth_open".to_string(), 0.003), ("brow_raise".to_string(), 0.198)]),
        };
        save(&dir, &n).unwrap();
        assert_eq!(load(&dir, "Integrated Camera"), Some(n));
        assert_eq!(load(&dir, "Logitech BRIO"), None);
        std::fs::write(dir.join(FILE), "{ broken").unwrap();
        assert_eq!(load(&dir, "Integrated Camera"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
