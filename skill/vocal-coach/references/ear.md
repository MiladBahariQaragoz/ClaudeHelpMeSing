# Ear training

Singing in tune needs three things, and they fail separately:

1. **Hearing**: telling two pitches, intervals or chords apart.
2. **Mapping**: turning what is heard into the voice (the right note, the right size of step).
3. **Memory**: holding a tune in the head long enough to sing it back.

A singer who misses notes can be weak at any of them, and each needs different practice. The ear
drills measure them apart, and `vcoach problems` names which one the logs point to. Read this
before you plan ear work.

## The ear drills

| Drill | What it measures | Sung? | Key numbers |
|---|---|---|---|
| `pitch-discrimination` (ear check) | Hearing: the smallest pitch difference heard the right way round about 71% of the time | no | `discrimination_cents` |
| `interval-names` | Hearing intervals: name the interval between two notes | no | quiz accuracy, the answer set |
| `chord-quality` | Hearing chords: major, minor, diminished, augmented | no | quiz accuracy, the answer set |
| `scale-degrees` | Hearing in a key: which degree a note is after a cadence | no | quiz accuracy, the answer set |
| `interval-echo` | Mapping intervals: hear two notes, sing both | yes | `interval_error_cents` (step error, wherever the singer started) |
| `interval-sing` | Mapping from the name: hear one note and the interval's name, sing both | yes | `interval_error_cents` |
| `melody-echo` | Memory and mapping: hear a short tune, sing it back | yes | `notes_kept`, `contour_ok`, `interval_error_cents` |
| `drone` | Tuning against a fixed sound, degree by degree (headphones) | yes | per degree: cents vs equal temperament and vs pure intervals; `drone_leak` |

Every sung ear take is scored by the **steps** between the notes, plus the **first note**. The first
note may sit a little off (within the drill's tolerance, ±50 cents by default: it is still the note
that was heard); further off, the take is a miss whatever the steps, because the tune began on
another note. Later notes are judged only through the steps, so a small drift inside the tune is not
counted twice. The digest says how far the first notes were and how many were too far; echoes that
keep starting too far from the note just heard count as evidence for `pitch-mapping`.

**Imagine first** (`params.imagine_s`, 1–5 s, any drill with a reference): after the reference, a
silent pause with "Hear it again in your head" before the turn. It trains audiation (hearing music
in the head) and is the main tool for memory problems. Comparing blocks with and without it shows
whether imagining helps this singer.

## Hearing, mapping or memory?

Start from `vcoach problems`:

| Problem | What the logs show | What to plan |
|---|---|---|
| `pitch-hearing` | Ear check above 25 cents, or a quiz under 70% with only two very different answers | Listening first: the ear check now and then, `interval-names` and `chord-quality` quizzes on due items. Keep the sung drills easy (wide tolerance, `live` feedback) so singing does not depend on what is not yet heard. |
| `pitch-mapping` | Ear check fine (25 cents or finer) but sung steps or matched notes off | Sung ear drills with feedback: `interval-echo` on the intervals that miss, `pitch-match` with the live line (probe `live-line`), the `drone` with headphones. Fade the feedback as it improves. |
| `melody-memory` | Long tunes lose notes, short ones do not, and the kept notes are in tune | `melody-echo` at the longest length that still mostly works, with `imagine_s` 2–3, then one note longer once it is kept at about 70%. |
| `interval-size` | Fifths and wider consistently too narrow (compressed) or too wide | `interval-echo` / `interval-sing` on those intervals (`params.intervals`), and the `drone` to hear when a fifth sits right. |

When there is no ear check in the logs yet, `pitch-mapping` cannot be told from `pitch-hearing`.
Put the ear check (a `pitch-discrimination` block) at the start of the next plan; it takes about 3
minutes. `inaccurate-pitch` (held notes off) and `pitch-mapping` often show together; the ear check
decides whether the cause is in the ear or in the voice.

## The quizzes

