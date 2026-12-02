//! Schema v1 of the session files (documented in `docs/schema/v1.md`).
//!
//! Conventions:
//! - Times inside a session are seconds since capture started (`*_s`), the clock every frame uses.
//! - Wall-clock times are RFC 3339 with the local offset.
//! - Missing values are written as `null`, never left out, so readers see every key.
//! - Pitch is given as note name, Hz and fractional MIDI where useful; errors are in cents
//!   (positive = sharp).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const SCHEMA_VERSION: u32 = 1;

/// `session.json`: one app run. Rewritten after every take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub schema_version: u32,
    pub session_id: String,
    pub started_at: String,
    /// `null` while the session is running (or if the app did not close cleanly).
    pub ended_at: Option<String>,
    pub app_version: String,
    pub devices: Devices,
    pub setup: Setup,
    /// Plan the session followed, if any.
    pub plan_id: Option<String>,
    /// Singing style the session was sung in (`data/styles.toml` id; absent in older sessions,
    /// which count as the default, pop).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    pub takes: Vec<TakeSummary>,
    /// Seconds with a voiced pitch during takes.
    pub phonation_seconds: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Devices {
    pub input: Option<InputDevice>,
    pub output: Option<OutputDevice>,
    /// Camera (phase 1, milestone M4); `null` without one.
    pub camera: Option<Camera>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputDevice {
    pub name: String,
    /// PipeWire node name: stable, use it to compare sessions.
    pub node: String,
    pub sample_rate: u32,
    /// Bluetooth headset mics are narrowband: pitch only, no tone measures.
    pub bluetooth: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputDevice {
    pub name: String,
    pub node: String,
    pub bluetooth: bool,
    /// Delay reported by the audio system. Too low for Bluetooth (P1-09).
    pub reported_latency_ms: f64,
    /// Delay measured with the click test, if run.
    pub measured_latency_ms: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub name: String,
    pub resolution: [u32; 2],
    pub fps: f64,
}

/// Room and mic setup, from the latest measurement in the session.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Setup {
    /// Room noise after hum removal, dBFS.
    pub noise_floor_dbfs: Option<f64>,
    /// Level below which frames count as unvoiced, dBFS.
    pub gate_dbfs: Option<f64>,
    /// False when the room was not quiet while measuring.
    pub room_steady: Option<bool>,
    /// Mains hum that was removed, Hz.
    pub hum_hz: Option<f64>,
    /// System mic volume (fraction; 0.5 = 50%).
    pub mic_volume: Option<f64>,
    /// Loudest peaks in the last level check, dBFS.
    pub loud_peak_dbfs: Option<f64>,
    /// True once a neutral (relaxed) face was recorded this session.
    pub neutral_face_recorded: Option<bool>,
    /// The recorded neutral face: face metric name → value (see `docs/schema/v1.md`). Face measures
    /// in the session are relative to it.
    #[serde(default)]
    pub neutral_face: Option<BTreeMap<String, f64>>,
    /// Set when `neutral_face` was not recorded in this session but reused from an earlier one:
    /// when that one was recorded (RFC 3339).
    #[serde(default)]
    pub neutral_face_saved_at: Option<String>,
    /// Processing found on the mic input before the app sees it ("echo-cancel",
    /// "noise-suppression", "auto-gain"); absent when none was found or not checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_processing: Option<Vec<String>>,
    /// The echo canceller (sing-along), when it ran: its latest state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo_canceller: Option<EchoCancellerRecord>,
}

/// The echo canceller's state as last seen in a session.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EchoCancellerRecord {
    /// It removes at least 6 dB of the playback.
    pub converged: bool,
    /// How much of the playback it removes while only the playback sounds, dB.
    pub echo_reduction_db: Option<f64>,
    /// Delay from the speakers to the mic, ms.
    pub delay_ms: Option<f64>,
}

