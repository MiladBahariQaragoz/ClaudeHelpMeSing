//! Voice analysis of a take's audio (phase 2): fills [`VoiceRecord`] and the headline values in
//! the take summary. Used by the log thread for new takes and by `vcoach analyze` for older ones.

use crate::index::Index;
use crate::schema::{
    FrameRow, LoudnessRecord, NoteRecord, NoteVoice, OnsetRecord, Spread, TakeDetail, TakeMetrics,
    VOICE_ANALYSIS_VERSION, VibratoRecord, VoiceRecord, VowelVoice, VowelWindowRecord, round,
};
use std::io;
use std::path::Path;
use vc_dsp::notes::PitchPoint;
use vc_dsp::voice::{
    FormantAnalyzer, LoudnessShape, Onset, VibratoReading, envelope_db, formants::MAX_F0_HZ, loudness_shape,
    onset, sound_start, tone_track, vibrato, vocal_tract_length_cm,
};

/// Frame step of the logged pitch track, seconds.
const HOP_S: f64 = 0.01;

/// What the analysis needs to know about a take.
#[derive(Clone, Copy, Debug)]
pub struct TakeAudio<'a> {
    /// Mic audio from `start_s` on (session clock).
    pub samples: &'a [f32],
    pub sample_rate: u32,
    pub start_s: f64,
}

fn spread(mut v: Vec<f64>, digits: i32) -> Option<Spread> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let q = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
    Some(Spread { median: round(q(0.5), digits), p10: round(q(0.1), digits), p90: round(q(0.9), digits) })
}

fn median(v: Vec<f64>, digits: i32) -> Option<f64> {
    spread(v, digits).map(|s| s.median)
}

