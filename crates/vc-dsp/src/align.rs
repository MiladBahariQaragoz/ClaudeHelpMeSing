//! Lines a take up with a reference (P4-03), so an imitation can be compared note by note: where
//! the pitch, the loudness and the pace differ (research 14.13, plan-phase4 section 4.1).
//!
//! Both are tracks of 10 ms frames ([`ExprFrame`]). The overall key offset (median pitch
//! difference) and level difference (median loudness difference) are taken out first and reported
//! on their own, so a take sung a little low or soft still lines up note for note. Dynamic time
//! warping then finds the best path through the two tracks with a local slope between 1/2 and 2
//! (a take may be up to twice as fast or slow at any point, but cannot skip whole notes). The
//! reference's notes split the path into sections, each with its pitch, loudness and tempo
//! difference.

use crate::expression::ExprFrame;
use crate::notes::{PitchPoint, segment};

/// Pitch differences are capped at this in the cost, semitones (an octave slip costs no more than
/// a wild miss).
const PITCH_CAP: f32 = 3.0;
/// Loudness differences are counted in units of this, dB, and capped at 2 units.
const LEVEL_UNIT_DB: f32 = 6.0;
/// Weight of loudness against pitch in the cost.
const LEVEL_WEIGHT: f32 = 0.3;
/// Cost of a frame voiced in one track and not the other.
const VOICING_COST: f32 = 1.5;
/// How much worse per frame (semitones) a later end of the path may be and still be taken.
const END_SLACK: f32 = 0.02;
/// A reference without held notes (a siren) is cut into sections this long, seconds.
const WINDOW_S: f64 = 0.5;

/// One stretch of the reference (a held note, or a window of a glide) and how the take differs
/// there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    /// Reference time, seconds (relative to its first voiced frame).
    pub ref_start_s: f64,
    pub ref_end_s: f64,
    /// Where the take sang it, seconds (relative to its first voiced frame).
    pub take_start_s: f64,
    pub take_end_s: f64,
    /// The reference note (fractional MIDI), `None` for a glide window.
    pub ref_midi: Option<f32>,
    /// Take minus reference after the key offset, cents (median of frames voiced in both).
    pub pitch_cents: Option<f32>,
    /// Take minus reference after the level offset, dB.
    pub loudness_db: Option<f32>,
    /// How long the take took against the reference: 1.2 is 20% slower.
    pub tempo: f32,
}

/// A take lined up with a reference.
#[derive(Clone, Debug, PartialEq)]
pub struct Alignment {
    /// Matched frames: (reference index, take index) into the voiced spans of the tracks.
    pub path: Vec<(usize, usize)>,
    /// Take minus reference over the whole path, cents (median of frames voiced in both).
    pub key_offset_cents: f32,
    /// Take minus reference loudness, dB (median).
    pub level_offset_db: f32,
    /// Take length over reference length (1.2: the take was 20% slower).
    pub tempo: f32,
    pub sections: Vec<Section>,
    /// 0–100: how closely the take follows the reference once lined up (100: the same).
    pub similarity: f32,
    /// Seconds the take went on after the reference's end was matched (not in the sections).
    pub tail_s: f64,
}

