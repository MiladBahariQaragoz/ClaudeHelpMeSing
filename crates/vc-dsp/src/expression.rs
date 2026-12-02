//! Expression of a sung phrase (P4-02): how it was shaped rather than whether its notes were right.
//!
//! From the pitch track and the loudness of a take (10 ms frames) this reads:
//! - the held notes, each with the scoop into it and when its vibrato starts (research 14.13: a
//!   late, blooming vibrato is a style choice; none on long notes may be tension);
//! - the slides between notes (how many, how fast);
//! - the loudness shape of the whole phrase (range, where the peak sits, how fast it rises and
//!   falls, how many swells);
//! - timing (note lengths, breaths and gaps).
//!
//! Everything is computed from frames, so it works on new takes and on logged frame files alike.

use crate::notes::{GlideKind, PitchPoint, segment};
use crate::voice::{VibratoReading, vibrato};

/// One 10 ms frame: time (s), pitch (fractional MIDI, `None` when unvoiced) and level (dBFS).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExprFrame {
    pub t: f64,
    pub midi: Option<f32>,
    pub db: f32,
}

/// Notes at least this long are checked for vibrato, seconds.
pub const VIBRATO_NOTE_S: f64 = 0.8;
/// A note entered from this far below (cents) is scooped.
pub const SCOOP_CENTS: f32 = -60.0;
/// A swell must rise and fall by at least this much, dB.
pub const SWELL_DB: f32 = 4.0;
/// A periodic swing counts as vibrato only at these rates (Hz) and from this size (cents); slower
/// or smaller swings are wobble, read as a straight note.
pub const VIBRATO_RATES_HZ: (f32, f32) = (4.0, 8.0);
pub const VIBRATO_MIN_CENTS: f32 = 15.0;
/// Unvoiced stretches inside the phrase at least this long are gaps (breaths, rests), seconds.
pub const GAP_S: f64 = 0.15;
/// Smoothing of the loudness curve, frames each side (±250 ms), so the small rise and fall of
/// each note of a scale does not read as a swell.
const LEVEL_SMOOTH: usize = 25;
/// Light smoothing for the range, the peak and the slopes, frames each side (±50 ms).
const LIGHT_SMOOTH: usize = 5;
/// Amplitude window for the vibrato onset, frames each side (±90 ms, about one cycle).
const SWING_HALF: usize = 9;
/// Center line of a note for the vibrato onset: two boxes of ±7 frames (150 ms).
const CENTER_HALF: usize = 7;

/// Vibrato of one held note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteVibrato {
    /// Seconds from the start of the note's stable part to where the vibrato reaches most of its
    /// size (0 when it is there from the start).
    pub onset_s: f32,
    pub rate_hz: f32,
    pub extent_cents: f32,
}

/// One held note of the phrase.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteExpression {
    pub start_s: f64,
    pub dur_s: f32,
    pub midi: f32,
    /// First note after a break: where the voice started against the note, cents.
    pub onset_cents: Option<f32>,
    /// Notes of [`VIBRATO_NOTE_S`] or more: `Some(None)` straight, `Some(Some(_))` vibrato.
    /// Shorter notes: `None` (too short to tell).
    pub vibrato: Option<Option<NoteVibrato>>,
}

/// Slides between notes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slides {
    /// Transitions between notes without a break.
    pub count: u32,
    /// Median speed of those transitions, semitones per second.
    pub median_speed: Option<f32>,
    /// Median length of those transitions, seconds.
    pub median_s: Option<f32>,
    /// Notes entered from more than [`SCOOP_CENTS`] below.
    pub scoops: u32,
}

/// The loudness shape of the phrase (voiced frames only, smoothed).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoudnessCurve {
    /// From the 5th to the 95th percentile, dB.
    pub range_db: f32,
    /// Where the loudest moment falls in the phrase, 0 (start) to 1 (end).
    pub peak_at: f32,
    /// Average rise from the start to the peak, and fall from the peak to the end, dB per second
    /// (both positive when the phrase grows and then fades).
    pub rise_db_per_s: f32,
    pub fall_db_per_s: f32,
    /// Swells: rises and falls of at least [`SWELL_DB`].
    pub swells: u32,
}

