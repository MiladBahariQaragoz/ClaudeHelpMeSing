# Cues

A cue is the one instruction the singer tries during a take. The app logs which cue was in effect
for every take (`cue_in_effect`), and the singer rates how much it helped (`cue_clicked`, 0–10). The
digest groups takes by cue type, so over time you learn the singer's **cue profile**: which kind of
instruction works for them.

## Cue types a plan can use

| `type` | What it is | Example |
|---|---|---|
| `external` | Aim at something outside the body. | "Send the note to the far wall of the room." |
| `imagery` | A picture of the sound. | "Picture the note as a thin golden thread you pull out slowly." |
| `analogy` | One picture that replaces several rules. | "Park the note like a car in a tight spot." |
| `literal` | A body instruction. | "Relax your jaw and neck, and aim slightly lower." |
| `self-model` | Match the singer's own saved good take (`pitch-match` only). | The app plays the model take. |

`result` is the app's own after-take tip. A plan cannot ask for it: leave the cue out instead.

## How to choose and phrase a cue

- **Lead with an indirect cue** (external, imagery or analogy). Focusing on the effect of a movement
  usually beats focusing on the body. In singing studies, distant targets ("a point far away") gave
  the best tone. The size of the effect is personal, which is why it is measured.
- **Then explain it literally**, in one sentence, when you talk to the singer (not in the cue text).
  For example: "aiming at the far wall tends to steady the breath and open the throat".
- **Match the cue to the problem.** Use the digest and take outcomes:
  - Flat → focus `pitch-low` cues.
  - Sharp → `pitch-high`.
  - Scoops (onset below −60 cents) → `onset`.
  - Wobble (high steadiness cents) → `steadiness`.
  - Too quiet or silent takes → `volume`.
  - Lost scale notes → `pattern`.
  - Siren turning back early → `range`.
  - Flips or cut-outs → `breaks`.
- **One cue per block.** Keep it the same for the whole block, so its effect can be measured. Change
  it between sessions if it did not click.
- **Use the cue profile.** Prefer the cue types with higher `cue_clicked` ratings and better hit
  rates. With few ratings (fewer than about 5 per type), alternate types between blocks to learn
  more.
- **Write your own text** when no catalog cue fits. Keep it under 20 words, concrete, and in the
  second person. Name one thing only. Good: "Sing as if the note were already waiting for you at the
  top of the stairs." Avoid jargon such as "support" or "placement" unless you explain it.
