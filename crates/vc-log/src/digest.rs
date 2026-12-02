//! `vcoach digest` and `vcoach session show` (P1-26): plain-language summaries of the session files
//! for a coach (person or agent) to read first. The text stays short (under about 1,500 tokens for
//! a typical week) and points to the files for detail; `--json` gives the same numbers as data.
//!
//! The session files are read directly (they are the source of truth); `coach.db` is not needed.

use crate::schema::{Session, TakeSummary};
use serde::Serialize;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Version of the digest JSON layout.
pub const DIGEST_VERSION: u32 = 1;

/// Below this many sessions in the period, trends are flagged as not reliable.
pub const RELIABLE_SESSIONS: usize = 5;

/// At most this many sessions per drill in the trend lines (the newest).
const TREND_POINTS: usize = 8;

/// An onset this far below the note (cents) counts as a scoop.
const SCOOP_CENTS: f64 = -60.0;

/// A session read from disk.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    /// Folder name under `sessions/`.
    pub folder: String,
    pub session: Session,
    /// Start time, seconds since 1970 (from `started_at`).
    pub start_s: i64,
}

/// Every readable session, oldest first, and the folders that could not be read (with why).
pub fn load_sessions(root: &Path) -> (Vec<Loaded>, Vec<(PathBuf, String)>) {
    let mut found = Vec::new();
    let mut skipped = Vec::new();
    let dirs = std::fs::read_dir(root.join("sessions")).into_iter().flatten().flatten();
    for entry in dirs {
        let path = entry.path().join("session.json");
        if !path.is_file() {
            continue;
        }
        let read = crate::index::read_session(&path).and_then(|s| {
            let start = s
                .started_at
                .parse::<jiff::Timestamp>()
                .map_err(|e| format!("started_at {:?}: {e}", s.started_at))?;
            Ok((s, start.as_second()))
        });
        match read {
            Ok((session, start_s)) => found.push(Loaded {
                folder: entry.file_name().to_string_lossy().into_owned(),
                session,
                start_s,
            }),
            Err(e) => skipped.push((entry.path(), e)),
        }
    }
    found.sort_by(|a, b| a.start_s.cmp(&b.start_s).then_with(|| a.folder.cmp(&b.folder)));
    skipped.sort();
    (found, skipped)
}

/// How many recent siren takes set the battery's range.
pub const RANGE_TAKES: usize = 6;

/// The singer's usual range (MIDI): the medians of the lowest and highest notes in the last
/// `last` siren takes. Medians, so one cracked top note or growled bottom does not move it.
pub fn siren_range(sessions: &[Loaded], last: usize) -> Option<(f64, f64)> {
    let takes: Vec<(f64, f64)> = sessions
        .iter()
        .flat_map(|l| &l.session.takes)
        .filter(|t| t.drill_id == "siren")
        .filter_map(|t| Some((t.summary.range_low_midi?, t.summary.range_high_midi?)))
        .collect();
    let recent = &takes[takes.len().saturating_sub(last)..];
    if recent.is_empty() {
        return None;
    }
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        let n = v.len();
        if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
    };
    Some((median(recent.iter().map(|r| r.0).collect()), median(recent.iter().map(|r| r.1).collect())))
}

