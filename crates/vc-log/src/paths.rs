//! Where the files live: `$XDG_DATA_HOME/vocal-coach/` (default `~/.local/share/vocal-coach/`).

use std::path::PathBuf;

/// The data folder, or `None` without a home directory.
pub fn data_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share")))?;
    Some(base.join("vocal-coach"))
}

/// Folder name of a session: start time (sortable, no colons) and id.
pub fn session_folder(started_at: &jiff::ZonedDateTime, session_id: &str) -> String {
    format!("{}_{session_id}", started_at.strftime("%Y-%m-%dT%H-%M-%S"))
}

/// Base name of a take's files, for example `001_pitch-match`.
pub fn take_base(index: u32, drill_id: &str) -> String {
    format!("{index:03}_{drill_id}")
}
