//! `vcoach models fetch | status`: the face model files (`vc_vision::models`).

use std::path::Path;
use vc_vision::models::{FACE_MODELS, ModelProblem, NOTICE, check, sha256_hex, url};

/// Largest file accepted from the network (the biggest model is 5 MB).
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// One line of `models status` / `models fetch` output.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Fetched,
    Missing,
    Damaged,
    Failed(String),
}

/// Checks every model file in `dir`.
pub fn status(dir: &Path) -> Vec<(&'static str, Outcome)> {
    FACE_MODELS
        .iter()
        .map(|f| {
            let o = match check(dir, f) {
                Ok(_) => Outcome::Ok,
                Err(ModelProblem::Missing) => Outcome::Missing,
                Err(ModelProblem::Checksum) => Outcome::Damaged,
                Err(ModelProblem::Unreadable(e)) => Outcome::Failed(e),
            };
            (f.name, o)
        })
        .collect()
}

/// Downloads every model file that is missing or damaged into `dir`, checking the checksum before
/// the file takes its place, then the license notice. `get` downloads one URL.
pub fn fetch(dir: &Path, get: &dyn Fn(&str) -> Result<Vec<u8>, String>) -> Vec<(&'static str, Outcome)> {
    if let Err(e) = std::fs::create_dir_all(dir) {
        return vec![("models folder", Outcome::Failed(e.to_string()))];
    }
    let mut out: Vec<(&'static str, Outcome)> = FACE_MODELS
        .iter()
        .map(|f| {
            if check(dir, f).is_ok() {
                return (f.name, Outcome::Ok);
            }
            let o = match get(&url(f.repo_path)) {
                Ok(bytes) if sha256_hex(&bytes) == f.sha256 => match write(dir, f.name, &bytes) {
                    Ok(()) => Outcome::Fetched,
                    Err(e) => Outcome::Failed(e),
                },
                Ok(_) => Outcome::Failed("checksum does not match the pinned file; not saved".into()),
                Err(e) => Outcome::Failed(e),
            };
            (f.name, o)
        })
        .collect();
    let (repo_path, name) = NOTICE;
    let notice = match get(&url(repo_path)).and_then(|b| write(dir, name, &b)) {
        Ok(()) => Outcome::Fetched,
        Err(e) => Outcome::Failed(e),
    };
    out.push((name, notice));
    out
}

/// Write next to the target, then rename: never a half-written model.
fn write(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let part = dir.join(format!("{name}.part"));
    std::fs::write(&part, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&part, dir.join(name)).map_err(|e| e.to_string())
}

/// HTTPS download with a size limit.
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    let mut resp = ureq::get(url).call().map_err(|e| e.to_string())?;
    resp.body_mut().with_config().limit(MAX_BYTES).read_to_vec().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("vcoach-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn refuses_files_that_do_not_match_the_checksum() {
        let dir = temp("bad");
        let out = fetch(&dir, &|_| Ok(b"not a model".to_vec()));
        assert_eq!(out.len(), 4);
        for (name, o) in &out[..3] {
            assert!(matches!(o, Outcome::Failed(_)), "{name}: {o:?}");
            assert!(!dir.join(name).exists(), "a bad download is not saved");
            assert!(!dir.join(format!("{name}.part")).exists());
        }
        assert_eq!(out[3].1, Outcome::Fetched, "the notice has no checksum");
        assert_eq!(status(&dir).iter().filter(|(_, o)| *o == Outcome::Missing).count(), 3);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keeps_good_files_and_replaces_damaged_ones() {
        let dir = temp("keep");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FACE_MODELS[0].name), b"damaged").unwrap();
        let asked = RefCell::new(Vec::new());
        let out = fetch(&dir, &|u| {
            asked.borrow_mut().push(u.to_string());
            Err("offline".into())
        });
        assert!(asked.borrow().iter().all(|u| u.contains(vc_vision::models::REVISION)));
        assert_eq!(asked.borrow().len(), 4, "every file was asked for");
        assert_eq!(out[0], (FACE_MODELS[0].name, Outcome::Failed("offline".into())));
        assert_eq!(status(&dir)[0].1, Outcome::Damaged, "the damaged file stays until a good one arrives");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
