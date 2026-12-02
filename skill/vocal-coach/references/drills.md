# Drills

The drills the app has in phase 1, and what a plan block can set. Every drill is call-and-response:
the app plays a reference, waits a moment, and the singer sings it back. The speaker never plays
while the singer sings, so the mic never scores the reference.

## Drill ids

| `drill_id` | Name | What one take is | Default range | Default takes | Time per take (with reading the result) |
|---|---|---|---|---|---|
| `pitch-match` | Pitch matching | Hear one note (1.2 s), then sing it back and hold it. Targets are drawn at random from the range, never the same twice in a row. | A2–A3 | 10 | about 13 s |
| `five-note-scale` | Five-note scale | Hear do-re-mi-fa-sol-fa-mi-re-do (0.45 s per note), then sing it back. Every note is scored. The starting note is drawn so the pattern fits the range when it can. | A2–A3 | 6 | about 20 s |
| `siren` | Siren | Hear a smooth glide from `low` up to a top note near `high` and back down (4 s), then sing it on "oo" or a lip trill. Maps range and register breaks. | A2–A3 | 5 | about 18 s |

### Battery drills (phase 2)

These measure the voice more than they train a melody. They run in the battery (`vcoach battery`,
see "The battery" below) and can be used in any plan block. Silence ends each turn early, so a
long window costs nothing.

| `drill_id` | Name | What one take is | Default range | Default takes | Time per take |
|---|---|---|---|---|---|
| `sustain` | Sustain | Hear a note (1.5 s), then hold it on "ah". A hit is 3 s held within tolerance. | A2–A3 | 3 | about 14 s |
| `max-sustain` | Longest note | Hear a comfortable note, then hold "ah" for as long as is comfortable (up to 40 s). Measures maximum phonation time. Always gives the time; a hit just means a second or more of voice. | C3 | 2 | about 30 s |
| `s-z` | S and Z | No reference. A long "sss", then (next take) a long "zzz", each as long as is comfortable. Timed from loudness above the room, so /s/ counts without a pitch. | (no note) | 4 | about 30 s |
| `vowel-ladder` | Vowel ladder | Hear a note, then sing it on "ee, eh, ah, oh, oo" (1.5 s each) without stopping. Formants per vowel give the vowel space. | C3 | 2 | about 20 s |
| `messa-di-voce` | Swell | Hear a note, then sing it soft → loud → soft over about 8 s. A hit: at least 6 dB up and back, the loudest point in the middle 60%, and the pitch in tune. | A2–A3 | 2 | about 22 s |

For `max-sustain`, `s-z` and the vowel ladder, set `low` and `high` to the same comfortable note so
results compare across sessions. Never push for longer times: the numbers are measurements, and
straining to beat them teaches the wrong thing.

