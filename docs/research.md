# Vocal Coach — Research Notes

Status: research draft, 2026-11-28. Nothing is built yet.

Goal: a native Linux desktop app, written in Rust, that listens to (and optionally watches) me while I
practice singing, speaking and ear training. It logs everything it measures, and an agent-agnostic skill
reads those logs and coaches me the way a human voice teacher would: spot the real problem, explain it,
prescribe a drill, and check whether the drill worked.

## 0. Summary of findings

- **Nothing to fork.** No open-source project covers voice + ear + body feedback on Linux. The closest
  pieces are a browser singing trainer with good exercise design but no license
  (`dtomkatsu/singing-trainer`), a Mac-only Rust/Tauri song trainer (`OnKey`, MIT) and classic ear
  trainers (KDE Minuet, GNU Solfege). We build our own and borrow ideas, not code, from unlicensed
  projects.
- **The hard technical parts are solved in Rust.** Audio I/O (`cpal`), pitch tracking (`pitch-core`
  with pYIN/SWIPE' and optional CREPE/RMVPE/FCPE models), FFT (`realfft`), GUI (`egui`), webcam
  (`nokhwa`), ONNX inference (`ort`) and speech recognition (`whisper-rs`) all exist and are maintained.
- **What a real coach notices is mostly measurable.** Pitch, breath, mouth opening and facial tension
  each have an audio signal, a camera signal, or both (section 2). The app's core job is to "hunt"
  problems: run a fixed test battery, rank what is off, and confirm each suspicion with a targeted
  probe before prescribing a fix.
- **Feedback design matters more than metrics.** Real-time visual pitch feedback helps beginners, but
  constant feedback breeds dependence. Feedback should fade (blind trials) as skill improves.
- **Round 2 (section 14) adds the science of learning on top of measurement:** hearing and singing a
  pitch are separate skills; retention (a cold take the next day) is the real progress measure;
  day-to-day noise must be known before claiming change; indirect cues (external focus, imagery,
  characters, "reach that listener") often beat literal instructions; and practice can be run as
  personal experiments (n-of-1 trials).
- **Logs are the API.** The app writes plain files (JSON/CSV/Markdown + SQLite) and a CLI produces
  compact digests. Any agent that can run a shell command and read files can coach from them.

## 1. Prior art

| Project | What it is | Useful for us | Limits |
|---|---|---|---|
| [dtomkatsu/singing-trainer](https://github.com/dtomkatsu/singing-trainer) | Browser trainer: voice report, ring trainer, blind matching, timing, SOVT warm-up | Best exercise design found; research notes on metrics | No license (ideas only), iPhone-focused, 3 months old |
| [OnKey](https://github.com/dsmurrell/onkey) | Rust + Tauri song trainer, CREPE + vocal separation | Architecture reference, MIT | Apple Silicon only, song karaoke not coaching |
| [Performous](https://github.com/performous/performous) | Karaoke game, native Linux | Song practice | Game, no diagnosis |
| [UltraSinger](https://github.com/rakuri255/UltraSinger) | Turns songs into UltraStar note charts | Could generate song exercises later | Python, offline tool |
| [KDE Minuet](https://github.com/KDE/minuet), [GNU Solfege](https://www.gnu.org/s/solfege/) | Ear training | Exercise catalogs | Click-to-answer, no singing |
| [Nootka](https://github.com/SeeLook/nootka) | Sight-reading with sung/played input | Shows sung-answer ear training works | Notation focus |
| [pytch](https://github.com/pytchtracking/pytch) | Python real-time pitch analysis | Reference only | Small project |

Avoid: several GitHub "ear training 2026" repos with keyword-stuffed names and inflated stars look like
malware bait.

## 2. Problem hunting: how the app finds what a coach would find

A human coach watches and listens, forms a hunch ("you run out of air", "you don't open your mouth",
"your face tenses up on high notes"), tests it ("sing it again through a straw"), and only then
prescribes. The app copies that loop:

1. **Screen** — a fixed diagnostic battery (about 8 minutes, run weekly and on demand) records every
   signal under the same conditions so results are comparable over time.
2. **Rank** — each metric is compared with a target range and with my own baseline. Cross-signal
   patterns are checked (for example: does pitch go flat exactly when loudness drops at the end of a
   phrase? does jaw opening stop growing as pitch rises?).
3. **Hypothesize** — the top findings become named problems with a confidence level and the evidence
   behind them.
4. **Probe** — each hypothesis gets a short confirming exercise. If the problem disappears under the
   probe (for example, flat endings vanish when the phrase is shortened), the hypothesis gains weight.
5. **Prescribe** — drills for the confirmed problems, written into a practice plan.
6. **Re-measure** — the same metric is tracked in later sessions; the plan is adjusted.

### 2.1 Diagnostic battery (draft)

| # | Task | Mainly measures |
|---|---|---|
| 1 | Sustained /a/ at a comfortable pitch, as long as possible | Max phonation time, steadiness, CPPS, loudness decay |
| 2 | Sustained /s/ and /z/, as long as possible | s/z ratio (breath vs. fold closure) |
| 3 | Slow siren from lowest to highest note and back | Range, register breaks, jaw/face changes with pitch |
| 4 | Sustained /a/ on low, middle and high notes (3 s each) | Pitch stability, ring (SPR), mouth opening vs. pitch |
| 5 | Vowel ladder /i e a o u/ on one note | Formants (vowel space), mouth shape per vowel |
| 6 | Messa di voce (soft → loud → soft) on one note | Breath control of loudness, pitch stability under dynamics |
| 7 | Five-note scale and two interval jumps, sung back after hearing them | Pitch accuracy, onset accuracy |
| 8 | A fixed song phrase (my choice) | Real-world phrasing, breath placement |
| 9 | Fixed reading passage (about 45 s) | Speaking pitch, range, rate, pauses, CPPS in speech |
| 10 | 60 s free speech on a prompt | Same in natural speech, fillers, uptalk, fry |

### 2.2 Problem catalog (first version)

| Problem | Audio evidence | Camera evidence | Probe | Typical drills |
|---|---|---|---|---|
| Inaccurate pitch | Median cents error, % of notes within a staged tolerance (±50 → ±15 cents, see 14.3) | — | Same notes with vs. without the live pitch display | Pitch matching, then blind matching, sirens to target |
| Flat or sharp phrase endings | Pitch drift in the last 20% of phrases, correlated with loudness drop | — | Same phrase split in two (more air) | Phrase-extension ladder, sustained /s/ with steady flow |
| Weak breath control | Short max phonation time (<10 s is a warning sign), high s/z ratio, loudness decay slope on sustains, wobbly loudness in messa di voce, frequent mid-phrase breaths | Shoulders rise on inhale (clavicular breathing) | Messa di voce with live loudness line | Timed hiss, straw phonation at steady loudness, messa di voce, breath-placement marking in songs |
| Mouth not opening enough | Low F1 on open vowels (/a/), small vowel-space area, F1 not rising with pitch | Lip gap and jaw drop normalized by face size; jaw opening vs. pitch curve | Sing /a/ with an on-screen jaw-opening target | Vowel ladder with mouth-opening target, "open on the way up" sirens |
| Facial tension ("mimics") | Pressed sound often follows (low CPPS, harsh onsets) | Brow raise, squint, lip-corner pull, chin lift on high notes, measured as face blendshape values vs. pitch | Same high note with a "relaxed face" overlay | Mirror mode with tension alerts that fade out over time |
| Pressed or breathy tone | CPPS low; H1–H2 contrast; harsh onset (very fast loudness rise) or breathy onset (slow rise + noise) | — | Straw phonation then repeat | Straw/tube phonation, onset drills |
| Register break | Sudden pitch jump + spectral change during sirens at a consistent note | Sudden jaw/face change at the same note | Siren on /u/ through a straw | Lip trills and straw sirens through the break |
| Little ring / projection | Low energy in the 2–4 kHz band (singing power ratio) | — | Twang/"ng" version of the same note | Ring ladder (borrow idea from dtomkatsu) |
| Vibrato issues | Rate outside about 4.5–7 Hz, extent too wide (wobble) or none | Jaw shaking with vibrato (jaw vibrato) | Sustain straight tone, then let vibrato start | Straight-to-vibrato drills |
| Monotone speech | Low pitch variability in semitones | — | Read the same text "as if to a child" | Intonation contour drills |
| Speaking too fast / too many fillers | Syllables per second, pause stats, filler count (needs speech recognition) | — | Read with pause markers | Pause drills, slow-reading pacing |
| Vocal fry / trailing off | Share of creaky frames, loudness drop at sentence ends | — | Read with "lift the last word" instruction | Sentence-end energy drills |

Notes:
- **Mouth opening has two independent signals.** Jaw opening raises the first formant (F1), so the app
  can estimate it from audio alone. The camera gives a direct measurement. Using both lets the app work
  without a camera and check one signal against the other.
- **Breath has no direct sensor.** Without a belt or spirometer we infer it from phrase lengths,
  loudness decay, inhale gaps (silence + broadband noise between phrases), and shoulder movement on
  camera. That is enough to rank "breath is likely the issue" but not to measure lung volume.
- **Facial tension is only meaningful relative to me.** Brow raise on high notes is common; the app
  looks at how much face values change with pitch compared with my own relaxed baseline, not at fixed
  thresholds.
- Video is never stored by default. Only the landmark/blendshape time series is logged.

## 3. Singing voice: what to measure and practice

**Metrics** (computed per take, logged per frame where useful):
- Pitch: cents error against target, % within ±25 / ±50 cents, onset error (cents in the first 150 ms),
  steadiness (standard deviation in cents during the stable part of a note), drift over the note.
- Vibrato: rate (Hz) and extent (cents).
- Range: lowest/highest comfortable pitch, with relative loudness at each — a simplified voice range
  profile (phonetogram). Track it over time, measured the same way each time.
- Tone: CPPS (cepstral peak prominence, the most robust "clear vs. breathy/rough" measure), HNR, singing
  power ratio (strongest peak in 2–4 kHz vs. 0–2 kHz), H1–H2 only as a within-take contrast.
- Breath: phrase durations, inhale gaps, loudness decay slope on sustains, max phonation time.
- Articulation: F1/F2 per vowel, vowel-space area.

**Evidence that shapes the design:**
- Real-time visual pitch feedback improved pitch accuracy more than auditory-only training in a
  controlled study of poor-pitch adult singers; beginners benefit more than advanced singers. Some
  studies show no effect, and feedback without right/wrong knowledge of results did not help. Design
  consequence: always pair the display with a clear score, and use blind trials so gains transfer.
- Trained singers show more energy around 2.5–3.5 kHz (singer's formant / ring). Evidence on SPR as a
  trained-vs-untrained marker is mixed, so treat it as a personal trend, not a grade.
- Straw and tube phonation (semi-occluded vocal tract exercises) have the best mechanistic support for
  warm-up and efficiency; controlled singer studies are small. Lip trills performed similarly in one
  small study.

**Exercise catalog (v1):** pitch matching (seen → blind), sirens to a target, five-note scales, arpeggios,
interval jumps, sustains with steadiness timer, messa di voce, vowel ladder, straw/lip-trill warm-up,
song phrase practice against a reference melody (later: generate from songs with UltraSinger-style
tools).

## 4. Speaking voice: what to measure and practice

**Metrics:**
- Pitch level: median F0 (Hz and note), and how it compares with my comfortable singing range.
- Pitch variability: standard deviation in semitones over a passage (monotone detector); pitch range.
- Rate: syllables per second (de Jong & Wempe method: loudness peaks that are voiced) and words per
  minute (from speech recognition).
- Pauses: count, median length, pause-to-speech ratio; filled pauses ("uh", "um") via recognition.
- Loudness: mean and variation (relative only — the mic is not calibrated); sentence-end drop.
- Quality: CPPS on connected speech (thresholds differ from sustained vowels), share of creaky frames
  (vocal fry), terminal rises (uptalk).

**Evidence:**
- Perceived charisma correlates with higher pitch variability and range and a fast-but-not-too-fast
  rate; fewer filled pauses help. Findings vary by language and sex, so targets must be personal and
  language-aware.
- Clinical voice therapy evidence (resonant voice therapy, vocal function exercises, tube phonation) is
  moderate and mostly from people with voice disorders; it supports the exercises as safe and useful,
  not as guaranteed improvements for healthy voices.

**Exercise catalog (v1):** fixed reading passage (re-read weekly for comparison), intonation contour
imitation, pause-marked reading, pacing to a target rate, sentence-end energy, resonant "mm-hm"
humming into speech, free-speech prompts with filler counting.

## 5. Ear training

- A 2026 scoping review of 35 studies concludes that structured interval training improves pitch
  discrimination and strengthens the link between hearing and singing. Transfer from scale drills to
  real songs is not automatic, so exercises should end in musical context.
- Design: **answer by singing** wherever possible (the app hears the answer), with click answers only
  for chord/harmony recognition.
- Exercises: single-pitch match after a delay (audiation), interval sing-back, interval identification,
  melodic sing-back (3–8 notes), singing against a drone (intonation in context), scale-degree
  recognition in a key, chord quality recognition.
- Scheduling: each item (for example "major sixth up from C4") gets its own difficulty record and is
  repeated on a spaced-repetition schedule; an adaptive staircase sets difficulty within a session.

## 6. Learning-science rules for the whole app

1. Short daily sessions beat long rare ones; default session 15–20 minutes.
2. Feedback fades: full live display → summary after each take → blind trials. The coach decides the
   level per skill from recent accuracy.
3. Every take ends with knowledge of results (score + one sentence of what to change).
4. Adaptive difficulty: aim for roughly 70% success per drill.
5. One focus per session, chosen from the problem ranking; warm-up and a short "fun" block around it.
6. Listening back to recordings is part of practice, not an extra.

## 7. Measurement caveats

- **The mic is not calibrated.** Absolute loudness (dB SPL) is unreliable; use relative loudness and
  within-take differences. Keep mic distance constant; the app should ask for a calibration hum.
- **Rooms distort quality measures.** Jitter and shimmer are unreliable outside good acoustic
  conditions; shimmer is very sensitive to reverberation, while CPPS stays stable. Prefer CPPS.
- **Compare like with like.** Ring and breathiness change with pitch and vowel, so compare the same
  task on the same note and vowel.
- **CPPS thresholds depend on the algorithm.** Published cut-offs differ between Praat and other tools
  (for example 14.45 dB for Praat on sustained /a/). Validate our implementation against Praat on test
  recordings and use personal trends rather than clinical cut-offs.
- **Face values depend on camera angle and light.** Normalize by face size, require a short neutral
  calibration at the start of each camera session, and warn when the face is turned too far.

## 8. Tech stack (Rust)

Versions checked on crates.io on 2026-11-28.

| Need | Choice | Notes |
|---|---|---|
| Audio in/out | `cpal` 0.18 | PipeWire/ALSA on Linux; separate real-time thread, lock-free ring buffer to the UI |
| Live pitch | `pitch-core` 0.1 (pYIN, SWIPE', Praat-style autocorrelation) | Pure DSP, no models. Young crate (pre-1.0), so wrap it behind our own trait; fallback `pitch-detection` 0.3 (McLeod/YIN) |
| Accurate re-analysis of takes | `pitch-core-onnx` (CREPE, RMVPE, FCPE, SwiftF0) via `ort` 2.0 rc | Runs after each take, not live; models are about 570 MB total, download on demand |
| Spectrum, cepstrum | `realfft` 3.5, `rubato` 5.1 for resampling | CPPS, SPR, HNR, LPC formants written by us (no maintained Rust crate for formants) |
| Reference tones, drones | `fundsp` 0.23 or a small custom synth | Piano-like and sine tones; latency-compensated |
| GUI | `egui` / `eframe` 0.37 + `egui_plot` | Immediate mode suits a 60 fps scrolling pitch lane; only repaint continuously while a drill is running |
| Webcam | `nokhwa` 0.10 (V4L2) | Optional; app must work fully without a camera |
| Face landmarks | MediaPipe Face Mesh v2 + blendshape model, as ONNX via `ort` | 478 landmarks; mouth/jaw/brow values. Known weakness: very wide open mouths — test on my own footage |
| Shoulders (breath) | A pose model as ONNX (MediaPipe Pose or similar) | Only shoulder and neck points needed |
| Voice activity | Silero VAD as ONNX, or `webrtc-vad` | Phrase segmentation and inhale gaps |
| Speech recognition | `whisper-rs` 0.16 (whisper.cpp) | Word timestamps → words per minute, fillers; runs after the take |
| Storage | `rusqlite` 0.43, `serde_json`, `csv`, FLAC/WAV writer | See section 9 |
| Reference checks in tests | Python `parselmouth` (Praat) | Test-only, to validate CPPS/HNR/formants against Praat |

Architecture sketch: `audio` (capture + playback) → `analysis` (frame features, take features) →
`exercises` (drill state machines) → `ui` (egui) and `log` (files + SQLite). A separate `vcoach` CLI
binary reads the logs. Camera runs on its own thread and feeds timestamped face/pose frames into the
same analysis bus.

## 9. Logging design (the coach's input)

Everything lives under `~/.local/share/vocal-coach/`:

```
coach.db                       SQLite index: sessions, takes, metrics, problems, plans
sessions/2026-11-28T19-05_<id>/
  session.json                 schema-versioned summary: drills, settings, per-take metrics, flags
  takes/001-pitch-match.json   per-take detail: target notes, scores, problem evidence
  takes/001-pitch-match.csv    frame series: t, f0, cents_err, loudness, voiced, f1, f2, jaw_open, brow_up ...
  takes/001-pitch-match.flac   optional audio (setting; on by default, video never stored)
digest/
  latest.md                    last session in under ~1,500 tokens
  week.md                      7-day trends + current problem ranking
  problems.md                  open hypotheses with evidence and confidence
plan/
  current.json                 practice plan written by the coach, read by the app
  history/                     previous plans
```

Rules:
- Every JSON file has `schema_version`; the schema is documented in the repo and in the skill.
- Digests are written in plain language with numbers and units, so an agent needs no code to read them.
- The CLI gives agents a stable interface: `vcoach digest --since 7d [--json]`,
  `vcoach session show <id>`, `vcoach metric <name> --since 30d`, `vcoach problems`,
  `vcoach plan validate <file>`, `vcoach plan apply <file>`.
- Frame CSVs are for deep dives only; the skill tells agents to start from digests.

## 10. Agent-agnostic coaching skill

- **Format:** the Agent Skills open standard (a folder with `SKILL.md` + reference files), now governed
  by the Agentic AI Foundation and read by Claude Code, OpenAI Codex, Cursor, GitHub Copilot and others.
  Install locations differ per agent; the repo ships an install script that links the folder into each
  agent's skills directory, plus an `AGENTS.md` pointer for agents without skill support.
- **Contents:**
  - `SKILL.md` — when to use it, the coaching loop (read digest → check problems → explain → write plan),
    tone (direct, one focus at a time), and safety rules.
  - `references/metrics.md` — every metric: meaning, how it is computed, personal-trend interpretation,
    caveats.
  - `references/problems.md` — the problem catalog from section 2 with probes and drills.
  - `references/drills.md` — drill IDs and parameters the app understands.
  - `references/plan.schema.json` — the plan format; the agent validates with `vcoach plan validate`.
- **Closed loop:** the agent writes `plan/current.json` (focus, drills with parameters, feedback level,
  probes to run). The app shows it as "Today's plan" and logs results against it, so the next coaching
  session can see whether the prescription worked.
- **No vendor lock-in:** the skill relies only on reading files and running the CLI.

## 11. Health and safety guardrails

- No safe daily vocal dose has been established for singers, and vocal load effects can show up
  24–72 hours later. The app tracks phonation time per day and per session and warns on sudden spikes
  rather than enforcing a fixed limit.
- The coach never diagnoses. Pain, hoarseness lasting more than two weeks, or sudden loss of range means
  "see a laryngologist or speech-language pathologist", and the skill says so.
- High-effort drills (loud, high, long) are capped per session and always preceded by a warm-up.

## 12. Open questions (answered in section 15)

1. Project name (working name `vocal-coach`, CLI `vcoach`).
2. My goals: voice type and genre for singing; goal for speaking (presentations, a second language,
   pitch/resonance change, general clarity).
3. Speech recognition languages (English, German, Turkish?).
4. Camera: use it from day one or add it in a later phase?
5. Which agents will run the skill (Claude Code, Codex, others)?

## 13. Proposed phases

Updated after the decisions in section 15 (camera moved to phase 1):

1. **Core:** audio engine, live pitch lane, face tracking (mouth/jaw, tension), pitch matching /
   sirens / scales, cue variants, logging, `vcoach digest`, skill v0.
2. **Diagnosis:** diagnostic battery, breath and tone metrics, mouth opening from audio (F1) and camera,
   voice type estimate, style profiles, problem ranking and probes, plan loop.
3. **Speaking mode:** presentation module, reading passages, free speech, English speech recognition;
   optional pitch/resonance shaping.
4. **Body and art:** hand-gesture and shoulder tracking, expression analysis, reference comparison,
   personal experiments (n-of-1).
5. **Ear training:** pitch discrimination test, sung answers, spaced repetition, drone intonation.

## Sources

- Visual feedback and pitch accuracy: [Psychology of Music 2021](https://journals.sagepub.com/doi/10.1177/03057356211026730), [PMC8297736](https://pmc.ncbi.nlm.nih.gov/articles/PMC8297736), [Pfordresher lab](https://ubwp.buffalo.edu/apal-pfordresher/research/music-education/), [Wilson thesis](https://ses.library.usyd.edu.au/handle/2123/1526)
- CPPS and acoustic measures: [Murton et al. 2020](https://pmc.ncbi.nlm.nih.gov/articles/PMC7893528), [reverberation robustness](https://pmc.ncbi.nlm.nih.gov/articles/PMC11673399), [CPPS + RFF](https://sites.bu.edu/stepplab/files/2022/03/2021_JSLHR-21-00466.pdf)
- Singer's formant / SPR: [Hunter, Švec & Titze](https://pmc.ncbi.nlm.nih.gov/articles/PMC2763406), [carrying power](https://hal.archives-ouvertes.fr/hal-00530207), [trained vs. untrained voices](https://read.qxmd.com/read/11021498/perceptual-and-acoustic-study-of-professionally-trained-versus-untrained-voices)
- Voice therapy and SOVT: [RVT systematic review](https://apps.asha.org/EvidenceMaps/Articles/ArticleSummary/f5e61493-706f-4844-9d32-cb881c139349), [SOVT review](https://pmc.ncbi.nlm.nih.gov/articles/PMC4610291), [straw vs. lip trill in singers](https://voicefoundation.org/view/2025-abstracts/entry/3014/)
- Speech and charisma: [DAGA 2017](https://pub.dega-akustik.de/DAGA_2017/data/articles/000256.pdf), [Kiel dissertation 2024](https://macau.uni-kiel.de/servlets/MCRFileNodeServlet/macau_derivate_00006497/Berger_2024_Dissertation_final.pdf), [Speech Prosody 2018](https://www.isca-archive.org/speechprosody_2018/mixdorff18b_speechprosody.pdf)
- Speech rate: [de Jong & Wempe 2009](https://dx.doi.org/10.3758/BRM.41.2.385), [hugoquene/tempo](https://github.com/hugoquene/tempo)
- Ear training: [Frontiers in Psychology 2026 scoping review](https://www.frontiersin.org/journals/psychology/articles/10.3389/fpsyg.2026.1740840/full)
- Voice range profile: [NATS VRP resource](https://www.nats.org/_Library/Science_Informed_Voice_Pedagogy_Resource/Voice_Range_Profile_docx.pdf), [VRP protocol review](https://pubs.asha.org/doi/10.1044/2020_AJSLP-20-00023)
- Vocal dose: [PMC4782153](https://pmc.ncbi.nlm.nih.gov/articles/PMC4782153), [Schloneger & Manternach](https://www.vocology.utah.edu/_resources/documents/technology_translated_to_teaching_exploring_vocal_dosimetry_schloneger_manternach.pdf)
- Breath: [MPT](https://voicedoctor.net/maximum-phonation-time/), [s/z ratio](https://pubs.asha.org/doi/abs/10.1044/1058-0360.0601.65), [Cleveland, NATS](https://www.nats.org/_Library/Kennedy_JOS_Files_2013/JOS-055-1-1998-047.pdf)
- Jaw opening and F1: [JSLHR 2025](https://pubs.asha.org/doi/10.1044/2025_JSLHR-25-00185), [Strycharczuk & Kirkham 2025](https://samkirkham.github.io/pdf/StrycharczukKirkham2025.pdf)
- Face and tension: [Face Mesh v2 ONNX](https://huggingface.co/fernandotonon/QtMeshEditor-facemesh-onnx), [MediaPipe Face Landmarker](https://developers.google.com/edge/mediapipe/solutions/vision/face_landmarker/web_js), [singer facial expression tool (AIST)](https://staff.aist.go.jp/m.goto/PAPER/SMC2019lin.pdf), [Manternach, imitation of tension](https://acda-publications.s3.us-east-2.amazonaws.com/IJRCS/volumefour/ijrcs4_1_manternach.pdf)
- Agent Skills: [agentskills.io](https://agentskills.io/), [AAIF donation](https://www.anthropic.com/news/donating-agent-skills-to-the-agentic-ai-foundation)
- Rust crates: [pitch-core](https://github.com/gzivdo/pitch-core), [cpal](https://github.com/RustAudio/cpal), [egui](https://github.com/emilk/egui), [ort](https://github.com/pykeio/ort), [whisper-rs](https://codeberg.org/tazz4843/whisper-rs)

---

## 14. Research round 2: scientific gaps and how they change the design

Round 1 covered *what to measure*. Round 2 asked what a voice scientist would say is missing. Each item
below ends with the design change it causes.

### 14.1 Hearing a pitch and singing it are separate skills

Poor-pitch singing is usually not a hearing problem. Pfordresher and colleagues found that inaccurate
singers often discriminate pitch as well as accurate singers; the failure is in mapping a heard pitch
onto the right vocal action (a "vocal pitch imitation deficit"). Singing accuracy and pitch
discrimination were largely unrelated in their 2019 study.

**Design change:** the battery gets a separate **pitch discrimination test** (adaptive "higher or
lower?" with no singing). The coach then knows which skill to train: perception (ear drills) or
perception-to-voice mapping (slides to target, imitation, imagery before singing).

### 14.2 Practice performance is not learning

Motor-learning research (Maas et al. 2008, applied to voice by Maxfield and others) shows:
- **Less frequent or summary feedback** gives better retention than constant feedback, even though it
  feels worse during practice.
- **Variable / random practice** (mixing targets) transfers better than blocked repetition of one
  target, while blocked practice suits the very first stage of learning a new skill.
- **Distributed practice** beats massed practice.
- Feedback can be about the outcome (knowledge of results: "12 cents flat") or about the movement
  (knowledge of performance: "your jaw closed on the high note"). Both have a role; KP is what a human
  coach mostly gives, and it is exactly what the camera and formant signals enable.

**Design changes:**
- Every session starts with a **cold take** of yesterday's focus drill, before warm-up feedback. That is
  the real learning measure (retention), and the coach trends it separately from in-session scores.
- Drill blocks move from blocked → random as accuracy rises.
- Feedback has explicit levels (continuous → after each take → summary every N takes → none) and the
  coach lowers the level as a skill stabilizes.
- Feedback messages are tagged KR or KP in the logs so the coach can see which kind helps me.

### 14.3 How in-tune is "in tune"?

Listeners tolerate roughly 10–40 cents of mistuning in sung notes; lay listeners start calling a note
out of tune at about 15–20 cents, musicians earlier. Older studies with isolated tones reported 50+
cents, but realistic melodies give the lower figures.

**Design change:** pitch targets tighten in stages (±50 → ±30 → ±20 → ±15 cents) instead of a fixed
±25. Transitions between notes (scoops, legato glides) are segmented out and scored separately, so an
expressive glide is not counted as a wrong note. A fast glide counts as legato; a slow one as
portamento.

### 14.4 Resonance strategy depends on style

Classical singers tend to keep the first formant (F1) near the fundamental on high notes, while belters
tend to put F1 near the second harmonic. Belting with unmodified "speech-like" vowels works only over
about a fifth before the vowel must change. Whether singers tune exactly to a harmonic is debated, but
the relationship between F1 and the lowest harmonics is measurable and useful as feedback (a 2026 tool,
"Finding Resonance", shows the distance from each formant to the nearest harmonic in cents).

**Design changes:**
- A **style setting** (classical / musical theatre-belt / pop / speech) changes targets.
- A resonance view shows F1 against F0 and 2·F0 over a siren. This connects directly to "open your
  mouth": opening the jaw raises F1, so on high notes the app can show whether my mouth opening keeps
  up with the pitch.

### 14.5 Registers (chest / mix / head)

Registers can be classified from audio. Two 2025 studies report good accuracy with spectrogram CNNs or
gradient boosting on simple features, but on small, specific datasets (male pop, 350 clips). The
passaggio region is the hardest to classify.

**Design change:** start with a heuristic register indicator (spectral slope, H1–H2, energy ratios) and
let me label a few takes ("this was chest, this was head"). Later, train a small personal classifier on
my own labels. The siren in the battery produces a **passaggio map**: where my breaks are, and whether
they move over time.

### 14.6 Larynx height (indirect)

A lowered larynx lengthens the vocal tract, which lowers all formants and narrows their spacing.
Singers lower the larynx by about 8 mm on average compared with speech-like phonation. There is no
standard formula, but apparent vocal tract length from formant spacing works as a relative measure.

**Design change:** track apparent vocal tract length on the same vowel and pitch as a "larynx rising on
high notes" indicator. Personal trend only, never a hard number.

### 14.7 Day-to-day noise: when is a change real?

Healthy voices measure worse in the morning, and acoustic measures vary within a day. Test-retest
reliability of most measures is only moderate (ICC around 0.6 over 10 sessions in 30 days); CPPS is
moderately reliable, noise-to-harmonics ratio the least reliable.

**Design changes:**
- Log **context** with every session: time of day, hours of sleep, water intake, voice use earlier that
  day (talking a lot, shouting), illness, alcohol or caffeine, optional mood/energy. *Dropped
  2026-11-28: no start form (plan section 11); only the time of day is logged.*
- The coach reports a change only when it falls outside my personal noise band (rolling mean ± a
  typical day-to-day spread from at least five baseline sessions). The skill must say "within normal
  variation" when it is.
- Compare sessions at similar times of day where possible.

### 14.8 Self-report counts as data

Validated questionnaires exist for singers. The EASE (Evaluation of Ability to Sing Easily) measures
perceived singing-voice function and has validated versions in several languages, with different item
counts and cut-offs per version. There is also the Singing Voice Handicap Index.

**Design changes:**
- Every take: one-tap **effort** and **ease** rating (0–10).
- Every session: short before/after check (ease, discomfort, fatigue).
- Monthly: a full questionnaire (check EASE licensing before bundling it; otherwise use our own short
  scale and say so).
- The coach correlates how I feel with what was measured; disagreement is itself a finding.

### 14.9 Turning practice into experiments (n-of-1 trials)

An n-of-1 trial is a crossover experiment on one person: baseline, randomized ordering of conditions,
and repeated switches, analyzed visually and statistically. A 2023 voice-training study used exactly
this kind of single-case design on healthy voices.

**Design change:** the coach can run **personal experiments**, for example:
- "Does a straw warm-up raise my CPPS and ease today?" → randomly assign warm-up type per day for
  2–3 weeks, compare.
- "Does live pitch display help me or make me dependent?" → alternate feedback levels, compare cold
  takes the next day.
- The app handles randomization and blinding of the order; the skill analyzes the results and reports
  effect size, uncertainty, and whether the difference beats day-to-day noise.

### 14.10 Warm-up, hydration and rest

- Warm-up evidence is mixed: singers consistently *feel* better (ease, effort), objective changes are
  inconsistent, and 5–10 minutes seems enough. → Keep warm-ups short, and treat "which warm-up works for
  me" as an n-of-1 experiment.
- Systemic hydration (drinking water) has the most consistent support for easier phonation, mainly on
  high pitches; nebulized saline shows little consistent benefit in singers. → Log water intake as
  context; no gadgets needed. *(Dropped with the start form, plan section 11.)*
- Vocal load effects can show up 24–72 hours later (round 1). → The coach looks at the previous days'
  load when interpreting a bad session.

### 14.11 Mental practice and audiation

Combining physical practice with mental rehearsal (auditory and motor imagery) or singing-through
improves performance; mental practice alone helps less than physical practice. Audiation (hearing the
music in the head before producing it) is central to music learning theory.

**Design changes:**
- An **"imagine first" drill variant**: hear target → silent imagery for 2 s → sing. Accuracy with
  and without the imagery step is logged (another natural n-of-1 test, and directly aimed at the
  perception-to-voice mapping from 14.1).
- **Quiet-day sessions** (when vocal load is high or I am ill): ear training and mental practice only,
  no singing.

### 14.12 Hearing myself: monitoring and latency

Delayed auditory feedback disrupts speech mostly at 50–200 ms; people notice asynchrony around 100 ms.
Trained singers' vibrato was not affected by 200–300 ms delay in one small study, but nobody has set a
safe headphone latency for singers.

**Design changes:**
- No live voice monitoring through headphones by default (open or one-ear headphones for reference
  tones); when monitoring is enabled, keep the round trip as low as the system allows and display it.
- Measure output→input latency once (the app plays a click and listens for it) so timing scores are
  corrected.
- Loud backing tracks make people push (Lombard effect), so accompaniment volume is logged.

### 14.13 The art layer: expression is measurable too

Expressive singing shows systematic variation in timing, dynamics and pitch (studies of famous singers
in Schubert songs); acoustic emotion cues in singing parallel speech; portamento is an underused
expressive tool. In song, **facial expression conveys emotion more accurately than the voice alone**.

**Design changes:**
- An **expression analysis** for song takes: dynamic contour per phrase, timing against the beat,
  vibrato onset, glides. Comparison with a reference performance (pitch, loudness and timing aligned
  with DTW) shows *how* my phrasing differs, not only whether notes were right.
- The face model must separate **tension** (brow strain, squint, jaw clench, chin lift tied to pitch)
  from **expression** (movement tied to the text and emotion). Not all facial movement is bad; the
  problem my coach saw is movement that follows pitch effort rather than meaning.

### 14.14 Optional hardware for breath (later, maybe)

Research setups measure breathing with chest and abdomen bands (respiratory inductance plethysmography)
plus a neck accelerometer for vocal dose. A 2025 paper used low-cost stretch sensors on belts instead.

**Design change:** keep the app's sensor layer open so a DIY breath belt (stretch sensors + a
microcontroller over USB serial) can be added later. That would turn "breath control" from an inference
into a measurement: rib-cage vs. abdomen movement, inhale depth, and how evenly air is spent through a
phrase. A neck accelerometer would also allow all-day voice-use logging. Not in the first phases.

### 14.15 Indirect cues: imagery, characters and "send your voice there"

Good coaches often avoid describing the mechanism. Instead of "open your jaw and raise your soft
palate" they say "sound like a movie villain"; instead of "be louder" they say "get your voice to the
back of the room". This has research behind it:

- **External focus of attention.** Across more than 180 motor-learning studies, focusing on the effect
  of a movement beats focusing on the body. In singing, Atkins and Duke found better expert-rated tone
  under external than internal focus instructions, in untrained singers (simple 3-note pattern) and in
  trained singers, where distant targets ("focus on a point far away") gave the best ratings and the
  biggest gain in resonance/ring. Some studies in other skills find the advantage only for experts or
  only for beginners, so the effect size is personal.
- **Imagery and metaphor.** A qualitative study of voice teaching found an advantage in mixing
  metaphorical and literal language. A choir study found singers liked combined language, but
  interpreted the same metaphor in different ways, and expert ratings did not differ. Controlled
  evidence is thin: what works is individual, which makes it ideal for measurement.
- **Imitation.** Imitating a sound draws on analogy rather than instruction; singers mirror what they see
  and hear (for example, conductors' gestures). No controlled study tests "imitate a character" as a
  method, but it is a common studio tool.
- **Distance changes voice naturally.** Speakers raise their voice by roughly 6 dB per doubling of
  distance to the listener and lengthen vowels; a 2026 virtual-reality study confirmed that listener
  distance is the main driver of vocal intensity. Aiming at a listener produces a whole coordinated
  change (loudness, spectrum, timing), not just "more volume".

**Design changes:**
- **Every drill has cue variants**, tagged by type: `literal` ("open your jaw more"), `external`
  ("send the sound to the far wall"), `imagery` ("sing with the space of a yawn"), `character`
  ("sound like a cartoon giant", "a stadium announcer"), and `self-model` ("match your take from
  Tuesday", played back). The app picks a cue; the take log records which one was used.
- **Virtual listener drill:** the screen shows a listener at 1 m, 5 m, 20 m or across a hall. My task is to
  "reach" them. Because the mic is not calibrated, "reaching" is judged from relative loudness against
  my calibration hum plus spectral tilt (louder effort brightens the spectrum), which together estimate
  vocal effort better than loudness alone. The same drill serves speaking (presentation in a big room)
  and singing (projection without pushing; checked against tension and CPPS so "farther" never means
  "strained").
- **Character and reference clips:** the app ships no copyrighted audio. I can add my own short
  reference clips (a character, a singer, my coach's demonstration). The reference comparison (pitch,
  loudness, timing, spectrum aligned with DTW) then shows how close my imitation got, and the
  character becomes a reusable cue ("the villain voice" = a saved target timbre).
- **Cue profile:** the coach compares results by cue type (same drill, same metric) and learns which
  kind of instruction works for me, as a running n-of-1 experiment. The skill then speaks to me in the
  cue style that works, and adds the literal explanation afterwards ("that worked because your jaw
  dropped about 30% more").
- **Self-model:** my own best takes are saved as models. Imitating your own good version is a target
  that is always reachable, and it connects directly to the perception-to-voice mapping in 14.1.

### 14.16 More indirect cue families

Beyond external focus, imagery and characters, voice teachers and motor-learning research use these.
Evidence strength is noted for each; "studio practice" means common in teaching but not tested in
controlled studies.

| Family | Examples | Evidence | What the app can do |
|---|---|---|---|
| **Analogy** (one picture replaces many rules) | "Sing the high note like throwing a ball over a fence"; "let the breath out like a slow leak in a tire" | Liao & Masters 2001: analogy learners held up better under a secondary task than learners given rule lists; later work mixed | Each drill can have one analogy cue; test it against literal cues (cue profile, 14.15) |
| **Natural (primal) sounds** | Yawn-sigh (open space), sob/whimper (thin, light folds), "hey!" call (belt/projection), "mm-hm" agreement hum (resonant voice), bratty "nyah" (twang/ring), owl "hoo" (head voice), surprise gasp (quick low breath) | Resonant voice therapy builds on "mm-hm"; sob voice is used in clinical therapy; the rest is studio practice | Library of sound "seeds" → slide from the natural sound into the target note; measure whether the target take keeps the seed's qualities (ring, CPPS, F1) |
| **Gesture and movement** | Hand rises with pitch, arm throws/arcs on leaps, walking while singing, pulling an elastic band on sustains | Gestures made solo singers more in tune (Brunkan); bigger gestures helped more than small ones; Curwen hand signs showed no clear benefit in children | Camera tracks a hand: "draw" the melody in the air while singing, and the app checks if pitch follows the hand; gesture on/off as an n-of-1 test |
| **Physical constraints** | Straw or tube, cork or two fingers between the teeth (forces jaw opening), finger on chin (stops jaw closing), singing lying on the back (belly breathing), hand on belly, candle flame that must not flicker | Straw/tube phonation has the strongest evidence (round 1); the others are studio practice | Drill variants "with cork", "lying down", "candle": the constraint does the teaching, the app checks the result (F1/jaw for the cork; steady loudness and breath noise for the candle) |
| **Negative practice / contrast** | Do it wrong on purpose, then right, and feel the difference (pressed → breathy → balanced; brows up on purpose → released; mouth almost closed → wide → in between) | Used in clinical voice therapy for hyperfunction; a randomized pilot trial is registered, no published efficacy yet | Contrast drills with three takes; the app shows all three side by side so I *see* and *feel* the difference. Fits facial tension and mouth opening well |
| **Intention and acting** | "Tell a secret", "comfort a child", "argue with someone", "announce a train" — the meaning changes the voice | Studio and acting practice; voice and emotion research shows systematic acoustic changes with intent | Intent cards on speaking and song drills; the app logs which intent produced which pitch range, loudness and timing |
| **Speech-to-song bridge** | Speak the line, then speak it on one pitch, then sing it ("sing like you talk") | Studio practice; matches the conversation-based therapy idea of practicing in real speech | Three-step drill; compares formants and CPPS between speech and singing to find where singing gets tense |
| **Changing what I hear** | Cup a hand behind the ear, sing into a corner, virtual big-hall reverb, masking noise | Voices change with auditory feedback (Lombard effect, altered-feedback research); teaching use is studio practice | Optional playback effects (hall reverb, light masking) as drill conditions; latency limits from 14.12 apply |
| **Variability on purpose** | Same phrase sad / happy / whispered / slow / fast / different vowels | Variable and random practice improves retention and transfer (motor-learning research, also tested in relaxed-phonation therapy) | "Shake-up" rounds that randomize the condition per take |
| **Games and targets** | Hit the star with the pitch line; keep a ball floating with steady breath | Visual targets are a kind of external focus; real-time visual feedback helps beginners (round 1) | Game skins for core drills, used early and then faded out like other feedback |

**Design consequence:** cues become a first-class part of the drill format: `cue_type` (literal,
external, analogy, imagery, character, natural-sound, gesture, constraint, contrast, intent,
speech-bridge, feedback-change, variability, game, self-model), the cue text, and any required prop.
The coach skill learns my cue profile from outcomes and from my 0–10 "this cue clicked" rating.

### 14.17 Remaining gaps (not researched yet)

- Nasality from a single microphone (normally needs a two-microphone nasometer).
- Diction / lyric intelligibility scoring (idea: run speech recognition on sung lyrics and compare
  with the known lyrics).
- Performance anxiety and its effect on breath and pitch.
- Harmony singing (holding a part against another voice) as an ear-training stage.

### Sources (round 2)

- Perception vs. production: [Pfordresher & Brown 2007](https://www.acsu.buffalo.edu/~pqp/pdfs/Pfordresher&Brown_2007_MP.pdf), [Pfordresher & Nolan 2019](https://ubwp.buffalo.edu/apal-pfordresher/wp-content/uploads/sites/79/2022/01/PfordresherNolan_2019_APC.pdf), [Pfordresher & Halpern 2013](https://www.acsu.buffalo.edu/~pqp/pdfs/Pfordresher&Halpern_2013_PBR.pdf), [PMC3817506](https://pmc.ncbi.nlm.nih.gov/articles/PMC3817506)
- Motor learning: [Maas et al. 2008](https://pubs.asha.org/doi/10.1044/1058-0360(2008/025)), [Maxfield dissertation](https://iro.uiowa.edu/esploro/outputs/doctoral/Application-of-principles-from-motor-learning-theory/9983776919202771), [Maxfield, improving feedback](https://vocology.utah.edu/_resources/documents/improve_learning_by_improving_feedback_maxfield.pdf), [PMC5544402](https://pmc.ncbi.nlm.nih.gov/articles/PMC5544402), [Aaron et al. 2026](https://sites.bu.edu/stepplab/files/2026/02/aaron-et-al-2026-practice-parameters-that-influence-vocal-motor-adaptation-in-altered-auditory-feedback-paradigms.pdf)
- Intonation tolerance: [Larrouy-Maestri 2019](https://link.springer.com/article/10.3758%2Fs13428-019-01225-1), [PMC6478636](https://pmc.ncbi.nlm.nih.gov/articles/PMC6478636), [Frontiers 2015](https://www.frontiersin.org/journals/human-neuroscience/articles/10.3389/fnhum.2015.00271/full)
- Formant tuning and belting: [Titze, formant shifts](https://vocology.utah.edu/_resources/documents/formant_frequency_shifts_titze.pdf), [vowel modification in belting](https://experts.arizona.edu/en/publications/acoustical-theory-of-vowel-modification-strategies-in-belting/), [Finding Resonance tool](https://warwick.ac.uk/fac/soc/al/research/baap2026/ladefoged/finding-resonance-a-tool-for-singers-and-phoneticians-to-explore-formant-tuning.pdf), [Henrich et al. 2011](https://hal.archives-ouvertes.fr/hal-00569451/file/Henrich_JASA_2011.pdf), [PMC2757425](https://pmc.ncbi.nlm.nih.gov/articles/PMC2757425)
- Registers: [Kim & Botha 2025](https://arxiv.org/abs/2505.11378), [Boratto et al. 2025](https://www.mdpi.com/2624-6120/6/1/9)
- Larynx and vocal tract length: [Mainka et al. 2015](https://www.ncbi.nlm.nih.gov/pmc/articles/PMC4505946/), [Lammert & Narayanan 2015](https://www.ncbi.nlm.nih.gov/pmc/articles/PMC4503663/), [Sci Rep 2022](https://www.nature.com/articles/s41598-022-05170-6)
- Variability and reliability: [JSLHR 2021 time-of-day](https://pubs.asha.org/doi/10.1044/2021_JSLHR-21-00018), [PMC5536725](https://pmc.ncbi.nlm.nih.gov/articles/PMC5536725), [PMC4558024](https://www.ncbi.nlm.nih.gov/pmc/articles/PMC4558024/)
- Self-report: [EASE development](https://ro.ecu.edu.au/ecuworks2013/125), [EASE-NL](https://repository.up.ac.za/handle/2263/89356), [EASE-BR](https://repositorio.unesp.br/entities/publication/70d426b9-27bd-4e00-a596-24cec71bf9c7/full)
- n-of-1: [Bishop, single case designs](https://bookdown.org/dorothy_bishop/Evaluating_What_Works/Single.html), [N-of-1 trial](https://en.wikipedia.org/wiki/N-of-1_trial), [voice training single-case study](https://pmc.ncbi.nlm.nih.gov/articles/PMC10465158)
- Warm-up: [SciELO systematic review](https://www.scielo.br/j/rcefac/a/47rW5K8NFbCgJSsYD4hNY4K/?lang=en), [Voice Foundation 2026 abstract](https://voicefoundation.org/view/2026-abstracts/entry/6907/), [Miami warm-up time](https://news.med.miami.edu/?p=7753)
- Hydration: [Leydon meta-analysis](https://pubmed.ncbi.nlm.nih.gov/20359862/), [hydration systematic review](https://pubmed.ncbi.nlm.nih.gov/29122414/), [PMC2925668](https://pmc.ncbi.nlm.nih.gov/articles/PMC2925668)
- Mental practice: [Frontiers 2021](https://www.frontiersin.org/articles/10.3389/fpsyg.2021.757052/full), [Brown & Palmer 2013](https://pmc.ncbi.nlm.nih.gov/articles/PMC3747442), [kinesthetic imagery](https://www.ncbi.nlm.nih.gov/pmc/articles/PMC3680781/)
- Auditory feedback delay: [PMC9510150](https://pmc.ncbi.nlm.nih.gov/articles/PMC9510150), [PMC3245272](https://www.ncbi.nlm.nih.gov/pmc/articles/PMC3245272/), [DAF overview](https://en.wikipedia.org/wiki/Delayed_auditory_feedback)
- Expression: [Scherer et al. 2015](https://pmc.ncbi.nlm.nih.gov/articles/PMC4440649), [Umbert et al. IEEE SPM](https://staff.aist.go.jp/m.goto/PAPER/IEEESPM201511umbert.pdf), [portamento](https://newt.phys.unsw.edu.au/jw/reprints/portamento.pdf)
- Focus of attention: [Atkins dissertation](https://tdl-ir.tdl.org/handle/2152/21573), [Atkins 2018, IJRCS](https://acda-publications.s3.us-east-2.amazonaws.com/IJRCS/IJRCS6-Article.pdf), [Atkins 2015](https://www.utc.edu/sites/default/files/2021-07/atkinsrcio2015.pdf), [Mentzel dissertation](https://api.drum.lib.umd.edu/server/api/core/bitstreams/58ef0eca-3275-4eb5-8a5a-3ab07d7924bd/content), [voice teacher survey](https://pmc.ncbi.nlm.nih.gov/articles/PMC8360264)
- Imagery and metaphor: [Sadoway 2020](https://informahealthcare.com/doi/full/10.1080/23268263.2020.1751413), [Oregon thesis](https://scholarsbank.uoregon.edu/xmlui/handle/1794/12964?show=full), [imaginative vocal training 2025](https://www.ncbi.nlm.nih.gov/pmc/articles/PMC12700440/), [Brown, imagery and science](https://discovery.ucl.ac.uk/10189895/1/Brow_Imagery%20and%20Science%20in%20Singing%20Pedagogy-%20Redefining%20Imagination_AAM.pdf)
- Analogy learning: [Liao & Masters 2001](https://research.birmingham.ac.uk/en/publications/analogy-learning-a-means-to-implicit-motor-learning/), [Lam, Maxwell & Masters](https://scholars.hkbu.edu.hk/en/publications/analogy-learning-and-the-performance-of-motor-skills-under-pressu/), [caveat thesis](https://core.ac.uk/download/268769034.pdf), [PMC12383950](https://pmc.ncbi.nlm.nih.gov/articles/PMC12383950)
- Gesture and singing: [Brunkan dissertation](https://kuscholarworks.ku.edu/bitstream/handle/1808/10225/Brunkan_ku_0099D_12301_DATA_1.pdf;sequence=1), [movement conditions, Iowa](https://iro.uiowa.edu/esploro/outputs/graduate/The-effects-of-varied-movement-conditions/9984698055102771), [Liao thesis](https://etheses.whiterose.ac.uk/id/eprint/12831/1/251339.pdf), [Curwen hand signs](https://crires.ulaval.ca/publication/61a6d84d036ba74f163684e5)
- Negative practice and variability: [ANZCTR pilot trial](https://anzctr.org.au/ACTRN12616001226493.aspx), [MTD retrospective review](https://www.mdpi.com/2077-0383/10/18/4135/htm), [relaxed phonation practice schedules](https://hub.hku.hk/bitstream/10722/125377/1/Content.pdf), [conversation-based therapy](https://pmc.ncbi.nlm.nih.gov/articles/PMC7203518)
- Distance and vocal effort: [Pelegrín-García et al.](https://pmc.ncbi.nlm.nih.gov/articles/PMC3412342), [JSLHR 2026 VR study](https://pubs.asha.org/doi/10.1044/2026_JSLHR-25-00798), [vocal effort](https://en.wikipedia.org/wiki/Vocal_effort)
- Breath sensors: [Politecnico di Milano device](https://re.public.polimi.it/handle/11311/1205248), [low-cost stretch sensors 2025](https://doaj.org/article/50af06479295437089a0d2cbf037a5e3), [RIP module](https://doi.org/10.3390/s121013167)

---

## 15. Decisions (2026-11-28)

| # | Topic | Decision |
|---|---|---|
| 1 | Voice type and style | The app detects my voice type itself and supports multiple singing styles |
| 2 | Speaking goal | Presentation skills; pitch and resonance shaping as an optional module |
| 3 | Speech recognition | English only |
| 4 | Camera | From day one |
| 5 | Coach agents | Build one generic Agent Skills folder; decide on agents later |
| 6 | Repository | CLAUDE.md and docs/ are committed |
| 7 | Hardware | Laptop mic and laptop speakers by default; AirPods optional |

### 15.1 Voice type detection

- Range alone misclassifies voices, and a wrong classification can lead to overuse and voice problems.
  Research on opera singers classifies voice type from **timbre**: the singer's formant sits higher in
  higher voice types, and vocal tract length *and* volume both matter. Machine-learning fach
  classifiers exist but are trained on professional opera singers.
- **Method:** combine (a) range from sirens, (b) tessitura — the band where ease ratings are high and
  CPPS/steadiness are best, (c) passaggio locations from the passaggio map, (d) timbre: singer's-formant
  band center and apparent vocal tract length on fixed vowels, (e) median speaking pitch.
- **Output:** a probability spread over voice types (bass, baritone, tenor, alto, mezzo, soprano, with
  "lyric/dramatic" left out at first), with a confidence that grows over the first 2–4 weeks. Never a
  verdict from one session; the coach explains the evidence.
- The voice type sets default ranges for drills, but the app never pushes toward a type's textbook
  range; my measured comfortable range wins.

### 15.2 Style profiles

Styles at launch: classical, musical theatre / belt, pop, rock, R&B / soul, plus "speech" for the
speaking modules. A style profile sets:
- resonance strategy targets (F1 near F0 for classical, F1 near 2·F0 for belt, 14.4),
- vibrato expectation (rate, extent, onset timing),
- tolerance for breathiness, fry, glides and scoops (stylistic in pop/R&B, errors in classical),
- onset style (clean, breathy, glottal),
- rock: distortion/grit drills only with strict strain gates (effort rating, CPPS trend, discomfort
  check), and only after a basic level of control.
The style is chosen per session or per drill; the coach compares my results across styles.

### 15.3 Speaking: presentation + optional pitch/resonance shaping

- **Presentation module:** pitch variability, rate, pauses, fillers (English), sentence-end energy,
  projection with the virtual listener (14.15), intent cards, rehearsing my own talk text with a
  per-section report.
- **Pitch/resonance shaping (opt-in):** I set a direction and amount for pitch (higher/lower) and
  resonance (brighter/darker). Research on voice modification shows resonance (formants) matters at
  least as much as pitch for how a voice is perceived; pitch and resonance can be trained separately or
  together. The app makes no assumption about why I want the change.
  - Measures: speaking F0 distribution, F1–F3 on fixed vowels, apparent vocal tract length.
  - Progression in small steps with glides; a step only advances when strain gates pass (CPPS not
    dropping, effort and discomfort ratings low).
  - The skill recommends a speech-language pathologist for large changes and stops on pain or
    lasting hoarseness.

### 15.4 English only

- Speech recognition uses English-only Whisper models (smaller and faster than multilingual ones).
- Reading passages are written for this project (no copyright questions), with versions for pitch,
  rate and resonance work; one fixed passage is reused for weekly comparison.

### 15.5 Camera from day one

- Phase order changes: face tracking (mouth/jaw opening, brow/eye/lip tension, chin lift) ships in the
  first build; hand gestures and shoulder tracking come next.
- Laptop webcam setup check: lighting, framing, face size, angle; neutral-face calibration at the start
  of each session; everything still works without the camera.

### 15.6 Laptop mic, laptop speakers, AirPods

- **Laptop speakers leak into the laptop mic.** Reference tones and backing tracks would be measured as
  my voice. Default drill pattern is **call-and-response** (listen, then sing). For sing-along drills:
  our own echo canceller (an adaptive filter that subtracts the known playback signal), plus voice
  detection; or AirPods. PipeWire's echo-cancel module is avoided for analysis because it also applies
  noise suppression and gain control, which distort the measurements.
- **Automatic gain control / noise suppression** on the mic flattens loudness changes (messa di voce,
  decay, virtual-listener drills). The app checks for it with a soft-to-loud test and warns if
  dynamics look compressed.
- **Noise floor:** the app measures fan and room noise at the start and flags takes recorded too close
  to it.
- **Laptop speakers have weak bass:** reference tones use a harmonic-rich (piano-like) sound so low
  notes stay audible.
- **AirPods = output only.** Using the AirPods mic switches Bluetooth to headset mode: mono, 16 kHz or
  lower, codec artifacts, and often unreliable on Linux. The app detects input at 16 kHz or below and
  warns that tone measures are invalid. Bluetooth playback adds latency (roughly 150–275 ms reported for
  SBC; not verified for AirPods), so the app measures it with a tap-along calibration and corrects
  timing scores. Call-and-response drills are unaffected by that delay.
- Upgrade path: any USB mic later improves quality measures; metrics are tagged with the input device
  so trends never mix devices silently.

### Sources (decisions)

- Voice type: [Müller et al. 2022, timbre parameters for voice type](https://www.ncbi.nlm.nih.gov/pmc/articles/PMC9605961/), [ML fach classification 2023](https://pmc.ncbi.nlm.nih.gov/articles/PMC10528521/), [vocal tract length and volume in singers](https://informahealthcare.com/doi/full/10.3109/17549507.2012.744429)
- Pitch/resonance shaping: [PMC6883145](https://pmc.ncbi.nlm.nih.gov/articles/PMC6883145), [Leyns et al.](https://orbi.uliege.be/bitstream/2268/313611/1/AJS3201_Leyns%5bVersionOrbi20240220%5d.pdf), [voice-gender modulation study](https://dspace.library.uvic.ca/items/56444585-5aa2-442c-b1a6-4530c7a1f330), [JSLHR 2023 outcomes](https://pubs.asha.org/doi/abs/10.1044/2023_JSLHR-23-00258), [University of Utah voice therapy](https://healthcare.utah.edu/transgender-health/voice-therapy)
- Bluetooth: [PipeWire Bluetooth status (Collabora)](https://collabora.com/news-and-blog/news-and-events/pipewire-bluetooth-support-status-update.html), [AirPods Pro mSBC issue](https://gitlab.freedesktop.org/pipewire/pipewire/-/issues/3391), [codec latency list](https://gist.github.com/mrintrepide/700f7065aba9974ee23aa6e3fe3688c1), [PipeWire low-latency recording](https://botmonster.com/self-hosting/fix-pipewire-audio-linux-low-latency-recording/)
