# Vocal Coach — Phase 5 Plan (ear training)

Status: started 2026-11-29, after phase 2 passed its end-to-end check (P2-20). Based on
`docs/research.md` sections 5, 6, 14.1, 14.2, 14.3 and 14.11, and on what the phase 2 battery
showed with real sessions. The outline is in `docs/plan.md` section 9; this file replaces it for
phase 5. Phases 3 (speaking) and 4 (body and art) come later; phase 5 went first because my top
problem is pitch on scales and melodies, not single notes.

## 1. Definition of success for phase 5

At the end of phase 5:

1. I can practise intervals and short melodies by **singing them back**, and the app scores each
   note, the size of each interval (independent of where I started), and how many notes I kept.
   The first note must still be near the note I heard (within tolerance), or the take is a miss
   (decided 2026-12-02).
2. I can sing an interval **from its name** ("a fifth up from this note"), and against a **drone**
   (with headphones), and the app scores the tuning of each scale degree.
3. Listening checks I answer by key or click: interval names, chord quality (major, minor,
   diminished, augmented), and scale degrees after a short cadence. They adapt to about 70–80% right.
4. Every ear item (for example "major sixth up" or "melody of 5 notes") has its own record and is
   repeated on a spaced-repetition schedule; `vcoach ear` lists what is due and how strong each item
   is, and plan blocks can ask for "the items that are due".
5. An "imagine first" variant (hear, imagine silently, then sing) can be added to any sung drill and
   is logged, so a probe can compare the two.
6. `vcoach digest` has an ear section, `vcoach problems` separates hearing problems from
   hearing-to-voice problems and from melody memory, and a coaching agent using only the skill (v2)
   plans ear work from them, which the app runs as Today's plan.

Not in phase 5: speaking, body tracking, sing-along on speakers (needs the phase 4 echo canceller),
harmony singing (two parts), rhythm and timing training, absolute pitch training, real songs.

## 2. Principles carried over

- Analysis and drill logic stay free of audio, camera and GUI dependencies, and are tested with
  synthetic singers and listeners whose answers are known.
- Schema v1 grows only by adding keys; older sessions stay readable.
- No sound is played while testing during autonomous work. Generated audio is checked by analysis
  (spectral peaks, pitch tracking), never by listening.
- Every measure the coach sees is documented in `skill/vocal-coach/references/metrics.md`, with its
  caveats.
- Answer by singing wherever possible; click answers only where singing cannot answer (chords,
  naming) (research section 5).
- The session logs are the only source of truth. Item schedules are computed from the take files,
  so they can always be rebuilt and never drift from what happened.

## 3. Phase 5 tasks

Tasks are ordered; each is one branch and one PR, stacked in order. "Done when" is the acceptance
check.

### 3.1 Sung ear drills