/// One take as listed in `session.json`; details are in its own file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TakeSummary {
    /// From 1, in session order.
    pub index: u32,
    pub drill_id: String,
    /// Detail file, relative to the session folder.
    pub file: String,
    /// Frame CSV and audio, relative to the session folder (`null` if not written).
    pub frames_csv: Option<String>,
    pub audio_flac: Option<String>,
    /// Face frames (`null` without camera or face tracking).
    #[serde(default)]
    pub face_csv: Option<String>,
    pub started_s: f64,
    pub ended_s: f64,
    /// "live" (pitch line visible) or "after-take" (blind).
    pub feedback_level: String,
    pub cue: Option<Cue>,
    /// The cue the singer was trying during this take: a catalog cue picked before it, or (for
    /// `result` tips) the sentence shown after the previous take. `null` for a first take with
    /// result tips.
    #[serde(default)]
    pub cue_in_effect: Option<Cue>,
    pub summary: TakeMetrics,
    /// Block of the session's plan (`plan_id`) this take belonged to, from 1; `null` outside a plan.
    #[serde(default)]
    pub plan_block: Option<u32>,
    /// The plan block was a probe: the problem it tests and the arm ("plain" or "helped").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<ProbeRecord>,
    /// The plan block belonged to a personal experiment: its id and the day's condition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experiment: Option<ExperimentTag>,
    /// "Imagine first": seconds of silent imagining between the reference and the turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imagine_s: Option<f64>,
    /// Contrast takes (phase 4): the pair of ways sung (`pressed-breathy`, …) and this take's way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub way: Option<String>,
    /// The physical condition the take was sung under (`straw`, `cork`, `lying-down`,
    /// `hand-on-belly`, `candle`, or `none` when a plan said so); absent for plain takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    /// Ear takes (phase 5): every item practised and whether it was right, for spaced repetition
    /// (`vcoach ear`). One entry per attempt, so an item can appear more than once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ItemResult>,
    /// The singer's ratings; `null` when none were given.
    pub ratings: Option<Ratings>,
}

/// One attempt at an item in an ear take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ItemResult {
    /// The item, in the drill's own terms: `P5 up` (interval drills), `length 4` (melody echo),
    /// `degree 3` (drone), or a quiz answer (`m3`, `minor`, `5`).
    pub item: String,
    pub right: bool,
}

/// The experiment a take belonged to, and the condition it ran under.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExperimentTag {
    pub id: String,
    pub condition: String,
}

/// The probe a take belonged to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProbeRecord {
    pub problem: String,
    pub arm: String,
}

/// A cue: the after-take sentence, or a catalog cue (`data/cues/*.toml`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    /// "result" for the built-in after-take sentence; catalog cues: "literal", "external",
    /// "imagery", "analogy", "self-model".
    #[serde(rename = "type")]
    pub kind: String,
    pub id: Option<String>,
    pub text: String,
}

