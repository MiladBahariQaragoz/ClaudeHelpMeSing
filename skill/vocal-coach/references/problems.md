# Problems

`vcoach problems [--since 14d] [--json]` lists the problems the logs show, most likely first, judged
by the singer's style (the style of the newest session; see `vcoach styles`). Each comes with its
evidence in numbers, a confidence, the probe that would test it, and drills that work on it.

These are hypotheses, not diagnoses. A rule fires when a measure passes a threshold; that tells
you where to look, not what is wrong. Test before you build a plan around one.

## How sure to be

| Confidence | What it means | What to do |
|---|---|---|
| `low` | Under five takes show it, or only one session | Mention it at most as "worth watching". Do not build a plan on it. |
| `medium` | Enough takes, but not far past the threshold, or not over three sessions | Plan a probe for it (below) next to the training. |
| `high` | 15 or more takes over three or more sessions, well past the threshold | You can make it the focus. A probe still helps decide which fix to try. |

Confidence goes up when the noise bands say the latest session is worse than usual on a related
measure, and up or down by one level after a probe (see `probe_result`).

Pick **one** problem as the focus: the first `high` one, or, if there is none, the first `medium`
one, with a probe. Ignore the rest for now and say so.

## The catalog

| id | What it means | Evidence the rule uses | Probe | Drills |
|---|---|---|---|---|
| `inaccurate-pitch` | Held notes miss the target | Pitch-matching median error past the style's tolerance (pop ±30 cents, classical ±20), or under 70% of five-note-scale notes in tolerance | `live-line` | pitch-match, siren, five-note-scale |
| `scooping` | Notes start below and slide up | 30% or more of onsets start further below the note than the style allows (pop 80 cents, R&B 150, classical 30) | `live-line` | pitch-match, sustain |
| `flat-endings` | Held notes sag flat by the end | Median drift of notes held 1 s or more is 12 cents or more flat | `split-phrase` | sustain, five-note-scale, s-z |
| `sharp-endings` | Held notes creep sharp | The same, sharp | `split-phrase` | sustain, five-note-scale, s-z |
| `weak-breath` | Breath runs short or unsteady | Any of: longest comfortable note under 10 s; s/z ratio over 1.4; sustains fading over 2 dB per second; swells under 6 dB each way. More pieces, more confidence | `split-phrase` | s-z, max-sustain, messa-di-voce |
| `mouth-closed` | The jaw stays closed | Any of: camera mouth opening hardly rises with pitch (r under 0.1 over sirens and scales); vowel space under 0.25 kHz²; F1 of /a/ under 600 Hz | none yet | vowel-ladder, siren |
| `face-tension` | Brows or chin work with the pitch | Camera: brow raise or chin lift against pitch r over 0.35 over sirens and scales | `relaxed-face` | siren, five-note-scale |
| `breathy-tone` | Air in the tone | H1–H2 above the style's limit (pop 12 dB, classical 6), or CPPS under 11 dB | `straw-siren` | siren, messa-di-voce |
| `pressed-tone` | Squeezed, hard tone | Hard onsets (loudness rise under 25 ms) in 40% of takes with H1–H2 under −2 dB, or in 60% of takes | `straw-siren` | siren, messa-di-voce |
| `register-break` | A flip or crack at one place | Sirens flip register near the same note (±1 semitone) in two or more sirens (from the voice map) | `straw-siren` | siren |
| `little-ring` | Little 2–4 kHz energy | SPR (strongest peak 0–2 kHz minus 2–4 kHz) over 34 dB (28 dB for classical, belt and rock) | none yet | sustain |
| `vibrato` | Vibrato missing, too wide or odd rate | Under 20% of held notes with vibrato where the style expects it (classical), extent wider than the style's usual, or rate outside 4.5–7 Hz | none yet | sustain, messa-di-voce |
| `pitch-hearing` | Small pitch differences are hard to hear | Ear check median above 25 cents, or a quiz under 70% right over 16 or more questions with only two very different answers to choose from | none yet | pitch-discrimination, interval-names, chord-quality |
| `pitch-mapping` | Hears well but the voice does not land where the ear says (research 14.1) | Ear check 25 cents or finer, and sung interval/melody steps (median, 4+ takes), the first notes of the echoes (median, 4+ takes) or pitch matching (3+ takes) off by more than the style's tolerance | `live-line` | pitch-match, interval-echo, drone |
| `melody-memory` | Longer tunes lose notes, though the kept notes are in tune | Melody echo: at least 20 points fewer notes kept in tunes of 5+ notes than in tunes of up to 4 (3+ takes each), with the long tunes' steps within tolerance | `imagine-first` | melody-echo |
| `interval-size` | Wide intervals come out consistently too narrow or too wide | Fifths and wider in interval drills: median size error 30 cents or more, 70% of 4+ takes the same way | none yet | interval-echo, interval-sing, drone |
| `flat-dynamics` | Phrases stay at one loudness | Phrase takes: the loudness range (5th to 95th percentile) has a median under 6 dB over 4+ takes (imitations are left out: they should follow their reference) | none yet | messa-di-voce, contrast (soft-loud), phrase |
| `late-vibrato` | Vibrato missing or tacked on late in phrases | Long phrase notes (0.8 s+, 5+ of them): where the style expects vibrato (classical), under 30% with it or a median onset later than 0.6 s; where it is optional, a median onset later than 1 s. Never for styles where it is rare | none yet | sustain, messa-di-voce, phrase |

