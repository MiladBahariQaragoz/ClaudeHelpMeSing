# Live pitch tracker (P1-05)

Code: `crates/vc-dsp/src/pitch/`. Evaluation: `cargo run --release -p vc-dsp --example eval_pitch -- <wav files>`.

## Design

- **Live:** our own McLeod pitch method (`Mpm`): NSDF via FFT autocorrelation, 2048-sample window,
  10 ms hop, 60–1,100 Hz, first NSDF peak above 0.9 × the highest, parabolic interpolation.
- **Octave check:** if the NSDF peak near twice the chosen period is higher by more than 0.02, the
  period doubles. This fixes the octave-up errors that appear when the 2nd harmonic is the strongest.
- **Loudness gate:** frames below `gate_dbfs` are unvoiced. The app sets it relative to the noise floor
  measured during setup (`Mpm::set_gate_dbfs`).
- **Logged track:** offline pYIN (`pitch-core`) after each take.

## Evaluation (2026-11-28)

Synthetic suite (27 signals: sines, voice-like tones, missing fundamentals, dominant 2nd harmonics,
noise at 15 dB SNR, vibrato, glide, three noise-only signals), scored against known truth: with the
default settings, 100% voiced recall, 0 gross errors, 0 false voicing, median error 0.0 cents.

Real recordings through the laptop mic (spike S1, 50% gain), scored against offline pYIN:

| Setting | Sustain | Messa di voce | Siren | Song phrase |
|---|---|---|---|---|
| Plain MPM (k = 0.9) | 0% octave | 0% | 2.3% | 0% |
| **NSDF double-period check, margin 0.02 (default)** | **0%** | **0%** | **0%** | **0%** |
| Odd-harmonic spectrum test, −20 dB | 0% | 0% | 0% | 5.9% (false halving) |
| NSDF check with margin 0.0 | 0% | 0% | 2.7% | 3.3%; 28% sub-octave errors on synthetic |

Median difference from pYIN: 2.3–4.3 cents. Agreement within 50 cents: 99.3–100% on all four takes,
above the plan's 95% bar.

Notes:
- Our MPM makes far fewer octave errors than the `pitch-detection` crate used in spike S2 (2.3% vs
  about 17% on the same siren), mainly due to peak picking over the full positive NSDF regions.
- The odd-harmonic test stays in the code but is off by default; it misfires on real phrases.
- The synthetic "dominant 2nd harmonic" signals do not trigger octave errors even in plain MPM, so real
  recordings remain the deciding test. User recordings are never committed; the evaluation example
  reads them from `~/.local/share/vocal-coach/spike-recordings/`.