/// Timing of the phrase.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhraseTiming {
    /// Median length of the held notes, seconds.
    pub median_note_s: Option<f32>,
    /// Longest held note, seconds.
    pub longest_note_s: Option<f32>,
    /// Unvoiced stretches of [`GAP_S`] or more inside the phrase.
    pub gaps: u32,
    pub median_gap_s: Option<f32>,
    /// Share of the phrase that is voiced, 0–1.
    pub voiced_share: f32,
}

/// Everything read from one phrase.
#[derive(Clone, Debug, PartialEq)]
pub struct Expression {
    /// From the first voiced frame to the last, seconds.
    pub span_s: f32,
    pub notes: Vec<NoteExpression>,
    pub slides: Slides,
    /// `None` with under a second of voice.
    pub loudness: Option<LoudnessCurve>,
    pub timing: PhraseTiming,
}

impl Expression {
    /// Notes long enough to judge vibrato, and those of them with vibrato.
    pub fn vibrato_counts(&self) -> (u32, u32) {
        let long = self.notes.iter().filter(|n| n.vibrato.is_some()).count() as u32;
        let with = self.notes.iter().filter(|n| matches!(n.vibrato, Some(Some(_)))).count() as u32;
        (long, with)
    }

    /// Median vibrato onset over the notes with vibrato, seconds.
    pub fn median_vibrato_onset_s(&self) -> Option<f32> {
        median(self.notes.iter().filter_map(|n| n.vibrato.flatten().map(|v| v.onset_s)).collect())
    }
}

/// Reads the expression of a phrase from its frames (`hop_s` apart). `None` when nothing was
/// voiced.
pub fn analyze(frames: &[ExprFrame], hop_s: f64) -> Option<Expression> {
    let first = frames.iter().position(|f| f.midi.is_some())?;
    let last = frames.iter().rposition(|f| f.midi.is_some())?;
    let phrase = &frames[first..=last];
    let span_s = (phrase[phrase.len() - 1].t - phrase[0].t + hop_s) as f32;
    let points: Vec<PitchPoint> = phrase.iter().map(|f| PitchPoint { t: f.t, midi: f.midi }).collect();
    let seg = segment(&points, hop_s);

    let notes: Vec<NoteExpression> = seg
        .notes
        .iter()
        .map(|n| {
            let inside: Vec<PitchPoint> =
                points.iter().copied().filter(|p| p.t >= n.start_s && p.t < n.end_s).collect();
            let vib = (n.duration_s() >= VIBRATO_NOTE_S).then(|| note_vibrato(&inside, n.start_s, hop_s));
            NoteExpression {
                start_s: n.start_s,
                dur_s: n.duration_s() as f32,
                midi: n.midi,
                onset_cents: n.onset_cents,
                vibrato: vib,
            }
        })
        .collect();

    let transitions: Vec<_> = seg.glides.iter().filter(|g| g.kind == GlideKind::Transition).collect();
    let slides = Slides {
        count: transitions.len() as u32,
        median_speed: median(transitions.iter().map(|g| g.semitones_per_s()).collect()),
        median_s: median(transitions.iter().map(|g| (g.end_s - g.start_s) as f32).collect()),
        scoops: notes.iter().filter(|n| n.onset_cents.is_some_and(|c| c < SCOOP_CENTS)).count() as u32,
    };

    let voiced = phrase.iter().filter(|f| f.midi.is_some()).count();
    let gaps = unvoiced_runs(phrase, hop_s);
    let durs: Vec<f32> = notes.iter().map(|n| n.dur_s).collect();
    let timing = PhraseTiming {
        median_note_s: median(durs.clone()),
        longest_note_s: durs.iter().copied().reduce(f32::max),
        gaps: gaps.len() as u32,
        median_gap_s: median(gaps),
        voiced_share: voiced as f32 / phrase.len() as f32,
    };

    Some(Expression { span_s, notes, slides, loudness: loudness_curve(phrase, hop_s), timing })
}

