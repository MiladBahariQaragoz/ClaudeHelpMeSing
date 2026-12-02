//! Problem rules (P2-15): the problems of the catalog (research 2.2) that the logs can show, each
//! with a confidence, its evidence in words, a probe that would test it, and drills that work on it.
//!
//! Each rule reads the takes of a period (session summaries, plus the take files for note drift and
//! vowel formants), the voice map, the personal noise bands and the singer's style. A rule fires
//! when its measure passes a threshold; the confidence grows with how far past it is, how many takes
//! show it and over how many sessions, and with a latest session that is worse than usual. Problems
//! are hypotheses for the coach to test with probes, not diagnoses.

use crate::bands::BandCheck;
use crate::digest::Loaded;
use crate::map::VoiceMap;
use crate::schema::{TakeDetail, TakeMetrics, TakeSummary};
use crate::styles::Style;
use serde::Serialize;
use std::path::Path;

/// Every problem id the rules can report (plan blocks' `probe.problem` takes these).
pub const IDS: [&str; 18] = [
    "inaccurate-pitch",
    "scooping",
    "flat-endings",
    "sharp-endings",
    "weak-breath",
    "mouth-closed",
    "face-tension",
    "breathy-tone",
    "pressed-tone",
    "register-break",
    "little-ring",
    "vibrato",
    "pitch-hearing",
    "pitch-mapping",
    "melody-memory",
    "interval-size",
    "flat-dynamics",
    "late-vibrato",
];

/// Default look-back of `vcoach problems`.
pub const DEFAULT_SINCE: &str = "14d";

/// Probe ids (P2-16): drill blocks that test a problem.
pub const PROBE_LIVE_LINE: &str = "live-line";
pub const PROBE_SPLIT_PHRASE: &str = "split-phrase";
pub const PROBE_RELAXED_FACE: &str = "relaxed-face";
pub const PROBE_STRAW_SIREN: &str = "straw-siren";
pub const PROBE_IMAGINE_FIRST: &str = "imagine-first";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Problem {
    pub id: String,
    pub name: String,
    /// "low", "medium" or "high".
    pub confidence: String,
    /// 0–1 within its confidence level: how far past the threshold.
    pub strength: f64,
    /// Takes that show it (or pieces of evidence, for problems built from several measures).
    pub takes: u32,
    pub evidence: Vec<String>,
    /// The probe that would test it (a plan block's `probe`), if there is one.
    pub probe: Option<String>,
    /// Drill ids that work on it.
    pub drills: Vec<String>,
    /// What probe blocks of the period showed, if any were sung for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probe_result: Option<ProbeResult>,
}

/// A probe's two arms compared on the problem's measure (lower is better).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProbeResult {
    /// What is compared, in words ("median |cents error|").
    pub measure: String,
    pub plain: f64,
    pub helped: f64,
    pub plain_takes: u32,
    pub helped_takes: u32,
    /// "helped" (the change made it clearly better: the problem is real and responds to the fix;
    /// confidence up one level), "no-change" or "worse" (confidence down one level).
    pub verdict: String,
}

/// How a probe measures each problem, per take (lower is better), and the smallest difference
/// between the arms that counts.
fn probe_measure(problem: &str, m: &TakeMetrics, drift: Option<f64>) -> Option<(f64, &'static str, f64)> {
    let neg = |x: Option<f64>| x.map(|v| -v);
    Some(match problem {
        // Interval and melody takes are judged by their steps, not by where the singer started.
        "inaccurate-pitch" | "pitch-mapping" if m.interval_error_cents.is_some() => {
            (m.interval_error_cents?.abs(), "|step error|, cents", 8.0)
        }
        "inaccurate-pitch" | "pitch-mapping" => match m.cents_error {
            Some(c) => (c.abs(), "median |cents error|", 8.0),
            None => {
                let (hit, of) = (m.notes_hit?, m.notes_expected?);
                (100.0 * (1.0 - f64::from(hit) / f64::from(of.max(1))), "% of scale notes missed", 10.0)
            }
        },
        "melody-memory" => {
            let (kept, of) = (m.notes_kept?, m.notes_expected?);
            (100.0 * (1.0 - f64::from(kept) / f64::from(of.max(1))), "% of the tune's notes lost", 10.0)
        }
        "interval-size" => (m.interval_error_cents?.abs(), "|step error|, cents", 8.0),
        "scooping" => ((-m.onset_cents?).max(0.0), "cents below the note at onset", 25.0),
        "flat-endings" | "sharp-endings" => (drift?.abs(), "|drift| over held notes, cents", 6.0),
        "weak-breath" => match m.held_s {
            Some(h) => (-h, "−seconds held", 1.0),
            None => (neg(m.loudness_slope_db_per_s)?, "fade, dB per second", 1.0),
        },
        "mouth-closed" => (neg(m.mouth_open_vs_pitch_r)?, "−(mouth vs. pitch r)", 0.15),
        "face-tension" => {
            let r = m.brow_raise_vs_pitch_r.into_iter().chain(m.head_pitch_vs_pitch_r).reduce(f64::max)?;
            (r, "brow or chin vs. pitch r", 0.15)
        }
        "breathy-tone" => (neg(m.cpps_db)?, "−CPPS, dB", 1.0),
        "pressed-tone" => (neg(m.onset_rise_ms)?, "−onset rise, ms", 10.0),
        "register-break" => (f64::from(m.breaks?), "breaks per siren", 0.5),
        "little-ring" => (m.spr_db?, "SPR, dB", 2.0),
        _ => return None,
    })
}

/// Everything the rules read.
#[derive(Debug)]
pub struct Input<'a> {
    pub root: &'a Path,
    /// Sessions of the period, oldest first.
    pub sessions: &'a [&'a Loaded],
    pub map: Option<&'a VoiceMap>,
    pub bands: &'a [BandCheck],
    pub style: &'a Style,
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 })
}

