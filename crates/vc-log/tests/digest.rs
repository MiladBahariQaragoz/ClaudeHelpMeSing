//! `vcoach digest` and `vcoach session show`: snapshot tests on a fixture week of sessions. After an
//! intended change of the text, regenerate with `UPDATE_GOLDEN=1 cargo test -p vc-log`.

mod common;

use common::{take, temp_root};
use std::path::Path;
use vc_log::digest::{self, Since};
use vc_log::*;

fn compare(got: &str, golden: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(golden);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, got).unwrap();
    }
    let want = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(got, want, "{golden} differs from the golden file (UPDATE_GOLDEN=1 regenerates it)");
}

/// Small deterministic variation: 0..n from a seed.
fn vary(seed: u32, n: u32) -> u32 {
    seed.wrapping_mul(2_654_435_761).rotate_left(7) % n
}

fn siren(index: u32, day: u32) -> TakeSummary {
    let mut t = take(index).summary;
    t.drill_id = "siren".into();
    let m = &mut t.summary;
    let reached = vary(index + 10 * day, 4) != 0;
    m.outcome = if reached { "hit" } else { "miss" }.into();
    m.target_note = Some("A3".into());
    m.cents_error = None;
    m.median_abs_cents = None;
    m.within_tolerance_pct = None;
    m.steadiness_cents = None;
    m.onset_cents = None;
    m.range_low_midi = Some(45.2 - f64::from(vary(index, 2)) * 0.4);
    m.range_high_midi = Some(if reached { 57.1 + f64::from(day) * 0.2 } else { 55.4 });
    m.breaks = Some(vary(index * 3 + day, 3).saturating_sub(1));
    m.phonation_s = 3.6;
    t.cue_in_effect = Some(Cue {
        kind: "imagery".into(),
        id: Some("siren-imagery-slide".into()),
        text: "Slide up the sound like a child on a playground slide, no steps.".into(),
    });
    t.ratings = Some(Ratings { effort: Some(4), ease: Some(5 + day.min(3) as u8), cue_clicked: Some(6) });
    t
}

fn pitch(index: u32, day: u32) -> TakeSummary {
    let mut t = take(index).summary;
    let m = &mut t.summary;
    // Misses shrink over the week; most errors are flat.
    let err = -(f64::from(vary(index + day, 40)) + 5.0 - f64::from(day) * 3.0);
    let silent = vary(index * 7 + day, 13) == 0;
    m.tolerance_cents = if index > 6 { 30.0 } else { 50.0 };
    m.outcome = if silent {
        "silent"
    } else if err.abs() <= m.tolerance_cents {
        "hit"
    } else {
        "miss"
    }
    .into();
    m.cents_error = (!silent).then_some(err);
    m.median_abs_cents = (!silent).then_some(err.abs());
    m.steadiness_cents = (!silent).then_some(6.0 + f64::from(vary(index, 9)));
    m.onset_cents = (!silent).then_some(if vary(index + day, 3) == 0 { -82.0 } else { -20.0 });
    m.mouth_open_median = Some(0.18 + f64::from(day) * 0.01);
    m.brow_raise_vs_pitch_r = Some(0.41);
    t.cue_in_effect = Some(match vary(index, 3) {
        0 => Cue { kind: "result".into(), id: None, text: "A little flat: aim slightly higher.".into() },
        1 => Cue {
            kind: "external".into(),
            id: Some("pitch-external-far-wall".into()),
            text: "Send the note to the far wall of the room, as if someone there should hear it clearly."
                .into(),
        },
        _ => Cue {
            kind: "literal".into(),
            id: Some("pitch-literal-jaw".into()),
            text: "Let your jaw hang loose before you start the note.".into(),
        },
    });
    t.ratings = index.is_multiple_of(2).then_some(Ratings {
        effort: Some(5),
        ease: Some(6),
        cue_clicked: Some(3 + vary(index, 6) as u8),
    });
    t
}

fn scale(index: u32, day: u32) -> TakeSummary {
    let mut t = take(index).summary;
    t.drill_id = "five-note-scale".into();
    let m = &mut t.summary;
    let hit = (6 + vary(index + day, 4) + day / 2).min(9);
    m.outcome = if hit == 9 { "hit" } else { "miss" }.into();
    m.notes_expected = Some(9);
    m.notes_hit = Some(hit);
    m.target_note = Some("C3".into());
    m.cents_error = Some(-14.0);
    m.median_abs_cents = Some(18.0 + f64::from(vary(index, 10)));
    m.steadiness_cents = Some(11.0);
    m.onset_cents = None;
    t.cue_in_effect = None;
    t.ratings = None;
    t
}

