//! `coach.db`: an SQLite index over the session files, for quick queries across sessions.
//!
//! The JSON files are the source of truth. The index is updated whenever `session.json` is
//! written and can be rebuilt from the files at any time ([`Index::rebuild`]); if it is lost or
//! out of date, nothing is lost. Layout is in `docs/schema/v1.md`.

use crate::schema::{SCHEMA_VERSION, Session, TakeSummary};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::io;
use std::path::{Path, PathBuf};

/// Version of the table layout. A change rebuilds the index from the files.
pub const INDEX_VERSION: u32 = 3;

/// File name of the index, in the data folder.
pub const FILE_NAME: &str = "coach.db";

const TABLES: &str = "
CREATE TABLE schema_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE sessions (
    session_id TEXT PRIMARY KEY,
    folder TEXT NOT NULL,
    started_at TEXT NOT NULL,
    ended_at TEXT,
    app_version TEXT NOT NULL,
    input_name TEXT,
    input_node TEXT,
    input_bluetooth INTEGER,
    output_name TEXT,
    output_node TEXT,
    output_bluetooth INTEGER,
    output_measured_latency_ms REAL,
    noise_floor_dbfs REAL,
    gate_dbfs REAL,
    room_steady INTEGER,
    mic_volume REAL,
    plan_id TEXT,
    take_count INTEGER NOT NULL,
    phonation_seconds REAL NOT NULL
);
CREATE TABLE takes (
    take_id INTEGER PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE CASCADE,
    idx INTEGER NOT NULL,
    drill_id TEXT NOT NULL,
    file TEXT NOT NULL,
    frames_csv TEXT,
    audio_flac TEXT,
    started_s REAL NOT NULL,
    ended_s REAL NOT NULL,
    feedback_level TEXT NOT NULL,
    outcome TEXT NOT NULL,
    target_note TEXT,
    cue_type TEXT,
    cue_id TEXT,
    cue_text TEXT,
    effect_cue_type TEXT,
    effect_cue_id TEXT,
    effect_cue_text TEXT,
    UNIQUE (session_id, idx)
);
CREATE INDEX takes_drill ON takes (drill_id, session_id);
CREATE TABLE take_metrics (
    take_id INTEGER NOT NULL REFERENCES takes(take_id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    value REAL NOT NULL,
    unit TEXT NOT NULL,
    PRIMARY KEY (take_id, name)
);
CREATE TABLE ratings (
    take_id INTEGER PRIMARY KEY REFERENCES takes(take_id) ON DELETE CASCADE,
    effort INTEGER,
    ease INTEGER,
    cue_clicked INTEGER
);
";

/// What a rebuild found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RebuildReport {
    pub sessions: usize,
    pub takes: usize,
    /// Session folders that could not be read (bad JSON, other schema version), with the reason.
    pub skipped: Vec<(PathBuf, String)>,
}

#[derive(Debug)]
pub struct Index {
    conn: Connection,
    root: PathBuf,
}

impl Index {
    /// Opens (or creates) `coach.db` in the data folder `root`. An index from another layout
    /// version is dropped and rebuilt from the session files.
    pub fn open(root: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(root)?;
        let conn = Connection::open(root.join(FILE_NAME)).map_err(io::Error::other)?;
        // Another app window or `vcoach` may hold the file for a moment.
        conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(io::Error::other)?;
        conn.pragma_update(None, "foreign_keys", true).map_err(io::Error::other)?;
        let mut index = Self { conn, root: root.to_path_buf() };
        // No table yet (new file) reads as no version.
        let version: Option<String> = index
            .conn
            .query_row("SELECT value FROM schema_meta WHERE key = 'index_version'", [], |r| r.get(0))
            .optional()
            .unwrap_or(None);
        if version.as_deref() != Some(&INDEX_VERSION.to_string()) {
            index.recreate().map_err(io::Error::other)?;
            index.rebuild()?;
        }
        Ok(index)
    }

