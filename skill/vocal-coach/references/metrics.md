# Metrics

What the app measures, how to read each number, and what to be careful about. The full file format
is in the app repository at `docs/schema/v1.md`. This page covers what a coach needs.

## Units and words

- **Cents**: 100 cents make one semitone (one piano key). Positive means sharp (too high) and
  negative means flat (too low). Listeners start to hear a sung note as out of tune at about 15–20
  cents. Musicians hear less.
- **MIDI number**: a note's number on the piano. A3 = 57, C4 (middle C) = 60, and +1 is one semitone
  up. The digest gives note names; the take files also give MIDI numbers and Hz.
- **Take**: one try at a drill. The app plays a reference, the singer sings it back, and the take is
  scored.
- **Feedback level**: how much the singer saw during the take. See `drills.md`. Only compare takes
  that had the same level.

## Outcomes

| Outcome | Meaning |
|---|---|
| `hit` | Pitch matching: held a note within tolerance of the target. Scale: at least 7 of the 9 pattern notes within tolerance (before 2026-11-29: all 9). Siren: reached the top band. |
| `miss` | Sang, but outside tolerance (scale: at least one note off or missing; siren: turned back before the top). |
| `no-steady-note` | Sang but never held one pitch (sliding around). Not used for sirens. |
| `silent` | Nothing sung, or too quiet to register. Silent takes are left out of hit rates and of the tolerance ladder. |

**Hit %** in the digest is hits out of the takes that were sung (silent takes are left out).

## Pitch numbers

| Metric | Meaning | How to read it |
|---|---|---|
| `cents_error` | Pitch matching: the held note against the target. Scale: the median error of the sung pattern notes. Siren: the highest pitch reached against the top (negative = fell short). | The sign says the direction. The digest's "typical error" is the median over the takes. Consistently negative means the singer tends to sing flat. |
| `median_abs_cents` | Median size of the error, ignoring the direction. | Lower is better. Under 20 is good for a beginner; under 10 is very accurate. |
| "found the note after trying others" (digest, `searched`) | Pitch-matching hits where the singer first held one or more other notes, outside the tolerance, and then slid or stepped to the target. | The singer is finding the note by ear while singing rather than starting on it. Common early on. Worth a cue to hear the note first (focus `onset`) when it is most of the takes. |
| `tolerance_cents` | How close counted as a hit for that take. | Staged ladder: ±50 → ±30 → ±20 → ±15. The app tightens it after 8 hits in 10 takes and loosens it after 2 or fewer in 6. A plan can fix it instead. |
| `steadiness_cents` | Pitch spread of the held note (standard deviation). | Under about 15 is steady. Vibrato raises it, so it is not a fault by itself. A rise over sessions on the same notes suggests a breath or tension issue. |
| `onset_cents` | Offset during the first 150 ms of the note. | Below −60 means the singer scooped up into the note ("N scooped" in the digest). A habit worth a cue (focus `onset`), not a big fault. |
| `notes_expected`, `notes_hit` | Scale takes: notes in the pattern, and how many were sung within tolerance. | Shown as "notes in tune 41/54". Missing notes (`pattern_notes[].sung` is `null` in the take file) mean the singer lost the pattern, not the pitch. |
| `range_low_midi`, `range_high_midi` | Siren takes: lowest and highest pitch reached. Phrase takes: the 5th and 95th percentile of the sung pitch. | Smoothed, so single-frame tracker errors do not count. The top over sessions is a rough range map, not a limit to push. |
| `breaks` | Siren takes: sudden pitch jumps (`jump`, typically a register flip) and short cut-outs (`gap`). | Breaks around the same notes in many takes mark the singer's passaggio (register change). Fewer breaks over time at the same notes is progress. Never treat it as a fault to force through. |
| `phonation_s` | Seconds voiced during the singing turns. | The voice-load measure. The digest gives voiced minutes per day and flags a spike. |

## Face numbers (camera on)

Face values are measured as **changes from the singer's neutral (relaxed) face**, recorded at the
start of the session (`face_baseline` `neutral`). When no neutral face was recorded they are raw
(`face_baseline` `raw`), and the digest notes it. Do not compare raw values with neutral-relative
ones.

| Metric | Meaning | How to read it |
|---|---|---|
| `face_found_pct` | Share of camera frames in the singing turn with a face. | Below about 80, the face numbers are unreliable: the singer moved out of view, or the light was poor. |
| `mouth_open_median` | Median mouth opening while singing (a landmark ratio, scaled by eye distance). | Relative to neutral, 0 = as relaxed. Higher means a more open mouth. Mainly useful as a trend for a singer who keeps the mouth too closed. |
| `brow_raise_vs_pitch_r` | Correlation (−1…1) between brow raise and sung pitch. | Above about +0.4 means the brows rise with the pitch: a common tension habit ("reaching" for high notes with the face). |
| `mouth_open_vs_pitch_r` | Same, for mouth opening. | Positive is healthy: the mouth opens more as the pitch rises. Near 0 or negative on rising lines suggests the mouth stays closed on high notes. |
| `head_pitch_vs_pitch_r` | Same, for head pitch. | Above about +0.4 means the chin lifts on high notes, another reaching habit. |