/// Lengths of the unvoiced stretches of [`GAP_S`] or more inside the phrase, seconds.
fn unvoiced_runs(phrase: &[ExprFrame], hop_s: f64) -> Vec<f32> {
    let mut out = Vec::new();
    let mut run = 0usize;
    for f in phrase {
        if f.midi.is_none() {
            run += 1;
        } else {
            if run as f64 * hop_s >= GAP_S - hop_s * 0.5 {
                out.push((run as f64 * hop_s) as f32);
            }
            run = 0;
        }
    }
    out
}

/// The loudness shape over the voiced frames of the phrase.
fn loudness_curve(phrase: &[ExprFrame], hop_s: f64) -> Option<LoudnessCurve> {
    let v: Vec<(f64, f32)> = phrase.iter().filter(|f| f.midi.is_some()).map(|f| (f.t, f.db)).collect();
    if (v.len() as f64) * hop_s < 1.0 {
        return None;
    }
    let level: Vec<f32> = v.iter().map(|x| x.1).collect();
    // Range, peak and slopes on a lightly smoothed curve; swells on a heavily smoothed one.
    let smooth = box_mean(&level, LIGHT_SMOOTH);
    let mut sorted = smooth.clone();
    sorted.sort_by(f32::total_cmp);
    let pct = |q: f32| sorted[((sorted.len() - 1) as f32 * q).round() as usize];
    let (ip, &peak) = smooth.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    let (t0, t1, tp) = (v[0].0, v[v.len() - 1].0, v[ip].0);
    let edge = (smooth.len() / 10).max(5).min(smooth.len());
    let start = median(smooth[..edge].to_vec()).unwrap_or(peak);
    let end = median(smooth[smooth.len() - edge..].to_vec()).unwrap_or(peak);
    let per_s = |db: f32, s: f64| if s > 0.2 { db / s as f32 } else { 0.0 };
    Some(LoudnessCurve {
        range_db: pct(0.95) - pct(0.05),
        peak_at: ((tp - t0) / (t1 - t0).max(hop_s)) as f32,
        rise_db_per_s: per_s(peak - start, tp - t0),
        fall_db_per_s: per_s(peak - end, t1 - tp),
        swells: swells(&box_mean(&level, LEVEL_SMOOTH)),
    })
}

/// Peaks of the smoothed loudness that stand at least [`SWELL_DB`] above the lowest point on each
/// side before a higher peak (or the edge of the phrase).
fn swells(x: &[f32]) -> u32 {
    let n = x.len();
    let mut count = 0;
    for i in 1..n.saturating_sub(1) {
        // A local maximum (the first frame of a flat top).
        if !(x[i] > x[i - 1] && x[i] >= x[i + 1]) {
            continue;
        }
        let side = |range: &mut dyn Iterator<Item = usize>| -> f32 {
            let mut low = x[i];
            for j in range {
                if x[j] > x[i] {
                    break;
                }
                low = low.min(x[j]);
            }
            x[i] - low
        };
        let left = side(&mut (0..i).rev());
        let right = side(&mut (i + 1..n));
        if left.min(right) >= SWELL_DB {
            count += 1;
        }
    }
    count
}

