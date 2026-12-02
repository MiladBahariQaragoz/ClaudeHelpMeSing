# Vocal Coach — Phase 4 Plan (art: expression, imitation, sing-along, experiments)

Status: started 2026-12-02, after phase 5 was built and its end-to-end check rehearsed. Based on
`docs/research.md` sections 14.9, 14.13 (expression), 15.5 (cue families: contrast, constraints,
variability) and 15.6 (echo canceller). The outline is in `docs/plan.md` section 9; this file
replaces it for phase 4.

**Scope decision (2026-12-02):** the body part of the original phase 4 is dropped: no shoulder or
hand tracking, no gesture drills, no tension-vs-expression face model and no mirror mode. The face
meters from phase 1 stay as they are. What remains is the art of singing (expression, imitation of
a reference, contrast and constraint drills), sing-along on the laptop speakers, and personal
experiments.

## 1. Definition of success for phase 4

At the end of phase 4:

1. I can sing a free **phrase** (a line of a song, up to 20 s) and the app describes its expression:
   loudness shape, where vibrato starts on held notes, slides between notes, and timing.
2. I can keep any good take as a **reference** (a scale, a siren, a melody, a phrase, not only a
   held note), or import a voice-only recording, and **imitate** it: the app lines up my take with
   the reference and shows where pitch, loudness and timing differ.
3. **Contrast** drills let me sing the same thing three ways (for example pressed, breathy,
   balanced) and see the three side by side; **constraint** and **variation** conditions (straw,
   cork, lying down; sad, fast, on "oo") can be put on any sung block and are logged.
4. With the laptop speakers, an **echo canceller** removes the played sound from the mic, so I can
   sing along with a drone or the reference itself without headphones, and the app says when it
   cannot trust a take.
5. The coach can run a **personal experiment** ("does a straw warm-up help me?"): the app assigns
   the conditions to days at random, logs them, and `vcoach experiment status` says whether the
   difference beats my normal day-to-day spread.
6. A coaching agent using only the skill (v3) plans expression, imitation and experiment work, and
   the app runs it as Today's plan.

Not in phase 4: anything that tracks the body, singing with an accompanied recording (the voice
would have to be separated from the band first), lyrics and diction, harmony, rhythm training
against a beat.

## 2. Principles carried over

- Analysis stays free of audio, camera and GUI dependencies and is tested with synthetic signals
  and with the user's real recordings (read, never committed).
- Schema v1 grows only by adding keys; older sessions stay readable.
- No sound is played while testing during autonomous work. The echo canceller is checked on
  recorded voices mixed with simulated speaker sound, never by playing it.
- Every measure the coach sees is documented in `skill/vocal-coach/references/metrics.md`, with its
  caveats; sync tests keep the skill and the code matched.
- The session logs are the only source of truth: experiment assignments and results are rebuilt
  from the take files and the experiment definition.
- Each task ends with `make check` passing and its done note in this file.

## 3. Phase 4 tasks

Tasks are ordered; each is one branch and one PR, stacked in order. "Done when" is the acceptance
check.

### 3.1 Phrases, expression and references

