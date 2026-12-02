# Vocal Coach — Build Plan

Status: draft, 2026-11-28. Based on `docs/research.md` (sections 0–15). Phase 1 is planned in detail;
phases 2–5 are outlined and get their own detailed plan when phase 1 is done.

## 1. Definition of success for phase 1

At the end of phase 1 I can sit at my laptop and run a 15-minute session:

1. The app checks the setup (mic level, noise floor, camera framing) and records a neutral face.
2. I do a siren warm-up, a pitch-matching block (listen, then sing) and a five-note scale block.
3. While I sing, I see my pitch line against the target and, with the camera on, my mouth opening and
   face-tension signals.
4. Every take ends with a score and one cue for the next take; I rate effort and ease.
5. The session is written to disk (JSON + CSV + audio + SQLite index).
6. `vcoach digest` prints a plain-language summary of the session and the last 7 days.
7. Any agent that loads the coaching skill can read that digest, write a plan file, and the app shows
   it as "Today's plan" in the next session.

Not in phase 1: diagnostic battery, voice type detection, styles, speaking mode, speech recognition,
tone metrics (CPPS, SPR), formants, hand/shoulder tracking, ear training, experiments.

## 2. Phase 1 scope

| Area | In phase 1 | Later |
|---|---|---|
| Audio | Capture + playback via `cpal`, device info, noise floor, output latency calibration, call-and-response scheduling | Echo canceller for sing-along, AGC detection |
| Analysis | Live pitch (pYIN via `pitch-core`), loudness, voicing, note segmentation, cents error, steadiness | CPPS, SPR, HNR, formants, vibrato, registers, neural pitch re-analysis |
| Camera | Webcam capture, face landmarks, mouth-open ratio, jaw drop, brow raise, eye squint, lip-corner pull, head pitch; neutral calibration | Blendshape model, hands, shoulders, expression vs. tension |
| Drills | Pitch matching (seen and blind), sirens, five-note scales; staged tolerance; cue variants (literal, external, imagery, self-model) | Battery, probes, messa di voce, vowel ladder, contrast drills, games |
| UI | Session flow, live pitch lane, face meters, take result card, ratings, plan view | Mirror mode, take review with scrubbing, history charts |
| Logging | Schema v1, session/take files, SQLite index, FLAC audio, per-take ratings | Problem table, experiment records |
| CLI | `vcoach digest`, `vcoach session show`, `vcoach plan validate`, `vcoach models fetch` | `vcoach metric`, `vcoach problems`, experiment commands |
| Skill | `SKILL.md`, metrics reference (phase-1 metrics), drills reference, plan schema | Problem catalog, cue profile, experiments |

## 3. Risks to retire first (spikes)

Each spike is a throwaway program in `spikes/` that answers one question on my laptop before the real
code depends on it. Each ends with a short note in `docs/spikes/<name>.md`.

| # | Question | Pass condition | Fallback |
|---|---|---|---|
| S1 | Can `cpal` open the laptop mic and speakers through PipeWire at 48 kHz with a small buffer? What are the real buffer sizes and timing? | Capture and playback run together for 10 minutes with no dropouts; round-trip measured | Use the PipeWire/JACK host in `cpal`, or larger buffers |
| S2 | Is `pitch-core` pYIN fast and stable enough for a live display? | Under 25 ms from sound to pitch value; under 10% of one CPU core; correct on synthetic tones from 70 Hz to 1,100 Hz, including vibrato | `pitch-detection` McLeod for the live view, pYIN after the take |
| S3 | Can the laptop webcam + face landmark model run in real time, and does mouth opening track a wide-open "ah"? | At least 20 fps at 640×480 on CPU; mouth-open ratio rises steadily from closed to fully open | Lower resolution, run every second frame, or try another landmark model |
| S4 | How much does the speaker leak into the mic? | Measure the leak level of a reference tone at normal volume vs. my singing level | If leak is above the pitch tracker's threshold during "sing" windows, add a short silence gap and a voice-activity gate |
| S5 | Which face landmark and detector models can we ship or download legally, with which license? | A list of model files, sources, licenses and SHA-256 hashes | Pick another permissively licensed model |

## 4. Architecture

### 4.1 Cargo workspace

```
Cargo.toml                 workspace
crates/
  vc-core/                 shared types: time stamps, notes/cents math, ids, errors
  vc-audio/                cpal capture + playback, ring buffers, device info, latency + noise floor
  vc-dsp/                  frame analysis: pitch (behind a PitchTracker trait), loudness, voicing,
                           note segmentation, take statistics
  vc-synth/                reference tones (piano-like additive synth), clicks, drones
  vc-vision/               webcam capture (nokhwa), face detector + landmarks (ort), face metrics,
                           neutral calibration
  vc-drills/               drill definitions (data files), drill state machines, scoring, cue picking
  vc-log/                  schema v1 types (serde), session writer (JSON/CSV/FLAC), SQLite index,
                           digest generator, plan reader/validator
  vc-app/                  `vocal-coach` desktop binary (eframe/egui)
  vc-cli/                  `vcoach` command-line binary
data/
  drills/*.toml            drill catalog (ids, parameters, cue variants)
  cues/*.toml              cue texts by type
skill/vocal-coach/         the coaching skill (Agent Skills format)
spikes/                    throwaway experiments (not in the workspace build)
tests/fixtures/            small synthetic WAV files and expected outputs
docs/                      research, plan, spike notes, schema docs
```

Rules:
- `vc-dsp`, `vc-drills` and `vc-log` have no audio, camera or GUI dependencies, so they are fully
  testable with synthetic data.