fn share(v: &[bool]) -> f64 {
    if v.is_empty() { 0.0 } else { v.iter().filter(|&&b| b).count() as f64 / v.len() as f64 }
}

/// Confidence from the evidence: how many takes, over how many sessions, how far past the
/// threshold (0–1).
fn confidence(takes: usize, sessions: usize, strength: f64) -> &'static str {
    if takes < 5 || sessions < 2 {
        "low"
    } else if takes >= 15 && sessions >= 3 && strength >= 0.4 {
        "high"
    } else {
        "medium"
    }
}

fn level(c: &str) -> u8 {
    match c {
        "high" => 2,
        "medium" => 1,
        _ => 0,
    }
}

/// What the rules see of the period.
struct Period<'a> {
    takes: Vec<(&'a TakeSummary, usize)>,
    sessions: usize,
    /// Drift of held notes of at least 1 s (cents; negative = sagging), with their session.
    drifts: Vec<(f64, usize)>,
    /// F1 of /a/ in vowel ladders, Hz.
    a_f1: Vec<f64>,
    /// Probe takes: problem, arm, the take's value on the problem's measure, its description and
    /// margin.
    probes: Vec<(String, String, f64, &'static str, f64)>,
    /// Ear check thresholds, cents, with their session.
    checks: Vec<(f64, usize)>,
    /// Quiz questions: family, answers offered, answered right, session, take number.
    quiz: Vec<(String, usize, bool, usize, usize)>,
    /// Long notes (0.8 s+) of phrase and imitate takes: when their vibrato set in (`None`:
    /// never), with their session.
    long_notes: Vec<(Option<f64>, usize)>,
}

impl<'a> Period<'a> {
    fn read(input: &Input<'a>) -> Self {
        let mut takes = Vec::new();
        let mut drifts = Vec::new();
        let mut a_f1 = Vec::new();
        let mut probes = Vec::new();
        let mut checks = Vec::new();
        let mut quiz = Vec::new();
        let mut long_notes = Vec::new();
        for (si, l) in input.sessions.iter().enumerate() {
            let dir = input.root.join("sessions").join(&l.folder);
            for t in &l.session.takes {
                takes.push((t, si));
                if let Some(c) = t.summary.discrimination_cents {
                    checks.push((c, si));
                }
                if t.summary.outcome == "silent" {
                    continue;
                }
                let Ok(bytes) = std::fs::read(dir.join(&t.file)) else { continue };
                let Ok(d) = serde_json::from_slice::<TakeDetail>(&bytes) else { continue };
                let long: Vec<f64> = if d.siren.is_none() {
                    d.notes.iter().filter(|n| n.end_s - n.start_s >= 1.0).map(|n| n.drift_cents).collect()
                } else {
                    Vec::new()
                };
                drifts.extend(long.iter().map(|&x| (x, si)));
                if let Some(pr) = &t.probe {
                    let drift = median(long.clone());
                    if let Some((v, what, margin)) = probe_measure(&pr.problem, &t.summary, drift) {
                        probes.push((pr.problem.clone(), pr.arm.clone(), v, what, margin));
                    }
                }
                if let Some(q) = &d.quiz {
                    let n = takes.len();
                    quiz.extend(q.trials.iter().map(|x| (q.family.clone(), x.set.len(), x.correct, si, n)));
                }
                if let Some(v) = &d.voice {
                    a_f1.extend(v.vowels.iter().filter(|w| w.vowel == "a").filter_map(|w| w.f1_hz));
                }
                if let Some(e) = &d.expression {
                    long_notes.extend(
                        e.notes.iter().filter(|n| n.long).map(|n| (n.vibrato.map(|v| v.onset_s), si)),
                    );
                }
            }
        }
        Self { takes, sessions: input.sessions.len(), drifts, a_f1, probes, checks, quiz, long_notes }
    }

    /// The two arms of the probes sung for `problem`, compared (at least two takes each).
    fn probe_result(&self, problem: &str) -> Option<ProbeResult> {
        let arm = |a: &str| -> Vec<f64> {
            self.probes.iter().filter(|x| x.0 == problem && x.1 == a).map(|x| x.2).collect()
        };
        let (plain, helped) = (arm("plain"), arm("helped"));
        if plain.len() < 2 || helped.len() < 2 {
            return None;
        }
        let (what, margin) = self.probes.iter().find(|x| x.0 == problem).map(|x| (x.3, x.4))?;
        let (mp, mh) = (median(plain.clone())?, median(helped.clone())?);
        let r = |x: f64| (x * 10.0).round() / 10.0;
        Some(ProbeResult {
            measure: what.into(),
            plain: r(mp),
            helped: r(mh),
            plain_takes: plain.len() as u32,
            helped_takes: helped.len() as u32,
            verdict: if mp - mh >= margin {
                "helped"
            } else if mh - mp >= margin {
                "worse"
            } else {
                "no-change"
            }
            .into(),
        })
    }

    /// Sung takes of these drills, with the session each came from.
    fn of(&self, drills: &[&str]) -> Vec<(&'a TakeMetrics, usize)> {
        self.takes
            .iter()
            .filter(|(t, _)| drills.contains(&t.drill_id.as_str()) && t.summary.outcome != "silent")
            .map(|(t, s)| (&t.summary, *s))
            .collect()
    }

    fn values(&self, drills: &[&str], f: impl Fn(&TakeMetrics) -> Option<f64>) -> (Vec<f64>, usize) {
        let takes = self.of(drills);
        let mut sessions: Vec<usize> = Vec::new();
        let mut v = Vec::new();
        for (m, s) in takes {
            if let Some(x) = f(m) {
                v.push(x);
                if !sessions.contains(&s) {
                    sessions.push(s);
                }
            }
        }
        (v, sessions.len())
    }
}

const SUNG_HELD: &[&str] = &["pitch-match", "five-note-scale", "sustain", "max-sustain", "messa-di-voce"];
const MOVING: &[&str] = &["siren", "five-note-scale"];

struct Draft {
    id: &'static str,
    name: &'static str,
    takes: usize,
    sessions: usize,
    strength: f64,
    evidence: Vec<String>,
    probe: Option<&'static str>,
    drills: &'static [&'static str],
    /// Band measures that, when worse than usual in the latest session, strengthen it.
    measures: &'static [&'static str],
}

