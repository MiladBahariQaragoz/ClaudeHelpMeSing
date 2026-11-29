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


def praat_f1(snd):
    # Burg formants as Praat's defaults for a male voice: 10 ms step, 5 formants up to 5000 Hz,
    # 25 ms window, pre-emphasis from 50 Hz. Only F1 is compared: Praat keeps very wide
    # (tilt) poles that ours drops, which can shift its F2 and F3 by one.
    f = call(snd, "To Formant (burg)", 0.01, 5, 5000, 0.025, 50)
    return call(f, "Get quantile", 1, 0, 0, "hertz", 0.5)


def summary(name, pairs):
    pairs = np.array(pairs)
    if len(pairs) < 3:
        return
    d = pairs[:, 0] - pairs[:, 1]
    r = np.corrcoef(pairs[:, 0], pairs[:, 1])[0, 1]
    rel = np.median(np.abs(d) / pairs[:, 1]) * 100
    print(f"{name} over {len(pairs)}: ours - praat = {d.mean():+.2f} (sd {d.std():.2f}), "
          f"median |diff| {rel:.1f}%, r = {r:.3f}")


def ours(args):
    out = subprocess.run(
        ["cargo", "run", "-q", "--release", "-p", "vc-dsp", "--example", "voice_report", "--", *args],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return [json.loads(line) for line in out.splitlines() if line.strip()]


def main(paths):
    cpps_pairs, f1_pairs = [], []
    for r in ours(paths):
        snd = parselmouth.Sound(r["file"]).extract_part(r["from"], r["to"])
        p = praat_cpps(snd)
        f1 = praat_f1(snd)
        if r["cpps"] is not None:
            cpps_pairs.append((r["cpps"], p))
        if r["f1"] is not None and f1 == f1:
            f1_pairs.append((r["f1"], f1))
        print(f"{r['file']} {r['from']:.2f}-{r['to']:.2f} s: cpps ours {r['cpps']} praat {p:.2f}  "
              f"F1 ours {r['f1']} praat {f1:.0f}")
    print()
    summary("CPPS (dB)", cpps_pairs)
    summary("F1 (Hz)", f1_pairs)


if __name__ == "__main__":
    main(sys.argv[1:])