    /// The connection, for queries.
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    fn recreate(&mut self) -> rusqlite::Result<()> {
        self.conn.execute_batch(
            "DROP TABLE IF EXISTS ratings; DROP TABLE IF EXISTS take_metrics;
             DROP TABLE IF EXISTS takes; DROP TABLE IF EXISTS sessions;
             DROP TABLE IF EXISTS schema_meta;",
        )?;
        let tx = self.conn.transaction()?;
        tx.execute_batch(TABLES)?;
        tx.execute(
            "INSERT INTO schema_meta (key, value) VALUES ('index_version', ?1), ('schema_version', ?2)",
            params![INDEX_VERSION.to_string(), SCHEMA_VERSION.to_string()],
        )?;
        tx.commit()
    }

    /// Replaces everything indexed for this session with what `session` says. `folder` is the
    /// session folder name under `sessions/`.
    pub fn put_session(&mut self, folder: &str, session: &Session) -> io::Result<()> {
        let tx = self.conn.transaction().map_err(io::Error::other)?;
        insert_session(&tx, folder, session).map_err(io::Error::other)?;
        tx.commit().map_err(io::Error::other)
    }

    /// Empties the index and fills it again from every `sessions/*/session.json`, in one
    /// transaction (readers see either the old or the new index).
    pub fn rebuild(&mut self) -> io::Result<RebuildReport> {
        let mut report = RebuildReport::default();
        let mut found: Vec<(String, Session)> = Vec::new();
        let dirs = std::fs::read_dir(self.root.join("sessions")).into_iter().flatten().flatten();
        for entry in dirs {
            let path = entry.path().join("session.json");
            if !path.is_file() {
                continue;
            }
            match read_session(&path) {
                Ok(s) => found.push((entry.file_name().to_string_lossy().into_owned(), s)),
                Err(e) => report.skipped.push((entry.path(), e)),
            }
        }
        found.sort_by(|a, b| a.0.cmp(&b.0));
        let fill = |conn: &mut Connection| -> rusqlite::Result<()> {
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM sessions", [])?;
            for (folder, s) in &found {
                insert_session(&tx, folder, s)?;
            }
            tx.commit()
        };
        fill(&mut self.conn).map_err(io::Error::other)?;
        report.sessions = found.len();
        report.takes = found.iter().map(|(_, s)| s.takes.len()).sum();
        report.skipped.sort();
        Ok(report)
    }
}

pub(crate) fn read_session(path: &Path) -> Result<Session, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    match v.get("schema_version").and_then(serde_json::Value::as_u64) {
        Some(n) if n == u64::from(SCHEMA_VERSION) => {}
        other => return Err(format!("schema_version {other:?}, expected {SCHEMA_VERSION}")),
    }
    serde_json::from_value(v).map_err(|e| e.to_string())
}

fn insert_session(tx: &Transaction<'_>, folder: &str, s: &Session) -> rusqlite::Result<()> {
    // Cascades to takes, metrics and ratings.
    tx.execute("DELETE FROM sessions WHERE session_id = ?1", [&s.session_id])?;
    let input = s.devices.input.as_ref();
    let output = s.devices.output.as_ref();
    tx.execute(
        "INSERT INTO sessions VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
             ?15, ?16, ?17, ?18, ?19)",
        params![
            s.session_id,
            folder,
            s.started_at,
            s.ended_at,
            s.app_version,
            input.map(|d| &d.name),
            input.map(|d| &d.node),
            input.map(|d| d.bluetooth),
            output.map(|d| &d.name),
            output.map(|d| &d.node),
            output.map(|d| d.bluetooth),
            output.and_then(|d| d.measured_latency_ms),
            s.setup.noise_floor_dbfs,
            s.setup.gate_dbfs,
            s.setup.room_steady,
            s.setup.mic_volume,
            s.plan_id,
            s.takes.len() as i64,
            s.phonation_seconds,
        ],
    )?;
    for t in &s.takes {
        insert_take(tx, &s.session_id, t)?;
    }
    Ok(())
}