/// The session whose id or folder name is `key`, or starts with it (when only one does).
pub fn find_session<'a>(sessions: &'a [Loaded], key: &str) -> Result<&'a Loaded, String> {
    if let Some(s) = sessions.iter().find(|s| s.session.session_id == key || s.folder == key) {
        return Ok(s);
    }
    let matches: Vec<&Loaded> = sessions
        .iter()
        .filter(|s| !key.is_empty() && (s.session.session_id.starts_with(key) || s.folder.starts_with(key)))
        .collect();
    match matches.as_slice() {
        [one] => Ok(one),
        [] => Err(format!("no session {key:?} (vcoach digest lists recent ones)")),
        many => Err(format!(
            "{key:?} matches {} sessions: {}",
            many.len(),
            many.iter().map(|s| s.folder.as_str()).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// The start of the period a digest covers.
#[derive(Clone, Debug, PartialEq)]
pub enum Since {
    /// The last this many seconds.
    Seconds(i64),
    /// From this local date (`YYYY-MM-DD`) on.
    Date(String),
}

impl Since {
    /// `7d`, `2w`, `36h` or a date `2026-12-01`.
    pub fn parse(s: &str) -> Result<Self, String> {
        let bad = || format!("--since {s:?}: use a span like 7d, 2w or 36h, or a date like 2026-12-01");
        if s.len() == 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-' {
            return s.parse::<jiff::civil::Date>().map(|_| Since::Date(s.to_string())).map_err(|_| bad());
        }
        let (num, unit) = s.split_at(s.len().saturating_sub(1));
        let n: i64 = num.parse().map_err(|_| bad())?;
        let per = match unit {
            "h" => 3600,
            "d" => 86_400,
            "w" => 7 * 86_400,
            _ => return Err(bad()),
        };
        if n <= 0 || n > 3650 * 24 {
            return Err(bad());
        }
        Ok(Since::Seconds(n * per))
    }

    fn includes(&self, s: &Loaded, now_s: i64) -> bool {
        match self {
            Since::Seconds(span) => s.start_s >= now_s - span,
            Since::Date(d) => local_date(&s.session.started_at) >= d.as_str(),
        }
    }

    fn describe(&self) -> String {
        match self {
            Since::Seconds(s) if s % 86_400 == 0 && s / 86_400 == 1 => "last 24 hours".into(),
            Since::Seconds(s) if s % (7 * 86_400) == 0 && s / 86_400 != 7 => {
                format!("last {} weeks", s / (7 * 86_400))
            }
            Since::Seconds(s) if s % 86_400 == 0 => format!("last {} days", s / 86_400),
            Since::Seconds(s) => format!("last {} hours", s / 3600),
            Since::Date(d) => format!("since {d}"),
        }
    }
}

/// The digest, as data (`vcoach digest --json`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Digest {
    pub digest_version: u32,
    /// "last 7 days", "since 2026-12-01", ...
    pub period: String,
    pub generated_at: String,
    pub sessions: u32,
    pub practice_days: u32,
    pub takes: u32,
    /// Voiced seconds during takes, over the period.
    pub phonation_s: f64,
    /// False with fewer than five sessions in the period.
    pub trends_reliable: bool,
    /// The newest session in the period, in detail.
    pub latest: Option<SessionDigest>,
    /// Per drill, one point per session (oldest first, at most eight).
    pub trends: Vec<DrillTrend>,
    /// Takes grouped by the type of the cue in effect.
    pub cues: Vec<CueStats>,
    /// The cue with the best "it clicked" ratings (at least two), if any.
    pub best_cue: Option<BestCue>,
    /// Voice use per local day.
    pub days: Vec<DayLoad>,
    /// Things to know before reading the numbers.
    pub notes: Vec<String>,
    /// The latest session's measures against the singer's usual session-to-session spread.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<crate::bands::BandCheck>,
    /// Range, breaks and comfortable band over at least the last 30 days (see `with_map`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_map: Option<crate::map::VoiceMap>,
    /// Whether the mic gain moved on its own during the latest session (from its frame files).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gain_drift: Option<crate::gain::GainDrift>,
    /// Voice type estimate from the voice map (a spread, never a verdict).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_type: Option<crate::voicetype::VoiceTypeEstimate>,
    /// Takes sung under a condition (straw, cork, ...) against the same drill's plain takes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<crate::conditions::ConditionCompare>,
    /// Ear training over the period, with the items due now (see `with_ear`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ear: Option<crate::ear::EarDigest>,
    /// Personal experiments that have started: each condition and the verdict so far (see
    /// `with_experiments`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub experiments: Vec<crate::experiment::ExperimentResult>,
    /// Expression, imitation and contrast sets over the period (see `with_art`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art: Option<crate::art::ArtDigest>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SessionDigest {
    pub session_id: String,
    pub folder: String,
    pub started_at: String,
    /// `null` when the session did not close (still running, or the app stopped).
    pub minutes: Option<f64>,
    pub plan_id: Option<String>,
    /// Singing style (`data/styles.toml` id); older sessions without one count as the default.
    pub style: String,
    pub input: Option<String>,
    pub output: Option<String>,
    /// Output delay, measured if available, else reported, ms.
    pub output_latency_ms: Option<f64>,
    pub noise_floor_dbfs: Option<f64>,
    pub room_steady: Option<bool>,
    pub neutral_face_recorded: bool,
    /// The neutral face was reused from an earlier session recorded at this time (RFC 3339).
    pub neutral_face_saved_at: Option<String>,
    pub takes: u32,
    pub phonation_s: f64,
    /// Per drill, in the order first done.
    pub drills: Vec<DrillStats>,
}

/// One drill's takes in one session.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DrillStats {
    pub drill_id: String,
    pub takes: u32,
    pub hit: u32,
    pub miss: u32,
    pub no_steady_note: u32,
    pub silent: u32,
    /// Takes that are not scored as hit or miss, such as a finished or stopped ear check.
    pub checks: u32,
    /// Sing-along takes left out of every result: the mic heard the speakers.
    #[serde(skip_serializing_if = "is_zero")]
    pub left_out: u32,
    /// Hits of the takes that were sung (silent takes and checks left out), %.
    pub hit_pct: Option<f64>,
    pub feedback_levels: Vec<String>,
    pub tolerance_first: Option<f64>,
    pub tolerance_last: Option<f64>,
    /// Median signed error of the scored notes, cents (negative = flat).
    pub cents_median: Option<f64>,
    /// Median size of the error, cents: of the scored note for pitch matching, of the per-take
    /// median |error| for the other drills. (Pitch-matching takes also log the median over every
    /// held note in the window, which counts the notes tried on the way to the target.)
    pub abs_cents_median: Option<f64>,
    pub steadiness_median: Option<f64>,
    /// Takes whose scored note started more than 60 cents below (scooped).
    pub scoops: u32,
    /// Pitch matching: hits where the singer first held other notes outside the tolerance and
    /// then found the target (searched for the note).
    pub searched: u32,
    /// Scale drills: notes sung within tolerance, of all pattern notes.
    pub notes_hit: Option<u32>,
    pub notes_expected: Option<u32>,
    /// Siren drills: lowest and highest note reached over the takes, breaks per take.
    pub range_low: Option<String>,
    pub range_high: Option<String>,
    pub breaks_per_take: Option<f64>,
    /// Face (medians over the takes with face data).
    pub mouth_open_median: Option<f64>,
    pub brow_raise_vs_pitch_r: Option<f64>,
    pub mouth_open_vs_pitch_r: Option<f64>,
    pub head_pitch_vs_pitch_r: Option<f64>,
    /// Voice measures (medians over the takes analyzed; absent before phase 2 or `vcoach analyze`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpps_db: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spr_db: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub h1_h2_db: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub f1_hz: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vtl_cm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub onset_rise_ms: Option<f64>,
    /// Takes whose longest note had vibrato.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vibrato_takes: Option<u32>,
    /// Battery drills: longest sound of the session, seconds (sustain: longest voice; s-z: per
    /// sound), the s/z ratio, the swell, and the vowel space.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held_max_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub s_max_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_max_s: Option<f64>,
    /// Longest /s/ ÷ longest /z/: about 1 is typical; well above 1.4 can mean air leaking through
    /// the folds while they vibrate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub s_z_ratio: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swell_db: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cents_per_10db: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vowel_space_hz2: Option<f64>,
    /// Ear check: median threshold, cents (smaller = finer hearing).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discrimination_cents: Option<f64>,
    /// Interval and melody echoes: median size of the step errors, cents. Unlike `cents_median`
    /// (where the singer started), it does not care where the take started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_error_cents_median: Option<f64>,
    /// Interval and melody echoes: notes sung, of the notes asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes_kept: Option<u32>,
    /// Interval and melody echoes: median error of the first note against the note heard, cents,
    /// and the takes whose first note was beyond tolerance (those are misses).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_cents_median: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_off_takes: Option<u32>,
    /// Listening quizzes: questions answered and the share answered right, %.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub questions: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right_pct: Option<f64>,
    /// Ratings (means over the rated takes).
    pub effort_mean: Option<f64>,
    pub ease_mean: Option<f64>,
    pub rated_takes: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DrillTrend {
    pub drill_id: String,
    pub points: Vec<TrendPoint>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TrendPoint {
    pub date: String,
    pub session_id: String,
    pub takes: u32,
    pub hit_pct: Option<f64>,
    pub abs_cents_median: Option<f64>,
    pub notes_hit_pct: Option<f64>,
    pub range_high: Option<String>,
    pub breaks_per_take: Option<f64>,
    pub ease_mean: Option<f64>,
    /// Echoes: median step error, cents (see `DrillStats::step_error_cents_median`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_error_cents_median: Option<f64>,
    /// Quizzes: answers right, %.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right_pct: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CueStats {
    /// Cue type in effect ("result", "external", ...), or "none".
    pub cue_type: String,
    pub takes: u32,
    pub hit_pct: Option<f64>,
    pub clicked_mean: Option<f64>,
    pub clicked_ratings: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BestCue {
    pub cue_type: String,
    pub cue_id: Option<String>,
    pub text: String,
    pub clicked_mean: f64,
    pub clicked_ratings: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DayLoad {
    pub date: String,
    pub sessions: u32,
    pub takes: u32,
    pub phonation_s: f64,
}

/// Builds the digest of the sessions in the period ending at `now_s` (seconds since 1970).
/// `generated_at` is written as given. `skipped`: folders that could not be read.
pub fn build(
    all: &[Loaded],
    since: &Since,
    now_s: i64,
    generated_at: &str,
    skipped: &[(PathBuf, String)],
) -> Digest {
    let in_period: Vec<&Loaded> = all.iter().filter(|s| since.includes(s, now_s)).collect();
    let mut notes = Vec::new();
    if !skipped.is_empty() {
        notes.push(format!(
            "{} session folder(s) could not be read and are left out: {}.",
            skipped.len(),
            skipped
                .iter()
                .map(|(p, e)| format!("{} ({e})", p.file_name().unwrap_or_default().to_string_lossy()))
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    if in_period.is_empty() {
        match all.last() {
            Some(last) => notes.push(format!(
                "No sessions in this period; the last one was on {} (id {}).",
                local_date(&last.session.started_at),
                last.session.session_id
            )),
            None => notes.push("No sessions recorded yet.".into()),
        }
    } else if in_period.len() < RELIABLE_SESSIONS {
        notes.push(format!(
            "Only {} in this period: trends are not reliable yet (need {RELIABLE_SESSIONS}).",
            plural(in_period.len() as u32, "session")
        ));
    }

    let latest = in_period.last().map(|s| session_digest(s));
    // Bands: the latest session of the period against every earlier session.
    let bands = in_period
        .last()
        .and_then(|l| all.iter().position(|s| std::ptr::eq(s, *l)))
        .map(|i| crate::bands::check(&all[..=i]))
        .unwrap_or_default();
    if let Some(l) = in_period.last() {
        let s = &l.session;
        if s.ended_at.is_none() {
            notes.push("The latest session has no end time (still running, or the app stopped).".into());
        }
        if s.devices.input.as_ref().is_some_and(|d| d.bluetooth) {
            notes.push("The latest session used a Bluetooth mic: narrowband, pitch only.".into());
        }
        if let Some(p) = s.setup.input_processing.as_ref().filter(|p| !p.is_empty()) {
            notes.push(format!(
                "The latest session's mic input had {} on it: loudness, onsets and tone measures are unreliable.",
                p.join(", ")
            ));
        }
        if s.setup.room_steady == Some(false) {
            notes.push("The room was not quiet during the latest noise check.".into());
        }
        let face = s.takes.iter().any(|t| t.summary.face_found_pct.is_some());
        if face && s.setup.neutral_face.is_none() {
            notes.push("No neutral face was recorded in the latest session: face values are raw.".into());
        }
    }

    let days = day_loads(&in_period);
    if let Some(n) = phonation_spike(&days) {
        notes.push(n);
    }

    let all_takes = in_period.iter().map(|s| s.session.takes.len()).sum::<usize>() as u32;
    // Results leave out sing-along takes where the mic heard the speakers.
    let takes: Vec<&TakeSummary> =
        in_period.iter().flat_map(|s| &s.session.takes).filter(|t| reliable(t)).collect();
    Digest {
        digest_version: DIGEST_VERSION,
        period: since.describe(),
        generated_at: generated_at.to_string(),
        sessions: in_period.len() as u32,
        practice_days: days.len() as u32,
        takes: all_takes,
        phonation_s: round(in_period.iter().map(|s| s.session.phonation_seconds).sum(), 1),
        trends_reliable: in_period.len() >= RELIABLE_SESSIONS,
        latest,
        trends: trends(&in_period),
        cues: cue_stats(&takes),
        conditions: crate::conditions::compare(&takes),
        best_cue: best_cue(&takes),
        days,
        notes,
        bands,
        voice_map: None,
        voice_type: None,
        ear: None,
        experiments: Vec::new(),
        art: None,
        gain_drift: None,
    }
}

fn session_digest(l: &Loaded) -> SessionDigest {
    let s = &l.session;
    let minutes = s
        .ended_at
        .as_ref()
        .and_then(|e| e.parse::<jiff::Timestamp>().ok())
        .map(|e| round((e.as_second() - l.start_s) as f64 / 60.0, 1));
    let out = s.devices.output.as_ref();
    SessionDigest {
        session_id: s.session_id.clone(),
        folder: l.folder.clone(),
        started_at: s.started_at.clone(),
        minutes,
        plan_id: s.plan_id.clone(),
        style: crate::styles::or_default(s.style.as_deref()).id.clone(),
        input: s.devices.input.as_ref().map(|d| d.name.clone()),
        output: out.map(|d| d.name.clone()),
        output_latency_ms: out.map(|d| d.measured_latency_ms.unwrap_or(d.reported_latency_ms)),
        noise_floor_dbfs: s.setup.noise_floor_dbfs,
        room_steady: s.setup.room_steady,
        neutral_face_recorded: s.setup.neutral_face_recorded == Some(true),
        neutral_face_saved_at: s.setup.neutral_face_saved_at.clone(),
        takes: s.takes.len() as u32,
        phonation_s: round(s.phonation_seconds, 1),
        drills: per_drill(&s.takes),
    }
}

/// Stats per drill, in the order first done.
fn per_drill(takes: &[TakeSummary]) -> Vec<DrillStats> {
    let mut order: Vec<&str> = Vec::new();
    for t in takes {
        if !order.contains(&t.drill_id.as_str()) {
            order.push(&t.drill_id);
        }
    }
    order
        .into_iter()
        .map(|d| drill_stats(d, &takes.iter().filter(|t| t.drill_id == d).collect::<Vec<_>>()))
        .collect()
}

/// Sung echoes, judged on the steps between their notes rather than on where they started.
const ECHO_DRILLS: [&str; 3] = ["interval-echo", "interval-sing", "melody-echo"];

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// A take whose results can be trusted: not a sing-along take where the mic heard the speakers.
pub fn reliable(t: &TakeSummary) -> bool {
    t.summary.echo_leak != Some(true)
}

pub fn drill_stats(drill_id: &str, all: &[&TakeSummary]) -> DrillStats {
    let kept: Vec<&TakeSummary> = all.iter().copied().filter(|t| reliable(t)).collect();
    let takes = kept.as_slice();
    let mut d = DrillStats {
        drill_id: drill_id.to_string(),
        takes: all.len() as u32,
        left_out: (all.len() - takes.len()) as u32,
        ..Default::default()
    };
    for t in takes {
        match t.summary.outcome.as_str() {
            "hit" => d.hit += 1,
            "miss" => d.miss += 1,
            "no-steady-note" => d.no_steady_note += 1,
            "silent" => d.silent += 1,
            _ => d.checks += 1,
        }
        if !d.feedback_levels.contains(&t.feedback_level) {
            d.feedback_levels.push(t.feedback_level.clone());
        }
    }
    let sung = d.takes - d.left_out - d.silent - d.checks;
    d.hit_pct = (sung > 0).then(|| round(100.0 * f64::from(d.hit) / f64::from(sung), 0));
    d.tolerance_first = takes.first().map(|t| t.summary.tolerance_cents);
    d.tolerance_last = takes.last().map(|t| t.summary.tolerance_cents);
    let m = |f: fn(&TakeSummary) -> Option<f64>| median(takes.iter().filter_map(|t| f(t)).collect());
    d.cents_median = m(|t| t.summary.cents_error).map(|v| round(v, 0));
    d.abs_cents_median = if drill_id == "pitch-match" {
        m(|t| t.summary.cents_error.map(f64::abs))
    } else {
        m(|t| t.summary.median_abs_cents)
    }
    .map(|v| round(v, 0));
    d.steadiness_median = m(|t| t.summary.steadiness_cents).map(|v| round(v, 0));
    d.scoops = takes.iter().filter(|t| t.summary.onset_cents.is_some_and(|c| c < SCOOP_CENTS)).count() as u32;
    if drill_id == "pitch-match" {
        d.searched = takes
            .iter()
            .filter(|t| {
                t.summary.outcome == "hit"
                    && t.summary.notes > 1
                    && t.summary.within_tolerance_pct.is_some_and(|p| p < 100.0)
            })
            .count() as u32;
    }
    let expected: Vec<u32> = takes.iter().filter_map(|t| t.summary.notes_expected).collect();
    if !expected.is_empty() {
        d.notes_expected = Some(expected.iter().sum());
        d.notes_hit = Some(takes.iter().filter_map(|t| t.summary.notes_hit).sum());
    }
    let steps: Vec<f64> = takes.iter().filter_map(|t| t.summary.interval_error_cents.map(f64::abs)).collect();
    // The drone is judged against the drone itself, so where it is sung does count there.
    if ECHO_DRILLS.contains(&drill_id) && !steps.is_empty() {
        d.step_error_cents_median = median(steps).map(|v| round(v, 0));
        d.notes_kept = Some(takes.iter().filter_map(|t| t.summary.notes_kept).sum());
        let starts: Vec<(f64, f64)> = takes
            .iter()
            .filter_map(|t| t.summary.start_cents.map(|c| (c, t.summary.tolerance_cents)))
            .collect();
        if !starts.is_empty() {
            d.start_cents_median = median(starts.iter().map(|s| s.0).collect()).map(|v| round(v, 0));
            d.start_off_takes = Some(starts.iter().filter(|(c, tol)| c.abs() > *tol).count() as u32);
        }
    }
    if crate::ear::QUIZ_DRILLS.contains(&drill_id) {
        let answers: Vec<bool> = takes.iter().flat_map(|t| t.items.iter().map(|i| i.right)).collect();
        if !answers.is_empty() {
            d.questions = Some(answers.len() as u32);
            let right = answers.iter().filter(|r| **r).count();
            d.right_pct = Some(round(100.0 * right as f64 / answers.len() as f64, 0));
        }
    }
    let lows: Vec<f64> = takes.iter().filter_map(|t| t.summary.range_low_midi).collect();
    let highs: Vec<f64> = takes.iter().filter_map(|t| t.summary.range_high_midi).collect();
    d.range_low = lows.iter().copied().reduce(f64::min).map(note_name);
    d.range_high = highs.iter().copied().reduce(f64::max).map(note_name);
    let breaks: Vec<u32> = takes.iter().filter_map(|t| t.summary.breaks).collect();
    if !breaks.is_empty() {
        d.breaks_per_take = Some(round(f64::from(breaks.iter().sum::<u32>()) / breaks.len() as f64, 1));
    }
    d.mouth_open_median = m(|t| t.summary.mouth_open_median).map(|v| round(v, 2));
    d.brow_raise_vs_pitch_r = m(|t| t.summary.brow_raise_vs_pitch_r).map(|v| round(v, 2));
    d.mouth_open_vs_pitch_r = m(|t| t.summary.mouth_open_vs_pitch_r).map(|v| round(v, 2));
    d.head_pitch_vs_pitch_r = m(|t| t.summary.head_pitch_vs_pitch_r).map(|v| round(v, 2));
    d.cpps_db = m(|t| t.summary.cpps_db).map(|v| round(v, 1));
    d.spr_db = m(|t| t.summary.spr_db).map(|v| round(v, 1));
    d.h1_h2_db = m(|t| t.summary.h1_h2_db).map(|v| round(v, 1));
    d.f1_hz = m(|t| t.summary.f1_hz).map(|v| round(v, 0));
    d.vtl_cm = m(|t| t.summary.vtl_cm).map(|v| round(v, 1));
    d.onset_rise_ms = m(|t| t.summary.onset_rise_ms).map(|v| round(v, 0));
    let longest = |sound: Option<&str>| {
        takes
            .iter()
            .filter(|t| sound.is_none_or(|s| t.summary.sound.as_deref() == Some(s)))
            .filter_map(|t| t.summary.held_s)
            .reduce(f64::max)
    };
    if takes.iter().any(|t| t.summary.sound.is_some()) {
        d.s_max_s = longest(Some("s"));
        d.z_max_s = longest(Some("z"));
        if let (Some(s), Some(z)) = (d.s_max_s, d.z_max_s)
            && z > 0.0
        {
            d.s_z_ratio = Some(round(s / z, 2));
        }
    } else {
        d.held_max_s = longest(None);
    }
    d.swell_db = m(|t| t.summary.swell_db).map(|v| round(v, 1));
    d.cents_per_10db = m(|t| t.summary.cents_per_10db).map(|v| round(v, 0));
    d.vowel_space_hz2 = m(|t| t.summary.vowel_space_hz2).map(|v| round(v, -3));
    d.discrimination_cents = m(|t| t.summary.discrimination_cents).map(|v| round(v, 1));
    if d.cpps_db.is_some() {
        d.vibrato_takes = Some(takes.iter().filter(|t| t.summary.vibrato_rate_hz.is_some()).count() as u32);
    }
    let rated: Vec<_> = takes.iter().filter_map(|t| t.ratings).filter(|r| !r.is_empty()).collect();
    d.rated_takes = rated.len() as u32;
    d.effort_mean = mean(rated.iter().filter_map(|r| r.effort).map(f64::from).collect()).map(|v| round(v, 1));
    d.ease_mean = mean(rated.iter().filter_map(|r| r.ease).map(f64::from).collect()).map(|v| round(v, 1));
    d
}

fn trends(sessions: &[&Loaded]) -> Vec<DrillTrend> {
    let mut out: Vec<DrillTrend> = Vec::new();
    for l in sessions {
        for d in per_drill(&l.session.takes) {
            let point = TrendPoint {
                date: local_date(&l.session.started_at).to_string(),
                session_id: l.session.session_id.clone(),
                takes: d.takes,
                hit_pct: d.hit_pct,
                abs_cents_median: d.abs_cents_median,
                notes_hit_pct: d
                    .notes_expected
                    .filter(|&e| e > 0)
                    .map(|e| round(100.0 * f64::from(d.notes_hit.unwrap_or(0)) / f64::from(e), 0)),
                range_high: d.range_high.clone(),
                breaks_per_take: d.breaks_per_take,
                ease_mean: d.ease_mean,
                step_error_cents_median: d.step_error_cents_median,
                right_pct: d.right_pct,
            };
            match out.iter_mut().find(|t| t.drill_id == d.drill_id) {
                Some(t) => t.points.push(point),
                None => out.push(DrillTrend { drill_id: d.drill_id, points: vec![point] }),
            }
        }
    }
    for t in &mut out {
        let extra = t.points.len().saturating_sub(TREND_POINTS);
        t.points.drain(..extra);
    }
    out
}

fn cue_stats(takes: &[&TakeSummary]) -> Vec<CueStats> {
    let mut out: Vec<CueStats> = Vec::new();
    let mut clicked: Vec<Vec<f64>> = Vec::new();
    let mut hits: Vec<(u32, u32)> = Vec::new();
    for t in takes {
        let kind = t.cue_in_effect.as_ref().map_or("none", |c| c.kind.as_str());
        let i = match out.iter().position(|c| c.cue_type == kind) {
            Some(i) => i,
            None => {
                out.push(CueStats {
                    cue_type: kind.to_string(),
                    takes: 0,
                    hit_pct: None,
                    clicked_mean: None,
                    clicked_ratings: 0,
                });
                clicked.push(Vec::new());
                hits.push((0, 0));
                out.len() - 1
            }
        };
        out[i].takes += 1;
        if is_scored(&t.summary.outcome) {
            hits[i].1 += 1;
            hits[i].0 += u32::from(t.summary.outcome == "hit");
        }
        if let Some(c) = t.ratings.and_then(|r| r.cue_clicked) {
            clicked[i].push(f64::from(c));
        }
    }
    for ((c, k), (h, n)) in out.iter_mut().zip(clicked).zip(hits) {
        c.hit_pct = (n > 0).then(|| round(100.0 * f64::from(h) / f64::from(n), 0));
        c.clicked_ratings = k.len() as u32;
        c.clicked_mean = mean(k).map(|v| round(v, 1));
    }
    out.sort_by(|a, b| b.takes.cmp(&a.takes).then_with(|| a.cue_type.cmp(&b.cue_type)));
    out
}

fn best_cue(takes: &[&TakeSummary]) -> Option<BestCue> {
    // Catalog cues by id; result tips change every take, so they are not compared.
    let mut by_id: Vec<(&crate::schema::Cue, Vec<f64>)> = Vec::new();
    for t in takes {
        let (Some(cue), Some(c)) = (t.cue_in_effect.as_ref(), t.ratings.and_then(|r| r.cue_clicked)) else {
            continue;
        };
        let Some(id) = cue.id.as_ref() else { continue };
        match by_id.iter_mut().find(|(k, _)| k.id.as_ref() == Some(id)) {
            Some((_, v)) => v.push(f64::from(c)),
            None => by_id.push((cue, vec![f64::from(c)])),
        }
    }
    by_id
        .into_iter()
        .filter(|(_, v)| v.len() >= 2)
        .map(|(c, v)| (c, mean(v.clone()).unwrap_or(0.0), v.len()))
        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.2.cmp(&b.2)))
        .map(|(c, m, n)| BestCue {
            cue_type: c.kind.clone(),
            cue_id: c.id.clone(),
            text: c.text.clone(),
            clicked_mean: round(m, 1),
            clicked_ratings: n as u32,
        })
}

fn day_loads(sessions: &[&Loaded]) -> Vec<DayLoad> {
    let mut out: Vec<DayLoad> = Vec::new();
    for l in sessions {
        let date = local_date(&l.session.started_at);
        let i = match out.iter().position(|d| d.date == date) {
            Some(i) => i,
            None => {
                out.push(DayLoad { date: date.to_string(), sessions: 0, takes: 0, phonation_s: 0.0 });
                out.len() - 1
            }
        };
        out[i].sessions += 1;
        out[i].takes += l.session.takes.len() as u32;
        out[i].phonation_s = round(out[i].phonation_s + l.session.phonation_seconds, 1);
    }
    out
}

/// A day with more than twice the usual voice use (and over 10 minutes), worth a rest check.
fn phonation_spike(days: &[DayLoad]) -> Option<String> {
    if days.len() < 3 {
        return None;
    }
    let usual = median(days.iter().map(|d| d.phonation_s).collect())?;
    let top = days.iter().max_by(|a, b| a.phonation_s.total_cmp(&b.phonation_s))?;
    (top.phonation_s > 600.0 && top.phonation_s > 2.0 * usual).then(|| {
        format!(
            "Voice use on {} was {:.1} min, over twice the usual {:.1} min a day.",
            top.date,
            top.phonation_s / 60.0,
            usual / 60.0
        )
    })
}

/// The digest as plain text.
/// Adds the voice map, built from the take files under `root`, over the sessions of the period or
/// of the last `map::MAP_DAYS` days, whichever reaches further back.
pub fn with_map(mut d: Digest, root: &Path, all: &[Loaded], since: &Since, now_s: i64) -> Digest {
    let window = Since::Seconds(crate::map::MAP_DAYS * 86_400);
    let sessions: Vec<&Loaded> =
        all.iter().filter(|s| since.includes(s, now_s) || window.includes(s, now_s)).collect();
    d.gain_drift =
        all.iter().rfind(|s| since.includes(s, now_s)).and_then(|l| crate::gain::check_session(root, l));
    if d.gain_drift.as_ref().is_some_and(|g| g.flagged) {
        let g = d.gain_drift.as_ref().expect("checked");
        d.notes.push(format!(
            "The mic level seems to adjust itself: in the latest session the room level between takes spread {:.0} dB and fell after louder takes (r = {:.2}). Loudness and breath measures are unreliable; look for auto gain on the input.",
            g.floor_spread_db, g.r
        ));
    }
    d.voice_map = crate::map::build(root, &sessions);
    d.voice_type = d.voice_map.as_ref().and_then(|m| {
        crate::voicetype::estimate(&crate::voicetype::Evidence::from_map(m), sessions.len() as u32)
    });
    d
}

/// Adds the ear section: ear takes of the period (take files under `root` for quiz sets and drone
/// degrees) and the items due on `today` over all sessions.
pub fn with_ear(
    mut d: Digest,
    root: &Path,
    all: &[Loaded],
    since: &Since,
    now_s: i64,
    today: jiff::civil::Date,
) -> Digest {
    let period: Vec<&Loaded> = all.iter().filter(|s| since.includes(s, now_s)).collect();
    d.ear = crate::ear::digest(root, &period, all, today);
    d
}

/// Adds the expression, imitation and contrast section for the period (reads imitation take files).
pub fn with_art(mut d: Digest, root: &Path, all: &[Loaded], since: &Since, now_s: i64) -> Digest {
    let period: Vec<&Loaded> = all.iter().filter(|s| since.includes(s, now_s)).collect();
    d.art = crate::art::digest(root, &period);
    d
}

/// Adds every started experiment's result (all sessions count, not only the period's: an
/// experiment's days are its own span).
pub fn with_experiments(mut d: Digest, root: &Path, all: &[Loaded], today: jiff::civil::Date) -> Digest {
    d.experiments = crate::experiment::analyze_all(root, all, today);
    d
}

/// What `vcoach problems` reports.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProblemReport {
    pub period: String,
    pub sessions: u32,
    /// The style of the newest session in the period (the default without one).
    pub style: String,
    pub problems: Vec<crate::problems::Problem>,
}

/// The problems of the period's sessions, judged by the newest session's style, with the voice
/// map over at least the last 30 days and the noise bands of the newest session.
pub fn problems(root: &Path, all: &[Loaded], since: &Since, now_s: i64) -> ProblemReport {
    let in_period: Vec<&Loaded> = all.iter().filter(|s| since.includes(s, now_s)).collect();
    let window = Since::Seconds(crate::map::MAP_DAYS * 86_400);
    let map_sessions: Vec<&Loaded> =
        all.iter().filter(|s| since.includes(s, now_s) || window.includes(s, now_s)).collect();
    let map = crate::map::build(root, &map_sessions);
    let bands = in_period
        .last()
        .and_then(|l| all.iter().position(|s| std::ptr::eq(s, *l)))
        .map(|i| crate::bands::check(&all[..=i]))
        .unwrap_or_default();
    let style = crate::styles::or_default(in_period.last().and_then(|l| l.session.style.as_deref()));
    let problems = crate::problems::find(&crate::problems::Input {
        root,
        sessions: &in_period,
        map: map.as_ref(),
        bands: &bands,
        style,
    });
    ProblemReport {
        period: since.describe(),
        sessions: in_period.len() as u32,
        style: style.id.clone(),
        problems,
    }
}

pub fn render_problems(r: &ProblemReport) -> String {
    crate::problems::render(
        &r.problems,
        &r.period,
        r.sessions as usize,
        crate::styles::or_default(Some(&r.style)),
    )
}

pub fn render(d: &Digest) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "Vocal Coach digest, {}", d.period);
    let _ = writeln!(
        o,
        "{} on {}, {}, voiced {:.1} min.",
        plural(d.sessions, "session"),
        plural(d.practice_days, "day"),
        plural(d.takes, "take"),
        d.phonation_s / 60.0
    );
    for n in &d.notes {
        let _ = writeln!(o, "Note: {n}");
    }
    if let Some(l) = &d.latest {
        o.push('\n');
        render_latest(&mut o, l);
    }
    if let Some(b) = crate::bands::render(&d.bands) {
        let _ = writeln!(o, "\n{b}");
    }
    if let Some(m) = &d.voice_map {
        let _ = writeln!(o, "\n{}", crate::map::render(m));
    }
    if let Some(v) = &d.voice_type {
        let _ = writeln!(o, "{}", crate::voicetype::render(v));
    }
    if let Some(e) = &d.ear {
        let _ = write!(o, "\n{}", crate::ear::render_digest(e));
    }
    if let Some(a) = &d.art {
        let _ = write!(o, "\n{}", crate::art::render(a));
    }
    if !d.experiments.is_empty() {
        let _ = writeln!(o, "\nExperiments:");
        for x in &d.experiments {
            let _ = write!(o, "{}", crate::experiment::render(x));
        }
    }
    if !d.trends.is_empty() {
        let _ = writeln!(o, "\nBy session, oldest first:");
        for t in &d.trends {
            render_trend(&mut o, t);
        }
    }
    if !d.cues.is_empty() {
        let _ = writeln!(o, "\nCue in effect, over the period:");
        for c in &d.cues {
            let mut line = format!("- {}: {}", c.cue_type, plural(c.takes, "take"));
            if let Some(h) = c.hit_pct {
                let _ = write!(line, ", {h:.0}% hit");
            }
            if let Some(m) = c.clicked_mean {
                let _ = write!(line, ", helped {m:.1}/10 ({} ratings)", c.clicked_ratings);
            }
            let _ = writeln!(o, "{line}");
        }
        if let Some(b) = &d.best_cue {
            let _ = writeln!(
                o,
                "Best-rated cue: \"{}\" ({}, {:.1}/10 over {} rated takes).",
                clip(&b.text, 90),
                b.cue_type,
                b.clicked_mean,
                b.clicked_ratings
            );
        }
    }
    if let Some(c) = crate::conditions::render(&d.conditions) {
        let _ = writeln!(o, "\n{c}");
    }
    if !d.days.is_empty() {
        let days: Vec<String> =
            d.days.iter().map(|x| format!("{} {:.1}", &x.date[5..], x.phonation_s / 60.0)).collect();
        let _ = writeln!(o, "\nVoiced minutes per day: {}.", days.join(", "));
    }
    if let Some(l) = &d.latest {
        let _ =
            writeln!(o, "Details: vcoach session show {}; files in sessions/{}/.", l.session_id, l.folder);
    }
    o
}

fn render_latest(o: &mut String, l: &SessionDigest) {
    let when = l.started_at.get(..16).unwrap_or(&l.started_at).replace('T', " ");
    let length = l.minutes.map_or("not closed".to_string(), |m| format!("{m:.0} min"));
    let plan = l.plan_id.as_deref().unwrap_or("none");
    let _ = writeln!(
        o,
        "Latest session: {when}, {length}, {}, plan {plan}, style {} (id {}).",
        plural(l.takes, "take"),
        l.style,
        l.session_id
    );
    let mut setup = Vec::new();
    if let Some(i) = &l.input {
        setup.push(format!("mic {i}"));
    }
    if let Some(out) = &l.output {
        let lat = l.output_latency_ms.map(|v| format!(" ({v:.0} ms)")).unwrap_or_default();
        setup.push(format!("output {out}{lat}"));
    }
    if let Some(f) = l.noise_floor_dbfs {
        let quiet = match l.room_steady {
            Some(false) => ", room not steady",
            _ => "",
        };
        setup.push(format!("noise floor {f:.0} dBFS{quiet}"));
    }
    setup.push(match (&l.neutral_face_saved_at, l.neutral_face_recorded) {
        (_, true) => "neutral face recorded".into(),
        (Some(at), false) => format!("neutral face reused from {}", at.get(..10).unwrap_or(at)),
        (None, false) => "no neutral face".into(),
    });
    let _ = writeln!(o, "Setup: {}.", setup.join("; "));
    for d in &l.drills {
        let _ = writeln!(o, "- {}", drill_line(d));
    }
}

/// Whether a take outcome counts as sung and scored (hit or miss) in hit rates.
fn is_scored(outcome: &str) -> bool {
    matches!(outcome, "hit" | "miss" | "no-steady-note")
}

fn drill_line(d: &DrillStats) -> String {
    let only_checks = d.checks > 0 && d.hit + d.miss + d.no_steady_note + d.silent == 0;
    // Listening takes have nothing to give feedback on, so their feedback level says nothing.
    let mut parts = vec![if only_checks {
        format!("{}: {}", d.drill_id, plural(d.takes, "take"))
    } else {
        format!("{}: {} ({})", d.drill_id, plural(d.takes, "take"), d.feedback_levels.join(", "))
    }];
    let mut outcome = if only_checks { String::new() } else { format!("{} hit, {} miss", d.hit, d.miss) };
    if d.no_steady_note > 0 {
        let _ = write!(outcome, ", {} no steady note", d.no_steady_note);
    }
    if d.silent > 0 {
        let _ = write!(outcome, ", {} silent", d.silent);
    }
    if d.checks > 0 {
        let sep = if outcome.is_empty() { "" } else { ", " };
        let _ = write!(outcome, "{sep}{}", plural(d.checks, "check"));
    }
    if d.left_out > 0 {
        let _ = write!(outcome, ", {} left out (the mic heard the speakers)", d.left_out);
    }
    parts.push(outcome);
    if let (Some(q), Some(r)) = (d.questions, d.right_pct) {
        parts.push(format!("{r:.0}% right over {}", plural(q, "question")));
    }
    if let Some(step) = d.step_error_cents_median {
        // Echoes are judged on their steps: where the take started is reported, but not as an error.
        if let (Some(k), Some(e)) = (d.notes_kept, d.notes_expected) {
            parts.push(format!("notes sung {k}/{e}"));
        }
        parts.push(format!("steps off by a median {step:.0} cents"));
        // The first note counts when it is beyond tolerance (the take began on another note).
        if let (Some(c), Some(off)) = (d.start_cents_median, d.start_off_takes) {
            let way = if c < 0.0 { "flat" } else { "sharp" };
            let first = if c.abs() >= 0.5 {
                format!("a median {:.0} cents {way}", c.abs())
            } else {
                "centred".into()
            };
            parts.push(format!("first note {first}, too far from the note heard in {off} of {}", d.takes));
        } else if let Some(c) = d.cents_median.filter(|c| c.abs() >= 0.5) {
            let way = if c < 0.0 { "flat" } else { "sharp" };
            parts.push(format!("started a median {:.0} cents {way}", c.abs()));
        }
    } else if let (Some(h), Some(e)) = (d.notes_hit, d.notes_expected) {
        parts.push(format!("notes in tune {h}/{e}"));
    }
    let echo = d.step_error_cents_median.is_some();
    if d.range_high.is_some() {
        let range = format!(
            "range {}–{}",
            d.range_low.as_deref().unwrap_or("?"),
            d.range_high.as_deref().unwrap_or("?")
        );
        parts.push(range);
        if let Some(b) = d.breaks_per_take {
            parts.push(format!("{b:.1} breaks per take"));
        }
    } else {
        if let Some(c) = d.cents_median.filter(|_| !echo) {
            let dir = if c < -0.5 {
                "flat"
            } else if c > 0.5 {
                "sharp"
            } else {
                "centred"
            };
            parts.push(format!("typical error {c:+.0} cents ({dir})"));
        }
        if let Some(s) = d.steadiness_median {
            parts.push(format!("steadiness {s:.0} cents"));
        }
        if d.scoops > 0 {
            parts.push(format!("{} scooped", d.scoops));
        }
        if d.searched > 0 {
            parts.push(format!("{} found the note after trying others", d.searched));
        }
    }
    if let (Some(a), Some(b)) = (d.tolerance_first, d.tolerance_last)
        && !only_checks
    {
        parts.push(if a == b { format!("tolerance {a:.0}") } else { format!("tolerance {a:.0}→{b:.0}") });
    }
    let mut face = Vec::new();
    if let Some(m) = d.mouth_open_median {
        face.push(format!("mouth {m:.2}"));
    }
    for (name, r) in [
        ("brows", d.brow_raise_vs_pitch_r),
        ("mouth", d.mouth_open_vs_pitch_r),
        ("chin", d.head_pitch_vs_pitch_r),
    ] {
        if let Some(r) = r {
            face.push(format!("{name}~pitch r {r:+.2}"));
        }
    }
    if !face.is_empty() {
        parts.push(format!("face: {}", face.join(", ")));
    }
    if let Some(h) = d.held_max_s {
        parts.push(format!("longest {h:.1} s"));
    }
    if d.s_max_s.is_some() || d.z_max_s.is_some() {
        let f = |v: Option<f64>| v.map_or("–".to_string(), |v| format!("{v:.1} s"));
        let ratio = d.s_z_ratio.map_or(String::new(), |r| format!(", s/z {r:.2}"));
        parts.push(format!("longest s {}, z {}{ratio}", f(d.s_max_s), f(d.z_max_s)));
    }
    if let Some(sw) = d.swell_db {
        let drift = d.cents_per_10db.map_or(String::new(), |c| format!(", pitch {c:+.0} cents per 10 dB"));
        parts.push(format!("swell {sw:.0} dB{drift}"));
    }
    if let Some(c) = d.discrimination_cents {
        parts.push(format!("hears differences of {c:.0} cents"));
    }
    if let Some(a) = d.vowel_space_hz2 {
        parts.push(format!("vowel space {:.0}k Hz²", a / 1000.0));
    }
    let mut voice = Vec::new();
    if let Some(v) = d.cpps_db {
        voice.push(format!("CPPS {v:.1} dB"));
    }
    if let Some(v) = d.spr_db {
        voice.push(format!("SPR {v:.0} dB"));
    }
    if let Some(v) = d.h1_h2_db {
        voice.push(format!("H1–H2 {v:+.0} dB"));
    }
    if let Some(v) = d.f1_hz {
        voice.push(format!("F1 {v:.0} Hz"));
    }
    if let Some(v) = d.onset_rise_ms {
        voice.push(format!("onset rise {v:.0} ms"));
    }
    if let Some(n) = d.vibrato_takes.filter(|n| *n > 0) {
        voice.push(format!("vibrato in {}", plural(n, "take")));
    }
    if !voice.is_empty() {
        parts.push(format!("voice: {}", voice.join(", ")));
    }
    if d.rated_takes > 0 {
        let f = |v: Option<f64>| v.map_or("–".to_string(), |v| format!("{v:.1}"));
        parts.push(format!("effort {} ease {} ({} rated)", f(d.effort_mean), f(d.ease_mean), d.rated_takes));
    }
    parts.join("; ")
}

fn render_trend(o: &mut String, t: &DrillTrend) {
    let series = |f: &dyn Fn(&TrendPoint) -> Option<String>| -> Option<String> {
        let v: Vec<String> = t.points.iter().map(|p| f(p).unwrap_or_else(|| "–".into())).collect();
        v.iter().any(|x| x != "–").then(|| v.join(", "))
    };
    let mut parts = vec![format!(
        "{}: {} ({})",
        t.drill_id,
        plural(t.points.len() as u32, "session"),
        t.points.iter().map(|p| &p.date[5..]).collect::<Vec<_>>().join(", ")
    )];
    // Echoes are judged on their steps, not on where they started (see `drill_line`).
    let echo = t.points.iter().any(|p| p.step_error_cents_median.is_some());
    for (label, f) in [
        ("hit %", &(|p: &TrendPoint| p.hit_pct.map(|v| format!("{v:.0}"))) as &dyn Fn(&TrendPoint) -> _),
        ("right %", &|p: &TrendPoint| p.right_pct.map(|v| format!("{v:.0}"))),
        ("median step error cents", &|p: &TrendPoint| p.step_error_cents_median.map(|v| format!("{v:.0}"))),
        ("median |error| cents", &|p: &TrendPoint| {
            p.abs_cents_median.filter(|_| !echo).map(|v| format!("{v:.0}"))
        }),
        ("notes in tune %", &|p: &TrendPoint| p.notes_hit_pct.filter(|_| !echo).map(|v| format!("{v:.0}"))),
        ("top note", &|p: &TrendPoint| p.range_high.clone()),
        ("breaks per take", &|p: &TrendPoint| p.breaks_per_take.map(|v| format!("{v:.1}"))),
        ("ease", &|p: &TrendPoint| p.ease_mean.map(|v| format!("{v:.1}"))),
    ] {
        if let Some(s) = series(f) {
            parts.push(format!("{label} {s}"));
        }
    }
    let _ = writeln!(o, "- {}", parts.join("; "));
}

/// One session in full, take by take (`vcoach session show`).
pub fn render_session(l: &Loaded) -> String {
    let d = session_digest(l);
    let mut o = String::new();
    render_latest(&mut o, &d);
    let o = o.replacen("Latest session:", "Session:", 1);
    let mut o = o;
    let _ = writeln!(o, "Folder: sessions/{}/ (take files under takes/).", l.folder);
    let _ =
        writeln!(o, "\nTakes (index, drill, target, outcome, error, steadiness, cue in effect, ratings):");
    for t in &l.session.takes {
        let m = &t.summary;
        let mut parts = vec![
            format!("{:>3}", t.index),
            t.drill_id.clone(),
            m.target_note.clone().unwrap_or_else(|| "–".into()),
            m.outcome.clone(),
        ];
        if let (Some(h), Some(e)) = (m.notes_hit, m.notes_expected) {
            parts.push(format!("{h}/{e} notes"));
        }
        if let Some(hi) = m.range_high_midi {
            let lo = m.range_low_midi.map(note_name).unwrap_or_else(|| "?".into());
            parts.push(format!("{lo}–{}", note_name(hi)));
        }
        if let Some(b) = m.breaks.filter(|&b| b > 0) {
            parts.push(if b == 1 { "1 break".into() } else { format!("{b} breaks") });
        }
        if let Some(c) = m.cents_error {
            parts.push(format!("{c:+.0}c"));
        }
        if let Some(s) = m.steadiness_cents {
            parts.push(format!("steady {s:.0}c"));
        }
        if m.onset_cents.is_some_and(|c| c < SCOOP_CENTS) {
            parts.push("scooped".into());
        }
        if t.feedback_level != "live" {
            parts.push(t.feedback_level.clone());
        }
        if let Some(c) = &t.cue_in_effect {
            parts.push(format!("{} \"{}\"", c.kind, clip(&c.text, 50)));
        }
        if let Some(r) = t.ratings.filter(|r| !r.is_empty()) {
            let f = |v: Option<u8>| v.map_or("–".to_string(), |v| v.to_string());
            parts.push(format!("effort {} ease {} clicked {}", f(r.effort), f(r.ease), f(r.cue_clicked)));
        }
        let _ = writeln!(o, "{}", parts.join("  "));
    }
    o
}

fn plural(n: u32, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") }
}

/// The current time: seconds since 1970, and RFC 3339 with the local offset.
pub fn now() -> (i64, String) {
    let z = jiff::ZonedDateTime::now();
    (z.timestamp().as_second(), z.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string())
}

/// The local date of an RFC 3339 time (its first ten characters).
fn local_date(rfc3339: &str) -> &str {
    rfc3339.get(..10).unwrap_or(rfc3339)
}

/// Note name of a fractional MIDI number, rounded to the nearest note.
fn note_name(midi: f64) -> String {
    let rounded = midi.round() as i32;
    vc_core::Note::from_midi(rounded).map_or_else(|| format!("MIDI {rounded}"), |n| n.to_string())
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 })
}

