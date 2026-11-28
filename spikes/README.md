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

## How to run the pending parts (about 15 minutes)

Build once:

```bash
cd spikes/s1-audio && cargo build --release
cd ../s3-face && ./fetch-models.sh && cargo build --release
```

**Laptop speakers as output** (switch from the AirPods in the sound settings first):

```bash
cd spikes/s1-audio
./target/release/s1-audio duplex 600     # 10 min dropout test; you can do other things meanwhile
./target/release/s1-audio latency        # 20 clicks; stay quiet
./target/release/s1-audio tap 16         # press Enter on each click
./target/release/s1-audio leak           # silent while tones play, then sing three notes back
./target/release/s1-audio sing           # five short guided recordings
./target/release/s1-audio analyze ~/.local/share/vocal-coach/spike-recordings/*.wav
```

**AirPods as output** (switch back):

```bash
./target/release/s1-audio tap 16         # the difference from the speaker run is the Bluetooth delay
```

**Camera** (sit in normal light, face the laptop):

```bash
cd spikes/s3-face
./target/release/s3-face guided          # 7 faces, 4 s each: closed, small/medium/wide "ah", brows up, squint, relaxed
./target/release/s3-face live 20         # optional: watch the numbers move
```

Paste the outputs back into the chat.
