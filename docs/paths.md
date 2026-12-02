# Learning paths

A path is a course: an ordered list of lessons, shown on the app's **Paths** page. Each lesson is a
short plan in the same format the coach writes (`skill/vocal-coach/references/plan.schema.json`),
so it runs exactly like today's plan, block by block, and its takes are logged the same way. A
session that ran a lesson carries the plan id `path-<path id>-<lesson number>`, for example
`path-voice-basics-3`.

## Shipped paths

Path files live in `data/paths/` and are built into the app.

- **Voice basics** (`voice-basics.toml`): ten lessons from waking the voice to a first song: glides
  and held notes, single notes, five-note scales, steady tone, small steps, short tunes, bigger
  jumps, breath for long lines, longer tunes, then a song line by line. This is the path to start
  with: it trains the throat to land on notes before any song asks for it.
- **Azerbaijani songs** (`songs-azerbaijani.toml`) and **German songs** (`songs-german.toml`):
  made from the songs in `data/songs/azerbaijani/` and `data/songs/german/`, easiest song first.

## Writing a path by hand

```toml
id = "voice-basics"
title = "Voice basics"
summary = "One sentence about what the path teaches."

[[lessons]]
title = "Land on the note"
summary = "One sentence about the lesson."

[[lessons.blocks]]
drill_id = "pitch-match"
reps = 6
cue = "live-pitch"
params = { low = "C3", high = "G3" }
```

A block takes the keys of a plan block (`drill_id`, `reps`, `cue`, `params`, ...). The test
`every_shipped_lesson_is_a_valid_plan` in `crates/vc-drills/src/paths.rs` checks every lesson of
every shipped path against the plan checker.

## Song paths

A path file with `songs = "<pack>"` instead of lessons gets its lessons from the songs in that pack
(`data/songs/<pack>/` and the singer's own `<data folder>/songs/<pack>/`). For each song:

1. Two lines at a time: each line twice with the reference playing along, three times alone, then
   both lines together.
2. The whole song, up to four lines per take.

The singer's own song packs get a path of their own without a path file: `songs/my/` becomes
"My songs", any other pack "Songs: <pack>". See `docs/song-format.md` for writing songs.

## Progress

A lesson is done once every block of it has run. Lessons done are kept in
`<data folder>/paths/progress.json` (`~/.local/share/vocal-coach/paths/progress.json` by default),
by path id and lesson index, with the time each was finished. The first lesson not done is marked
**Next**; any lesson can be started, and a done lesson can be run again.
