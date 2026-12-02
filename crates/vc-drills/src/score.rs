//! Scoring for scale and siren takes (pitch matching is scored in [`crate::call_response`]).

use vc_dsp::notes::{PitchPoint, SungNote};

/// One expected note of a scale take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleNote {
    pub target_midi: f32,
    /// The held note matched to it, if any.
    pub note: Option<SungNote>,
    /// Cents from the target (positive = sharp).
    pub cents_error: Option<f32>,
    /// Within tolerance.
    pub hit: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScaleScore {
    pub notes: Vec<ScaleNote>,
    /// Held notes that matched no expected note.
    pub extra_notes: u32,
}

/// Share of the pattern notes that must be in tune for a scale take to count as a hit: 7 of 9.
/// All nine was too strict for a beginner (the user's first ten scales all missed with 4–7 notes in
/// tune), and the coach aims for about 70% hits.
pub const SCALE_PASS_SHARE: f32 = 7.0 / 9.0;

impl ScaleScore {
    pub fn hits(&self) -> usize {
        self.notes.iter().filter(|n| n.hit).count()
    }

    /// Enough notes in tune for a hit ([`SCALE_PASS_SHARE`]).
    pub fn passed(&self) -> bool {
        !self.notes.is_empty() && self.hits() as f32 >= SCALE_PASS_SHARE * self.notes.len() as f32 - 1e-4
    }
}

/// Matching costs, semitones: a sung note this far off is still "that note, badly sung" rather
/// than a missed note plus an extra one.
const SKIP_EXPECTED: f32 = 3.5;
const SKIP_SUNG: f32 = 3.0;
const MAX_MATCH: f32 = 6.0;

/// Matches held notes to the expected notes in order (edit-distance alignment on pitch).
pub fn score_scale(expected: &[f32], sung: &[SungNote], tolerance_cents: f32) -> ScaleScore {
    let (n, m) = (expected.len(), sung.len());
    let cost = |i: usize, j: usize| (sung[j].midi - expected[i]).abs().min(MAX_MATCH);
    // d[i][j]: best cost aligning the first i expected with the first j sung notes.
    let mut d = vec![vec![0.0f32; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i as f32 * SKIP_EXPECTED;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j as f32 * SKIP_SUNG;
    }
    for i in 1..=n {
        for j in 1..=m {
            d[i][j] = (d[i - 1][j - 1] + cost(i - 1, j - 1))
                .min(d[i - 1][j] + SKIP_EXPECTED)
                .min(d[i][j - 1] + SKIP_SUNG);
        }
    }
    let mut matched: Vec<Option<usize>> = vec![None; n];
    let (mut i, mut j) = (n, m);
    let mut extra = 0;
    while i > 0 || j > 0 {
        if i > 0 && j > 0 && (d[i][j] - (d[i - 1][j - 1] + cost(i - 1, j - 1))).abs() < 1e-4 {
            matched[i - 1] = Some(j - 1);
            i -= 1;
            j -= 1;
        } else if i > 0 && (j == 0 || (d[i][j] - (d[i - 1][j] + SKIP_EXPECTED)).abs() < 1e-4) {
            i -= 1;
        } else {
            extra += 1;
            j -= 1;
        }
    }
    let notes = expected
        .iter()
        .zip(&matched)
        .map(|(&target, m)| {
            let note = m.map(|j| sung[j]);
            let cents_error = note.map(|s| s.cents_error(target));
            ScaleNote {
                target_midi: target,
                note,
                cents_error,
                hit: cents_error.is_some_and(|c| c.abs() <= tolerance_cents),
            }
        })
        .collect();
    ScaleScore { notes, extra_notes: extra }
}

/// One step between two consecutive expected notes of a melody take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MelodyStep {
    /// Index of the first note of the step in the melody (the second is `from + 1`).
    pub from: usize,
    /// Asked step, semitones (negative = down).
    pub expected_semitones: f32,
    /// Sung step between the two matched notes, cents; `None` when either note is missing.
    pub sung_cents: Option<f32>,
    /// Sung step minus asked step, cents (negative = the step came out smaller going up, or larger
    /// going down: too low on the second note either way).
    pub error_cents: Option<f32>,
    /// The sung step goes the same way as the asked one (a repeated note: within 50 cents).
    pub contour_ok: Option<bool>,
    /// The step's error is within tolerance.
    pub hit: bool,
}

