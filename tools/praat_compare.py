"""Compare Vocal Coach's voice measures with Praat's on the same WAV files.

Needs `praat-parselmouth` and `numpy` (for example in a virtual environment):

    python -m venv .venv && .venv/bin/pip install praat-parselmouth numpy
    .venv/bin/python tools/praat_compare.py a.wav b.wav
    .venv/bin/python tools/praat_compare.py --voiced takes/*.wav    # each voiced stretch separately

For each file it runs the `voice_report` example (release build) and Praat with matching settings,
then prints both side by side and, over all files, the mean difference and the correlation.
"""

import json
import subprocess
import sys

import numpy as np
import parselmouth
from parselmouth.praat import call


def praat_cpps(snd):
    # Praat defaults: pitch floor 60 Hz, time step 2 ms, maximum frequency 5 kHz, pre-emphasis 50 Hz;
    # CPPS: subtract tilt before smoothing, 20 ms time and 0.5 ms quefrency averaging, peak search
    # 60-330 Hz, parabolic interpolation, straight trend line from 1 ms, robust fit.
    pc = call(snd, "To PowerCepstrogram", 60, 0.002, 5000, 50)
    return call(pc, "Get CPPS", True, 0.02, 0.0005, 60, 330, 0.05, "Parabolic", 0.001, 0, "Straight", "Robust")


def ours(args):
    out = subprocess.run(
        ["cargo", "run", "-q", "--release", "-p", "vc-dsp", "--example", "voice_report", "--", *args],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return [json.loads(line) for line in out.splitlines() if line.strip()]


def main(paths):
    rows = []
    for r in ours(paths):
        snd = parselmouth.Sound(r["file"]).extract_part(r["from"], r["to"])
        p = praat_cpps(snd)
        rows.append((r["file"], r["cpps"], p))
        print(f"{r['file']} {r['from']:.2f}-{r['to']:.2f} s: cpps ours {r['cpps']}  praat {p:.2f}")
    pairs = np.array([(a, b) for _, a, b in rows if a is not None])
    if len(pairs) >= 3:
        d = pairs[:, 0] - pairs[:, 1]
        r = np.corrcoef(pairs[:, 0], pairs[:, 1])[0, 1]
        print(f"\nCPPS over {len(pairs)} files: ours - praat = {d.mean():+.2f} dB (sd {d.std():.2f}), r = {r:.3f}")


if __name__ == "__main__":
    main(sys.argv[1:])
