//! The voice map (P2-11): range, register breaks and the comfortable band, across sessions.
//!
//! Built from the take files (siren breaks and held notes), not only from the session summaries,
//! so it reads every take of the sessions it is given.

use crate::digest::Loaded;
use crate::schema::TakeDetail;
use serde::Serialize;
use std::path::Path;

/// The map looks back at least this far, whatever the digest period: a week holds too few sirens.
pub const MAP_DAYS: i64 = 30;
/// Breaks within this distance (semitones) of a cluster's centre join it.
const CLUSTER_SEMITONES: f64 = 1.0;
/// A break cluster needs this many sirens before it is reported.
const MIN_CLUSTER_SIRENS: u32 = 2;
/// A note needs this many held notes before it can be part of the comfortable band.
const MIN_NOTES_PER_CELL: usize = 3;
/// How close to the singer's best a note must be to count as comfortable.
const STEADY_FACTOR: f64 = 1.5;
const STEADY_SLACK_CENTS: f64 = 2.0;
const CPPS_SLACK_DB: f64 = 2.0;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VoiceMap {
    pub sessions: u32,
    pub sirens: u32,
    /// Medians of the sirens' lowest and highest notes: the usual range.
    pub range_low: Option<String>,
    pub range_high: Option<String>,
    /// The same as MIDI numbers (fractional).
    pub range_midi: Option<[f64; 2]>,
    /// Median apparent vocal tract length over the analyzed takes, cm.
    pub vtl_cm: Option<f64>,
    /// The lowest and highest notes reached in any siren.
    pub lowest: Option<String>,
    pub highest: Option<String>,
    /// Register breaks seen in at least two sirens, lowest first.
    pub breaks: Vec<BreakCluster>,
    /// The run of notes held close to the singer's steadiest pitch and clearest tone.
    pub comfortable: Option<Band>,
    /// Every note held at least three times: how it went.
    pub notes: Vec<NoteCell>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BreakCluster {
    /// The middle of the jumps in the cluster, rounded to a note.
    pub note: String,
    pub midi: f64,
    /// How many sirens broke here, and in how many of them it was on the way up / down.
    pub sirens: u32,
    pub going_up: u32,
    pub going_down: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Band {
    pub low: String,
    pub high: String,
    pub low_midi: i32,
    pub high_midi: i32,
    /// The notes practised (held at least three times) span this many semitones: a band can only
    /// sit inside what was practised.
    pub practised_span: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NoteCell {
    pub note: String,
    pub midi: i32,
    pub held: u32,
    pub steadiness_cents: f64,
    pub cpps_db: Option<f64>,
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 })
}

fn note_name(midi: f64) -> String {
    let rounded = midi.round() as i32;
    vc_core::Note::from_midi(rounded).map_or_else(|| format!("MIDI {rounded}"), |n| n.to_string())
}

/// One break: where it happened (the middle of the jump) and which way it went.
struct Jump {
    siren: u32,
    midi: f64,
    up: bool,
}

/// Groups jumps lying within `CLUSTER_SEMITONES` of a running centre; keeps those seen in at least
/// two sirens.
fn cluster(mut jumps: Vec<Jump>) -> Vec<BreakCluster> {
    jumps.sort_by(|a, b| a.midi.total_cmp(&b.midi));
    let mut groups: Vec<Vec<Jump>> = Vec::new();
    for j in jumps {
        match groups.last_mut() {
            Some(g)
                if (j.midi - g.iter().map(|x| x.midi).sum::<f64>() / g.len() as f64).abs()
                    <= CLUSTER_SEMITONES =>
            {
                g.push(j)
            }
            _ => groups.push(vec![j]),
        }
    }
    groups
        .into_iter()
        .filter_map(|g| {
            let mut sirens: Vec<u32> = g.iter().map(|j| j.siren).collect();
            sirens.sort_unstable();
            sirens.dedup();
            let n = sirens.len() as u32;
            (n >= MIN_CLUSTER_SIRENS).then(|| {
                let midi = median(g.iter().map(|j| j.midi).collect()).unwrap_or(0.0);
                BreakCluster {
                    note: note_name(midi),
                    midi: (midi * 10.0).round() / 10.0,
                    sirens: n,
                    going_up: g.iter().filter(|j| j.up).count() as u32,
                    going_down: g.iter().filter(|j| !j.up).count() as u32,
                }
            })
        })
        .collect()
}

/// The comfortable band: the notes held close to the singer's best (steadiness within 1.5× the
/// steadiest note plus 2 cents, CPPS within 2 dB of the clearest when measured), then the longest
/// run of them with no more than one note skipped between neighbours.
fn comfortable(cells: &[NoteCell]) -> Option<Band> {
    if cells.len() < 2 {
        return None;
    }
    let steadiest = cells.iter().map(|c| c.steadiness_cents).reduce(f64::min)?;
    let clearest = cells.iter().filter_map(|c| c.cpps_db).reduce(f64::max);
    let good: Vec<bool> = cells
        .iter()
        .map(|c| {
            c.steadiness_cents <= steadiest * STEADY_FACTOR + STEADY_SLACK_CENTS
                && match (c.cpps_db, clearest) {
                    (Some(v), Some(best)) => v >= best - CPPS_SLACK_DB,
                    _ => true,
                }
        })
        .collect();
    // Longest run of good cells, neighbours at most two semitones apart (one note skipped).
    let mut best: Option<(usize, usize)> = None;
    let mut start = None;
    for i in 0..cells.len() {
        let joins = i > 0 && good[i - 1] && cells[i].midi - cells[i - 1].midi <= 2;
        if good[i] {
            if !joins {
                start = Some(i);
            }
            let s = start.unwrap_or(i);
            if best.is_none_or(|(a, b)| i - s > b - a) {
                best = Some((s, i));
            }
        }
    }
    let (a, b) = best?;
    Some(Band {
        low: cells[a].note.clone(),
        high: cells[b].note.clone(),
        low_midi: cells[a].midi,
        high_midi: cells[b].midi,
        practised_span: cells[cells.len() - 1].midi - cells[0].midi,
    })
}

/// The map of the given sessions (oldest first). `None` without a single siren or held note.
pub fn build(root: &Path, sessions: &[&Loaded]) -> Option<VoiceMap> {
    let mut lows = Vec::new();
    let mut highs = Vec::new();
    let mut jumps = Vec::new();
    let mut held: std::collections::BTreeMap<i32, (Vec<f64>, Vec<f64>)> = Default::default();
    let mut sirens = 0;
    let vtls: Vec<f64> =
        sessions.iter().flat_map(|l| &l.session.takes).filter_map(|t| t.summary.vtl_cm).collect();
    for l in sessions {
        let dir = root.join("sessions").join(&l.folder);
        for t in &l.session.takes {
            let Ok(bytes) = std::fs::read(dir.join(&t.file)) else { continue };
            let Ok(detail) = serde_json::from_slice::<TakeDetail>(&bytes) else { continue };
            if let Some(s) = &detail.siren {
                if s.high_reached.is_none() {
                    continue;
                }
                sirens += 1;
                lows.extend(t.summary.range_low_midi);
                highs.extend(t.summary.range_high_midi);
                for b in s.breaks.iter().filter(|b| b.kind == "jump") {
                    jumps.push(Jump {
                        siren: sirens,
                        midi: (b.from.midi + b.to.midi) / 2.0,
                        up: b.to.midi > b.from.midi,
                    });
                }
                continue;
            }
            for n in &detail.notes {
                let cell = held.entry(n.pitch.midi.round() as i32).or_default();
                cell.0.push(n.steadiness_cents);
                let cpps = detail.voice.as_ref().and_then(|v| {
                    v.notes.iter().find(|vn| (vn.start_s - n.start_s).abs() < 0.05).and_then(|vn| vn.cpps_db)
                });
                cell.1.extend(cpps);
            }
        }
    }
    let notes: Vec<NoteCell> = held
        .into_iter()
        .filter(|(_, (s, _))| s.len() >= MIN_NOTES_PER_CELL)
        .map(|(midi, (s, c))| NoteCell {
            note: note_name(f64::from(midi)),
            midi,
            held: s.len() as u32,
            steadiness_cents: median(s).unwrap_or(0.0),
            cpps_db: median(c),
        })
        .collect();
    if sirens == 0 && notes.is_empty() {
        return None;
    }
    Some(VoiceMap {
        sessions: sessions.len() as u32,
        sirens,
        range_midi: median(lows.clone()).zip(median(highs.clone())).map(|(l, h)| [l, h]),
        vtl_cm: median(vtls).map(|v| (v * 10.0).round() / 10.0),
        range_low: median(lows.clone()).map(note_name),
        range_high: median(highs.clone()).map(note_name),
        lowest: lows.iter().copied().reduce(f64::min).map(note_name),
        highest: highs.iter().copied().reduce(f64::max).map(note_name),
        breaks: cluster(jumps),
        comfortable: comfortable(&notes),
        notes,
    })
}

/// A few lines for the digest.
pub fn render(m: &VoiceMap) -> String {
    let mut parts = Vec::new();
    if let (Some(lo), Some(hi)) = (&m.range_low, &m.range_high) {
        parts.push(format!(
            "usual range {lo}–{hi} (lowest {}, highest {})",
            m.lowest.as_deref().unwrap_or("?"),
            m.highest.as_deref().unwrap_or("?")
        ));
    }
    if m.sirens > 0 {
        if m.breaks.is_empty() {
            parts.push("no break seen in two or more sirens".into());
        } else {
            let b: Vec<String> = m
                .breaks
                .iter()
                .map(|b| {
                    format!(
                        "{} ({} of {} sirens, {} up / {} down)",
                        b.note, b.sirens, m.sirens, b.going_up, b.going_down
                    )
                })
                .collect();
            parts.push(format!("breaks near {}", b.join(", ")));
        }
    }
    if let Some(c) = &m.comfortable {
        parts.push(if c.low == c.high {
            format!("comfortable note {} (steadiest, clearest tone of the notes held)", c.low)
        } else {
            format!("comfortable band {}–{} (steadiest, clearest tone of the notes held)", c.low, c.high)
        });
    }
    format!(
        "Voice map (last {MAP_DAYS} days, {} session{}, {} siren{}): {}.",
        m.sessions,
        if m.sessions == 1 { "" } else { "s" },
        m.sirens,
        if m.sirens == 1 { "" } else { "s" },
        if parts.is_empty() { "not enough held notes yet".to_string() } else { parts.join("; ") }
    )
}
