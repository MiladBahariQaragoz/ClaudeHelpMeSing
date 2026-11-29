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
}
