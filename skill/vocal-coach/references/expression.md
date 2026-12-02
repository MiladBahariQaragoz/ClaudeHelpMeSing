# Expression, imitation and contrast

Phase 4 drills work on how a line is sung, not only on whether its notes are in tune. Read this
before you plan `phrase`, `imitate` or `contrast` blocks, or before you act on `flat-dynamics` or
`late-vibrato`.

## What the app measures

Phrase and imitate takes are measured as a whole line (`vcoach session show` lists them; the take
files hold the full `expression` record):

| Measure | What it says | Normal |
|---|---|---|
| `dynamic_range_db` | How far the loudness moves within the phrase (5th to 95th percentile). | Expressive phrases move 6 dB or more; under 4 dB sounds flat. |
| `vibrato_onset_s` | Median time from the start of a long note (0.8 s or more) to its vibrato. | Under 0.6 s sounds part of the note; later sounds tacked on. Only matters for styles that use vibrato. |
| `similarity` | Imitate: how closely the take follows the reference once lined up (0–100). | Compare a singer with themselves over time, not with a fixed bar. |
| `loudness_dbfs` | Median level of the take as the mic heard it. | Only compare takes within one session (the mic gain moves between sessions). |

The digest's **Expression**, **Imitation** and **Contrast sets** blocks summarize these over the
period: the phrases' loudness range in the first and the last session, each reference's
similarity from the first take to the newest (and the newest take's biggest differences, in
words), and for each contrast pair how many sets separated the extremes and put the middle between
them.

## Phrase

`phrase` sings a free line (`params.text`, up to `params.max_s` seconds). Nothing is scored against
notes, so feedback is about shape: where the loudness peaks, whether long notes bloom into vibrato,
how notes connect. Use it:

- to hear what the singer does with a line of a song before working on its parts;
- with a shake-up (`params.vary`: `soft`, `loud`, `sad`, `happy`, …) to widen what they can do with
  the same line;
- after the drill work, as the "real music" check that the change carries over.

## Imitate

`imitate` plays a reference (a kept take, an imported recording of one voice alone, or a section of
one: `params.reference`, `params.section`), then the singer copies it. The take is lined up with
the reference, so the result says what differed: the key, a note that was flat or sharp, a part
that was louder, softer, faster or slower. The three biggest differences are named in words.

- Pick sections of 3–8 s. Longer sections mostly measure memory.
- Repeat the same reference over sessions; similarity going up is the progress measure.
- Add `"along": true` for a first pass (the reference plays again during the turn, so the singer
  sings with it), then drop it.
- Similarity is low when the singer chose a different key on purpose; the key difference is named
  separately and does not count against the notes.

## Contrast

`contrast` sings one note three ways (`params.contrast`): two extremes, then the middle. The card
shows the three side by side with the measure that separates them:

| Pair | Ways | Read on |
|---|---|---|
| `pressed-breathy` | pressed / breathy / balanced | H1–H2 (lower: more pressed) |
| `mouth` | nearly closed / wide / in between | mouth opening (camera) or F1 |
| `dark-bright` | dark / bright / middle | F2 |
| `soft-loud` | soft / loud / medium | level |

A set teaches when the extremes really differ and the middle lands between them. If the digest
shows sets that did not separate, tell the singer to exaggerate the extremes; if the middle keeps
landing on one side, name that side ("your balanced tone sits close to pressed").

## Problems

- `flat-dynamics`: phrases stay at one loudness (read on `phrase` takes only; an imitation should
  follow its reference, which may be flat). Plan `messa-di-voce` (swells), a `contrast` block
  on `soft-loud`, then the same `phrase` with `params.vary` of `soft` and `loud`. Check that
  `dynamic_range_db` rises in the digest's Expression block.
- `late-vibrato`: vibrato missing or setting in late on long phrase notes, where the style wants
  it. Plan `sustain` with an imagery cue about letting the note spin, `messa-di-voce`, then the
  phrase. Vibrato cannot be forced; if it does not come, do not insist, and never coach it for a
  style where vibrato is rare.

## Singing along on the laptop speakers

With the echo canceller on (setting `sing_along`, on by default for the built-in speakers), the
drone and `"along": true` blocks can play on the laptop speakers. A take where the mic still heard
the speakers is marked (`drone_leak`, `echo_leak`) and left out of every result; if many are, ask
the singer to lower the volume or use headphones.
