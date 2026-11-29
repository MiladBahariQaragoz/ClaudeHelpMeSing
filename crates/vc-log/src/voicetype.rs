//! Voice type estimate (P2-14): a spread of probability over the six usual voice types, never a
//! verdict.
//!
//! Each piece of evidence the voice map has (where the usual range starts and ends, where the
//! comfortable band sits, where sirens flip register on the way up, the apparent vocal tract
//! length) is compared with typical values for each type. The typical values are broad textbook
//! figures, so each gets a wide spread. The result is tempered while the evidence is thin: with
//! few sessions or few kinds of evidence the spread stays wide, whatever the numbers say.
//!
//! Drill defaults never follow this estimate; they follow the measured range.

use crate::map::VoiceMap;
use serde::Serialize;

pub const TYPES: [&str; 6] = ["bass", "baritone", "tenor", "alto", "mezzo", "soprano"];

/// Typical values per type (MIDI, or cm for the tract), in `TYPES` order, and the spread used.
/// Lowest comfortable range note: bass about F2, soprano about C4.
const RANGE_LOW: ([f64; 6], f64) = ([41.0, 43.0, 47.0, 53.0, 56.0, 59.0], 3.0);
/// Top of the usual range; wide, because untrained singers rarely go to their top.
const RANGE_HIGH: ([f64; 6], f64) = ([60.0, 64.0, 67.0, 72.0, 76.0, 79.0], 5.0);
/// Middle of the comfortable band.
const BAND_MIDDLE: ([f64; 6], f64) = ([50.0, 53.0, 57.0, 62.0, 65.0, 68.0], 3.5);
/// Register flip on the way up: men flip near their upper passaggio (bass about C4, tenor about
/// G4); women's chest-to-head flip sits near E4–F4 whatever the type.
const BREAK_UP: ([f64; 6], f64) = ([60.0, 63.0, 67.0, 65.0, 65.0, 66.0], 2.5);
/// Apparent vocal tract length from formant spacing, cm. Wide: on an open sung "ah" the spacing
/// reads short (the user's low voice gave 15.4 cm), so it only nudges.
const TRACT: ([f64; 6], f64) = ([18.5, 17.8, 17.0, 15.8, 15.3, 14.8], 1.5);

/// Sessions after which the evidence counts in full.
const FULL_SESSIONS: f64 = 10.0;
/// The most any one type may get while there are fewer than five sessions.
const THIN_CAP: f64 = 0.5;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VoiceTypeEstimate {
    /// Every type with its probability, most likely first (they add up to 1).
    pub types: Vec<TypeChance>,
    /// "low", "medium" or "high".
    pub confidence: String,
    pub sessions: u32,
    /// The evidence used, in words.
    pub evidence: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TypeChance {
    pub voice_type: String,
    pub p: f64,
}

/// What the estimate reads, each piece optional.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Evidence {
    pub range_low: Option<f64>,
    pub range_high: Option<f64>,
    pub band_middle: Option<f64>,
    pub break_up: Option<f64>,
    pub tract_cm: Option<f64>,
}

impl Evidence {
    /// From the voice map. The comfortable band counts only when the practised notes span an
    /// octave or more (else it only shows what was drilled), and the break only when it was seen
    /// going up.
    pub fn from_map(m: &VoiceMap) -> Self {
        let band = m.comfortable.as_ref().filter(|b| b.practised_span >= 12);
        let break_up = m.breaks.iter().filter(|b| b.going_up > 0).max_by_key(|b| b.going_up).map(|b| b.midi);
        Self {
            range_low: m.range_midi.map(|r| r[0]),
            range_high: m.range_midi.map(|r| r[1]),
            band_middle: band.map(|b| f64::from(b.low_midi + b.high_midi) / 2.0),
            break_up,
            tract_cm: m.vtl_cm,
        }
    }

    fn pieces(&self) -> Vec<(f64, ([f64; 6], f64))> {
        [
            (self.range_low, RANGE_LOW),
            (self.range_high, RANGE_HIGH),
            (self.band_middle, BAND_MIDDLE),
            (self.break_up, BREAK_UP),
            (self.tract_cm, TRACT),
        ]
        .into_iter()
        .filter_map(|(v, t)| Some((v?, t)))
        .collect()
    }
}

fn note(midi: f64) -> String {
    let r = midi.round() as i32;
    vc_core::Note::from_midi(r).map_or_else(|| format!("MIDI {r}"), |n| n.to_string())
}