/// Analyzes the scored ("sing") frames of a take, its held `notes`, and for a vowel ladder its
/// vowel windows. `None` when nothing in the scored window was voiced or the audio does not cover
/// it.
pub fn analyze(
    audio: TakeAudio,
    frames: &[FrameRow],
    notes: &[NoteRecord],
    vowels: &[VowelWindowRecord],
) -> Option<VoiceRecord> {
    let sr = audio.sample_rate;
    let rel = |t_s: f64| t_s - audio.start_s;
    let points: Vec<PitchPoint> = frames
        .iter()
        .filter(|f| f.stage == "sing")
        .map(|f| PitchPoint {
            t: rel(f.t_ms / 1000.0),
            midi: f.f0_hz.filter(|hz| *hz > 0.0).map(|hz| (69.0 + 12.0 * (hz / 440.0).log2()) as f32),
        })
        .filter(|p| p.t >= 0.0 && p.t * f64::from(sr) < audio.samples.len() as f64)
        .collect();
    let voiced: Vec<PitchPoint> = points.iter().copied().filter(|p| p.midi.is_some()).collect();
    if voiced.is_empty() {
        return None;
    }
    let x = audio.samples;
    let tone = tone_track(x, sr, &voiced);
    let in_note = |t: f64| notes.iter().any(|n| t >= rel(n.start_s) && t <= rel(n.end_s));
    let fa = FormantAnalyzer::new(x, sr);
    let low_enough =
        |p: &PitchPoint| p.midi.is_some_and(|m| 440.0 * 2f32.powf((m - 69.0) / 12.0) <= MAX_F0_HZ);
    let held: Vec<PitchPoint> = voiced.iter().copied().filter(|p| in_note(p.t)).collect();
    let formants: Vec<_> = held.iter().filter(|p| low_enough(p)).map(|p| fa.at(p.t)).collect();
    let env = envelope_db(x, sr);
    let floor = {
        let mut e = env.clone();
        e.sort_by(f32::total_cmp);
        e.get(e.len() / 20).copied().unwrap_or(-90.0)
    };

    let note_voice: Vec<NoteVoice> = notes
        .iter()
        .map(|n| {
            let (a, b) = (rel(n.start_s), rel(n.end_s));
            let within = |t: f64| t >= a && t <= b;
            let nt: Vec<_> = tone.iter().filter(|f| within(f.t)).collect();
            let nf: Vec<_> = formants.iter().filter(|f| within(f.t)).collect();
            let np: Vec<PitchPoint> = points.iter().copied().filter(|p| within(p.t)).collect();
            let reading = vibrato(&np, HOP_S);
            let on: Option<Onset> = {
                let voiced_from = rel(n.voiced_start_s);
                onset(&env, sound_start(&env, voiced_from, floor), voiced_from)
            };
            let loud: Option<LoudnessShape> = loudness_shape(&env, a, b);
            NoteVoice {
                start_s: n.start_s,
                end_s: n.end_s,
                cpps_db: median(nt.iter().filter_map(|f| f.cpps_db.map(f64::from)).collect(), 1),
                spr_db: median(nt.iter().filter_map(|f| f.spr_db.map(f64::from)).collect(), 1),
                h1_h2_db: median(nt.iter().filter_map(|f| f.h1_h2_db.map(f64::from)).collect(), 1),
                f1_hz: median(nf.iter().filter_map(|f| f.f1.map(f64::from)).collect(), 0),
                f2_hz: median(nf.iter().filter_map(|f| f.f2.map(f64::from)).collect(), 0),
                vtl_cm: median(
                    nf.iter().filter_map(|f| f.all()).map(|f| f64::from(vocal_tract_length_cm(f))).collect(),
                    1,
                ),
                tone: reading.map(|r| match r {
                    VibratoReading::Vibrato(_) => "vibrato".to_string(),
                    VibratoReading::Straight => "straight".to_string(),
                }),
                vibrato: match reading {
                    Some(VibratoReading::Vibrato(v)) => Some(VibratoRecord {
                        rate_hz: round(f64::from(v.rate_hz), 2),
                        extent_cents: round(f64::from(v.extent_cents), 1),
                        regularity: round(f64::from(v.regularity), 2),
                    }),
                    _ => None,
                },
                onset: on.map(|o| OnsetRecord {
                    kind: o.kind.as_str().into(),
                    rise_ms: round(f64::from(o.rise_ms), 1),
                    unvoiced_lead_ms: round(f64::from(o.unvoiced_lead_ms), 1),
                }),
                loudness: loud.map(|l| LoudnessRecord {
                    median_dbfs: round(f64::from(l.median_db), 1),
                    wobble_db: round(f64::from(l.steadiness_db), 2),
                    slope_db_per_s: round(f64::from(l.slope_db_per_s), 2),
                }),
            }
        })
        .collect();

    let held_tone: Vec<_> = tone.iter().filter(|f| in_note(f.t)).collect();
    let vowel_voice: Vec<VowelVoice> = vowels
        .iter()
        .map(|w| {
            let f: Vec<_> = voiced
                .iter()
                .filter(|p| p.t >= rel(w.start_s) && p.t < rel(w.end_s) && low_enough(p))
                .map(|p| fa.at(p.t))
                .collect();
            let fk =
                |k: usize| median(f.iter().filter_map(|x| [x.f1, x.f2, x.f3][k].map(f64::from)).collect(), 0);
            VowelVoice { vowel: w.vowel.clone(), f1_hz: fk(0), f2_hz: fk(1), f3_hz: fk(2) }
        })
        .collect();
    Some(VoiceRecord {
        analysis_version: VOICE_ANALYSIS_VERSION,
        voiced_frames: voiced.len() as u32,
        cpps_db: spread(tone.iter().filter_map(|f| f.cpps_db.map(f64::from)).collect(), 1),
        spr_db: spread(held_tone.iter().filter_map(|f| f.spr_db.map(f64::from)).collect(), 1),
        h1_h2_db: spread(held_tone.iter().filter_map(|f| f.h1_h2_db.map(f64::from)).collect(), 1),
        f1_hz: spread(formants.iter().filter_map(|f| f.f1.map(f64::from)).collect(), 0),
        f2_hz: spread(formants.iter().filter_map(|f| f.f2.map(f64::from)).collect(), 0),
        f3_hz: spread(formants.iter().filter_map(|f| f.f3.map(f64::from)).collect(), 0),
        vtl_cm: spread(
            formants.iter().filter_map(|f| f.all()).map(|f| f64::from(vocal_tract_length_cm(f))).collect(),
            1,
        ),
        notes: note_voice,
        vowel_space_hz2: vowel_space(&vowel_voice),
        vowels: vowel_voice,
    })
}

