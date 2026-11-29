//! The `coach.db` index: its rows must say what the JSON files say, and rebuilding it from the files
//! must give the same index.

mod common;

use common::{at, take, temp_root};
use rusqlite::types::Value as Sql;
use serde_json::Value;
use std::path::Path;
use vc_log::*;

/// Writes two sessions: one with two takes (the second rated, with a missed target and no scored
/// note), one with a single take that never closed (no end time).
fn write_sessions(root: &Path) {
    let mut log = SessionLog::new(
        root.to_path_buf(),
        "a1b2c3",
        &at("2026-12-03T19:05:12+01:00[+01:00]"),
        "0.1.0",
        48_000,
    );
    log.update(|s| {
        s.devices.input = Some(InputDevice {
            name: "Built-in Audio Analog Stereo".into(),
            node: "alsa_input.pci-0000_00_1f.3.analog-stereo".into(),
            sample_rate: 48_000,
            bluetooth: false,
        });
        s.setup.noise_floor_dbfs = Some(-37.0);
        s.setup.room_steady = Some(false);
    })
    .unwrap();
    log.write_take(take(1), None).unwrap();
    let mut miss = take(2);
    miss.summary.summary.outcome = "no-steady-note".into();
    miss.summary.summary.cents_error = None;
    miss.summary.summary.notes = 0;
    miss.summary.summary.median_abs_cents = None;
    miss.summary.summary.within_tolerance_pct = None;
    miss.summary.summary.steadiness_cents = None;
    miss.summary.summary.onset_cents = None;
    miss.summary.cue = None;
    miss.summary.ratings = Some(Ratings { effort: Some(6), ease: None, cue_clicked: Some(1) });
    log.write_take(miss, None).unwrap();
    log.finish(&at("2026-12-03T19:21:40+01:00[+01:00]")).unwrap();

    let mut log = SessionLog::new(
        root.to_path_buf(),
        "d4e5f6",
        &at("2026-12-04T08:00:00+01:00[+01:00]"),
        "0.1.0",
        48_000,
    );
    log.write_take(take(1), None).unwrap();
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// SQL value as JSON, for comparing with the files (SQLite stores booleans as 0/1).
fn as_json(v: Sql, bool_column: bool) -> Value {
    match v {
        Sql::Null => Value::Null,
        Sql::Integer(i) if bool_column => Value::Bool(i != 0),
        Sql::Integer(i) => Value::from(i),
        Sql::Real(f) => Value::from(f),
        Sql::Text(s) => Value::from(s),
        Sql::Blob(_) => panic!("no blobs in the index"),
    }
}

/// One row as column name → JSON value.
fn row(
    conn: &rusqlite::Connection,
    sql: &str,
    args: impl rusqlite::Params,
) -> serde_json::Map<String, Value> {
    let mut stmt = conn.prepare(sql).unwrap();
    let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    stmt.query_row(args, |r| {
        Ok(names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let bool_column = n.ends_with("bluetooth") || n == "room_steady";
                (n.clone(), as_json(r.get(i).unwrap(), bool_column))
            })
            .collect())
    })
    .unwrap()
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64()
}

/// Every table, in a fixed order and without the internal take ids.
fn dump(conn: &rusqlite::Connection) -> Vec<String> {
    let queries = [
        "SELECT * FROM schema_meta ORDER BY key",
        "SELECT * FROM sessions ORDER BY session_id",
        "SELECT session_id, idx, drill_id, file, frames_csv, audio_flac, started_s, ended_s, feedback_level,
             outcome, target_note, cue_type, cue_id, cue_text FROM takes ORDER BY session_id, idx",
        "SELECT t.session_id, t.idx, m.name, m.value, m.unit FROM take_metrics m JOIN takes t USING (take_id)
             ORDER BY t.session_id, t.idx, m.name",
        "SELECT t.session_id, t.idx, r.effort, r.ease, r.cue_clicked FROM ratings r JOIN takes t USING (take_id)
             ORDER BY t.session_id, t.idx",
    ];
    let mut out = Vec::new();
    for q in queries {
        let mut stmt = conn.prepare(q).unwrap();
        let n = stmt.column_count();
        let rows = stmt
            .query_map([], |r| {
                Ok((0..n).map(|i| format!("{:?}", r.get::<_, Sql>(i).unwrap())).collect::<Vec<_>>())
            })
            .unwrap();
        out.extend(rows.map(|r| r.unwrap().join(" | ")));
        out.push(String::new());
    }
    out
}