| Task | Work | Done when |
|---|---|---|
| P5-01 | **Music theory** (`vc_drills::theory`): interval names and sizes (m2…P8, up and down), major and natural minor scales, scale degrees in a key, chord qualities (major, minor, diminished, augmented) as semitone stacks, a I–IV–V–I cadence, and a seeded **melody generator** (major key, tonic from the range, mostly steps with at most one leap up to `max_leap`, starts on 1, 3 or 5 and ends on 1, every note inside the range) | Unit tests: names round-trip, every generated melody of length 3–8 stays in range and in key, ends on the tonic and respects the leap limit, over 1000 seeds *Done:* `vc_drills::theory`: `Interval` (m2…P8, short and long names), `IntervalSet` (a copyable set that plans write as a list of names), `Direction`/`Directions`, `Mode` (major, natural minor; steps cross octaves both ways), `Quality` (major, minor, diminished, augmented), `cadence` (I–IV–V–I in close position: I, IV in second and V in first inversion), and `melody` (seeded: starts on 1, 3 or 5, ends on the tonic, mostly steps, at most one leap and never a tritone, no repeated notes, no A-B-A-B trills, at least three different notes from four on). Tested over 1000 seeds for each length 3–8 on A2–A3; `examples/melodies` prints some to read by eye |
| P5-02 | **Synth for ear work** (`vc-synth`): chords (tones at once, level-matched so the sum never clips), a cadence of chords, and a **drone** (soft attack and release, steady, a few harmonics, any length) | Spectral peaks of each generated chord and drone at the expected frequencies within 1 cent; peak level ≤ −1 dBFS; tested by analysis only *Done:* `vc_synth::chord` (piano-like notes struck together, the sum level-matched like one reference tone), `chord_sequence` (for the cadence) and `drone` (up to 8 harmonics falling as 1/k^1.5, no decay, 0.4 s raised-cosine fades, −24 dBFS RMS so it sits under the voice); `reference_tone` now shares `add_piano` with `chord`. Tested by analysis only: every chord note and the drone within 1 cent (Hann-windowed fine-grid transform), chord peaks ≤ −1 dBFS, drone level steady within 0.5 dB |
| P5-03 | **Melody task and interval scoring**: a `Task::Melody` (notes, per-note length, how many of them are heard, a label), its reference and per-take timing; scoring through the scale alignment plus **interval errors** (sung interval minus asked interval, cents, so a take started off pitch still shows whether the steps were right), **notes kept** (sung / expected) and **contour** (direction of each step right or wrong) | A synthetic singer who starts 80 cents flat but sings the right steps gets a near-zero interval error; one who compresses fifths by 40 cents shows −40 on them; a singer who drops a note keeps n−1 *Done:* `Task::Melody { notes, note_s, heard }` with `Task::label` ("perfect fifth up", "melody of 5 notes") and `Task::timing` (reference = heard notes × `note_s`; turn ≥ 1.6 × the melody plus 2 s). `score::score_melody` aligns the held notes with the scale alignment, then again with the median offset taken out, so a melody started 3 semitones low is still matched note for note; `MelodyScore` has the steps (asked semitones, sung cents, error, contour), `offset_cents`, `kept()`, `interval_error_cents()`; a hit needs every note, every step the right way and 7 of 9 steps within tolerance (where the singer started does not count). After-take tip (`cue::melody_cue`) and focus (pattern when notes are lost or a step goes the wrong way, else pitch low/high from the step error). Pulled forward from P5-04 because the app must handle the new result: the take file gets a `melody` block and the summary `interval_error_cents`, `notes_kept`, `contour_ok` (docs/schema/v1.md), and the app has a melody result card. Through the real pitch tracker: a melody 80 cents flat with right steps is a hit (step error under 15 cents), a 6-note melody with two notes forgotten keeps 4 with the shape right, a fifth sung 40 cents small reads −40 ± 12 |
| P5-04 | **Interval echo** drill (`interval-echo`): hear two notes, sing both. **Interval from name** drill (`interval-sing`): hear the first note and see the interval named ("a perfect fifth up"), then sing both notes. Plan params `intervals` (list of names), `direction` (`up`, `down`, `both`); the take file gets a `melody` block with each interval's error; the app shows the name and the result card shows the interval error | Drills validate in plans, run end to end with synthetic singers, and log interval errors per take *Done:* drill kinds `interval-echo` and `interval-sing` (`data/drills/*.toml`, `pattern.note_s` 0.8 s): each take draws an interval from `params.intervals` (never the same twice in a row; wider than the range skipped) and a direction from `params.direction` (since 2026-12-02 drawn as a shuffled bag: every interval and direction once before any repeats, so a short block covers the set evenly), on a first note that keeps both notes in range; `interval-sing` plays only the first note and shows the interval name during listen, gap and turn. Plan params `intervals`, `direction` (checked per drill, in `plan.schema.json`), shown by `plan show`; `Plan::minutes` uses each drill's real take timing. The take file's `melody` block came with P5-03. Synthetic singers: an echo 30 cents sharp throughout is a hit with a step error under 15 cents; the named interval plays one tone and is a hit when sung right |
| P5-05 | **Melody echo** drill (`melody-echo`): hear a melody of `length` notes (3–8, default 4) from the generator, sing it back. The result card says how many notes were kept, how many were in tune and whether the shape was right | A synthetic singer who forgets the last two notes of a 6-note melody gets "kept 4 of 6" with the shape of the first four right *Done:* drill kind `melody-echo` (4 notes, 0.55 s each, `params.length` 2–8 and `params.max_leap` 2–12, from `theory::melody` in a major key on the drill range; a step up and back when the range is too small). The result card leads with the step error, then "N of M notes sung" and where the singer started; tips say "You kept 4 of 6 notes…" (P5-03). Built in the same PR as P5-04. Synthetic singer 70 cents flat with every step right: kept 4 of 4, 0 notes in tune, a hit |
| P5-06 | **Imagine first**: any call-and-response block may set `imagine_s` (1–5 s): after the reference, a silent pause with "Hear it in your head", then the turn. Logged on the take; a probe recipe `imagine-first` (plain arm without, helped arm with) for the pitch problems | A block with `imagine_s` validates, the take's turn starts `imagine_s` later, the take logs it, and `vcoach problems` compares the two arms *Done:* plan param `imagine_s` (1–5 s, any drill with a reference, not `s-z`): the runner lengthens the gap by it, the app shows "Imagine it — hear it again in your head, silently" (for `interval-sing`, the interval name stays up), plan estimates count it, and `plan show` says "imagine 2 s first". Logged as the take summary's `imagine_s` and in the detail `params` (which now also carry `intervals`, `direction`, `length`, `max_leap` when they apply; these were missing from P5-04). Probe recipe `imagine-first` for `inaccurate-pitch` in `references/drills.md`; `vcoach problems` compares melody and interval probe arms on the step error instead of the absolute error. Test: a 2 s pause opens the turn exactly 2 s later and a note sung then is a hit |
| P5-07 | **Drone** drill (`drone`): a drone on the tonic plays under the whole take, the singer sings a short pattern of scale degrees (default 1-3-5-3-1, or `degrees`) against it; tuning per degree in cents against equal temperament and against just intonation. Needs headphones: on the laptop speakers the app refuses to start it and says why. A **leak check** marks the take unreliable when the mic hears the drone during the quiet start of the turn | The pattern is scored against a synthetic drone + voice; the leak check fires on a synthetic mix with a loud drone and not on voice alone; the app refuses the drill on the built-in speakers *Done:* drill kind `drone` (`Task::Drone`, `Shape::Drone`): 1 s of drone, the degrees (`params.degrees`, default 1-3-5-3-1, 0.6 s each) over it, a 1 s gap with the drone alone, then the turn; the drone is rendered for the whole take (`Task::tones`), so drone turns do not end early. `score_drone` judges each degree against equal temperament (the hit, as a scale: every note sung and 7 of 9 in tune) and against just intonation (`theory::just_cents`), and `drone_leak` marks the take when at least 40% of the gap frames are pitched and 60% of those sit within 50 cents of the drone or an octave of it. The app refuses to start it when `vc_audio::plays_on_speakers` says the output is a speaker (built-in analog with the `analog-output-speaker` port, or a Bluetooth speaker by name such as "Echo"), with a message on the setup card; result card per degree "3: −14 (+0)" (tempered, pure); take file `drone` block and `drone_leak`. Through the real tracker: on headphones every degree within 15 cents and a hit; with the drone in the mic at 0.8 × the voice level, the leak check fires and the tip says to use headphones. The refusal was checked by unit test only (the laptop reports `analog-output-speaker` now, so it would refuse) |