/// The numbers a coach reads first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TakeMetrics {
    /// "hit", "miss", "no-steady-note" or "silent".
    pub outcome: String,
    pub target_note: Option<String>,
    pub target_hz: Option<f64>,
    /// Scored note against the target, cents.
    pub cents_error: Option<f64>,
    pub tolerance_cents: f64,
    /// Held notes found in the singing window.
    pub notes: u32,
    pub median_abs_cents: Option<f64>,
    pub within_tolerance_pct: Option<f64>,
    /// Pitch spread of the scored note (standard deviation, cents).
    pub steadiness_cents: Option<f64>,
    /// Offset in the first 150 ms of voicing, cents (strongly negative = scooped).
    pub onset_cents: Option<f64>,
    /// Seconds with a voiced pitch in the singing window.
    pub phonation_s: f64,
    /// Share of camera frames in the singing window with a face, %; `null` without face tracking.
    #[serde(default)]
    pub face_found_pct: Option<f64>,
    /// Median mouth opening while voiced in the singing window (see `face_baseline`).
    #[serde(default)]
    pub mouth_open_median: Option<f64>,
    /// Correlation (Pearson r, −1…1) of brow raise with sung pitch while voiced in the singing
    /// window; `null` when there is too little data or the pitch hardly moved.
    #[serde(default)]
    pub brow_raise_vs_pitch_r: Option<f64>,
    /// As `brow_raise_vs_pitch_r`, for mouth opening.
    #[serde(default)]
    pub mouth_open_vs_pitch_r: Option<f64>,
    /// As `brow_raise_vs_pitch_r`, for head pitch (positive r: the chin lifts as the pitch rises).
    #[serde(default)]
    pub head_pitch_vs_pitch_r: Option<f64>,
    /// Scale takes: notes in the pattern, and how many were sung within tolerance.
    #[serde(default)]
    pub notes_expected: Option<u32>,
    #[serde(default)]
    pub notes_hit: Option<u32>,
    /// Siren takes: lowest and highest pitch reached (MIDI, fractional).
    #[serde(default)]
    pub range_low_midi: Option<f64>,
    #[serde(default)]
    pub range_high_midi: Option<f64>,
    /// Siren takes: register flips and cut-outs found.
    #[serde(default)]
    pub breaks: Option<u32>,
    /// Voice measures of the take (phase 2, from its audio; absent in older takes until
    /// `vcoach analyze` fills them): medians over the sung frames. See [`VoiceRecord`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpps_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spr_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h1_h2_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub f1_hz: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub f2_hz: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vtl_cm: Option<f64>,
    /// Vibrato of the longest held note (absent: no note long enough, or a straight tone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vibrato_rate_hz: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vibrato_extent_cents: Option<f64>,
    /// Onset of the first held note: rise time, ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub onset_rise_ms: Option<f64>,
    /// Loudness trend over the longest held note, dB per second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness_slope_db_per_s: Option<f64>,
    /// Battery drills: longest stretch of sound, seconds (sustain: voice; hiss: above the room).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_s: Option<f64>,
    /// Hiss takes: "s" or "z".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    /// Messa di voce: the smaller of the rise and the fall, dB; pitch change per 10 dB louder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swell_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cents_per_10db: Option<f64>,
    /// Vowel ladder: area of the vowel polygon in the F1–F2 plane, Hz² (from the voice analysis).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vowel_space_hz2: Option<f64>,
    /// Pitch discrimination check: the smallest difference heard about 71% of the time, cents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discrimination_cents: Option<f64>,
    /// Interval and melody takes: median step error (cents), notes sung, and whether every step
    /// went the right way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_error_cents: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes_kept: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contour_ok: Option<bool>,
    /// Interval and melody takes: the first sung note against the first asked one, cents. Beyond
    /// the tolerance the take is a miss, whatever the steps (it began on another note).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_cents: Option<f64>,
    /// Drone takes: the mic heard the drone, so the tuning cannot be trusted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drone_leak: Option<bool>,
    /// Sing-along takes (the reference played during the turn): the mic heard the reference while
    /// it played alone, so the take is left out of the results.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo_leak: Option<bool>,
    /// Phrase takes (expression): loudness range of the phrase (5th to 95th percentile), dB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamic_range_db: Option<f64>,
    /// Phrase takes: median delay from the start of a long note to its vibrato, seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vibrato_onset_s: Option<f64>,
    /// Median level of the voiced sung frames, dBFS (as the mic heard it: compare within a session).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness_dbfs: Option<f64>,
    /// Imitate takes: how closely the take follows the reference once lined up, 0–100.
    /// (`cents_error` is the key offset: the whole take against the reference.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub similarity: Option<f64>,
}

/// Per-take ratings by the singer, each 0–10 or `null` when skipped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ratings {
    /// How hard the take felt (0 = no effort, 10 = maximum).
    pub effort: Option<u8>,
    /// How free and easy it felt (0 = stuck, 10 = effortless).
    pub ease: Option<u8>,
    /// How much the cue in effect during this take helped (0 = not at all, 10 = it clicked).
    pub cue_clicked: Option<u8>,
}

impl Ratings {
    pub fn is_empty(&self) -> bool {
        self.effort.is_none() && self.ease.is_none() && self.cue_clicked.is_none()
    }
}