The correlations need a moving pitch (sirens and scales). On a single held note they are `null`.

## Ratings (the singer's own)

After a take the singer can rate it from 0 to 10. The rating rows are off by default
(`rate_takes = true` in the app's `settings.toml` turns them on), so most takes have no ratings.
When they are missing, ask the singer in the conversation how the session felt instead.

- `effort`: how hard it felt (0 = no effort, 10 = maximum).
- `ease`: how free it felt (0 = stuck, 10 = effortless).
- `cue_clicked`: how much the cue in effect helped.

High effort with low ease on a drill that scores well suggests the singer is pushing. Say so. A cue
type with high `cue_clicked` and a better hit rate is part of the singer's **cue profile**: lead with
that kind of cue.

## Session numbers

- `plan_id` and the digest's "plan …": the plan the session ran. Each take has a `plan_block` (from
  1), or `null` for free practice.
- `noise_floor_dbfs`, `room_steady`: room noise. When the room was not steady, soft singing may have
  registered as silent.
- Devices: a Bluetooth mic is narrowband (pitch only, less reliable). Output latency matters only for
  timing.

## Voice measures (phase 2)

Measured from the take's audio over voiced frames, as medians per take; the take file's `voice`
block has the spread (p10–p90) and per-note values. Old takes get them from `vcoach analyze`.

| Measure | What it is | How to read it |
|---|---|---|
| `cpps_db` (CPPS) | How clearly the voice's harmonics stand out (cepstral peak prominence, as in Praat) | Higher = clearer. A clean sung tone on this laptop mic reads about 14–17 dB; noisy, breathy or rough voice lower. Under about 11 dB is worth a look. Matches Praat within 0.1 dB on average |
| `spr_db` (SPR) | Strongest peak 0–2 kHz minus strongest peak 2–4 kHz | **Smaller = more ring** (the "singer's formant"). About 30 dB is ordinary untrained singing here. The laptop mic and room colour it, so compare only with the same setup |
| `h1_h2_db` (H1–H2) | First harmonic minus second, dB | Higher = breathier, lower (negative) = more pressed. Vowel and pitch move it, so compare the same drill and notes |
| `f1_hz`, `f2_hz` | First two formants (mouth and tongue shape) | F1 rises as the jaw opens. Only on notes at 350 Hz or lower; LPC pulls F1 towards a nearby harmonic, so expect ±8% |
| `vtl_cm` | Apparent vocal tract length from formant spacing | Reads short on an open sung "ah" (about 15 cm for a low male voice). Only a weak hint of voice type |
| `vibrato_rate_hz`, `vibrato_extent_cents` | Vibrato of the longest note (0.6 s or more) | Typical 4.5–7 Hz; extent ±20–120 cents depending on style. Absent = straight tone |
| `onset_rise_ms` | Loudness rise time of the first note (10% → 90%) | Under 25 ms reads hard, over 120 ms breathy. **These thresholds are first guesses**: the singer's takes mostly read about 100 ms, so compare against their own usual before calling it |
| `loudness_slope_db_per_s` | Loudness trend over the longest note | Negative = fading. Over −2 dB per second on sustains suggests running out of air |

Battery measures (see `drills.md`):

| Measure | How to read it |
|---|---|
| `held_s` (longest note, `max-sustain`) | Maximum phonation time. Under 10 s is a warning sign for breath; healthy adults usually reach 15 s or more. Never coach it as a contest |
| s/z ratio (digest `s_z_ratio`) | Longest /s/ divided by longest /z/. About 1 is typical; above 1.4 can mean air escaping while the voice runs. Needs both sounds in one session |
| `swell_db`, `cents_per_10db` (`messa-di-voce`) | How far the swell rises and falls (6 dB or more each way is a good swell), and how the pitch moves as it gets louder (negative = flat when loud) |
| `vowel_space_hz2` (`vowel-ladder`) | Area of the five vowels in the F1–F2 plane. Bigger = clearer vowels, usually a more open mouth. Under 0.25 kHz² counts as small |
| `discrimination_cents` (ear check) | The smallest pitch difference the singer hears the right way round about 7 times in 10. Untrained listeners land around 10–50 cents. Hearing and singing are separate skills: someone can hear 10 cents and still sing 40 off, which points at production, not the ear |