Things the app cannot see yet: posture, shoulder breathing, jaw vibrato, phrase-level breath marks,
and anything about songs. Ask the singer about those; do not guess from the numbers.

## Probes

A probe tests one problem with two blocks on the same drill and notes: a `plain` block and a
`helped` block that changes one thing that should help if the problem is real. The recipes are in
`references/drills.md` (Probes). After the singer has sung it, run `vcoach problems` again and read
the problem's `probe_result`:

- `helped`: clearly better with the help. The problem is real and responds to that fix; it moves up
  a level. Build the next plans on the helped version, then fade the help.
- `no-change` or `worse`: the help did not help. The problem moves down a level: the cause may be
  elsewhere. Look at the next problem, or ask the singer what they noticed.

One probe is one small experiment. Order effects (warming up, tiring) favour the second block, so
repeat a probe in another session before you change course because of it.

A probe plan for `face-tension` with medium confidence (a siren warm-up, the two arms, and a short
focus block):

```json
{
  "schema_version": 1,
  "plan_id": "plan-2026-12-10",
  "written_by": "coach-skill",
  "written_at": "2026-12-09T20:00:00+01:00",
  "focus": "Test whether a relaxed face changes the high notes",
  "rationale": "Brows rise with the pitch in sirens (r = 0.52 over 12 takes, medium confidence). The probe checks whether keeping the face soft changes that.",
  "blocks": [
    {"drill_id": "siren", "reps": 3, "params": {"low": "A2", "high": "A3"},
     "feedback_level": "after-take", "note": "Warm up."},
    {"drill_id": "siren", "reps": 3, "params": {"low": "A2", "high": "A3"},
     "feedback_level": "after-take", "probe": {"problem": "face-tension", "arm": "plain"},
     "note": "Sing as usual."},
    {"drill_id": "siren", "reps": 3, "params": {"low": "A2", "high": "A3"},
     "cue": {"type": "literal", "id": "probe-relaxed-face"},
     "feedback_level": "after-take", "probe": {"problem": "face-tension", "arm": "helped"},
     "note": "Same sirens, face soft."},
    {"drill_id": "pitch-match", "reps": 6, "params": {"low": "A2", "high": "A3"},
     "feedback_level": "after-take", "note": "Short focus block."}
  ],
  "safety_note": null
}
```

## Before you name a problem

- Read the digest notes first: a Bluetooth mic, processing on the input (echo cancelling, auto
  gain), a gain that moved on its own, or a noisy room make loudness, onset and tone evidence
  unreliable. Say so and lean on pitch evidence only.
- Check the style. A slide into a note is a fault in classical singing and part of the sound in R&B;
  the rules already use the style's tolerances, so if the singer sings in another style than the
  one logged, ask them to set `style` in the app settings.
- Never present a problem as a medical finding. Breathy or pressed tone, a sudden loss of range or
  persistent hoarseness can have medical causes; follow `references/safety.md`.