The defaults (A2–A3) suit a low voice. Set ranges from the digest (the siren `range` and the
targets that were hit), not from voice-type charts. Without sirens in the period, reuse the range of
the last battery or plan the singer ran (its blocks' `low`/`high`, shown by `vcoach session show`):
the ear battery sits on the bottom octave of the siren range (A2–A3 before any siren).

### Ear drills (phase 5): intervals and melodies

Sung answers: the app plays notes, the singer sings them back. These are scored by the **steps**
between the notes (interval errors), so a take that starts off pitch can still be a hit. A hit needs
every note sung, every step going the right way, and at least 7 of 9 steps within tolerance.

| `drill_id` | Name | What one take is | Default range | Default takes | Time per take |
|---|---|---|---|---|---|
| `interval-echo` | Interval echo | Hear two notes (0.8 s each), then sing both. The interval comes from `params.intervals` (default M2 m3 M3 P4 P5) and `params.direction` (default up), in random order: every interval and direction once before any comes again, so 8 takes over 4 intervals in both directions sing each pair once. | A2–A3 | 8 | about 12 s |
| `interval-sing` | Interval from its name | Hear the first note only and read the interval ("perfect fifth up"), then sing the note and the interval from it. The second note comes from memory of the interval. Default intervals M2 M3 P4 P5 P8, up. | A2–A3 | 8 | about 12 s |
| `drone` | Drone | A drone on the tonic plays under the whole take; the degrees (`params.degrees`, default 1-3-5-3-1, 0.6 s each) play once over it, then the singer sings them against it. Each note is judged against equal temperament (the hit) and against the pure interval over the drone. **Needs headphones or the echo canceller**: the app refuses it on the laptop speakers unless the echo canceller is on (setting `sing_along`, on by default for the built-in speakers), and a take where the mic hears the drone in the gap is marked `drone_leak` and should be ignored. | A2–A3 | 3 | about 18 s |
| `melody-echo` | Melody echo | Hear a short tune in a major key (`params.length` notes, default 4, 0.55 s each; mostly steps, at most one leap up to `params.max_leap` semitones), then sing it back. The result says how many notes were kept and whether the shape was right. | A2–A3 | 6 | about 14 s |

### Expression drills (phase 4)

| `drill_id` | Name | What one take is | Default range | Default takes | Time per take |
|---|---|---|---|---|---|
| `contrast` | Three ways | Hear a note, then hold it one way for about 2 s or more (the turn ends 0.6 s after the voice stops). Takes come in sets of three on one note, in the order of `params.contrast`: one extreme, the other, then the middle (pressed / breathy / balanced by default). The card names the way to sing; after the third take it shows the three side by side (CPPS, onset rise, H1–H2, loudness, F1, F2, mouth opening) and one sentence on whether the middle landed between the extremes on the measure that separates them (H1–H2 for pressed-breathy, mouth opening or F1 for mouth, F2 for dark-bright, loudness for soft-loud). A hit is 1.5 s held. Takes carry `contrast` and `way`. Use it for breathy-tone, pressed-tone, mouth-closed and little-ring: feeling both extremes makes the middle easier to find. Pressed is sung gently and briefly; skip it when the throat is tired | A2–A3 | 3 (one set; use 6 or 9 for more) | about 8 s |
| `imitate` | Imitate | Hear a reference (`params.reference`: an id from `vcoach reference list`, `latest`, or `latest:<drill id>`; `params.section` picks up to 15 s of it), then copy it. The take is lined up with the reference (time-warped, so a slower or faster copy still matches note for note) and scored on the key it was sung in (`cents_error`), each reference note's pitch after the key is taken out, loudness and pace; a hit needs the key and every note within tolerance. The card shows both pitch lines and the three biggest differences in words; the take file has `imitation` with every note. References are kept with "Keep as reference" on any sung result card, or imported with `vcoach reference add <file.wav> --name <text>` (one voice alone, up to 30 s). Old model takes are references too | any (not used) | 3 | the reference twice plus about 4 s |
| `song` | Song phrase | Hear one or more phrases of a song (`params.song`, `params.phrase`, `params.phrases`, `params.verse`), then sing them back with their words, shown on the card. The song is moved into the block's range (`params.low`/`params.high`), by whole octaves when they are enough so it keeps its key. The take is lined up with the song in time, as an imitation is, so short and legato notes count, and scored on the key it was sung in and each note's pitch; loudness is not compared. The result shows both pitch lines and the three biggest differences in words. Use it on paths and to learn songs line by line: phrases one at a time with `along` on the first pass, then without, then two or more phrases together | A2–E4 (the song is placed inside it) | 3 | the phrase twice plus about 3 s |
| `phrase` | Phrase | No reference: a short countdown, then the singer sings a line of a song their own way (`params.text` says which line, shown on the card; without it, one of their choice) for up to `params.max_s` seconds (default 20). The turn ends 1.5 s after the voice stops, so a breath inside the line does not end it. Not scored against notes: the take records how long and how wide the line was (`phrase` in the take file), and the audio is kept for the expression analysis. A take with under a second of voice is a miss ("too short"). | any (not used) | 3 | the line plus about 3 s |

### Listening drills (phase 5): nothing is sung

The app plays a stimulus and the singer answers with the keyboard or buttons. The pitch line is
hidden while they run (the mic hears the stimulus). They take only `reps` (quizzes), `params.low`,
`params.high`, `params.answers` (quizzes) and `note`; a cue, feedback level or probe is refused.

| `drill_id` | Name | What it asks | Default | Time |
|---|---|---|---|---|
| `pitch-discrimination` | Ear check | Two tones: was the second higher or lower? A staircase finds the smallest difference heard about 71% of the time (`discrimination_cents`). Ends by itself, so it takes no `reps`. | A2–A3 | about 3 min |
| `interval-names` | Name the interval | Two notes one after the other: name the interval. | 30 questions | about 4.6 s each |
| `chord-quality` | Chord quality | One chord: major, minor, diminished or augmented. | 30 questions | about 4.4 s each |
| `scale-degrees` | Scale degrees | Four chords (I–IV–V–I) set a major key, then one note: which degree (1–7)? | 30 questions | about 7 s each |

A quiz's answer set starts with two answers that sound very different and grows by the next one
when the last eight questions on it were at least 80% right (shrinks below 50%). Give
`params.answers` to fix the set instead, for example `["m3", "M3"]` to work on telling the thirds
apart; the set then never changes. Quiz takes log every question (`quiz` block) and the share right
as `within_tolerance_pct`; compare accuracy only between takes with the same answer set.

## The battery

`vcoach battery` makes the diagnostic battery today's plan (`vcoach battery --print` only prints
it). It runs every battery drill in a fixed order, on notes taken from the medians of the last six
sirens' lowest and highest notes (A2–A3 before any siren), so its results compare across weeks:

1. `siren` ×3 over the range (warm-up and range map)
2. `max-sustain` ×2 on the comfortable note (about a third of the way up the range)
3. `s-z` ×4 (s, z, s, z)
4. `sustain` ×1 each: low (two semitones above the bottom), comfortable, high (two below the top)
5. `vowel-ladder` ×2 and `messa-di-voce` ×2 on the comfortable note
6. `five-note-scale` ×4 over the range

All blocks use `after-take` feedback and no cue; it takes about 8–10 minutes. Suggest the battery
about every two weeks, or when the user asks what to work on and there is no recent one. Plan ids
start with `battery-`. Do not change its blocks: write your own plan for training, and use the
battery only to measure.

### The ear battery

`vcoach battery --ear [--headphones]` installs the ear battery: fixed sets on the bottom octave of
the same range, so its results compare too. Plan ids start with `ear-battery-`.

1. `pitch-discrimination` (the ear check)
2. `interval-echo` ×10 over M2 m3 M3 P5 M6, both directions, each pair once
3. `melody-echo` at 3, 4, 5 and 6 notes: one, two, two and one tunes (largest leap a fourth)
4. `interval-names` ×12 with the answers fixed to M2 m3 M3 P5
5. with `--headphones` only: `drone` ×3 on 1-3-5-3-1

About 9 minutes (10 with the drone). One run holds enough takes for every ear problem in
`vcoach problems`: four sung intervals of a fifth or wider, and three short and three long tunes. Only add `--headphones` when the user has them on: the app
refuses the drone on the laptop speakers. Use it about every two weeks next to the voice battery,
or when ear work is the focus.

### Quiet days

`vcoach plan quiet` installs a listening-only plan for a day the voice should rest (a cold, a long
day of talking, after a hard session): the ear check, `interval-names` and `chord-quality` on the
due items, and `scale-degrees`. About 10 minutes, nothing to sing. Plan ids start with `quiet-`.

## Probes

A probe tests whether a problem from `vcoach problems` is what it seems: two blocks on the same
drill and notes, one `plain` and one `helped`, where the helped block changes one thing that should
help if the problem is real. Mark both with `"probe": {"problem": "<problem id>", "arm": "plain"}`
(or `"helped"`), give each at least three takes, and put the plain block first. The next
`vcoach problems` compares the arms on the problem's measure: clearly better with the help raises
the problem's confidence one level (it is real and responds to the fix); no difference or worse
lowers it (the cause may be elsewhere).

| Probe | For | Plain block | Helped block |
|---|---|---|---|
| `live-line` | `inaccurate-pitch`, `scooping` | `pitch-match`, `feedback_level` `none` | the same with `feedback_level` `live` |
| `relaxed-face` | `face-tension` | `siren` or `five-note-scale`, no cue | the same with cue `probe-relaxed-face` |
| `straw-siren` | `register-break`, `breathy-tone`, `pressed-tone` | `siren`, no cue | the same with cue `probe-straw` |
| `split-phrase` | `flat-endings`, `sharp-endings`, `weak-breath` | `sustain` or `five-note-scale`, no cue | the same with cue `probe-fresh-breath` |
| `imagine-first` | `inaccurate-pitch`, `melody-memory` | `melody-echo`, `interval-echo` or `five-note-scale`, as usual (for `melody-memory`: `melody-echo` at the length that loses notes, 4+ takes) | the same with `params.imagine_s` 2 (hear it in the head before singing; research 14.11). For `melody-memory` the arms are compared on the share of notes lost |

