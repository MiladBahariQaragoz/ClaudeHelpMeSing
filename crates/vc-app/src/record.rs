//! Turns a finished drill take into the session-log records (schema v1, `docs/schema/v1.md`).

use crate::drill::FinishedTake;
use crate::engine::SAMPLE_RATE;
use vc_core::Note;
use vc_drills::{BreakKind, Detail, Feedback, Outcome};
use vc_dsp::notes::{GlideKind, SungNote};
use vc_log::{
    BreakRecord, Cue, DroneDegreeRecord, DroneRecord, FaceRow, FrameRow, GlideRecord, HissRecord,
    MelodyRecord, MelodyStepRecord, MessaRecord, NoteRecord, PatternNoteRecord, PhraseRecord, Pitch,
    SCHEMA_VERSION, SirenRecord, SustainRecord, TakeDetail, TakeMetrics, TakeRecord, TakeSummary, TakeTiming,
    VowelWindowRecord, VowelsRecord, round,
};

use vc_vision::FaceMetrics;

/// One tracked camera frame on the session clock, as measured (not relative to the neutral face).
#[derive(Clone, Copy, Debug)]
pub struct FaceFrame {
    /// Capture time, session seconds.
    pub t: f64,
    /// `None`: no face in the frame.
    pub metrics: Option<FaceMetrics>,
}

/// Fewest voiced face frames for a face-vs-pitch correlation (about two thirds of a second).
const MIN_PAIRS: usize = 20;
/// Least pitch spread (standard deviation, semitones) for a correlation to mean anything: on one
/// held note the pitch hardly moves and r is noise.
const MIN_PITCH_SD: f64 = 0.3;
/// A face frame is paired with the audio frame nearest in time, if it is this close, seconds.
const PAIR_S: f64 = 0.006;

/// Pearson correlation; `None` with too few pairs or no spread in either series.
fn pearson(xs: &[f64], ys: &[f64]) -> Option<f64> {
    let n = xs.len();
    if n < MIN_PAIRS || n != ys.len() {
        return None;
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let (mx, my) = (mean(xs), mean(ys));
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in xs.iter().zip(ys) {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx) * (x - mx);
        syy += (y - my) * (y - my);
    }
    (sxx > 1e-12 && syy > 1e-12).then(|| sxy / (sxx * syy).sqrt())
}

/// Face metrics of a take's singing window against the sung pitch.
#[derive(Debug, Default, PartialEq)]
struct FaceSummary {
    found_pct: Option<f64>,
    mouth_open_median: Option<f64>,
    brow_raise_r: Option<f64>,
    mouth_open_r: Option<f64>,
    head_pitch_r: Option<f64>,
}

/// `face` rows and `frames` rows are both of one take; values are as written to `face.csv`.
fn face_summary(face: &[FaceRow], frames: &[FrameRow]) -> FaceSummary {
    let sing: Vec<&FaceRow> = face.iter().filter(|r| r.stage == "sing").collect();
    if sing.is_empty() {
        return FaceSummary::default();
    }
    let found = sing.iter().filter(|r| r.values.is_some()).count();
    // Voiced singing frames, by time, as (seconds, MIDI).
    let voiced: Vec<(f64, f64)> = frames
        .iter()
        .filter(|f| f.stage == "sing")
        .filter_map(|f| f.f0_hz.map(|hz| (f.t_ms / 1000.0, 69.0 + 12.0 * (hz / 440.0).log2())))
        .collect();
    let mut pitch = Vec::new();
    let mut values: Vec<[f64; 11]> = Vec::new();
    for r in &sing {
        let Some(v) = r.values else { continue };
        let t = r.t_ms / 1000.0;
        let i = voiced.partition_point(|(ft, _)| *ft < t);
        let near = [i.checked_sub(1), Some(i)]
            .into_iter()
            .flatten()
            .filter_map(|j| voiced.get(j))
            .min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs()));
        if let Some(&(ft, midi)) = near
            && (ft - t).abs() <= PAIR_S
        {
            pitch.push(midi);
            values.push(v);
        }
    }
    let column = |i: usize| values.iter().map(|v| v[i]).collect::<Vec<f64>>();
    let sd = |v: &[f64]| {
        let m = v.iter().sum::<f64>() / v.len().max(1) as f64;
        (v.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / v.len().max(1) as f64).sqrt()
    };
    let moving = pitch.len() >= MIN_PAIRS && sd(&pitch) >= MIN_PITCH_SD;
    let r = |i: usize| if moving { pearson(&pitch, &column(i)).map(|r| round(r, 2)) } else { None };
    let mut mouth = column(0);
    mouth.sort_by(f64::total_cmp);
    FaceSummary {
        found_pct: Some(round(found as f64 * 100.0 / sing.len() as f64, 1)),
        mouth_open_median: mouth.get(mouth.len() / 2).map(|&m| round(m, 4)),
        brow_raise_r: r(5),
        mouth_open_r: r(0),
        head_pitch_r: r(9),
    }
}

/// Stage of a moment in the take, as in the frame CSV.
fn stage_at(t: f64, take: &FinishedTake) -> &'static str {
    if t < take.sing_from_s - take.gap_s {
        "listen"
    } else if t < take.sing_from_s {
        "gap"
    } else if t < take.sing_to_s {
        // Exactly the frames the drill scored (and counted as phonation time): frames stop
        // being collected when the take is scored.
        "sing"
    } else {
        "done"
    }
}

fn pitch(midi: f64) -> Pitch {
    let note = Note::from_midi(midi.round() as i32).map_or_else(String::new, |n| n.to_string());
    Pitch { note, hz: round(440.0 * 2f64.powf((midi - 69.0) / 12.0), 2), midi: round(midi, 2) }
}

fn outcome(o: Outcome) -> &'static str {
    match o {
        Outcome::Hit => "hit",
        Outcome::Miss => "miss",
        Outcome::NoSteadyNote => "no-steady-note",
        Outcome::Silent => "silent",
    }
}

fn feedback(f: Feedback) -> &'static str {
    f.as_str()
}

fn note_record(n: &SungNote, target: f64) -> NoteRecord {
    NoteRecord {
        voiced_start_s: round(n.voiced_start_s, 3),
        start_s: round(n.start_s, 3),
        end_s: round(n.end_s, 3),
        pitch: pitch(f64::from(n.midi)),
        cents_error: Some(round((f64::from(n.midi) - target) * 100.0, 1)),
        steadiness_cents: round(f64::from(n.steadiness_cents), 1),
        drift_cents: round(f64::from(n.drift_cents), 1),
        onset_cents: n.onset_cents.map(|c| round(f64::from(c), 1)),
    }
}

