# Spikes

Throwaway experiments that answer one question each before the real code depends on the answer. Not
part of the main workspace build. Results live in `docs/spikes/`.

| Spike | Folder | Needs you? | Status |
|---|---|---|---|
| S1 audio I/O and latency | `s1-audio` | yes (speakers, tapping) | partly run |
| S2 live pitch tracking | `s2-pitch` | no | done |
| S3 webcam face tracking | `s3-face` | yes (camera, faces) | models verified, camera run pending |
| S4 speaker leak | `s1-audio` (`leak`) | yes (singing) | pending |
| S5 model licenses | — | no | done |

Nothing in these spikes uploads anything. Recordings from `s1-audio sing` are saved under
`~/.local/share/vocal-coach/spike-recordings/` and are never committed. Camera frames are never saved.

## How to run the pending parts (about 10 minutes)

The audio tool uses the native PipeWire backend and always records from the laptop's built-in mic
(never a Bluetooth headset mic). It prints the exact input and output at the start of every test.
`--out <text>` picks the output by name; run `./target/release/s1-audio devices` to see the names.

```bash
cd ~/Github/vocal-coach/spikes/s1-audio
cargo build --release

# Laptop speakers (volume at your normal practice level)
./target/release/s1-audio latency --out Built-in     # 20 clicks; stay quiet
./target/release/s1-audio leak    --out Built-in     # silent during 3 tones, then sing each back
./target/release/s1-audio sing    --out Built-in     # 5 short guided recordings
./target/release/s1-audio analyze ~/.local/share/vocal-coach/spike-recordings/*.wav

# AirPods: tap test only (the difference from the speaker run is the Bluetooth delay)
./target/release/s1-audio tap 16 --out AirPods
```

Camera (sit facing the laptop in normal light):

```bash
cd ~/Github/vocal-coach/spikes/s3-face
./target/release/s3-face guided
```

Paste the outputs back into the chat.
