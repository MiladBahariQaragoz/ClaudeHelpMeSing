//! One sentence after every take (research section 6, rule 3: every take ends with knowledge of
//! results plus one thing to change). Cues favor an external focus and imagery over body
//! instructions, which the user found more useful with their human coach (research 14.15–14.16).
//! The full cue catalog with variants and logging comes in P1-23.

use crate::call_response::{Detail, Outcome, TakeResult};
use crate::score::{BreakKind, DroneScore, MelodyScore, ScaleScore, SirenScore};
use vc_core::Note;

/// Pitch wobble (standard deviation, cents) above which a hit gets a steadiness cue. Vibrato
/// raises this too, but beginners rarely have it on a pitch-matching note.
const WOBBLY_CENTS: f32 = 35.0;
/// Onset this far below the note (cents) counts as a scoop.
const SCOOP_CENTS: f32 = -60.0;

/// Note name of a MIDI number, rounded to the nearest note ("G3").
pub fn note_name(midi: f32) -> String {
    Note::from_midi(midi.round() as i32).map_or_else(|| "?".into(), |n| n.to_string())
}

/// The cue for a scored take.
pub fn after_take(r: &TakeResult) -> String {
    if r.leak {
        return "The mic heard the speakers playing along, so this take is left out. Turn the volume down or use headphones."
            .into();
    }
    match &r.detail {
        Detail::Scale(s) => return scale_cue(r, s),
        Detail::Melody(m) => return melody_cue(r, m),
        Detail::Drone(d) => return drone_cue(r, d),
        Detail::Siren(s) => return siren_cue(r, s),
        Detail::Sustain(_) | Detail::Hiss(_) | Detail::Vowels(_) | Detail::Messa(_) => return battery_cue(r),
        Detail::Phrase(p) => return phrase_cue(r, p),
        Detail::Contrast(s) => {
            let (way, last) = match &r.task {
                crate::Task::Contrast { way, pair, .. } => (*way, *way == pair.ways()[2]),
                _ => ("", false),
            };
            let next = if last {
                "Compare the three below."
            } else {
                "Notice how it felt; the next way is different."
            };
            return match r.outcome {
                Outcome::Silent => SILENT.into(),
                _ if s.held_s < 1.5 => {
                    "Hold it a little longer, about two seconds, so it can be measured.".into()
                }
                _ => format!("Held {:.1} s {way}. {next}", s.held_s),
            };
        }
        Detail::Imitate(i) => return imitate_cue(r, i.as_deref()),
        Detail::Single => {}
    }
    match r.outcome {
        Outcome::Silent => {
            "I couldn't hear you. Sing out a little more, as if to someone across the room.".into()
        }
        Outcome::NoSteadyNote => {
            "Pick one pitch and stay on it for a second, like holding a door open.".into()
        }
        Outcome::Hit => {
            let note = r.note.expect("a hit has a note");
            if note.onset_cents.is_some_and(|c| c < SCOOP_CENTS) {
                "In tune. You slid up into it: next time hear the note in your head first, then land right on it."
                    .into()
            } else if note.steadiness_cents > WOBBLY_CENTS {
                "In tune, but it wavered. Keep the air even, like a slow breath that barely moves a candle flame."
                    .into()
            } else {
                "In tune. Remember how that felt.".into()
            }
        }
        Outcome::Miss => {
            let err = r.cents_error.expect("a miss has an error");
            let semis = (err / 100.0).round() as i32;
            if (semis.abs() == 12 || semis.abs() == 24)
                && (err - semis as f32 * 100.0).abs() <= r.tolerance_cents
            {
                "Right note, different octave. Match the height you heard, not just the note.".into()
            } else if semis.abs() >= 3 {
                let dir = if err > 0.0 { "above" } else { "below" };
                format!(
                    "That was about {} semitones {dir} the tone. Hum it quietly in your head first, then sing it.",
                    semis.abs()
                )
            } else if err > 0.0 {
                "A little high. Let the note settle down onto the tone, like setting a cup on a table.".into()
            } else {
                "A little low. Lift up to meet the tone, like reaching for the top shelf.".into()
            }
        }
    }
}

