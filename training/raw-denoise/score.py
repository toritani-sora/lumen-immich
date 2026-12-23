"""How close Lumen comes to the clean photo: python score.py ROOT PAIRS [--url http://127.0.0.1:47700]

ROOT is the LUMEN_ROOT of a Lumen started with --server (static, native, models). Copies
the DNGs that pairs.py made into ROOT/samples, so start Lumen after the first run and
run this again. Prints the PSNR and how well the fine detail matches (1 is perfect), for
no noise reduction, Lumen's own method and the AI.
"""
import argparse, io, json, shutil, urllib.request
from pathlib import Path

import numpy as np
from PIL import Image

EDITS = {"none": {}, "lumen": {"denoise": 100}, "ai": {"ai": 100}}


def develop(url, photo, edits):
    body = json.dumps({"edits": edits, "edge": 0}).encode()
    q = urllib.request.Request(f"{url}/api/render/{photo}", body, {"X-Lumen": "1", "Content-Type": "application/json"})
    with urllib.request.urlopen(q, timeout=3600) as r:
        return np.asarray(Image.open(io.BytesIO(r.read())).convert("RGB"), np.float32) / 255


def fine(rgb):
    y = rgb @ np.array([0.299, 0.587, 0.114], np.float32)
    total = np.pad(y, ((3, 2), (3, 2)), "reflect").cumsum(0).cumsum(1)
    return y - (total[5:, 5:] - total[:-5, 5:] - total[5:, :-5] + total[:-5, :-5]) / 25


def main():
    p = argparse.ArgumentParser()
    p.add_argument("root", type=Path)
    p.add_argument("pairs", type=Path)
    p.add_argument("--url", default="http://127.0.0.1:47700")
    a = p.parse_args()
    files = sorted(a.pairs.glob("*.dng"))
    samples = a.root / "samples"
    samples.mkdir(exist_ok=True)
    names = [samples / f"{i:02d}_{f.name}" for i, f in enumerate(files)]
    if not all(n.exists() for n in names):
        for f, n in zip(files, names):
            shutil.copy(f, n)
        return print("copied, now start Lumen")
    for i, clean in enumerate(files):
        if not clean.stem.endswith("_clean"):
            continue
        name = clean.stem.removesuffix("_clean")
        truth = develop(a.url, f"s{i:02d}", {})
        for j, noisy in enumerate(files):
            if noisy != clean and noisy.stem.rpartition("_")[0] == name:
                line = noisy.stem
                for label, edits in EDITS.items():
                    got = develop(a.url, f"s{j:02d}", edits)
                    psnr = -10 * np.log10(np.mean((got - truth) ** 2))
                    match = np.corrcoef(fine(got).ravel(), fine(truth).ravel())[0, 1]
                    line += f"  {label} {psnr:.2f} dB {match:.3f}"
                print(line, flush=True)


if __name__ == "__main__":
    main()
