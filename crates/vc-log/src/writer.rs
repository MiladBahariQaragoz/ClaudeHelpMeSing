//! Writing a session: `SessionLog` does the file work; `LogWriter` runs it on its own thread and
//! keeps the last minute of mic audio so each take's audio can be cut out and saved.

use crate::flac;
use crate::index::Index;
use crate::paths::{session_folder, take_base};
use crate::reference::Reference;
use crate::schema::{
    Devices, FACE_COLUMNS, FaceRow, FrameRow, Ratings, SCHEMA_VERSION, Session, Setup, TakeDetail,
    TakeSummary,
};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

/// Mic audio kept for cutting out takes.
const AUDIO_KEEP_S: u64 = 60;

/// A finished take, ready to be written. The file names in `summary` are filled in by the writer.
#[derive(Clone, Debug)]
pub struct TakeRecord {
    pub summary: TakeSummary,
    pub detail: TakeDetail,
    pub frames: Vec<FrameRow>,
    /// Camera frames; none: no `face.csv`.
    pub face: Vec<FaceRow>,
    /// Audio to save, as sample positions on the session clock (`[from, to)`).
    pub audio_window: Option<(u64, u64)>,
}

/// One session's files. The folder is created with the first take, so opening the app without
/// practicing leaves nothing behind.
#[derive(Debug)]
pub struct SessionLog {
    root: PathBuf,
    folder: String,
    dir: Option<PathBuf>,
    session: Session,
    sample_rate: u32,
    /// `coach.db`, opened with the first take.
    index: Option<Index>,
    /// Write each take's audio as FLAC (the `record_audio` setting). The audio is analyzed either way.
    save_audio: bool,
}

impl SessionLog {
    pub fn new(
        root: PathBuf,
        session_id: &str,
        started: &jiff::ZonedDateTime,
        app_version: &str,
        sample_rate: u32,
    ) -> Self {
        Self {
            root,
            folder: session_folder(started, session_id),
            dir: None,
            session: Session {
                schema_version: SCHEMA_VERSION,
                session_id: session_id.to_string(),
                started_at: rfc3339(started),
                ended_at: None,
                app_version: app_version.to_string(),
                devices: Devices::default(),
                setup: Setup::default(),
                plan_id: None,
                style: None,
                takes: Vec::new(),
                phonation_seconds: 0.0,
            },
            sample_rate,
            index: None,
            save_audio: true,
        }
    }