/// `takes/NNN_<drill>.json`: everything about one take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TakeDetail {
    pub schema_version: u32,
    pub session_id: String,
    pub index: u32,
    pub drill_id: String,
    /// Drill parameters in effect.
    pub params: serde_json::Value,
    pub timing: TakeTiming,
    pub target: Option<Pitch>,
    pub tolerance_cents: f64,
    pub outcome: String,
    /// The note that was scored (the longest held note).
    pub scored_note: Option<NoteRecord>,
    pub notes: Vec<NoteRecord>,
    pub glides: Vec<GlideRecord>,
    pub cue: Option<Cue>,
    /// As in the summary.
    #[serde(default)]
    pub cue_in_effect: Option<Cue>,
    /// The tolerance moved after this take (staged ladder), cents.
    pub tolerance_changed_to: Option<f64>,
    /// Scale takes: every note of the pattern with the held note matched to it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pattern_notes: Vec<PatternNoteRecord>,
    /// Siren takes: range, target and breaks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub siren: Option<SirenRecord>,
    /// What the face values are measured from: "neutral" (changes from the neutral face recorded
    /// earlier in the session), "raw" (none was recorded yet), or `null` (no face data).
    #[serde(default)]
    pub face_baseline: Option<String>,
    /// Battery drills: what was measured (exactly one is set for those drills).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sustain: Option<SustainRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hiss: Option<HissRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vowels: Option<VowelsRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub messa: Option<MessaRecord>,
    /// Pitch discrimination check (`pitch-discrimination` takes): every trial and the threshold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discrimination: Option<DiscriminationRecord>,
    /// Interval and melody takes (phase 5): what was asked and every step between the notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub melody: Option<MelodyRecord>,
    /// Drone takes: the drone, the leak check and every degree against the drone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drone: Option<DroneRecord>,
    /// Listening quiz takes (`interval-names`, `chord-quality`, `scale-degrees`): every question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiz: Option<QuizRecord>,
    /// Voice measures from the take's audio (phase 2). Absent in older takes until `vcoach analyze`
    /// fills it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<VoiceRecord>,
    /// Free phrase takes (phase 4): what was asked and how long and wide the line was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phrase: Option<PhraseRecord>,
    /// How the phrase was shaped (phase 4; [`crate::expression`]): notes with their vibrato,
    /// slides, loudness shape and timing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<ExpressionRecord>,
    /// Imitate takes (phase 4): the reference and how the take compared, section by section.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imitation: Option<ImitationRecord>,
}

/// An imitate take against its reference.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImitationRecord {
    pub reference_id: String,
    pub reference_name: String,
    /// The part of the reference played, seconds from its start.
    pub section: [f64; 2],
    /// Take minus reference: the whole take in cents, and loudness in dB.
    pub key_offset_cents: f64,
    pub level_offset_db: f64,
    /// Take length over reference length (1.2: 20% slower).
    pub tempo: f64,
    /// 0–100.
    pub similarity: f64,
    /// The biggest differences in words, as shown on the result card.
    pub differences: Vec<String>,
    pub sections: Vec<ImitationSectionRecord>,
}

/// One note (or window) of the reference and the take's version of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImitationSectionRecord {
    /// Seconds from the reference's first voice, and from the take's.
    pub ref_start_s: f64,
    pub ref_end_s: f64,
    pub take_start_s: f64,
    pub take_end_s: f64,
    /// The reference note; absent for a window of a glide.
    pub ref_pitch: Option<Pitch>,
    /// After the key and level offsets.
    pub pitch_cents: Option<f64>,
    pub loudness_db: Option<f64>,
    pub tempo: f64,
}

/// The expression of a sung phrase.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExpressionRecord {
    /// Bumped when the analysis changes, so `vcoach analyze` redoes older takes.
    pub analysis_version: u32,
    /// From the first voiced frame to the last, seconds.
    pub span_s: f64,
    pub notes: Vec<ExpressionNoteRecord>,
    pub slides: SlidesRecord,
    /// Absent with under a second of voice.
    pub loudness: Option<LoudnessCurveRecord>,
    pub timing: PhraseTimingRecord,
}