/// A session on `day` (1–7 of the fixture week): sirens, pitch matching and scales.
fn session(day: u32, id: &str, closed: bool) -> (String, Session) {
    let mut takes = Vec::new();
    let mut i = 0;
    let mut next = |f: fn(u32, u32) -> TakeSummary, n: u32, takes: &mut Vec<TakeSummary>| {
        for _ in 0..n {
            i += 1;
            let mut t = f(i, day);
            t.index = i;
            t.file = format!("takes/{:03}_{}.json", i, t.drill_id);
            takes.push(t);
        }
    };
    next(siren, 5, &mut takes);
    next(pitch, 10, &mut takes);
    next(scale, 6, &mut takes);
    let phonation = takes.iter().map(|t| t.summary.phonation_s).sum();
    let started = format!("2026-12-{:02}T19:05:12+01:00", day);
    let folder = format!("2026-12-{:02}T19-05-12_{id}", day);
    let session = Session {
        schema_version: SCHEMA_VERSION,
        session_id: id.into(),
        started_at: started,
        ended_at: closed.then(|| format!("2026-12-{:02}T19:21:40+01:00", day)),
        app_version: "0.1.0".into(),
        devices: Devices {
            input: Some(InputDevice {
                name: "Built-in Audio Analog Stereo".into(),
                node: "alsa_input.pci-0000_00_1f.3.analog-stereo".into(),
                sample_rate: 48_000,
                bluetooth: false,
            }),
            output: Some(OutputDevice {
                name: "Built-in Audio Analog Stereo".into(),
                node: "alsa_output.pci-0000_00_1f.3.analog-stereo".into(),
                bluetooth: false,
                reported_latency_ms: 10.7,
                measured_latency_ms: Some(15.1),
            }),
            camera: None,
        },
        setup: Setup {
            noise_floor_dbfs: Some(-52.0),
            gate_dbfs: Some(-46.0),
            room_steady: Some(day != 6),
            hum_hz: None,
            mic_volume: Some(0.5),
            loud_peak_dbfs: Some(-6.5),
            neutral_face_recorded: Some(true),
            neutral_face: Some([("mouth_open".to_string(), 0.01)].into()),
            neutral_face_saved_at: None,
            input_processing: None,
            echo_canceller: None,
        },
        plan_id: (day >= 5).then(|| "plan-2026-12-05".into()),
        style: (day >= 5).then(|| "pop".into()),
        takes,
        phonation_seconds: phonation,
    };
    (folder, session)
}

fn write(root: &Path, sessions: &[(String, Session)]) {
    for (folder, s) in sessions {
        let dir = root.join("sessions").join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("session.json"), serde_json::to_string_pretty(s).unwrap()).unwrap();
    }
}

/// 2026-12-07 21:00 +01:00.
const NOW: i64 = 1_796_673_600;

fn week(root: &Path) {
    write(
        root,
        &[
            session(1, "aa0001", true),
            session(2, "bb0002", true),
            session(3, "cc0003", true),
            session(5, "dd0005", true),
            session(6, "ee0006", true),
            session(7, "ff0007", false),
        ],
    );
}

/// A rough token count for English text with numbers (about four characters per token, and at
/// least one per word or number).
fn tokens(text: &str) -> usize {
    (text.chars().count() / 4).max(text.split_whitespace().count())
}

#[test]
fn a_week_digest_matches_its_snapshot_and_stays_short() {
    let root = temp_root("digest-week");
    week(&root);
    std::fs::create_dir_all(root.join("sessions/2026-12-04T10-00-00_broken")).unwrap();
    std::fs::write(root.join("sessions/2026-12-04T10-00-00_broken/session.json"), "{").unwrap();
    let (all, skipped) = digest::load_sessions(&root);
    assert_eq!((all.len(), skipped.len()), (6, 1));
    let d = digest::build(&all, &Since::parse("7d").unwrap(), NOW, "2026-12-07T21:00:00+01:00", &skipped);
    assert!(d.trends_reliable);
    assert_eq!((d.sessions, d.takes), (6, 126));
    let text = digest::render(&d);
    assert!(tokens(&text) < 1500, "{} tokens:\n{text}", tokens(&text));
    compare(&text, "digest_week.txt");
    let json = serde_json::to_string_pretty(&d).unwrap() + "\n";
    assert!(tokens(&json) < 6000, "the JSON is for programs, but should not explode");
    compare(&json, "digest_week.json");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_short_period_says_trends_are_not_reliable() {
    let root = temp_root("digest-short");
    week(&root);
    let (all, skipped) = digest::load_sessions(&root);
    let d = digest::build(&all, &Since::parse("2026-12-06").unwrap(), NOW, "now", &skipped);
    assert_eq!(d.sessions, 2);
    assert!(!d.trends_reliable);
    let text = digest::render(&d);
    assert!(text.contains("trends are not reliable yet"), "{text}");
    assert!(text.contains("no end time"), "{text}");
    // Nothing in the period: say when the last session was.
    let d = digest::build(&all, &Since::parse("7d").unwrap(), NOW + 30 * 86_400, "later", &[]);
    assert_eq!(d.sessions, 0);
    assert!(digest::render(&d).contains("the last one was on 2026-12-07 (id ff0007)"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn session_show_lists_every_take() {
    let root = temp_root("digest-show");
    week(&root);
    let (all, _) = digest::load_sessions(&root);
    let s = digest::find_session(&all, "dd0005").unwrap();
    assert_eq!(digest::find_session(&all, "2026-12-05").unwrap().folder, s.folder);
    assert!(digest::find_session(&all, "2026-12").unwrap_err().contains("matches 6 sessions"));
    assert!(digest::find_session(&all, "zz").unwrap_err().contains("no session"));
    let text = digest::render_session(s);
    assert_eq!(
        text.lines()
            .filter(|l| l.starts_with(char::is_whitespace) || l.starts_with(char::is_numeric))
            .count(),
        21
    );
    compare(&text, "session_show.txt");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_battery_range_is_the_median_of_the_recent_sirens() {
    let root = common::temp_root("digest-siren-range");
    assert_eq!(digest::siren_range(&digest::load_sessions(&root).0, digest::RANGE_TAKES), None);
    week(&root);
    let (sessions, _) = digest::load_sessions(&root);
    let (low, high) = digest::siren_range(&sessions, digest::RANGE_TAKES).unwrap();
    // Lows sit at 44.8–45.2; highs are 57+ when reached and 55.4 when not.
    assert!((44.7..=45.3).contains(&low), "{low}");
    assert!((55.3..=58.6).contains(&high), "{high}");
    std::fs::remove_dir_all(root).unwrap();
}