fn inaccurate_pitch(p: &Period, style: &Style) -> Option<Draft> {
    let tol = style.pitch_tolerance_cents;
    let (errors, sessions) = p.values(&["pitch-match"], |m| m.cents_error.map(f64::abs));
    let scale_takes = p.of(&["five-note-scale"]);
    let scale: Vec<(u32, u32)> =
        scale_takes.iter().filter_map(|(m, _)| Some((m.notes_hit?, m.notes_expected?))).collect();
    let mut scale_sessions: Vec<usize> = scale_takes.iter().map(|t| t.1).collect();
    scale_sessions.dedup();
    let scale_share = (scale.len() >= 3).then(|| {
        f64::from(scale.iter().map(|s| s.0).sum::<u32>())
            / f64::from(scale.iter().map(|s| s.1).sum::<u32>().max(1))
    });
    let med = median(errors.clone());
    let pm_bad = med.is_some_and(|m| m > tol) && errors.len() >= 3;
    let scale_bad = scale_share.is_some_and(|s| s < 0.7);
    if !pm_bad && !scale_bad {
        return None;
    }
    let mut evidence = Vec::new();
    let mut strength: f64 = 0.0;
    if let Some(m) = med.filter(|_| pm_bad) {
        let within = share(&errors.iter().map(|e| *e <= tol).collect::<Vec<_>>());
        evidence.push(format!(
            "pitch matching: median error {m:.0} cents over {} takes ({}, {:.0}% within ±{tol:.0})",
            errors.len(),
            style.name,
            within * 100.0
        ));
        strength = strength.max(((m - tol) / tol).min(1.0));
    }
    if let Some(s) = scale_share.filter(|_| scale_bad) {
        evidence.push(format!(
            "five-note scale: {:.0}% of the notes within tolerance over {} takes",
            s * 100.0,
            scale.len()
        ));
        strength = strength.max(((0.7 - s) / 0.4).min(1.0));
    }
    Some(Draft {
        id: "inaccurate-pitch",
        name: "Inaccurate pitch",
        takes: errors.len().max(scale.len()),
        sessions: if pm_bad { sessions } else { scale_sessions.len() },
        strength,
        evidence,
        probe: Some(PROBE_LIVE_LINE),
        drills: &["pitch-match", "siren", "five-note-scale"],
        measures: &["abs_cents_median", "hit_pct"],
    })
}

fn scooping(p: &Period, style: &Style) -> Option<Draft> {
    let limit = style.scoop_tolerance_cents;
    let (onsets, sessions) = p.values(&["pitch-match", "five-note-scale", "sustain"], |m| m.onset_cents);
    if onsets.len() < 4 {
        return None;
    }
    let s = share(&onsets.iter().map(|o| *o < -limit).collect::<Vec<_>>());
    (s >= 0.3).then(|| Draft {
        id: "scooping",
        name: "Scooping into notes",
        takes: onsets.len(),
        sessions,
        strength: ((s - 0.3) / 0.4).min(1.0),
        evidence: vec![format!(
            "{:.0}% of {} onsets start more than {limit:.0} cents below the note (the limit for {}); median onset {:.0} cents",
            s * 100.0,
            onsets.len(),
            style.name,
            median(onsets.clone()).unwrap_or(0.0)
        )],
        probe: Some(PROBE_LIVE_LINE),
        drills: &["pitch-match", "sustain"],
        measures: &[],
    })
}

fn endings(p: &Period) -> Option<Draft> {
    if p.drifts.len() < 5 {
        return None;
    }
    let med = median(p.drifts.iter().map(|d| d.0).collect())?;
    if med.abs() < 12.0 {
        return None;
    }
    let mut sessions: Vec<usize> = p.drifts.iter().map(|d| d.1).collect();
    sessions.dedup();
    let (id, name, way) = if med < 0.0 {
        ("flat-endings", "Notes sag flat", "flat")
    } else {
        ("sharp-endings", "Notes drift sharp", "sharp")
    };
    Some(Draft {
        id,
        name,
        takes: p.drifts.len(),
        sessions: sessions.len(),
        strength: ((med.abs() - 12.0) / 20.0).min(1.0),
        evidence: vec![format!(
            "held notes of a second or more drift {med:+.0} cents from start to end (median of {}): they go {way}",
            p.drifts.len()
        )],
        probe: Some(PROBE_SPLIT_PHRASE),
        drills: &["sustain", "five-note-scale", "s-z"],
        measures: &["steadiness_median"],
    })
}