/// One held note of a phrase.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExpressionNoteRecord {
    /// Session clock, seconds.
    pub start_s: f64,
    pub dur_s: f64,
    pub pitch: Pitch,
    /// First note after a break: where the voice started against the note, cents.
    pub onset_cents: Option<f64>,
    /// Long enough (0.8 s) to judge vibrato.
    pub long: bool,
    /// Long notes with vibrato: when it reached most of its size, its rate and size.
    pub vibrato: Option<NoteVibratoRecord>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoteVibratoRecord {
    /// Seconds from the start of the note.
    pub onset_s: f64,
    pub rate_hz: f64,
    pub extent_cents: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlidesRecord {
    /// Transitions between notes without a break.
    pub count: u32,
    /// Their median speed (semitones per second) and length (seconds).
    pub median_speed: Option<f64>,
    pub median_s: Option<f64>,
    /// Notes entered from more than 60 cents below.
    pub scoops: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoudnessCurveRecord {
    /// 5th to 95th percentile of the smoothed level of voiced frames, dB.
    pub range_db: f64,
    /// Where the loudest moment falls, 0 (start) to 1 (end).
    pub peak_at: f64,
    /// Rise from the start to the peak and fall from the peak to the end, dB per second.
    pub rise_db_per_s: f64,
    pub fall_db_per_s: f64,
    /// Rises and falls of at least 3 dB.
    pub swells: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhraseTimingRecord {
    pub median_note_s: Option<f64>,
    pub longest_note_s: Option<f64>,
    /// Unvoiced stretches of 0.15 s or more inside the phrase (breaths, rests).
    pub gaps: u32,
    pub median_gap_s: Option<f64>,
    /// Share of the phrase that is voiced, 0–1.
    pub voiced_share: f64,
}

/// A free phrase take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhraseRecord {
    /// The line the plan asked for, if it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// From the first voiced frame to the last, seconds.
    pub span_s: f64,
    /// Seconds with a pitch.
    pub voiced_s: f64,
    /// Range of the voiced pitch (5th to 95th percentile), when there was voice.
    pub low: Option<Pitch>,
    pub high: Option<Pitch>,
}

/// An interval or melody take: the notes asked (as `pattern_notes`, matched after allowing for
/// where the singer started) and the steps between them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MelodyRecord {
    /// What was asked, for example "perfect fifth up" or "melody of 5 notes".
    pub label: String,
    /// Notes of the reference that were played (all for an echo, the first when the interval was
    /// named instead).
    pub heard: u32,
    pub note_s: f64,
    /// Median offset of the sung notes from the asked ones, cents: where the singer started.
    pub offset_cents: Option<f64>,
    /// The first sung note against the first asked one, cents (absent in takes before 2026-12-02).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_cents: Option<f64>,
    /// Median of the step errors, cents.
    pub interval_error_cents: Option<f64>,
    pub notes_kept: u32,
    pub notes_expected: u32,
    /// Every judged step went the right way.
    pub contour_ok: bool,
    pub steps: Vec<MelodyStepRecord>,
}

/// A drone take: the pattern is also in `pattern_notes` and `melody`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DroneRecord {
    pub tonic: Pitch,
    /// The mic heard the drone in the gap before the turn: leave the take out of tuning results.
    pub leak: bool,
    pub degrees: Vec<DroneDegreeRecord>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DroneDegreeRecord {
    /// Major-scale degree, 1–8 (8 = the octave).
    pub degree: i32,
    /// Against equal temperament, cents (`null`: not sung).
    pub et_cents: Option<f64>,
    /// Against the pure (just) interval over the drone, cents.
    pub just_cents: Option<f64>,
}

/// One step between two consecutive asked notes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MelodyStepRecord {
    /// Pattern note numbers of the step (from 1).
    pub from: u32,
    pub to: u32,
    /// Asked step, semitones (negative = down).
    pub expected_semitones: f64,
    /// Sung step, cents; `null` when either note was not sung.
    pub sung_cents: Option<f64>,
    /// Sung minus asked, cents (negative: the second note came out too low).
    pub error_cents: Option<f64>,
    pub contour_ok: Option<bool>,
    pub hit: bool,
}

/// A listening quiz: each trial plays a stimulus and the singer picks its name from the answers
/// offered. The answer set grows when the last eight trials on it were at least 80% right and
/// shrinks below 50%.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuizRecord {
    /// `interval-names`, `chord-quality` or `scale-degrees`.
    pub family: String,
    /// Answers offered when the quiz ended, in the order they were added.
    pub final_set: Vec<String>,
    pub trials: Vec<QuizTrial>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuizTrial {
    /// What was played, in short form: `P5`, `minor`, `5`.
    pub asked: String,
    pub answered: String,
    /// Answers offered for this trial.
    pub set: Vec<String>,
    /// Lowest note of the stimulus (interval: first note; chord: root; degrees: tonic), MIDI.
    pub base_midi: i32,
    pub correct: bool,
}