/// Scoring of a melody take (interval and melody drills, P5-03).
#[derive(Clone, Debug, PartialEq)]
pub struct MelodyScore {
    /// Note by note against the asked pitches, matched after allowing for the singer starting off
    /// pitch (so a transposed melody still matches note for note).
    pub scale: ScaleScore,
    /// Median offset of the sung notes from the asked ones, cents: where the singer started from.
    pub offset_cents: Option<f32>,
    pub steps: Vec<MelodyStep>,
}

impl MelodyScore {
    /// Notes the singer sang (in tune or not).
    pub fn kept(&self) -> usize {
        self.scale.notes.iter().filter(|n| n.note.is_some()).count()
    }

    pub fn expected(&self) -> usize {
        self.scale.notes.len()
    }

    /// Median step error over the sung steps, cents.
    pub fn interval_error_cents(&self) -> Option<f32> {
        median(self.steps.iter().filter_map(|s| s.error_cents).collect())
    }

    /// Every step that could be judged went the right way, and at least one could.
    pub fn contour_ok(&self) -> bool {
        let judged: Vec<bool> = self.steps.iter().filter_map(|s| s.contour_ok).collect();
        !judged.is_empty() && judged.iter().all(|&ok| ok)
    }

    /// The first sung note against the first asked one, cents (`None` when it was not sung).
    pub fn start_cents(&self) -> Option<f32> {
        self.scale.notes.first()?.cents_error
    }

    /// The first note landed within tolerance of the note that was heard: near enough that it is
    /// still that note. An echo that starts further off is singing a different tune.
    pub fn started_on_note(&self) -> bool {
        self.scale.notes.first().is_some_and(|n| n.hit)
    }

    /// A hit: every note sung, the first one within tolerance of the asked note, every step the
    /// right way, and at least [`SCALE_PASS_SHARE`] of the steps within tolerance. Where the later
    /// notes sit does not count on its own: after the first note, it is about the steps.
    pub fn passed(&self) -> bool {
        self.started_on_note() && self.steps_passed()
    }

    /// Everything of a hit apart from the first note: every note sung, every step the right way
    /// and enough steps within tolerance.
    pub fn steps_passed(&self) -> bool {
        let hits = self.steps.iter().filter(|s| s.hit).count() as f32;
        self.kept() == self.expected()
            && self.contour_ok()
            && hits >= SCALE_PASS_SHARE * self.steps.len() as f32 - 1e-4
    }
}

fn median(mut v: Vec<f32>) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { 0.5 * (v[n / 2 - 1] + v[n / 2]) })
}

