# Spike S2 — live pitch tracking

Date: 2026-11-28. Code: `spikes/s2-pitch` (run with `cargo run --release -- -v` for per-signal detail).

## Question

Is a streaming pitch tracker fast and accurate enough for a live singing display? Pass condition from
the plan: under 25 ms from sound to pitch value, under 10% of one CPU core, correct on synthetic tones
from 70 Hz to 1,100 Hz, including vibrato.

## Method

21 synthetic signals at 48 kHz, fed in 10 ms chunks like an audio callback:
- pure sines (70–1,046 Hz),
- a voice-like tone (harmonics with a formant envelope, 30 dB SNR) at 82–784 Hz,
- the same with the fundamental removed (laptop mics lose low bass),
- a noisy tone (15 dB SNR), vibrato (±50 cents at 5.5 Hz), a two-octave glide,
- silence, fan-like noise (−40 dBFS) and room noise (−45 dBFS) for false voicing.

Metrics: share of voiced frames detected, absolute cents error, gross errors (>50 cents), octave errors,
false voicing, latency (time between the audio a frame describes and when the value is available),
onset time (first correct value after a note starts), CPU share.

## Results (all signals)

| Backend | Voiced | Median error | p90 error | Gross | False voicing | Latency | Onset | CPU |
|---|---|---|---|---|---|---|---|---|
| `pitch-core` Praat-AC | 100% | 0.0 c | 3,972 c | 11.1% | 15.2% | 29 ms | 30 ms | 0.1% |
| `pitch-core` SWIPE' | 99.5% | 6.7 c | 3,046 c | 21.5% | 0% | 95 ms | 100 ms | 11.6% |
| `pitch-core` pYIN | 93.3% | 0.8 c | 6.4 c | 0% | 0% | 177 ms | 370 ms | 13.8% |
| `pitch-detection` McLeod, 2048 window | 100% | 0.7 c | 8.3 c | 0% | 0% | 21 ms | 30 ms | 0.6% |
| `pitch-detection` McLeod, 1024 window | 68.3% | 2.1 c | 7.1 c | 0% | 0% | 11 ms | 20 ms | 0.3% |
| `pitch-detection` YIN, 2048 window | 100% | 0.1 c | 5.8 c | 0.7% | 0% | 21 ms | 40 ms | 0.5% |

Notable per-signal behavior:
- **Praat-AC** is perfect on voice-like tones but fails on low pure sines (70 and 110 Hz wildly wrong)
  and calls fan noise "voiced" 80% of the time. Laptop fans make that a real risk.
- **SWIPE'** and **pYIN** are too slow for a live display (pYIN works in 333 ms batches).
- **McLeod (MPM), 2048 window** has no false voicing, handles missing fundamentals, follows vibrato
  (2.4 c) and glides (0.6 c) best. Its only weakness is a small bias on very low *pure sines*
  (17 c at 70 Hz), which does not occur with real voices.
- **YIN, 2048 window** is the most accurate on steady tones but lags on moving pitch (vibrato 10 c,
  glide 8 c) and had 12% gross errors on the 82 Hz voice.
- McLeod with a 1024 window misses low notes (cannot cover 3 periods below ~140 Hz).

## Decision

- **Live display:** McLeod (MPM) with a 2048-sample window (43 ms) and a 10 ms hop. About 21 ms
  latency, 30 ms to the first correct value, 0.6% CPU. **Pass.**
- **After each take:** pYIN from `pitch-core` for the logged pitch track (more robust, latency
  irrelevant), and later a neural model (`pitch-core-onnx`) when phase 2 needs it.
- `pitch-detection` has had no release since 2022. MPM is small, so `vc-dsp` will carry its own MPM
  implementation behind the `PitchTracker` trait, tested against this spike's signals, rather than
  depend on an unmaintained crate.
- Praat-AC is not used live because of false voicing on fan noise.

## Real-voice follow-up (from S1)

On real recordings through the laptop mic, McLeod agreed with pYIN on 96–100% of frames for sustained
notes and phrases, but only 82% on a siren, because of **octave-up errors when the 2nd harmonic
dominates** (confirmed by a spectrum check; details in `s1-audio.md`). The synthetic signals in this
spike had a strong fundamental, so they missed this case. Decision update: the live tracker is our own
McLeod implementation **plus** an octave-error check and a noise-floor-relative loudness gate, tested
on a new synthetic case with a dominant 2nd harmonic and on local real recordings.