fn weak_breath(p: &Period) -> Option<Draft> {
    let mut evidence = Vec::new();
    let mut strength: f64 = 0.0;
    let mut sessions = 0;
    let (held, s1) = p.values(&["max-sustain"], |m| m.held_s);
    if let Some(longest) = held.iter().copied().reduce(f64::max).filter(|l| *l < 10.0) {
        evidence.push(format!("longest comfortable note {longest:.1} s (under 10 s is a warning sign)"));
        strength = strength.max((10.0 - longest) / 5.0);
        sessions = sessions.max(s1);
    }
    let longest = |sound: &str| {
        p.of(&["s-z"])
            .iter()
            .filter(|(m, _)| m.sound.as_deref() == Some(sound))
            .filter_map(|(m, _)| m.held_s)
            .reduce(f64::max)
    };
    if let (Some(s), Some(z)) = (longest("s"), longest("z"))
        && z > 0.5
        && s / z > 1.4
    {
        evidence.push(format!("s/z ratio {:.1} (longest /s/ {s:.1} s, /z/ {z:.1} s; above 1.4 can mean air escaping while the voice runs)", s / z));
        strength = strength.max((s / z - 1.4) / 0.6);
        sessions = sessions.max(1);
    }
    let (slopes, s3) = p.values(&["sustain", "max-sustain"], |m| m.loudness_slope_db_per_s);
    if let Some(m) = median(slopes.clone()).filter(|m| *m < -2.0 && slopes.len() >= 3) {
        evidence.push(format!("sustains fade {:.1} dB per second (median of {})", -m, slopes.len()));
        strength = strength.max((-m - 2.0) / 3.0);
        sessions = sessions.max(s3);
    }
    let (swells, s4) = p.values(&["messa-di-voce"], |m| m.swell_db);
    if let Some(m) = median(swells.clone()).filter(|m| *m < 6.0 && swells.len() >= 2) {
        evidence.push(format!("swells reach only {m:.1} dB up and back (median of {})", swells.len()));
        strength = strength.max((6.0 - m) / 6.0);
        sessions = sessions.max(s4);
    }
    if evidence.is_empty() {
        return None;
    }
    // Several measures agreeing count like more takes.
    let pieces = evidence.len();
    Some(Draft {
        id: "weak-breath",
        name: "Weak breath control",
        takes: pieces * 5,
        sessions: sessions.max(if pieces > 1 { 2 } else { 1 }),
        strength: strength.min(1.0),
        evidence,
        probe: Some(PROBE_SPLIT_PHRASE),
        drills: &["s-z", "max-sustain", "messa-di-voce"],
        measures: &["held_max_s", "s_z_ratio", "swell_db"],
    })
}

fn mouth_closed(p: &Period) -> Option<Draft> {
    let mut evidence = Vec::new();
    let mut strength: f64 = 0.0;
    let mut takes = 0;
    let mut sessions = 0;
    let (r, s1) = p.values(MOVING, |m| m.mouth_open_vs_pitch_r);
    if let Some(m) = median(r.clone()).filter(|m| *m < 0.1 && r.len() >= 4) {
        evidence.push(format!(
            "camera: the mouth hardly opens as the pitch rises (mouth vs. pitch r = {m:.2} over {} sirens and scales)",
            r.len()
        ));
        strength = strength.max((0.1 - m) / 0.3);
        takes += r.len();
        sessions = sessions.max(s1);
    }
    let (space, s2) = p.values(&["vowel-ladder"], |m| m.vowel_space_hz2);
    if let Some(m) = median(space.clone()).filter(|m| *m < 250_000.0) {
        evidence.push(format!(
            "small vowel space: {:.2} kHz² (median of {} vowel ladders; under 0.25 counts as small)",
            m / 1e6,
            space.len()
        ));
        strength = strength.max((250_000.0 - m) / 150_000.0);
        takes += space.len();
        sessions = sessions.max(s2);
    }
    if let Some(m) = median(p.a_f1.clone()).filter(|m| *m < 600.0 && p.a_f1.len() >= 2) {
        evidence.push(format!(
            "/a/ has a low F1 ({m:.0} Hz, median of {}): the jaw stays fairly closed",
            p.a_f1.len()
        ));
        strength = strength.max((600.0 - m) / 200.0);
        takes += p.a_f1.len();
    }
    if evidence.is_empty() {
        return None;
    }
    Some(Draft {
        id: "mouth-closed",
        name: "Mouth not opening enough",
        takes,
        sessions,
        strength: strength.min(1.0),
        evidence,
        probe: None,
        drills: &["vowel-ladder", "siren"],
        measures: &["vowel_space_hz2", "mouth_open_median"],
    })
}

fn face_tension(p: &Period) -> Option<Draft> {
    let (brow, s1) = p.values(MOVING, |m| m.brow_raise_vs_pitch_r);
    let (head, s2) = p.values(MOVING, |m| m.head_pitch_vs_pitch_r);
    let mut evidence = Vec::new();
    let mut strength: f64 = 0.0;
    for (v, what) in [(&brow, "the brows rise"), (&head, "the chin lifts")] {
        if let Some(m) = median(v.clone()).filter(|m| *m > 0.35 && v.len() >= 4) {
            evidence.push(format!(
                "camera: {what} with the pitch (r = {m:.2} over {} sirens and scales)",
                v.len()
            ));
            strength = strength.max((m - 0.35) / 0.4);
        }
    }
    if evidence.is_empty() {
        return None;
    }
    Some(Draft {
        id: "face-tension",
        name: "Facial tension on high notes",
        takes: brow.len().max(head.len()),
        sessions: s1.max(s2),
        strength: strength.min(1.0),
        evidence,
        probe: Some(PROBE_RELAXED_FACE),
        drills: &["siren", "five-note-scale"],
        measures: &[],
    })
}

