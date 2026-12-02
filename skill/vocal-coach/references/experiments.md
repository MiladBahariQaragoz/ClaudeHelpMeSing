# Personal experiments

An experiment answers one question about this singer ("Does a straw warm-up make my tone
clearer?", "Do I match pitch better without the live line?") by giving two or three conditions to
the days in a balanced, shuffled order and comparing one measure between them. Days are the
replicates, so a good week does not favour one condition. Read this before you start one.

## When to run one

- A probe (`references/problems.md`) gives a quick answer inside one session. An experiment is for
  a question that a single session cannot settle: something that may work over days (a warm-up, a
  feedback level, imagining first), or a probe that came out "no clear difference" twice.
- Run at most one experiment per drill at a time, and only while the singer practises most days.
- Ask the singer first. They must sing the tagged blocks every day it runs.

## The file

```json
{
  "schema_version": 1,
  "id": "straw-warm-up",
  "question": "Does a straw warm-up make my tone clearer?",
  "drill_id": "sustain",
  "measure": "cpps_db",
  "days": 10,
  "seed": 4127,
  "conditions": [
    {"id": "plain", "change": {}},
    {"id": "straw", "label": "Straw warm-up today",
     "change": {"warm_up": {"drill_id": "siren", "reps": 2, "params": {"condition": "straw"}}}}
  ]
}
```

- `id` and each condition's `id`: lower-case letters, digits and dashes.
- `measure`: one of `hit_pct`, `median_abs_cents`, `within_tolerance_pct`, `steadiness_cents`,
  `cpps_db`, `h1_h2_db`, `onset_rise_ms`, `held_s`, `swell_db`, `range_high_midi`, `breaks`,
  `interval_error_cents`, `similarity`, `dynamic_range_db`, `vibrato_extent_cents`,
  `loudness_dbfs`. It is read on the takes of `drill_id` only.
- `days`: 4 to 60, at least two per condition. Ten days for two conditions is a good start.
- `seed`: any number. The same seed always gives the same order of conditions.
- `change`: what the condition does to every block tagged with the experiment: `feedback_level`,
  `params` (merged key by key: `condition`, `imagine_s`, `along`, …), `cue`, or `warm_up` (a whole
  block run once before the first tagged block). An empty change is the block as written. The
  first condition is the baseline the others are compared with.
- `label`: told to the singer on the card that day. When the conditions differ only in the
  feedback level the experiment is **blind**: no label is shown, and the singer finds out when the
  take starts.

## Running it

1. Write the file, then `vcoach experiment start <file>` (add `--on <date>` to start another day).
   It checks the file and that every condition makes a valid block of the drill, sets the first
   day and saves it in the data folder.
2. Put `"experiment": "<id>"` on the blocks of the experiment's drill in every plan while it runs.
   The app applies the day's condition when it loads the plan, and every take of those blocks logs
   `experiment {id, condition}`. Keep the rest of the plan the same from day to day.
3. `vcoach experiment status` (or the digest's **Experiments** block) shows where it stands.
4. `vcoach experiment stop <id>` ends it early; its blocks then run as written.

## Reading the result

For each condition: the days, the takes, the median of the day values and their spread. For each
condition against the first: the difference of the day means, a 90% interval (bootstrap over the
days), Hedges' g (the difference in standard deviations), the singer's normal day-to-day spread
(never below the smallest change that matters for the measure), and a verdict:

- **clear**: the interval leaves out zero and the difference is at least the normal day-to-day
  spread. The status says which condition is better. Act on it: keep the better condition in plans.
- **no difference**: the whole interval lies within the normal day-to-day spread. Drop the change,
  or keep whichever the singer prefers.
- **unclear, keep going**: fewer than three days per condition, or the interval is too wide. Let it
  run its days; if it ends unclear, say so plainly and either extend it with a new start or move
  on.

With five days a side, a real effect about twice the day-to-day spread reads clear about four
times in five, and no effect reads clear about once in fifteen. Treat a clear result as good
evidence, not proof, and say how many days it rests on.