/// Lines up `take` with `reference` (frames `hop_s` apart). `None` when either has no voice.
pub fn align(reference: &[ExprFrame], take: &[ExprFrame], hop_s: f64) -> Option<Alignment> {
    let r = voiced_span(reference)?;
    let t = voiced_span(take)?;
    // A first guess at the offsets from the whole tracks, to line up by.
    let key0 = median_of(t.iter().filter_map(|f| f.midi)).zip(median_of(r.iter().filter_map(|f| f.midi)));
    let key0 = key0.map_or(0.0, |(a, b)| a - b);
    let level0 = median_of(voiced_db(t)).zip(median_of(voiced_db(r))).map_or(0.0, |(a, b)| a - b);
    // Line up, measure the offsets again over the matched frames, and line up once more with
    // them: the first guess is off when the two spend different time on different notes.
    let (mut key, mut level) = (key0, level0);
    let mut path = Vec::new();
    for _ in 0..2 {
        path = dtw(r, t, key, level);
        key = median_of(path.iter().filter_map(|&(i, j)| Some(t[j].midi? - r[i].midi?))).unwrap_or(key);
        level = median_of(
            path.iter()
                .filter(|&&(i, j)| r[i].midi.is_some() && t[j].midi.is_some())
                .map(|&(i, j)| t[j].db - r[i].db),
        )
        .unwrap_or(level);
    }

    let sections = ref_sections(r, hop_s)
        .into_iter()
        .filter_map(|(a, b, midi)| {
            let pairs: Vec<(usize, usize)> = path.iter().copied().filter(|&(i, _)| i >= a && i < b).collect();
            let (j0, j1) = (pairs.iter().map(|p| p.1).min()?, pairs.iter().map(|p| p.1).max()?);
            let both: Vec<(usize, usize)> =
                pairs.iter().copied().filter(|&(i, j)| r[i].midi.is_some() && t[j].midi.is_some()).collect();
            let rel = |f: &[ExprFrame], k: usize| f[k].t - f[0].t;
            let ref_len = (b - a) as f64 * hop_s;
            let take_len = (j1 + 1 - j0) as f64 * hop_s;
            Some(Section {
                ref_start_s: rel(r, a),
                ref_end_s: rel(r, a) + ref_len,
                take_start_s: rel(t, j0),
                take_end_s: rel(t, j0) + take_len,
                ref_midi: midi,
                pitch_cents: median_of(
                    both.iter()
                        .map(|&(i, j)| (t[j].midi.unwrap_or(0.0) - r[i].midi.unwrap_or(0.0) - key) * 100.0),
                ),
                loudness_db: median_of(both.iter().map(|&(i, j)| t[j].db - r[i].db - level)),
                tempo: (take_len / ref_len) as f32,
            })
        })
        .collect();

    let similarity = 100.0 * path.iter().map(|&(i, j)| match_quality(&r[i], &t[j], key, level)).sum::<f32>()
        / path.len().max(1) as f32;
    let tail_s = path.iter().map(|p| p.1).max().map_or(0.0, |j| (t.len() - 1 - j) as f64 * hop_s);
    Some(Alignment {
        path,
        tail_s,
        key_offset_cents: key * 100.0,
        level_offset_db: level,
        tempo: t.len() as f32 / r.len() as f32,
        sections,
        similarity,
    })
}

/// From the first voiced frame to the last.
fn voiced_span(f: &[ExprFrame]) -> Option<&[ExprFrame]> {
    let a = f.iter().position(|x| x.midi.is_some())?;
    let b = f.iter().rposition(|x| x.midi.is_some())?;
    Some(&f[a..=b])
}

fn voiced_db(f: &[ExprFrame]) -> impl Iterator<Item = f32> + '_ {
    f.iter().filter(|x| x.midi.is_some()).map(|x| x.db)
}

/// How well two matched frames agree, 0–1: pitch (70%) and loudness (30%) when both are voiced,
/// 1 when both are silent, 0 when only one is voiced.
fn match_quality(r: &ExprFrame, t: &ExprFrame, key: f32, level: f32) -> f32 {
    match (r.midi, t.midi) {
        (Some(a), Some(b)) => {
            let p = (1.0 - ((b - key - a).abs())).max(0.0);
            let l = (1.0 - (t.db - level - r.db).abs() / (2.0 * LEVEL_UNIT_DB)).max(0.0);
            0.7 * p + 0.3 * l
        }
        (None, None) => 1.0,
        _ => 0.0,
    }
}

/// Cost of matching reference frame `r` with take frame `t`, offsets taken out.
fn cost(r: &ExprFrame, t: &ExprFrame, key: f32, level: f32) -> f32 {
    let l = LEVEL_WEIGHT * ((t.db - level - r.db).abs() / LEVEL_UNIT_DB).min(2.0);
    match (r.midi, t.midi) {
        (Some(a), Some(b)) => (b - key - a).abs().min(PITCH_CAP) + l,
        (None, None) => 0.0,
        _ => VOICING_COST + l,
    }
}

