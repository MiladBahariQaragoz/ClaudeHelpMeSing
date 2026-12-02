//! The diagnostic battery (research 2.1): every battery drill in a fixed order, on the same notes
//! every time, so sessions compare. Installed as a plan (`vcoach battery`), so the app runs it as
//! Today's plan.

use vc_core::Note;

/// Plans made here start with this id prefix; the digest groups battery sessions by it.
pub const PLAN_PREFIX: &str = "battery-";
/// Range used before any siren has been sung (MIDI): A2–A3, the drills' default for a low voice.
const DEFAULT_RANGE: (i32, i32) = (45, 57);

/// The notes the battery uses, from the singer's range (MIDI, whole notes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatteryNotes {
    pub low: i32,
    pub high: i32,
    /// About a third of the way up: easy for sustains, swells and the vowel ladder.
    pub comfortable: i32,
    /// Two semitones inside each end, for the low and high sustains.
    pub low_sustain: i32,
    pub high_sustain: i32,
}

impl BatteryNotes {
    /// From the lowest and highest notes reached in recent sirens (`None`: no sirens yet, so
    /// the drills' default A2–A3).
    pub fn from_range(range: Option<(f64, f64)>) -> Self {
        let (low, high) = match range {
            Some((l, h)) if h - l >= 5.0 => (l.round() as i32, h.round() as i32),
            _ => DEFAULT_RANGE,
        };
        let span = high - low;
        Self {
            low,
            high,
            comfortable: low + (f64::from(span) / 3.0).round() as i32,
            low_sustain: low + 2.min(span / 4),
            high_sustain: high - 2.min(span / 4),
        }
    }
}

fn name(midi: i32) -> String {
    Note::from_midi(midi).map_or_else(|| "C3".into(), |n| n.to_string())
}

/// The battery plan as JSON (schema of `plan.schema.json`), dated `date` ("2026-12-01") and
/// written at `written_at` (RFC 3339).
pub fn plan_json(notes: BatteryNotes, from_sirens: bool, date: &str, written_at: &str) -> String {
    let n = name;
    let block = |drill: &str, reps: u32, low: i32, high: i32, note: &str| {
        serde_json::json!({
            "drill_id": drill,
            "reps": reps,
            "params": {"low": n(low), "high": n(high)},
            "feedback_level": "after-take",
            "cue": null,
            "note": note,
        })
    };
    let c = notes.comfortable;
    let plan = serde_json::json!({
        "schema_version": 1,
        "plan_id": format!("{PLAN_PREFIX}{date}"),
        "written_by": "vcoach battery",
        "written_at": written_at,
        "focus": "Diagnostic battery: measure the whole voice the same way as last time",
        "rationale": format!(
            "The same drills on the same notes every time, so the results compare across weeks. Range {}–{} ({}); comfortable note {}.",
            n(notes.low),
            n(notes.high),
            if from_sirens { "from recent sirens" } else { "default: no sirens logged yet" },
            n(c)
        ),
        "safety_note": "Nothing here is a contest. Stop any take that strains, and stop the battery if anything hurts.",
        "blocks": [
            block("siren", 3, notes.low, notes.high, "Warm up and map the range: smooth, not loud."),
            block("max-sustain", 2, c, c, "As long as is comfortable, not as long as possible."),
            block("s-z", 4, c, c, "A long sss, then a long zzz; easy breath each time."),
            block("sustain", 1, notes.low_sustain, notes.low_sustain, "A low note, three easy seconds."),
            block("sustain", 1, c, c, "A middle note, three easy seconds."),
            block("sustain", 1, notes.high_sustain, notes.high_sustain, "A high note, three easy seconds."),
            block("vowel-ladder", 2, c, c, "Only the mouth moves; the note stays."),
            block("messa-di-voce", 2, c, c, "Soft, swell, soft. No pushing at the top."),
            block("five-note-scale", 4, notes.low, notes.high, "Pitch accuracy, the same way every week."),
        ],
    });
    serde_json::to_string_pretty(&plan).expect("a JSON value serializes")
}

/// Plans made by `vcoach battery --ear` and `vcoach plan quiet` start with these.
pub const EAR_PREFIX: &str = "ear-battery-";
pub const QUIET_PREFIX: &str = "quiet-";

