//! Spaced repetition (P5-10): ear items rebuilt from session files over ten days give the expected
//! Leitner boxes and due dates, and the due items are drawn first.

mod common;

use common::*;
use vc_log::digest;
use vc_log::ear::{self, ItemState};
use vc_log::*;

/// Sessions on days 1–10 of December: interval-names quizzes and interval echoes.
fn sessions(root: &std::path::Path) {
    for day in 1..=10i8 {
        let started = at(&format!("2026-12-{day:02}T19:05:12+01:00[+01:00]"));
        let mut log = SessionLog::new(root.to_path_buf(), &format!("e{day:05}"), &started, "0.1.0", 48_000);
        let item = |item: &str, right: bool| ItemResult { item: item.into(), right };
        let mut takes: Vec<(&str, Vec<ItemResult>)> = Vec::new();
        // P5 is always heard right, on days 1, 2, 4 and 8 (the days it is due).
        if [1, 2, 4, 8].contains(&day) {
            takes.push(("interval-names", vec![item("P5", true), item("P5", true)]));
        }
        // m3 and M3 are practised every day; m3 is mixed up with M3 on day 9.
        let confused = day == 9;
        takes.push((
            "interval-names",
            vec![item("m3", !confused), item("M3", true), item("m3", true), item("M3", true)],
        ));
        // An interval echo item on days 3 and 10: missed on day 10.
        if day == 3 || day == 10 {
            takes.push(("interval-echo", vec![item("P4 up", day == 3)]));
        }
        for (i, (drill, items)) in takes.into_iter().enumerate() {
            let mut t = take(0);
            t.summary.index = i as u32 + 1;
            t.detail.index = i as u32 + 1;
            t.summary.drill_id = drill.into();
            t.detail.drill_id = drill.into();
            t.summary.items = items;
            log.write_take(t, None).unwrap();
        }
    }
}

fn states_on(day: i8) -> Vec<ItemState> {
    // Tests run in parallel: every call gets its own folder.
    static RUN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let run = RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = temp_root(&format!("ear-{day}-{run}"));
    sessions(&root);
    let (all, skipped) = digest::load_sessions(&root);
    assert!(skipped.is_empty(), "{skipped:?}");
    assert_eq!(all.len(), 10);
    let s = ear::states(&ear::attempts(&all), jiff::civil::date(2026, 12, day));
    std::fs::remove_dir_all(&root).ok();
    s
}

#[test]
fn ten_days_of_takes_give_the_expected_boxes_and_due_dates() {
    let s = states_on(11);
    let get = |family: &str, item: &str| {
        let x = s.iter().find(|x| x.family == family && x.item == item).unwrap();
        (x.box_, x.last_seen.as_str(), x.due.as_str(), x.is_due)
    };
    // Right on four days: box 5, due 8 days after day 8.
    assert_eq!(get("interval-names", "P5"), (5, "2026-12-08", "2026-12-16", false));
    // Right every day but day 9 (half right): back to 1 on day 9, then box 2 after day 10.
    assert_eq!(get("interval-names", "m3"), (2, "2026-12-10", "2026-12-11", true));
    // Right every day: capped at box 5.
    assert_eq!(get("interval-names", "M3"), (5, "2026-12-10", "2026-12-18", false));
    // Missed on its last day: box 1, due at once.
    assert_eq!(get("interval-echo", "P4 up"), (1, "2026-12-10", "2026-12-10", true));
    let m3 = s.iter().find(|x| x.item == "m3").unwrap();
    assert_eq!((m3.attempts, m3.recent_pct), (20, 95.0));
    let text = ear::render(&s, jiff::civil::date(2026, 12, 11));
    assert!(text.contains("interval-names: 1 due"), "{text}");
    assert!(text.contains("P4 up      box 1  due now"), "{text}");
}

#[test]
fn a_due_items_block_draws_only_due_items_while_there_are_enough() {
    // Day 11: only m3 is due among the interval names; asking for one gives just it.
    let s = states_on(11);
    assert_eq!(ear::pick(&s, "interval-names", 1), ["m3"]);
    // Asking for three tops up with the weakest of the rest (M3 and P5: both 100% and box 5, so by
    // name).
    assert_eq!(ear::pick(&s, "interval-names", 3), ["m3", "M3", "P5"]);
    // Day 18: M3 is due too, P5 (due day 16) as well.
    let s = states_on(18);
    assert_eq!(ear::pick(&s, "interval-names", 3), ["m3", "P5", "M3"]);
}
