# Metrics (phase 1)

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
| `range_low_midi`, `range_high_midi` | Siren takes: lowest and highest pitch reached. | Smoothed, so single-frame tracker errors do not count. The top over sessions is a rough range map, not a limit to push. |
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
6. **In-session scores flatter.** A retention ("cold") block at the start of a later session shows what
   was actually learned.