fn insert_take(tx: &Transaction<'_>, session_id: &str, t: &TakeSummary) -> rusqlite::Result<()> {
    let cue = t.cue.as_ref();
    let effect = t.cue_in_effect.as_ref();
    let m = &t.summary;
    tx.execute(
        "INSERT INTO takes (session_id, idx, drill_id, file, frames_csv, audio_flac, started_s, ended_s,
             feedback_level, outcome, target_note, cue_type, cue_id, cue_text, effect_cue_type,
             effect_cue_id, effect_cue_text)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            session_id,
            t.index,
            t.drill_id,
            t.file,
            t.frames_csv,
            t.audio_flac,
            t.started_s,
            t.ended_s,
            t.feedback_level,
            m.outcome,
            m.target_note,
            cue.map(|c| &c.kind),
            cue.and_then(|c| c.id.as_ref()),
            cue.map(|c| &c.text),
            effect.map(|c| &c.kind),
            effect.and_then(|c| c.id.as_ref()),
            effect.map(|c| &c.text),
        ],
    )?;
    let take_id = tx.last_insert_rowid();
    let metrics = [
        ("target_hz", m.target_hz, "Hz"),
        ("cents_error", m.cents_error, "cents"),
        ("tolerance_cents", Some(m.tolerance_cents), "cents"),
        ("notes", Some(f64::from(m.notes)), "count"),
        ("median_abs_cents", m.median_abs_cents, "cents"),
        ("within_tolerance_pct", m.within_tolerance_pct, "%"),
        ("steadiness_cents", m.steadiness_cents, "cents"),
        ("onset_cents", m.onset_cents, "cents"),
        ("phonation_s", Some(m.phonation_s), "s"),
        ("face_found_pct", m.face_found_pct, "%"),
        ("mouth_open_median", m.mouth_open_median, "ratio"),
        ("brow_raise_vs_pitch_r", m.brow_raise_vs_pitch_r, "r"),
        ("mouth_open_vs_pitch_r", m.mouth_open_vs_pitch_r, "r"),
        ("head_pitch_vs_pitch_r", m.head_pitch_vs_pitch_r, "r"),
        ("notes_expected", m.notes_expected.map(f64::from), "count"),
        ("notes_hit", m.notes_hit.map(f64::from), "count"),
        ("range_low_midi", m.range_low_midi, "midi"),
        ("range_high_midi", m.range_high_midi, "midi"),
        ("breaks", m.breaks.map(f64::from), "count"),
        ("cpps_db", m.cpps_db, "dB"),
        ("spr_db", m.spr_db, "dB"),
        ("h1_h2_db", m.h1_h2_db, "dB"),
        ("f1_hz", m.f1_hz, "Hz"),
        ("f2_hz", m.f2_hz, "Hz"),
        ("vtl_cm", m.vtl_cm, "cm"),
        ("vibrato_rate_hz", m.vibrato_rate_hz, "Hz"),
        ("vibrato_extent_cents", m.vibrato_extent_cents, "cents"),
        ("onset_rise_ms", m.onset_rise_ms, "ms"),
        ("loudness_slope_db_per_s", m.loudness_slope_db_per_s, "dB/s"),
        ("held_s", m.held_s, "s"),
        ("swell_db", m.swell_db, "dB"),
        ("cents_per_10db", m.cents_per_10db, "cents"),
        ("vowel_space_hz2", m.vowel_space_hz2, "Hz2"),
    ];
    let mut put = tx.prepare_cached("INSERT INTO take_metrics VALUES (?1, ?2, ?3, ?4)")?;
    for (name, value, unit) in metrics {
        if let Some(v) = value {
            put.execute(params![take_id, name, v, unit])?;
        }
    }
    if let Some(r) = &t.ratings {
        tx.execute(
            "INSERT INTO ratings VALUES (?1, ?2, ?3, ?4)",
            params![take_id, r.effort, r.ease, r.cue_clicked],
        )?;
    }
    Ok(())
}