/// Dynamic time warping with a local slope between 1/2 and 2: each step moves one frame in both
/// tracks, or one in one and two in the other. Returns the path from (0, 0) to the last frames.
fn dtw(r: &[ExprFrame], t: &[ExprFrame], key: f32, level: f32) -> Vec<(usize, usize)> {
    let (n, m) = (r.len(), t.len());
    let c = |i: usize, j: usize| cost(&r[i], &t[j], key, level);
    let mut d = vec![f32::INFINITY; n * m];
    // 0: diagonal, 1: two take frames, 2: two reference frames.
    let mut step = vec![0u8; n * m];
    d[0] = c(0, 0);
    for i in 0..n {
        for j in 0..m {
            if i == 0 && j == 0 {
                continue;
            }
            let mut best = (f32::INFINITY, 0u8);
            if i >= 1 && j >= 1 {
                best = (d[(i - 1) * m + j - 1], 0);
            }
            if i >= 1 && j >= 2 {
                let v = d[(i - 1) * m + j - 2] + c(i, j - 1);
                if v < best.0 {
                    best = (v, 1);
                }
            }
            if i >= 2 && j >= 1 {
                let v = d[(i - 2) * m + j - 1] + c(i - 1, j);
                if v < best.0 {
                    best = (v, 2);
                }
            }
            if best.0.is_finite() {
                d[i * m + j] = best.0 + c(i, j);
                step[i * m + j] = best.1;
            }
        }
    }
    // The take may go on after the reference ends (a held last note, a few notes more): the path
    // ends where the whole reference is matched at the lowest cost per frame, at the latest such
    // place (a held last note stretches its section as far as the slope allows). A take that
    // stops before the reference ends where the path got furthest.
    let row: Vec<usize> = (0..m).filter(|&j| d[(n - 1) * m + j].is_finite()).collect();
    let (mut i, mut j) = if row.is_empty() {
        let last_col = (0..n).filter(|&i| d[i * m + m - 1].is_finite()).map(|i| (i, m - 1));
        last_col.max_by_key(|&(i, j)| i + j).unwrap_or((0, 0))
    } else {
        let mean = |j: usize| d[(n - 1) * m + j] / (n + j) as f32;
        let best = row.iter().map(|&j| mean(j)).fold(f32::INFINITY, f32::min);
        let end = row.iter().rev().find(|&&j| mean(j) <= best + END_SLACK).copied().unwrap_or(m - 1);
        (n - 1, end)
    };
    let mut path = vec![(i, j)];
    while (i, j) != (0, 0) {
        match step[i * m + j] {
            0 => (i, j) = (i - 1, j - 1),
            1 => {
                path.push((i, j - 1));
                (i, j) = (i - 1, j - 2);
            }
            _ => {
                path.push((i - 1, j));
                (i, j) = (i - 2, j - 1);
            }
        }
        path.push((i, j));
    }
    path.reverse();
    path
}

/// The reference's sections: its held notes (start, end, pitch), with the frames between them
/// joined to the note after; without notes, windows of [`WINDOW_S`].
fn ref_sections(r: &[ExprFrame], hop_s: f64) -> Vec<(usize, usize, Option<f32>)> {
    let points: Vec<PitchPoint> = r.iter().map(|f| PitchPoint { t: f.t, midi: f.midi }).collect();
    let notes = segment(&points, hop_s).notes;
    let idx = |t: f64| (((t - r[0].t) / hop_s).round().max(0.0) as usize).min(r.len());
    if notes.is_empty() {
        let w = ((WINDOW_S / hop_s) as usize).max(1);
        return (0..r.len()).step_by(w).map(|a| (a, (a + w).min(r.len()), None)).collect();
    }
    let mut out: Vec<(usize, usize, Option<f32>)> = Vec::new();
    for (k, n) in notes.iter().enumerate() {
        let a = if k == 0 { 0 } else { out[k - 1].1 };
        let b = if k + 1 == notes.len() { r.len() } else { idx(n.end_s) };
        if b > a {
            out.push((a, b, Some(n.midi)));
        }
    }
    out
}