Cue blocks of a probe use the catalog id: `"cue": {"type": "literal", "id": "probe-straw"}`.
Order effects (warming up, tiring) favour whichever arm comes second, so read a small "helped"
result with care, and repeat the probe in another session before acting on it.

## What a plan block can set

```json
{"drill_id": "pitch-match", "reps": 8,
 "params": {"low": "C3", "high": "G3", "tolerance_cents": 30, "summary_every": 4},
 "feedback_level": "after-take",
 "cue": {"type": "external", "id": "pitch-external-far-wall"},
 "note": "Blind takes: trust your ear."}
```

| Key | Values | Default | Notes |
|---|---|---|---|
| `drill_id` | `pitch-match`, `five-note-scale`, `siren`, `sustain`, `max-sustain`, `s-z`, `vowel-ladder`, `messa-di-voce`, `interval-echo`, `interval-sing`, `melody-echo`, `drone`, and the listening drills `pitch-discrimination`, `interval-names`, `chord-quality`, `scale-degrees` | required | |
| `reps` | 1–50 | per drill (above) | Takes in the block; questions in a quiz. Not for `pitch-discrimination` |
| `params.low`, `params.high` | Note names C2–C6 (`A2`, `F#3`, `Bb3`) | A2, A3 | `low` must not be above `high`. A siren needs at least 5 semitones between them. |
| `params.tolerance_cents` | 5–100, or `null` | `null` (the staged ladder) | A fixed tolerance for the block. Leave it out to let the ladder adapt (50 → 30 → 20 → 15). |
| `params.summary_every` | 2–20 | 5 | Only with `feedback_level` `summary` |
| `params.intervals` | list of `m2` `M2` `m3` `M3` `P4` `TT` `P5` `m6` `M6` `m7` `M7` `P8` | per drill (above) | Interval drills only. Intervals wider than `low`–`high` are skipped |
| `params.direction` | `up`, `down`, `both` | `up` | Interval drills only |
| `params.length` | 2–8 | 4 | `melody-echo` only: notes per melody |
| `params.max_leap` | 2–12 | 7 | `melody-echo` only: largest jump, semitones (never a tritone) |
| `params.degrees` | list of 1–8 scale degrees (8 = octave), up to 8 | `[1, 3, 5, 3, 1]` | `drone` only |
| `params.answers` | 2–12 answers of the quiz's family: intervals `m2` … `P8`; `major` `minor` `diminished` `augmented`; degrees `"1"` … `"7"` | grows with the singer | Quiz drills only: a fixed answer set |
| `params.imagine_s` | 1–5 seconds | none | "Imagine first": after the reference, a silent pause with "Hear it again in your head", then the turn. Any drill with a reference (not `s-z` or `phrase`). Logged on each take as `imagine_s` |
| `params.max_s` | 3–30 seconds | 20 | `phrase` only: the longest turn |
| `params.vary` | 2–6 of `sad`, `happy`, `tender`, `angry`, `slow`, `fast`, `soft`, `loud`, `oo`, `ah`, `ee` | none | Shake-up, any sung drill except `contrast` and `s-z`: one way per take, shuffled, every way once before a repeat; the card says it ("This time: sad") and the take logs it as `way`. Varied practice transfers better than the same take repeated (research on retention): use it once a drill is hit reliably, with reps a multiple of the number of ways. `slow` and `fast` only change phrase, imitate and melody takes; the others change any sung take |
| `params.along` | `true`, `false` | `false` | Sing along: scales, melodies, intervals, `imitate` and `song` play the reference a second time during the turn, so the singer sings in unison with it (the card says "Sing along"). Needs headphones or the echo canceller. A take where the mic heard the reference while it played alone logs `echo_leak: true` and is left out of every result. Use it for a first pass at a new melody or a pattern that keeps missing, then drop it so the singer finds the notes alone |
| `params.condition` | `straw`, `cork`, `lying-down`, `hand-on-belly`, `candle`, `none` | none | Any sung drill: a physical condition for every take, shown on the card and logged as the take's `condition`. The digest compares a drill's takes under a condition with its plain takes once there are two of each. Use a straw for pressed tone, strain and register breaks; a cork for unclear words and a tight jaw; lying down or a hand on the belly for weak breath; a candle for breathy tone. Then run the same drill plain to see whether the change carries over |
| `params.contrast` | `pressed-breathy`, `mouth`, `dark-bright`, `soft-loud` | `pressed-breathy` | `contrast` only: the three ways each note is sung |
| `params.song` | `<pack>/<id>` | none (required) | `song` only: the song, a shipped one (`vcoach song list`) or one in the data folder's `songs/<pack>/<id>.abc` (see `docs/song-format.md`) |
| `params.phrase` | 1 and up | 1 | `song` only: the first phrase sung; every line of music in the song file is one phrase |
| `params.phrases` | 1–8 | 1 | `song` only: phrases sung in one take, with a breath between them |
| `params.verse` | 1–20 | 1 | `song` only: which verse's words are sung |
| `params.reference` | a reference id, `latest`, or `latest:<drill id>` | `latest` | `imitate` only: the recording to copy. The block cannot start until such a reference exists |
| `params.section` | `[from, to]` seconds, at most 15 s long | the first 15 s | `imitate` only: the part of the reference played |
| `params.text` | text, up to 200 characters | none | `phrase` only: the line to sing (a lyric, or "the chorus of your song"), shown on the card and logged on each take |
| `feedback_level` | `live`, `after-take`, `summary`, `none` | `live` | See below |
| `cue` | See `cues.md`, or `null` | `null` | The cue tried in every take of the block |
| `note` | text, up to 300 characters | none | Why this block, shown to the singer |
| `probe` | `{"problem": "<id>", "arm": "plain" \| "helped"}` or `null` | `null` | Marks one arm of a probe pair (see Probes above). Sung drills only |
| `experiment` | an experiment id or `null` | `null` | Joins the block to a running personal experiment (`vcoach experiment start`, `status`, `stop`): each day the app applies that day's condition to the block (its feedback level, cue, params, or a warm-up block before it) and every take logs `experiment {id, condition}`. Put it on the blocks of the experiment's drill, every day the experiment runs; on days it does not run the block is used as written. Sung drills only |
| `items` | `"due"` or `null` | `null` | Interval drills and quizzes only. At block start the app replaces the block's intervals (3) or quiz answers (4) with the items due for review in `vcoach ear` (lowest box first), topped up with the weakest. Interval items carry a direction; mixed directions make the block `both`. Without history the block's own intervals or answers are used |