/// Drone takes: tuning of each degree against the drone.
fn drone_cue(r: &TakeResult, d: &DroneScore) -> String {
    if d.leak {
        return "The mic could hear the drone, so this take's tuning can't be trusted. Use headphones for the drone."
            .into();
    }
    if matches!(r.outcome, Outcome::Silent | Outcome::NoSteadyNote) || d.melody.kept() < d.melody.expected() {
        return melody_cue(r, &d.melody);
    }
    let worst = d
        .degrees
        .iter()
        .filter_map(|g| g.et_cents.map(|c| (g.degree, c)))
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()));
    match worst {
        Some((deg, c)) if c.abs() > r.tolerance_cents => {
            let dir = if c > 0.0 { "high" } else { "low" };
            format!(
                "Degree {deg} came out {:.0} cents {dir} against the drone. Let it settle until the two sounds stop beating, like two ripples going still.",
                c.abs()
            )
        }
        _ => "Locked in with the drone. Listen for that calm, still sound when a note sits right.".into(),
    }
}

/// Interval and melody takes: about the steps between the notes, and the first note when it was too
/// far from the note heard.
fn melody_cue(r: &TakeResult, m: &MelodyScore) -> String {
    let (kept, n) = (m.kept(), m.expected());
    match r.outcome {
        Outcome::Silent => return SILENT.into(),
        Outcome::NoSteadyNote => {
            return "Give each note its own moment, like stepping from stone to stone.".into();
        }
        _ => {}
    }
    if kept < n {
        return format!(
            "You kept {kept} of {n} notes. Next time play the whole tune back in your head before the first note."
        );
    }
    if !m.contour_ok() {
        return "A step went the wrong way. Picture the tune as a path up and down a hill, and follow its shape.".into();
    }
    // The first note counts when it is too far from the note that was heard.
    let start = m.start_cents().filter(|_| !m.started_on_note()).map(|o| {
        let dir = if o > 0.0 { "high" } else { "low" };
        if o.abs() < 100.0 {
            format!("You started about {:.0} cents {dir}, ", o.abs())
        } else {
            let semis = (o / 100.0).round().abs() as i32;
            let unit = if semis == 1 { "semitone" } else { "semitones" };
            format!("You started about {semis} {unit} {dir}, ")
        }
    });
    let e = m.interval_error_cents().unwrap_or(0.0);
    if m.passed() {
        return "Every step landed. Remember the size of those jumps.".into();
    }
    if m.steps_passed()
        && let Some(s) = &start
    {
        return format!(
            "{s}so the tune began on another note, though every step was the right size. Hum the first note back exactly before you move on."
        );
    }
    let text = if e < 0.0 {
        format!(
            "The steps came out about {:.0} cents too narrow. Reach a little further, like stretching for the next stair.",
            -e
        )
    } else {
        format!(
            "The steps came out about {e:.0} cents too wide. Land a little short, like stepping onto a closer stair."
        )
    };
    match start {
        Some(s) => format!("{s}and {}{}", text[..1].to_lowercase(), &text[1..]),
        None => text,
    }
}

/// An imitation: the biggest difference, or praise for a close copy.
fn imitate_cue(r: &TakeResult, s: Option<&crate::imitate::ImitateScore>) -> String {
    match (r.outcome, s) {
        (Outcome::Silent, _) => SILENT.into(),
        (_, None) => "Sing it back with clear notes, so it can be lined up with the recording.".into(),
        (Outcome::Hit, Some(s)) => format!(
            "A close copy ({:.0} of 100). Next time copy the loudness and timing just as closely.",
            s.similarity
        ),
        (_, Some(s)) => match s.differences.first() {
            Some(d) => format!("{d} Listen for that moment in the recording, then sing it again."),
            None => format!("{:.0} of 100. Listen once more and copy it again.", s.similarity),
        },
    }
}

/// A phrase is the singer's own: the sentence says what was heard, not what was wrong.
fn phrase_cue(r: &TakeResult, p: &crate::phrase::PhraseScore) -> String {
    match r.outcome {
        Outcome::Silent => SILENT.into(),
        Outcome::Miss => "That was very short. Sing the whole line, as if telling someone a story.".into(),
        _ => {
            let range = match (p.low_midi, p.high_midi) {
                (Some(lo), Some(hi)) if hi - lo >= 1.0 => {
                    format!(", from {} up to {}", note_name(lo), note_name(hi))
                }
                _ => String::new(),
            };
            format!(
                "{:.1} s of singing{range}. Listen back to how it rose and fell; next time shape one moment on purpose.",
                p.span_s
            )
        }
    }
}