- The app and the CLI share `vc-log`; the CLI never needs audio or camera libraries.
- Pitch, face models and synthesis sit behind small traits so implementations can be swapped after the
  spikes.

### 4.2 Threads and data flow

```
 mic ──cpal callback──► audio ring buffer ──► analysis thread (vc-dsp)
                                                 │  frames every 10 ms: t, f0, voiced, loudness
 speakers ◄─cpal callback◄─ playback queue ◄─ drill engine (vc-drills) ◄─ UI commands
                                                 │
 webcam ──capture thread──► vision thread (vc-vision)
                                                 │  frames ~25 fps: t, mouth_open, jaw_drop, brow_up ...
                                                 ▼
                                      session bus (crossbeam channels)
                                        │               │
                                        ▼               ▼
                                   UI state (egui)   log writer thread (vc-log)
```

- The audio callbacks only copy samples into lock-free ring buffers (`rtrb`); no allocation, locks or
  logging inside callbacks.
- All streams share one monotonic session clock. The output latency measured at setup is subtracted
  so that "when the tone was heard" and "when I sang" line up.
- The UI repaints continuously only while a drill is running; otherwise it repaints on events.
- The log writer is the only thread that touches disk during a session.

### 4.3 Key crates

`cpal`, `rtrb`, `crossbeam-channel`, `pitch-core`, `realfft`, `rubato`, `eframe`/`egui`/`egui_plot`,
`nokhwa`, `ort`, `image`, `serde`/`serde_json`/`toml`, `csv`, `rusqlite` (bundled SQLite), a FLAC encoder
(chosen in task P1-08), `clap`, `jsonschema` (plan validation), `tracing` (app diagnostics, not user
data), `insta` (snapshot tests), `proptest` (DSP properties).

## 5. Data formats (schema v1)

All files live under `$XDG_DATA_HOME/vocal-coach/` (default `~/.local/share/vocal-coach/`).

### 5.1 Session folder

```
sessions/2026-12-03T19-05-12_a1b2c3/
  session.json
  takes/
    001_pitch-match.json
    001_pitch-match.audio.csv      10 ms frames
    001_pitch-match.face.csv       camera frames (only if camera on)
    001_pitch-match.flac           mic audio (setting, on by default)
```

### 5.2 `session.json` (abridged)

```json
{
  "schema_version": 1,
  "session_id": "a1b2c3",
  "started_at": "2026-12-03T19:05:12+01:00",
  "ended_at": "2026-12-03T19:21:40+01:00",
  "app_version": "0.1.0",
  "devices": {
    "input": {"name": "Built-in Audio Analog Stereo", "sample_rate": 48000},
    "output": {"name": "Built-in Audio Analog Stereo", "node": "alsa_output.pci-0000_00_1f.3.analog-stereo",
               "bluetooth": false, "reported_latency_ms": 10.7, "measured_latency_ms": null},
    "camera": {"name": "Integrated Camera", "resolution": [640, 480], "fps": 25}
  },
  "setup": {"noise_floor_dbfs": -62.5, "mic_volume": 0.26, "loud_peak_dbfs": -4.2,
            "neutral_face_recorded": true,
            "echo_canceller": {"converged": true, "echo_reduction_db": 24.0, "delay_ms": 21.0}},
  "plan_id": "plan-2026-12-03",
  "takes": [
    {"index": 1, "drill_id": "pitch-match", "cue": {"type": "external", "id": "ext-far-wall"},
     "feedback_level": "live", "summary": {"notes": 8, "median_abs_cents": 21.4,
     "within_tolerance_pct": 75.0, "tolerance_cents": 30, "mouth_open_median": 0.31,
     "brow_raise_vs_pitch_r": 0.42}, "ratings": {"effort": 4, "ease": 6, "cue_clicked": 7}}
  ],
  "phonation_seconds": 312.5
}
```

### 5.3 Frame CSVs

`audio.csv`: `t_ms, f0_hz, voiced, confidence, loudness_dbfs, target_hz, cents_err`

`face.csv`: `t_ms, face_found, mouth_open, jaw_drop, lip_width, brow_raise, eye_squint,
lip_corner_pull, head_pitch_deg, head_yaw_deg` — all face values normalized by face size and expressed
relative to the neutral calibration (0 = neutral).

### 5.4 SQLite index (`coach.db`)

Tables: `sessions`, `takes`, `take_metrics` (take_id, name, value, unit), `ratings`, `plans`
(with P1-27), `schema_meta`; columns in `docs/schema/v1.md`. The JSON files are the source of truth; the database is an index that can be rebuilt
from them (`vcoach reindex`, phase 2).

### 5.5 Plan file (`plan/current.json`)

```json
{
  "schema_version": 1,
  "plan_id": "plan-2026-12-03",
  "written_by": "coach-skill",
  "written_at": "2026-12-02T21:00:00+01:00",
  "focus": "Open the mouth more on rising notes",
  "rationale": "Mouth opening stays flat above A3 while pitch rises (last 3 sessions).",
  "blocks": [
    {"drill_id": "siren", "reps": 3, "params": {"low": "A2", "high": "E4"},
     "cue": {"type": "imagery", "text": "Let the jaw fall like a yawn as you go up"},
     "feedback_level": "live"},
    {"drill_id": "pitch-match", "reps": 10, "params": {"low": "C3", "high": "G4", "tolerance_cents": 30},
     "cue": {"type": "external", "text": "Send each note to the far wall"},
     "feedback_level": "after-take"}
  ],
  "safety_note": null
}
```

The app validates the plan against `skill/vocal-coach/references/plan.schema.json` and refuses unknown
drill ids or parameters with a clear message.

## 6. Phase 1 tasks

