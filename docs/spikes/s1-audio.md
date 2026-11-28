# Spikes S1 + S4 — laptop audio I/O, latency, speaker leak

Date: 2026-11-28. Code: `spikes/s1-audio`. Status: **partly run**; the parts that need the user
(speakers, tapping, singing) are pending. See `spikes/README.md` for how to run them.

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
