//! Note segmentation: turns a pitch track into sung notes and the glides between them.
//!
//! Research section 14.3: transitions (scoops into a note, legato glides between notes, falls at the
//! end) are segmented out and scored separately, so an expressive glide is never counted as a wrong
//! note. A note's pitch is judged on its stable part only.
//!
//! Method:
//! 1. Split the track into voiced runs (short dropouts are bridged, blips dropped) and smooth each
//!    run lightly (5-frame median).
//! 2. Compute a vibrato-free center line (two passes of a 150 ms moving average; vibrato at 5–7 Hz
//!    mostly cancels) and mark frames where it moves slower than [`STABLE_SEMITONES_PER_S`]: the
//!    stable cores.
//! 3. Grow each core outward while the pitch stays inside the band the core itself covers (so
//!    vibrato swings stay in, a scoop from below stays out). These are the notes.
//! 4. Voiced frames outside notes are glides: before the first note of a run (attack/scoop), between
//!    notes (transition), after the last (release).

use crate::pitch::PitchFrame;

/// The center line moving slower than this counts as a held pitch. Drift of a few tenths of a
/// semitone per second stays in; scoops and glides (3–20 semitones per second) do not.
pub const STABLE_SEMITONES_PER_S: f32 = 1.5;
/// Unvoiced gaps up to this long are bridged (tracker dropouts inside one note).
const MAX_BRIDGE_S: f64 = 0.06;
/// Voiced runs shorter than this are ignored.
const MIN_RUN_S: f64 = 0.08;
/// Stable cores shorter than this are treated as part of a glide.
const MIN_CORE_S: f64 = 0.1;
/// Notes shorter than this are dropped (their frames become glide).
const MIN_NOTE_S: f64 = 0.12;
/// Each box of the center-line filter.
const CENTER_BOX_S: f64 = 0.15;
/// Extra room around the core's own pitch range when growing a note, in semitones.
const GROW_MARGIN: f32 = 0.15;
/// Neighboring notes closer than this (semitones) are one note.
const MERGE_SEMITONES: f32 = 0.5;
/// Frames further than this from a note's median (semitones) are left out of its statistics.
const OUTLIER_SEMITONES: f32 = 1.5;
/// Window for the onset measurement (research section 3: cents in the first 150 ms).
const ONSET_S: f64 = 0.15;

/// One pitch measurement: time in seconds and pitch as fractional MIDI, `None` when unvoiced.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchPoint {
    pub t: f64,
    pub midi: Option<f32>,
}

/// Converts tracker frames to points, timing each frame by its center sample.
pub fn points_from_frames(frames: &[PitchFrame], sample_rate: u32) -> Vec<PitchPoint> {
    frames
        .iter()
        .map(|f| PitchPoint {
            t: f.center_sample as f64 / f64::from(sample_rate),
            midi: f.f0_hz.map(|hz| 69.0 + 12.0 * (hz / 440.0).log2()),
        })
        .collect()
}

/// Where a glide sits relative to the notes around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlideKind {
    /// Before the first note of a phrase: a scoop or slide into the note.
    Attack,
    /// Between two notes without a break: legato or portamento.
    Transition,
    /// After the last note of a phrase: a fall-off or slide away.
    Release,
    /// A whole phrase with no held pitch (a siren, a sigh).
    Free,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    pub kind: GlideKind,
    pub start_s: f64,
    pub end_s: f64,
    pub from_midi: f32,
    pub to_midi: f32,
}

impl Glide {
    /// Average speed, semitones per second. Fast transitions read as legato, slow ones as portamento.
    pub fn semitones_per_s(&self) -> f32 {
        (self.to_midi - self.from_midi).abs() / (self.end_s - self.start_s).max(1e-3) as f32
    }
}

/// A held note: its stable part plus how it was approached.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SungNote {
    /// When the voice started for this note: the start of the attack glide for the first note of a
    /// phrase, otherwise the start of the stable part.
    pub voiced_start_s: f64,
    /// Stable part.
    pub start_s: f64,
    pub end_s: f64,
    /// Median pitch of the stable part, fractional MIDI.
    pub midi: f32,
    /// Standard deviation of the pitch in the stable part, cents (vibrato included; frames more than
    /// 1.5 semitones from the median, which are tracker errors, left out).
    pub steadiness_cents: f32,
    /// Pitch change across the stable part from a straight-line fit, cents (negative = going flat).
    pub drift_cents: f32,
    /// For the first note of a phrase: median offset from [`SungNote::midi`] in the first 150 ms of
    /// voicing, cents. Strongly negative means the note was scooped into from below.
    pub onset_cents: Option<f32>,
}

impl SungNote {
    /// How far the stable pitch is from `target_midi`, in cents.
    pub fn cents_error(&self, target_midi: f32) -> f32 {
        (self.midi - target_midi) * 100.0
    }

