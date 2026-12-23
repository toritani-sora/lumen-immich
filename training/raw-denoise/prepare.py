"""Cuts training pictures out of Bayer RAWs.

python prepare.py OUT --photos DIR... [--camera ILCE-7M4] [--iso 400] [--most 400] [--each 48]
python prepare.py OUT --dark --name high --photos DIR... [--iso 3200] [--most 3000] [--each 24]

The first form takes photos up to that ISO as clean pictures: OUT gets NAME.u16 (crops
of linear camera RGB, square root coded, SIZE x SIZE x 3) and NAME.json. The second
takes the camera's noise from the dark, flat places of photos from that ISO on, for
noise.transplanted(): NAME.f32 holds sensor values with white at 1 (4 x DARK x DARK: R, G, G, B)
and NAME.json the signal of one electron for each photo. The originals are only read.
Nothing in OUT is ever uploaded.
"""
import argparse, hashlib, json, os, random, struct
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

SIZE = 320
DARK = 64
SCALES = (1.0, 1.0, 1.5, 2.0, 3.0)
# Sony cameras blend neighbouring sensor values in longer exposures, so their noise is
# not that of the other photos.
LONGEST = 3.0
RAWS = {".arw", ".dng", ".nef", ".cr2", ".orf", ".rw2", ".pef", ".srw"}


def exif(path):
    """Camera model, ISO and exposure time in seconds of a TIFF-like RAW."""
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
                elif tag == 0x8832 and kind == 4:
                    out["index"] = long
                elif tag == 0x829A and kind == 5 and "seconds" not in out:
                    f.seek(long)
                    up, down = struct.unpack(order + "II", f.read(8))
                    out["seconds"] = up / max(down, 1)
                elif tag == 0x0110 and kind == 2 and "model" not in out:
                    f.seek(long if count > 4 else at + 2 + i + 8)
                    out["model"] = f.read(min(count, 64)).split(b"\0")[0].decode("latin1").strip()
    # The old ISO field ends at 65535. The recommended exposure index goes on.
    if out.get("iso") == 65535:
        out["iso"] = out.get("index", 0)
    return out


def resized(rgb, scale):
    if scale == 1.0:
        return rgb
    from PIL import Image

    h, w = int(rgb.shape[0] / scale), int(rgb.shape[1] / scale)
    planes = [np.asarray(Image.fromarray(rgb[..., c]).resize((w, h), Image.LANCZOS)) for c in range(3)]
    return np.stack(planes, -1).clip(0, 1)


def demosaiced(raw):
    """Camera RGB of a RAW, with white at 1 and no white balance. Demosaicing takes the
    fine detail of red and blue from green, so it needs grey things to be grey: without
    white balance, their detail in red and blue comes out about twice as strong."""
    import rawpy

    wb = np.array(raw.camera_whitebalance[:3], np.float64)
    if not (wb > 0).all():
        wb = np.array(raw.daylight_whitebalance[:3], np.float64)
    wb /= wb.max()
    rgb = raw.postprocess(
        demosaic_algorithm=rawpy.DemosaicAlgorithm.AHD, output_color=rawpy.ColorSpace.raw, gamma=(1, 1),
        no_auto_bright=True, adjust_maximum_thr=0.0, user_wb=[*wb, wb[1]], output_bps=16, user_flip=0,
        # Otherwise the strongest channels are cut off at the level of the weakest.
        highlight_mode=rawpy.HighlightMode.Ignore,
    )
    return (rgb.astype(np.float32) / 65535 / wb.astype(np.float32)).clip(0, 1)


def crops(job):
    path, each, seed = job
    try:
        import rawpy

        r = random.Random(seed)
        with rawpy.imread(path) as raw:
            if raw.raw_pattern is None or raw.raw_pattern.shape != (2, 2) or raw.num_colors != 3:
                return path, None, "not Bayer"
            rgb = demosaiced(raw)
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


