//! Spaced repetition for ear training (P5-10): which items of each ear drill are due.
//!
//! Every ear take lists the items it practised (`items[]` in the take summary: an interval in one
//! direction, a melody length, a drone degree, a quiz answer) and whether each attempt was right.
//! Item state is never stored: it is rebuilt from the session files in time order, so it always
//! agrees with the logs.
//!
//! Leitner boxes 1–5. An item is reviewed at most once per day: a day where at least 80% of its
//! attempts were right moves it up one box, any other day sends it back to box 1. It is due again
//! 0, 1, 2, 4 or 8 days after its last review, by box.

use crate::digest::Loaded;
use jiff::civil::Date;
use serde::Serialize;
use std::collections::BTreeMap;

/// Days until an item in box 1–5 is due again.
pub const DUE_AFTER_DAYS: [i64; 5] = [0, 1, 2, 4, 8];
/// Share of a day's attempts that must be right for the item to move up.
pub const DAY_RIGHT_SHARE: f64 = 0.8;
/// Attempts counted in `recent_pct`.
pub const RECENT: usize = 20;

/// One attempt at an item.
#[derive(Clone, Debug, PartialEq)]
pub struct Attempt {
    /// Local date of the session.
    pub date: Date,
    /// The drill id (`interval-echo`, `chord-quality`, …).
    pub family: String,
    pub item: String,
    pub right: bool,
}

/// Where an item stands.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ItemState {
    pub family: String,
    pub item: String,
    /// Leitner box, 1–5.
    #[serde(rename = "box")]
    pub box_: u8,
    /// Last day it was practised (`YYYY-MM-DD`).
    pub last_seen: String,
    /// Day it is due again.
    pub due: String,
    /// Due today or earlier.
    pub is_due: bool,
    pub attempts: u32,
    /// Share right over the last [`RECENT`] attempts, %.
    pub recent_pct: f64,
}

/// Today's local date.
pub fn today() -> Date {
    jiff::ZonedDateTime::now().date()
}

/// Every item attempt in the sessions (oldest first), with the session's local date.
pub fn attempts(sessions: &[Loaded]) -> Vec<Attempt> {
    let mut out = Vec::new();
    for l in sessions {
        let Some(date) = l.session.started_at.get(..10).and_then(|d| d.parse::<Date>().ok()) else {
            continue;
        };
        for t in &l.session.takes {
            for i in &t.items {
                out.push(Attempt { date, family: t.drill_id.clone(), item: i.item.clone(), right: i.right });
            }
        }
    }
    out
}

/// Item states on `today`, by family then item.
pub fn states(attempts: &[Attempt], today: Date) -> Vec<ItemState> {
    let mut by_item: BTreeMap<(&str, &str), Vec<&Attempt>> = BTreeMap::new();
    for a in attempts {
        by_item.entry((a.family.as_str(), a.item.as_str())).or_default().push(a);
    }
    by_item
        .into_iter()
        .map(|((family, item), list)| {
            let mut days: BTreeMap<Date, (u32, u32)> = BTreeMap::new();
            for a in &list {
                let d = days.entry(a.date).or_default();
                d.0 += u32::from(a.right);
                d.1 += 1;
            }
            let mut box_ = 1u8;
            for &(right, n) in days.values() {
                box_ = if f64::from(right) >= DAY_RIGHT_SHARE * f64::from(n) { (box_ + 1).min(5) } else { 1 };
            }
            let last = *days.keys().next_back().expect("an item has at least one attempt");
            let due = last.saturating_add(jiff::Span::new().days(DUE_AFTER_DAYS[usize::from(box_ - 1)]));
            let recent: Vec<&&Attempt> = list.iter().rev().take(RECENT).collect();
            let recent_pct = 100.0 * recent.iter().filter(|a| a.right).count() as f64 / recent.len() as f64;
            ItemState {
                family: family.into(),
                item: item.into(),
                box_,
                last_seen: last.to_string(),
                due: due.to_string(),
                is_due: due <= today,
                attempts: list.len() as u32,
                recent_pct: (recent_pct * 10.0).round() / 10.0,
            }
        })
        .collect()
}