    pub fn duration_s(&self) -> f64 {
        self.end_s - self.start_s
    }
}

/// Notes and glides in time order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Segmentation {
    pub notes: Vec<SungNote>,
    pub glides: Vec<Glide>,
}

/// Segments a pitch track sampled every `hop_s` seconds (10 ms for the live tracker).
pub fn segment(points: &[PitchPoint], hop_s: f64) -> Segmentation {
    let frames = |s: f64| ((s / hop_s).round() as usize).max(1);
    let mut out = Segmentation::default();
    for run in voiced_runs(points, frames(MAX_BRIDGE_S), frames(MIN_RUN_S)) {
        segment_run(&run, hop_s, &mut out);
    }
    out
}

/// A voiced stretch: times and (gap-filled) pitches.
struct Run {
    t: Vec<f64>,
    midi: Vec<f32>,
}

fn voiced_runs(points: &[PitchPoint], max_bridge: usize, min_len: usize) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut cur = Run { t: Vec::new(), midi: Vec::new() };
    let mut gap: Vec<f64> = Vec::new();
    let flush = |cur: &mut Run, runs: &mut Vec<Run>| {
        let run = std::mem::replace(cur, Run { t: Vec::new(), midi: Vec::new() });
        if run.t.len() >= min_len {
            runs.push(run);
        }
    };
    for p in points {
        match p.midi {
            Some(m) => {
                if !gap.is_empty() {
                    // Bridge a short dropout by holding the last pitch.
                    let last = *cur.midi.last().expect("a gap follows voiced frames");
                    for &t in &gap {
                        cur.t.push(t);
                        cur.midi.push(last);
                    }
                    gap.clear();
                }
                cur.t.push(p.t);
                cur.midi.push(m);
            }
            None if cur.t.is_empty() => {}
            None => {
                gap.push(p.t);
                if gap.len() > max_bridge {
                    gap.clear();
                    flush(&mut cur, &mut runs);
                }
            }
        }
    }
    flush(&mut cur, &mut runs);
    runs
}

fn segment_run(run: &Run, hop_s: f64, out: &mut Segmentation) {
    let n = run.midi.len();
    let frames = |s: f64| ((s / hop_s).round() as usize).max(1);
    let light = median5(&run.midi);
    let half = frames(CENTER_BOX_S) / 2;
    let center = box_mean(&box_mean(&light, half), half);

    // 1. Stable cores: the center line moves slowly.
    let slow: Vec<bool> = (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(1), (i + 1).min(n - 1));
            let speed = (center[b] - center[a]).abs() / ((b - a).max(1) as f64 * hop_s) as f32;
            speed < STABLE_SEMITONES_PER_S
        })
        .collect();
    let cores = spans(&slow).into_iter().filter(|&(a, b)| b - a >= frames(MIN_CORE_S));

    // 2. Grow each core within the band it covers, then merge neighbors at the same pitch.
    let mut notes: Vec<(usize, usize)> = Vec::new();
    for (a, b) in cores {
        let (lo, hi) = light[a..b].iter().fold((f32::MAX, f32::MIN), |(lo, hi), &m| (lo.min(m), hi.max(m)));
        let inside = |i: usize| light[i] >= lo - GROW_MARGIN && light[i] <= hi + GROW_MARGIN;
        let floor = notes.last().map_or(0, |&(_, pe)| pe);
        if b <= floor {
            continue; // already inside the previous note
        }
        let (mut s, mut e) = (a.max(floor), b);
        while s > floor && inside(s - 1) {
            s -= 1;
        }
        while e < n && inside(e) {
            e += 1;
        }
        // Growing left stops at the previous note, so notes never overlap.
        match notes.last_mut() {
            Some(prev) if (median(&light[prev.0..prev.1]) - median(&light[s..e])).abs() < MERGE_SEMITONES => {
                prev.1 = e;
            }
            _ => notes.push((s, e)),
        }
    }
    notes.retain(|&(a, b)| run.t[b - 1] - run.t[a] + hop_s >= MIN_NOTE_S);

    // 3. Glides fill the voiced frames between notes.
    let glide = |kind, a: usize, b: usize| Glide {
        kind,
        start_s: run.t[a],
        end_s: run.t[b - 1] + hop_s,
        from_midi: light[a],
        to_midi: light[b - 1],
    };
    if notes.is_empty() {
        out.glides.push(glide(GlideKind::Free, 0, n));
        return;
    }
    for (k, &(a, b)) in notes.iter().enumerate() {
        let gap_start = if k == 0 { 0 } else { notes[k - 1].1 };
        if a > gap_start {
            let kind = if k == 0 { GlideKind::Attack } else { GlideKind::Transition };
            out.glides.push(glide(kind, gap_start, a));
        }
        // Statistics use the median-cleaned pitch, without frames far from the note's median: a
        // tracker that briefly locks onto a harmonic (seen on a low G2) must not count as wobble.
        let m = median(&light[a..b]);
        let (st, stable): (Vec<f64>, Vec<f32>) = (a..b)
            .filter(|&i| (light[i] - m).abs() <= OUTLIER_SEMITONES)
            .map(|i| (run.t[i], light[i]))
            .unzip();
        let onset_cents = (k == 0).then(|| {
            let end = run.t[0] + ONSET_S;
            let first: Vec<f32> =
                run.t.iter().zip(&light).take_while(|(t, _)| **t < end).map(|(_, &x)| x).collect();
            (median(&first) - m) * 100.0
        });
        out.notes.push(SungNote {
            voiced_start_s: if k == 0 { run.t[0] } else { run.t[a] },
            start_s: run.t[a],
            end_s: run.t[b - 1] + hop_s,
            midi: m,
            steadiness_cents: std_dev(&stable) * 100.0,
            drift_cents: slope(&st, &stable) * (run.t[b - 1] - run.t[a]) as f32 * 100.0,
            onset_cents,
        });
    }
    let last = notes.last().expect("notes is not empty").1;
    if last < n {
        out.glides.push(glide(GlideKind::Release, last, n));
    }
}

