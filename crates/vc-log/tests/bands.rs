//! Personal noise bands (P2-12): a real jump in the latest session is flagged, ordinary
//! session-to-session wobble is not.

mod common;

use common::*;
use vc_log::digest::{self, Since};
use vc_log::*;

/// Eight sessions of ten pitch-matching takes. Error and CPPS wobble a little from day to day;
/// on the last day the CPPS drops by 4 dB (a cold, say) while the pitch stays as usual.
fn sessions(root: &std::path::Path) {
    let cents = [9.0, 12.0, 10.0, 14.0, 11.0, 8.0, 13.0, 12.0];
    let cpps = [15.2, 15.6, 14.9, 15.4, 15.1, 15.8, 15.3, 11.3];
    for day in 0..8 {
        let started = at(&format!("2026-12-{:02}T19:05:12+01:00[+01:00]", day + 1));
        let mut log = SessionLog::new(root.to_path_buf(), &format!("s{day:05}"), &started, "0.1.0", 48_000);
        for i in 1..=10 {
            let mut t = take(i);
            let m = &mut t.summary.summary;
            let wobble = f64::from(i % 3) - 1.0;
            m.cents_error = Some(cents[day] + wobble);
            m.median_abs_cents = m.cents_error;
            m.cpps_db = Some(cpps[day] + 0.1 * wobble);
            log.write_take(t, None).unwrap();
        }
    }
}

#[test]
fn a_real_jump_is_flagged_and_wobble_is_not() {
    let root = temp_root("bands");
    sessions(&root);
    let (all, _) = digest::load_sessions(&root);
    let checks = vc_log::bands::check(&all);
    let get = |k: &str| checks.iter().find(|c| c.measure == k).unwrap();
    let cpps = get("cpps_db");
    assert_eq!((cpps.status.as_str(), cpps.better, cpps.sessions), ("below", Some(false), 7), "{cpps:?}");
    assert_eq!(get("abs_cents_median").status, "within");
    assert_eq!(get("hit_pct").status, "within");
    assert_eq!(checks.iter().filter(|c| c.status != "within").count(), 1, "{checks:#?}");

    // With fewer than five earlier sessions there is no baseline yet.
    assert!(vc_log::bands::check(&all[..5]).is_empty());

    let d = digest::build(&all, &Since::parse("30d").unwrap(), 1_797_000_000, "now", &[]);
    let text = digest::render(&d);
    assert!(text.contains("outside normal variation: pitch-match cpps_db 11.3 below (usual 15.3"), "{text}");
    std::fs::remove_dir_all(root).unwrap();
}
