//! References (P4-04): recordings to imitate. A reference is any kept take (a held note, a scale,
//! a siren, a melody, a phrase) or an imported voice-only recording, with its pitch and loudness
//! track. They replace the self-model takes of P1-24, which are still read from their old folder and
//! listed as references.
//!
//! ```text
//! ~/.local/share/vocal-coach/references/
//!   <id>.json        what it is and where it came from
//!   <id>.flac        the audio (mono)
//!   <id>.track.csv   its pitch and loudness every 10 ms: t_s,midi,db
//! ```

use crate::schema::{Pitch, SCHEMA_VERSION, round};
use crate::self_model::{self, SelfModel};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use vc_dsp::expression::ExprFrame;

/// Folder of the references, in the data folder.
pub const DIR: &str = "references";
/// Longest reference kept or imported, seconds.
pub const MAX_S: f64 = 30.0;

/// Where a reference came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// Kept from one of the singer's takes.
    Take,
    /// Imported from a recording (`vcoach reference add`).
    Import,
    /// A model take from before references (read from `self-models/`).
    SelfModel,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Take => "take",
            Source::Import => "import",
            Source::SelfModel => "self-model",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    pub schema_version: u32,
    /// `<time>_<session id>_<take index>` for a take, `<time>_import` for an import.
    pub id: String,
    /// Shown in lists and on the card.
    pub name: String,
    /// The drill it was sung in; `import` for an imported recording.
    pub drill_id: String,
    pub source: Source,
    /// The main pitch: the held note for a pitch-matching take, otherwise the median of the voice.
    pub pitch: Option<Pitch>,
    /// What the take asked for (the note of a pitch-matching take), if anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Pitch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cents_error: Option<f64>,
    /// Range of the voice (5th and 95th percentile).
    pub low: Option<Pitch>,
    pub high: Option<Pitch>,
    pub duration_s: f64,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take_index: Option<u32>,
    /// Audio file name, in the references folder (the models folder for a self-model).
    pub audio: String,
    /// Track file name, in the references folder; `None` for a self-model (tracked when loaded).
    pub track: Option<String>,
}

pub fn dir(root: &Path) -> PathBuf {
    root.join(DIR)
}

/// A pitch from fractional MIDI.
pub fn pitch(midi: f64) -> Pitch {
    let note = vc_core::Note::from_midi(midi.round() as i32).map_or_else(String::new, |n| n.to_string());
    Pitch { note, hz: round(440.0 * 2f64.powf((midi - 69.0) / 12.0), 2), midi: round(midi, 2) }
}

impl Reference {
    /// A new reference from a take or an import; [`save`] fills in its length, range and track.
    pub fn new(id: String, name: String, drill_id: String, source: Source, created_at: String) -> Self {
        Reference {
            schema_version: SCHEMA_VERSION,
            audio: format!("{id}.flac"),
            track: Some(format!("{id}.track.csv")),
            id,
            name,
            drill_id,
            source,
            pitch: None,
            target: None,
            cents_error: None,
            low: None,
            high: None,
            duration_s: 0.0,
            created_at,
            session_id: None,
            take_index: None,
        }
    }

    /// What a model take from before references reads as.
    fn from_self_model(m: SelfModel) -> Self {
        Reference {
            schema_version: m.schema_version,
            name: format!("Model take {} ({})", m.pitch.note, m.created_at.get(..10).unwrap_or("")),
            id: m.id,
            drill_id: m.drill_id,
            source: Source::SelfModel,
            low: Some(m.pitch.clone()),
            high: Some(m.pitch.clone()),
            pitch: Some(m.pitch),
            target: Some(m.target),
            cents_error: m.cents_error,
            duration_s: m.duration_s,
            created_at: m.created_at,
            session_id: Some(m.session_id),
            take_index: Some(m.take_index),
            audio: m.audio,
            track: None,
        }
    }

    fn folder(&self, root: &Path) -> PathBuf {
        match self.source {
            Source::SelfModel => self_model::dir(root),
            _ => dir(root),
        }
    }

    /// One line for lists: name, drill, range, length, id.
    pub fn describe(&self) -> String {
        let range = match (&self.low, &self.high) {
            (Some(l), Some(h)) if l.note != h.note => format!("{}–{}", l.note, h.note),
            (Some(l), _) => l.note.clone(),
            _ => "no pitch".into(),
        };
        format!(
            "{} — {} ({}), {range}, {:.1} s, {} [{}]",
            self.name,
            self.drill_id,
            self.source.as_str(),
            self.duration_s,
            self.created_at.get(..10).unwrap_or(""),
            self.id
        )
    }
}