/// When a held note's vibrato starts, and how it goes once there. `None` for a straight note.
fn note_vibrato(points: &[PitchPoint], note_start: f64, hop_s: f64) -> Option<NoteVibrato> {
    // Rate and size from the second half of the note, where a vibrato that blooms late is.
    let n = points.len();
    let tail = &points[n / 2..];
    let is_vibrato = |v: &crate::voice::Vibrato| {
        (VIBRATO_RATES_HZ.0..=VIBRATO_RATES_HZ.1).contains(&v.rate_hz) && v.extent_cents >= VIBRATO_MIN_CENTS
    };
    let reading = match vibrato(tail, hop_s) {
        Some(VibratoReading::Vibrato(v)) if is_vibrato(&v) => v,
        _ => match vibrato(points, hop_s)? {
            VibratoReading::Vibrato(v) if is_vibrato(&v) => v,
            _ => return None,
        },
    };
    // The swing around the note's center line, as a running amplitude; the onset is where it
    // first reaches 70% of the vibrato's size.
    let cents: Vec<f32> = points.iter().map(|p| p.midi.unwrap_or(f32::NAN) * 100.0).collect();
    let filled = fill_gaps(&cents);
    let center = box_mean(&box_mean(&filled, CENTER_HALF), CENTER_HALF);
    let dev2: Vec<f32> = filled.iter().zip(&center).map(|(c, m)| (c - m) * (c - m)).collect();
    let power = box_mean(&dev2, SWING_HALF);
    let threshold = 0.7 * reading.extent_cents;
    let onset = power
        .iter()
        .position(|&p| (2.0 * p).sqrt() >= threshold)
        .map_or(0.0, |i| (points[i].t - note_start).max(0.0));
    Some(NoteVibrato { onset_s: onset as f32, rate_hz: reading.rate_hz, extent_cents: reading.extent_cents })
}

/// Unvoiced frames take the last voiced value (the first ones the first voiced value).
fn fill_gaps(x: &[f32]) -> Vec<f32> {
    let first = x.iter().copied().find(|v| !v.is_nan()).unwrap_or(0.0);
    let mut last = first;
    x.iter()
        .map(|&v| {
            if !v.is_nan() {
                last = v;
            }
            last
        })
        .collect()
}

/// Moving average over ±`half` frames, shrinking at the edges.
fn box_mean(x: &[f32], half: usize) -> Vec<f32> {
    let mut prefix = Vec::with_capacity(x.len() + 1);
    prefix.push(0.0f64);
    for &v in x {
        prefix.push(prefix.last().copied().unwrap_or(0.0) + f64::from(v));
    }
    (0..x.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(x.len()));
            ((prefix[b] - prefix[a]) / (b - a) as f64) as f32
        })
        .collect()
}

