# Vocal Coach — Phase 2 Plan (diagnosis)

Status: started 2026-11-29, after phase 1 passed its end-to-end check (P1-29). Based on
`docs/research.md` sections 2, 3, 7, 14 and 15, and on what phase 1 showed with real sessions. The
outline is in `docs/plan.md` section 9; this file replaces it for phase 2.

## 1. Definition of success for phase 2

At the end of phase 2 I can run a diagnostic battery of about 10 minutes, and then:

1. Every take carries voice measures computed from its audio: tone (CPPS, singing power ratio,
   H1–H2), formants (F1–F3) and apparent vocal tract length, vibrato, loudness shape and onset.
2. The battery measures breath (longest sustain, s/z ratio, loudness decay), mouth opening from
   sound (F1 on open vowels, vowel space) next to the camera, dynamics control (messa di voce) and
   range with register breaks.
3. `vcoach digest` shows a range and passaggio map, a voice type estimate with its evidence and
   confidence, and my personal noise bands, and says when a change is outside them.
4. `vcoach problems` ranks named problems (from the research catalog) with confidence and evidence,
   and names the probe that would confirm each one.
5. A coaching agent using only the skill (v1) reads the problems, plans a probe or a fix, and the app
   runs it as Today's plan.

Not in phase 2: speaking modules, speech recognition, hand and shoulder tracking, mirror mode, sing
along on speakers, n-of-1 experiments, ear training beyond the pitch discrimination check, neural
pitch models (see section 5).

## 2. Principles carried over

- Analysis crates stay free of audio, camera and GUI dependencies, and are tested with synthetic
  signals whose answers are known.
- Quality measures are validated against Praat (`praat-parselmouth`) on the same files; the
  tolerance is written next to each measure. Personal trends matter more than clinical cut-offs
  (research section 7).
- Schema v1 grows only by adding keys; older sessions stay readable, and old takes can be analyzed
  later from their FLAC files.
- No sound is played while testing. Real-voice checks use the takes already recorded.
- Every measure the coach sees is documented in `skill/vocal-coach/references/metrics.md`, with the
  caveats that apply to it.

## 3. Phase 2 tasks

Tasks are ordered; each is one branch and one PR. "Done when" is the acceptance check.

### Milestone M7 — hear the voice, not only the pitch