/// Saves a reference: its audio, its track (made from the audio) and its description, with the
/// length, range and (unless set) main pitch filled in from the track. Returns what was saved.
pub fn save(root: &Path, r: &Reference, samples: &[f32], sample_rate: u32) -> io::Result<Reference> {
    let frames = vc_dsp::track::track(samples, sample_rate);
    let mut r = r.clone();
    fill_from_track(&mut r, &frames, samples.len() as f64 / f64::from(sample_rate));
    let d = dir(root);
    std::fs::create_dir_all(&d)?;
    let bytes = crate::flac::encode(samples, sample_rate).map_err(io::Error::other)?;
    write_atomic(&d.join(&r.audio), &bytes)?;
    let track = r.track.get_or_insert_with(|| format!("{}.track.csv", r.id)).clone();
    write_atomic(&d.join(track), track_csv(&frames).as_bytes())?;
    let mut json = serde_json::to_vec_pretty(&r).map_err(io::Error::other)?;
    json.push(b'\n');
    write_atomic(&d.join(format!("{}.json", r.id)), &json)?;
    Ok(r)
}

fn fill_from_track(r: &mut Reference, frames: &[ExprFrame], duration_s: f64) {
    let mut v: Vec<f32> = frames.iter().filter_map(|f| f.midi).collect();
    v.sort_by(f32::total_cmp);
    let q = |p: f32| v.get(((v.len().max(1) - 1) as f32 * p).round() as usize).map(|&m| pitch(f64::from(m)));
    r.duration_s = round(duration_s, 3);
    r.low = q(0.05);
    r.high = q(0.95);
    if r.pitch.is_none() {
        r.pitch = q(0.5);
    }
}

/// All readable references, newest first: those in `references/` and the old model takes in
/// `self-models/`. Files that do not parse, have another schema version or lack their audio are left
/// out.
pub fn list(root: &Path) -> Vec<Reference> {
    let mut out: Vec<Reference> = std::fs::read_dir(dir(root))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| serde_json::from_slice::<Reference>(&std::fs::read(p).ok()?).ok())
        .filter(|r| r.schema_version == SCHEMA_VERSION && dir(root).join(&r.audio).is_file())
        .collect();
    out.extend(self_model::list(root).into_iter().map(Reference::from_self_model));
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.id.cmp(&a.id)));
    out
}

/// A reference by id, `latest`, or `latest:<drill id>` (the newest kept from that drill).
pub fn find(root: &Path, spec: &str) -> Option<Reference> {
    let all = list(root);
    match spec.strip_prefix("latest") {
        Some("") => all.into_iter().next(),
        Some(rest) => {
            let drill = rest.strip_prefix(':')?;
            all.into_iter().find(|r| r.drill_id == drill)
        }
        None => all.into_iter().find(|r| r.id == spec),
    }
}

/// The reference's audio as `f32` samples, and its sample rate.
pub fn load_audio(root: &Path, r: &Reference) -> io::Result<(Vec<f32>, u32)> {
    crate::voice::read_flac(&r.folder(root).join(&r.audio))
}

/// The reference's pitch and loudness track (10 ms frames, time from the start of its audio):
/// read from its track file, or made from its audio when it has none (a self-model).
pub fn load_track(root: &Path, r: &Reference) -> io::Result<Vec<ExprFrame>> {
    if let Some(t) = &r.track
        && let Ok(text) = std::fs::read_to_string(r.folder(root).join(t))
    {
        return Ok(read_track_csv(&text));
    }
    let (samples, sr) = load_audio(root, r)?;
    Ok(vc_dsp::track::track(&samples, sr))
}

/// Removes a reference's files.
pub fn delete(root: &Path, r: &Reference) -> io::Result<()> {
    let d = r.folder(root);
    std::fs::remove_file(d.join(&r.audio))?;
    if let Some(t) = &r.track {
        let _ = std::fs::remove_file(d.join(t));
    }
    std::fs::remove_file(d.join(format!("{}.json", r.id)))
}