/// A pitch discrimination check: two tones per trial, "was the second higher or lower?", with a
/// 2-down/1-up staircase from 100 cents.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiscriminationRecord {
    /// Geometric mean of the last six reversals, cents (`null` if stopped before four reversals).
    pub threshold_cents: Option<f64>,
    /// Differences at which the staircase turned, cents.
    pub reversals: Vec<f64>,
    pub trials: Vec<DiscriminationTrial>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiscriminationTrial {
    pub base_midi: f64,
    pub cents: f64,
    pub second_higher: bool,
    pub answered_higher: bool,
}

/// A sustain or longest-note take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SustainRecord {
    /// Longest stretch of voice (breaks under 0.15 s bridged), seconds.
    pub held_s: f64,
    /// Hold asked for (`null`: as long as is comfortable).
    pub min_s: Option<f64>,
}

/// An /s/ or /z/ take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HissRecord {
    pub sound: String,
    /// Longest stretch above the threshold, seconds.
    pub longest_s: f64,
    /// Room level in the gap before the turn, and the threshold (10 dB above), dBFS.
    pub floor_dbfs: f64,
    pub threshold_dbfs: f64,
}

/// A vowel ladder take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VowelsRecord {
    /// Share of the vowel windows that was voiced, 0–1.
    pub voiced_share: f64,
    pub windows: Vec<VowelWindowRecord>,
}

/// Where one vowel was due (from the first sound of the turn), seconds on the session clock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VowelWindowRecord {
    /// "i", "e", "a", "o" or "u".
    pub vowel: String,
    pub start_s: f64,
    pub end_s: f64,
    /// Median mouth opening in the window (relative as `face_baseline` says), when the camera saw
    /// the face.
    #[serde(default)]
    pub mouth_open: Option<f64>,
}

/// A messa di voce take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MessaRecord {
    pub voiced_s: f64,
    /// Loudest smoothed level above the start and above the end, dB.
    pub rise_db: f64,
    pub fall_db: f64,
    /// Where the loudest point fell, 0–1.
    pub peak_at: f64,
    /// RMS distance of the level from a smooth arch, dB.
    pub unevenness_db: f64,
    /// Pitch change per 10 dB louder, cents (negative: flat when loud).
    pub cents_per_10db: Option<f64>,
    pub cents_error: Option<f64>,
}

/// Version of the voice analysis that filled a [`VoiceRecord`]; raised when the measures change,
/// so `vcoach analyze` knows what to redo.
pub const VOICE_ANALYSIS_VERSION: u32 = 1;

/// Median and 10th/90th percentiles of a measure over frames.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spread {
    pub median: f64,
    pub p10: f64,
    pub p90: f64,
}

/// Voice measures of one take, from its audio (`docs/schema/v1.md`, "voice").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceRecord {
    pub analysis_version: u32,
    /// Voiced 10 ms frames in the scored window.
    pub voiced_frames: u32,
    /// Over every voiced frame of the scored window.
    pub cpps_db: Option<Spread>,
    /// Over the held parts of notes (not glides).
    pub spr_db: Option<Spread>,
    pub h1_h2_db: Option<Spread>,
    /// Over the held parts of notes sung at 350 Hz or lower.
    pub f1_hz: Option<Spread>,
    pub f2_hz: Option<Spread>,
    pub f3_hz: Option<Spread>,
    pub vtl_cm: Option<Spread>,
    /// One entry per held note of the take, in order.
    pub notes: Vec<NoteVoice>,
    /// Vowel ladder takes: formants per vowel window, and the vowel space.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vowels: Vec<VowelVoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vowel_space_hz2: Option<f64>,
}

/// Formants of one vowel of a vowel ladder (medians over its window).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VowelVoice {
    pub vowel: String,
    pub f1_hz: Option<f64>,
    pub f2_hz: Option<f64>,
    pub f3_hz: Option<f64>,
}