/// Intervals of the ear battery's quiz: the same every time, so the results compare.
const EAR_INTERVALS: [&str; 4] = ["M2", "m3", "M3", "P5"];
/// Intervals of the ear battery's sung echoes: the quiz set plus a sixth, so that with both
/// directions one battery sings four intervals of a fifth or wider (what `vcoach problems` needs
/// to judge interval size).
const EAR_SUNG_INTERVALS: [&str; 5] = ["M2", "m3", "M3", "P5", "M6"];
/// Melody echo takes per length: three short tunes (up to 4 notes) and three long ones (5 or
/// more), what `vcoach problems` needs to tell melody memory from tuning.
const EAR_MELODIES: [(u32, u32); 4] = [(3, 1), (4, 2), (5, 2), (6, 1)];

/// The notes for ear drills: from the bottom of the range, at most an octave up.
fn ear_range(notes: BatteryNotes) -> (i32, i32) {
    (notes.low, notes.high.min(notes.low + 12))
}

/// The ear battery (P5-12) as JSON: the ear check, interval echoes and melody echoes over fixed
/// sets, an interval quiz with fixed answers, and, with `headphones`, the drone. About nine
/// minutes (ten with the drone). One run holds enough takes for each ear problem rule.
pub fn ear_plan_json(notes: BatteryNotes, headphones: bool, date: &str, written_at: &str) -> String {
    let (low, high) = ear_range(notes);
    let (lo, hi) = (name(low), name(high));
    let melody = |(length, reps): (u32, u32)| {
        serde_json::json!({
            "drill_id": "melody-echo", "reps": reps,
            "params": {"low": lo, "high": hi, "length": length, "max_leap": 5},
            "feedback_level": "after-take",
            "note": if reps == 1 { format!("A tune of {length} notes.") } else { format!("{reps} tunes of {length} notes.") },
        })
    };
    let mut blocks = vec![
        serde_json::json!({"drill_id": "pitch-discrimination", "params": {"low": lo, "high": hi},
            "note": "How small a pitch difference you hear today."}),
        serde_json::json!({"drill_id": "interval-echo", "reps": 2 * EAR_SUNG_INTERVALS.len(),
            "params": {"low": lo, "high": hi, "intervals": EAR_SUNG_INTERVALS, "direction": "both"},
            "feedback_level": "after-take", "note": "Hear two notes, sing both back."}),
        melody(EAR_MELODIES[0]),
        melody(EAR_MELODIES[1]),
        melody(EAR_MELODIES[2]),
        melody(EAR_MELODIES[3]),
        serde_json::json!({"drill_id": "interval-names", "reps": 12,
            "params": {"low": lo, "high": hi, "answers": EAR_INTERVALS},
            "note": "Name the interval; nothing to sing."}),
    ];
    if headphones {
        blocks.push(serde_json::json!({"drill_id": "drone", "reps": 3,
            "params": {"low": lo, "high": hi, "degrees": [1, 3, 5, 3, 1]},
            "feedback_level": "after-take", "note": "Headphones on: sing against the drone."}));
    }
    let plan = serde_json::json!({
        "schema_version": 1,
        "plan_id": format!("{EAR_PREFIX}{date}"),
        "written_by": "vcoach battery --ear",
        "written_at": written_at,
        "focus": "Ear battery: how well you hear, hold and sing back pitches, the same way as last time",
        "rationale": format!(
            "Fixed sung intervals ({}, both ways), quiz intervals ({}) and melody lengths 3 to 6 on {lo}–{hi}, so the results compare across weeks.{}",
            EAR_SUNG_INTERVALS.join(" "),
            EAR_INTERVALS.join(" "),
            if headphones { " The drone part needs headphones." } else { " No drone part: it needs headphones (vcoach battery --ear --headphones)." }
        ),
        "safety_note": null,
        "blocks": blocks,
    });
    serde_json::to_string_pretty(&plan).expect("a JSON value serializes")
}