Tasks are ordered; each is one branch and one or more atomic commits. "Done when" is the acceptance
check. Spikes S1–S5 come first and may change the tasks below.

### Milestone M0 — skeleton

| Task | Work | Done when |
|---|---|---|
| P1-01 | Cargo workspace with the crates from 4.1 (empty libs), `rust-toolchain.toml`, `rustfmt.toml`, clippy settings | `cargo build`, `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test` pass |
| P1-02 | ~~GitHub Actions CI~~ — dropped by decision (2026-11-28): no CI/CD for now; `make check` (fmt, clippy, test) runs locally before every commit | — |
| P1-03 | `vc-core`: note names ↔ Hz ↔ MIDI ↔ cents, session clock, ids | Property tests: round trips within 0.01 cents |

### Milestone M1 — hear me

| Task | Work | Done when |
|---|---|---|
| P1-04 | `vc-audio` capture via `cpal`'s **native PipeWire host**: device list by node name, explicit mic choice (default: built-in analog mic), **never follow a default that switches to a Bluetooth headset mic**, warn on Bluetooth or ≤16 kHz input; request 256–512-frame buffers; ring buffer to analysis thread | 10-minute capture with no dropouts; the chosen node name is shown and logged |
| P1-05 | `vc-dsp` pitch: `PitchTracker` trait; **own McLeod (MPM) implementation for live use** (2048 window, 10 ms hop) with an **octave-error check** (autocorrelation at twice the lag, odd-harmonic energy, continuity) and a **noise-floor-relative loudness gate**; pYIN from `pitch-core` for the logged track after each take; loudness (dBFS), voicing | S2 synthetic suite passes (±5 cents, no false voicing on fan/room noise), plus a new dominant-2nd-harmonic case with no octave errors; on local real recordings, agreement with pYIN ≥95% including the siren |
| P1-06 | `vc-app` first window: live scrolling pitch lane (note grid, current note + cents), input meter | Singing shows a stable line; CPU under 15% of one core on the laptop |
| P1-07 | Setup check: noise floor (5 s silence) and a loud-singing test; **the app sets the PipeWire source volume itself** so peaks land near −6 dBFS, then keeps it fixed for the session (no automatic gain control); clipping warning | Volume, floor and peak stored in session.json; no clipping on a loud test phrase at the chosen gain. *Done:* up to 3 loud takes (4 s each) via `pactl`, saved per mic in `~/.config/vocal-coach/settings.toml` and re-applied at start; `--set-level` forces a new check; session.json fields follow with P1-13 |

### Milestone M2 — first drill

