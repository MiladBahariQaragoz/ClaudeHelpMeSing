# Spikes S1 + S4 — laptop audio I/O, latency, speaker leak

Date: 2026-11-28. Code: `spikes/s1-audio`. Status: **mostly done**; one re-record at a corrected mic gain is pending.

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

**Design consequence — input level setup:** the app needs a setup step that measures hiss floor and
loud-singing peaks, sets the PipeWire source volume itself to a fixed value (peaks around −6 dBFS),
stores it in the session log, and never changes it during a session (no automatic gain control).

## Pass conditions (from the plan)

- Duplex for 10 minutes with no dropouts — 20 s passed; 10-minute run pending.
- Click latency measured on speakers; timestamps trustworthy if the acoustic delay is a few ms and
  stable.
- Tap-along difference between speakers and AirPods gives the Bluetooth delay; compare with the
  reported 166 ms.
- Leak: if reference tones reach the mic within ~20 dB of my singing level and are detected as pitch,
  "sing" windows need a silence gap and a voice-activity gate (already the default design).

## Build dependencies discovered

- `clang` (libclang) is required for the native PipeWire backend of `cpal` and for `nokhwa`'s V4L
  bindings. Installing it is a one-time system step: `sudo pacman -S clang`.