/// A listening-only plan for a day the voice should rest (P5-12): the ear check and the three
/// quizzes, the interval and chord quizzes on the items due for review. About ten minutes.
pub fn quiet_plan_json(notes: BatteryNotes, date: &str, written_at: &str) -> String {
    let (low, high) = ear_range(notes);
    let (lo, hi) = (name(low), name(high));
    let plan = serde_json::json!({
        "schema_version": 1,
        "plan_id": format!("{QUIET_PREFIX}{date}"),
        "written_by": "vcoach plan quiet",
        "written_at": written_at,
        "focus": "Quiet day: train the ear and let the voice rest",
        "rationale": "Nothing to sing. Hearing pitches, intervals and chords clearly is half of singing in tune, and it keeps improving on rest days.",
        "safety_note": "A rest day for the voice: no humming along.",
        "blocks": [
            {"drill_id": "pitch-discrimination", "params": {"low": lo, "high": hi}},
            {"drill_id": "interval-names", "reps": 30, "items": "due", "params": {"low": lo, "high": hi}},
            {"drill_id": "chord-quality", "reps": 30, "items": "due", "params": {"low": lo, "high": hi}},
            {"drill_id": "scale-degrees", "reps": 20, "params": {"low": lo, "high": hi}},
        ],
    });
    serde_json::to_string_pretty(&plan).expect("a JSON value serializes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_battery_is_a_valid_plan_on_notes_from_the_range() {
        let notes = BatteryNotes::from_range(Some((44.4, 58.2)));
        assert_eq!((notes.low, notes.high, notes.comfortable), (44, 58, 49));
        assert_eq!((notes.low_sustain, notes.high_sustain), (46, 56));
        let p =
            crate::plan::parse(&plan_json(notes, true, "2026-12-01", "2026-12-01T09:00:00+01:00")).unwrap();
        assert_eq!(p.plan_id, "battery-2026-12-01");
        assert_eq!(p.blocks.len(), 9);
        assert_eq!(p.blocks[1].params.low, p.blocks[1].params.high);
        assert!((6.0..=14.0).contains(&p.minutes()), "{} min", p.minutes());
        // No sirens yet: the defaults.
        assert_eq!(BatteryNotes::from_range(None).low, 45);
    }

    #[test]
    fn the_ear_battery_is_the_same_every_run_apart_from_the_drone() {
        let notes = BatteryNotes::from_range(Some((40.0, 62.0)));
        let parse = |h: bool, date: &str| {
            crate::plan::parse(&ear_plan_json(notes, h, date, &format!("{date}T09:00:00+01:00"))).unwrap()
        };
        let (a, b) = (parse(false, "2026-12-01"), parse(false, "2026-12-08"));
        assert_eq!(a.plan_id, "ear-battery-2026-12-01");
        assert_eq!(a.blocks, b.blocks, "the same blocks on another day");
        let with = parse(true, "2026-12-01");
        assert_eq!(with.blocks[..a.blocks.len()], a.blocks[..]);
        assert_eq!(with.blocks.last().unwrap().drill_id, "drone");
        let ids: Vec<&str> = a.blocks.iter().map(|b| b.drill_id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "pitch-discrimination",
                "interval-echo",
                "melody-echo",
                "melody-echo",
                "melody-echo",
                "melody-echo",
                "interval-names"
            ]
        );
        let lengths: Vec<(u32, u32)> =
            a.blocks[2..6].iter().map(|b| (b.params.melody_length(), b.params.reps)).collect();
        assert_eq!(lengths, [(3, 1), (4, 2), (5, 2), (6, 1)]);
        // Enough for the ear problem rules from one run: three short and three long tunes, and
        // four sung intervals of a fifth or wider (P5 and M6, both ways, once each).
        let short: u32 = lengths.iter().filter(|l| l.0 < 5).map(|l| l.1).sum();
        assert_eq!((short, lengths.iter().map(|l| l.1).sum::<u32>() - short), (3, 3));
        assert_eq!(a.blocks[1].params.reps, 10);
        let wide =
            a.blocks[1].params.interval_set().list().into_iter().filter(|i| i.semitones() >= 7).count();
        assert_eq!(wide * 2, 4);
        assert_eq!((a.blocks[1].params.low.midi(), a.blocks[1].params.high.midi()), (40, 52), "an octave");
        assert_eq!(a.blocks[6].params.reps, 12);
        for (p, range) in [(&a, 8.0..=10.5), (&with, 9.0..=11.5)] {
            assert!(range.contains(&p.minutes()), "{} min", p.minutes());
        }
    }

    #[test]
    fn the_quiet_plan_has_nothing_to_sing() {
        let p = crate::plan::parse(&quiet_plan_json(
            BatteryNotes::from_range(None),
            "2026-12-02",
            "2026-12-02T09:00:00+01:00",
        ))
        .unwrap();
        assert_eq!(p.plan_id, "quiet-2026-12-02");
        assert!(p.blocks.iter().all(|b| b.listen.is_some()), "only listening blocks");
        assert!(p.blocks[1].due_items && p.blocks[2].due_items);
        assert!((8.0..=12.0).contains(&p.minutes()), "{} min", p.minutes());
    }
}