fn tone(p: &Period, style: &Style) -> Vec<Draft> {
    let mut out = Vec::new();
    let (h12, s1) = p.values(SUNG_HELD, |m| m.h1_h2_db);
    let (cpps, s2) = p.values(SUNG_HELD, |m| m.cpps_db);
    let (rise, s3) = p.values(SUNG_HELD, |m| m.onset_rise_ms);
    let hard = share(&rise.iter().map(|r| *r < 25.0).collect::<Vec<_>>());
    let h12_med = median(h12.clone()).filter(|_| h12.len() >= 4);
    let cpps_med = median(cpps.clone()).filter(|_| cpps.len() >= 4);

    let mut evidence = Vec::new();
    let mut strength: f64 = 0.0;
    if let Some(h) = h12_med.filter(|h| *h > style.max_h1_h2_db) {
        evidence.push(format!(
            "H1–H2 {h:+.1} dB (median of {}; above {:.0} dB reads breathy for {})",
            h12.len(),
            style.max_h1_h2_db,
            style.name
        ));
        strength = strength.max((h - style.max_h1_h2_db) / 6.0);
    }
    if let Some(c) = cpps_med.filter(|c| *c < 11.0) {
        evidence.push(format!(
            "CPPS {c:.1} dB (median of {}): a weak harmonic structure, noisy or breathy",
            cpps.len()
        ));
        strength = strength.max((11.0 - c) / 4.0);
    }
    if !evidence.is_empty() {
        out.push(Draft {
            id: "breathy-tone",
            name: "Breathy tone",
            takes: h12.len().max(cpps.len()),
            sessions: s1.max(s2),
            strength: strength.min(1.0),
            evidence,
            probe: Some(PROBE_STRAW_SIREN),
            drills: &["siren", "messa-di-voce"],
            measures: &["cpps_db", "h1_h2_db"],
        });
    }

    let pressed_h = h12_med.is_some_and(|h| h < -2.0);
    if (pressed_h && hard >= 0.4 && rise.len() >= 4) || (hard >= 0.6 && rise.len() >= 6) {
        let mut evidence = vec![format!(
            "{:.0}% of {} onsets are hard (loudness rises in under 25 ms)",
            hard * 100.0,
            rise.len()
        )];
        if let Some(h) = h12_med.filter(|_| pressed_h) {
            evidence.push(format!("H1–H2 {h:+.1} dB: the first harmonic is weak, as in a pressed voice"));
        }
        out.push(Draft {
            id: "pressed-tone",
            name: "Pressed tone",
            takes: rise.len(),
            sessions: s3,
            strength: ((hard - 0.4) / 0.4).clamp(0.0, 1.0),
            evidence,
            probe: Some(PROBE_STRAW_SIREN),
            drills: &["siren", "messa-di-voce"],
            measures: &["onset_rise_ms", "h1_h2_db"],
        });
    }
    out
}

fn register_break(map: Option<&VoiceMap>) -> Option<Draft> {
    let m = map?;
    let b = m.breaks.iter().max_by_key(|b| b.sirens)?;
    let others: Vec<&str> = m.breaks.iter().filter(|x| x.note != b.note).map(|x| x.note.as_str()).collect();
    let mut evidence = vec![format!(
        "sirens flip register near {} in {} of {} ({} going up, {} going down)",
        b.note, b.sirens, m.sirens, b.going_up, b.going_down
    )];
    if !others.is_empty() {
        evidence.push(format!("also near {}", others.join(", ")));
    }
    Some(Draft {
        id: "register-break",
        name: "Register break",
        takes: b.sirens as usize * 3,
        sessions: m.sessions as usize,
        strength: (f64::from(b.sirens) / f64::from(m.sirens.max(1))).min(1.0),
        evidence,
        probe: Some(PROBE_STRAW_SIREN),
        drills: &["siren"],
        measures: &[],
    })
}

fn little_ring(p: &Period, style: &Style) -> Option<Draft> {
    // SPR = strongest peak 0–2 kHz minus 2–4 kHz: larger means less ring.
    let limit = if style.loud_high_notes || style.resonance == "f0" { 28.0 } else { 34.0 };
    let (spr, sessions) = p.values(SUNG_HELD, |m| m.spr_db);
    let m = median(spr.clone()).filter(|m| *m > limit && spr.len() >= 4)?;
    Some(Draft {
        id: "little-ring",
        name: "Little ring",
        takes: spr.len(),
        sessions,
        strength: ((m - limit) / 10.0).min(1.0),
        evidence: vec![format!(
            "the 2–4 kHz band sits {m:.0} dB under the strongest low peak (median of {}; {} usually has it within {limit:.0} dB)",
            spr.len(),
            style.name
        )],
        probe: None,
        drills: &["sustain"],
        measures: &["spr_db"],
    })
}

fn vibrato(p: &Period, style: &Style) -> Option<Draft> {
    let held = p.of(&["sustain", "max-sustain", "messa-di-voce", "pitch-match"]);
    if held.len() < 5 {
        return None;
    }
    let with: Vec<&TakeMetrics> =
        held.iter().filter(|(m, _)| m.vibrato_rate_hz.is_some()).map(|(m, _)| *m).collect();
    let mut sessions: Vec<usize> = held.iter().map(|h| h.1).collect();
    sessions.dedup();
    let mut evidence = Vec::new();
    let mut strength: f64 = 0.0;
    let s = with.len() as f64 / held.len() as f64;
    if style.vibrato == "expected" && s < 0.2 {
        evidence.push(format!(
            "vibrato on {:.0}% of {} held notes; {} expects it on held notes",
            s * 100.0,
            held.len(),
            style.name
        ));
        strength = strength.max((0.2 - s) / 0.2);
    }
    if with.len() >= 3 {
        let extent = median(with.iter().filter_map(|m| m.vibrato_extent_cents).collect()).unwrap_or(0.0);
        let rate = median(with.iter().filter_map(|m| m.vibrato_rate_hz).collect()).unwrap_or(5.5);
        let wide = style.vibrato_extent_cents[1];
        if extent > wide {
            evidence.push(format!(
                "wide vibrato: ±{extent:.0} cents (median of {}; {} usually stays within {wide:.0})",
                with.len(),
                style.name
            ));
            strength = strength.max((extent - wide) / wide);
        }
        if !(4.5..=7.0).contains(&rate) {
            evidence.push(format!("vibrato rate {rate:.1} Hz (median of {}; usually 4.5–7 Hz)", with.len()));
            strength = strength.max(((rate - 5.75).abs() - 1.25) / 1.5);
        }
    }
    if evidence.is_empty() {
        return None;
    }
    Some(Draft {
        id: "vibrato",
        name: "Vibrato issues",
        takes: held.len(),
        sessions: sessions.len(),
        strength: strength.clamp(0.0, 1.0),
        evidence,
        probe: None,
        drills: &["sustain", "messa-di-voce"],
        measures: &[],
    })
}