fn mean(v: Vec<f64>) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

fn round(x: f64, decimals: i32) -> f64 {
    let r = crate::schema::round(x, decimals);
    if r == 0.0 { 0.0 } else { r }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn since_takes_spans_and_dates() {
        assert_eq!(Since::parse("7d"), Ok(Since::Seconds(7 * 86_400)));
        assert_eq!(Since::parse("2w"), Ok(Since::Seconds(14 * 86_400)));
        assert_eq!(Since::parse("36h"), Ok(Since::Seconds(36 * 3600)));
        assert_eq!(Since::parse("2026-12-01"), Ok(Since::Date("2026-12-01".into())));
        for bad in ["", "7", "d", "-3d", "0d", "7y", "2026-13-01", "seven days"] {
            assert!(Since::parse(bad).is_err(), "{bad:?}");
        }
        assert_eq!(Since::Seconds(7 * 86_400).describe(), "last 7 days");
        assert_eq!(Since::Seconds(14 * 86_400).describe(), "last 2 weeks");
        assert_eq!(Since::Seconds(36 * 3600).describe(), "last 36 hours");
    }

    #[test]
    fn note_names_and_medians() {
        assert_eq!(note_name(57.12), "A3");
        assert_eq!(note_name(60.6), "C#4");
        assert_eq!(median(vec![3.0, 1.0, 2.0, 10.0]), Some(2.5));
        assert_eq!(clip("abcdef", 4), "abc…");
    }

    /// A pitch-matching take as logged: `cents_error` of the scored note, `median_abs_cents` over
    /// every held note in the window.
    fn pitch_take(
        outcome: &str,
        cents_error: f64,
        notes: u32,
        median_abs: f64,
        within_pct: f64,
    ) -> TakeSummary {
        serde_json::from_value(serde_json::json!({
            "index": 1, "drill_id": "pitch-match", "file": "takes/001_pitch-match.json",
            "frames_csv": null, "audio_flac": null, "started_s": 0.0, "ended_s": 5.0,
            "feedback_level": "live", "cue": null,
            "summary": {
                "outcome": outcome, "target_note": "G3", "target_hz": 196.0, "cents_error": cents_error,
                "tolerance_cents": 50.0, "notes": notes, "median_abs_cents": median_abs,
                "within_tolerance_pct": within_pct, "steadiness_cents": 7.0, "onset_cents": null,
                "phonation_s": 3.0
            },
            "ratings": null
        }))
        .expect("a valid take summary")
    }

    /// An echo or quiz take as logged, with its step error and items.
    fn ear_take(
        drill_id: &str,
        outcome: &str,
        offset: f64,
        step: f64,
        items: serde_json::Value,
    ) -> TakeSummary {
        serde_json::from_value(serde_json::json!({
            "index": 1, "drill_id": drill_id, "file": "takes/001.json",
            "frames_csv": null, "audio_flac": null, "started_s": 0.0, "ended_s": 5.0,
            "feedback_level": "after-take", "cue": null,
            "summary": {
                "outcome": outcome, "target_note": "G3", "target_hz": 196.0, "cents_error": offset,
                "tolerance_cents": 50.0, "notes": 2, "median_abs_cents": offset.abs(),
                "within_tolerance_pct": 0.0, "steadiness_cents": 7.0, "onset_cents": null,
                "phonation_s": 1.5, "notes_expected": 2, "notes_hit": 0,
                "interval_error_cents": step, "notes_kept": 2, "contour_ok": true, "start_cents": offset
            },
            "items": items,
            "ratings": null
        }))
        .expect("a valid take summary")
    }

    #[test]
    fn echoes_are_judged_on_their_steps_and_quizzes_on_their_answers() {
        let item = |i: &str, right: bool| serde_json::json!([{"item": i, "right": right}]);
        let echoes = [
            ear_take("interval-echo", "hit", -62.0, 4.0, item("interval-echo:M2:up", true)),
            ear_take("interval-echo", "hit", -58.0, -45.0, item("interval-echo:P5:up", true)),
            ear_take("interval-echo", "hit", -60.0, 2.0, item("interval-echo:M3:down", true)),
        ];
        let d = drill_stats("interval-echo", &echoes.iter().collect::<Vec<_>>());
        assert_eq!((d.step_error_cents_median, d.notes_kept), (Some(4.0), Some(6)));
        let line = drill_line(&d);
        assert!(line.contains("steps off by a median 4 cents"), "{line}");
        assert!(
            line.contains("first note a median 60 cents flat, too far from the note heard in 3 of 3"),
            "{line}"
        );
        assert!(!line.contains("typical error") && !line.contains("notes in tune"), "{line}");

        // The drone is judged against the drone: its tuning stays an error.
        let drone = [ear_take("drone", "hit", -20.0, 3.0, item("drone:3", true))];
        let line = drill_line(&drill_stats("drone", &drone.iter().collect::<Vec<_>>()));
        assert!(line.contains("typical error -20 cents") && !line.contains("steps off"), "{line}");

        let answers = serde_json::json!([
            {"item": "interval-names:P5", "right": true}, {"item": "interval-names:M2", "right": true},
            {"item": "interval-names:m3", "right": false}, {"item": "interval-names:M3", "right": true}
        ]);
        let quiz = [ear_take("interval-names", "done", 0.0, 0.0, answers)];
        let line = drill_line(&drill_stats("interval-names", &quiz.iter().collect::<Vec<_>>()));
        assert!(line.starts_with("interval-names: 1 take; 1 check; 75% right over 4 questions"), "{line}");
    }

    #[test]
    fn pitch_matching_error_is_the_scored_note_and_searching_is_counted() {
        // The user's first session: hits after sliding up through other notes (2026-11-29).
        let takes = [
            pitch_take("hit", -28.0, 4, 756.1, 25.0),
            pitch_take("hit", -10.2, 2, 72.6, 50.0),
            pitch_take("hit", 16.0, 1, 16.0, 100.0),
            pitch_take("miss", -353.5, 4, 353.5, 25.0),
        ];
        let refs: Vec<&TakeSummary> = takes.iter().collect();
        let d = drill_stats("pitch-match", &refs);
        // |errors| 28, 10.2, 16, 353.5 → median 22, not the 214 of the per-take medians.
        assert_eq!(d.abs_cents_median, Some(22.0));
        // Two hits came after other notes; the miss is not "found".
        assert_eq!(d.searched, 2);
    }

    #[test]
    fn sing_along_takes_where_the_mic_heard_the_speakers_are_left_out() {
        let mut leaked = pitch_take("hit", 0.0, 1, 0.0, 100.0);
        leaked.summary.echo_leak = Some(true);
        let mut clean = pitch_take("miss", -80.0, 1, 80.0, 0.0);
        clean.summary.echo_leak = Some(false);
        let plain = pitch_take("hit", 10.0, 1, 10.0, 100.0);
        let d = drill_stats("pitch-match", &[&leaked, &clean, &plain]);
        assert_eq!((d.takes, d.left_out, d.hit, d.miss, d.hit_pct), (3, 1, 1, 1, Some(50.0)));
        assert_eq!(d.abs_cents_median, Some(45.0));
        assert!(drill_line(&d).contains("1 left out (the mic heard the speakers)"), "{}", drill_line(&d));
        assert!(!reliable(&leaked) && reliable(&clean) && reliable(&plain));
    }

    #[test]
    fn ear_checks_are_counted_as_checks_not_silent_takes() {
        // The battery run of 2026-11-29 printed three ear checks as "0 hit, 0 miss, 3 silent".
        let check = |outcome: &str| -> TakeSummary {
            serde_json::from_value(serde_json::json!({
                "index": 1, "drill_id": "pitch-discrimination", "file": "takes/021_pitch-discrimination.json",
                "frames_csv": null, "audio_flac": null, "started_s": 0.0, "ended_s": 90.0,
                "feedback_level": "after-take", "cue": null,
                "summary": {
                    "outcome": outcome, "target_note": null, "target_hz": null, "cents_error": null,
                    "tolerance_cents": 0.0, "notes": 26, "median_abs_cents": null,
                    "within_tolerance_pct": 80.8, "steadiness_cents": null, "onset_cents": null,
                    "phonation_s": 0.0, "discrimination_cents": 13.2
                },
                "ratings": null
            }))
            .expect("a valid take summary")
        };
        let takes = [check("done"), check("done"), check("stopped")];
        let refs: Vec<&TakeSummary> = takes.iter().collect();
        let d = drill_stats("pitch-discrimination", &refs);
        assert_eq!((d.silent, d.checks, d.hit_pct), (0, 3, None));
        let line = drill_line(&d);
        assert!(line.contains("3 checks"), "{line}");
        assert!(!line.contains("silent") && !line.contains("hit") && !line.contains("tolerance"), "{line}");
    }
}