| Task | Work | Done when |
|---|---|---|
| P4-01 | **Phrase drill** (`phrase`): no reference by default; a countdown, then I sing a line of my choice for up to 20 s; the turn ends after 1.5 s of silence. `Task::Phrase`, plan params `max_s` (3–30) and `text` (what to sing, shown on the card). The take keeps its audio like every take | A synthetic phrase take runs through the drill engine and is logged with its pitch frames and audio window; a plan block with `text` validates and shows it *Done:* `data/drills/phrase.toml` (kind `phrase`: 1.5 s countdown, 1 s gap, 20 s turn ending 1.5 s after the voice stops), `Task::Phrase { max_s, text }` (no reference, no target), `vc_drills::phrase::PhraseScore` (span, voiced time, notes held, 5th–95th percentile range; hit with at least 1 s of voice). Plan params `max_s` and `text` (phrase only; `Block::text`, passed to the drill with `Drill::with_text`), shown on the card and logged as `phrase` in the take file with the range in the summary. Frames of takes without a target (hisses, phrases) no longer carry a made-up target. Tests: a phrase block with a breath in the middle runs to its end with the whole line; the take is logged with its frames and audio window; params refused on other drills |
| P4-02 | **Expression analysis** (`vc_dsp::expression`): from the pitch track and the loudness envelope of a take: held notes and the **slides** between them (count, median speed, scoops into notes), the **loudness shape** of the phrase (dynamic range, where the peak sits, rise/fall slopes, how many swells), **vibrato onset** per held note (delay from the note start, rate, extent), and **timing** (note lengths, gaps). The take gets an `expression` block; `vcoach analyze` fills it for older takes with audio | Synthetic phrases with a known swell, a known vibrato delay and known slides give those values within tolerance; the user's recorded sirens and scales give plausible values (read, not committed) *Done:* `vc_dsp::expression::analyze` over 10 ms frames (pitch and level): held notes from the segmentation, each long note (0.8 s+) with its vibrato onset (where the running swing around the note's center line reaches 70% of the vibrato's size; only 4–8 Hz and ±15 cents or more count as vibrato), rate and extent; slides (transitions, median speed and length, scoops from 60 cents below); loudness curve on voiced frames (5–95% range, peak position, rise and fall slopes on a ±50 ms curve, swells of 4 dB on a ±250 ms curve); timing (note lengths, gaps of 0.15 s+, voiced share). `vc_log::expression` writes it as `expression` in phrase take files (log thread, from frames, no audio needed) with `dynamic_range_db` and `vibrato_onset_s` in the summary; `vcoach analyze` fills it in for phrase takes without it (`analysis_version`). `vc_drills::phrase::describe` turns it into sentences shown on the phrase result card. Tests: synthetic vibrato delays 0–1.4 s found within 0.15 s, one and two swells, slopes, slides, scoops and gaps; a written phrase round-trips and is backfilled. On the user's 99 recorded sung takes (`cargo run -p vc-log --example expression`): sirens read one swell peaking near the middle, scales one or two, sustains none; every long note straight (no vibrato, as in phase 2) after slow 3–4 Hz wobbles were excluded |
| P4-03 | **Alignment** (`vc_dsp::align`): dynamic time warping of a take against a reference over pitch (cents, with the overall key offset taken out), loudness (dB, level-matched) and voicing; returns the path and per-section differences: pitch (cents), loudness (dB), local tempo (faster/slower), plus a similarity score 0–100 | A take that is the reference slowed by 20%, sung 30 cents flat on one note and 6 dB softer in its second half reads back exactly those three differences; the same audio against itself scores 100 *Done:* `vc_dsp::align::align(reference, take, hop)` over `ExprFrame` tracks: offsets first guessed from the whole tracks, then measured again over the matched frames and the path found once more (two passes); cost = pitch difference (semitones, capped at 3) + 0.3 × loudness difference (6 dB units, capped at 2), 1.5 for voicing in one track only; steps (1,1), (1,2), (2,1) keep the local slope between 1/2 and 2. Sections are the reference's held notes (frames between notes join the next note) or 0.5 s windows for a glide; each gets the take's span, pitch and loudness difference after the offsets, and its tempo. Similarity = mean match quality along the path (70% pitch within a semitone, 30% loudness within 12 dB; both silent counts as a match). Tests: a take 20% slower, 70 cents low, its third note another 30 cents flat, 3 dB softer with its last two notes another 6 dB softer, starting 0.3 s late, reads back each (key −70 ± 3, note 3 −30 ± 6 cents, notes 4–5 −6 ± 0.5 dB, tempo 1.2); itself scores 100; a siren is cut into windows. `cargo run -p vc-log --example align <ref.csv> <take.csv>` prints it for two logged takes; on two of the user's scales in different keys it found the 3-semitone key offset and the notes where the takes really differ |
| P4-04 | **References** (`vc_log::reference`): a `references/` folder replaces `self-models/` (old models are read as references). A reference is any take's audio window with its pitch and loudness tracks, a name, its drill and notes. "Keep as reference" on the result card of any sung drill with audio (not only pitch-match hits); `vcoach reference add <file.wav> --name <text>` imports a voice-only recording (resampled, its pitch tracked, refused when it has no clear voice); `vcoach reference list/remove` | A scale take kept as a reference round-trips with its tracks; an imported WAV of a synthetic voice is accepted and one of a chord is refused; old self-models still list and play *Done:* `vc_log::reference` (`references/<id>.json`, `.flac`, `.track.csv` with `t_s,midi,db` every 10 ms): `save` tracks the audio (`vc_dsp::track::track`, the live MPM tracker offline, gate 40 dB under the loudest frame) and fills length, range and main pitch; `list` adds the old `self-models/` as references (`source: self-model`, tracked from their audio when loaded); `find` takes an id, `latest` or `latest:<drill>`; `import_wav` mixes to mono and refuses recordings longer than 30 s or without a clear single voice (`vc_dsp::track::voice_check`: at least 1 s voiced, 40% of the loud part voiced, and at least 10% of the harmonic energy in the first three harmonics; the user's 102 recorded sung takes read 0.17 or more, a chord 0.00005). The log thread keeps references (`LogWriter::save_reference`). The app's "Keep as reference" button is on the result card of every sung drill but the hiss (the held note for a pitch-matching hit, which stays a model take; otherwise the whole sung part); "my model takes" are the pitch-matching references. `vcoach reference list / add <file.wav> --name <text> / remove <id>`. Tests: a kept scale round-trips with its track; an old model take lists, tracks and deletes; a stereo 44.1 kHz voice imports and a chord is refused; the writer cuts a reference from recent audio; the app keeps the right window per drill. Checked by hand with a scratch data folder: one of the user's sirens imports, the chord is refused |
| P4-05 | **Imitate drill** (`imitate`): plays a reference (or a section of it, ≤ 15 s), then I sing it back; scored with the alignment: pitch difference after the key offset (and the key offset itself), loudness-shape difference, timing; result card with both contours overlaid and the three biggest differences in words. Plan params `reference` (id, `latest`, or `latest:<drill>`) and `section`. Pitch-match model takes become one case of this; scales and sirens get model takes this way (the open issue from P1-24) | A synthetic singer copying a reference with one note 40 cents flat gets that note named; a plan block with `reference: "latest:five-note-scale"` runs *Done:* `data/drills/imitate.toml` (kind `imitate`), `Task::Imitate` (the reference plays as `Shape::Recording`, the turn is 1.6 times its length plus 2 s and ends 1 s after the voice stops once 60% of its voice is sung), `vc_drills::imitate` (scores with `vc_dsp::align`: key offset as `cents_error`, per-note pitch, loudness and pace, similarity; a hit needs the key and every note within tolerance; `differences` ranks key, pitch, loudness and pace differences into up to three sentences). Plan params `reference` (default `latest`) and `section` (≤ 15 s), on `Block::reference` and `Params::section`. The app looks the reference up when the block starts (refusing with a sentence when there is none), plays its section, shows a reference picker in the setup, and a result card with both pitch lines (the reference in the take's key) and the differences; the take file gets `imitation` and the summary `similarity`. Model takes stay as they were for pitch matching (they are references now, so they can be imitated too); scales and sirens get model takes by keeping them as references and imitating them. Tests: a singer copying a five-note reference with its third note 40 cents flat gets "Note 3 (E3) was 40 cents flat." from a plan block naming `latest:five-note-scale`; a whole take two semitones low is named first; a reference's section loads from a data folder |

### 3.2 Contrast, constraints and variation

| Task | Work | Done when |
|---|---|---|
| P4-06 | **Contrast drill** (`contrast`): one set is three takes of the same note or phrase in three named ways from a pair list (pressed / breathy / balanced; mouth nearly closed / wide / in between; dark / bright / middle; soft / loud / medium); the card asks for each in turn, then shows the three side by side with CPPS, onset rise, H1–H2, loudness, F1 and, with a camera, mouth opening and brow raise. Plan param `contrast` (one of the pairs) | Three synthetic takes differing in breathiness and loudness come out in the right order on every measure the card shows; the set logs as three takes with `contrast` and `way` *Done:* `data/drills/contrast.toml` (kind `contrast`, 6 s turn ending 0.6 s after the voice stops once 1.5 s is held), `ContrastPair` (`pressed-breathy`, `mouth`, `dark-bright`, `soft-loud`; three ways each, in the order extreme, extreme, middle) as `Params::contrast` and plan param `contrast`. `Task::Contrast` keeps one note for each set of three; the card names the way and how to do it, a hit is 1.5 s held. Single notes only: a phrase in three ways is left for later (the phrase drill can be asked three times with a `text` per block). The log writer now hands each written take back (`LogWriter::measured`, voice measures included) and the app shows the three takes in a table (CPPS, onset rise, H1–H2, loudness, F1, F2, mouth opening) with one sentence on whether the middle way landed between the extremes on the measure that separates the pair. Takes log `contrast`, `way` and `loudness_dbfs`. Brow raise is not in the table (it says little about the voice ways). Tests: synthetic pressed, breathy and balanced tones order on H1–H2 and CPPS; six takes come as two sets of soft / loud / medium on one note each; the reading names a middle that landed close to an extreme |
| P4-07 | **Constraints**: plan param `condition` on any sung block (`straw`, `cork`, `lying-down`, `hand-on-belly`, `candle`, `none`), shown on the card ("With a straw: …") and logged on every take; the digest compares each drill's main measures with and without a condition | A plan with a straw block validates and logs it; a fixture with straw and plain takes gives the comparison line *Done:* `Condition` (`straw`, `cork`, `lying-down`, `hand-on-belly`, `candle`, `none`) as `Params::condition` and plan param `condition` on any sung block; the block description ends with it ("…, with a straw"). The setup has a Condition menu too. The card shows the condition's name and what to do under the prompt during the take; takes log `condition`. `vc_log::conditions` compares each (drill, condition) having two or more takes against the same drill's plain takes (`none` counts as plain) on hit %, error, longest note, CPPS, H1–H2, onset, mouth and breaks; the digest JSON has `conditions` and the text a "With a condition against plain takes" block. Tests: a straw sustain block validates and describes itself, an unknown condition is refused; three straw and three plain sustains give "sustain straw (3 vs 3 takes): hit 100% vs 33%, …" and a single cork take is left out |
| P4-08 | **Variation** ("shake-up"): plan param `vary` (2–6 ways from a list: sad, happy, tender, angry, slow, fast, soft, loud, on "oo", on "ah", on "ee"), one drawn per take in shuffled order, shown before the take and logged; retention research says varied practice transfers better | A shake-up block cycles through every way before repeating and each take logs its way *Done:* `Variation` (11 ways) and `Vary` (2–6 different ways, a copyable list like `Degrees`) as `Params::vary` and plan param `vary`, refused on `contrast` and `s-z`. The runner draws one way per take from a shuffled bag (every way once per round, and a round never starts with the way just sung); `Drill::variation` gives the current one. The card shows "This time: <way>" and how to do it from the reference on; the take logs it as `way` (the field the contrast drill uses). The block description ends "shake-up: sad / happy / oo". Tests: 99 seeds of 12 draws from four ways cover every way per round with no repeat in a row; plan validation (too few, a repeat, s-z refused); a take record carries its way |

### 3.3 Sing-along on the laptop speakers

| Task | Work | Done when |
|---|---|---|
| P4-09 | **Echo canceller** (`vc_dsp::aec`): a block frequency-domain adaptive filter (multi-delay, NLMS per bin) fed with the exact samples the app played, plus a double-talk detector that freezes adaptation while I sing over it and a residual suppressor for what is left; it runs before pitch tracking. Delay found by cross-correlation and tracked | On the user's recorded takes mixed with tones played through simulated speaker→mic paths (delays 3–40 ms, room tails up to 150 ms, mild speaker distortion), the echo drops by at least 20 dB in silence, the voice's pitch track matches the clean one on at least 98% of frames, and the canceller does not diverge over 10 minutes of mixed audio *Done:* `vc_dsp::aec::EchoCanceller` (`AecConfig`: 256-sample blocks, 160 ms tail, delays up to 120 ms, suppressor on; `AecState`: converged, echo reduction, delay, double talk). A partitioned-block frequency-domain filter (34 partitions, overlap-save, NLMS per bin with a step regularized by the playback's mean power, gradient constraint on every partition each block: the round-robin constraint diverged within minutes) in two copies: the background adapts (slowly, at 0.03 instead of 0.5, while the singer sings), the foreground makes the output and takes the background's weights only when the background has cancelled 1.5 dB better over about a quarter second, a quarter second away from any voice; a background 6 dB worse is reset from the foreground, and a foreground estimate louder than the mic is thrown away for that block. Double talk is found without the filter: mic energy, in 23 Hz bins over the last 2048 samples, more than 10 dB above the playback's power there (held over the room tail) times the echo gain (per bin once heard, learned up fast and down slowly; broadband before). The residual suppressor (sqrt-Hann overlap-add, one block of delay, gain floor −40 dB) estimates the echo left per bin as the playback's held power times the echo gain over what the filter already takes out of that bin, so a note the filter has not learned yet is turned down too. The bulk delay comes from GCC-PHAT over 0.68 s on the bins the playback really sounds in, about once a second while no voice sounds; a new delay inside the filter's span is only reported, one outside it re-starts the filter. vc-dsp, realfft and rustfft are optimized in dev builds (the canceller runs on every block). Results: synthetic scale-drill playback through 3/50, 20/150 and 40/150 ms (delay/tail) paths with tanh speaker distortion: 25–28 dB less echo after 6 s; a drone with a voice 8 dB above its echo: 94% of pitch frames match the clean voice (86% without the canceller; the plan's 98% is not reached: the misses are the 0.3 s after a phrase when the chord changed under the voice, learned slowly while the singer sang); ten minutes with a voice every 10 s: 12–28 dB per minute, never louder than the mic. On the user's own 30 first sung takes mixed with a drone through the 20/150 ms path (`cargo run --release -p vc-log --example aec`): 56–70 dB less echo in the drone-only lead-in, 99.4% of pitch frames matching (median; sirens and scales 88–98%). Random notes over two octaves, changing under the voice, cancel less (10–20 dB): the filter only learns the bins a note sounds in |
| P4-10 | **Playback tap**: the player hands every played block, stamped on the shared timeline, to the capture thread, which feeds the canceller; a setting `sing_along` (on by default when the output is the built-in speakers); the canceller's state (converged, echo reduction in dB) shown in the setup card and logged per session | Synthetic play/capture through the timeline lines up within one sample of the simulated delay; the session logs the measured echo reduction |
| P4-11 | **Sing-along drills**: the drone runs on the speakers once the canceller has converged (the refusal from P5-07 stays for when it has not); a plan param `along: true` plays the reference during the turn on scales, melodies, phrases and imitation (unison singing); the leak check from P5-07, extended to any reference, marks takes where the residual echo is tracked as the voice | With the simulated speaker path, a drone take scores the singer and not the drone; a unison scale with a strong leak is marked unreliable and left out of results |

### 3.4 Personal experiments

| Task | Work | Done when |
|---|---|---|
| P4-12 | **Experiments** (`vc_log::experiment`): `experiments/<id>.json` holds the question, two or three conditions (each changes plan blocks: feedback level, condition, cue type, an extra warm-up block, `imagine_s`, …), the measure (a metric id) and the drill it is read on, the number of days, and a seed; the app assigns one condition per day, balanced and shuffled, applies it to Today's plan, and logs `experiment {id, condition}` on each take. `vcoach experiment start <file>`, `status`, `stop`; plans may name `experiment` on blocks | A two-condition experiment over 10 days assigns each condition 5 times in a shuffled order that the seed reproduces; tagged blocks get the day's change and the takes log it |
| P4-13 | **Experiment analysis**: per condition the median and spread of the measure, the difference, an effect size (Hedges' g), a bootstrap 90% interval, and whether the difference is bigger than the singer's normal day-to-day spread (noise bands, phase 2); a verdict: "clear", "unclear, keep going" or "no difference"; shown by `vcoach experiment status` and in the digest | Fixture sessions with a built-in effect of 1 dB CPPS over a 0.5 dB spread read "clear"; the same with no effect reads "no difference" or "unclear", never "clear", over 200 random seeds at most 10% of the time |

### 3.5 Coaching

| Task | Work | Done when |
|---|---|---|
| P4-14 | **Digest, problems and skill v3**: digest sections for expression (per phrase drill), imitation (similarity and the biggest differences over time), contrast sets, conditions and running experiments; problem rules `flat-dynamics` (phrases with little loudness change) and `late-vibrato` (vibrato never or very late on long notes, for styles that want it); `references/expression.md`, `references/experiments.md`, sing-along notes in `drills.md`, new drills, params and measures in the references; SKILL.md steps for imitation, contrast and experiments; sync tests | Sync tests pass; fixture sessions produce the new problems with evidence; the example plans validate |
| P4-15 | **End-to-end check**: rehearsed headlessly first (as for P5-14: the app runs a phrase, an imitation, a contrast set and a sing-along block with simulated singers and speaker sound; a fresh agent plans from the logs and starts an experiment); then with me and sound | All six success steps (section 1) pass on my laptop |

## 4. Design notes

### 4.1 Why a reference, and what "imitate" scores

Research section 14.13: a singer learns phrasing by copying, and a comparison that lines the two
performances up shows *how* they differ, not only whether the notes were right. The alignment works
on three tracks sampled every 10 ms: pitch in cents (voiced frames), loudness in dB and voicing. The
overall key offset (median pitch difference) and the overall level difference are taken out first
and reported on their own, so a take sung a little low or soft still lines up note for note. The
local cost mixes the three tracks with weights chosen on the synthetic tests; the path is limited
to a slope between 1/2 and 2 so it cannot skip whole notes. Sections of the path are then read as
"this note 40 cents flat", "this swell 6 dB smaller", "this part 20% slower".

### 4.2 The echo canceller

The laptop speakers reach the mic at about the level of the voice (spike S4), 4.4 ms after
playing (P1-09). Because the app knows the exact samples it plays and when (the shared timeline),
the echo can be predicted and subtracted: an adaptive filter learns the speaker→room→mic path. A
block frequency-domain filter (multi-delay, 10 ms blocks, a few hundred milliseconds of tail) keeps
the cost low; adaptation freezes while the singer's voice dominates (double talk), so the filter
does not learn to cancel the voice. What it cannot model (speaker distortion, noise) is left as a
residual, reduced by a spectral suppressor only where the played signal has energy. PipeWire's own
echo-cancel module stays unused because it also adds noise suppression and gain control
(research 15.6). Anything the canceller leaves that the pitch tracker still follows is caught by
the leak check and the take is marked.

### 4.3 Experiments on one person

An n-of-1 experiment (research 14.9) alternates conditions over days in a random but balanced
order, so a good week does not favour one condition. The assignment is computed from the
experiment's seed and start date, so it can always be rebuilt and checked. The verdict compares the
difference between conditions with the singer's own day-to-day spread for that measure (the noise
bands of phase 2): smaller than the usual spread is "no difference" or "unclear", never "clear".
Blinding is only possible for some conditions (the app can hide which feedback level is coming
until the take starts, but a straw is never blind); the experiment says which.

## 5. Left out of phase 4, on purpose

- **Body tracking** (shoulders for breath, hands for gestures, a tension-vs-expression face model,
  mirror mode): dropped on 2026-12-02. The phase 1 face meters stay.
- **Accompanied recordings** as references: the voice would have to be separated from the band
  first; imported references must be voice only, and the app refuses ones without a clear voice.
- **Rhythm against a beat**, lyrics and diction, harmony: later, if at all.