/// Most people who sing in tune tell notes this far apart (cents) the right way round.
const HEARING_CENTS: f64 = 25.0;
/// Quiz questions with only the first two answers needed before accuracy says anything.
const QUIZ_EASY_MIN: usize = 16;
/// Size error (cents) past which large intervals count as compressed or stretched.
const SIZE_CENTS: f64 = 30.0;
const INTERVALS: &[&str] = &["interval-echo", "interval-sing"];

impl Period<'_> {
    /// Median ear check threshold, the checks and the sessions they came from.
    fn hearing(&self) -> Option<(f64, usize, usize)> {
        let mut sessions: Vec<usize> = self.checks.iter().map(|c| c.1).collect();
        sessions.dedup();
        Some((median(self.checks.iter().map(|c| c.0).collect())?, self.checks.len(), sessions.len()))
    }
}

fn distinct(v: impl Iterator<Item = usize>) -> usize {
    let mut v: Vec<usize> = v.collect();
    v.sort_unstable();
    v.dedup();
    v.len()
}

/// Hearing: the ear check finds a coarse threshold, or a quiz is often wrong even with only two
/// very different answers to choose from.
fn pitch_hearing(p: &Period) -> Option<Draft> {
    let mut evidence = Vec::new();
    let mut strength: f64 = 0.0;
    let (mut takes, mut sessions) = (0, Vec::new());
    if let Some((t, n, s)) = p.hearing().filter(|h| h.0 > HEARING_CENTS) {
        evidence.push(format!(
            "ear check: told notes apart only from {t:.0} cents (median of {n}); most people who sing in tune hear {HEARING_CENTS:.0} cents or less"
        ));
        strength = strength.max(((t - HEARING_CENTS) / 50.0).min(1.0));
        takes += n;
        sessions.push(s);
    }
    for family in crate::ear::QUIZ_DRILLS {
        let easy: Vec<_> = p.quiz.iter().filter(|q| q.0 == family && q.1 == 2).collect();
        if easy.len() < QUIZ_EASY_MIN {
            continue;
        }
        let acc = share(&easy.iter().map(|q| q.2).collect::<Vec<_>>());
        if acc < 0.7 {
            evidence.push(format!(
                "{family}: {:.0}% right over {} questions with only two very different answers to choose from",
                acc * 100.0,
                easy.len()
            ));
            strength = strength.max((0.7 - acc) / 0.3);
            takes += distinct(easy.iter().map(|q| q.4));
            sessions.push(distinct(easy.iter().map(|q| q.3)));
        }
    }
    if evidence.is_empty() {
        return None;
    }
    Some(Draft {
        id: "pitch-hearing",
        name: "Pitch hearing",
        takes,
        sessions: sessions.into_iter().max().unwrap_or(0),
        strength: strength.clamp(0.0, 1.0),
        evidence,
        probe: None,
        drills: &["pitch-discrimination", "interval-names", "chord-quality"],
        measures: &["discrimination_cents"],
    })
}

/// Mapping (research 14.1): the ear check says small differences are heard, yet sung intervals or
/// matched notes miss: the trouble is turning what is heard into the voice, not hearing it.
fn pitch_mapping(p: &Period, style: &Style) -> Option<Draft> {
    let (heard, checks, _) = p.hearing().filter(|h| h.0 <= HEARING_CENTS)?;
    let tol = style.pitch_tolerance_cents;
    let mut sung: Vec<&str> = INTERVALS.to_vec();
    sung.push("melody-echo");
    let (steps, step_sessions) = p.values(&sung, |m| m.interval_error_cents.map(f64::abs));
    let (matched, match_sessions) = p.values(&["pitch-match"], |m| m.cents_error.map(f64::abs));
    // The first note of an echo is pitch matching too: the singer has just heard it.
    let (starts, start_sessions) = p.values(&sung, |m| m.start_cents.map(f64::abs));
    let step_med = median(steps.clone()).filter(|m| *m > tol && steps.len() >= 4);
    let match_med = median(matched.clone()).filter(|m| *m > tol && matched.len() >= 3);
    let start_med = median(starts.clone()).filter(|m| *m > tol && starts.len() >= 4);
    if step_med.is_none() && match_med.is_none() && start_med.is_none() {
        return None;
    }
    let mut evidence = vec![format!(
        "the ear check says you hear differences of {heard:.0} cents (median of {checks}), so hearing is not the problem"
    )];
    let mut strength: f64 = 0.0;
    if let Some(m) = step_med {
        evidence.push(format!(
            "sung intervals and melodies: steps off by a median {m:.0} cents over {} takes (tolerance ±{tol:.0})",
            steps.len()
        ));
        strength = strength.max(((m - tol) / tol).min(1.0));
    }
    if let Some(m) = match_med {
        evidence.push(format!("pitch matching: median error {m:.0} cents over {} takes", matched.len()));
        strength = strength.max(((m - tol) / tol).min(1.0));
    }
    if let Some(m) = start_med {
        evidence.push(format!(
            "interval and melody echoes: the first note a median {m:.0} cents from the note just heard, over {} takes",
            starts.len()
        ));
        strength = strength.max(((m - tol) / tol).min(1.0));
    }
    Some(Draft {
        id: "pitch-mapping",
        name: "Hearing-to-voice mapping",
        takes: if step_med.is_some() {
            steps.len()
        } else if match_med.is_some() {
            matched.len()
        } else {
            starts.len()
        },
        sessions: if step_med.is_some() {
            step_sessions
        } else if match_med.is_some() {
            match_sessions
        } else {
            start_sessions
        },
        strength,
        evidence,
        probe: Some(PROBE_LIVE_LINE),
        drills: &["pitch-match", "interval-echo", "drone"],
        measures: &["abs_cents_median"],
    })
}