/// Builds the record for take number `index` of session `session_id`. `face`: the camera frames
/// tracked during the session (only those inside the take are used); `neutral`: the neutral face
/// in effect, which face values are written relative to.
/// The melody parts of a take: summary keys, pattern notes and the `melody` block.
fn melody_into(
    m: &vc_drills::MelodyScore,
    task: &vc_drills::Task,
    sm: &mut TakeMetrics,
    detail: &mut TakeDetail,
) {
    sm.notes_expected = Some(m.expected() as u32);
    sm.notes_hit = Some(m.scale.hits() as u32);
    sm.notes_kept = Some(m.kept() as u32);
    sm.interval_error_cents = m.interval_error_cents().map(|c| round(f64::from(c), 1));
    sm.contour_ok = Some(m.contour_ok());
    sm.start_cents = m.start_cents().map(|c| round(f64::from(c), 1));
    detail.pattern_notes = pattern_records(&m.scale);
    let (heard, note_s) = match task {
        vc_drills::Task::Melody { heard, note_s, .. } => (*heard, f64::from(*note_s)),
        vc_drills::Task::Drone { notes, note_s, .. } => (notes.len() as u32, f64::from(*note_s)),
        _ => (m.expected() as u32, 0.0),
    };
    detail.melody = Some(MelodyRecord {
        label: task.label(),
        heard,
        note_s: round(note_s, 3),
        offset_cents: m.offset_cents.map(|c| round(f64::from(c), 1)),
        start_cents: m.start_cents().map(|c| round(f64::from(c), 1)),
        interval_error_cents: m.interval_error_cents().map(|c| round(f64::from(c), 1)),
        notes_kept: m.kept() as u32,
        notes_expected: m.expected() as u32,
        contour_ok: m.contour_ok(),
        steps: m
            .steps
            .iter()
            .map(|st| MelodyStepRecord {
                from: st.from as u32 + 1,
                to: st.from as u32 + 2,
                expected_semitones: f64::from(st.expected_semitones),
                sung_cents: st.sung_cents.map(|c| round(f64::from(c), 1)),
                error_cents: st.error_cents.map(|c| round(f64::from(c), 1)),
                contour_ok: st.contour_ok,
                hit: st.hit,
            })
            .collect(),
    });
}

/// Spaced-repetition items of an interval or melody take: the interval in its direction (right when
/// both notes were sung, the first within tolerance of the note heard and the step within
/// tolerance), or the melody length (right on a hit).
fn melody_items(
    m: &vc_drills::MelodyScore,
    task: &vc_drills::Task,
    interval: bool,
    hit: bool,
) -> Vec<vc_log::ItemResult> {
    let vc_drills::Task::Melody { notes, .. } = task else { return Vec::new() };
    if interval && notes.len() == 2 {
        let step = notes[1] - notes[0];
        let Some(interval) = vc_drills::theory::Interval::from_semitones(step.abs().round() as i32) else {
            return Vec::new();
        };
        let right = m.kept() == 2 && m.started_on_note() && m.steps.first().is_some_and(|s| s.hit);
        return vec![vc_log::ItemResult { item: interval.item(step > 0.0), right }];
    }
    vec![vc_log::ItemResult { item: format!("length {}", notes.len()), right: hit }]
}

/// Every note of a scale or melody with the held note matched to it.
fn pattern_records(s: &vc_drills::ScaleScore) -> Vec<PatternNoteRecord> {
    s.notes
        .iter()
        .enumerate()
        .map(|(i, n)| PatternNoteRecord {
            index: i as u32 + 1,
            target: pitch(f64::from(n.target_midi)),
            sung: n.note.as_ref().map(|m| note_record(m, f64::from(n.target_midi))),
            cents_error: n.cents_error.map(|c| round(f64::from(c), 1)),
            hit: n.hit,
        })
        .collect()
}

