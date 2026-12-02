//! The digest's expression, imitation and contrast section (P4-14) from fixture sessions.

mod common;

use common::*;
use vc_log::digest::{self, Since};
use vc_log::*;

/// Two sessions: phrases whose loudness range grows from 4 to 8 dB, imitations of one reference
/// getting closer, and contrast sets (one with the middle between the extremes, one without).
fn sessions(root: &std::path::Path) {
    for day in 1..=2u32 {
        let started = at(&format!("2026-12-{day:02}T19:05:12+01:00[+01:00]"));
        let mut log = SessionLog::new(root.to_path_buf(), &format!("a{day:05}"), &started, "0.1.0", 48_000);
        let mut i = 0;
        let mut write = |mut t: TakeRecord, drill: &str| {
            i += 1;
            t.summary.index = i;
            t.detail.index = i;
            t.summary.drill_id = drill.into();
            t.detail.drill_id = drill.into();
            t.summary.file = format!("takes/{i:03}_{drill}.json");
            log.write_take(t, None).unwrap();
        };
        for _ in 0..3 {
            let mut t = take(0);
            t.summary.summary.dynamic_range_db = Some(if day == 1 { 4.0 } else { 8.0 });
            t.summary.summary.vibrato_onset_s = Some(0.4);
            write(t, "phrase");
        }
        for k in 0..2u32 {
            let mut t = take(0);
            let sim = f64::from(50 + 10 * (2 * (day - 1) + k));
            t.summary.summary.similarity = Some(sim);
            t.detail.imitation = Some(
                serde_json::from_value(serde_json::json!({
                    "reference_id": "r-scale", "reference_name": "My scale", "section": [0.0, 4.0],
                    "key_offset_cents": 0.0, "level_offset_db": 0.0, "tempo": 1.0, "similarity": sim,
                    "differences": [format!("Note {} was 30 cents flat.", k + 2)], "sections": []
                }))
                .unwrap(),
            );
            write(t, "imitate");
        }
        let middle = if day == 1 { 6.0 } else { 1.5 };
        for (way, h1h2) in [("pressed", 1.0), ("breathy", 12.0), ("balanced", middle)] {
            let mut t = take(0);
            t.summary.contrast = Some("pressed-breathy".into());
            t.summary.way = Some(way.into());
            t.summary.summary.h1_h2_db = Some(h1h2);
            write(t, "contrast");
        }
    }
}

#[test]
fn the_digest_shows_expression_imitation_and_contrast() {
    let root = temp_root("art");
    sessions(&root);
    let (all, skipped) = digest::load_sessions(&root);
    let since = Since::parse("30d").unwrap();
    let d = digest::build(&all, &since, 1_797_000_000, "now", &skipped);
    let d = digest::with_art(d, &root, &all, &since, 1_797_000_000);
    std::fs::remove_dir_all(root).unwrap();
    let a = d.art.as_ref().expect("an art section");
    let e = &a.expression[0];
    assert_eq!((e.drill_id.as_str(), e.takes), ("phrase", 6));
    assert_eq!((e.dynamic_range_first_db, e.dynamic_range_last_db), (Some(4.0), Some(8.0)));
    let i = &a.imitation[0];
    assert_eq!((i.takes, i.first, i.last, i.best), (4, Some(50.0), Some(80.0), Some(80.0)));
    assert_eq!(i.latest_differences, ["Note 3 was 30 cents flat."]);
    let c = &a.contrast[0];
    assert_eq!((c.pair.as_str(), c.sets, c.separated, c.middle_between), ("pressed-breathy", 2, 2, 1));
    let text = digest::render(&d);
    assert!(text.contains("phrase: 6 takes, loudness range 6 dB (first session 4 dB, last 8 dB)"), "{text}");
    assert!(text.contains("My scale (r-scale): 4 takes, similarity 50 → 80 (best 80)"), "{text}");
    assert!(
        text.contains("pressed-breathy: 2 sets; 2 separated on H1–H2, the middle between them in 1"),
        "{text}"
    );
}
