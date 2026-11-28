# Spikes S1 + S4 — laptop audio I/O, latency, speaker leak

Date: 2026-11-28. Code: `spikes/s1-audio`. Status: **done.**

## Questions

- S1: Can `cpal` capture and play through PipeWire at 48 kHz with small buffers and no dropouts? What
  is the real latency, and can the backend's timestamps be trusted?
- S4: How loud is the reference tone in the laptop mic compared with my singing?

## Environment

Arch Linux, PipeWire 1.6.10 (PulseAudio compatibility), Intel HDA (ALC257) laptop mic and speakers,
AirPods connected as the default output at the time of testing. `cpal` 0.18.2 with the ALSA host; the
ALSA "default" device is routed to PipeWire and follows the system default source/sink.

## Results so far

| Check | Result |
|---|---|
| Device listing | ALSA exposes many plugin devices (rate converters, Speex, OSS, JACK…). The app must show only the default device plus real hardware/PipeWire nodes. |
| Duplex, 20 s (input laptop mic, output AirPods) | 0 errors, 0 ring-buffer drops, 512 frames per callback (10.7 ms), max callback gap 11 ms |
| Reported latency | Input 22 ms; output **166 ms on AirPods** (Bluetooth). The backend reports the Bluetooth delay, so the app can read it rather than only calibrate it. |
| Native PipeWire host in `cpal` | Not tested: the `pipewire` feature needs `clang` (bindgen), which is not installed. |
| Real-voice pitch, AGC check, leak, click and tap latency | Pending (needs the user) |

`analyze` was checked on synthetic WAVs. It works, and it surfaced one real issue:

- **Soft singing gets dropped by a fixed loudness gate.** McLeod with an absolute power threshold
  missed 96 of 369 voiced frames in the quiet ends of a synthetic soft-loud-soft swell (around −45 to
  −50 dBFS). The live tracker needs a gate **relative to the measured noise floor** (for example
  floor + 10 dB), not a fixed value.

## Results with the user (2026-11-28)

**First attempt was invalid.** When the AirPods connected, PipeWire also switched the default *input*
to the AirPods' headset mic. The ALSA path only showed "Default Audio Device", so nobody noticed. The
recordings had a hard 12 kHz cutoff (Bluetooth codec), the mic gated silence to exact zeros, and the
pitch trackers failed. **Fix:** the tool now uses `cpal`'s native PipeWire host, picks the built-in mic
by node name, prints the exact devices and warns on Bluetooth input. The app must do the same and must
never follow a default that silently changes to a headset mic.

Second attempt, laptop mic + laptop speakers, native PipeWire host:

| Check | Result |
|---|---|
| Click latency (speakers → mic) | **4.4 ms**, stable (min 4.3 ms); one false detection. Backend timestamps are trustworthy; no manual calibration needed on speakers. **Pass.** |
| Tap-along | Speakers −32 ms (normal human anticipation); AirPods −65 / −115 ms with reported output latency 166 ms one day and 235 ms another. The reported Bluetooth delay is roughly right but changes per connection: read it every session, offer tap calibration for timing-critical drills. |
| Buffers | Native PipeWire default 1024 frames (21 ms) per callback; 0 errors, 0 drops. The app should request smaller buffers for the live display. |
| Leak (S4) | Reference tones reach the mic at −32 to −19 dBFS, about as loud as the voice, and are tracked perfectly as pitch. **Speakers and singing must never overlap**: call-and-response by default; sing-along only with headphones or an echo canceller. |
| Mic gain 27% (system default) | Voice −28 to −21 dBFS over a −45 dBFS floor: only ~17–20 dB of headroom. |
| Mic gain 100% | Heavy clipping (40–60% of samples in sung takes) and a −17 dBFS hiss floor. Pitch still tracked (McLeod vs pYIN: 100% sustain, 98.6% messa, 95.1% phrase, 88.1% siren within 50 cents; median 3–5 cents), but tone and loudness measures are unusable. |

| Mic gain 50% | Hiss floor about −35 dBFS, voice peaks around −3 to −6 dBFS (~30 dB of headroom), still 0.6–6.7% clipped samples on the loudest moments. Messa di voce spans 16.7 dB: **no sign of automatic gain control** on this mic path. |

Real-voice pitch at 50% gain (agreement with offline pYIN within 50 cents; median difference):

| Take | McLeod (live) | YIN |
|---|---|---|
| sustain | 97.7%, 2.8 c | 94.3%, 2.7 c |
| messa di voce | 99.7%, 3.0 c | 98.3%, 2.8 c |
| siren | **82.3%**, 7.8 c — 92 octave errors | 77.5%, 7.4 c — 114 octave errors |
| song phrase | 95.7%, 4.3 c — 18 octave errors | 90.8%, 4.1 c |

**Octave errors are real and belong to McLeod, not pYIN.** A spectrum check at the disputed moments
shows clear energy at the odd harmonics (1×, 3×, 5×) of pYIN's lower pitch (−8 to −16 dB for the
fundamental), which cannot exist if McLeod's octave-up value were right. McLeod (and YIN) jump an octave
up when the 2nd harmonic is the strongest, which is common on "oo" and through a laptop mic. **The live
tracker needs an octave-error check** (compare the normalized autocorrelation at twice the lag, test for
odd-harmonic energy, and keep continuity with the previous frames) before phase 1 ships. pYIN stays the
reference for logged pitch after each take.

**Design consequence — input level setup:** the app needs a setup step that measures hiss floor and
loud-singing peaks, sets the PipeWire source volume itself to a fixed value (peaks around −6 dBFS),
stores it in the session log, and never changes it during a session (no automatic gain control).

## Pass conditions (from the plan)

- Duplex with no dropouts — 120 s (ALSA path) and 10 s (PipeWire host) clean; every later test also had 0 errors and 0 drops. Pass.
- Click latency measured on speakers; timestamps trustworthy if the acoustic delay is a few ms and
  stable.
- Tap-along difference between speakers and AirPods gives the Bluetooth delay; compare with the
  reported 166 ms.
- Leak: if reference tones reach the mic within ~20 dB of my singing level and are detected as pitch,
  "sing" windows need a silence gap and a voice-activity gate (already the default design).

## Build dependencies discovered

- `clang` (libclang) is required for the native PipeWire backend of `cpal` and for `nokhwa`'s V4L
  bindings. Installing it is a one-time system step: `sudo pacman -S clang`.