pub fn take_record(
    index: u32,
    session_id: &str,
    t: &FinishedTake,
    face: &[FaceFrame],
    neutral: Option<&FaceMetrics>,
) -> TakeRecord {
    let r = &t.result;
    let target = f64::from(r.target_midi);
    let target_hz = 440.0 * 2f64.powf((target - 69.0) / 12.0);
    // The after-take sentence, when the feedback level showed it.
    let cue = t.cue.as_ref().map(|text| Cue { kind: "result".into(), id: None, text: text.clone() });
    // Each held note against what it was meant to be: the target, the scale note it was matched to
    // (or the nearest one), or nothing for a siren (it has no target note to hold).
    let note_target = |n: &SungNote| -> Option<f64> {
        match &r.detail {
            Detail::Single => Some(target),
            Detail::Scale(_) | Detail::Melody(_) | Detail::Drone(_) => r
                .detail
                .pattern()?
                .notes
                .iter()
                .find(|x| x.note.is_some_and(|m| m.start_s == n.start_s))
                .or_else(|| {
                    r.detail.pattern()?.notes.iter().min_by(|a, b| {
                        (a.target_midi - n.midi).abs().total_cmp(&(b.target_midi - n.midi).abs())
                    })
                })
                .map(|x| f64::from(x.target_midi)),
            Detail::Siren(_) | Detail::Hiss(_) | Detail::Phrase(_) | Detail::Imitate(_) => None,
            Detail::Sustain(_) | Detail::Vowels(_) | Detail::Messa(_) | Detail::Contrast(_) => Some(target),
        }
    };
    let notes: Vec<NoteRecord> = r
        .segmentation
        .notes
        .iter()
        .map(|n| {
            let mut rec = note_record(n, note_target(n).unwrap_or(target));
            if note_target(n).is_none() {
                rec.cents_error = None;
            }
            rec
        })
        .collect();
    let mut abs: Vec<f64> = match &r.detail {
        // Pattern notes that were sung, against their own targets; extra notes do not count.
        Detail::Scale(_) | Detail::Melody(_) | Detail::Drone(_) => {
            let s = r.detail.pattern().expect("these details have a pattern");
            s.notes.iter().filter_map(|n| n.cents_error.map(|c| f64::from(c).abs())).collect()
        }
        _ => notes.iter().filter_map(|n| n.cents_error.map(f64::abs)).collect(),
    };
    abs.sort_by(|a, b| a.total_cmp(b));
    let tol = f64::from(r.tolerance_cents);
    let within = (!abs.is_empty())
        .then(|| round(abs.iter().filter(|&&c| c <= tol).count() as f64 * 100.0 / abs.len() as f64, 1));
    let mut summary = TakeSummary {
        index,
        drill_id: t.drill_id.clone(),
        file: String::new(),
        frames_csv: None,
        audio_flac: None,
        face_csv: None,
        started_s: round(t.take_start_s, 3),
        ended_s: round(t.scored_at_s, 3),
        feedback_level: feedback(t.params.feedback).into(),
        cue: cue.clone(),
        cue_in_effect: t.cue_in_effect.clone(),
        summary: TakeMetrics {
            outcome: outcome(r.outcome).into(),
            target_note: Some(pitch(target).note),
            target_hz: Some(round(target_hz, 2)),
            cents_error: r.cents_error.map(|c| round(f64::from(c), 1)),
            tolerance_cents: tol,
            notes: notes.len() as u32,
            median_abs_cents: abs.get(abs.len() / 2).map(|&c| round(c, 1)),
            within_tolerance_pct: within,
            steadiness_cents: r.note.map(|n| round(f64::from(n.steadiness_cents), 1)),
            onset_cents: r.note.and_then(|n| n.onset_cents).map(|c| round(f64::from(c), 1)),
            phonation_s: round(f64::from(r.voiced_s), 2),
            face_found_pct: None,
            mouth_open_median: None,
            brow_raise_vs_pitch_r: None,
            mouth_open_vs_pitch_r: None,
            head_pitch_vs_pitch_r: None,
            notes_expected: None,
            notes_hit: None,
            range_low_midi: None,
            range_high_midi: None,
            breaks: None,
            ..TakeMetrics::default()
        },
        plan_block: t.plan_block,
        probe: t
            .probe
            .as_ref()
            .map(|p| vc_log::ProbeRecord { problem: p.problem.clone(), arm: p.arm.as_str().into() }),
        experiment: t.experiment.clone(),
        imagine_s: t.params.imagine_s.map(f64::from),
        contrast: match &r.task {
            vc_drills::Task::Contrast { pair, .. } => Some(pair.as_str().into()),
            _ => None,
        },
        way: match &r.task {
            vc_drills::Task::Contrast { way, .. } => Some((*way).into()),
            _ => t.variation.map(|v| v.as_str().into()),
        },
        condition: t.params.condition.map(|c| c.as_str().into()),
        items: Vec::new(),
        ratings: None,
    };
    let kind = |k: GlideKind| match k {
        GlideKind::Attack => "attack",
        GlideKind::Transition => "transition",
        GlideKind::Release => "release",
        GlideKind::Free => "free",
    };
    let mut detail = TakeDetail {
        schema_version: SCHEMA_VERSION,
        session_id: session_id.into(),
        index,
        drill_id: t.drill_id.clone(),
        params: serde_json::json!({
            "low": t.params.low.to_string(),
            "high": t.params.high.to_string(),
            "feedback": feedback(t.params.feedback),
            "summary_every": t.params.summary_every,
            "tolerance_cents": t.params.tolerance_cents,
            "intervals": t.params.intervals.map(|s| s.names()),
            "direction": t.params.direction.map(|d| d.as_str()),
            "length": t.params.length,
            "max_leap": t.params.max_leap,
            "imagine_s": t.params.imagine_s,
        })
        .as_object()
        .map(|o| {
            // Leave out the phase 5 keys a drill does not use (tolerance_cents null means the ladder).
            let unused = |k: &str, v: &serde_json::Value| {
                v.is_null() && ["intervals", "direction", "length", "max_leap", "imagine_s"].contains(&k)
            };
            serde_json::Value::Object(
                o.iter().filter(|(k, v)| !unused(k, v)).map(|(k, v)| (k.clone(), v.clone())).collect(),
            )
        })
        .unwrap_or_default(),
        timing: TakeTiming {
            take_start_s: round(t.take_start_s, 3),
            sing_from_s: round(t.sing_from_s, 3),
            sing_to_s: round(t.sing_to_s, 3),
            scored_at_s: round(t.scored_at_s, 3),
            output_delay_s: round(t.output_delay_s, 3),
        },
        target: Some(pitch(target)),
        tolerance_cents: tol,
        outcome: outcome(r.outcome).into(),
        scored_note: r.note.as_ref().map(|n| note_record(n, target)),
        notes,
        glides: r
            .segmentation
            .glides
            .iter()
            .map(|g| GlideRecord {
                kind: kind(g.kind).into(),
                start_s: round(g.start_s, 3),
                end_s: round(g.end_s, 3),
                from_midi: round(f64::from(g.from_midi), 2),
                to_midi: round(f64::from(g.to_midi), 2),
                semitones_per_s: round(f64::from(g.semitones_per_s()), 1),
            })
            .collect(),
        cue,
        cue_in_effect: t.cue_in_effect.clone(),
        tolerance_changed_to: t.tolerance_change.map(f64::from),
        pattern_notes: Vec::new(),
        siren: None,
        sustain: None,
        hiss: None,
        vowels: None,
        messa: None,
        discrimination: None,
        melody: None,
        drone: None,
        quiz: None,
        face_baseline: None,
        voice: None,
        phrase: None,
        expression: None,
        imitation: None,
    };
    // Sing-along takes say whether the mic heard the speakers (such takes are left out).
    if t.params.along && r.task.has_target() {
        summary.summary.echo_leak = Some(r.leak);
    }
    match &r.detail {
        Detail::Single => {}
        Detail::Imitate(i) => {
            let m = &mut summary.summary;
            m.target_note = None;
            m.target_hz = None;
            detail.target = None;
            // A song take is compared with the song as an imitation is.
            let ref_dur = match &r.task {
                vc_drills::Task::Imitate { reference } => Some(reference.dur_s),
                vc_drills::Task::Song { section } => Some(section.dur_s()),
                _ => None,
            };
            if let (Some(i), Some(ref_dur)) = (i, ref_dur) {
                m.similarity = Some(round(f64::from(i.similarity), 1));
                let r1 = |x: f32| round(f64::from(x), 1);
                detail.imitation = Some(vc_log::ImitationRecord {
                    reference_id: i.reference_id.clone(),
                    reference_name: i.reference_name.clone(),
                    section: t
                        .params
                        .section
                        .map_or([0.0, round(f64::from(ref_dur), 2)], |[a, b]| [f64::from(a), f64::from(b)]),
                    key_offset_cents: r1(i.key_offset_cents),
                    level_offset_db: r1(i.level_offset_db),
                    tempo: round(f64::from(i.tempo), 2),
                    similarity: r1(i.similarity),
                    differences: i.differences.clone(),
                    sections: i
                        .sections
                        .iter()
                        .map(|s| vc_log::ImitationSectionRecord {
                            ref_start_s: round(s.ref_start_s, 2),
                            ref_end_s: round(s.ref_end_s, 2),
                            take_start_s: round(s.take_start_s, 2),
                            take_end_s: round(s.take_end_s, 2),
                            ref_pitch: s.ref_midi.map(|m| pitch(f64::from(m))),
                            pitch_cents: s.pitch_cents.map(r1),
                            loudness_db: s.loudness_db.map(r1),
                            tempo: round(f64::from(s.tempo), 2),
                        })
                        .collect(),
                });
            }
        }
        Detail::Phrase(p) => {
            let m = &mut summary.summary;
            m.target_note = None;
            m.target_hz = None;
            m.range_low_midi = p.low_midi.map(|v| round(f64::from(v), 2));
            m.range_high_midi = p.high_midi.map(|v| round(f64::from(v), 2));
            detail.target = None;
            detail.phrase = Some(PhraseRecord {
                text: p.text.clone(),
                span_s: round(f64::from(p.span_s), 2),
                voiced_s: round(f64::from(p.voiced_s), 2),
                low: p.low_midi.map(|v| pitch(f64::from(v))),
                high: p.high_midi.map(|v| pitch(f64::from(v))),
            });
        }
        Detail::Sustain(s) | Detail::Contrast(s) => {
            summary.summary.held_s = Some(round(f64::from(s.held_s), 2));
            detail.sustain =
                Some(SustainRecord { held_s: round(f64::from(s.held_s), 2), min_s: s.min_s.map(f64::from) });
        }
        Detail::Hiss(h) => {
            let m = &mut summary.summary;
            m.held_s = Some(round(f64::from(h.longest_s), 2));
            m.sound = Some(h.sound.clone());
            m.target_note = None;
            m.target_hz = None;
            detail.target = None;
            detail.hiss = Some(HissRecord {
                sound: h.sound.clone(),
                longest_s: round(f64::from(h.longest_s), 2),
                floor_dbfs: round(f64::from(h.floor_dbfs), 1),
                threshold_dbfs: round(f64::from(h.threshold_dbfs), 1),
            });
        }
        Detail::Vowels(v) => {
            detail.vowels = v.as_ref().map(|v| VowelsRecord {
                voiced_share: round(f64::from(v.voiced_share), 3),
                windows: v
                    .windows
                    .iter()
                    .map(|w| VowelWindowRecord {
                        vowel: w.vowel.clone(),
                        start_s: round(w.start_s, 3),
                        end_s: round(w.end_s, 3),
                        mouth_open: None,
                    })
                    .collect(),
            });
        }
        Detail::Messa(m) => {
            if let Some(m) = m {
                summary.summary.swell_db = Some(round(f64::from(m.rise_db.min(m.fall_db)), 1));
                summary.summary.cents_per_10db = m.cents_per_10db.map(|c| round(f64::from(c), 1));
            }
            detail.messa = m.map(|m| MessaRecord {
                voiced_s: round(f64::from(m.voiced_s), 2),
                rise_db: round(f64::from(m.rise_db), 1),
                fall_db: round(f64::from(m.fall_db), 1),
                peak_at: round(f64::from(m.peak_at), 2),
                unevenness_db: round(f64::from(m.unevenness_db), 2),
                cents_per_10db: m.cents_per_10db.map(|c| round(f64::from(c), 1)),
                cents_error: m.cents_error.map(|c| round(f64::from(c), 1)),
            });
        }
        Detail::Scale(s) => {
            summary.summary.notes_expected = Some(s.notes.len() as u32);
            summary.summary.notes_hit = Some(s.hits() as u32);
            detail.pattern_notes = pattern_records(s);
        }
        Detail::Melody(m) => {
            melody_into(m, &r.task, &mut summary.summary, &mut detail);
            let interval = vc_drills::def::find(&t.drill_id).is_some_and(|d| d.kind.is_interval());
            summary.items = melody_items(m, &r.task, interval, r.outcome == Outcome::Hit);
        }
        Detail::Drone(d) => {
            melody_into(&d.melody, &r.task, &mut summary.summary, &mut detail);
            summary.summary.drone_leak = Some(d.leak);
            // A take where the mic heard the drone says nothing about the singer's tuning.
            if !d.leak {
                let tol = r.tolerance_cents;
                summary.items = d
                    .degrees
                    .iter()
                    .map(|g| vc_log::ItemResult {
                        item: format!("degree {}", g.degree),
                        right: g.et_cents.is_some_and(|c| c.abs() <= tol),
                    })
                    .collect();
            }
            detail.drone = Some(DroneRecord {
                tonic: pitch(f64::from(d.tonic_midi)),
                leak: d.leak,
                degrees: d
                    .degrees
                    .iter()
                    .map(|g| DroneDegreeRecord {
                        degree: g.degree,
                        et_cents: g.et_cents.map(|c| round(f64::from(c), 1)),
                        just_cents: g.just_cents.map(|c| round(f64::from(c), 1)),
                    })
                    .collect(),
            });
        }
        Detail::Siren(s) => {
            let m = &mut summary.summary;
            m.range_low_midi = s.low_midi.map(|v| round(f64::from(v), 2));
            m.range_high_midi = s.high_midi.map(|v| round(f64::from(v), 2));
            m.breaks = Some(s.breaks.len() as u32);
            let start = match &r.task {
                vc_drills::Task::Siren { low, .. } => f64::from(*low),
                _ => f64::from(s.low_midi.unwrap_or(s.top_midi)),
            };
            detail.siren = Some(SirenRecord {
                start: pitch(start),
                top: pitch(f64::from(s.top_midi)),
                low_reached: s.low_midi.map(|v| pitch(f64::from(v))),
                high_reached: s.high_midi.map(|v| pitch(f64::from(v))),
                reached: s.reached,
                breaks: s
                    .breaks
                    .iter()
                    .map(|b| BreakRecord {
                        kind: match b.kind {
                            BreakKind::Jump => "jump",
                            BreakKind::Gap => "gap",
                        }
                        .into(),
                        t_s: round(b.t, 3),
                        from: pitch(f64::from(b.from_midi)),
                        to: pitch(f64::from(b.to_midi)),
                    })
                    .collect(),
            });
        }
    }
    let frames: Vec<FrameRow> = t
        .frames
        .iter()
        .map(|f| FrameRow {
            t_ms: f.t * 1000.0,
            stage: stage_at(f.t, t),
            f0_hz: f.f0_hz.map(f64::from),
            confidence: f64::from(f.clarity),
            loudness_dbfs: f64::from(f.level_dbfs),
            target_hz: r.task.has_target().then_some(target_hz),
        })
        .collect();
    // Contrast takes: how loud, to compare soft, loud and medium (as the mic heard it).
    if matches!(r.detail, Detail::Contrast(_)) {
        let mut db: Vec<f64> = frames
            .iter()
            .filter(|f| f.stage == "sing" && f.f0_hz.is_some())
            .map(|f| f.loudness_dbfs)
            .collect();
        db.sort_by(f64::total_cmp);
        summary.summary.loudness_dbfs = db.get(db.len() / 2).map(|&v| round(v, 1));
    }
    let face: Vec<FaceRow> = face
        .iter()
        .filter(|f| f.t >= t.take_start_s && f.t <= t.scored_at_s)
        .map(|f| FaceRow {
            t_ms: f.t * 1000.0,
            stage: stage_at(f.t, t),
            values: f.metrics.map(|m| neutral.map_or(m, |n| m.minus(n)).to_array().map(f64::from)),
        })
        .collect();
    if !face.is_empty() {
        let fs = face_summary(&face, &frames);
        let m = &mut summary.summary;
        m.face_found_pct = fs.found_pct;
        m.mouth_open_median = fs.mouth_open_median;
        m.brow_raise_vs_pitch_r = fs.brow_raise_r;
        m.mouth_open_vs_pitch_r = fs.mouth_open_r;
        m.head_pitch_vs_pitch_r = fs.head_pitch_r;
        detail.face_baseline = Some(if neutral.is_some() { "neutral" } else { "raw" }.into());
        // Vowel ladder: how far the mouth opened on each vowel.
        if let Some(v) = &mut detail.vowels {
            for w in &mut v.windows {
                let mut m: Vec<f64> = face
                    .iter()
                    .filter(|f| f.t_ms / 1000.0 >= w.start_s && f.t_ms / 1000.0 < w.end_s)
                    .filter_map(|f| f.values.map(|v| v[0]))
                    .collect();
                m.sort_by(f64::total_cmp);
                w.mouth_open = m.get(m.len() / 2).map(|&x| round(x, 4));
            }
        }
    }
    let sr = f64::from(SAMPLE_RATE);
    let audio_window = Some(((t.take_start_s * sr) as u64, (t.scored_at_s * sr) as u64));
    TakeRecord { summary, detail, frames, face, audio_window }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Frame;
    use vc_drills::{Stage, Take, TakeEvent, Timing};
    use vc_dsp::notes::PitchPoint;

    const TIMING: Timing = Timing { listen_s: 1.2, gap_s: 0.5, sing_s: 3.5 };

    /// Drives one take as the app does: frames arrive in batches, are kept while the take runs and
    /// pushed to the drill, then the drill is ticked at the live clock (sometimes exactly at the
    /// newest frame). `voiced(t)` says when the mic hears a pitch.
    fn drive(start: f64, voiced: impl Fn(f64) -> bool) -> FinishedTake {
        let (mut take, _) = Take::start(TIMING, 0.011, vc_drills::Task::Single { target: 57.0 }, 50.0, start);
        let mut frames = Vec::new();
        let mut result = None;
        let mut n = 0u32;
        let mut scored_at = 0.0;
        while result.is_none() {
            let batch: Vec<Frame> = (0..3)
                .map(|_| {
                    n += 1;
                    let t = start + f64::from(n) * 0.01;
                    let hz = voiced(t - start).then_some(220.0 + (n % 7) as f32);
                    Frame { t, f0_hz: hz, clarity: 0.9, level_dbfs: -20.0 }
                })
                .collect();
            if take.stage() != Stage::Done {
                frames.extend_from_slice(&batch);
            }
            let points: Vec<PitchPoint> = batch
                .iter()
                .map(|f| PitchPoint { t: f.t, midi: f.f0_hz.map(|hz| 69.0 + 12.0 * (hz / 440.0).log2()) })
                .collect();
            take.push(&points);
            let now = batch[2].t + if n.is_multiple_of(2) { 0.0 } else { 0.004 };
            for e in take.tick(now) {
                if let TakeEvent::Scored(r) = e {
                    result = Some(r);
                    scored_at = now;
                }
            }
        }
        let (sing_from_s, sing_to_s) = take.sing_window();
        FinishedTake {
            drill_id: "pitch-match".into(),
            params: vc_drills::def::find("pitch-match").unwrap().defaults,
            result: result.unwrap(),
            cue: Some("cue".into()),
            cue_in_effect: None,
            plan_block: None,
            probe: None,
            tolerance_change: None,
            take_start_s: start,
            gap_s: take.gap_s(),
            sing_from_s,
            sing_to_s,
            scored_at_s: scored_at,
            output_delay_s: take.output_delay_s(),
            frames,
            variation: None,
            experiment: None,
        }
    }

    /// Voiced `sing` rows in a written frame CSV, in seconds.
    fn csv_phonation(path: &std::path::Path) -> f64 {
        let text = std::fs::read_to_string(path).unwrap();
        let rows = text.lines().skip(1).map(|l| l.split(',').collect::<Vec<_>>());
        rows.filter(|c| c[1] == "sing" && c[3] == "1").count() as f64 * 0.01
    }

    #[test]
    fn phonation_time_matches_the_voiced_frames_in_the_csvs() {
        let root = std::env::temp_dir().join(format!("vc-app-phonation-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let started: jiff::ZonedDateTime = "2026-12-03T19:05:12+01:00[+01:00]".parse().unwrap();
        let mut log = vc_log::SessionLog::new(root.clone(), "a1b2c3", &started, "0.1.0", SAMPLE_RATE);
        // Speaker leak in listen/gap, a held note that ends the turn early, voicing right up to the
        // window edges, and a take that runs the whole window with broken voicing.
        let takes = [
            drive(10.0, |t| t < 1.6 || (1.75..3.4).contains(&t)),
            drive(20.0, |t| t < 1.2 || t >= 1.71),
            drive(30.0, |t| (t * 10.0) as i64 % 3 != 0),
        ];
        for (i, t) in takes.iter().enumerate() {
            log.write_take(take_record(i as u32 + 1, "a1b2c3", t, &[], None), None).unwrap();
        }
        let dir = log.dir().unwrap().to_path_buf();
        let session = log.session().clone();
        let mut total = 0.0;
        for t in &session.takes {
            let csv = csv_phonation(&dir.join(t.frames_csv.as_ref().unwrap()));
            assert!(csv > 0.5, "the take was sung");
            assert!(
                (t.summary.phonation_s - csv).abs() < 1e-9,
                "take {}: {} vs CSV {csv}",
                t.index,
                t.summary.phonation_s
            );
            total += csv;
        }
        assert!((session.phonation_seconds - total).abs() < 1e-9, "{} vs {total}", session.phonation_seconds);
        std::fs::remove_dir_all(root).unwrap();
    }

    fn face_with(mouth: f32, brow: f32) -> FaceMetrics {
        FaceMetrics { mouth_open: mouth, brow_raise: brow, ..FaceMetrics::default() }
    }

    #[test]
    fn ear_takes_list_their_items_for_spaced_repetition() {
        let interval = |drill: &str, first: f32, second: f32| {
            let task = vc_drills::Task::Melody { notes: vec![57.0, 64.0], note_s: 0.8, heard: 2 };
            let t = drive_task(drill, task, move |t| {
                if t < 0.9 {
                    Some(first)
                } else if (1.0..1.9).contains(&t) {
                    Some(second)
                } else {
                    None
                }
            });
            take_record(1, "a1b2c3", &t, &[], None).summary.items
        };
        let item = |item: &str, right: bool| vc_log::ItemResult { item: item.into(), right };
        assert_eq!(interval("interval-echo", 57.0, 64.0), [item("P5 up", true)]);
        assert_eq!(interval("interval-sing", 57.0, 63.0), [item("P5 up", false)], "a semitone short");
        // The right size, but started 80 cents below the note heard: the item was not right.
        assert_eq!(interval("interval-echo", 56.2, 63.2), [item("P5 up", false)], "started off the note");
        let task = vc_drills::Task::Melody { notes: vec![57.0, 59.0, 61.0], note_s: 0.55, heard: 3 };
        let notes = [57.0, 59.0, 61.0];
        let t = drive_task("melody-echo", task, move |t| notes.get((t / 0.6) as usize).copied());
        assert_eq!(take_record(1, "a1b2c3", &t, &[], None).summary.items, [item("length 3", true)]);
        // Other takes list none.
        assert!(take_record(1, "a1b2c3", &drive(10.0, |t| t < 1.6), &[], None).summary.items.is_empty());
        // A shake-up take logs its way.
        let mut t = drive(10.0, |t| t < 1.6);
        t.variation = Some(vc_drills::def::Variation::Tender);
        assert_eq!(take_record(1, "a1b2c3", &t, &[], None).summary.way.as_deref(), Some("tender"));
    }

    #[test]
    fn face_frames_of_the_take_are_written_relative_to_the_neutral_face() {
        let take = drive(10.0, |t| (1.75..3.4).contains(&t));
        // 30 fps from before the take to after it; the face is lost for a moment mid-take.
        let face: Vec<FaceFrame> = (0..200)
            .map(|i| {
                let t = 9.0 + f64::from(i) / 30.0;
                let lost = (12.0..12.2).contains(&t);
                FaceFrame { t, metrics: (!lost).then(|| face_with(0.25, 0.1)) }
            })
            .collect();
        let neutral = face_with(0.05, 0.1);
        let r = take_record(1, "a1b2c3", &take, &face, Some(&neutral));
        assert!(r.face.first().unwrap().t_ms >= take.take_start_s * 1000.0);
        assert!(r.face.last().unwrap().t_ms <= take.scored_at_s * 1000.0);
        assert!(r.face.iter().any(|f| f.stage == "listen") && r.face.iter().any(|f| f.stage == "sing"));
        let v = r.face.iter().find_map(|f| f.values).unwrap();
        assert!((v[0] - 0.2).abs() < 1e-6, "mouth relative to neutral: {}", v[0]);
        assert!(v[5].abs() < 1e-6, "brows as neutral");
        assert_eq!(r.detail.face_baseline.as_deref(), Some("neutral"));
        let m = &r.summary.summary;
        assert!(m.face_found_pct.unwrap() > 85.0 && m.face_found_pct.unwrap() < 100.0, "{m:?}");
        assert_eq!(m.mouth_open_median, Some(0.2));
        // One held note: the pitch hardly moves, so no correlation is claimed.
        assert_eq!(m.brow_raise_vs_pitch_r, None);

        let raw = take_record(1, "a1b2c3", &take, &face, None);
        assert_eq!(raw.detail.face_baseline.as_deref(), Some("raw"));
        let none = take_record(1, "a1b2c3", &take, &[], None);
        assert!(none.face.is_empty());
        assert_eq!(none.detail.face_baseline, None);
        assert_eq!(none.summary.summary.face_found_pct, None);
    }

    #[test]
    fn brows_that_rise_with_the_pitch_correlate() {
        // A two-second slide up an octave, voiced throughout; brows follow the pitch, the mouth
        // does not move with it.
        let frames: Vec<FrameRow> = (0..200)
            .map(|i| FrameRow {
                t_ms: 5000.0 + f64::from(i) * 10.0,
                stage: "sing",
                f0_hz: Some(110.0 * 2f64.powf(f64::from(i) / 200.0)),
                confidence: 0.9,
                loudness_dbfs: -20.0,
                target_hz: None,
            })
            .collect();
        let face: Vec<FaceRow> = (0..60)
            .map(|i| {
                let t_ms = 5000.0 + f64::from(i) * 33.0;
                let mut v = [0.0; 11];
                v[0] = if i % 2 == 0 { 0.30 } else { 0.32 };
                v[5] = (t_ms - 5000.0) / 2000.0 * 0.5;
                v[9] = 0.0;
                FaceRow { t_ms, stage: "sing", values: Some(v) }
            })
            .collect();
        let s = face_summary(&face, &frames);
        assert!(s.brow_raise_r.unwrap() > 0.95, "{s:?}");
        assert!(s.mouth_open_r.unwrap().abs() < 0.3, "{s:?}");
        assert_eq!(s.head_pitch_r, None, "no movement, no correlation");
        assert_eq!(s.found_pct, Some(100.0));
    }

    /// A take of `task` where the singer's pitch is `midi_at(t)` (seconds into their turn).
    fn drive_task(
        drill_id: &str,
        task: vc_drills::Task,
        midi_at: impl Fn(f64) -> Option<f32>,
    ) -> FinishedTake {
        drive_with_levels(drill_id, task, midi_at, |_| -20.0)
    }

    /// Like `drive_task`, with the loudness of the turn given too (before the turn: a quiet room).
    fn drive_with_levels(
        drill_id: &str,
        task: vc_drills::Task,
        midi_at: impl Fn(f64) -> Option<f32>,
        level_at: impl Fn(f64) -> f32,
    ) -> FinishedTake {
        let def = vc_drills::def::find(drill_id).unwrap();
        let (take, _) = Take::start(def.timing, 0.0, task, 50.0, 10.0);
        let mut take = take.with_hold(def.hold.clone());
        let (sing_from, _) = take.sing_window();
        let (mut frames, mut result, mut now) = (Vec::new(), None, 10.0);
        while result.is_none() {
            now += 0.01;
            let midi = if now >= sing_from { midi_at(now - sing_from) } else { None };
            let level = if now >= sing_from { level_at(now - sing_from) } else { -55.0 };
            let f = Frame {
                t: now,
                f0_hz: midi.map(|m| 440.0 * 2f32.powf((m - 69.0) / 12.0)),
                clarity: 0.9,
                level_dbfs: level,
            };
            frames.push(f);
            take.push(&[PitchPoint { t: now, midi }]);
            take.push_levels(&[vc_drills::LevelPoint { t: now, dbfs: level }]);
            for e in take.tick(now) {
                if let TakeEvent::Scored(r) = e {
                    result = Some(r);
                }
            }
        }
        let (sing_from_s, sing_to_s) = take.sing_window();
        FinishedTake {
            drill_id: drill_id.into(),
            params: def.defaults,
            result: result.unwrap(),
            cue: Some("cue".into()),
            cue_in_effect: None,
            plan_block: Some(2),
            probe: None,
            tolerance_change: None,
            take_start_s: 10.0,
            gap_s: take.gap_s(),
            sing_from_s,
            sing_to_s,
            scored_at_s: now,
            output_delay_s: 0.0,
            frames,
            variation: None,
            experiment: None,
        }
    }

    #[test]
    fn battery_takes_are_logged_with_what_they_measured() {
        use vc_drills::Task;
        let on = |a: f64, b: f64| move |t: f64| (a..b).contains(&t).then_some(48.0f32);
        let sustain = drive_task("sustain", Task::Sustain { target: 48.0 }, on(0.2, 3.5));
        let mut probed = drive_task("sustain", Task::Sustain { target: 48.0 }, on(0.2, 3.5));
        probed.probe = Some(vc_drills::plan::Probe {
            problem: "flat-endings".into(),
            arm: vc_drills::plan::ProbeArm::Plain,
        });
        let p = take_record(1, "a1b2c3", &probed, &[], None).summary.probe.unwrap();
        assert_eq!((p.problem.as_str(), p.arm.as_str()), ("flat-endings", "plain"));
        let mut tagged = probed.clone();
        tagged.experiment =
            Some(vc_log::ExperimentTag { id: "straw-warm-up".into(), condition: "straw".into() });
        let x = take_record(1, "a1b2c3", &tagged, &[], None).summary.experiment.unwrap();
        assert_eq!((x.id.as_str(), x.condition.as_str()), ("straw-warm-up", "straw"));
        let r = take_record(1, "a1b2c3", &sustain, &[], None);
        assert_eq!(r.summary.probe, None);
        assert_eq!(r.summary.experiment, None);
        assert_eq!(r.summary.summary.outcome, "hit");
        assert!((r.summary.summary.held_s.unwrap() - 3.3).abs() < 0.05);
        assert_eq!(r.detail.sustain.as_ref().unwrap().min_s, Some(3.0));

        let hiss = drive_with_levels(
            "s-z",
            Task::Hiss { sound: "z".into() },
            |_| None,
            |t| {
                if (0.3..6.3).contains(&t) { -28.0 } else { -55.0 }
            },
        );
        let r = take_record(2, "a1b2c3", &hiss, &[], None);
        let m = &r.summary.summary;
        assert_eq!(
            (m.sound.as_deref(), m.target_note.as_deref(), r.detail.target.as_ref()),
            (Some("z"), None, None)
        );
        assert!((m.held_s.unwrap() - 6.0).abs() < 0.05, "{m:?}");
        assert_eq!(r.detail.hiss.as_ref().unwrap().floor_dbfs, -55.0);

        let vowels: Vec<String> = ["i", "e", "a", "o", "u"].iter().map(|s| s.to_string()).collect();
        let ladder =
            drive_task("vowel-ladder", Task::Vowels { target: 48.0, vowels, each_s: 1.5 }, on(0.3, 8.0));
        let r = take_record(3, "a1b2c3", &ladder, &[], None);
        let v = r.detail.vowels.as_ref().unwrap();
        assert_eq!(v.windows.len(), 5);
        assert_eq!(v.windows[2].vowel, "a");

        let swell = |t: f64| (-40.0 + 20.0 * (1.0 - ((t - 4.5) / 4.0).abs()).max(0.0)) as f32;
        let messa = drive_with_levels("messa-di-voce", Task::Messa { target: 48.0 }, on(0.5, 8.5), swell);
        let r = take_record(4, "a1b2c3", &messa, &[], None);
        assert!(r.summary.summary.swell_db.unwrap() > 15.0, "{:?}", r.summary.summary);
        assert_eq!(r.summary.summary.outcome, "hit");
        assert!(r.detail.messa.is_some());
    }

    #[test]
    fn a_phrase_take_is_logged_with_its_line_frames_and_audio() {
        use vc_drills::Task;
        // Four notes over four seconds, then silence: the turn ends 1.5 s later, not at 20 s.
        let tune = |t: f64| (t < 4.0).then(|| [48.0, 50.0, 52.0, 47.0][(t as usize).min(3)]);
        let task = Task::Phrase { max_s: 20.0, text: Some("Happy birthday to you".into()) };
        let take = drive_task("phrase", task, tune);
        assert!(take.scored_at_s - take.sing_from_s < 6.0, "{} {}", take.scored_at_s, take.sing_from_s);
        let r = take_record(1, "a1b2c3", &take, &[], None);
        let m = &r.summary.summary;
        assert_eq!((m.outcome.as_str(), m.target_note.as_deref(), m.notes), ("hit", None, 4));
        assert_eq!((m.range_low_midi, m.range_high_midi), (Some(47.0), Some(52.0)));
        let p = r.detail.phrase.as_ref().unwrap();
        assert_eq!(p.text.as_deref(), Some("Happy birthday to you"));
        assert!((p.span_s - 4.0).abs() < 0.05, "{p:?}");
        assert!(r.detail.notes.iter().all(|n| n.cents_error.is_none()), "a free phrase has no target");
        assert!(r.frames.iter().all(|f| f.target_hz.is_none()));
        // Every frame of the take is logged, and the audio window covers it.
        assert!(r.frames.iter().filter(|f| f.f0_hz.is_some()).count() >= 395);
        let (a, b) = r.audio_window.unwrap();
        let sr = f64::from(SAMPLE_RATE);
        assert_eq!((a, b), ((take.take_start_s * sr) as u64, (take.scored_at_s * sr) as u64));
    }

    #[test]
    fn scale_and_siren_takes_are_logged_with_per_note_results() {
        let notes: Vec<f32> = [0, 2, 4, 5, 7, 5, 4, 2, 0].iter().map(|s| 48.0 + *s as f32).collect();
        let ns = notes.clone();
        // Every note 0.45 s; the fifth note (the top) a semitone flat.
        let scale = drive_task("five-note-scale", vc_drills::Task::Scale { notes }, move |t| {
            let i = (t / 0.45) as usize;
            ns.get(i).map(|&m| if i == 4 { m - 1.0 } else { m + 0.05 })
        });
        let siren = drive_task("siren", vc_drills::Task::Siren { low: 45.0, top: 55.0 }, |t| {
            (t < 3.0).then(|| 45.0 + 10.0 * (0.5 - 0.5 * (std::f64::consts::TAU * t / 3.0).cos()) as f32)
        });
        // A catalog cue was in effect during the scale take.
        let mut scale = scale;
        let mut picker = vc_drills::CuePicker::new(vc_drills::CueType::Imagery);
        let c = picker
            .pick(&vc_drills::Catalog::builtin(), "five-note-scale", vc_drills::Focus::Pattern)
            .unwrap();
        scale.cue_in_effect =
            Some(vc_log::Cue { kind: c.kind.as_str().into(), id: Some(c.id.clone()), text: c.text });
        let root = std::env::temp_dir().join(format!("vc-app-patterns-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let started: jiff::ZonedDateTime = "2026-12-03T19:05:12+01:00[+01:00]".parse().unwrap();
        let mut log = vc_log::SessionLog::new(root.clone(), "a1b2c3", &started, "0.1.0", SAMPLE_RATE);
        log.write_take(take_record(1, "a1b2c3", &scale, &[], None), None).unwrap();
        log.write_take(take_record(2, "a1b2c3", &siren, &[], None), None).unwrap();
        let dir = log.dir().unwrap().to_path_buf();
        let read = |name: &str| -> vc_log::TakeDetail {
            serde_json::from_str(&std::fs::read_to_string(dir.join("takes").join(name)).unwrap()).unwrap()
        };

        let d = read("001_five-note-scale.json");
        let effect = d.cue_in_effect.as_ref().unwrap();
        assert_eq!((effect.kind.as_str(), effect.id.as_deref()), ("imagery", Some("pitch-imagery-stairs")));
        assert_eq!(log.session().takes[0].cue_in_effect.as_ref(), Some(effect));
        assert_eq!(log.session().takes[0].plan_block, Some(2), "the plan block is logged per take");
        assert_eq!(d.cue.as_ref().unwrap().kind, "result", "the after-take sentence stays in `cue`");
        assert_eq!(d.pattern_notes.len(), 9);
        assert_eq!(d.pattern_notes[0].target.note, "C3");
        let top = &d.pattern_notes[4];
        assert_eq!((top.target.note.as_str(), top.hit), ("G3", false));
        assert!((top.cents_error.unwrap() + 100.0).abs() < 1.0, "{top:?}");
        assert!(d.pattern_notes.iter().enumerate().all(|(i, n)| n.hit == (i != 4)));
        let m = &log.session().takes[0].summary;
        assert_eq!((m.notes_expected, m.notes_hit, m.outcome.as_str()), (Some(9), Some(8), "hit")); // 7 of 9 is a pass
        // Held notes are measured against the scale note they were matched to.
        assert!(d.notes.iter().filter_map(|n| n.cents_error).filter(|c| c.abs() < 10.0).count() >= 8);

        let d = read("002_siren.json");
        let sr = d.siren.as_ref().unwrap();
        assert!(sr.reached, "{sr:?}");
        assert_eq!((sr.start.note.as_str(), sr.top.note.as_str()), ("A2", "G3"));
        assert!(sr.breaks.is_empty(), "{:?}", sr.breaks);
        let m = &log.session().takes[1].summary;
        assert_eq!(m.outcome, "hit");
        assert!(
            (m.range_high_midi.unwrap() - 55.0).abs() < 0.1 && (m.range_low_midi.unwrap() - 45.0).abs() < 0.2
        );
        assert_eq!(m.breaks, Some(0));
        assert!(d.pattern_notes.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_feedback_level_is_logged_and_unshown_results_are_not_cues() {
        let mut t = drive(10.0, |t| (1.75..3.0).contains(&t));
        t.params.feedback = Feedback::Summary;
        t.cue = None;
        let r = take_record(1, "a1b2c3", &t, &[], None);
        assert_eq!(r.summary.feedback_level, "summary");
        assert_eq!(r.summary.cue, None);
        assert_eq!(r.detail.params["summary_every"], 5);
        t.params.feedback = Feedback::None;
        assert_eq!(take_record(1, "a1b2c3", &t, &[], None).summary.feedback_level, "none");
    }

    #[test]
    fn face_columns_match_the_metric_names() {
        let names = FaceMetrics::default().named().map(|(n, _)| n);
        assert_eq!(names, vc_log::FACE_COLUMNS);
    }
}