/// Area of the vowel polygon in the F2–F1 plane, Hz², with the vowels in ladder order (i e a o u
/// trace the edge of the vowel space). `None` with fewer than three measured vowels.
pub fn vowel_space(v: &[VowelVoice]) -> Option<f64> {
    let pts: Vec<(f64, f64)> = v.iter().filter_map(|x| Some((x.f2_hz?, x.f1_hz?))).collect();
    if pts.len() < 3 {
        return None;
    }
    let twice: f64 = (0..pts.len())
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum();
    Some(round(twice.abs() / 2.0, 0))
}

/// Copies the headline values of `voice` into the take summary.
pub fn fill_summary(m: &mut TakeMetrics, voice: &VoiceRecord) {
    let med = |s: Option<Spread>| s.map(|s| s.median);
    m.cpps_db = med(voice.cpps_db);
    m.spr_db = med(voice.spr_db);
    m.h1_h2_db = med(voice.h1_h2_db);
    m.f1_hz = med(voice.f1_hz);
    m.f2_hz = med(voice.f2_hz);
    m.vtl_cm = med(voice.vtl_cm);
    let longest = voice.notes.iter().max_by(|a, b| (a.end_s - a.start_s).total_cmp(&(b.end_s - b.start_s)));
    m.vibrato_rate_hz = longest.and_then(|n| n.vibrato).map(|v| v.rate_hz);
    m.vibrato_extent_cents = longest.and_then(|n| n.vibrato).map(|v| v.extent_cents);
    m.loudness_slope_db_per_s = longest.and_then(|n| n.loudness).map(|l| l.slope_db_per_s);
    m.onset_rise_ms = voice.notes.first().and_then(|n| n.onset.as_ref()).map(|o| o.rise_ms);
    m.vowel_space_hz2 = voice.vowel_space_hz2;
}

/// Reads a frame CSV written by [`crate::frames_csv`].
pub fn read_frames_csv(text: &str) -> Vec<FrameRow> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let c: Vec<&str> = line.split(',').collect();
            if c.len() < 7 {
                return None;
            }
            let opt = |s: &str| s.parse::<f64>().ok();
            Some(FrameRow {
                t_ms: opt(c[0])?,
                stage: match c[1] {
                    "listen" => "listen",
                    "gap" => "gap",
                    "sing" => "sing",
                    _ => "done",
                },
                f0_hz: opt(c[2]),
                confidence: opt(c[4]).unwrap_or(0.0),
                loudness_dbfs: opt(c[5]).unwrap_or(-120.0),
                target_hz: opt(c[6]),
            })
        })
        .collect()
}

/// Mono samples of a FLAC file and its sample rate.
pub fn read_flac(path: &Path) -> io::Result<(Vec<f32>, u32)> {
    let mut reader = claxon::FlacReader::open(path).map_err(io::Error::other)?;
    let info = reader.streaminfo();
    let full = (1i64 << (info.bits_per_sample - 1)) as f32 - 1.0;
    let ch = info.channels as usize;
    let raw = reader.samples().map(|s| s.map(|v| v as f32 / full)).collect::<Result<Vec<f32>, _>>();
    let raw = raw.map_err(io::Error::other)?;
    Ok((raw.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect(), info.sample_rate))
}