/// Scores a sung melody: matches held notes to the asked notes (allowing for a constant offset, so
/// a singer who started a third low still has every note matched), then judges every step between
/// consecutive asked notes by the sung interval (research: interval errors do not depend on where
/// the singer started).
pub fn score_melody(expected: &[f32], sung: &[SungNote], tolerance_cents: f32) -> MelodyScore {
    // First pass on absolute pitch, then again with the median offset taken out.
    let first = score_scale(expected, sung, tolerance_cents);
    let offset = median(first.notes.iter().filter_map(|n| n.note.map(|s| s.midi - n.target_midi)).collect());
    let matched = match offset {
        Some(o) if o.abs() >= 0.5 => {
            let shifted: Vec<f32> = expected.iter().map(|e| e + o).collect();
            let s = score_scale(&shifted, sung, tolerance_cents);
            // Errors stay against the asked pitches.
            let notes = s
                .notes
                .iter()
                .zip(expected)
                .map(|(n, &target)| {
                    let cents_error = n.note.map(|x| x.cents_error(target));
                    ScaleNote {
                        target_midi: target,
                        note: n.note,
                        cents_error,
                        hit: cents_error.is_some_and(|c| c.abs() <= tolerance_cents),
                    }
                })
                .collect();
            ScaleScore { notes, extra_notes: s.extra_notes }
        }
        _ => first,
    };
    let offset_cents = median(
        matched.notes.iter().filter_map(|n| n.note.map(|s| (s.midi - n.target_midi) * 100.0)).collect(),
    );
    let steps = matched
        .notes
        .windows(2)
        .enumerate()
        .map(|(from, w)| {
            let expected_semitones = w[1].target_midi - w[0].target_midi;
            let sung_cents = match (w[0].note, w[1].note) {
                (Some(a), Some(b)) => Some((b.midi - a.midi) * 100.0),
                _ => None,
            };
            let error_cents = sung_cents.map(|c| c - expected_semitones * 100.0);
            let contour_ok = sung_cents.map(|c| {
                if expected_semitones.abs() < 0.01 {
                    c.abs() <= 50.0
                } else {
                    c.signum() == expected_semitones.signum() && c.abs() >= 50.0
                }
            });
            let hit = error_cents.is_some_and(|e| e.abs() <= tolerance_cents);
            MelodyStep { from, expected_semitones, sung_cents, error_cents, contour_ok, hit }
        })
        .collect();
    MelodyScore { scale: matched, offset_cents, steps }
}

/// One sung note of a drone take against the drone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DroneDegree {
    /// Major-scale degree (1–8, 8 = the octave).
    pub degree: i32,
    /// Against equal temperament (the reference notes), cents.
    pub et_cents: Option<f32>,
    /// Against the pure (just) interval over the drone, cents.
    pub just_cents: Option<f32>,
}

/// Scoring of a drone take (P5-07).
#[derive(Clone, Debug, PartialEq)]
pub struct DroneScore {
    pub tonic_midi: f32,
    /// The pattern as a melody (notes, steps, kept).
    pub melody: MelodyScore,
    pub degrees: Vec<DroneDegree>,
    /// The mic heard the drone in the silent gap before the turn: the take's tuning cannot be
    /// trusted (the drone plays through speakers, or headphones leak).
    pub leak: bool,
}

impl DroneScore {
    /// Every note sung and at least [`SCALE_PASS_SHARE`] of them in tune against the drone (equal
    /// temperament), and no leak.
    pub fn passed(&self) -> bool {
        !self.leak && self.melody.kept() == self.melody.expected() && self.melody.scale.passed()
    }
}

/// Scores a drone take: the pattern note by note against equal temperament and just intonation,
/// and whether the mic heard the drone in the gap (`gap` points, where only the drone plays).
pub fn score_drone(
    tonic: f32,
    notes: &[f32],
    sung: &[SungNote],
    gap: &[PitchPoint],
    tolerance_cents: f32,
) -> DroneScore {
    let melody = score_melody(notes, sung, tolerance_cents);
    let degrees = melody
        .scale
        .notes
        .iter()
        .map(|n| {
            let semis = (n.target_midi - tonic).round() as i32;
            let degree = crate::theory::Mode::Major
                .steps()
                .iter()
                .position(|&s| s == semis.rem_euclid(12))
                .map_or(0, |k| k as i32 + 1 + 7 * semis.div_euclid(12));
            let just = crate::theory::just_cents(degree);
            DroneDegree {
                degree,
                et_cents: n.cents_error,
                just_cents: n.note.zip(just).map(|(s, j)| (s.midi - tonic) * 100.0 - j),
            }
        })
        .collect();
    DroneScore { tonic_midi: tonic, melody, degrees, leak: drone_leak(gap, tonic) }
}

/// The mic hears the drone: in the gap (where only the drone plays) at least 40% of the frames
/// have a pitch, and at least 60% of those sit within 50 cents of the drone or an octave of it.
pub fn drone_leak(gap: &[PitchPoint], tonic: f32) -> bool {
    heard_reference(gap, |_| Some(tonic))
}