/// Battery takes measure more than they train, so the sentence reports what was measured and
/// keeps any advice gentle (never "longer" at the cost of strain).
fn battery_cue(r: &TakeResult) -> String {
    match &r.detail {
        Detail::Hiss(h) if r.outcome == Outcome::Silent => format!(
            "I couldn't hear the \"{}\". Make it a little louder than the room, steady like a tyre losing air.",
            h.sound
        ),
        Detail::Hiss(h) => format!(
            "\"{}\" for {:.1} s. Next time, the same easy breath; there is no prize for squeezing out the last of the air.",
            h.sound, h.longest_s
        ),
        _ if r.outcome == Outcome::Silent => SILENT.into(),
        Detail::Sustain(s) if s.min_s.is_none() => format!(
            "You held it for {:.1} s. That is your number for today: stop before it strains next time too.",
            s.held_s
        ),
        Detail::Sustain(s) => match r.outcome {
            Outcome::Hit => {
                format!("Held {:.1} s, in tune. Let it float like a balloon on a string.", s.held_s)
            }
            Outcome::Miss => {
                let dir = if r.cents_error.unwrap_or(0.0) > 0.0 { "high" } else { "low" };
                format!("Held {:.1} s, but a little {dir}. Hear the note first, then lean into it.", s.held_s)
            }
            _ => format!("{:.1} s of voice. Settle on one pitch and stay there, like a held door.", s.held_s),
        },
        Detail::Vowels(Some(v)) if v.voiced_share < 0.7 => {
            "Keep the sound going through every vowel, like one long ribbon changing colour.".into()
        }
        Detail::Vowels(_) => {
            "Through all five vowels on one note. Let only the mouth change, the note stays put.".into()
        }
        Detail::Messa(Some(m)) if m.rise_db.min(m.fall_db) < 6.0 => format!(
            "The swell grew {:.0} dB and came back {:.0} dB. Start softer, like a wave coming in from far away.",
            m.rise_db, m.fall_db
        ),
        Detail::Messa(Some(m)) if !(0.2..=0.8).contains(&m.peak_at) => {
            "The loudest moment came early or late. Aim it at the middle, like the top of a hill.".into()
        }
        Detail::Messa(Some(m)) => match m.cents_per_10db {
            Some(c) if c.abs() >= 15.0 => format!(
                "A good swell ({:.0} dB up). The pitch went {} as it got louder: keep it level, like a car on cruise control up a hill.",
                m.rise_db.min(m.fall_db),
                if c < 0.0 { "flat" } else { "sharp" }
            ),
            _ => format!("A good swell ({:.0} dB up and back), and the note held.", m.rise_db.min(m.fall_db)),
        },
        Detail::Messa(None) => "Hold the note longer, soft to loud and back, about eight seconds.".into(),
        _ => SILENT.into(),
    }
}

const SILENT: &str = "I couldn't hear you. Sing out a little more, as if to someone across the room.";