## Expression numbers (phase 4)

Phrase takes (`phrase`) carry an `expression` block in the take file, worked out from the pitch
and loudness frames of the turn (so it needs no audio, and `vcoach analyze` fills it for phrase
takes that lack it). The app shows the same reading as a few sentences on the result card.

| Value | What it is | How to read it |
|---|---|---|
| `dynamic_range_db` (summary; `expression.loudness.range_db`) | Loudness range of the phrase: the 5th to the 95th percentile of the lightly smoothed level of voiced frames, dB | Under 4 dB is a level, flat line; 6–15 dB is a shaped phrase. Mic distance changes it, so compare within a session or the same setup |
| `expression.loudness.peak_at`, `rise_db_per_s`, `fall_db_per_s`, `swells` | Where the loudest moment falls (0 start, 1 end), how fast the level grows to it and falls after it, and how many rises and falls of 4 dB or more (on a ±250 ms smoothed curve) | One swell peaking around the middle is the classic phrase arch; several swells can be deliberate or a level that wanders |
| `vibrato_onset_s` (summary; `expression.notes[].vibrato.onset_s`) | Median delay from the start of a long note's stable part to where its vibrato reaches 70% of its size, s | Notes of 0.8 s or more are judged (`long: true`). Only swings of 4–8 Hz and ±15 cents or more count as vibrato; slower or smaller ones are a straight tone. A late, blooming vibrato (0.3–1 s) is a style choice in many styles; none at all on long notes in a style that wants it can mean holding |
| `expression.slides` (`count`, `median_speed`, `median_s`, `scoops`) | Transitions between notes without a break, their median speed (semitones per second) and length, and notes entered from more than 60 cents below | 12 st/s or more reads as quick (legato); slower is a slide (portamento). Scoops into many notes are a habit to check against the style |
| `expression.timing` (`median_note_s`, `longest_note_s`, `gaps`, `median_gap_s`, `voiced_share`) | Note lengths, breaths or rests of 0.15 s or more inside the line, and the share of the line that is voiced | Compare takes of the same line: a breath that moves from take to take is worth asking about |

### Imitation

| Value | What it is | How to read it |
|---|---|---|
| `loudness_dbfs` (summary, contrast takes) | Median level of the voiced sung frames, dBFS, as the mic heard it | Only compare takes of one session (mic distance changes it). In a soft-loud set the medium take should sit between soft and loud |
| `experiment` (take) | The personal experiment the take's block belonged to and the day's condition: `{id, condition}` | Read through `vcoach experiment status` (day values per condition, interval and verdict), not take by take. See `references/experiments.md` |
| `condition` (take) | The physical condition the take was sung under (`straw`, `cork`, `lying-down`, `hand-on-belly`, `candle`; `none` when a plan said plain) | The digest's "With a condition against plain takes" lines compare a drill's main measures (hit %, error, longest note, CPPS, H1–H2, onset, mouth, breaks) with and without the condition, once there are two takes of each. A condition that helps is a tool; the goal is the plain takes moving toward it |
| `contrast`, `way` (take, contrast drill; `way` alone on shake-up takes) | The pair of a contrast set (`pressed-breathy`, `mouth`, `dark-bright`, `soft-loud`) and which of its three ways this take was | Compare the three takes of a set on CPPS, H1–H2, F1/F2, mouth opening and loudness: the middle way between the extremes on the measure that separates them is the goal. When the extremes do not differ, the singer has not yet felt the contrast |
| `similarity` (summary; `imitation.similarity`) | How closely the take follows the reference once lined up, 0–100: per matched frame 70% pitch (within a semitone after the key) and 30% loudness (within 12 dB after the level), averaged | 90+ is a close copy; 70–90 the shape is there with some notes or swells off; under 70 the take and the reference part ways somewhere. Compare takes of the same reference |
| `cents_error` (imitate) and `imitation.key_offset_cents` | The whole take against the reference, cents (median over notes sung in both) | Taken out before the notes are judged, but it counts for the hit: copying a recording includes its key |
| `imitation.sections[]` (`pitch_cents`, `loudness_db`, `tempo`) | Each reference note (or 0.5 s of a glide) against the take's version, after the key and level offsets; `tempo` 1.2 = that note took 20% longer | `imitation.differences` names the biggest three in words, as the card did |

## Ear numbers (phase 5)

How to read them for coaching: `references/ear.md`.