/// Maximal runs of `true` as half-open index ranges.
fn spans(flags: &[bool]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, &f) in flags.iter().enumerate() {
        match (f, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, flags.len()));
    }
    out
}

fn median5(x: &[f32]) -> Vec<f32> {
    (0..x.len()).map(|i| median(&x[i.saturating_sub(2)..(i + 3).min(x.len())])).collect()
}

/// Moving average over ±`half` frames, shrinking at the edges.
fn box_mean(x: &[f32], half: usize) -> Vec<f32> {
    let mut prefix = Vec::with_capacity(x.len() + 1);
    prefix.push(0.0f64);
    for &v in x {
        prefix.push(prefix.last().unwrap() + f64::from(v));
    }
    (0..x.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(x.len()));
            ((prefix[b] - prefix[a]) / (b - a) as f64) as f32
        })
        .collect()
}

fn median(x: &[f32]) -> f32 {
    if x.is_empty() {
        return f32::NAN;
    }
    let mut v = x.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let m = v.len() / 2;
    if v.len() % 2 == 1 { v[m] } else { (v[m - 1] + v[m]) / 2.0 }
}

fn std_dev(x: &[f32]) -> f32 {
    let mean = x.iter().sum::<f32>() / x.len() as f32;
    (x.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / x.len() as f32).sqrt()
}