/// Why an imported recording was refused.
#[derive(Debug)]
pub enum ImportError {
    Read(String),
    TooLong(f64),
    /// Not enough clear single voice: (seconds of voice, share of the loud part with a pitch).
    NotAVoice {
        voiced_s: f32,
        voiced_share: f32,
    },
    Save(io::Error),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImportError::Read(e) => write!(f, "could not read the recording: {e}"),
            ImportError::TooLong(s) => {
                write!(
                    f,
                    "the recording is {s:.0} s long; a reference can be at most {MAX_S:.0} s (cut it first)"
                )
            }
            ImportError::NotAVoice { voiced_s, voiced_share } => write!(
                f,
                "no clear single voice in it ({voiced_s:.1} s with a pitch, {:.0}% of the loud part): a reference must be one voice alone, without instruments or other singers",
                voiced_share * 100.0
            ),
            ImportError::Save(e) => write!(f, "could not save it: {e}"),
        }
    }
}

impl std::error::Error for ImportError {}

/// Imports a WAV recording of one voice as a reference named `name`: mixed down to mono, tracked,
/// and refused when it is not a clear single voice. `now` is the RFC 3339 time and `stamp` the
/// `YYYY-MM-DDTHH-MM-SS` form for the id.
pub fn import_wav(
    root: &Path,
    path: &Path,
    name: &str,
    now: &str,
    stamp: &str,
) -> Result<Reference, ImportError> {
    let mut reader = hound::WavReader::open(path).map_err(|e| ImportError::Read(e.to_string()))?;
    let spec = reader.spec();
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>(),
        hound::SampleFormat::Int => {
            let full = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader.samples::<i32>().map(|s| s.map(|v| v as f32 / full)).collect::<Result<_, _>>()
        }
    }
    .map_err(|e| ImportError::Read(e.to_string()))?;
    let ch = usize::from(spec.channels.max(1));
    let mono: Vec<f32> = raw.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect();
    let secs = mono.len() as f64 / f64::from(spec.sample_rate);
    if secs > MAX_S {
        return Err(ImportError::TooLong(secs));
    }
    let frames = vc_dsp::track::track(&mono, spec.sample_rate);
    let check = vc_dsp::track::voice_check(&mono, spec.sample_rate, &frames);
    if !check.is_voice() {
        return Err(ImportError::NotAVoice { voiced_s: check.voiced_s, voiced_share: check.voiced_share });
    }
    let r =
        Reference::new(format!("{stamp}_import"), name.into(), "import".into(), Source::Import, now.into());
    save(root, &r, &mono, spec.sample_rate).map_err(ImportError::Save)
}

/// The current time as RFC 3339 and as an id stamp (`YYYY-MM-DDTHH-MM-SS`), for
/// [`import_wav`].
pub fn now_stamps() -> (String, String) {
    let now = jiff::ZonedDateTime::now();
    (now.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string(), now.strftime("%Y-%m-%dT%H-%M-%S").to_string())
}

/// The track as CSV: `t_s,midi,db`, `midi` empty when unvoiced.
pub fn track_csv(frames: &[ExprFrame]) -> String {
    let mut s = String::from("t_s,midi,db\n");
    for f in frames {
        let m = f.midi.map_or(String::new(), |m| format!("{m:.3}"));
        s.push_str(&format!("{:.3},{m},{:.1}\n", f.t, f.db));
    }
    s
}