def noise_of(cells):
    """Gain and squared read noise of sensor values [4, h, w] with white at 1: the
    variance of the noise is gain x signal + the square."""
    signal, power, rough = [], [], []
    for p in cells:
        h, w = (v // 16 * 16 for v in p.shape)
        q = p[:h, :w].reshape(h // 2, 2, w // 2, 2)
        fine = (q[:, 0, :, 0] - q[:, 1, :, 0] - q[:, 0, :, 1] + q[:, 1, :, 1]) / 2
        mean = q.mean((1, 3))
        block = lambda x: x.reshape(h // 16, 8, w // 16, 8)
        signal.append(block(mean).mean((1, 3)).ravel())
        power.append((block(fine) ** 2).mean((1, 3)).ravel())
        # Structure is looked for in the coarse waves and noise measured in the fine ones.
        rough.append(block(mean).var((1, 3)).ravel())
    signal, power, rough = (np.concatenate(v) for v in (signal, power, rough))
    use = signal < 0.7
    signal, power, rough = signal[use], power[use], rough[use]
    order = np.argsort(signal)
    points = []
    for part in np.array_split(order, 24):
        if len(part) >= 40:
            calm = part[np.argsort(rough[part])[: max(20, len(part) // 5)]]
            points.append((signal[calm].mean(), power[calm].mean()))
    x, y = np.array(points).T
    gain, square = 0.0, 0.0
    weight = 1 / y
    for _ in range(5):
        m = np.stack([x, np.ones_like(x)], 1) * weight[:, None]
        gain, square = np.linalg.lstsq(m, y * weight, rcond=None)[0]
        weight = 1 / np.maximum(gain * x + square, y.min() * 0.5)
    return float(gain), float(square)


def level(v):
    """Places [n, 4, DARK, DARK] without a slow fall of light across them."""
    at = np.arange(DARK, dtype=np.float32) - (DARK - 1) / 2
    at /= np.sqrt((at**2).mean())
    down, across = at[:, None], at[None, :]
    for ramp in down * np.ones_like(across), across * np.ones_like(down):
        v = v - (v * ramp).mean((2, 3), keepdims=True) * ramp
    return v


def even(v):
    """Whether flat places [n, 4, DARK, DARK] show nothing but noise: light and shade would
    make the averages of 8 x 8 blocks differ more than noise does, and alike in both greens."""
    n, c, h, w = v.shape
    blocks = v.reshape(n, c, h // 8, 8, w // 8, 8).mean((3, 5)).reshape(n, c, -1)
    blocks = blocks - blocks.mean(-1, keepdims=True)
    fine = (v[..., ::2, ::2] - v[..., 1::2, ::2] - v[..., ::2, 1::2] + v[..., 1::2, 1::2]) / 2
    noise = (fine**2).mean((2, 3)) / 64
    ratio = ((blocks**2).mean(-1) / noise).mean(-1)
    alike = (blocks[:, 1] * blocks[:, 2]).mean(-1) / np.sqrt(noise[:, 1] * noise[:, 2])
    return (ratio < 1.3) & (alike < 0.4)


def dark_places(job):
    path, each, share = job
    try:
        import rawpy

        with rawpy.imread(path) as raw:
            pattern = raw.raw_pattern
            if pattern is None or pattern.shape != (2, 2) or raw.num_colors != 3:
                return path, None, "not Bayer"
            m = raw.raw_image_visible.copy()
            black, white = np.mean(raw.black_level_per_channel), float(raw.white_level)
            if np.ptp(raw.black_level_per_channel) > 1:
                return path, None, "black levels differ"
        y, x = (int(v) for v in np.argwhere(pattern == 0)[0])
        if pattern[1 - y, 1 - x] != 2:
            return path, None, "not Bayer"
        m = m[y:, x:]
        m = m[: m.shape[0] // 2 * 2, : m.shape[1] // 2 * 2]
        f = (m.astype(np.float32) - black) / (white - black)
        cells = np.stack([f[::2, ::2], f[::2, 1::2], f[1::2, ::2], f[1::2, 1::2]])
        gain, square = noise_of(cells)
        rows, cols = (v // DARK for v in cells.shape[1:])
        places = cells[:, : rows * DARK, : cols * DARK].reshape(4, rows, DARK, cols, DARK)
        places = places.transpose(1, 3, 0, 2, 4).reshape(-1, 4, DARK, DARK)
        light = places.mean((2, 3)).max(1)
        order = np.argsort(light)
        places = level(places[order[light[order] < 4 * share][: each * 40]])
        places = places[even(places)] if len(places) else places
        if len(places) > each:
            places = places[np.linspace(0, len(places) - 1, each).astype(int)]
        return path, (places.astype(np.float32), gain, square), None
    except Exception as e:  # one broken file must not end the run
        return path, None, repr(e)[:200]


def settle(about):
    """One photo says little about its noise. All of a camera together say it well: the
    gain grows with the ISO, and the read noise, in electrons, is alike at high ISO."""
    for model in {v["model"] for v in about}:
        mine = [v for v in about if v["model"] == model]
        share = float(np.median([v["gain"] / v["iso"] for v in mine]))
        print(f"{model}: gain {share:.3e} x ISO")
        for iso in sorted({v["iso"] for v in mine}):
            these = [v for v in mine if v["iso"] == iso]
            ratio = np.array([v["gain"] / iso / share for v in these])
            read = np.array([max(v["square"], 0) ** 0.5 / (share * iso) for v in these])
            # A camera's highest settings only multiply numbers: no electron has that size.
            usual = 0.8 < np.median(ratio) < 1.25
            for v in these:
                v["usual"] = usual
            print("  " if usual else "  left out:", end="")
            print(f"ISO {iso}: {len(these)} photos, gain {np.median(ratio):.3f} (10-90 %: {np.quantile(ratio, 0.1):.3f}-{np.quantile(ratio, 0.9):.3f}), read noise {np.median(read):.2f} electrons")
        read = float(np.median([max(v["square"], 0) ** 0.5 / (share * v["iso"]) for v in mine]))
        for v in mine:
            v["measured"] = [v["gain"], v["square"]]
            v["gain"] = share * v["iso"]
            v["square"] = (read * v["gain"]) ** 2
    return about


def same(path):
    """Equal for copies of one file."""
    with open(path, "rb") as f:
        return os.path.getsize(path), hashlib.md5(f.read(1 << 18)).digest()


def main():
    p = argparse.ArgumentParser()
    p.add_argument("out")
    p.add_argument("--name", default="own")
    p.add_argument("--photos", nargs="+", required=True)
    p.add_argument("--camera", default="", help="only this model")
    p.add_argument("--dark", action="store_true", help="take the noise in dark places of photos from this ISO on")
    p.add_argument("--iso", type=int, help="400, with --dark 3200")
    p.add_argument("--most", type=int, help="photos: 400, with --dark 3000")
    p.add_argument("--each", type=int, help="crops of a photo: 48, with --dark 24")
    p.add_argument("--leave", help="a text file with the names of photos to leave out, one per line")
    p.add_argument("--workers", type=int, default=8)
    a = p.parse_args()
    for name, clean, dark in ("iso", 400, 3200), ("most", 400, 3000), ("each", 48, 24):
        if getattr(a, name) is None:
            setattr(a, name, dark if a.dark else clean)
    leave = set(Path(a.leave).read_text(encoding="utf-8").split("\n")) if a.leave else set()
    leave = {v.strip().lower() for v in leave}
    files = [str(f) for d in a.photos for f in sorted(Path(d).rglob("*")) if f.suffix.lower() in RAWS]
    print(len(files), "RAW files", flush=True)
    good, seen = [], set()
    for f in files:
        if Path(f).name.lower() in leave:
            continue
        try:
            e = exif(f)
            iso = e.get("iso", 0)
            if a.camera not in e.get("model", "") or not (iso >= a.iso if a.dark else 0 < iso <= a.iso):
                continue
            if a.dark and e.get("seconds", 0) > LONGEST:
                continue
            key = same(f)
        except OSError:
            continue
        if key not in seen:
            seen.add(key)
            good.append((f, iso, e.get("model", "")))
    print(len(good), "with", "high" if a.dark else "low", "ISO", flush=True)
    # Series of nearly the same picture stand next to each other: take every nth.
    if len(good) > a.most:
        good = [good[i * len(good) // a.most] for i in range(a.most)]
    os.makedirs(a.out, exist_ok=True)
    n, photos, about = 0, [], []
    with open(Path(a.out) / f"{a.name}.{'f32' if a.dark else 'u16'}", "wb") as f, ProcessPoolExecutor(a.workers) as pool:
        # One electron at this ISO, roughly.
        jobs = [(g[0], a.each, 1.4e-7 * g[1] if a.dark else k) for k, g in enumerate(good)]
        for i, (path, c, why) in enumerate(pool.map(dark_places if a.dark else crops, jobs)):
            if c is None:
                print("skipped:", why, flush=True)
                continue
            if a.dark:
                c, gain, square = c
                # Photos without dark places still tell about the noise.
                about.append({"iso": good[i][1], "model": good[i][2], "gain": gain, "square": square, "places": len(c)})
            f.write(c.tobytes())
            if len(c):
                photos.append([n, len(c)])
            n += len(c)
            if i % 20 == 0:
                print(i, "photos", n, "places" if a.dark else "crops", flush=True)
    info = {"size": DARK if a.dark else SIZE, "count": n, "photos": photos}
    if a.dark:
        # One photo with places has one entry in `photos`.
        about = [v for v in settle(about) if v["places"]]
        both = [(p, v) for p, v in zip(photos, about) if v["usual"]]
        photos[:], about = [p for p, _ in both], [v for _, v in both]
        info |= {"dark": True, "gain": [v["gain"] for v in about], "iso": [v["iso"] for v in about]}
        for iso in sorted(set(info["iso"])):
            print(f"  ISO {iso}: places of", info["iso"].count(iso), "photos")
    (Path(a.out) / f"{a.name}.json").write_text(json.dumps(info))
    print("done:", len(photos), "photos,", sum(m for _, m in photos), "places" if a.dark else "crops")


if __name__ == "__main__":
    main()