fn scale_cue(r: &TakeResult, s: &ScaleScore) -> String {
    let n = s.notes.len();
    match r.outcome {
        Outcome::Silent => SILENT.into(),
        Outcome::NoSteadyNote => {
            "Give every note its own place: separate steps, like walking up and down stairs, not a slide."
                .into()
        }
        Outcome::Hit if s.hits() == n => format!("All {n} notes in tune. Remember how that felt."),
        Outcome::Hit => {
            let off: Vec<String> =
                s.notes.iter().filter(|x| !x.hit).map(|x| note_name(x.target_midi)).collect();
            format!(
                "{} of {n} in tune: a pass. Still off: {}. Hear it before you sing it.",
                s.hits(),
                off.join(", ")
            )
        }
        Outcome::Miss => {
            let sung = s.notes.iter().filter(|x| x.note.is_some()).count();
            if sung < n {
                return format!(
                    "You sang {sung} of the {n} notes. One clear step per note, like stairs: up five, back down."
                );
            }
            let off: Vec<f32> = s.notes.iter().filter(|x| !x.hit).filter_map(|x| x.cents_error).collect();
            let flat = off.iter().filter(|c| **c < 0.0).count();
            let top = s.notes.iter().max_by(|a, b| a.target_midi.total_cmp(&b.target_midi));
            if let Some(t) = top.filter(|t| !t.hit && t.cents_error.is_some_and(|c| c < 0.0)) {
                format!(
                    "{} of {n} in tune. The top note ({}) was low: step up onto it, like onto a high stair.",
                    s.hits(),
                    note_name(t.target_midi)
                )
            } else if flat * 10 >= off.len() * 7 {
                format!(
                    "{} of {n} in tune; the rest were low. Lift each note to meet the one you heard.",
                    s.hits()
                )
            } else if (off.len() - flat) * 10 >= off.len() * 7 {
                format!(
                    "{} of {n} in tune; the rest were high. Let each note settle down onto the one you heard.",
                    s.hits()
                )
            } else {
                format!(
                    "{} of {n} in tune. Hear the whole pattern in your head first, then sing it.",
                    s.hits()
                )
            }
        }
    }
}

fn siren_cue(r: &TakeResult, s: &SirenScore) -> String {
    let first_break = s.breaks.iter().find(|b| b.kind == BreakKind::Jump).or(s.breaks.first());
    match r.outcome {
        Outcome::Silent => SILENT.into(),
        Outcome::Hit => match first_break {
            Some(b) => format!(
                "You reached the top, with a {} near {}. Next time go through that spot lighter, as if on \"oo\" through a straw.",
                if b.kind == BreakKind::Jump { "flip" } else { "break" },
                note_name(b.from_midi.min(b.to_midi))
            ),
            None => "Smooth all the way to the top and back. Remember how easy that felt.".into(),
        },
        Outcome::Miss | Outcome::NoSteadyNote => {
            let short = r.cents_error.map_or(0, |c| (-c / 100.0).round().max(1.0) as i32);
            format!(
                "You turned back about {short} semitone{} below the top ({}). Keep the glide going, light and easy, like a siren fading into the distance.",
                if short == 1 { "" } else { "s" },
                note_name(s.top_midi)
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vc_dsp::notes::{Segmentation, SungNote};

    fn result(outcome: Outcome, err: Option<f32>, onset: Option<f32>, steadiness: f32) -> TakeResult {
        let note = err.map(|e| SungNote {
            voiced_start_s: 0.0,
            start_s: 0.1,
            end_s: 1.0,
            midi: 57.0 + e / 100.0,
            steadiness_cents: steadiness,
            drift_cents: 0.0,
            onset_cents: onset,
        });
        TakeResult {
            target_midi: 57.0,
            task: crate::task::Task::Single { target: 57.0 },
            detail: Detail::Single,
            tolerance_cents: 30.0,
            outcome,
            note,
            cents_error: err,
            voiced_s: 1.0,
            segmentation: Segmentation::default(),
            leak: false,
        }
    }

    #[test]
    fn each_kind_of_take_gets_a_fitting_cue() {
        assert!(after_take(&result(Outcome::Silent, None, None, 0.0)).contains("couldn't hear"));
        assert!(after_take(&result(Outcome::NoSteadyNote, None, None, 0.0)).contains("one pitch"));
        assert_eq!(
            after_take(&result(Outcome::Hit, Some(5.0), Some(-5.0), 10.0)),
            "In tune. Remember how that felt."
        );
        assert!(after_take(&result(Outcome::Hit, Some(5.0), Some(-120.0), 10.0)).contains("slid up"));
        assert!(after_take(&result(Outcome::Hit, Some(5.0), None, 50.0)).contains("wavered"));
        assert!(after_take(&result(Outcome::Miss, Some(60.0), None, 10.0)).contains("high"));
        assert!(after_take(&result(Outcome::Miss, Some(-60.0), None, 10.0)).contains("low"));
        assert!(after_take(&result(Outcome::Miss, Some(-1210.0), None, 10.0)).contains("octave"));
        let far = after_take(&result(Outcome::Miss, Some(-480.0), None, 10.0));
        assert!(far.contains("5 semitones below"), "{far}");
    }
}