pub fn read_track_csv(text: &str) -> Vec<ExprFrame> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let mut c = line.split(',');
            let t = c.next()?.parse().ok()?;
            let midi = c.next()?.parse().ok();
            let db = c.next()?.parse().ok()?;
            Some(ExprFrame { t, midi, db })
        })
        .collect()
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn root(name: &str) -> PathBuf {
        let r = std::env::temp_dir().join(format!("vc-log-ref-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&r);
        r
    }

    /// A sung-like scale: five notes up, 0.4 s each, harmonics falling 6 dB per octave.
    fn scale(sr: u32) -> Vec<f32> {
        let mut phase = 0.0f32;
        (0..(2.0 * sr as f32) as usize)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let m = 48.0 + [0.0, 2.0, 4.0, 5.0, 7.0][((t / 0.4) as usize).min(4)];
                phase += TAU * 440.0 * 2f32.powf((m - 69.0) / 12.0) / sr as f32;
                0.3 * (1..=10).map(|n| (phase * n as f32).sin() / n as f32).sum::<f32>()
            })
            .collect()
    }

    #[test]
    fn a_kept_scale_round_trips_with_its_track() {
        let root = root("scale");
        let r = Reference::new(
            "2026-12-04T10-00-00_a1b2c3_003".into(),
            "Five-note scale, Dec 4".into(),
            "five-note-scale".into(),
            Source::Take,
            "2026-12-04T10:00:00+01:00".into(),
        );
        let audio = scale(48_000);
        let saved = save(&root, &r, &audio, 48_000).unwrap();
        assert_eq!(
            (saved.low.as_ref().unwrap().note.as_str(), saved.high.as_ref().unwrap().note.as_str()),
            ("C3", "G3")
        );
        assert!((saved.duration_s - 2.0).abs() < 1e-3);
        let back = find(&root, "latest:five-note-scale").unwrap();
        assert_eq!(back, saved);
        assert_eq!(find(&root, "latest").unwrap().id, saved.id);
        assert_eq!(find(&root, &saved.id).unwrap().id, saved.id);
        assert!(find(&root, "latest:siren").is_none());
        let track = load_track(&root, &back).unwrap();
        let at = |t: f64| track.iter().find(|f| (f.t - t).abs() < 0.006).and_then(|f| f.midi).unwrap();
        assert!((at(0.2) - 48.0).abs() < 0.2 && (at(1.8) - 55.0).abs() < 0.2);
        let (samples, sr) = load_audio(&root, &back).unwrap();
        assert_eq!((samples.len(), sr), (audio.len(), 48_000));
        delete(&root, &back).unwrap();
        assert!(list(&root).is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn old_model_takes_are_listed_and_tracked_as_references() {
        let root = root("models");
        let tone: Vec<f32> = (0..48_000)
            .map(|i| {
                let ph = i as f32 * 110.0 * TAU / 48_000.0;
                0.3 * (1..=8).map(|n| (ph * n as f32).sin() / n as f32).sum::<f32>()
            })
            .collect();
        let p = |midi: f64| pitch(midi);
        let m = SelfModel {
            schema_version: SCHEMA_VERSION,
            id: "s1_001".into(),
            drill_id: "pitch-match".into(),
            pitch: p(45.08),
            target: p(45.0),
            cents_error: Some(8.0),
            duration_s: 1.0,
            created_at: "2026-12-01T10:00:00+01:00".into(),
            session_id: "a1b2c3".into(),
            take_index: 4,
            audio: "s1_001.flac".into(),
        };
        self_model::save(&root, &m, &tone, 48_000).unwrap();
        let all = list(&root);
        assert_eq!(all.len(), 1);
        let r = &all[0];
        assert_eq!(
            (r.source, r.drill_id.as_str(), r.pitch.as_ref().unwrap().note.as_str()),
            (Source::SelfModel, "pitch-match", "A2")
        );
        assert!(r.describe().contains("Model take A2"));
        let track = load_track(&root, r).unwrap();
        assert!(track.iter().filter_map(|f| f.midi).all(|m| (m - 45.0).abs() < 0.2));
        assert_eq!(load_audio(&root, r).unwrap().0.len(), 48_000);
        delete(&root, r).unwrap();
        assert!(list(&root).is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn imports_keep_a_voice_and_refuse_a_chord() {
        let root = root("import");
        std::fs::create_dir_all(&root).unwrap();
        let write = |name: &str, x: &[f32], sr: u32, channels: u16| -> PathBuf {
            let path = root.join(name);
            let spec = hound::WavSpec {
                channels,
                sample_rate: sr,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut w = hound::WavWriter::create(&path, spec).unwrap();
            for &v in x {
                for _ in 0..channels {
                    w.write_sample((v * 32_000.0) as i16).unwrap();
                }
            }
            w.finalize().unwrap();
            path
        };
        let voice = write("voice.wav", &scale(44_100), 44_100, 2);
        let r = import_wav(&root, &voice, "My scale", "2026-12-04T11:00:00+01:00", "2026-12-04T11-00-00")
            .unwrap();
        assert_eq!((r.source, r.drill_id.as_str(), r.name.as_str()), (Source::Import, "import", "My scale"));
        assert_eq!(r.low.as_ref().unwrap().note, "C3");
        assert_eq!(list(&root).len(), 1);
        let chord: Vec<f32> = (0..96_000)
            .map(|i| {
                let t = i as f32 / 48_000.0;
                [60.0f32, 64.0, 67.0]
                    .iter()
                    .map(|m| 0.2 * (TAU * 440.0 * 2f32.powf((m - 69.0) / 12.0) * t).sin())
                    .sum()
            })
            .collect();
        let chord = write("chord.wav", &chord, 48_000, 1);
        let e = import_wav(&root, &chord, "Chord", "2026-12-04T11:01:00+01:00", "2026-12-04T11-01-00")
            .unwrap_err();
        assert!(matches!(e, ImportError::NotAVoice { .. }), "{e}");
        assert_eq!(list(&root).len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}