/// The estimate from the evidence over `sessions` sessions; `None` with no evidence at all.
pub fn estimate(e: &Evidence, sessions: u32) -> Option<VoiceTypeEstimate> {
    let pieces = e.pieces();
    if pieces.is_empty() {
        return None;
    }
    // Log-likelihood per type: Gaussian around each typical value.
    let mut log_l = [0.0f64; 6];
    for (v, (typical, sd)) in &pieces {
        for (l, t) in log_l.iter_mut().zip(typical) {
            *l += -0.5 * ((v - t) / sd).powi(2);
        }
    }
    // Temper while evidence is thin: fewer sessions and fewer kinds of evidence flatten it.
    let weight = (f64::from(sessions) / FULL_SESSIONS).min(1.0) * (pieces.len() as f64 / 3.0).min(1.0);
    let top = log_l.iter().copied().fold(f64::MIN, f64::max);
    let raw: Vec<f64> = log_l.iter().map(|l| ((l - top) * weight).exp()).collect();
    let sum: f64 = raw.iter().sum();
    let mut p: Vec<f64> = raw.iter().map(|x| x / sum).collect();
    if sessions < 5 {
        // Blend with an even spread until no type passes the cap.
        let max = p.iter().copied().fold(0.0, f64::max);
        if max > THIN_CAP {
            let even = 1.0 / 6.0;
            let a = (THIN_CAP - even) / (max - even);
            p.iter_mut().for_each(|x| *x = even + a * (*x - even));
        }
    }
    let mut types: Vec<TypeChance> = TYPES
        .iter()
        .zip(&p)
        .map(|(t, &p)| TypeChance { voice_type: (*t).into(), p: (p * 100.0).round() / 100.0 })
        .collect();
    types.sort_by(|a, b| b.p.total_cmp(&a.p));
    let best = types[0].p;
    let confidence = if sessions < 5 || pieces.len() < 2 {
        "low"
    } else if sessions < 15 || pieces.len() < 3 || best < 0.6 {
        "medium"
    } else {
        "high"
    };
    let mut evidence = Vec::new();
    if let (Some(lo), Some(hi)) = (e.range_low, e.range_high) {
        evidence.push(format!("usual siren range {}–{}", note(lo), note(hi)));
    }
    if let Some(b) = e.band_middle {
        evidence.push(format!("comfortable band centred near {}", note(b)));
    }
    if let Some(b) = e.break_up {
        evidence.push(format!("register flip going up near {}", note(b)));
    }
    if let Some(t) = e.tract_cm {
        evidence.push(format!("vocal tract about {t:.1} cm from formant spacing"));
    }
    Some(VoiceTypeEstimate { types, confidence: confidence.into(), sessions, evidence })
}

/// One line for the digest.
pub fn render(v: &VoiceTypeEstimate) -> String {
    let top: Vec<String> =
        v.types.iter().take(3).map(|t| format!("{} {:.0}%", t.voice_type, t.p * 100.0)).collect();
    format!(
        "Voice type (an estimate, {} confidence after {} session{}; drills follow the measured range, not this): {}. From: {}.",
        v.confidence,
        v.sessions,
        if v.sessions == 1 { "" } else { "s" },
        top.join(", "),
        v.evidence.join("; ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn low_voice() -> Evidence {
        Evidence {
            range_low: Some(42.0),
            range_high: Some(61.0),
            band_middle: Some(51.0),
            break_up: Some(61.0),
            tract_cm: Some(18.2),
        }
    }

    fn high_voice() -> Evidence {
        Evidence {
            range_low: Some(57.0),
            range_high: Some(77.0),
            band_middle: Some(66.0),
            break_up: Some(65.0),
            tract_cm: Some(15.0),
        }
    }

    fn side(v: &VoiceTypeEstimate, types: &[&str]) -> f64 {
        v.types.iter().filter(|t| types.contains(&t.voice_type.as_str())).map(|t| t.p).sum()
    }

    #[test]
    fn a_low_and_a_high_voice_land_on_the_right_side() {
        let low = estimate(&low_voice(), 12).unwrap();
        assert!(side(&low, &["bass", "baritone"]) > 0.8, "{low:#?}");
        assert_eq!(low.confidence, "medium");
        let high = estimate(&high_voice(), 20).unwrap();
        assert!(side(&high, &["mezzo", "soprano"]) > 0.8, "{high:#?}");
        // Mezzo and soprano share it, so no single type is likely enough for "high".
        assert_eq!(high.confidence, "medium");
        assert!((high.types.iter().map(|t| t.p).sum::<f64>() - 1.0).abs() < 0.03);
    }

    #[test]
    fn one_session_gives_low_confidence_and_a_wide_spread() {
        let v = estimate(&low_voice(), 1).unwrap();
        assert_eq!(v.confidence, "low");
        assert!(v.types[0].p <= THIN_CAP + 0.01, "{v:#?}");
        // Still leaning the right way.
        assert!(side(&v, &["bass", "baritone"]) > side(&v, &["mezzo", "soprano"]));
        // One kind of evidence only: low too.
        let thin = Evidence { tract_cm: Some(18.0), ..Evidence::default() };
        assert_eq!(estimate(&thin, 30).unwrap().confidence, "low");
        assert_eq!(estimate(&Evidence::default(), 30), None);
    }
}
