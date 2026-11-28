//! One sentence after every take (research section 6, rule 3: every take ends with knowledge of
//! results plus one thing to change). Cues favor an external focus and imagery over body
//! instructions, which the user found more useful with their human coach (research 14.15–14.16).
//! The full cue catalog with variants and logging comes in P1-23.

use crate::call_response::{Outcome, TakeResult};

/// Pitch wobble (standard deviation, cents) above which a hit gets a steadiness cue. Vibrato
/// raises this too, but beginners rarely have it on a pitch-matching note.
const WOBBLY_CENTS: f32 = 35.0;
/// Onset this far below the note (cents) counts as a scoop.
const SCOOP_CENTS: f32 = -60.0;

/// The cue for a scored take.
pub fn after_take(r: &TakeResult) -> String {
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
            tolerance_cents: 30.0,
            outcome,
            note,
            cents_error: err,
            voiced_s: 1.0,
            segmentation: Segmentation::default(),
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