/// A phrase take whose expression is missing or from an older analysis gets it from its frames:
/// the updated detail and the new record, or `None` when there is nothing to do.
fn backfill_expression(
    dir: &Path,
    file: &str,
    csv: &str,
    force: bool,
) -> io::Result<Option<(TakeDetail, crate::schema::ExpressionRecord)>> {
    let mut detail: TakeDetail =
        serde_json::from_slice(&std::fs::read(dir.join(file))?).map_err(io::Error::other)?;
    let current = detail
        .expression
        .as_ref()
        .is_some_and(|e| e.analysis_version == crate::expression::EXPRESSION_ANALYSIS_VERSION);
    if (detail.phrase.is_none() && detail.imitation.is_none()) || (current && !force) {
        return Ok(None);
    }
    let frames = read_frames_csv(&std::fs::read_to_string(dir.join(csv))?);
    let Some(e) = crate::expression::from_frames(&frames) else { return Ok(None) };
    detail.expression = Some(e.clone());
    Ok(Some((detail, e)))
}

/// What analyzing the takes of one session did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Backfill {
    pub analyzed: u32,
    /// Takes that already had a voice block from the current analysis version.
    pub up_to_date: u32,
    /// Takes saved without audio (nothing to analyze).
    pub without_audio: u32,
    /// Takes that could not be analyzed: (take file, reason).
    pub failed: Vec<(String, String)>,
}

/// Fills the voice block of every take of session folder `folder` that was saved with audio and
/// lacks one from the current analysis version (or every such take, with `force`). Rewrites the
/// take files and `session.json` atomically and updates the index.
pub fn analyze_session(root: &Path, folder: &str, force: bool) -> io::Result<Backfill> {
    let dir = root.join("sessions").join(folder);
    let mut session = crate::index::read_session(&dir.join("session.json")).map_err(io::Error::other)?;
    let mut report = Backfill::default();
    let mut changed = false;
    for t in &mut session.takes {
        // Phrase and imitate takes: the expression needs only the frames.
        if let Some(csv) = &t.frames_csv {
            match backfill_expression(&dir, &t.file, csv, force) {
                Ok(Some((detail, e))) => {
                    crate::expression::fill_summary(&mut t.summary, &e);
                    crate::writer::write_atomic(&dir.join(&t.file), &crate::writer::to_json(&detail)?)?;
                    changed = true;
                }
                Ok(None) => {}
                Err(e) => report.failed.push((t.file.clone(), e.to_string())),
            }
        }
        let (Some(flac), Some(csv)) = (&t.audio_flac, &t.frames_csv) else {
            report.without_audio += 1;
            continue;
        };
        let read = || -> io::Result<Option<TakeDetail>> {
            let mut detail: TakeDetail =
                serde_json::from_slice(&std::fs::read(dir.join(&t.file))?).map_err(io::Error::other)?;
            if !force && detail.voice.as_ref().is_some_and(|v| v.analysis_version == VOICE_ANALYSIS_VERSION) {
                return Ok(None);
            }
            let (samples, sample_rate) = read_flac(&dir.join(flac))?;
            let frames = read_frames_csv(&std::fs::read_to_string(dir.join(csv))?);
            let at = TakeAudio { samples: &samples, sample_rate, start_s: detail.timing.take_start_s };
            let windows = detail.vowels.as_ref().map(|v| v.windows.clone()).unwrap_or_default();
            detail.voice = analyze(at, &frames, &detail.notes, &windows);
            Ok(Some(detail))
        };
        match read() {
            Ok(None) => report.up_to_date += 1,
            Ok(Some(detail)) => {
                let mut m = t.summary.clone();
                if let Some(v) = &detail.voice {
                    fill_summary(&mut m, v);
                }
                crate::writer::write_atomic(&dir.join(&t.file), &crate::writer::to_json(&detail)?)?;
                t.summary = m;
                report.analyzed += 1;
                changed = true;
            }
            Err(e) => report.failed.push((t.file.clone(), e.to_string())),
        }
    }
    if changed {
        crate::writer::write_atomic(&dir.join("session.json"), &crate::writer::to_json(&session)?)?;
        Index::open(root)?.put_session(folder, &session)?;
    }
    Ok(report)
}