/// Least-squares slope of `y` over `t`, per second.
fn slope(t: &[f64], y: &[f32]) -> f32 {
    let n = t.len() as f64;
    let mt = t.iter().sum::<f64>() / n;
    let my = y.iter().map(|&v| f64::from(v)).sum::<f64>() / n;
    let (mut num, mut den) = (0.0, 0.0);
    for (&ti, &yi) in t.iter().zip(y) {
        num += (ti - mt) * (f64::from(yi) - my);
        den += (ti - mt).powi(2);
    }
    if den > 0.0 { (num / den) as f32 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOP: f64 = 0.01;

    /// A track from a pitch curve (MIDI as a function of seconds; `None` = unvoiced).
    fn track(dur_s: f64, f: impl Fn(f64) -> Option<f32>) -> Vec<PitchPoint> {
        (0..(dur_s / HOP).round() as usize)
            .map(|i| i as f64 * HOP)
            .map(|t| PitchPoint { t, midi: f(t) })
            .collect()
    }

    fn approx(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn steady_note_is_one_note_with_its_error() {
        let s = segment(&track(1.0, |_| Some(57.12)), HOP);
        assert_eq!(s.notes.len(), 1, "{s:?}");
        let n = s.notes[0];
        assert!(approx(n.cents_error(57.0), 12.0, 0.5));
        assert!(n.steadiness_cents < 1.0 && n.drift_cents.abs() < 1.0);
        assert!(n.duration_s() > 0.95);
        assert!(s.glides.is_empty());
    }

    #[test]
    fn scoop_is_a_glide_and_does_not_count_against_the_note() {
        // Starts 150 cents flat, rises over 150 ms, then holds 5 cents sharp.
        let s = segment(
            &track(1.0, |t| Some(if t < 0.15 { 60.05 - 1.5 * (1.0 - t / 0.15) as f32 } else { 60.05 })),
            HOP,
        );
        assert_eq!(s.notes.len(), 1, "{s:?}");
        let n = s.notes[0];
        assert!(approx(n.cents_error(60.0), 5.0, 1.0), "error {}", n.cents_error(60.0));
        assert!(n.start_s >= 0.1 && n.start_s <= 0.2, "stable from {}", n.start_s);
        assert_eq!(n.voiced_start_s, 0.0);
        assert!(n.onset_cents.unwrap() < -40.0, "onset {:?}", n.onset_cents);
        assert_eq!(s.glides.len(), 1);
        assert_eq!(s.glides[0].kind, GlideKind::Attack);
        assert!(s.glides[0].to_midi > s.glides[0].from_midi);
    }

    #[test]
    fn legato_glide_between_two_notes_is_a_transition() {
        // C4 for 0.6 s, glide up a major third in 250 ms, E4 for 0.6 s; voice never stops.
        let s = segment(
            &track(1.45, |t| {
                Some(match t {
                    t if t < 0.6 => 60.0,
                    t if t < 0.85 => 60.0 + 4.0 * ((t - 0.6) / 0.25) as f32,
                    _ => 64.0,
                })
            }),
            HOP,
        );
        assert_eq!(s.notes.len(), 2, "{s:?}");
        assert!(approx(s.notes[0].midi, 60.0, 0.01) && approx(s.notes[1].midi, 64.0, 0.01));
        assert_eq!(s.notes[1].onset_cents, None);
        let g: Vec<_> = s.glides.iter().filter(|g| g.kind == GlideKind::Transition).collect();
        assert_eq!(g.len(), 1, "{:?}", s.glides);
        assert!(g[0].semitones_per_s() > 10.0);
    }

    #[test]
    fn vibrato_stays_one_note_centered_on_its_pitch() {
        // ±50 cents at 5.5 Hz around G3 + 10 cents.
        let s =
            segment(&track(1.5, |t| Some(55.1 + 0.5 * (std::f64::consts::TAU * 5.5 * t).sin() as f32)), HOP);
        assert_eq!(s.notes.len(), 1, "{s:?}");
        assert!(approx(s.notes[0].cents_error(55.0), 10.0, 5.0), "error {}", s.notes[0].cents_error(55.0));
        assert!(s.notes[0].steadiness_cents > 25.0, "vibrato shows in the spread");
    }

    #[test]
    fn drift_is_measured_and_still_a_note() {
        let s = segment(&track(1.0, |t| Some(57.0 - 0.3 * t as f32)), HOP);
        assert_eq!(s.notes.len(), 1, "{s:?}");
        assert!(approx(s.notes[0].drift_cents, -30.0, 4.0), "drift {}", s.notes[0].drift_cents);
    }

    #[test]
    fn silence_splits_notes_but_short_dropouts_do_not() {
        let gap = segment(&track(1.3, |t| if (0.6..0.7).contains(&t) { None } else { Some(57.0) }), HOP);
        assert_eq!(gap.notes.len(), 2, "{gap:?}");
        let dropout = segment(&track(1.0, |t| if (0.5..0.53).contains(&t) { None } else { Some(57.0) }), HOP);
        assert_eq!(dropout.notes.len(), 1, "{dropout:?}");
    }

    #[test]
    fn slow_slide_has_no_note() {
        let s = segment(&track(1.0, |t| Some(55.0 + 3.0 * t as f32)), HOP);
        assert!(s.notes.is_empty(), "{s:?}");
        assert_eq!(s.glides.len(), 1);
        assert_eq!(s.glides[0].kind, GlideKind::Free);
    }

    #[test]
    fn falloff_at_the_end_is_a_release() {
        let s = segment(
            &track(1.0, |t| Some(if t < 0.8 { 62.0 } else { 62.0 - 2.0 * ((t - 0.8) / 0.2) as f32 })),
            HOP,
        );
        assert_eq!(s.notes.len(), 1, "{s:?}");
        assert!(approx(s.notes[0].midi, 62.0, 0.01));
        assert_eq!(s.glides.last().unwrap().kind, GlideKind::Release);
    }

    #[test]
    fn a_harmonic_lock_inside_a_note_does_not_count_as_wobble() {
        // Seen on a real low G2: six frames three octaves up in the middle of a held note.
        let s = segment(&track(2.0, |t| Some(if (1.0..1.06).contains(&t) { 79.0 } else { 43.0 })), HOP);
        assert_eq!(s.notes.len(), 1, "{s:?}");
        assert!(s.notes[0].steadiness_cents < 1.0, "steadiness {}", s.notes[0].steadiness_cents);
        assert!(approx(s.notes[0].midi, 43.0, 0.01));
    }

    #[test]
    fn blips_are_ignored() {
        let s = segment(&track(0.5, |t| if t < 0.05 { Some(60.0) } else { None }), HOP);
        assert_eq!(s, Segmentation::default());
    }
}
