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

The defaults (A2–A3) suit a low voice. Set ranges from the digest (the siren `range` and the
targets that were hit), not from voice-type charts.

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
| `drill_id` | `pitch-match`, `five-note-scale`, `siren` | required | |
| `reps` | 1–50 | per drill (above) | Takes in the block |
| `params.low`, `params.high` | Note names C2–C6 (`A2`, `F#3`, `Bb3`) | A2, A3 | `low` must not be above `high`. A siren needs at least 5 semitones between them. |
| `params.tolerance_cents` | 5–100, or `null` | `null` (the staged ladder) | A fixed tolerance for the block. Leave it out to let the ladder adapt (50 → 30 → 20 → 15). |
| `params.summary_every` | 2–20 | 5 | Only with `feedback_level` `summary` |
| `feedback_level` | `live`, `after-take`, `summary`, `none` | `live` | See below |
| `cue` | See `cues.md`, or `null` | `null` | The cue tried in every take of the block |
| `note` | text, up to 300 characters | none | Why this block, shown to the singer |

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