| Task | Work | Done when |
|---|---|---|
| P1-08 | `vc-synth` reference tones (piano-like additive, harmonic-rich for weak laptop bass) + playback via `cpal`; choose FLAC encoder | A2–C6 tones audible on laptop speakers; no clicks at start/end. *Done:* strictly harmonic tones (no piano stretch, so the reference is never sharp) with a laptop voicing that thins partials below 220 Hz; all 40 notes track within 3 cents in tests, and through laptop speakers → mic within 1 cent (`play_tones --verify`); raised-cosine attack/release, 10 ms fade on stop; output follows the system default sink, resolved to a fixed node at start; FLAC: `flacenc` (see section 11) |
| P1-09 | Output latency: use the backend's reported playback/capture timestamps (S1: speakers 4.4 ms acoustic delay, stable); **re-read Bluetooth latency every session** (it changed from 166 to 235 ms between connections); optional tap-along calibration for timing drills | Speaker timing within ±5 ms of a click test; Bluetooth latency logged per session  *Done:* capture and playback timelines on the shared audio clock, `Player::play_at` for frame-exact starts, click detector in `vc-dsp::timing`; `output_delay` example: laptop speakers +4.4 ms beyond the timestamps (spread < 0.2 ms, PASS); Echo Dot (Bluetooth) reported 150 ms but measured 203–221 ms, steady within a stream but different per stream; the app shows the output and its reported delay. Logging to session.json comes with P1-13; tap-along calibration moves to the first timing drill |
| P1-10 | `vc-dsp` note segmentation: onset/offset, glide vs. stable part, per-note cents error and steadiness | Fixture tests with scooped and gliding notes: glides excluded from note score  *Done:* `vc-dsp::notes::segment` → notes (stable part, median pitch, steadiness, drift, onset offset) and glides (attack, transition, release, free); vibrato-proof center line (two 150 ms boxes) finds stable cores, which grow to exact boundaries; frames > 1.5 semitones from a note's median are left out of its statistics; 10 unit tests + 2 audio fixtures through MPM; `segment_wav` example for real recordings |
| P1-11 | `vc-drills` engine: drill definitions from `data/drills/*.toml`, call-and-response state machine (listen → gap → sing → result), staged tolerance (±50/±30/±20/±15) | Unit tests drive a drill with synthetic audio frames to a correct score  *Done:* drill files compiled in (`data/drills/pitch-match.toml`, unknown keys refused), `Take` state machine driven by clock + pitch points (only the singing window is kept, so speaker leak is never scored; the turn ends early after a held note and 0.6 s of silence; output delay shifts the turn), longest held note scored, outcomes hit / miss / no steady note / silent; tolerance ladder tightens after 8 of 10 hits and loosens at ≤ 2 of 6 (silent takes don't count); `PitchMatch` picks random non-repeating targets in range; 7 drive tests with synthetic audio through MPM |
| P1-12 | Pitch-matching drill (seen and blind variants) in the app, take result card with score + one cue | I can do 10 takes; blind variant hides the line until the result  *Built:* Practice card → setup (range pickers, seen/blind, saved in settings.toml) → takes with Listen / Get ready / Your turn, target band on the lane, reference-tone frames kept off the lane, result card (outcome, cents, target, one cue from `vc-drills::cue`, tolerance changes) → summary (hits, typical miss, next tolerance); Space/Esc keys; `--drill pitch-match` starts right away. Drill timing uses a live capture clock (newest frame + elapsed time): with the stale frame time the first take once scored the reference tone itself. Waiting for the user's 10-take run |

### Milestone M3 — log it

| Task | Work | Done when |
|---|---|---|
| P1-13 | `vc-log` schema v1 types + writer thread: session.json, take JSON, audio CSV, FLAC | Golden-file test of a synthetic session; files match the schema doc  *Done:* schema in `docs/schema/v1.md`; `SessionLog` (folder created with the first take, atomic rewrites of session.json after every take) and `LogWriter` thread (keeps the last 60 s of raw mic audio, cuts each take's window to 24-bit FLAC); frame CSV gained a `stage` column (listen/gap/sing/done) because listen/gap frames are mostly speaker leak; golden files in `crates/vc-log/tests/golden/` (regenerate with `UPDATE_GOLDEN=1`); the app logs devices, setup and every take; `record_audio` setting (default on) |
| P1-14 | SQLite index (`coach.db`) written alongside files | Index rows match JSON after a session; rebuild test from files  *Done:* `vc-log::index` (`rusqlite`, bundled SQLite) with `sessions`, `takes`, `take_metrics`, `ratings`, `schema_meta`; every `session.json` write replaces that session's rows in one transaction (an index error is reported, never fails the save); a missing index or a new table layout (`index_version`) is filled from the files on open; unreadable or other-version sessions are skipped and reported; `plans` table comes with the plan file (P1-27); tests compare every row with the JSON and a rebuild with the live index; layout in `docs/schema/v1.md` |
| P1-15 | Per-take ratings (effort, ease, cue clicked) | Values appear in session.json  *Changed:* the session start form (sleep, water, voice use, illness, energy) was dropped (section 11). *Done:* optional "How did it feel?" rows (0–10) on the result card, not shown for silent takes; "last tip helped" rates the cue shown after the previous take; every click sends the ratings to the writer, which rewrites session.json and the index (`SessionLog::rate`); clicking a value again clears it |
| P1-16 | Phonation time counter per take and per session | Matches the voiced-frame total in the CSVs  *Done:* "sung 1.4 s" on the result card and "Sung this session m:ss" in the Practice card; the frame CSV's `sing` stage is now exactly the scored window, and a test drives three takes the way the app does (batches, leak, early end, edge voicing), writes them, and checks every take's `phonation_s` and the session total against the voiced `sing` rows read back from the CSVs. Counts takes only; voice use outside drills (for the vocal-load view in research section 11) is left for later |

### Milestone M4 — see me (camera)

| Task | Work | Done when |
|---|---|---|
| P1-17 | `vc-vision` capture thread with `nokhwa` (needs `clang`, now installed; fallback: a small V4L2/ffmpeg reader as in spike S3); camera optional and hot-pluggable | App runs with camera unplugged; 30 fps at 640×480 MJPEG; frames time-stamped on the session clock |  *Done:* `vc-vision::camera` with the `v4l` crate instead of `nokhwa` (section 11): MJPEG 640×480 at 30 fps decoded by `zune-jpeg` on a camera thread, newest frame only; the driver's capture timestamp is on the audio clock (`CLOCK_MONOTONIC`), and `session_time` places frames on the session clock (frames reach the app 31–34 ms after capture, steady); the thread looks for a camera every second and reopens after a failure (verified: busy camera picked up within a second of being freed); `--camera <name>` / `--camera off`; top bar shows the camera, footer its fps and delay; `devices.camera` logged; `camera_check` example; the JPEG decoder is optimized in debug builds too (70 ms → 4 ms per frame)
| P1-18 | Face detector + landmark model + **blendshape model** via `ort` with **telemetry disabled** (models from S5, fetched by `vcoach models fetch` with SHA-256 check); port the S3 pipeline (anchors, rotated crop) | ≥25 fps on the laptop (S3: 30 fps, camera-limited); face-lost state handled |  *Done:* `vc-vision::face` (`FaceTracker`: detector → 1.5× square ROI levelled on the eyes → 478 landmarks back in image pixels → 52 blendshapes from the 146-landmark subset, per the conversion script's contract) on a face thread (`VisionFeed`, newest frame only; no models or a model error leaves the camera running); `vc-vision::models` pins the three files and checks SHA-256 before loading; `vcoach models fetch` / `status` download and check them; full pipeline 8 ms per frame (release and dev) → about 120 fps of capacity, 30 fps in practice; the camera's "dynamic framerate" exposure is turned off on open (it had dropped the camera to 10 fps in a dim room); face lost → "no face in view" in the top bar and `face: None` per frame; blendshape values still need a check with a real face (P1-19)
| P1-19 | Face metrics normalized by eye-corner distance: **mouth opening (primary)**, lip width, eye squint, lip-corner pull, **head pitch/roll/yaw** (catches chin lift), brows from **blendshapes** (landmark distance was too weak in S3: +11%), jaw drop as secondary (not monotonic in S3) | Guided check as in S3: mouth opening monotonic; brows-up and squint each change their metric by ≥30% from neutral |  *Built:* `vc-vision::metrics::FaceMetrics` — mouth opening, lip width, jaw drop, eye opening (landmarks ÷ outer-eye-corner distance), squint, brow raise, brow down and lip-corner pull (blendshapes), head yaw/pitch/roll from the 3-D landmarks (face axes from eye corners and forehead→chin; unit tests recover known rotations within 0.5°); guided check `cargo run --release -p vc-vision --example face_guided` (silent, terminal only) prints the pass/fail lines. Waiting for the user's guided run (it needs a face in good light)
| P1-20 | Neutral calibration (3 s relaxed face) + framing/lighting check | Values near 0 at rest after calibration; warnings for dark or off-center face |  *Built:* `vc-vision::calibration` — `Calibrator` takes three seconds of face samples (by capture time) and returns the median `FaceMetrics` as the neutral face; it refuses when a face was in under 70% of frames or when the mouth, brows or head wandered (10th–90th percentile spread over a limit), with a plain-language reason; `FaceMetrics::minus` gives changes from it. `check_framing` flags no face, dark (face luma < 55, or the whole picture dark when the tracker lost the face), backlit, off center, too far, too close and turned away, with one-line advice each. The app's CAMERA card (under PRACTICE, while the camera runs) shows the advice as pills (steady for 1.5 s before they change), a "Record neutral face" button with a 3-second countdown, and the live change from neutral for mouth, brows and chin; the neutral face is logged as `setup.neutral_face` (new v1 key) with `neutral_face_recorded: true`. Checked live: in the dark room the camera reports "Too dark" and "No face in view" and the recording is refused. Waiting for the user's run in good light: `cargo run --release -p vc-vision --example neutral_check` (silent) waits for Enter at each step, records the neutral face, holds it for 10 s, then checks framing advice off to one side, and prints PASS/FAIL lines; pass = near zero while relaxed. User's run (2026-11-29, window behind them, which stays): mouth and head pass, brows jitter ±0.1 frame to frame. Changes: the camera runs with the strongest backlight compensation (face 107 → 133 of 255; the camera's own value is restored on close; its region-of-interest exposure is accepted but has no effect), and blendshape measures (brows, squint, lip corners) are smoothed over 15 frames (0.5 s) in the meters and the check. Rerun: all pass (brows ±0.046). Then the camera check moved into the app: CAMERA card → "Check camera" opens it in place of the pitch lane (live mirrored picture with a face box that turns green when framing is good, 3-2-1 countdown, neutral recording, a 10 s hold with live bars against the limits, PASS/CHECK result, Record again); shared `vc_vision::HoldCheck`; "Got it" on the backlight advice hides it for good (`backlight_ok` in settings.toml); the right column scrolls. The terminal check now requires "Move to the middle" in its off-center step. The latest neutral face is saved (`neutral-face.json`) and reused in later sessions with the same camera until a new one is recorded (`setup.neutral_face_saved_at`), because a Today's plan run in a new launch had raw face values only
| P1-21 | UI: small camera preview (optional), face meters next to the pitch lane; per-take "face vs. pitch" summary (correlation of brow raise and mouth opening with pitch) | Visible during drills; summary in take JSON; face.csv written |  *Built:* FACE panel between the pitch lane and the right column while listening with face tracking: four vertical meters (mouth, brows, chin lift, squint; median of the last 5 frames, relative to the neutral face; brows above +0.25, chin above +8° and squint above +0.3 turn amber), so it stays visible during drills. Each take writes `NNN_<drill>.face.csv` (every tracked frame from the tone to the result, on the audio clock, with the audio CSV's stages) and adds to its summary `face_found_pct`, `mouth_open_median` and the face-vs-pitch correlations `brow_raise_vs_pitch_r`, `mouth_open_vs_pitch_r`, `head_pitch_vs_pitch_r` (voiced singing frames, camera frame paired with the audio frame within 6 ms; `null` under 20 pairs or when the pitch spread is under 0.3 semitones, so a single held note in pitch matching gives `null` and sirens/scales (P1-22) will give values); the take JSON says `face_baseline`; metrics go into `coach.db`. Tests: rows relative to neutral, window and stages, a synthetic slide where brows follow the pitch (r > 0.95), and a headless egui frame that draws the meters and the camera card. Not yet seen on screen: the screens were off overnight

### Milestone M5 — more drills and cues

| Task | Work | Done when |
|---|---|---|
| P1-22 | Siren drill (range sweep with target band) and five-note scale drill | Both drills logged with per-note results |  *Built:* drills now have a `kind` (`pitch-match`, `scale`, `siren`) and a `Task` per take; the reference is a list of tones (steady notes or a siren glide, `vc_synth::siren_tone`, raised-cosine in pitch). **Five-note scale** (`data/drills/five-note-scale.toml`, steps 0-2-4-5-7-5-4-2-0, 0.45 s per note, start note drawn so the pattern fits the range): held notes are matched to the pattern in order (edit-distance alignment on pitch), each pattern note scored against tolerance, a hit at 7 of 9 in tune (all 9 until the user's first sessions showed 0 of 10 passing); logged as `pattern_notes[]` plus `notes_expected` / `notes_hit`. **Siren** (`data/drills/siren.toml`, from `low` up to a top drawn from the upper few semitones, 4 s glide): range reached from a 50 ms median contour, target band reached within tolerance, breaks = 2+ semitones within 40 ms (register flips; octave errors ignored) or 60–400 ms cut-outs; logged as `siren` plus `range_low_midi` / `range_high_midi` / `breaks`. Turns end early once done (scale: all notes + 0.6 s silence; siren: 1 s voiced + 0.8 s silence). Cues per drill; result cards show per-note cents (scale) or range, target and breaks (siren); scale notes and the siren start are drawn as guide lines on the pitch lane; PRACTICE card offers all three. Tests: tracker-driven synthetic singing (clean scale 9/9, flat top note found, smooth siren hit without breaks, short siren and a 3-semitone flip found), the siren tone tracked within 25 cents along the glide, per-note logging end to end, headless result cards. Not yet sung by the user; no sound was played in testing
| P1-23 | Cue system: cue catalog in `data/cues/*.toml` (literal, external, imagery, self-model), cue picked per take and logged | Each take records cue type and id; I can switch cue type manually |  *Built:* `data/cues/pitch.toml` (pitch matching and scale) and `siren.toml`: 33 cues, each with `id`, `type` (literal, external, imagery, analogy; `self-model` reserved for P1-24), `drills`, `focus` (general, volume, steadiness, pitch-low, pitch-high, onset, pattern, range, breaks) and `text`; checked on load (unique ids, known drills). `vc_drills::catalog`: `focus_of` turns the last result into what the next take should work on (flat → pitch-low, scoop → onset, siren short of the top → range, breaks → breaks …), `CuePicker` takes the least-used cue of the chosen type for that focus (else general). App: TIPS menu in each drill's setup (Result tips = the built-in after-take sentence, the default; or one catalog type), shown during the take ("THIS TAKE") and on the result card ("NEXT TAKE … Try:"), where the type can be switched by hand. Logged as `cue_in_effect` (type, id, text) in the summary and take file, and in `coach.db` as `effect_cue_*` for the cue profile; `cue` stays the after-take sentence. The cue chosen is not yet saved between runs
| P1-24 | Self-model: mark a take as "model", play it back as the target in a later take | Model takes stored; pitch-match against own model works |  *Built:* "Save as my model take" on a pitch-matching hit: the log thread cuts the held note's stable part (up to the 1.2 s reference length) from its one-minute raw-audio buffer and saves `self-models/<id>.flac` + `.json` (`vc_log::self_model`: save, list newest first, load, delete; refused with a reason when audio recording is off or the audio is gone). Pitch-matching setup gets TARGET: Piano tone / My model takes (N); with models, `Drill::with_models` picks one per take (`Task::Model`, never twice in a row), plays it (resampled, DC removed, faded, loudness-matched to the tones) and scores against its sung pitch; the take logs `cue_in_effect` type `self-model` with the model id. Tests: storage round trip, cutting from the writer's buffer (and both refusals), model takes picked/played/scored in the drill engine, clip preparation, model description. Not yet tried by ear; models for scale and siren later
| P1-25 | Feedback levels (live → after take → summary every N → none), set per block | Level shown in UI and logged per take |  *Built:* `Feedback` gains `summary` (no line, no per-take result, a summary card every `summary_every` takes, default 5, set in the drill file or a plan block) and `none` (nothing until the end-of-run summary). The setup's FEEDBACK row offers Seen / Blind / Summary / No feedback (saved); the running card shows the level as a pill; with held-back levels the line stays hidden after the take too, the result card says "take recorded" (or shows the due summary), the model-save button and result tips are withheld so nothing leaks. Logged as `feedback_level` (`live`, `after-take`, `summary`, `none`) with `params.summary_every`; unshown results are not logged as cues. "Per block" uses the drill parameters, which plan blocks set from P1-27

### Milestone M6 — the coach loop

| Task | Work | Done when |
|---|---|---|
| P1-26 | `vcoach digest --since 7d [--json]` and `vcoach session show <id>` | Snapshot tests of digest text for fixture sessions; under 1,500 tokens for a typical session |  *Built:* `vc-log::digest` reads the session files (not `coach.db`): notes first (fewer than five sessions → trends not reliable; unclosed session; Bluetooth mic; noisy room; raw face values; voice-use spike; unreadable folders), the latest session per drill, one value per session per drill, cue types in effect with hit rate and "it clicked" ratings, the best-rated cue, voiced minutes per day; `--json` gives the same as data (`digest_version` 1, documented in `docs/schema/v1.md`); `--since` takes `7d`/`2w`/`36h` or a date. `session show` accepts an id, folder or unique prefix. Snapshot tests on a fixture week (6 sessions, 126 takes): about 600 tokens
| P1-27 | Plan schema (`plan.schema.json`), `vcoach plan validate`, app "Today's plan" view that runs the plan's blocks in order | Invalid plans rejected with clear errors; a valid plan runs end to end | *Built:* `skill/vocal-coach/references/plan.schema.json` for plan writers; `vc-drills::plan` (not `vc-log`: it needs the drill and cue catalogs) checks a plan and reports every problem with its path (`blocks[1].params.low: "H4" is not a note name …`), including what the schema cannot (catalog cue ids for the block's drill and type, low ≤ high, siren span, C2–C6); a test runs the schema (via `jsonschema`) and the check side by side so they agree. `vcoach plan validate [file]`, `plan install <file>` (old plan → `plan/history/<id>.json`), `plan show`. The home screen shows a TODAY'S PLAN card (focus, rationale, safety note, blocks with their cues, Start / Continue plan; a broken file lists its problems), re-read every 3 s; blocks run without the setup card, with the block's cue fixed for every take, and the summary card offers the next block. Logged: session `plan_id`, take `plan_block`. Block params are `low`, `high`, `tolerance_cents`, `summary_every`, plus `reps` and `feedback_level` (the 5.5 example's `range` became `low`/`high`). Test: a valid three-block plan runs every take of every block with a synthetic singer
| P1-28 | Skill v0 (section 7) | Dry run: an agent with only the skill and the CLI produces a valid plan from fixture data | *Built:* `skill/vocal-coach/SKILL.md` (read first → coach one focus at a time with indirect cues → honesty about noise → write, validate, install the plan → safety → what to tell the user) with `references/metrics.md`, `drills.md`, `cues.md` (cue families, how to phrase cues, the whole catalog), `safety.md`, `plan.schema.json` and `example-plan.json`; `skill/README.md` says how to install it. Tests keep it in sync with the app (drills described, cue tables = catalog, no unknown cue ids, example plan valid). Dry run on three fixture sessions: digest → plan → `vcoach plan validate` → `plan install` worked, but it was done by the agent that wrote the skill; an independent agent run is still to do. Plan time estimates now include 8 s per take for reading and rating the result
| P1-29 | End-to-end session test (section 1 checklist) on my laptop; fix what breaks | All seven success steps pass in one real session |

## 7. Coaching skill v0

```
skill/vocal-coach/
  SKILL.md
  references/
    metrics.md          phase-1 metrics: meaning, units, how to read trends, caveats
    drills.md           drill ids, parameters, cue types the app understands
    cues.md             cue families (research section 14.15–14.16) and how to phrase them
    plan.schema.json    the plan format
    safety.md           when to stop, rest, or refer to a professional
```

`SKILL.md` content outline:
1. **When to use:** the user asks for coaching, feedback on practice, or a plan.
2. **Read first:** run `vcoach digest --since 7d`; open `plan/current.json` and the last plan's results.
   Only open frame CSVs when a question needs them.
3. **Coach the way a good teacher does:** one focus at a time; lead with an external, imagery or
   character cue, then give the literal explanation; mention what improved before what to fix.
4. **Be honest about noise:** with fewer than five sessions, say trends are not yet reliable; never
   call a change real if it is within normal day-to-day variation.
5. **Write the plan:** produce a plan JSON, run `vcoach plan validate`, save to `plan/current.json`.
6. **Safety:** never diagnose; stop and refer on pain, lasting hoarseness, or sudden range loss; respect
   phonation-time spikes.
7. **Output to the user:** short summary, the focus, the plan, and one question about how it felt.

Phase 2 adds the problem catalog, probes, voice type, styles and experiments to the skill.

## 8. Testing strategy

- **DSP:** synthetic signals with known answers (sines, sawtooths, vibrato, glides, noise, silence);
  property tests for note/cents math; fixture WAVs of my own voice added once recorded (small, under
  `tests/fixtures/`, only with my approval).
- **Drills:** state machines driven by synthetic frame streams; no audio device needed.
- **Logging and digest:** golden files and snapshot tests (`insta`); schema round-trip tests.
- **Vision:** metric functions tested on stored landmark sequences (no camera needed); the model
  pipeline tested manually in spike S3 and P1-18.
- **App:** manual checklist per milestone, plus the end-to-end session in P1-29.
- **Phase 2 onward:** validate CPPS, HNR and formants against Praat (`parselmouth`) on the same files;
  tolerance documented per metric.

## 9. Phases 2–5 (outline)

Phase 2 now has its own detailed plan: `docs/plan-phase2.md` (2026-11-29). Phase 5 went next and has its own plan too: `docs/plan-phase5.md` (2026-11-29).

### Phase 2 — diagnosis
Tone metrics (CPPS, SPR, HNR, H1–H2), LPC formants and apparent vocal tract length, vibrato; diagnostic
battery (research 2.1); breath metrics (max phonation time, s/z, decay, inhale gaps); mouth opening
from F1 cross-checked with the camera; passaggio map; voice type estimate (research 15.1); style
profiles (15.2); problem ranking, probes and the problem table; personal noise bands; cold takes for
retention; pitch discrimination test; AGC check; neural pitch re-analysis after takes; skill v1 with the
problem catalog.

### Phase 3 — speaking
Presentation module (pitch variability, rate, pauses, fillers, sentence-end energy, projection with the
virtual listener, intent cards, own talk text); reading passages written for the project; English
Whisper via `whisper-rs`; optional pitch/resonance shaping with strain gates (15.3).

### Phase 4 — body and art
Hand tracking (gesture drills), shoulder tracking (breath), blendshape model; tension vs. expression;
mirror mode with fading alerts; contrast and constraint drills; expression analysis and reference
comparison (DTW); echo canceller for sing-along on speakers; personal experiments (n-of-1) with
randomization and analysis in the skill.

### Phase 5 — ear training
Pitch discrimination staircase, interval and melody sing-back, interval identification, drone
intonation, scale degrees, chord quality; spaced repetition per item; "imagine first" variant.

## 10. Spike outcomes (2026-11-28)

All five spikes are done; details in `docs/spikes/`.

| Spike | Outcome | Plan change |
|---|---|---|
| S1 audio | Stable through PipeWire (0 errors, 0 drops); speaker timing 4.4 ms and trustworthy; Bluetooth latency reported but changes per connection; AirPods silently took over the default input once | Native PipeWire host, explicit mic by node name, Bluetooth-input warning (P1-04); per-session Bluetooth latency (P1-09) |
| S2 pitch | McLeod best for live use on synthetic voices; on real voice it makes octave-up errors when the 2nd harmonic dominates | Own MPM + octave check + relative gate; pYIN for logged tracks (P1-05) |
| S3 camera | 30 fps, face found 100%, mouth opening monotonic; brows weak via landmarks; jaw drop not monotonic | Blendshapes for brows, head pitch for chin lift, mouth opening as primary (P1-18, P1-19) |
| S4 leak | Speaker tones as loud as the voice in the mic | Call-and-response stays the default; sing-along only with headphones (echo canceller in phase 4) |
| S5 licenses | Apache-2.0 MediaPipe ONNX files pinned with hashes | `vcoach models fetch` uses the pinned list |
| Gain | 27% too quiet, 100% clips, 50% close | App sets and fixes the mic gain in setup (P1-07) |

## 11. Decisions for phase 1 (2026-11-28)

- App name in the UI: "Vocal Coach" for now (repo is `ClaudeHelpMeSing`); CLI stays `vcoach`.
- License: dual MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`), the Rust ecosystem convention.
  Downloaded model files keep their own licenses (spike S5).
- Audio recording is on by default and stays local; video is never stored.
- Mic level (P1-07): the app leaves the system mic volume at the level it chose instead of restoring
  the old one on exit (a restore would be skipped on Ctrl-C or a crash, so it could not be relied on).
  The level check runs on first use of a mic and on request, never silently in the background.
- FLAC encoder (P1-08): `flacenc` 0.5 (pure Rust, Apache-2.0). 10 s of 48 kHz 24-bit mono encodes in
  ~6 ms to ~60% of raw size. Its STREAMINFO reports the short last block as the minimum block size,
  which makes libFLAC warn that the file is not seekable; set both block sizes to the encoder's block
  size before writing (`stream_info_mut().set_block_sizes(bs, bs)`), after which `flac -t` passes.
- Playback output (P1-08): the system default sink at session start (where the user expects sound),
  opened by node name so the device and its delay stay known; `--out` overrides. Laptop speakers get
  the laptop voicing; anything else gets full-range tones.
- Output delay (P1-09): pitch drills are call-and-response, so the output delay only matters for
  timing drills. Laptop speakers: trust the timestamps (+4.4 ms acoustic). Bluetooth: the reported
  delay is too low by 50–70 ms and changes per stream, so timing drills must run the click test (if
  the mic can hear the output) or a tap-along calibration at the start of the session.
- Camera capture (P1-17): the `v4l` crate (V4L2) instead of `nokhwa`, because `nokhwa` does not
  hand out the driver's per-frame capture timestamps, and those share the audio clock, which lines
  face and pitch up to the millisecond. It also avoids `nokhwa`'s C JPEG library; `zune-jpeg` (pure
  Rust) decodes a 640×480 frame in about 1 ms (release). Linux only, like the rest of phase 1.
- Minimum Rust version 1.92 (P1-18): ONNX Runtime's crate (`ort` 2.0.0-rc.15, pinned exactly
  because release candidates change the API) needs it; the system toolchain is newer.
- `vc-vision` features (P1-18): `camera` and `face` (ONNX Runtime) are optional, so `vcoach` uses the
  model list and checksums without linking ONNX Runtime. The app enables `face`.
- No session start form (2026-11-28): the app does not ask about sleep, water, voice use, illness or
  energy before a session. The `context` key and its index columns were removed. Without that
  context, the coach separates real change from a bad day by the personal noise band alone.
- Face values in the logs (P1-21): `face.csv` and the face summary keys are changes from the neutral
  face in effect when the take was recorded; takes before any neutral recording hold raw values, and
  each take's `face_baseline` says which. The neutral face itself is in `setup.neutral_face`. No
  camera preview for now (optional in the plan): the meters are enough, and the app never shows or
  keeps video.

## 12. Known issues

| Found | Issue | Suspects (unverified) |
|---|---|---|
| 2026-11-28, user | Very low sung notes are not captured on the pitch lane | **Fixed 2026-12-02:** measured with `examples/low_notes.rs` on all 102 takes of the user's five sessions and the spike recordings, against offline pYIN by pitch band. The tracker itself was not the problem: from 80 to 125 Hz (E2–B2) it gave a pitch on about 99% of the frames pYIN hears, never dropped one for an unclear period, and on synthetic voices (with or without a fundamental) it tracks down to 62 Hz (B1), below the user's lowest note (F2). The losses came from the **voicing gate**, set 10 dB above the room floor: in the noisiest session (floor −34 dBFS, gate −24) it cut 4–9% of the sung frames, soft low notes most. The gate is now 5 dB above the floor (`SilenceReport::GATE_MARGIN_DB`): 99.4–100% tracked in every session, and the clarity check alone keeps silence and loud white or fan-like noise at 0% voiced. Left: vocal fry at the very bottom has no stable period and is still not drawn (by design); notes below 60 Hz (`fmin`) are not reported |
| 2026-11-28, P1-13 test | A clean synthetic C3 (130.8 Hz, strong fundamental) played through the laptop speakers was tracked at 65.3 Hz, one octave **down**, for its whole 1.5 s, very steadily (1.4 cents) | The NSDF double-period octave check (margin 0.02) doubles the period when NSDF at 2T edges out T, which can happen for very periodic sounds (speaker tones, maybe very steady low notes) where both peaks are near 1. Real voices tested at 0% (P1-05), but this may also explain some low-note trouble. Next step: replay the take's FLAC through `eval_pitch`, compare margins, and consider requiring the 2T peak to beat T by a margin that scales with how close T's peak is to 1. **Update 2026-12-02:** mostly gone since the octave hold (2026-11-29): on the user's takes the reference C3 from the speakers reads 130.8 Hz, with single frames at 65.4 Hz now and then (offline pYIN is the one that reads it an octave down there). Those frames fall in the listen stage, which the lane hides and scoring ignores |
| 2026-11-29, user | While singing a held note, the line sometimes dropped (or jumped) an octave for a moment | **Fixed:** on steady notes the NSDF peaks at T and 2T are both near 1 and the 0.02-margin octave check flickered (9.6% of frames on a held G#3). The check now holds the octave of the median pitch of the last 150 ms unless the other octave wins by 0.10 (`octave_hold_margin`). On 50 drill takes, octave errors went from 0.6% to 0.2% of frames against pYIN (most of the rest is pYIN on fading speaker tones); spike recordings stayed at 0%. `eval_pitch -- --total a.wav b.wav …` scores many recordings together. |