    /// Sets the singing style the session is sung in (written with the first take).
    pub fn with_style(mut self, style: &str) -> Self {
        self.session.style = Some(style.to_string());
        self
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// Changes session-level data (devices, setup). Saved with the next take, or now if
    /// the folder exists.
    pub fn update(&mut self, f: impl FnOnce(&mut Session)) -> io::Result<()> {
        f(&mut self.session);
        if self.dir.is_some() { self.write_session() } else { Ok(()) }
    }

    /// The session folder, once created.
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// Whether takes are saved with their audio as FLAC (on by default; the analysis runs either way).
    pub fn set_save_audio(&mut self, on: bool) {
        self.save_audio = on;
    }

    /// Writes a take's detail JSON, frame CSV, face CSV (if any frames) and audio (if given and
    /// saving audio is on), then updates `session.json`. Given audio is analyzed first (voice
    /// measures, [`crate::voice`]); it must start at the take's `audio_window`.
    pub fn write_take(&mut self, mut take: TakeRecord, audio: Option<&[f32]>) -> io::Result<()> {
        if let (Some(a), Some((from, _))) = (audio.filter(|a| !a.is_empty()), take.audio_window)
            && take.detail.voice.is_none()
        {
            let at = crate::voice::TakeAudio {
                samples: a,
                sample_rate: self.sample_rate,
                start_s: from as f64 / f64::from(self.sample_rate),
            };
            let windows = take.detail.vowels.as_ref().map(|v| v.windows.clone()).unwrap_or_default();
            if let Some(v) = crate::voice::analyze(at, &take.frames, &take.detail.notes, &windows) {
                crate::voice::fill_summary(&mut take.summary.summary, &v);
                take.detail.voice = Some(v);
            }
        }
        // Phrases and imitations are described from their frames, with or without audio.
        if (take.detail.phrase.is_some() || take.detail.imitation.is_some())
            && take.detail.expression.is_none()
            && let Some(e) = crate::expression::from_frames(&take.frames)
        {
            crate::expression::fill_summary(&mut take.summary.summary, &e);
            take.detail.expression = Some(e);
        }
        let dir = match &self.dir {
            Some(d) => d.clone(),
            None => {
                let d = self.root.join("sessions").join(&self.folder);
                std::fs::create_dir_all(d.join("takes"))?;
                self.dir = Some(d.clone());
                d
            }
        };
        let base = format!("takes/{}", take_base(take.summary.index, &take.summary.drill_id));
        let json = format!("{base}.json");
        write_atomic(&dir.join(&json), &to_json(&take.detail)?)?;
        let csv = format!("{base}.audio.csv");
        write_atomic(&dir.join(&csv), frames_csv(&take.frames).as_bytes())?;
        let face_name = if take.face.is_empty() {
            None
        } else {
            let name = format!("{base}.face.csv");
            write_atomic(&dir.join(&name), face_csv(&take.face).as_bytes())?;
            Some(name)
        };
        let flac_name = match audio.filter(|a| !a.is_empty() && self.save_audio) {
            Some(a) => {
                let name = format!("{base}.flac");
                let bytes = flac::encode(a, self.sample_rate).map_err(io::Error::other)?;
                write_atomic(&dir.join(&name), &bytes)?;
                Some(name)
            }
            None => None,
        };
        take.summary.file = json;
        take.summary.frames_csv = Some(csv);
        take.summary.audio_flac = flac_name;
        take.summary.face_csv = face_name;
        self.session.phonation_seconds =
            crate::schema::round(self.session.phonation_seconds + take.summary.summary.phonation_s, 2);
        self.session.takes.push(take.summary);
        self.write_session()
    }

    /// Sets the ratings of take `index` (they come after the take is written, and may change while
    /// the result is on screen). All ratings cleared reads as not rated. An unknown index is ignored.
    pub fn rate(&mut self, index: u32, ratings: Ratings) -> io::Result<()> {
        let Some(t) = self.session.takes.iter_mut().find(|t| t.index == index) else { return Ok(()) };
        t.ratings = (!ratings.is_empty()).then_some(ratings);
        self.write_session()
    }

    /// Records the end time. Does nothing if no take was written (no folder).
    pub fn finish(&mut self, ended: &jiff::ZonedDateTime) -> io::Result<()> {
        self.session.ended_at = Some(rfc3339(ended));
        if self.dir.is_some() { self.write_session() } else { Ok(()) }
    }

    /// Writes `session.json`, then brings the index in line with it. The index is only a copy:
    /// a failure there is reported but does not fail the save, and the next write of this
    /// session replaces all its rows again.
    fn write_session(&mut self) -> io::Result<()> {
        let dir = self.dir.as_ref().expect("folder exists");
        write_atomic(&dir.join("session.json"), &to_json(&self.session)?)?;
        if let Err(e) = self.update_index() {
            eprintln!("vocal-coach: could not update the index ({}): {e}", crate::index::FILE_NAME);
        }
        Ok(())
    }

    fn update_index(&mut self) -> io::Result<()> {
        if self.index.is_none() {
            // A new index fills itself from the files, this session's included.
            self.index = Some(Index::open(&self.root)?);
        }
        self.index.as_mut().expect("opened").put_session(&self.folder, &self.session)
    }
}

fn rfc3339(t: &jiff::ZonedDateTime) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

pub(crate) fn to_json<T: serde::Serialize>(v: &T) -> io::Result<Vec<u8>> {
    let mut out = serde_json::to_vec_pretty(v).map_err(io::Error::other)?;
    out.push(b'\n');
    Ok(out)
}

/// Write to a temporary file, then rename: a crash never leaves a half-written file.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)
}