/// The mic hears what the speakers play: of the frames where `playing` (time → MIDI) has a note
/// sounding and the singer is silent, at least 40% have a pitch, and at least 60% of those sit
/// within 50 cents of the note sounding or an octave of it.
pub fn heard_reference(points: &[PitchPoint], playing: impl Fn(f64) -> Option<f32>) -> bool {
    let sounding: Vec<(Option<f32>, f32)> =
        points.iter().filter_map(|p| playing(p.t).map(|m| (p.midi, m))).collect();
    if sounding.is_empty() {
        return false;
    }
    let voiced: Vec<(f32, f32)> = sounding.iter().filter_map(|&(p, m)| p.map(|p| (p, m))).collect();
    if (voiced.len() as f32) < 0.4 * sounding.len() as f32 {
        return false;
    }
    let near = voiced
        .iter()
        .filter(|&&(p, m)| {
            let d = (p - m).rem_euclid(12.0);
            d.min(12.0 - d) <= 0.5
        })
        .count();
    near as f32 >= 0.6 * voiced.len() as f32
}

/// A sudden change during a siren: where the voice flips register, or cuts out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Break {
    pub t: f64,
    pub from_midi: f32,
    pub to_midi: f32,
    pub kind: BreakKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakKind {
    /// The pitch jumped (typically a register flip).
    Jump,
    /// The voice cut out briefly mid-siren.
    Gap,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SirenScore {
    pub top_midi: f32,
    /// Lowest and highest pitch reached (smoothed; single-frame tracker errors do not count).
    pub low_midi: Option<f32>,
    pub high_midi: Option<f32>,
    /// The top reached the target band (within tolerance below the top, or higher).
    pub reached: bool,
    pub breaks: Vec<Break>,
}

/// Smoothing window for the siren contour that breaks are found on (median), frames.
const SMOOTH: usize = 5;
/// A wider median (frames) that the range points are checked against: a point of the breaks
/// contour further than [`RANGE_OUTLIER_SEMITONES`] from it is a tracker glitch (the user's siren,
/// 2026-11-29: 50 ms an octave down at the end counted as reaching C2), not range. The range itself
/// keeps the narrow contour, so the top of the siren is not shaved off.
const SMOOTH_RANGE: usize = 15;
const RANGE_OUTLIER_SEMITONES: f32 = 3.0;
/// A change this large (semitones) within [`JUMP_WINDOW_S`] is a break, not a glide: a fast siren
/// moves about one semitone in that time, and the tracker spreads a real flip over a few frames.
const JUMP_SEMITONES: f32 = 2.0;
const JUMP_WINDOW_S: f64 = 0.04;
/// Voice cut-outs between these lengths (seconds) mid-siren are breaks; shorter ones are tracker
/// dropouts inside the glide, longer ones are breaths.
const GAP_S: (f64, f64) = (0.06, 0.4);

/// Median-smooths one voiced run onto `contour` (breaks) and `range` (range reached).
fn smooth_run(run: &mut Vec<(f64, f32)>, contour: &mut Vec<Vec<(f64, f32)>>, range: &mut Vec<f32>) {
    if run.is_empty() {
        return;
    }
    let narrow = median_smooth(run, SMOOTH);
    let wide = median_smooth(run, SMOOTH_RANGE);
    range.extend(
        narrow
            .iter()
            .zip(&wide)
            .filter(|(n, w)| (n.1 - w.1).abs() < RANGE_OUTLIER_SEMITONES)
            .map(|(n, _)| n.1),
    );
    contour.push(narrow);
    run.clear();
}

/// Running median over `width` frames.
fn median_smooth(run: &[(f64, f32)], width: usize) -> Vec<(f64, f32)> {
    (0..run.len())
        .map(|k| {
            let a = k.saturating_sub(width / 2);
            let b = (k + width / 2 + 1).min(run.len());
            let mut w: Vec<f32> = run[a..b].iter().map(|p| p.1).collect();
            w.sort_by(f32::total_cmp);
            (run[k].0, w[w.len() / 2])
        })
        .collect()
}

/// Scores a siren from the pitch points of the singing window (10 ms apart, time order).
pub fn score_siren(points: &[PitchPoint], top: f32, tolerance_cents: f32, hop_s: f64) -> SirenScore {
    // Smoothed contour per voiced run, so a one-frame octave error does not count as range.
    let mut runs: Vec<Vec<(f64, f32)>> = Vec::new();
    let mut range: Vec<f32> = Vec::new();
    let mut breaks = Vec::new();
    let mut run: Vec<(f64, f32)> = Vec::new();
    let mut last_voiced: Option<(f64, f32)> = None;
    for p in points {
        let Some(m) = p.midi else { continue };
        if let Some((t, prev)) = last_voiced {
            let gap = p.t - t - hop_s;
            if gap >= GAP_S.0 - 1e-9 {
                smooth_run(&mut run, &mut runs, &mut range);
                if gap < GAP_S.1 {
                    breaks.push(Break { t, from_midi: prev, to_midi: m, kind: BreakKind::Gap });
                }
            }
        }
        run.push((p.t, m));
        last_voiced = Some((p.t, m));
    }
    smooth_run(&mut run, &mut runs, &mut range);
    for r in &runs {
        let mut k = 0;
        while k < r.len() {
            let (t, a) = r[k];
            // The first point at least the window later, if it is not much later (a dropout).
            let Some(j) = (k + 1..r.len()).find(|&j| r[j].0 - t >= JUMP_WINDOW_S - 1e-9) else { break };
            let (tb, b) = r[j];
            let step = (b - a).abs();
            if tb - t <= 2.0 * JUMP_WINDOW_S && step >= JUMP_SEMITONES && !(11.0..=13.0).contains(&step) {
                breaks.push(Break { t, from_midi: a, to_midi: b, kind: BreakKind::Jump });
                k = j + 1;
            } else {
                k += 1;
            }
        }
    }
    breaks.sort_by(|a, b| a.t.total_cmp(&b.t));
    let low = range.iter().copied().min_by(f32::total_cmp);
    let high = range.iter().copied().max_by(f32::total_cmp);
    SirenScore {
        top_midi: top,
        low_midi: low,
        high_midi: high,
        reached: high.is_some_and(|h| h >= top - tolerance_cents / 100.0),
        breaks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(midi: f32, start: f64) -> SungNote {
        SungNote {
            voiced_start_s: start,
            start_s: start,
            end_s: start + 0.4,
            midi,
            steadiness_cents: 5.0,
            drift_cents: 0.0,
            onset_cents: None,
        }
    }

    const SCALE: [f32; 9] = [48.0, 50.0, 52.0, 53.0, 55.0, 53.0, 52.0, 50.0, 48.0];

    #[test]
    fn a_scale_passes_with_seven_of_nine_notes_in_tune() {
        let with_off = |off: usize| {
            let sung: Vec<SungNote> = SCALE
                .iter()
                .enumerate()
                .map(|(i, &m)| note(if i < off { m + 1.0 } else { m }, i as f64 * 0.5))
                .collect();
            score_scale(&SCALE, &sung, 50.0)
        };
        assert!(with_off(0).passed());
        assert!(with_off(2).passed(), "7 of 9");
        assert!(!with_off(3).passed(), "6 of 9");
        assert!(!score_scale(&SCALE, &[], 50.0).passed());
    }

    #[test]
    fn a_clean_scale_matches_note_for_note() {
        let sung: Vec<SungNote> =
            SCALE.iter().enumerate().map(|(i, &m)| note(m + 0.1, i as f64 * 0.5)).collect();
        let s = score_scale(&SCALE, &sung, 30.0);
        assert_eq!(s.hits(), 9);
        assert_eq!(s.extra_notes, 0);
        assert!(s.notes.iter().all(|n| (n.cents_error.unwrap() - 10.0).abs() < 0.01));
    }

    #[test]
    fn missing_flat_and_extra_notes_are_placed_right() {
        // The fourth note (53) skipped, the top note sung a semitone flat, a stray note at the end.
        let mut sung: Vec<f32> = SCALE.to_vec();
        sung.remove(3);
        sung[3] = 54.0; // was 55
        sung.push(60.0);
        let sung: Vec<SungNote> = sung.iter().enumerate().map(|(i, &m)| note(m, i as f64 * 0.5)).collect();
        let s = score_scale(&SCALE, &sung, 30.0);
        assert!(s.notes[3].note.is_none(), "{:?}", s.notes[3]);
        assert_eq!(s.notes[4].cents_error, Some(-100.0));
        assert!(!s.notes[4].hit);
        assert_eq!(s.hits(), 7);
        assert_eq!(s.extra_notes, 1);
        // Nothing sung: every note missed.
        let s = score_scale(&SCALE, &[], 30.0);
        assert_eq!((s.hits(), s.extra_notes), (0, 0));
    }

    fn siren_points(f: impl Fn(f64) -> Option<f32>) -> Vec<PitchPoint> {
        (0..400).map(|i| PitchPoint { t: 10.0 + f64::from(i) * 0.01, midi: f(f64::from(i) * 0.01) }).collect()
    }

    /// Up from 45 to 57 in 2 s and back.
    fn smooth(t: f64) -> f32 {
        let x = if t < 2.0 { t / 2.0 } else { 2.0 - t / 2.0 };
        45.0 + 12.0 * x as f32
    }

    #[test]
    fn a_smooth_siren_reaches_its_top_without_breaks() {
        let s = score_siren(&siren_points(|t| Some(smooth(t))), 57.0, 50.0, 0.01);
        assert!(s.reached);
        assert!((s.high_midi.unwrap() - 57.0).abs() < 0.1 && (s.low_midi.unwrap() - 45.0).abs() < 0.1);
        assert!(s.breaks.is_empty(), "{:?}", s.breaks);
        // Stopping two semitones short of the top misses the band.
        let s = score_siren(&siren_points(|t| Some(smooth(t).min(55.0))), 57.0, 50.0, 0.01);
        assert!(!s.reached);
    }

    #[test]
    fn flips_and_cut_outs_are_breaks_but_tracker_spikes_are_not() {
        // A flip up by 3 semitones at 1.2 s (the voice jumps register), a 0.1 s cut-out at 2.5 s,
        // and single-frame octave errors.
        let s = score_siren(
            &siren_points(|t| {
                if (2.5..2.6).contains(&t) {
                    return None;
                }
                let flip = if (1.2..2.8).contains(&t) { 3.0 } else { 0.0 };
                let spike = if ((t * 100.0).round() as i64) % 97 == 0 { 12.0 } else { 0.0 };
                Some(smooth(t) * 0.8 + 9.0 + flip + spike)
            }),
            60.0,
            50.0,
            0.01,
        );
        let kinds: Vec<BreakKind> = s.breaks.iter().map(|b| b.kind).collect();
        assert!(kinds.contains(&BreakKind::Jump) && kinds.contains(&BreakKind::Gap), "{:?}", s.breaks);
        let jump = s.breaks.iter().find(|b| b.kind == BreakKind::Jump).unwrap();
        assert!((jump.t - 11.2).abs() < 0.05, "{jump:?}");
        assert!(s.high_midi.unwrap() < 60.0, "spikes are not range: {:?}", s.high_midi);
    }

    #[test]
    fn a_short_octave_glitch_is_not_range() {
        // 60 ms an octave down near the end of the descent.
        let s = score_siren(
            &siren_points(|t| Some(if (3.5..3.56).contains(&t) { smooth(t) - 12.0 } else { smooth(t) })),
            57.0,
            50.0,
            0.01,
        );
        assert!((s.low_midi.unwrap() - 45.0).abs() < 0.2, "{:?}", s.low_midi);
        assert!((s.high_midi.unwrap() - 57.0).abs() < 0.1, "{:?}", s.high_midi);
    }

    fn sing(notes: &[f32]) -> Vec<SungNote> {
        notes.iter().enumerate().map(|(i, &m)| note(m, i as f64 * 0.5)).collect()
    }

    #[test]
    fn a_melody_started_off_pitch_still_has_its_steps_right() {
        let asked = [48.0, 52.0, 55.0, 52.0, 48.0];
        // 80 cents flat throughout: every note out of tune, every step right, but the first note
        // is too far from the one heard: not a hit.
        let flat: Vec<f32> = asked.iter().map(|m| m - 0.8).collect();
        let m = score_melody(&asked, &sing(&flat), 50.0);
        assert_eq!((m.kept(), m.scale.hits()), (5, 0));
        assert!(m.interval_error_cents().unwrap().abs() < 1.0);
        assert!((m.offset_cents.unwrap() + 80.0).abs() < 1.0);
        assert!((m.start_cents().unwrap() + 80.0).abs() < 1.0);
        assert!(m.contour_ok() && !m.started_on_note() && !m.passed());
        // 30 cents flat: still the note that was heard, so the right steps make it a hit.
        let near: Vec<f32> = asked.iter().map(|m| m - 0.3).collect();
        let m = score_melody(&asked, &sing(&near), 50.0);
        assert!(m.started_on_note() && m.passed(), "{m:?}");
        // Three semitones low (as on the battery's vowel ladder): still matched note for note, the
        // steps right, but started on another note.
        let low: Vec<f32> = asked.iter().map(|m| m - 3.0).collect();
        let m = score_melody(&asked, &sing(&low), 50.0);
        assert_eq!(m.kept(), 5);
        assert!(m.interval_error_cents().unwrap().abs() < 1.0);
        assert!(!m.passed(), "{m:?}");
    }

    #[test]
    fn compressed_fifths_show_on_those_steps() {
        let asked = [48.0, 55.0, 48.0, 55.0];
        // Fifths sung 40 cents small: the top note 40 cents flat.
        let m = score_melody(&asked, &sing(&[48.0, 54.6, 48.0, 54.6]), 30.0);
        let errs: Vec<f32> = m.steps.iter().map(|s| s.error_cents.unwrap()).collect();
        assert!((errs[0] + 40.0).abs() < 0.5 && (errs[1] - 40.0).abs() < 0.5, "{errs:?}");
        assert!(!m.passed());
    }

    #[test]
    fn a_dropped_note_is_not_kept_and_its_steps_are_not_judged() {
        let asked = [48.0, 50.0, 52.0, 53.0, 55.0, 48.0];
        let m = score_melody(&asked, &sing(&[48.0, 50.0, 52.0, 53.0]), 50.0);
        assert_eq!(m.kept(), 4);
        assert_eq!(m.steps.iter().filter(|s| s.error_cents.is_some()).count(), 3);
        assert!(m.contour_ok() && !m.passed());
        // A step that goes the wrong way breaks the contour.
        let m = score_melody(&[48.0, 50.0, 48.0], &sing(&[48.0, 47.0, 48.0]), 50.0);
        assert!(!m.contour_ok());
    }

    #[test]
    fn the_leak_check_hears_a_drone_in_the_gap_and_nothing_else() {
        let pts = |m: Option<f32>, n: usize| -> Vec<PitchPoint> {
            (0..n).map(|i| PitchPoint { t: i as f64 * 0.01, midi: m }).collect()
        };
        assert!(drone_leak(&pts(Some(48.1), 60), 48.0));
        // The tracker may lock onto the drone an octave up.
        assert!(drone_leak(&pts(Some(59.8), 60), 48.0));
        assert!(!drone_leak(&pts(None, 60), 48.0));
        assert!(!drone_leak(&pts(Some(52.0), 60), 48.0));
        assert!(!drone_leak(&[], 48.0));
    }

    #[test]
    fn drone_degrees_are_judged_tempered_and_pure() {
        // 1-3-5 over C3, the third sung pure (14 cents under tempered).
        let d = score_drone(48.0, &[48.0, 52.0, 55.0], &sing(&[48.0, 51.86, 55.02]), &[], 20.0);
        let g: Vec<(i32, f32, f32)> =
            d.degrees.iter().map(|g| (g.degree, g.et_cents.unwrap(), g.just_cents.unwrap())).collect();
        assert_eq!(g[1].0, 3);
        assert!((g[1].1 + 14.0).abs() < 0.5 && g[1].2.abs() < 0.5, "{g:?}");
        assert!((g[2].2 - 0.0).abs() < 0.5, "{g:?}");
        assert!(d.passed() && !d.leak);
    }
}