| Task | Work | Done when |
|---|---|---|
| P2-01 | `vc-dsp::voice` basics: windowed power spectrum (`realfft`), LPC (autocorrelation + Levinson–Durbin), harmonic amplitude lookup near k·F0; a Praat comparison harness (`tools/praat_compare.py` + `examples/voice_report`) that prints our measures and Praat's side by side for any WAV | Unit tests on synthetic signals; the harness runs on the recorded takes |  *Done:* `vc_dsp::voice` with `SpectrumAnalyzer` (Hann or Praat's Gaussian window, peak and harmonic lookup with parabolic refinement), `burg` (Burg's method, as Praat's formant analysis), `polynomial_roots` (Aberth–Ehrlich), `formants_from_lpc`, and a windowed-sinc `resample`; `examples/voice_report` (`--voiced` reports each voiced stretch) and `tools/praat_compare.py` |
| P2-02 | Tone measures per voiced stretch: **CPPS** (Hillenbrand-style smoothed cepstral peak prominence, as in Praat's PowerCepstrogram), **singing power ratio** (strongest peak 2–4 kHz vs. 0–2 kHz, dB), **H1–H2** (dB) | CPPS falls monotonically as noise is added to a harmonic tone; on real takes CPPS tracks Praat with a stated offset and correlation ≥ 0.9; SPR and H1–H2 exact on synthetic spectra |  *Done:* `voice::tone` (`Cepstrogram`, `cpps`, `tone_track`) follows Praat's PowerCepstrogram (read from its source): 10 kHz, pre-emphasis from 50 Hz, Gaussian window 100 ms physical, 2 ms step, squared cepstrum flattened against its dB trend line, smoothed as linear power (±10 ms, 5 bins), then dB; robust Theil–Sen trend from 1 ms; peak 60–330 Hz (in takes up to 1.3 × the highest pitch sung). Against Praat 6.1 on 82 voiced stretches of the user's takes: ours − Praat = −0.09 dB (sd 0.67), r = 0.961; on synthetic tones with noise r = 0.999. A first version that smoothed dB values reached only r = 0.66. SPR = strongest peak 0–2 kHz minus 2–4 kHz (smaller = more ring); H1–H2 needs F0 ≥ 80 Hz |
| P2-03 | **Formants** F1–F3 per frame by LPC root solving on voiced frames (pre-emphasis, 10 kHz resample, order 10), and **apparent vocal tract length** from formant spacing (ΔF = c / 2L, averaged over F1–F3) | Synthetic vowels (source–filter with known formants) within 5%; real takes within 10% of Praat Burg on steady vowels |  *Done:* `voice::formants` (`FormantAnalyzer`, `formant_track`, `vocal_tract_length_cm`) set up as Praat's "To Formant (burg)" for a male voice (10 kHz, order 10, Gaussian 50 ms, pre-emphasis from 50 Hz), plus one change: roots wider than 600 Hz are dropped, because they model spectral tilt and Praat then reports them as F2 (it gave 881 Hz for a synthetic /a/ with F2 at 1220 Hz). Synthetic /a/ within 5%; low F1 of /i/ and /u/ within 8% and vowels on G3 within 10%, because LPC pulls a formant toward the nearest harmonic (Praat gives the same F1 there). Frames above 350 Hz pitch are skipped. On the 82 voiced stretches of the user's takes, F1 differs from Praat's by a median of 1.8% (r = 0.89). `testsignals::vowel` makes source–filter vowels |
| P2-04 | **Vibrato** from the pitch track (rate Hz, extent cents, regularity) and **loudness shape**: onset rise time and onset type (hard / balanced / breathy), loudness steadiness, decay slope (dB/s) over a sustain | Synthetic vibrato and envelopes recovered within 5%; a straight tone reports no vibrato |  *Done:* `voice::vibrato` (quadratic trend taken out, rate from the autocorrelation peak at 3–9 Hz, extent = √2 × RMS of the swing, regularity = the peak's height; under 12 cents or regularity 0.4 reads as straight; notes ≥ 0.6 s) and `voice::loudness` (5 ms RMS envelope; onset rise 10→90% with hard < 25 ms, breathy > 120 ms or ≥ 60 ms of sound before the pitch; median level, wobble around the trend, slope in dB/s). Rate and extent within 5% at 4.5–6.8 Hz and 30–80 cents on a drifting note; rise times within 12 ms; slope within 0.1 dB/s. The onset thresholds are first guesses to check against real takes |
| P2-05 | Per-take `voice` block (schema v1, additive): the log thread analyzes the take audio it already keeps (even when audio is not saved), median and spread of each measure over the scored window, per-note values for scales; `coach.db` gets the take values; `vcoach analyze [session…]` fills the block for older takes from their FLAC | Golden test of a synthetic take with a `voice` block; the user's existing sessions backfilled; digest shows tone per drill |  *Done:* `vc-log::voice` (`analyze`, `fill_summary`, `analyze_session`, frame CSV and FLAC readers); `vc-log` now depends on `vc-dsp`. The log thread always keeps the last minute of audio and analyzes every take; FLAC is still written only with `record_audio`. Ten headline values in the take summary and `take_metrics`; the digest prints a `voice:` part per drill. `vcoach analyze [session…] [--force]`. The resampler became polyphase (20× faster): a take now takes about 0.2 s. Tried on a copy of the user's four sessions (82 takes, 17 s): pitch matching CPPS 15.3 dB, SPR 30 dB, H1–H2 +4.6 dB, F1 522 Hz; sirens CPPS 14.7 dB. Median onset rise was about 100 ms, so many onsets read as balanced to breathy: the thresholds need a look once battery takes exist. The user's own files are left for the user to backfill (`vcoach analyze`) |

### Milestone M8 — the battery

| Task | Work | Done when |
|---|---|---|
| P2-06 | **Sustain** drill kind: hear a note, then hold it on a vowel. `sustain` (3 s, low/middle/high from the range: steadiness, tone, mouth vs. pitch) and `max-sustain` ("as long as is comfortable", up to 40 s, ends after 1.5 s of silence: max phonation time, decay slope) | Synthetic sustains scored; the app shows a running hold timer; logged per take | *Done:* drill kinds `sustain` and `max-sustain` (`vc_drills::hold`): the turn ends after a set silence, the longest voiced stretch (gaps under 0.15 s bridged) is the held time; a sustain hits at 3 s within tolerance. The app shows a large live hold timer; the take file gets a `sustain` block and `held_s`; the digest reports the longest note |
| P2-07 | **Hiss** drill kind for /s/ and /z/: no reference tone, a countdown, then "as long as is comfortable". Voiceless sound is detected from loudness over the noise floor and spectral flatness, so /s/ counts even though it has no pitch; `s-z` drill alternates the two | Synthetic noise bursts timed within 0.1 s; s/z ratio in the digest | *Done:* drill kind `hiss` (`s-z` drill, alternating /s/ and /z/): timed from the 5 ms loudness more than 10 dB above the room level measured in the gap before the turn, so it needs no pitch (spectral flatness is not used yet; it may be needed in a noisy room). Synthetic bursts timed within 0.1 s; the digest prints the longest /s/, /z/ and the s/z ratio |
| P2-08 | **Vowel ladder**: one note, five vowels in a row (/i e a o u/), a prompt per vowel; formants per vowel stretch, vowel space area (F1×F2 polygon), F1 of /a/ next to the camera's mouth opening | Synthetic five-vowel take gives five vowels in order with their formants; per-vowel results logged | *Done:* drill kind `vowel-ladder`: the vowel windows start at the first sound of the turn (1.5 s each); the voice analysis gives formants per vowel and the vowel space (shoelace area of the F1–F2 polygon); the app logs the mouth opening per vowel from the face rows. A synthetic five-vowel take on C3 gives the five vowels in order, F2 within 10% and the vowel space within range of the true 4.0e5 Hz² |
| P2-09 | **Messa di voce**: one note, soft → loud → soft over about 8 s; dynamic range (dB), smoothness of the swell, pitch drift against loudness (cents per 10 dB) | Synthetic swells scored; a pitch that sags with loudness is reported | *Done:* drill kind `messa`: rise and fall of the smoothed level (a hit needs 6 dB each way, the peak in the middle 60% and the pitch in tune), unevenness against a smooth arch, and cents per 10 dB from a regression of pitch on level. A synthetic swell whose pitch sags 30 cents per 10 dB is reported as such |
| P2-10 | **Battery**: `vcoach battery` installs a fixed plan (`battery-YYYY-MM-DD`) of all battery drills in a fixed order with the same notes every time (from the measured range, else defaults); the app marks battery sessions; plans and the schema accept the new drills | A battery plan validates and runs end to end with a synthetic singer; digest lists battery results side by side | *Done:* `vcoach battery [--print]` (`vc_drills::battery`): nine blocks (siren ×3, longest note ×2, s-z ×4, low/middle/high sustains, vowel ladder ×2, swell ×2, five-note scale ×4), about 8 minutes, on notes from the medians of the last six sirens (A2–A3 before any). Battery sessions are marked by their `battery-` plan id. Plan length estimates count battery turns at 15 s, since they end when the sound stops. On a copy of the user's data the range came out as G#2–F#3, comfortable note B2 |

### Milestone M9 — maps and profiles

| Task | Work | Done when |
|---|---|---|
| P2-11 | **Range and passaggio map**: across sessions, siren ranges (lowest/highest reached), break notes clustered (±1 semitone, seen in ≥2 sirens), and the comfortable band (tessitura: notes with the best steadiness and CPPS); `digest` section and `--json` | Fixture week gives the expected range, one break cluster and a tessitura band | *Done:* `vc-log::map` reads the take files of the period or the last 30 days, whichever is longer: usual range (medians of the sirens' lowest and highest notes) plus the extremes, register jumps clustered within ±1 semitone and kept when seen in two sirens (with how many went up or down), and the comfortable band: the longest run of notes held close to the singer's best (steadiness within 1.5× the steadiest plus 2 cents, CPPS within 2 dB of the clearest). `vcoach digest` prints one line; `--json` has `voice_map` with every note. On a copy of the user's data: usual range G2–G3, no break seen twice, comfortable G#2–A3, which is every note drilled so far (the band can only cover notes that were practised) |
| P2-12 | **Personal noise bands**: per measure and drill, a baseline (median and typical session-to-session spread, from ≥5 sessions) and a flag when the latest session falls outside it; the digest says "within normal variation" otherwise | Fixture with one real jump flags it and leaves ordinary wobble alone | *Done:* `vc-log::bands`: for each measure of each drill in the latest session, the median of up to 20 earlier sessions and a band of ±2.5 robust spreads (MAD × 1.4826), never narrower than a per-measure floor (e.g. 4 cents, 0.6 dB CPPS) nor, for hit rates, the binomial sampling error of the latest takes (six scale takes cannot tell 67% from 100%). Needs five earlier sessions. The digest prints one line, "within normal variation" or what is outside it, better or worse; `--json` has `bands[]`. The user has four sessions so far, so no baseline yet |
| P2-13 | **Style profiles**: `data/styles.toml` (classical, musical theatre / belt, pop, rock, R&B / soul) with resonance target (F1 near F0 or 2·F0), vibrato expectation, glide and breathiness tolerance; `style` in settings and per session (default pop); the coach reads it | Styles parse and are logged; problems use the style's tolerances | *Done:* `data/styles.toml` (classical, musical-theatre, pop, rock, rnb) read by `vc-log::styles`: resonance on high notes (f0, 2f0 or speech), vibrato (expected, optional, rare) and its usual extent, pitch and scoop tolerances, the H1–H2 above which a tone counts as breathy, and whether high notes are usually loud. The app's `style` setting (default pop) is logged as the session's `style`; the digest shows it; `vcoach styles` lists them. The problem rules (P2-15) take their tolerances from it |
| P2-14 | **Voice type estimate**: probability spread over bass, baritone, tenor, alto, mezzo, soprano from range, tessitura, passaggio notes and timbre (singer's formant band, vocal tract length), with a confidence that grows with sessions and is capped while evidence is thin; never shown as a verdict; drill defaults stay with the measured range | Synthetic profiles of a low and a high voice land on the right side; one session gives low confidence | *Done:* `vc-log::voicetype`: Gaussian likelihoods against broad textbook values per type for the start and top of the usual range, the middle of the comfortable band (only when the practised notes span an octave), the register flip going up (men near their upper passaggio; women's chest-to-head flip near E4–F4 for every type) and the apparent tract length; tempered by sessions (full weight at 10) and kinds of evidence, and capped at 50% per type under five sessions. The digest prints the top three with the evidence and says drills follow the measured range. The singer's-formant band was left out: SPR does not separate types. On a copy of the user's data: bass 47%, baritone 41%, tenor 12%, low confidence. The tract length read 15.4 cm on sung "ah" (short for a low male voice), so it only nudges (spread 1.5 cm) |

### Milestone M10 — hunt problems

| Task | Work | Done when |
|---|---|---|
| P2-15 | **Problem rules** (`vc-log::problems`): each catalog problem from research 2.2 that phase 2 can measure (inaccurate pitch, scooping onsets, flat or sharp endings, weak breath control, mouth not opening enough, facial tension on high notes, pressed or breathy tone, register break, little ring, vibrato issues) has a rule over the digest data with thresholds, confidence (how much evidence, how far past the threshold, noise band), the evidence in words, and its probe; `vcoach problems [--json]` | Fixture sessions produce the expected problems in the expected order; each states its evidence | *Done:* `vc-log::problems` with twelve rules: inaccurate pitch (pitch-match error past the style's tolerance, or under 70% of scale notes), scooping (onsets below the style's scoop limit in 30% of takes), flat or sharp endings (drift of held notes ≥ 1 s past 12 cents), weak breath (longest note under 10 s, s/z over 1.4, sustains fading over 2 dB/s, swells under 6 dB), mouth not opening (camera mouth vs. pitch r under 0.1, vowel space under 0.25 kHz², /a/ F1 under 600 Hz), facial tension (brow or chin vs. pitch r over 0.35), breathy tone (H1–H2 past the style's limit or CPPS under 11 dB), pressed tone (hard onsets with a weak first harmonic), register break (from the voice map), little ring (SPR past 28 or 34 dB by style), vibrato (missing where the style expects it, too wide, or outside 4.5–7 Hz). Confidence from takes, sessions and margin, raised when the noise bands say the latest session is worse; `vcoach problems [--since 14d] [--json]`. On a copy of the user's data (30 days): inaccurate pitch, high (27% of scale notes in tolerance; pitch matching itself is fine), and mouth not opening, medium (camera r = 0.08) |
| P2-16 | **Probes**: plan blocks may carry `probe` (a problem id), logged on each take; a probe drill set (same note with and without the live line, the same phrase split in two, "relaxed face" high note, straw/lip-trill siren) in the drills and cues data; `vcoach problems` reads probe results back and raises or lowers confidence | A probe block validates, runs, logs its problem id, and changes that problem's confidence in a fixture | *Done:* plan blocks take `probe: {problem, arm}` (`plain` or `helped`; problem ids synced with `vcoach problems` by a test); takes log it as `probe`. Four probes: `live-line` (feedback none vs. live), `relaxed-face`, `straw-siren` and `split-phrase` (catalog cues `probe-relaxed-face`, `probe-straw`, `probe-fresh-breath`, focus `probe` so the app never picks them itself). `vcoach problems` compares the arms' medians on each problem's measure (at least two takes each): clearly better with the help raises the confidence a level, no difference or worse lowers it, with the numbers in the evidence. The comparison ignores order effects; the skill says to repeat a probe before acting on it |
| P2-17 | **Pitch discrimination check** (research 14.1): two tones, "was the second higher or lower?", a 2-down/1-up staircase from 100 cents down to the threshold; keys and buttons, logged as a take | Simulated listener with a known threshold is recovered within a factor of 1.5 | *Done:* `vc_drills::discrimination::Staircase` (2-down/1-up from 100 cents, ×2 then ×√2 steps, 1–200 cents, eight reversals or 60 trials, threshold = geometric mean of the last six reversals). A simulated Weibull listener at 8, 25 and 60 cents is recovered within ×1.5 (median of 41 runs). The app's "Ear check" button opens a card: two 0.6 s tones per pair on notes from the pitch-matching range, answers by arrow keys (or H/L) or buttons, accepted only once the pair has played; logged as a `pitch-discrimination` take; the digest says "hears differences of N cents" and the noise bands track it. Not tried with sound (no sound during the autonomous run) |
| P2-18 | **Mic auto-gain check**: warn when the input is an echo-cancel or auto-gain node (PipeWire node properties), and flag when the noise floor between takes drifts with the singer's loudness (gain moving on its own); logged in `setup` | Node names with echo-cancel are flagged; a synthetic gain drift is detected | *Done:* `vc_audio::processing` finds echo cancelling, noise suppression and auto gain from the node name, description and `pactl list sources` properties (`aec.*`, `webrtc.gain_control`, …); the app logs `setup.input_processing` and shows a warning; the digest adds a note. `vc-log::gain` takes each take's room level (10th percentile of the frames without pitch; the gap alone was not usable, since on the user's pitch-match takes it held the voice) and flags the gain as moving when it spreads 6 dB or more and falls after louder takes (r ≤ −0.5); the digest reports `gain_drift`. The user's built-in mic has no processing; on their latest session the room level spread 2.2 dB (not flagged) |
| P2-19 | **Skill v1**: `references/problems.md` (catalog, evidence, probes, drills, how sure to be), metrics for every new measure with caveats, battery and probe blocks in `drills.md`, voice type and style guidance in `SKILL.md`; sync tests keep it matched with the code | Sync tests pass; an agent using only the skill turns fixture problems into a valid probe plan | *Done:* `references/problems.md` (the catalog with each rule's evidence, probe and drills; how sure to be per confidence level; reading probe results; an example probe plan), `metrics.md` gains the phase 2 voice and battery measures, the voice map, noise bands, voice type and input checks with their caveats, `drills.md` has the battery and probes, and `SKILL.md` adds problem hunting, probes, the battery, style and voice type guidance. Sync tests (vc-cli): the catalog ids match `vcoach problems`, the probes named have recipes, the example probe plan validates, the default style matches. The fresh-agent check (an agent using only the skill writes a probe plan from fixture problems) is left for P2-20 with the user |
| P2-20 | **End-to-end check**: I run the battery; `vcoach problems` and the digest make sense to me; a fresh agent with the skill plans a probe and a fix; the app runs it | All five success steps (section 1) pass on my laptop |

## 4. Design notes

### 4.1 Where analysis runs

The log thread already keeps the last minute of raw mic audio to cut out each take. It now keeps it
whether or not audio is saved, and runs the voice analysis on the take's scored window before
writing it. `vc-log` stays free of DSP code: the app hands the writer an analyzer function built on
`vc-dsp`, and `vcoach analyze` uses the same function on saved FLAC files. A 10 s take analyzes in
well under a second in release builds, so the log thread keeps up.

### 4.2 Measures and their windows

| Measure | Frames | Window, hop | Notes |
|---|---|---|---|
| CPPS | voiced | Gaussian 100 ms (effective 50 ms), 2 ms step at 10 kHz; smoothed 20 ms × 0.5 ms as linear power | Peak 60–330 Hz (in takes up to 1.3 × the highest pitch); robust trend line from 1 ms, as in Praat |
| SPR, H1–H2 | voiced, stable note parts | 40 ms, 10 ms | H1–H2 needs F0 ≥ 80 Hz to separate the harmonics; compare within the same note and vowel only |
| Formants | voiced | 25 ms, 10 ms at 10 kHz, LPC order 10 | Unreliable when F0 is above about 350 Hz (harmonics too sparse); marked as such |
| Vocal tract length | steady vowels | per vowel stretch | Relative measure (larynx height trend), never a real length |
| Vibrato | stable note parts ≥ 0.6 s | pitch track | Rate 3–9 Hz searched; extent = peak-to-peak / 2 |
| Onset | first 300 ms of each note | loudness at 5 ms | Rise time 10–90%; noise before voicing = breathy |

### 4.3 Problem confidence

Confidence is `low`, `medium` or `high`, never a percentage. It rises with the number of sessions
and takes behind a finding, the margin past the threshold, agreement between two signals (audio and
camera, or two drills), and a probe that confirms it; it falls when the latest values are inside
the noise band or a probe did not reproduce it. The output always lists the evidence, so the coach
can say why.

## 5. Left out of phase 2, on purpose

- **Neural pitch re-analysis** (CREPE and similar): after the octave fixes in phase 1, octave errors
  are 0.2% of frames against pYIN, so a neural model adds weight without a clear gain. Revisit if
  the low-note problem (plan section 12) needs it.
- **Register classifier**: phase 2 maps breaks from sirens; a personal classifier needs my own
  labeled takes first (research 14.5).
- **Phonetogram** (loudness at every pitch): the uncalibrated mic makes it relative only; messa di
  voce and sustains cover the useful part.
- **HNR, jitter, shimmer**: unreliable in a normal room (research section 7); CPPS covers voice
  quality.