### 3.2 Listening checks and scheduling

| Task | Work | Done when |
|---|---|---|
| P5-08 | **Listening quiz** (`vc_drills::quiz`): a trial plays a stimulus and offers answers; families `interval-names` (two notes, name the interval), `chord-quality` (one chord, name the quality) and `scale-degrees` (a cadence sets the key, then one note: which degree). It starts with two or three answers and adds the next one when the last eight trials were at least 80% right, and takes one away below 50%. The app shows it as a card like the ear check (keys 1–9 or buttons, accepted only once the stimulus has played) with the pitch lane hidden; logged as a take with every trial | A simulated listener who confuses m3/M3 half the time ends with those two in the set and the score near the expected value; logged trials replay to the same result *Done:* Done: `vc_drills::quiz` (families, answer ladders, grow/shrink over 8 trials) and the app quiz card (`vc-app/src/quiz.rs`): number keys or buttons, answers count only after the stimulus, pitch lane hidden; logged as a take with a `quiz` block. |
| P5-09 | **Ear checks in plans**: plan blocks may name `pitch-discrimination` and the three quiz families as drills (with `reps` = trials and the family's sets as params); Today's plan runs them in order with the sung drills; plan length estimates count them | A plan mixing a quiz block, the ear check and a sung block validates, runs in the app headlessly, and logs each block's takes with its `plan_block` *Done:* Done: plan blocks may name `pitch-discrimination` and the quiz families (`plan::Listen`, `reps` = questions, `params.answers` fixes the set); the app runs them on their own cards inside the plan (pitch lane hidden) and logs them with `plan_block`; `minutes()` counts them (ear check about 3 minutes, quizzes by question). The ear check takes no `reps` because it ends by itself. |
| P5-10 | **Spaced repetition** (`vc-log::ear`): every ear take records the items it practised and whether each was right (interval echo/sing: interval within tolerance, and from 2026-12-02 the first note within tolerance too; melody: pass; drone: degree in tune; quiz: answer right). Item state is rebuilt from the take files in time order: Leitner boxes 1–5, back to 1 on a miss, due after 0, 1, 2, 4 and 8 days. `vcoach ear [--json]` lists each family's items with box, last seen, due and recent accuracy. A block with `items: "due"` draws its targets from the due items of its family first (then the weakest), so the app asks `vc-log` at block start | Fixture takes over ten days give the expected boxes and due dates; a due-items block draws only due items while there are enough *Done:* Done: take summaries carry `items[]` (`{item, right}` per attempt); `vc_log::ear` rebuilds Leitner boxes per day (a day at least 80% right moves an item up), `pick` draws due items first then the weakest; `vcoach ear [--json]`; plan blocks take `items: "due"` (interval drills: 3 intervals, quizzes: 4 answers), applied by the app at block start. Drone degrees are recorded as items but a drone block cannot draw due degrees yet (the degrees are a sung sequence, not a set). |

### 3.3 Coaching

| Task | Work | Done when |
|---|---|---|
| P5-11 | **Digest and problems**: the digest gets an ear section (discrimination threshold, interval error by interval size and direction, melody notes kept by length, quiz accuracy per family with its current answer set, drone tuning per degree, items due). New problem rules: `pitch-hearing` (discrimination above 25 cents or quiz accuracy low), `pitch-mapping` (hears well but sung intervals or notes are off: research 14.1), `melody-memory` (notes kept falls with melody length while the kept notes are in tune), `interval-size` (large intervals consistently compressed or stretched); each with evidence and a probe | Fixture sessions produce the expected ear problems with their evidence, and the existing problems are unchanged *Done:* Done: digest `ear` section (`vc_log::ear::digest`, `digest::with_ear`); problem rules `pitch-hearing`, `pitch-mapping` (probe `live-line`), `melody-memory`, `interval-size`, also accepted as plan probe problems. Fixture tests cover each; the existing problem fixtures are unchanged. Melody length is judged from melody-echo only (drone and interval takes are too short to say anything about memory). |
| P5-12 | **Ear battery and quiet day**: `vcoach battery --ear` installs a fixed ear plan (ear check, 8 interval echoes over a fixed set, 4 melody echoes of lengths 3–6, 12 interval-name trials, 3 drone patterns when headphones are the output) of about 10 minutes; `vcoach plan quiet` writes a listening-only plan for days the voice needs rest | Both plans validate; the ear battery is the same on every run apart from the drone part; the quiet plan has no sung blocks *Done:* Done: `vcoach battery --ear [--headphones] [--print]` and `vcoach plan quiet [--print]` (`battery::ear_plan_json`, `battery::quiet_plan_json`). The drone part is included by the `--headphones` flag, because the plan is written before the session and the CLI cannot see the output device then; the app still refuses the drone on speakers. The estimate is about 8 minutes (9 with the drone), a little under the 10 planned. *Changed 2026-12-02 (headless P5-14 rehearsal):* one battery could not trigger `interval-size` (needs 4 sung intervals of a fifth or wider; the set had only P5, drawn at random) or `melody-memory` (needs 3 short and 3 long tunes; it had 2 and 2). The sung echoes are now 10 over M2 m3 M3 P5 M6 both ways (each pair once, from the shuffled bag) and the melodies 1, 2, 2 and 1 tunes of 3, 4, 5 and 6 notes; about 9 minutes (10 with the drone). The quiz keeps M2 m3 M3 P5. |
| P5-13 | **Skill v2**: `references/ear.md` (the ear drills, what each measures, the hearing vs mapping vs memory split, how to use due items, quiet days), new drills, params, cues and measures in `drills.md`, `cues.md` and `metrics.md`, `SKILL.md` guidance for planning ear work; sync tests keep drill ids, params, families and problem ids matched with the code | Sync tests pass; the example ear plan validates *Done:* Done: `references/ear.md` (hearing vs mapping vs memory, quizzes, due items, quiet days, the ear battery, reading the numbers), `references/example-ear-plan.json`, ear sections in `metrics.md` and `cues.md`, SKILL.md steps for ear work; sync tests check listening drills, quiz families, every plan and block key, ear problem ids and measures, and the example ear plan. No catalog cues for ear drills yet: plans give their own text. |
| P5-14 | **End-to-end check**: I run the ear battery; the digest's ear section and `vcoach problems` make sense to me; a fresh agent with the skill plans ear work; the app runs it | All six success steps (section 1) pass on my laptop *Rehearsed headlessly 2026-12-02 (section 3.4):* the app ran the whole ear battery with a simulated singer and listener and logged it; `digest`, `ear` and `problems` read it back; a fresh agent with only the skill planned ear work, validated and installed it; that plan ran end to end in the app. The rehearsal found five things, fixed in PRs #70–#73. What is left is the run with my voice and ears (checklist in section 3.4) |

### 3.4 P5-14 checklist (with sound)

Everything except my own voice and ears was rehearsed headlessly on 2026-12-02
(`crates/vc-app/src/rehearsal.rs`). What the rehearsal found and fixed:

- interval echoes drew intervals at random, so a short block could skip the wide ones (#70: each
  interval and direction once before any repeats);
- one ear battery could never show `interval-size` or `melody-memory` (#71: M6 added to the sung
  echoes, 10 takes; 4- and 5-note tunes sung twice; about 9 minutes, 10 with the drone);
- the digest called where an echo started its "typical error"; quizzes showed no score (#73);
- `melody-memory` had no probe (#73: `imagine-first`, compared on notes lost);
- the skill had no path for low-confidence problems or for first-day due items (#73).

To finish P5-14:

1. Merge #70, #71, #72, #73, #74 and #75 in that order, then `git pull`, `cargo build --release`
   and `cargo install --path crates/vc-cli`.
2. Install the battery: `vcoach battery --ear --headphones` with headphones or AirPods as the
   output (the drone part), or `vcoach battery --ear` on the laptop speakers.
3. Start the app on that output: `target/release/vocal-coach --out AirPods` (or `--out Built-in`)
   and run Today's plan to the end, about 10 minutes. The mic stays the laptop mic.
4. Read `vcoach digest`, `vcoach problems` and `vcoach ear`: do the ear section and the problems
   match how it felt? (Success steps 1–4 and 6.)
5. In a new agent session with the skill, ask: "Use the vocal-coach skill. I just ran the ear
   battery. Read the digest, the problems and my ear items as the skill says, tell me how it went,
   then write tomorrow's ear plan, validate it and install it."
6. Open the app: Today's plan shows that plan; run it (success step 5 if it has `imagine_s`).

When all of that holds, P5-14 is done and so is phase 5.

## 4. Design notes

### 4.1 Why phase 5 now

The phase 2 battery (2026-11-29) showed pitch matching on single notes is accurate (median error
under 10 cents), while five-note scales keep only about a quarter of their notes in tune, many
takes drop notes or start a step off, and on the vowel ladder and the swell I sang a steady
3 semitones under the reference after a 1.5 s pause. The ear check said I hear differences of about
13 cents (measured while the pitch lane still showed the tones, so it may flatter). That points at
**melody memory and hearing-to-voice mapping**, not at pitch hearing itself: exactly what sung
interval and melody work trains (research 14.1).

### 4.2 Interval errors

An interval error compares two sung notes with each other, so it does not care where the take
started. For each pair of consecutive expected notes that were both sung (from the scale
alignment), the error is (sung₂ − sung₁) − (expected₂ − expected₁) in cents. The take's
interval error is the median of those; per-interval values go in the take file, so the digest can
show, for example, that fifths come out 30 cents small. Contour is right when the sung step goes
the same way as the expected one (a repeated note counts as right when the sung step is within
50 cents).

### 4.3 Drone and the mic

Phase 1 measured the laptop speakers' tone in the mic at about the level of my voice (spike S4).
A drone under the singing turn would then be tracked instead of the voice, or mixed into it. So
the drone drill needs an output that is not the built-in speakers (headphones, earbuds, AirPods as
output); the app checks the output device and refuses otherwise, with a message. Bluetooth delay
does not matter for a steady drone. The leak check looks at the first 0.3 s of the turn before the
singer starts: a steady pitch at the drone's frequency (or an octave of it) means the mic hears the
drone, and the take is marked `drone_leak: true` and left out of tuning results.

### 4.4 Spaced repetition from the logs

There is no separate state file. `vc-log::ear` reads the ear takes of the last 60 days in time
order and replays them into Leitner boxes: right → up one box (at most once per day per item),
wrong → box 1. Due = last seen + [0, 1, 2, 4, 8] days for boxes 1–5. Item keys are short strings,
for example `interval-echo:P5:up`, `interval-sing:m3:down`, `melody-echo:5`,
`interval-names:M6`, `chord-quality:dim`, `scale-degrees:6`, `drone:3`. Within a session, the
drill mixes the due items in random order (research 14.2: random practice transfers better).

### 4.5 Quiz answer sets

The quiz grows its answer set like a staircase grows difficulty: start with the easiest contrast
(intervals: P5 and M2; chords: major and minor; degrees: 1 and 5), add the next item in a fixed
order when the last eight trials are ≥ 80% right, remove the newest below 50%. That keeps
accuracy near 70–80% (research section 6) and logs which set each trial had, so accuracy is only
compared within the same set.

## 5. Left out of phase 5, on purpose

- **Sing-along with a drone on the laptop speakers**: needs the phase 4 echo canceller.
- **Rhythm**: the timing of melody notes is not scored, only their pitch and order.
- **Harmony** (singing a second part against a melody) and **real songs**: after the basics work.
- **Absolute pitch** naming: not a goal for a singer.