fn median(mut v: Vec<f32>) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    Some(v[v.len() / 2])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const HOP: f64 = 0.01;

    /// Frames from a pitch and a level function over `dur` seconds.
    fn phrase(dur: f64, pitch: impl Fn(f64) -> Option<f64>, db: impl Fn(f64) -> f64) -> Vec<ExprFrame> {
        (0..(dur / HOP).round() as usize)
            .map(|i| {
                let t = i as f64 * HOP;
                ExprFrame { t, midi: pitch(t).map(|m| m as f32), db: db(t) as f32 }
            })
            .collect()
    }

    #[test]
    fn a_late_vibrato_is_found_where_it_starts() {
        for (delay, rate, extent) in [(0.6, 5.5, 40.0), (1.0, 6.0, 50.0), (0.0, 5.0, 35.0), (1.4, 5.8, 30.0)]
        {
            let f = phrase(
                2.5,
                |t| {
                    let swing =
                        if t >= delay { extent / 100.0 * (TAU * rate * (t - delay)).sin() } else { 0.0 };
                    Some(55.0 + swing)
                },
                |_| -20.0,
            );
            let e = analyze(&f, HOP).unwrap();
            assert_eq!(e.notes.len(), 1, "{e:#?}");
            let v = e.notes[0].vibrato.flatten().unwrap_or_else(|| panic!("no vibrato: {e:#?}"));
            assert!((f64::from(v.onset_s) - delay).abs() <= 0.15, "delay {delay}: {v:?}");
            assert!((f64::from(v.rate_hz) / rate - 1.0).abs() < 0.08, "{v:?}");
            assert!((f64::from(v.extent_cents) / extent - 1.0).abs() < 0.15, "{v:?}");
        }
        // A straight note says so; a short one is not judged.
        let straight = analyze(&phrase(1.5, |_| Some(55.0), |_| -20.0), HOP).unwrap();
        assert_eq!(straight.notes[0].vibrato, Some(None));
        let short = analyze(&phrase(0.5, |_| Some(55.0), |_| -20.0), HOP).unwrap();
        assert_eq!(short.notes[0].vibrato, None);
    }

    #[test]
    fn one_swell_reads_as_its_range_peak_and_slopes() {
        // 4 s on one note: −30 dB rising to −12 dB at 2.4 s, falling back to −24 dB.
        let db = |t: f64| if t < 2.4 { -30.0 + 18.0 * t / 2.4 } else { -12.0 - 12.0 * (t - 2.4) / 1.6 };
        let e = analyze(&phrase(4.0, |_| Some(52.0), db), HOP).unwrap();
        let l = e.loudness.unwrap();
        assert!((l.range_db - 16.0).abs() < 2.0, "{l:?}");
        assert!((l.peak_at - 0.6).abs() < 0.05, "{l:?}");
        assert!((l.rise_db_per_s - 7.5).abs() < 1.0, "{l:?}");
        assert!((l.fall_db_per_s - 7.5).abs() < 1.5, "{l:?}");
        assert_eq!(l.swells, 1);
        // Two swells, and a flat phrase with none.
        let two = |t: f64| -24.0 + 8.0 * (TAU * t / 2.0 - TAU / 4.0).sin().max(-1.0);
        assert_eq!(analyze(&phrase(4.0, |_| Some(52.0), two), HOP).unwrap().loudness.unwrap().swells, 2);
        let flat = analyze(&phrase(4.0, |_| Some(52.0), |_| -20.0), HOP).unwrap().loudness.unwrap();
        assert_eq!((flat.swells, flat.range_db < 0.5), (0, true), "{flat:?}");
    }

    #[test]
    fn slides_scoops_and_gaps_are_counted() {
        // Note, a 0.15 s slide up three semitones, note, a 0.3 s breath, a scooped note, a fast
        // slide down, note.
        let pitch = |t: f64| -> Option<f64> {
            match t {
                t if t < 0.8 => Some(50.0),
                t if t < 0.95 => Some(50.0 + 3.0 * (t - 0.8) / 0.15),
                t if t < 1.8 => Some(53.0),
                t if t < 2.1 => None,
                t if t < 2.25 => Some(53.0 + 2.0 * (t - 2.1) / 0.15),
                t if t < 3.0 => Some(55.0),
                t if t < 3.05 => Some(55.0 - 2.0 * (t - 3.0) / 0.05),
                t if t < 3.8 => Some(53.0),
                _ => None,
            }
        };
        let e = analyze(&phrase(4.0, pitch, |_| -20.0), HOP).unwrap();
        assert_eq!(e.notes.len(), 4, "{e:#?}");
        assert_eq!(e.slides.count, 2, "{:?}", e.slides);
        assert_eq!(e.slides.scoops, 1, "{:?}", e.slides);
        let speed = e.slides.median_speed.unwrap();
        assert!((15.0..=45.0).contains(&speed), "{:?}", e.slides);
        assert_eq!(e.timing.gaps, 1, "{:?}", e.timing);
        assert!((e.timing.median_gap_s.unwrap() - 0.3).abs() < 0.02, "{:?}", e.timing);
        assert!((e.span_s - 3.8).abs() < 0.02);
        assert!((e.timing.voiced_share - 3.5 / 3.8).abs() < 0.02, "{:?}", e.timing);
    }

    #[test]
    fn silence_has_no_expression() {
        assert_eq!(analyze(&phrase(2.0, |_| None, |_| -60.0), HOP), None);
    }
}
