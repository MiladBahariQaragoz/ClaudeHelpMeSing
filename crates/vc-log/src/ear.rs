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

/// Semitones and direction of an interval item (`P5 up` → 7, up).
pub fn interval_item(item: &str) -> Option<(i32, bool)> {
    const SHORT: [&str; 12] = ["m2", "M2", "m3", "M3", "P4", "TT", "P5", "m6", "M6", "m7", "M7", "P8"];
    let (name, dir) = item.split_once(' ')?;
    let semitones = SHORT.iter().position(|s| *s == name)? as i32 + 1;
    let up = match dir {
        "up" => true,
        "down" => false,
        _ => return None,
    };
    Some((semitones, up))
}

/// Sung step error of an interval take turned into a size error: positive when the interval came
/// out too wide, negative when too narrow, whichever way it went.
pub fn size_error(error_cents: f64, up: bool) -> f64 {
    if up { error_cents } else { -error_cents }
}

/// Drill ids of the interval drills, the melody echo, the drone and the quizzes.
pub const INTERVAL_DRILLS: [&str; 2] = ["interval-echo", "interval-sing"];
pub const QUIZ_DRILLS: [&str; 3] = ["interval-names", "chord-quality", "scale-degrees"];

/// The ear section of the digest (P5-11).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EarDigest {
    /// Threshold of the latest ear check of the period, cents.
    pub discrimination_cents: Option<f64>,
    pub discrimination_checks: u32,
    /// Interval takes by interval and direction, largest first.
    pub intervals: Vec<IntervalStats>,
    /// Melody echo takes by length.
    pub melodies: Vec<MelodyStats>,
    pub quizzes: Vec<QuizStats>,
    /// Drone degrees (takes where the mic heard the drone are left out).
    pub drone: Vec<DroneDegreeStats>,
    pub drone_leak_takes: u32,
    /// Items due for review now, per family (over all sessions, not only the period).
    pub due: Vec<FamilyDue>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct IntervalStats {
    /// `P5 up`.
    pub item: String,
    pub takes: u32,
    pub hit_pct: f64,
    /// Median size error, cents: positive = sung too wide, negative = too narrow.
    pub size_error_cents: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MelodyStats {
    pub length: u32,
    pub takes: u32,
    /// Share of the asked notes that were sung, %.
    pub kept_pct: f64,
    pub hit_pct: f64,
    /// Median |step error| of the steps that were sung, cents.
    pub step_error_cents: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct QuizStats {
    pub family: String,
    pub takes: u32,
    pub questions: u32,
    pub accuracy_pct: f64,
    /// Answers offered at the end of the latest quiz.
    pub current_set: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DroneDegreeStats {
    pub degree: i32,
    pub sung: u32,
    /// Medians against equal temperament and against the pure interval, cents.
    pub et_cents: Option<f64>,
    pub just_cents: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FamilyDue {
    pub family: String,
    pub due: u32,
    pub items: u32,
}

/// Sort key of an interval item: −semitones, down, the item.
type IntervalKey = (i32, bool, String);

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 })
}

fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// The ear section over `period` (oldest first), with items due from `all`. `None` when the period
/// has no ear takes and nothing is due.
pub fn digest(root: &std::path::Path, period: &[&Loaded], all: &[Loaded], today: Date) -> Option<EarDigest> {
    use crate::schema::TakeDetail;
    let read = |l: &Loaded, file: &str| -> Option<TakeDetail> {
        let bytes = std::fs::read(root.join("sessions").join(&l.folder).join(file)).ok()?;
        serde_json::from_slice(&bytes).ok()
    };
    let takes = || period.iter().flat_map(|l| l.session.takes.iter().map(move |t| (*l, t)));
    let checks: Vec<f64> = takes()
        .filter(|(_, t)| t.drill_id == "pitch-discrimination")
        .filter_map(|(_, t)| t.summary.discrimination_cents)
        .collect();
    // Largest interval first, up before down; per take: a hit, and the size error.
    let mut by_interval: BTreeMap<IntervalKey, Vec<(bool, Option<f64>)>> = BTreeMap::new();
    let mut by_length: BTreeMap<u32, Vec<&crate::schema::TakeMetrics>> = BTreeMap::new();
    let mut quizzes: BTreeMap<&str, (u32, u32, u32, Vec<String>)> = BTreeMap::new();
    let mut degrees: BTreeMap<i32, (Vec<f64>, Vec<f64>)> = BTreeMap::new();
    let mut leak = 0;
    for (l, t) in takes() {
        let m = &t.summary;
        let id = t.drill_id.as_str();
        if INTERVAL_DRILLS.contains(&id) {
            let Some(item) = t.items.first() else { continue };
            let Some((semi, up)) = interval_item(&item.item) else { continue };
            by_interval
                .entry((-semi, !up, item.item.clone()))
                .or_default()
                .push((m.outcome == "hit", m.interval_error_cents.map(|e| size_error(e, up))));
        } else if id == "melody-echo" {
            if let Some(n) = m.notes_expected {
                by_length.entry(n).or_default().push(m);
            }
        } else if QUIZ_DRILLS.contains(&id) {
            let q = quizzes.entry(QUIZ_DRILLS.iter().find(|f| **f == id).expect("listed")).or_default();
            q.0 += 1;
            q.1 += t.items.len() as u32;
            q.2 += t.items.iter().filter(|i| i.right).count() as u32;
            if let Some(set) = read(l, &t.file).and_then(|d| d.quiz).map(|q| q.final_set) {
                q.3 = set;
            }
        } else if id == "drone" {
            if m.drone_leak == Some(true) {
                leak += 1;
                continue;
            }
            for g in read(l, &t.file).and_then(|d| d.drone).map(|d| d.degrees).unwrap_or_default() {
                let e = degrees.entry(g.degree).or_default();
                e.0.extend(g.et_cents);
                e.1.extend(g.just_cents);
            }
        }
    }
    let states = states(&attempts(all), today);
    let mut due: BTreeMap<&str, (u32, u32)> = BTreeMap::new();
    for s in &states {
        let d = due.entry(s.family.as_str()).or_default();
        d.0 += u32::from(s.is_due);
        d.1 += 1;
    }
    let pct = |a: usize, b: usize| r1(100.0 * a as f64 / b.max(1) as f64);
    let out = EarDigest {
        discrimination_cents: checks.last().copied(),
        discrimination_checks: checks.len() as u32,
        intervals: by_interval
            .into_iter()
            .map(|((_, _, item), v)| IntervalStats {
                item,
                takes: v.len() as u32,
                hit_pct: pct(v.iter().filter(|x| x.0).count(), v.len()),
                size_error_cents: median(v.iter().filter_map(|x| x.1).collect()).map(r1),
            })
            .collect(),
        melodies: by_length
            .into_iter()
            .map(|(length, v)| {
                let kept: u32 = v.iter().filter_map(|m| m.notes_kept).sum();
                let asked: u32 = v.iter().filter_map(|m| m.notes_expected).sum();
                MelodyStats {
                    length,
                    takes: v.len() as u32,
                    kept_pct: pct(kept as usize, asked as usize),
                    hit_pct: pct(v.iter().filter(|m| m.outcome == "hit").count(), v.len()),
                    step_error_cents: median(
                        v.iter().filter_map(|m| m.interval_error_cents.map(f64::abs)).collect(),
                    )
                    .map(r1),
                }
            })
            .collect(),
        quizzes: quizzes
            .into_iter()
            .map(|(family, (takes, questions, right, set))| QuizStats {
                family: family.into(),
                takes,
                questions,
                accuracy_pct: pct(right as usize, questions as usize),
                current_set: set,
            })
            .collect(),
        drone: degrees
            .into_iter()
            .map(|(degree, (et, just))| DroneDegreeStats {
                degree,
                sung: et.len() as u32,
                et_cents: median(et).map(r1),
                just_cents: median(just).map(r1),
            })
            .collect(),
        drone_leak_takes: leak,
        due: due
            .into_iter()
            .map(|(family, (due, items))| FamilyDue { family: family.into(), due, items })
            .collect(),
    };
    let empty = out.discrimination_checks == 0
        && out.intervals.is_empty()
        && out.melodies.is_empty()
        && out.quizzes.is_empty()
        && out.drone.is_empty()
        && out.drone_leak_takes == 0
        && out.due.iter().all(|d| d.due == 0);
    (!empty).then_some(out)
}

/// The ear section as text lines.
pub fn render_digest(e: &EarDigest) -> String {
    use std::fmt::Write as _;
    let mut o = String::from("Ear\n");
    if let Some(c) = e.discrimination_cents {
        let _ = writeln!(o, "  ear check: {c:.0} cents (latest of {})", e.discrimination_checks);
    }
    for i in &e.intervals {
        let size = match i.size_error_cents {
            Some(c) if c > 0.0 => format!(", {c:.0} cents too wide"),
            Some(c) if c < 0.0 => format!(", {:.0} cents too narrow", -c),
            Some(_) => ", spot on".into(),
            None => String::new(),
        };
        let _ = writeln!(o, "  {:<8} {} takes, {:.0}% hits{size}", i.item, i.takes, i.hit_pct);
    }
    for m in &e.melodies {
        let err = m.step_error_cents.map_or(String::new(), |c| format!(", steps off by {c:.0} cents"));
        let _ = writeln!(
            o,
            "  melody of {}: {} takes, {:.0}% of notes kept, {:.0}% hits{err}",
            m.length, m.takes, m.kept_pct, m.hit_pct
        );
    }
    for q in &e.quizzes {
        let _ = writeln!(
            o,
            "  {}: {:.0}% right over {} questions; answers now {}",
            q.family,
            q.accuracy_pct,
            q.questions,
            q.current_set.join(" ")
        );
    }
    for d in &e.drone {
        let c = |x: Option<f64>| x.map_or("–".to_string(), |v| format!("{v:+.0}"));
        let _ = writeln!(
            o,
            "  drone degree {}: {} vs ET, {} vs pure ({} sung)",
            d.degree,
            c(d.et_cents),
            c(d.just_cents),
            d.sung
        );
    }
    if e.drone_leak_takes > 0 {
        let _ = writeln!(o, "  {} drone take(s) left out: the mic heard the drone", e.drone_leak_takes);
    }
    let due: Vec<String> =
        e.due.iter().filter(|d| d.due > 0).map(|d| format!("{} {}", d.family, d.due)).collect();
    if !due.is_empty() {
        let _ = writeln!(o, "  due for review: {} (see vcoach ear)", due.join(", "));
    }
    o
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