fn median_of(v: impl Iterator<Item = f32>) -> Option<f32> {
    let mut v: Vec<f32> = v.collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    Some(v[v.len() / 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOP: f64 = 0.01;
    const NOTES: [f32; 5] = [48.0, 50.0, 52.0, 53.0, 55.0];
    const NOTE_S: f64 = 0.5;

    /// The reference melody at time `t` (seconds), with a quick 50 ms slide between notes and a
    /// small steady wobble; `None` after the end.
    fn melody(t: f64) -> Option<f32> {
        let k = (t / NOTE_S) as usize;
        if k >= NOTES.len() {
            return None;
        }
        let into = t - k as f64 * NOTE_S;
        let m = if k > 0 && into < 0.05 {
            NOTES[k - 1] + (NOTES[k] - NOTES[k - 1]) * (into / 0.05) as f32
        } else {
            NOTES[k]
        };
        Some(m + 0.03 * (t * 31.0).sin() as f32)
    }

    fn track(dur: f64, f: impl Fn(f64) -> Option<(f32, f32)>) -> Vec<ExprFrame> {
        (0..(dur / HOP).round() as usize)
            .map(|i| {
                let t = i as f64 * HOP;
                let v = f(t);
                ExprFrame { t, midi: v.map(|x| x.0), db: v.map_or(-60.0, |x| x.1) }
            })
            .collect()
    }

    fn reference() -> Vec<ExprFrame> {
        track(2.7, |t| melody(t).map(|m| (m, -20.0)))
    }

    #[test]
    fn a_take_against_itself_is_a_perfect_match() {
        let r = reference();
        let a = align(&r, &r, HOP).unwrap();
        assert!((a.similarity - 100.0).abs() < 1e-3, "{}", a.similarity);
        assert_eq!((a.key_offset_cents, a.level_offset_db, a.tempo), (0.0, 0.0, 1.0));
        assert_eq!(a.sections.len(), 5);
        for s in &a.sections {
            assert_eq!((s.pitch_cents, s.loudness_db, s.tempo), (Some(0.0), Some(0.0), 1.0), "{s:?}");
        }
    }

    #[test]
    fn slower_flat_and_softer_read_back_where_they_happened() {
        let r = reference();
        // 20% slower, 70 cents low overall with the third note another 30 cents flat, 3 dB softer
        // overall with the last two notes another 6 dB softer, and starting 0.3 s later.
        let take = track(3.6, |t| {
            let x = (t - 0.3) / 1.2;
            if x < 0.0 {
                return None;
            }
            let k = (x / NOTE_S) as usize;
            let flat = if k == 2 && x - 2.0 * NOTE_S > 0.05 { 0.3 } else { 0.0 };
            let soft = if k >= 3 { 6.0 } else { 0.0 };
            melody(x).map(|m| (m - 0.7 - flat, -23.0 - soft))
        });
        let a = align(&r, &take, HOP).unwrap();
        assert!((a.key_offset_cents + 70.0).abs() < 3.0, "{}", a.key_offset_cents);
        assert!((a.level_offset_db + 3.0).abs() < 0.5, "{}", a.level_offset_db);
        assert!((a.tempo - 1.2).abs() < 0.03, "{}", a.tempo);
        assert_eq!(a.sections.len(), 5);
        for (k, s) in a.sections.iter().enumerate() {
            let pitch = s.pitch_cents.unwrap();
            let want = if k == 2 { -30.0 } else { 0.0 };
            assert!((pitch - want).abs() < 6.0, "note {k}: {s:?}");
            let loud = s.loudness_db.unwrap();
            let want = if k >= 3 { -6.0 } else { 0.0 };
            assert!((loud - want).abs() < 0.5, "note {k}: {s:?}");
            assert!((s.tempo - 1.2).abs() < 0.12, "note {k}: {s:?}");
        }
        assert!(a.similarity < 95.0 && a.similarity > 70.0, "{}", a.similarity);
    }

    #[test]
    fn a_reference_without_notes_is_cut_into_windows() {
        // A siren: no held notes.
        let siren = track(2.0, |t| Some((48.0 + 12.0 * (1.0 - (t - 1.0).abs()) as f32, -20.0)));
        let a = align(&siren, &siren, HOP).unwrap();
        assert_eq!(a.sections.len(), 4);
        assert!(a.sections.iter().all(|s| s.ref_midi.is_none()));
        assert!((a.similarity - 100.0).abs() < 1e-3);
    }

    #[test]
    fn silence_does_not_align() {
        let quiet = track(1.0, |_| None);
        assert_eq!(align(&reference(), &quiet, HOP), None);
    }
}