| Metric | Meaning | How to read it |
|---|---|---|
| `discrimination_cents` | Ear check (`pitch-discrimination`): the smallest pitch difference heard the right way round about 71% of the time. | Lower is finer; under about 15 is good, 10–50 is common untrained. One check is noisy: use the median of several. |
| `interval_error_cents` | Interval and melody takes: median of sung step minus asked step, cents. | Independent of where the singer started (the first note is judged on its own, `start_cents`). Negative on an upward step: the step came out too small. |
| `notes_kept`, `notes_expected` | Melody and interval takes: asked notes that were sung at all, and how many were asked. | Missing notes mean the tune was lost (memory), not sung out of tune. |
| `start_cents` | Interval and melody echoes: the first sung note against the first asked one, cents (takes from 2026-12-02 on). | Within tolerance it is still the note heard; beyond it the take is a miss. The digest line says "first note a median 60 cents flat, too far from the note heard in 10 of 10". |
| echo `cents_error`, `notes_hit` | Interval and melody echoes: median offset of all sung notes from the asked ones, and notes within tolerance of the asked pitch. | Use `start_cents` for where the take began and the step error for the rest; the digest shows neither "typical error" nor "notes in tune" for echoes. |
| echo hit | A melody or interval take is a hit when every asked note was sung, the first one within tolerance of the asked note, every step went the right way, and at least 7 of 9 steps (78%) were within tolerance of the asked step. | A tune with a note missing is always a miss, even with every sung step perfect ("80% kept, 0% hits, steps off by 1 cent" = memory, not tuning). Every step right but the first note too far = "STARTED OFF THE NOTE" on the result card: mapping, not memory. |
| `contour_ok` | Every step that could be judged went the right way (up or down). | A wrong-way step is a memory or hearing slip, not a tuning one. |
| `drone_leak` | Drone takes: the mic heard the drone before the turn. | Leave these takes out of tuning results; ask for headphones if most leak. |
| `echo_leak` | Sing-along takes (`params.along`): the mic heard the reference while it played alone, so the turn sung over it cannot be trusted. Set only on sing-along takes. | The digest leaves these out of every result and counts them as "left out"; if most are, ask for headphones or a lower volume. |
| `items` | Ear takes: each item practised and whether it was right. | Read through `vcoach ear` (boxes and due dates), not take by take. |
| quiz `within_tolerance_pct` | Quiz takes: share of questions answered right (the digest line says "75% right over 12 questions"). | Only comparable between quizzes with the same answer set; about 75% is where the growing set settles. |
| digest `ear` | Ear check, interval size errors (`size_error_cents`: + too wide, − too narrow), melody notes kept by length, quiz accuracy with the current answer set, drone degrees vs ET and pure, items due. | The one place to start ear coaching. |

Ear takes (quiz and ear check) have the outcome `done` or `stopped`; they are counted as checks and
left out of hit rates.

## Maps, bands and estimates (digest)

- **Voice map**: the usual range (medians of the sirens' lowest and highest notes), register breaks
  seen in two or more sirens, and the comfortable band (the run of notes held closest to the
  singer's best steadiness and CPPS). The band can only cover notes that were practised: if the
  plans only used A2–A3, the band cannot show anything outside it.
- **Noise bands**: from five earlier sessions on, the digest compares the latest session with the
  singer's own usual spread for each measure and says "within normal variation" or which measures
  moved past it (better or worse). Use this instead of judging changes by eye.
- **Voice type**: a spread over six types, with a confidence, never a verdict. Low confidence under
  five sessions. Mention it only if the singer asks, or to explain why a range suits them; never
  set ranges from it (use the measured range).
- **Gain drift and input processing**: notes when the mic gain seemed to move on its own or the
  input runs through echo cancelling, noise suppression or auto gain. Then loudness, onset, breath
  and tone numbers are unreliable.

## Caveats

1. **Noise between days is large.** With fewer than five sessions, describe impressions, not trends.
   Call a change real only when it clearly exceeds the usual session-to-session spread and repeats.
2. **The mic is not calibrated.** There are no absolute loudness numbers, only relative ones.
3. **Very low notes** (around G2 and below) are sometimes missed or tracked an octave off. A sudden
   "error" of about ±1200 cents is a tracking error, not singing.
4. **Compare like with like**: the same drill, a similar range, and the same feedback level. Blind
   takes score worse than seen ones at first; that is expected.
5. **Face values** depend on light, distance and camera angle. Use them as trends within a session
   and across similar setups. The face model's expression values also leak into each other: a smile
   raises the brow value, a squint raises the smile value, and a wide-open "ah" raises the brows a
   little. Before calling out brow tension, check that the mouth or smile did not move at the same
   time.
6. **Voice measures depend on the mic and the room.** CPPS, SPR and H1–H2 from a laptop mic are
   only comparable with the same mic, distance and room. Compare the singer with themselves.
7. **In-session scores flatter.** A retention ("cold") block at the start of a later session shows what
   was actually learned.