#[test]
fn index_rows_match_the_json_files() {
    let root = temp_root("index-match");
    write_sessions(&root);
    let index = Index::open(&root).unwrap();
    let conn = index.conn();

    let mut sessions = 0;
    for entry in std::fs::read_dir(root.join("sessions")).unwrap() {
        let dir = entry.unwrap().path();
        let json = read_json(&dir.join("session.json"));
        let id = json["session_id"].as_str().unwrap();
        let s = row(conn, "SELECT * FROM sessions WHERE session_id = ?1", [id]);
        sessions += 1;

        // Session columns against the JSON keys they come from.
        let devices = &json["devices"];
        let pairs: [(&str, &Value); 18] = [
            ("folder", &Value::from(dir.file_name().unwrap().to_str().unwrap())),
            ("started_at", &json["started_at"]),
            ("ended_at", &json["ended_at"]),
            ("app_version", &json["app_version"]),
            ("input_name", &devices["input"]["name"]),
            ("input_node", &devices["input"]["node"]),
            ("input_bluetooth", &devices["input"]["bluetooth"]),
            ("output_name", &devices["output"]["name"]),
            ("output_node", &devices["output"]["node"]),
            ("output_bluetooth", &devices["output"]["bluetooth"]),
            ("output_measured_latency_ms", &devices["output"]["measured_latency_ms"]),
            ("noise_floor_dbfs", &json["setup"]["noise_floor_dbfs"]),
            ("gate_dbfs", &json["setup"]["gate_dbfs"]),
            ("room_steady", &json["setup"]["room_steady"]),
            ("mic_volume", &json["setup"]["mic_volume"]),
            ("plan_id", &json["plan_id"]),
            ("take_count", &Value::from(json["takes"].as_array().unwrap().len())),
            ("phonation_seconds", &json["phonation_seconds"]),
        ];
        for (col, want) in pairs {
            let got = &s[col];
            let same = got == want || (number(got).is_some() && number(got) == number(want));
            assert!(same, "{id}: sessions.{col} = {got}, JSON says {want}");
        }

        for t in json["takes"].as_array().unwrap() {
            let idx = t["index"].as_i64().unwrap();
            let row_t = row(conn, "SELECT * FROM takes WHERE session_id = ?1 AND idx = ?2", (id, idx));
            for key in
                ["drill_id", "file", "frames_csv", "audio_flac", "started_s", "ended_s", "feedback_level"]
            {
                let (got, want) = (&row_t[key], &t[key]);
                assert!(got == want || number(got) == number(want), "{id}/{idx}: takes.{key}");
            }
            assert_eq!(row_t["outcome"], t["summary"]["outcome"]);
            assert_eq!(row_t["target_note"], t["summary"]["target_note"]);
            assert_eq!(row_t["cue_type"], t["cue"]["type"]);
            assert_eq!(row_t["cue_id"], t["cue"]["id"]);
            assert_eq!(row_t["cue_text"], t["cue"]["text"]);
            assert_eq!(row_t["effect_cue_type"], t["cue_in_effect"]["type"]);
            assert_eq!(row_t["effect_cue_id"], t["cue_in_effect"]["id"]);
            assert_eq!(row_t["effect_cue_text"], t["cue_in_effect"]["text"]);

            // Every number in the summary is a metric row; nulls have no row.
            let take_id = row_t["take_id"].as_i64().unwrap();
            for (name, v) in t["summary"].as_object().unwrap() {
                if matches!(name.as_str(), "outcome" | "target_note") {
                    continue;
                }
                let got: Option<f64> = conn
                    .query_row(
                        "SELECT value FROM take_metrics WHERE take_id = ?1 AND name = ?2",
                        (take_id, name),
                        |r| r.get(0),
                    )
                    .ok();
                assert_eq!(got, v.as_f64(), "{id}/{idx}: metric {name}");
            }
            let n_metrics: i64 = conn
                .query_row("SELECT count(*) FROM take_metrics WHERE take_id = ?1", [take_id], |r| r.get(0))
                .unwrap();
            let n_json = t["summary"].as_object().unwrap().values().filter(|v| v.is_number()).count();
            assert_eq!(n_metrics as usize, n_json, "{id}/{idx}: no extra metrics");

            let rated: Option<(Option<i64>, Option<i64>, Option<i64>)> = conn
                .query_row(
                    "SELECT effort, ease, cue_clicked FROM ratings WHERE take_id = ?1",
                    [take_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .ok();
            let r = &t["ratings"];
            let want =
                (!r.is_null()).then(|| (r["effort"].as_i64(), r["ease"].as_i64(), r["cue_clicked"].as_i64()));
            assert_eq!(rated, want, "{id}/{idx}: ratings");
        }
    }
    assert_eq!(sessions, 2);
    let total: i64 = conn.query_row("SELECT count(*) FROM takes", [], |r| r.get(0)).unwrap();
    assert_eq!(total, 3);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn rebuilding_from_the_files_gives_the_same_index() {
    let root = temp_root("index-rebuild");
    write_sessions(&root);
    let live = dump(Index::open(&root).unwrap().conn());
    assert!(live.iter().any(|l| l.contains("a1b2c3")), "the app's writes reached the index");

    // Lost index: a new one is filled from the files.
    std::fs::remove_file(root.join("coach.db")).unwrap();
    assert_eq!(dump(Index::open(&root).unwrap().conn()), live);

    // Explicit rebuild, with a broken and a future-version session alongside.
    let broken = root.join("sessions/2026-12-05T10-00-00_badbad");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join("session.json"), "{ not json").unwrap();
    let future = root.join("sessions/2026-12-06T10-00-00_cafe00");
    std::fs::create_dir_all(&future).unwrap();
    std::fs::write(future.join("session.json"), r#"{"schema_version": 2}"#).unwrap();
    let mut index = Index::open(&root).unwrap();
    let report = index.rebuild().unwrap();
    assert_eq!((report.sessions, report.takes), (2, 3));
    assert_eq!(report.skipped.len(), 2);
    assert!(report.skipped[1].1.contains("schema_version"), "{:?}", report.skipped);
    assert_eq!(dump(index.conn()), live);

    // An index with another table layout is dropped and rebuilt on open.
    index.conn().execute("UPDATE schema_meta SET value = '0' WHERE key = 'index_version'", []).unwrap();
    index.conn().execute("DELETE FROM sessions", []).unwrap();
    drop(index);
    assert_eq!(dump(Index::open(&root).unwrap().conn()), live);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_second_write_of_a_session_replaces_its_rows() {
    let root = temp_root("index-replace");
    let mut log =
        SessionLog::new(root.clone(), "a1b2c3", &at("2026-12-03T19:05:12+01:00[+01:00]"), "0.1.0", 48_000);
    log.write_take(take(1), None).unwrap();
    log.write_take(take(2), None).unwrap();
    log.write_take(take(3), None).unwrap();
    let index = Index::open(&root).unwrap();
    let count = |sql: &str| -> i64 { index.conn().query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(count("SELECT count(*) FROM sessions"), 1);
    assert_eq!(count("SELECT count(*) FROM takes"), 3);
    assert_eq!(count("SELECT take_count FROM sessions"), 3);
    assert_eq!(count("SELECT count(*) FROM take_metrics"), 3 * 11); // 9 audio metrics + face_found_pct + mouth_open_median
    std::fs::remove_dir_all(root).unwrap();
}

/// Take index, effort, ease, cue clicked.
type RatingRow = (i64, Option<i64>, Option<i64>, Option<i64>);

#[test]
fn ratings_given_after_the_take_reach_the_file_and_the_index() {
    let root = temp_root("index-ratings");
    let mut log =
        SessionLog::new(root.clone(), "a1b2c3", &at("2026-12-03T19:05:12+01:00[+01:00]"), "0.1.0", 48_000);
    log.write_take(take(1), None).unwrap();
    log.write_take(take(2), None).unwrap();
    // Changed while the result is on screen: the last value wins.
    log.rate(2, Ratings { effort: Some(3), ease: None, cue_clicked: None }).unwrap();
    log.rate(2, Ratings { effort: Some(4), ease: Some(8), cue_clicked: None }).unwrap();
    log.rate(9, Ratings { effort: Some(1), ease: None, cue_clicked: None }).unwrap(); // no such take

    let dir = log.dir().unwrap().to_path_buf();
    let s: Session =
        serde_json::from_str(&std::fs::read_to_string(dir.join("session.json")).unwrap()).unwrap();
    assert_eq!(s.takes[0].ratings, None);
    assert_eq!(s.takes[1].ratings, Some(Ratings { effort: Some(4), ease: Some(8), cue_clicked: None }));

    let index = Index::open(&root).unwrap();
    let rows: Vec<RatingRow> = index
        .conn()
        .prepare("SELECT t.idx, r.effort, r.ease, r.cue_clicked FROM ratings r JOIN takes t USING (take_id)")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(rows, vec![(2, Some(4), Some(8), None)]);
    std::fs::remove_dir_all(root).unwrap();
}