Unknown keys, drills or values are refused by `vcoach plan validate`, which names each problem.

## Feedback levels

| Level | During the take | After each take | Use for |
|---|---|---|---|
| `live` | Pitch line and target band | Result card with score and a tip | New skills, first sessions |
| `after-take` | Line hidden ("blind") | Result card | When live hit rates are good, to train the ear |
| `summary` | Line hidden | "Take recorded", plus a summary every `summary_every` takes | Building independence |
| `none` | Line hidden | Nothing until the end of the block | Retention checks ("cold" blocks), and confident skills |

Fade the level as a skill stabilizes. Retention is better with less feedback, even though it feels
worse.

## Cues in blocks

- Without a `cue`, the block uses the app's own after-take tips (type `result`): how the take went,
  plus one thing to change.
- With a `cue`, that cue is in effect for every take of the block. The singer sees it before each
  take and, when take ratings are on, rates how much it helped (`cue_clicked`).
- `{"type": "self-model"}` works in `pitch-match` blocks only. The app plays the singer's own saved
  model takes (good earlier takes) as targets, and falls back to piano tones while there are none.
  The singer saves a model from a good take's result card.

## Building a session

- Keep it to about 5–15 minutes. `vcoach plan validate` prints the estimate.
- A good shape:
  1. Optional cold block: the last focus drill, 2–3 takes, `none`. This is the retention check.
  2. Warm-up: a siren, 3–5 takes, `live`, with an easy cue.
  3. Focus block: the drill for the focus, 6–12 takes, at the feedback level the skill is ready for.
  4. Short contrast or transfer block: the same skill on another drill or in another range.
- Mixing targets (pitch matching draws them at random) helps transfer. Repeating the same block
  helps only at the very start of a new skill.
- Aim for about 70% hits in the focus block. Adjust the range, `tolerance_cents` or the feedback
  level, one at a time.

## First plan (no data yet)

When there are no sessions, map the range gently:

1. `siren`: 4 takes, A2–E3, `live`, cue `siren-imagery-ambulance`.
2. `pitch-match`: 8 takes, A2–A3, `live`, no cue.
3. `five-note-scale`: 4 takes, A2–A3, `live`, cue `pitch-imagery-stairs`.

Set the focus to "Find a comfortable range". Then widen or move the range from what the first
session shows.