/// Frame CSV: `t_ms,stage,f0_hz,voiced,confidence,loudness_dbfs,target_hz,cents_err`.
pub fn frames_csv(rows: &[FrameRow]) -> String {
    let mut s = String::from("t_ms,stage,f0_hz,voiced,confidence,loudness_dbfs,target_hz,cents_err\n");
    let opt = |v: Option<f64>, d: usize| v.map_or(String::new(), |x| format!("{x:.d$}"));
    for r in rows {
        let cents = match (r.f0_hz, r.target_hz) {
            (Some(f), Some(t)) if f > 0.0 && t > 0.0 => Some(1200.0 * (f / t).log2()),
            _ => None,
        };
        let _ = writeln!(
            s,
            "{:.0},{},{},{},{:.3},{:.1},{},{}",
            r.t_ms,
            r.stage,
            opt(r.f0_hz, 2),
            u8::from(r.f0_hz.is_some()),
            r.confidence,
            r.loudness_dbfs,
            opt(r.target_hz, 2),
            opt(cents, 1)
        );
    }
    s
}

/// Face CSV: `t_ms,stage,face_found,` then [`FACE_COLUMNS`]; values empty when no face was found.
pub fn face_csv(rows: &[FaceRow]) -> String {
    let mut s = format!("t_ms,stage,face_found,{}\n", FACE_COLUMNS.join(","));
    for r in rows {
        let _ = write!(s, "{:.0},{},{}", r.t_ms, r.stage, u8::from(r.values.is_some()));
        for (i, name) in FACE_COLUMNS.iter().enumerate() {
            match r.values {
                Some(v) if name.ends_with("_deg") => {
                    let _ = write!(s, ",{:.1}", v[i]);
                }
                Some(v) => {
                    let _ = write!(s, ",{:.4}", v[i]);
                }
                None => s.push(','),
            }
        }
        s.push('\n');
    }
    s
}

enum Msg {
    Audio { first_sample: u64, samples: Vec<f32> },
    Update(Box<dyn FnOnce(&mut Session) + Send>),
    Take(Box<TakeRecord>),
    Rate(u32, Ratings),
    SaveReference { reference: Box<Reference>, window: (u64, u64), done: Sender<io::Result<Reference>> },
}

/// Sends mic audio to the writer. Cheap to clone; lives on the audio analysis thread.
#[derive(Clone, Debug)]
pub struct AudioSink(Sender<Msg>);

impl AudioSink {
    /// Raw mic samples starting at sample `first_sample` of the session.
    pub fn send(&self, first_sample: u64, samples: &[f32]) {
        let _ = self.0.send(Msg::Audio { first_sample, samples: samples.to_vec() });
    }
}

impl std::fmt::Debug for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Msg")
    }
}

/// Runs a [`SessionLog`] on its own thread so file and FLAC work never stalls the window.
#[derive(Debug)]
pub struct LogWriter {
    tx: Option<Sender<Msg>>,
    /// Each take's summary once written and analyzed (voice measures filled in).
    measured: Receiver<TakeSummary>,
    record_audio: bool,
    thread: Option<JoinHandle<()>>,
}

impl LogWriter {
    /// `record_audio = false` saves takes without audio files (a setting; on by default). The
    /// audio is still kept in memory for the voice analysis of each take.
    pub fn spawn(mut log: SessionLog, record_audio: bool) -> Self {
        log.save_audio = record_audio;
        let (tx, rx) = channel();
        let (measured_tx, measured) = channel();
        let thread = std::thread::Builder::new()
            .name("session-log".into())
            .spawn(move || run(log, rx, measured_tx))
            .expect("spawn the log thread");
        Self { tx: Some(tx), measured, record_audio, thread: Some(thread) }
    }

    /// Where to send mic audio (kept for a minute to analyze and, when recording is on, save each
    /// take).
    pub fn audio_sink(&self) -> AudioSink {
        AudioSink(self.tx.clone().expect("running"))
    }