/// Melody memory: longer melodies lose notes while the notes that are kept stay in tune.
fn melody_memory(p: &Period, style: &Style) -> Option<Draft> {
    let tol = style.pitch_tolerance_cents;
    let takes = p.of(&["melody-echo"]);
    let side = |long: bool| -> Vec<(&TakeMetrics, usize)> {
        takes.iter().copied().filter(|(m, _)| m.notes_expected.is_some_and(|n| (n >= 5) == long)).collect()
    };
    let (short, long) = (side(false), side(true));
    if short.len() < 3 || long.len() < 3 {
        return None;
    }
    let kept = |v: &[(&TakeMetrics, usize)]| {
        f64::from(v.iter().filter_map(|(m, _)| m.notes_kept).sum::<u32>())
            / f64::from(v.iter().filter_map(|(m, _)| m.notes_expected).sum::<u32>().max(1))
    };
    let (ks, kl) = (kept(&short), kept(&long));
    let in_tune = median(long.iter().filter_map(|(m, _)| m.interval_error_cents.map(f64::abs)).collect());
    if ks - kl < 0.2 || in_tune.is_some_and(|e| e > tol) {
        return None;
    }
    let mut evidence = vec![format!(
        "melody echo: {:.0}% of the notes kept in tunes of up to 4 notes ({} takes), {:.0}% in tunes of 5 or more ({} takes)",
        ks * 100.0,
        short.len(),
        kl * 100.0,
        long.len()
    )];
    if let Some(e) = in_tune {
        evidence.push(format!(
            "the notes that were kept in the long tunes were in tune: steps off by a median {e:.0} cents"
        ));
    }
    Some(Draft {
        id: "melody-memory",
        name: "Melody memory",
        takes: short.len() + long.len(),
        sessions: distinct(takes.iter().map(|t| t.1)),
        strength: ((ks - kl - 0.2) / 0.4).clamp(0.0, 1.0),
        evidence,
        probe: Some(PROBE_IMAGINE_FIRST),
        drills: &["melody-echo"],
        measures: &[],
    })
}

/// Interval size: fifths and wider are sung consistently too narrow (compressed) or too wide.
fn interval_size(p: &Period) -> Option<Draft> {
    let mut errors = Vec::new();
    for (t, si) in &p.takes {
        if !INTERVALS.contains(&t.drill_id.as_str()) || t.summary.outcome == "silent" {
            continue;
        }
        let Some((semi, up)) = t.items.first().and_then(|i| crate::ear::interval_item(&i.item)) else {
            continue;
        };
        if let (true, Some(e)) = (semi >= 7, t.summary.interval_error_cents) {
            errors.push((crate::ear::size_error(e, up), *si));
        }
    }
    if errors.len() < 4 {
        return None;
    }
    let med = median(errors.iter().map(|e| e.0).collect())?;
    let same = share(&errors.iter().map(|e| (e.0 < 0.0) == (med < 0.0)).collect::<Vec<_>>());
    if med.abs() < SIZE_CENTS || same < 0.7 {
        return None;
    }
    let way = if med < 0.0 { "narrow (compressed)" } else { "wide (stretched)" };
    Some(Draft {
        id: "interval-size",
        name: "Interval size",
        takes: errors.len(),
        sessions: distinct(errors.iter().map(|e| e.1)),
        strength: ((med.abs() - SIZE_CENTS) / 60.0).clamp(0.0, 1.0),
        evidence: vec![format!(
            "fifths and wider sung a median {:.0} cents too {way}, {:.0}% of {} takes the same way",
            med.abs(),
            same * 100.0,
            errors.len()
        )],
        probe: None,
        drills: &["interval-echo", "interval-sing", "drone"],
        measures: &[],
    })
}

/// Expressive phrases move in loudness; under this median range (5th to 95th percentile), dB,
/// the phrases sound flat.
const FLAT_RANGE_DB: f64 = 6.0;

/// Phrases only: an imitation should follow its reference's loudness, which may itself be flat.
fn flat_dynamics(p: &Period) -> Option<Draft> {
    let (ranges, sessions) = p.values(&["phrase"], |m| m.dynamic_range_db);
    if ranges.len() < 4 {
        return None;
    }
    let med = median(ranges.clone())?;
    (med < FLAT_RANGE_DB).then(|| Draft {
        id: "flat-dynamics",
        name: "Flat dynamics",
        takes: ranges.len(),
        sessions,
        strength: ((FLAT_RANGE_DB - med) / 4.0).min(1.0),
        evidence: vec![format!(
            "phrases: loudness moves only {med:.1} dB (median of {} takes; expressive phrases usually move {FLAT_RANGE_DB:.0} dB or more)",
            ranges.len()
        )],
        probe: None,
        drills: &["messa-di-voce", "contrast", "phrase"],
        measures: &[],
    })
}

/// Vibrato that sets in later than this into a long note, seconds, sounds tacked on.
const LATE_VIBRATO_S: f64 = 0.6;
const VERY_LATE_VIBRATO_S: f64 = 1.0;