/// Voice measures of one held note.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoteVoice {
    /// The note's held part, seconds on the session clock (as in `notes`).
    pub start_s: f64,
    pub end_s: f64,
    pub cpps_db: Option<f64>,
    pub spr_db: Option<f64>,
    pub h1_h2_db: Option<f64>,
    pub f1_hz: Option<f64>,
    pub f2_hz: Option<f64>,
    pub vtl_cm: Option<f64>,
    /// `null` when the note is under 0.6 s; `"straight"` or `"vibrato"` otherwise.
    pub tone: Option<String>,
    pub vibrato: Option<VibratoRecord>,
    pub onset: Option<OnsetRecord>,
    pub loudness: Option<LoudnessRecord>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct VibratoRecord {
    pub rate_hz: f64,
    /// Half the peak-to-peak swing.
    pub extent_cents: f64,
    /// 0–1: how periodic the swing is.
    pub regularity: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OnsetRecord {
    /// "hard", "balanced" or "breathy".
    pub kind: String,
    /// Loudness rise from 10% to 90%, ms.
    pub rise_ms: f64,
    /// Sound before the pitch started, ms.
    pub unvoiced_lead_ms: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoudnessRecord {
    pub median_dbfs: f64,
    /// Standard deviation around the straight-line trend, dB.
    pub wobble_db: f64,
    pub slope_db_per_s: f64,
}

/// Stage boundaries, seconds on the session clock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TakeTiming {
    pub take_start_s: f64,
    pub sing_from_s: f64,
    pub sing_to_s: f64,
    pub scored_at_s: f64,
    /// Output delay the turn was shifted by, seconds.
    pub output_delay_s: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pitch {
    pub note: String,
    pub hz: f64,
    pub midi: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoteRecord {
    pub voiced_start_s: f64,
    pub start_s: f64,
    pub end_s: f64,
    pub pitch: Pitch,
    /// Against the take's target, cents.
    pub cents_error: Option<f64>,
    pub steadiness_cents: f64,
    pub drift_cents: f64,
    pub onset_cents: Option<f64>,
}

/// One expected note of a scale take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PatternNoteRecord {
    /// From 1, in the order sung.
    pub index: u32,
    pub target: Pitch,
    /// The held note matched to it (`null`: not sung).
    pub sung: Option<NoteRecord>,
    /// Sung note against this target, cents.
    pub cents_error: Option<f64>,
    /// Within the take's tolerance.
    pub hit: bool,
}

/// A siren take's range, target and breaks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SirenRecord {
    /// Where the reference glide started and its top (the target band).
    pub start: Pitch,
    pub top: Pitch,
    /// Lowest and highest pitch reached (smoothed), `null` when silent.
    pub low_reached: Option<Pitch>,
    pub high_reached: Option<Pitch>,
    /// The top reached the target band.
    pub reached: bool,
    pub breaks: Vec<BreakRecord>,
}

/// A sudden change during a siren.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BreakRecord {
    /// "jump" (the pitch flipped, typically a register change) or "gap" (the voice cut out).
    pub kind: String,
    pub t_s: f64,
    pub from: Pitch,
    pub to: Pitch,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GlideRecord {
    /// "attack", "transition", "release" or "free".
    pub kind: String,
    pub start_s: f64,
    pub end_s: f64,
    pub from_midi: f64,
    pub to_midi: f64,
    pub semitones_per_s: f64,
}

/// One row of the frame CSV (10 ms frames).
#[derive(Clone, Debug, PartialEq)]
pub struct FrameRow {
    /// Milliseconds on the session clock.
    pub t_ms: f64,
    /// "listen", "gap", "sing" or "done".
    pub stage: &'static str,
    pub f0_hz: Option<f64>,
    /// Pitch clarity (0–1).
    pub confidence: f64,
    pub loudness_dbfs: f64,
    pub target_hz: Option<f64>,
}

/// Face metric columns of `face.csv`, in order (the names of `vc_vision::FaceMetrics::named`).
pub const FACE_COLUMNS: [&str; 11] = [
    "mouth_open",
    "lip_width",
    "jaw_drop",
    "eye_open",
    "squint",
    "brow_raise",
    "brow_down",
    "lip_corner_pull",
    "head_yaw_deg",
    "head_pitch_deg",
    "head_roll_deg",
];

/// One camera frame of a take, for `face.csv`.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceRow {
    /// Milliseconds on the session clock (capture time of the frame).
    pub t_ms: f64,
    /// As in the audio CSV: "listen", "gap", "sing" or "done".
    pub stage: &'static str,
    /// Values in [`FACE_COLUMNS`] order; `None` when no face was found in the frame.
    pub values: Option<[f64; 11]>,
}

/// Rounds for the files: enough precision, no noise digits.
pub fn round(x: f64, decimals: i32) -> f64 {
    let p = 10f64.powi(decimals);
    (x * p).round() / p
}