/// Up to `count` items of `family` to practise next: due items first (lowest box, then the longest
/// overdue), then the weakest of the rest (lowest recent accuracy, then lowest box). Empty when the
/// family has no history.
pub fn pick(states: &[ItemState], family: &str, count: usize) -> Vec<String> {
    let of: Vec<&ItemState> = states.iter().filter(|s| s.family == family).collect();
    let mut due: Vec<&ItemState> = of.iter().copied().filter(|s| s.is_due).collect();
    due.sort_by(|a, b| a.box_.cmp(&b.box_).then_with(|| a.due.cmp(&b.due)).then_with(|| a.item.cmp(&b.item)));
    let mut rest: Vec<&ItemState> = of.iter().copied().filter(|s| !s.is_due).collect();
    rest.sort_by(|a, b| {
        a.recent_pct
            .total_cmp(&b.recent_pct)
            .then_with(|| a.box_.cmp(&b.box_))
            .then_with(|| a.item.cmp(&b.item))
    });
    due.into_iter().chain(rest).take(count).map(|s| s.item.clone()).collect()
}

/// Text for `vcoach ear`.
pub fn render(states: &[ItemState], today: Date) -> String {
    if states.is_empty() {
        return "No ear items yet: interval, melody, drone and quiz takes add them.\n".into();
    }
    let mut out = format!("Ear items on {today} (box 1–5; due after 0, 1, 2, 4, 8 days by box)\n");
    let mut family = "";
    for s in states {
        if s.family != family {
            family = &s.family;
            let due = states.iter().filter(|x| x.family == family && x.is_due).count();
            out.push_str(&format!("\n{family}: {due} due\n"));
        }
        let when = if s.is_due { "due now".to_string() } else { format!("due {}", s.due) };
        out.push_str(&format!(
            "  {:<10} box {}  {:<14} last {}  {:>3.0}% of last {}\n",
            s.item,
            s.box_,
            when,
            s.last_seen,
            s.recent_pct,
            s.attempts.min(RECENT as u32)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(d: i8) -> Date {
        jiff::civil::date(2026, 12, d)
    }

    fn att(d: i8, item: &str, right: bool) -> Attempt {
        Attempt { date: day(d), family: "interval-names".into(), item: item.into(), right }
    }

    #[test]
    fn boxes_climb_once_a_day_and_fall_back_on_a_miss() {
        let mut a = Vec::new();
        // m3: right on days 1, 2, 4 and 8 (box 5), with one miss in ten on day 8 (still 90%).
        for d in [1, 2, 4] {
            a.push(att(d, "m3", true));
        }
        for k in 0..10 {
            a.push(att(8, "m3", k != 3));
        }
        // M3: right on days 1 and 2, then a bad day 5 (box 1).
        a.extend([att(1, "M3", true), att(2, "M3", true), att(5, "M3", false), att(5, "M3", true)]);
        // P5: many right answers on one day only move it up once.
        a.extend((0..12).map(|_| att(9, "P5", true)));
        let s = states(&a, day(10));
        let get = |i: &str| s.iter().find(|x| x.item == i).unwrap();
        let m3 = get("m3");
        assert_eq!(
            (m3.box_, m3.last_seen.as_str(), m3.due.as_str(), m3.is_due),
            (5, "2026-12-08", "2026-12-16", false)
        );
        assert_eq!(m3.attempts, 13);
        assert_eq!(m3.recent_pct, 92.3);
        let maj3 = get("M3");
        assert_eq!((maj3.box_, maj3.due.as_str(), maj3.is_due), (1, "2026-12-05", true));
        let p5 = get("P5");
        assert_eq!((p5.box_, p5.due.as_str(), p5.is_due), (2, "2026-12-10", true));
    }

    #[test]
    fn due_items_come_first_then_the_weakest() {
        let a = vec![
            att(1, "P8", true),
            att(1, "M2", false),
            att(9, "P5", true),
            att(9, "P5", true),
            att(9, "m3", true),
            att(9, "M3", false),
            att(9, "M3", true),
        ];
        // Day 10: everything is due; box 1 (M2, then M3, the longer overdue) comes first.
        let s = states(&a, day(10));
        assert!(s.iter().all(|x| x.is_due));
        assert_eq!(pick(&s, "interval-names", 2), ["M2", "M3"]);
        // Day 9: P5 and m3 (box 2 from that day) are not due yet; they fill up after the due ones.
        let s = states(&a, day(9));
        assert_eq!(pick(&s, "interval-names", 2), ["M2", "M3"]);
        assert_eq!(pick(&s, "interval-names", 4), ["M2", "M3", "P8", "P5"]);
        assert!(pick(&s, "chord-quality", 4).is_empty());
    }
}