fn late_vibrato(p: &Period, style: &Style) -> Option<Draft> {
    let expected = style.vibrato == "expected";
    if !expected && style.vibrato != "optional" {
        return None;
    }
    if p.long_notes.len() < 5 {
        return None;
    }
    let onsets: Vec<f64> = p.long_notes.iter().filter_map(|n| n.0).collect();
    let share = onsets.len() as f64 / p.long_notes.len() as f64;
    let mut sessions: Vec<usize> = p.long_notes.iter().map(|n| n.1).collect();
    sessions.dedup();
    let mut evidence = Vec::new();
    let mut strength: f64 = 0.0;
    if expected && share < 0.3 {
        evidence.push(format!(
            "vibrato on {:.0}% of {} long phrase notes; {} expects it",
            share * 100.0,
            p.long_notes.len(),
            style.name
        ));
        strength = strength.max((0.3 - share) / 0.3);
    }
    let late = if expected { LATE_VIBRATO_S } else { VERY_LATE_VIBRATO_S };
    if onsets.len() >= 3
        && let Some(m) = median(onsets.clone()).filter(|m| *m > late)
    {
        evidence.push(format!(
            "vibrato sets in {m:.1} s into long notes (median of {}; under {late:.1} s sounds part of the note)",
            onsets.len()
        ));
        strength = strength.max(((m - late) / late).min(1.0));
    }
    if evidence.is_empty() {
        return None;
    }
    Some(Draft {
        id: "late-vibrato",
        name: "Late or missing vibrato in phrases",
        takes: p.long_notes.len(),
        sessions: sessions.len(),
        strength,
        evidence,
        probe: None,
        drills: &["sustain", "messa-di-voce", "phrase"],
        measures: &[],
    })
}

/// Every problem that passes its threshold, most likely first.
pub fn find(input: &Input) -> Vec<Problem> {
    let p = Period::read(input);
    let style = input.style;
    let mut drafts: Vec<Draft> = [
        inaccurate_pitch(&p, style),
        scooping(&p, style),
        endings(&p),
        weak_breath(&p),
        mouth_closed(&p),
        face_tension(&p),
        register_break(input.map),
        little_ring(&p, style),
        vibrato(&p, style),
        pitch_hearing(&p),
        pitch_mapping(&p, style),
        melody_memory(&p, style),
        interval_size(&p),
        flat_dynamics(&p),
        late_vibrato(&p, style),
    ]
    .into_iter()
    .flatten()
    .collect();
    drafts.extend(tone(&p, style));
    let mut out: Vec<Problem> = drafts
        .into_iter()
        .map(|mut d| {
            let worse: Vec<&BandCheck> = input
                .bands
                .iter()
                .filter(|b| d.measures.contains(&b.measure.as_str()) && b.better == Some(false))
                .collect();
            for b in &worse {
                d.evidence.push(format!(
                    "the latest session is worse than usual: {} {} {} (normal {}–{})",
                    b.drill_id, b.measure, b.latest, b.low, b.high
                ));
            }
            let strength = (d.strength + if worse.is_empty() { 0.0 } else { 0.2 }).clamp(0.0, 1.0);
            let mut conf = level(confidence(d.takes, d.sessions.min(p.sessions), strength));
            let probe_result = p.probe_result(d.id);
            if let Some(r) = &probe_result {
                d.evidence.push(format!(
                    "probe: {} {:.1} with help vs. {:.1} without ({} and {} takes): {}",
                    r.measure,
                    r.helped,
                    r.plain,
                    r.helped_takes,
                    r.plain_takes,
                    match r.verdict.as_str() {
                        "helped" =>
                            "the help made it clearly better, so the problem is real and responds to it",
                        "worse" => "it was worse with the help, so the cause may be elsewhere",
                        _ => "no clear difference, so the cause may be elsewhere",
                    }
                ));
                conf = if r.verdict == "helped" { (conf + 1).min(2) } else { conf.saturating_sub(1) };
            }
            Problem {
                id: d.id.into(),
                name: d.name.into(),
                confidence: ["low", "medium", "high"][conf as usize].into(),
                strength: (strength * 100.0).round() / 100.0,
                takes: d.takes as u32,
                evidence: d.evidence,
                probe: d.probe.map(Into::into),
                drills: d.drills.iter().map(|s| (*s).into()).collect(),
                probe_result,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        level(&b.confidence).cmp(&level(&a.confidence)).then(b.strength.total_cmp(&a.strength))
    });
    out
}

/// The problems as text: most likely first, each with its evidence, probe and drills.
pub fn render(problems: &[Problem], period: &str, sessions: usize, style: &Style) -> String {
    use std::fmt::Write as _;
    let mut o = String::new();
    let _ = writeln!(
        o,
        "Problems, {period} ({sessions} session{}, style {}), most likely first. These are hypotheses to test with the probe, not diagnoses.",
        if sessions == 1 { "" } else { "s" },
        style.id
    );
    if problems.is_empty() {
        let _ = writeln!(o, "No problem passes its threshold.");
    }
    for (i, p) in problems.iter().enumerate() {
        let _ = writeln!(o, "\n{}. {} ({}): {} confidence", i + 1, p.name, p.id, p.confidence);
        for e in &p.evidence {
            let _ = writeln!(o, "   - {e}");
        }
        let probe = p.probe.as_deref().map_or("none yet".to_string(), |x| format!("`{x}`"));
        let _ = writeln!(o, "   Probe: {probe}. Drills: {}.", p.drills.join(", "));
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn melody_probes_compare_step_errors() {
        let m = TakeMetrics {
            cents_error: Some(-300.0),
            interval_error_cents: Some(-12.0),
            ..Default::default()
        };
        let got = probe_measure("inaccurate-pitch", &m, None).map(|x| (x.0, x.1));
        assert_eq!(got, Some((12.0, "|step error|, cents")));
        let m = TakeMetrics { cents_error: Some(-30.0), ..Default::default() };
        assert_eq!(probe_measure("inaccurate-pitch", &m, None).map(|x| x.0), Some(30.0));
    }
}