- **Characters and natural sounds** (a villain's voice, a yawn-sigh, an owl "hoo") are good imagery
  cues. Use them as `imagery` with your own text.

In a plan, name a catalog cue by `id` (its text is used), or give `type` and `text`:

```json
"cue": {"type": "external", "id": "pitch-external-far-wall"}
"cue": {"type": "imagery", "text": "Let the jaw fall like a yawn as you go up"}
```

A catalog `id` must fit the block's drill and cue type, or `vcoach plan validate` refuses it.

## Cues for ear drills

The catalog has no cues for the ear drills yet: give a block's cue as your own `text`. Good ear
cues send attention to the sound in the head before the voice moves:

- Imagery: "Hear the second note land before you sing it, like a ball you watch drop into a cup."
- External: "Sing the tune back to the speaker, as if answering it."
- Analogy: "Copy the tune like tracing a drawing: the shape first, then the details."

On result cards the app gives its own tips for these drills: how many notes were kept and to play
the tune back in the head (memory), the step that went the wrong way (shape), whether the steps
came out too narrow or too wide ("reach a little further, like stretching for the next stair"),
and against a drone which degree was off and to let it settle "until the two sounds stop beating".
Listening drills (the ear check and the quizzes) take no cue.

## Catalog

The cues built into the app. "Drills" lists where each cue can be used. "Helps with" lists the
problems it is picked for.

### external

| id | Drills | Helps with | Text |
|---|---|---|---|
| `pitch-external-far-wall` | pitch-match, five-note-scale | general, volume | Send the note to the far wall of the room, as if someone there should hear it clearly. |
| `pitch-external-match-speaker` | pitch-match, five-note-scale | general, pitch-low, pitch-high | Picture your voice and the speaker's tone landing on exactly the same spot on the wall. |
| `pitch-external-shelf` | pitch-match, five-note-scale | pitch-low | Aim the note at a spot on the wall just above your eye level. |
| `pitch-external-floor` | pitch-match, five-note-scale | pitch-high | Aim the note at a spot on the floor a few steps in front of you. |
| `pitch-external-candle` | pitch-match, five-note-scale | steadiness | Imagine a candle in front of your mouth: sing so the flame leans but never flickers. |
| `pitch-external-target` | pitch-match, five-note-scale | onset | Land on the target band from the first moment, like a dart hitting the board. |
| `siren-external-arc` | siren | range, general | Trace an arc across the ceiling with your voice, from one corner to the far one and back. |
| `siren-external-hand` | siren | breaks, range | Let one hand rise slowly in front of you as you go up, and follow it with your voice. |
| `siren-external-distance` | siren | breaks, general | Send the sound far away and let it fade into the distance as it climbs. |

### imagery

| id | Drills | Helps with | Text |
|---|---|---|---|
| `pitch-imagery-thread` | pitch-match, five-note-scale | steadiness, general | Picture the note as a thin golden thread you pull out slowly and evenly. |
| `pitch-imagery-balloon` | pitch-match, five-note-scale | pitch-low | Imagine the note floating up like a helium balloon; let it rise to meet the tone. |
| `pitch-imagery-feather` | pitch-match, five-note-scale | pitch-high | Imagine the note settling down like a feather landing on a table. |
| `pitch-imagery-bell` | pitch-match, five-note-scale | onset, general | Start the note like a bell being struck: clean and right on pitch, no slide. |
| `pitch-imagery-friend` | pitch-match, five-note-scale | volume | Sing as if calling a friend's name across a quiet park. |
| `pitch-imagery-stairs` | five-note-scale | pattern, general | See five stairs: step up one at a time, stand on the top one, then walk back down. |
| `siren-imagery-ambulance` | siren | general, range | Be an ambulance siren a few streets away: smooth, effortless, never stopping. |
| `siren-imagery-slide` | siren | breaks | Imagine sliding up and down a smooth playground slide with no bumps. |
| `siren-imagery-owl` | siren | range, breaks | Near the top, let it turn into a soft owl "hoo", light and high. |

### analogy

| id | Drills | Helps with | Text |
|---|---|---|---|
| `pitch-analogy-parking` | pitch-match, five-note-scale | onset, general | Park the note like a car in a tight spot: slow down early and stop exactly in the space. |
| `pitch-analogy-tuning` | pitch-match, five-note-scale | pitch-low, pitch-high, general | Tune in like turning a radio dial until the static disappears and the station is clear. |
| `pitch-analogy-glass` | pitch-match, five-note-scale | steadiness | Hold the note like carrying a full glass of water: smooth, level, nothing spilled. |
| `pitch-analogy-piano` | five-note-scale | pattern | Play the notes like pressing five piano keys in a row: one finger, one key, no gaps. |
| `siren-analogy-dimmer` | siren | breaks, general | Turn the pitch like a dimmer switch, not a light switch: no clicks, only a smooth change. |
| `siren-analogy-ball` | siren | range | Toss the top note like throwing a ball over a fence: the arc carries it, no shove needed. |

### literal

| id | Drills | Helps with | Text |
|---|---|---|---|
| `pitch-literal-hear-first` | pitch-match, five-note-scale | general, onset | Before you sing, hum the note silently in your head, then start right on it. |
| `pitch-literal-breath` | pitch-match, five-note-scale | steadiness, volume | Take a calm breath low into your belly, then let the air out evenly while you sing. |
| `pitch-literal-lift` | pitch-match, five-note-scale | pitch-low | Raise your eyebrows a little inside, as if surprised, and aim slightly higher than you think. |
| `pitch-literal-relax-down` | pitch-match, five-note-scale | pitch-high | Relax your jaw and neck, and aim slightly lower than you think. |
| `pitch-literal-steps` | five-note-scale | pattern, general | Count the notes on your fingers as you sing: one, two, three, four, five, and back. |
| `siren-literal-light` | siren | breaks, general | Sing it on a light "oo", quieter than you think, especially near the top. |
| `siren-literal-lip-trill` | siren | breaks, range | Do it as a lip trill ("brrr"), with lips loose and air steady all the way. |
| `siren-literal-jaw` | siren | range | Keep your jaw loose and your chin level as you go up; don't reach with your head. |
| `siren-literal-breath` | siren | volume, general | Take a full, calm breath first, so you have air left for the way back down. |

### probe (literal cues for the helped arm of a probe block; never picked by the app)

| id | Drills | Probe | Text |
|---|---|---|---|
| `probe-relaxed-face` | siren, five-note-scale, pitch-match, sustain | relaxed-face | Keep your face as soft as in your neutral photo: brows down, forehead smooth, chin level. Only the voice moves. |
| `probe-straw` | siren, messa-di-voce, sustain, pitch-match | straw-siren | Sing it through a drinking straw (or a soft, nearly closed "oo"), with the air flowing steadily the whole way. |
| `probe-fresh-breath` | sustain, max-sustain, five-note-scale, messa-di-voce | split-phrase | Take an easy, low breath just before you start, and sing only as long as it feels easy: stop before you run low. |
