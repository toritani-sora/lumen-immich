"""Cuts clean training pictures out of low-ISO Bayer RAWs.

python prepare.py OUT --photos DIR... [--camera ILCE-7M4] [--iso 400] [--most 400] [--each 48]

The originals are only read. OUT gets NAME.u16 (crops of linear camera RGB, square
root coded, SIZE x SIZE x 3) and NAME.json. Nothing in them is ever uploaded.
"""
import argparse, json, os, random, struct
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

SIZE = 320
SCALES = (1.0, 1.0, 1.5, 2.0, 3.0)
RAWS = {".arw", ".dng", ".nef", ".cr2", ".orf", ".rw2", ".pef", ".srw"}


def exif(path):
    """Camera model and ISO of a TIFF-like RAW."""
    out = {}
    with open(path, "rb") as f:
        head = f.read(8)
        order = {b"II": "<", b"MM": ">"}.get(head[:2])
        if not order:
            return out
        todo, seen = [struct.unpack(order + "I", head[4:])[0]], set()
        while todo and len(seen) < 8:
            at = todo.pop(0)
            if not at or at in seen:
                continue
            seen.add(at)
            f.seek(at)
            raw = f.read(2)
            if len(raw) < 2:
                continue
            entries = f.read(12 * struct.unpack(order + "H", raw)[0])
            for i in range(0, len(entries) - 11, 12):
                tag, kind, count = struct.unpack(order + "HHI", entries[i : i + 8])
                value = entries[i + 8 : i + 12]
                long = struct.unpack(order + "I", value)[0]
                if tag == 0x8769:
                    todo.append(long)
                elif tag == 0x8827 and kind == 3 and "iso" not in out:
                    out["iso"] = struct.unpack(order + "H", value[:2])[0]
                elif tag == 0x0110 and kind == 2 and "model" not in out:
                    f.seek(long if count > 4 else at + 2 + i + 8)
                    out["model"] = f.read(min(count, 64)).split(b"\0")[0].decode("latin1").strip()
    return out


def resized(rgb, scale):
    if scale == 1.0:
        return rgb
    from PIL import Image

    h, w = int(rgb.shape[0] / scale), int(rgb.shape[1] / scale)
    planes = [np.asarray(Image.fromarray(rgb[..., c]).resize((w, h), Image.LANCZOS)) for c in range(3)]
    return np.stack(planes, -1).clip(0, 1)


def crops(job):
    path, each, seed = job
    try:
        import rawpy

        r = random.Random(seed)
        with rawpy.imread(path) as raw:
            if raw.raw_pattern is None or raw.raw_pattern.shape != (2, 2) or raw.num_colors != 3:
                return path, None, "not Bayer"
            rgb = raw.postprocess(
                demosaic_algorithm=rawpy.DemosaicAlgorithm.AHD, output_color=rawpy.ColorSpace.raw, gamma=(1, 1),
                no_auto_bright=True, adjust_maximum_thr=0.0, user_wb=[1, 1, 1, 1], output_bps=16, user_flip=0,
                highlight_mode=rawpy.HighlightMode.Clip,
            )
        rgb = rgb.astype(np.float32) / 65535
        out = []
        per = -(-each // len(SCALES))
        for scale in SCALES:
            g = resized(rgb, scale)
            h, w = g.shape[:2]
            if min(h, w) < SIZE:
                continue
            # Busy places teach more than flat ones, but some of those are needed too.
            tries = []
            for _ in range(per * 6):
                y, x = r.randrange(h - SIZE + 1), r.randrange(w - SIZE + 1)
                c = g[y : y + SIZE, x : x + SIZE]
                if (c.max(-1) > 0.98).mean() > 0.15:
                    continue
                t = np.sqrt(c[::2, ::2, 1])
                busy = np.abs(np.diff(t, axis=0)).mean() + np.abs(np.diff(t, axis=1)).mean()
                tries.append((busy / (t.mean() + 0.02), y, x))
            tries.sort(reverse=True)
            busy, calm = tries[: len(tries) // 2], tries[len(tries) // 2 :]
            for _, y, x in r.sample(busy, min(len(busy), per - per // 4)) + r.sample(calm, min(len(calm), per // 4)):
                out.append(g[y : y + SIZE, x : x + SIZE])
        if not out:
            return path, None, "no usable place"
        return path, (np.sqrt(np.stack(out)) * 65535 + 0.5).astype(np.uint16), None
    except Exception as e:  # one broken file must not end the run
        return path, None, repr(e)[:200]


def main():
    p = argparse.ArgumentParser()
    p.add_argument("out")
    p.add_argument("--name", default="own")
    p.add_argument("--photos", nargs="+", required=True)
    p.add_argument("--camera", default="", help="only this model")
    p.add_argument("--iso", type=int, default=400)
    p.add_argument("--most", type=int, default=400)
    p.add_argument("--each", type=int, default=48)
    p.add_argument("--workers", type=int, default=8)
    a = p.parse_args()
    files = [str(f) for d in a.photos for f in sorted(Path(d).rglob("*")) if f.suffix.lower() in RAWS]
    print(len(files), "RAW files", flush=True)
    good = []
    for f in files:
        try:
            e = exif(f)
        except OSError:
            continue
        if 0 < e.get("iso", 0) <= a.iso and a.camera in e.get("model", ""):
            good.append(f)
    # Series of nearly the same picture stand next to each other: take every nth.
    print(len(good), "with low ISO", flush=True)
    if len(good) > a.most:
        good = [good[i * len(good) // a.most] for i in range(a.most)]
    os.makedirs(a.out, exist_ok=True)
    n, photos = 0, []
    with open(Path(a.out) / f"{a.name}.u16", "wb") as f, ProcessPoolExecutor(a.workers) as pool:
        for i, (path, c, why) in enumerate(pool.map(crops, [(g, a.each, k) for k, g in enumerate(good)])):
            if c is None:
                print("skipped:", why, flush=True)
                continue
            f.write(c.tobytes())
            photos.append([n, len(c)])
            n += len(c)
            if i % 20 == 0:
                print(i, "photos", n, "crops", flush=True)
    (Path(a.out) / f"{a.name}.json").write_text(json.dumps({"size": SIZE, "count": n, "photos": photos}))
    print("done:", len(photos), "photos,", n, "crops")


if __name__ == "__main__":
    main()