A quiz block (`interval-names`, `chord-quality`, `scale-degrees`) plays a stimulus and the singer
picks the answer. Nothing is sung, so a quiz is fine on a rest day.

- The answer set starts with two answers that sound very different (a fifth and a second; major
  and minor; degrees 1 and 5) and grows by the next answer when the last eight questions on it
  were at least 80% right. It shrinks when they fall below 50%. Accuracy therefore settles around
  70–80% by design: **a steady 75% with a growing set is progress**, not a plateau. Read the answer
  set (`current_set` in the digest) as the level.
- `params.answers` fixes the set, for example `["m3", "M3"]` to work on telling the thirds apart.
  Then accuracy is directly comparable between sessions with the same set.
- `reps` is the number of questions (default 30, about 4–7 minutes).

## Spaced repetition: due items

Every ear take records the items it practised and whether each was right: an interval in its
direction (`P5 up`; right when the step was within tolerance and the first note was near the note
heard), a melody length (`length 5`; right on a hit), a drone degree (`degree 3`), a quiz answer
(`m3`).
`vcoach ear` rebuilds each item's Leitner box (1–5) from the logs: a day where at least 80% of an
item's attempts were right moves it up one box, any other day sends it back to box 1. An item is due
again 0, 1, 2, 4 or 8 days after its last review, by box.

- `vcoach ear` (or `--json`) lists the items per drill with box, when each is due, and recent
  accuracy. The digest's ear section counts the items due.
- A block with `"items": "due"` (interval drills: 3 intervals; quizzes: 4 answers) takes its
  targets from the due items at block start, lowest box first, topped up with the weakest. Use it
  for routine ear practice instead of picking intervals yourself. Without history the block's own
  intervals or answers are used.
- Right after the first ear session (or the ear battery) nearly every item sits in box 1 or 2 and
  comes due on the same day, so "due" picks are close to random. Until the boxes spread out (about
  a week of practice), set `params.intervals` or `params.answers` to the items that missed instead.
- Box 4–5 items with high accuracy are learned. A family whose items keep falling back to box 1 is
  the place to slow down: fix its set with `params.answers` or narrow `params.intervals`.

## Quiet days

When the voice needs rest (a cold, hoarseness that is not yet a safety referral, a long day of
talking, a voice-use spike in the digest), use `vcoach plan quiet`: the ear check and the three
quizzes, nothing to sing, about 10 minutes. You can also write your own plan with only listening
blocks. Say in `safety_note` why it is a quiet day.

## The ear battery

`vcoach battery --ear [--headphones]` measures the ear the same way each time (see
`references/drills.md`, The ear battery). Suggest it about every two weeks when ear work is the
focus, and compare its results only with earlier ear batteries.

## Reading the numbers

- **Ear check**: lower is finer. Untrained listeners often land between 10 and 50 cents; under
  about 15 is good. One check is noisy: compare the median of several.
- **Step error** (`interval_error_cents`): sung step minus asked step. Negative on an upward step
  means it came out too small. The digest's `size_error_cents` turns this into "too narrow / too
  wide" whichever way the step went.
- **Notes kept**: asked notes that were sung at all. Missing notes are memory, not pitch.
- **Drone**: `et_cents` is against the piano tuning, `just_cents` against the pure interval over the
  drone. Singers tuning by ear against a drone often land nearer the pure interval (a major third
  about 14 cents below the piano's): that is good ears, not an error. Takes with `drone_leak` (the
  mic heard the drone) are left out; if most are, ask for headphones.
- Quiz accuracy is only comparable between quizzes with the same answer set.

## Writing an ear plan

`references/example-ear-plan.json` is a complete ear plan: the ear check, an interval quiz on due
items, interval echoes on due items, and a melody echo with imagine-first. Keep the usual rules: one
focus, 5–15 minutes, about 70% success. Mix listening and singing in one plan: hearing an interval
in a quiz and then singing it in an echo helps both.