    pub fn update(&self, f: impl FnOnce(&mut Session) + Send + 'static) {
        self.send(Msg::Update(Box::new(f)));
    }

    pub fn take(&self, take: TakeRecord) {
        self.send(Msg::Take(Box::new(take)));
    }

    /// Summaries of the takes written since the last call, with their voice measures (the
    /// contrast card compares them).
    pub fn measured(&self) -> Vec<TakeSummary> {
        self.measured.try_iter().collect()
    }

    /// Sets the ratings of take `index` (see [`SessionLog::rate`]).
    pub fn rate(&self, index: u32, ratings: Ratings) {
        self.send(Msg::Rate(index, ratings));
    }

    /// Saves mic audio `[from, to)` (session sample positions, still in the last minute) as a
    /// reference, with its track made from that audio. The receiver gets the saved reference; it
    /// fails when audio is not recorded or the audio is too old.
    pub fn save_reference(
        &self,
        reference: Reference,
        window: (u64, u64),
    ) -> Receiver<io::Result<Reference>> {
        let (done, rx) = channel();
        if !self.record_audio {
            let _ = done.send(Err(io::Error::other("audio recording is off (record_audio in settings)")));
        } else {
            self.send(Msg::SaveReference { reference: Box::new(reference), window, done });
        }
        rx
    }

    fn send(&self, m: Msg) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(m);
        }
    }
}

impl Drop for LogWriter {
    fn drop(&mut self) {
        // Closing the channel ends the thread once every audio sink is gone too; the engine drops
        // its sink when it stops. The thread then writes the end time.
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(mut log: SessionLog, rx: Receiver<Msg>, measured: Sender<TakeSummary>) {
    let keep = AUDIO_KEEP_S * u64::from(log.sample_rate);
    let mut audio: VecDeque<f32> = VecDeque::new();
    let mut audio_start: u64 = 0;
    let report = |what: &str, r: io::Result<()>| {
        if let Err(e) = r {
            eprintln!("vocal-coach: could not save {what}: {e}");
        }
    };
    for msg in rx {
        match msg {
            Msg::Audio { first_sample, samples } => {
                if audio.is_empty() {
                    audio_start = first_sample;
                } else if first_sample != audio_start + audio.len() as u64 {
                    // A gap (should not happen): start over rather than misalign takes.
                    audio.clear();
                    audio_start = first_sample;
                }
                audio.extend(samples);
                let excess = (audio.len() as u64).saturating_sub(keep);
                audio.drain(..excess as usize);
                audio_start += excess;
            }
            Msg::Update(f) => report("the session", log.update(f)),
            Msg::Take(take) => {
                let clip: Option<Vec<f32>> = take.audio_window.and_then(|(from, to)| {
                    let a = from.checked_sub(audio_start)? as usize;
                    let b = (to.saturating_sub(audio_start) as usize).min(audio.len());
                    (a < b).then(|| audio.range(a..b).copied().collect())
                });
                let r = log.write_take(*take, clip.as_deref());
                if r.is_ok()
                    && let Some(t) = log.session().takes.last()
                {
                    let _ = measured.send(t.clone());
                }
                report("a take", r);
            }
            Msg::Rate(index, ratings) => report("the ratings", log.rate(index, ratings)),
            Msg::SaveReference { reference, window: (from, to), done } => {
                let clip: Option<Vec<f32>> = from.checked_sub(audio_start).and_then(|a| {
                    let (a, b) = (a as usize, (to.saturating_sub(audio_start) as usize).min(audio.len()));
                    (a < b).then(|| audio.range(a..b).copied().collect())
                });
                let r = match clip {
                    Some(c) => crate::reference::save(&log.root, &reference, &c, log.sample_rate),
                    None => Err(io::Error::other("that take's audio is no longer in memory")),
                };
                let _ = done.send(r);
            }
        }
    }
    report("the session end", log.finish(&jiff::ZonedDateTime::now()));
}
