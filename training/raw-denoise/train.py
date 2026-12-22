"""python train.py DATA RUN [--width 48] [--batch 16] [--noisy 6] [--steps 200000]

Goes on where RUN/last.pt left off. While RUN/pause exists, it waits without using the
card. Each step takes --batch clean pictures with made-up noise and, if DATA has any,
--noisy real photos with their own. RUN/log.csv: step, loss, the PSNR of the test photos
at five noise levels, and what is left of the noise of real test photos (1 = all).
"""
import argparse, copy, json, os, time
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

from model import RawNet
from noise import calm, halves, mosaic, noisy, ordinary

LEVELS = (3e-4, 1.2e-3, 2.5e-3, 1e-2, 3e-2)
# Roughly a camera's colours to sRGB, after white balance.
MATRIX = [[1.7, -0.6, -0.1], [-0.2, 1.5, -0.3], [0.0, -0.5, 1.5]]


class Crops:
    def __init__(self, folder, test):
        self.parts = []
        for f in sorted(Path(folder).glob("*.json")):
            info = json.loads(f.read_text())
            if info.get("noisy"):
                continue
            data = np.memmap(f.with_suffix(".u16"), np.uint16, "r", shape=(info["count"], info["size"], info["size"], 3))
            # Every 20th photo is never trained on.
            use = [i for k, (at, n) in enumerate(info["photos"]) if (k % 20 == 7) == test for i in range(at, at + n)]
            self.parts.append((data, np.array(use), info["size"]))
        self.ends = np.cumsum([len(p[1]) for p in self.parts])

    def __len__(self):
        return int(self.ends[-1])

    def get(self, picks, side, r):
        out = []
        for i in picks:
            k = int(np.searchsorted(self.ends, i, "right"))
            data, use, size = self.parts[k]
            y, x = (int(v) for v in r.integers(0, size - side + 1, 2))
            out.append(data[use[i - (self.ends[k - 1] if k else 0)], y : y + side, x : x + side])
        return torch.from_numpy(np.stack(out).astype(np.float32) / 65535).permute(0, 3, 1, 2).contiguous()


class Photos:
    """Crops of photos with their own noise."""

    def __init__(self, folder, test):
        self.parts, self.crops = [], []
        for f in sorted(Path(folder).glob("*.json")):
            info = json.loads(f.read_text())
            if not info.get("noisy"):
                continue
            self.parts.append(np.memmap(f.with_suffix(".u16"), np.uint16, "r", shape=(info["count"], info["size"], info["size"])))
            for k, ((at, n), about) in enumerate(zip(info["photos"], info["about"])):
                if (k % 20 == 7) == test:
                    self.crops += [(len(self.parts) - 1, i, about) for i in range(at, at + n)]

    def __len__(self):
        return len(self.crops)

    def get(self, picks, side, r):
        cells, noise = [], []
        for i in picks:
            part, k, about = self.crops[i]
            m = self.parts[part][k]
            # A mirrored picture must begin with red again: start on an odd row or column.
            turns = r.integers(0, 2, 3)
            y, x = (int(v) * 2 + int(t) for v, t in zip(r.integers(0, (m.shape[0] - side) // 2, 2), turns))
            m = m[y : y + side, x : x + side]
            m = m[::-1] if turns[0] else m
            m = m[:, ::-1] if turns[1] else m
            m = m.T if turns[2] else m
            m = (m.astype(np.float32) - about["black"]) / (about["white"] - about["black"])
            cells.append(np.stack([m[::2, ::2], m[::2, 1::2], m[1::2, ::2], m[1::2, 1::2]]))
            noise.append((about["gain"], about["square"]))
        gain, square = torch.tensor(noise, dtype=torch.float32).view(-1, 2, 1, 1, 1).unbind(1)
        return torch.from_numpy(np.stack(cells)).contiguous(), gain, square


def shown(x, light, balance):
    """About what is seen on the screen, so that errors count as much as they show."""
    m = torch.tensor(MATRIX, device=x.device)
    x = torch.einsum("ij,njhw->nihw", m, x * balance * light)
    knee = 0.004
    # Alike below black: a straight line there would teach the network to avoid
    # negative values, which lifts the shadows.
    return x.sign() * ((x.abs() + knee) ** (1 / 2.2) - knee ** (1 / 2.2))


def view(clean, r=None):
    n, d = clean.shape[0], clean.device
    if r is None:
        balance = torch.tensor([2.0, 1.0, 1.8], device=d).view(1, 3, 1, 1).expand(n, 3, 1, 1)
    else:
        balance = torch.ones(n, 3, 1, 1, device=d)
        balance[:, 0] = 1.4 + 1.2 * torch.rand(n, 1, 1, device=d)
        balance[:, 2] = 1.3 + 1.2 * torch.rand(n, 1, 1, device=d)
    light = 0.18 / (clean * balance).mean((1, 2, 3), keepdim=True).clamp_min(3e-3)
    return light, balance


def difference(x, y):
    """One number per picture."""
    e = x - y
    d = torch.sqrt(e**2 + 1e-6).mean((1, 2, 3))
    # Fine structure counts once more, or its loss is hardly noticed.
    fine = (e[..., 1:] - e[..., :-1]).abs().mean((1, 2, 3)) + (e[..., 1:, :] - e[..., :-1, :]).abs().mean((1, 2, 3))
    return d + 0.25 * fine


def plain(z):
    """The noisy picture without any filter."""
    rgb = torch.stack([z[:, 0], 0.5 * (z[:, 1] + z[:, 2]), z[:, 3]], 1)
    return F.interpolate(rgb, scale_factor=2, mode="nearest")


def left(x, first, second, power, split, use):
    """What is left of the noise of real photos after filtering `first` to `x`, by its
    distance to `second`: one number per picture, 1 = all, 0 = none. Its average is right
    though the clean picture is unknown. `use`: the sensor values that count."""
    balance = torch.tensor([2.0, 1.0, 1.0, 1.8], device=x.device).view(1, 4, 1, 1)
    base = calm(first).clamp_min(0) * balance
    light = 0.18 / base.mean((1, 2, 3), keepdim=True).clamp_min(1e-4)
    # The slope of the curve that the screen shows.
    weight = (balance * light * (base * light + 0.02) ** (1 / 2.2 - 1)) ** 2
    weight = weight * (second < 0.95) * use
    error = weight * ((mosaic(x) - second) ** 2 - (1 + 1 / split**2) * power)
    return error.mean((1, 2, 3)) / (weight * power).mean((1, 2, 3)).clamp_min(1e-12)


@torch.no_grad()
def test_photos(net, photos, d):
    if not len(photos):
        return float("nan")
    r, out = np.random.default_rng(1), []
    torch.manual_seed(5)
    picks = np.linspace(0, len(photos) - 1, min(256, len(photos))).astype(int)
    for part in np.array_split(picks, -(-len(picks) // 8)):
        z, gain, square = (v.to(d) for v in photos.get(part, 256, r))
        first, second, power = halves(z, gain, square, 0.3)
        out.append(left(net(first), first, second, power, 0.3, ordinary(z, power)))
    torch.seed()
    return float(torch.cat(out).mean())


@torch.no_grad()
def test(net, crops, d):
    r, out = np.random.default_rng(1), []
    picks = np.linspace(0, len(crops) - 1, min(64, len(crops))).astype(int)
    clean = crops.get(picks, 256, r) ** 2
    torch.manual_seed(5)
    for gain in LEVELS:
        err = []
        for c in clean.split(8):
            c = c.to(d) * 0.5
            z = noisy(mosaic(c), gain, 2.0, simple=True)
            x = net(z) if net else plain(z)
            v = view(c)
            err.append((shown(x, *v).clamp(0, 1) - shown(c, *v).clamp(0, 1)).pow(2).mean((1, 2, 3)))
        out.append(float((-10 * torch.log10(torch.cat(err))).mean()))
    torch.seed()
    return out


def main():
    p = argparse.ArgumentParser()
    p.add_argument("data")
    p.add_argument("run")
    p.add_argument("--width", type=int, default=48)
    p.add_argument("--batch", type=int, default=16)
    p.add_argument("--noisy", type=int, default=6)
    p.add_argument("--weight", type=float, default=1.0, help="of the real photos, against the clean ones")
    p.add_argument("--side", type=int, default=256)
    p.add_argument("--steps", type=int, default=200000)
    p.add_argument("--rate", type=float, default=3e-4)
    p.add_argument("--check", type=int, default=2500)
    a = p.parse_args()
    d = "cuda" if torch.cuda.is_available() else "cpu"
    run = Path(a.run)
    run.mkdir(parents=True, exist_ok=True)
    torch.backends.cudnn.benchmark = True
    crops, held = Crops(a.data, False), Crops(a.data, True)
    photos, held_photos = Photos(a.data, False), Photos(a.data, True)
    print(len(crops), "crops,", len(held), "for tests;", len(photos), "crops of noisy photos,", len(held_photos), "for tests", flush=True)
    real = a.noisy if len(photos) else 0
    net = RawNet(a.width).to(d, memory_format=torch.channels_last)
    print(f"{sum(v.numel() for v in net.parameters()) / 1e6:.1f} M weights", flush=True)
    opt = torch.optim.AdamW(net.parameters(), a.rate, betas=(0.9, 0.99), weight_decay=1e-4)
    rate = lambda s: min(1, s / 500) * (0.003 + 0.997 * 0.5 * (1 + np.cos(np.pi * min(1, s / a.steps))))
    ema, step = copy.deepcopy(net).eval().requires_grad_(False), 0
    if (run / "last.pt").exists():
        s = torch.load(run / "last.pt", map_location=d)
        net.load_state_dict(s["net"]); ema.load_state_dict(s["ema"]); opt.load_state_dict(s["opt"])
        step = s["step"]
        print("going on at", step, flush=True)
    if step == 0:
        print("unfiltered:", [f"{s:.2f}" for s in test(None, held, d)], flush=True)
    r, total, since = np.random.default_rng(step), 0.0, time.time()
    while step < a.steps:
        while (run / "pause").exists():
            time.sleep(5)
        clean = crops.get(r.integers(0, len(crops), a.batch), a.side, r)
        clean = (clean.pin_memory() if d == "cuda" else clean).to(d, non_blocking=True) ** 2
        if r.random() < 0.5: clean = clean.flip(-1)
        if r.random() < 0.5: clean = clean.flip(-2)
        if r.random() < 0.5: clean = clean.transpose(-1, -2)
        # Other exposures and other light.
        n = clean.shape[0]
        clean = clean * 2 ** (torch.rand(n, 1, 1, 1, device=d) * 4.5 - 4)
        clean = (clean * (0.8 + 0.45 * torch.rand(n, 3, 1, 1, device=d))).clamp_max(1)
        z = noisy(mosaic(clean))
        if real:
            y, gain, square = (v.to(d, non_blocking=True) for v in photos.get(r.integers(0, len(photos), real), a.side, r))
            split = float(r.uniform(0.35, 0.8))
            first, second, power = halves(y, gain, square, split)
            use = ordinary(y, power)
            z = torch.cat([z, first])
        z = z.to(memory_format=torch.channels_last)
        for g in opt.param_groups:
            g["lr"] = float(a.rate * rate(step))
        with torch.autocast(d, torch.bfloat16, enabled=d == "cuda"):
            x = net(z)
        x, z, own = x[:n], z[:n], x[n:]
        v = view(clean, r)
        target = shown(clean, *v)
        with torch.no_grad():
            # Every noise level counts alike, not mostly the hopeless ones.
            scale = 1 / (difference(shown(plain(z), *v), target) + 0.02)
        # Areas must keep their brightness and colour, whatever becomes of the detail.
        areas = lambda p: shown(F.avg_pool2d(p.float(), 16), *v)
        wide = (areas(x) - areas(clean)).abs().mean((1, 2, 3))
        loss = ((difference(shown(x, *v), target) + wide) * scale).mean()
        if real:
            loss = loss + a.weight * left(own.float(), first, second, power, split, use).mean()
        opt.zero_grad(set_to_none=True)
        loss.backward()
        torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
        opt.step()
        step += 1
        with torch.no_grad():
            k = min(0.999, step / (step + 100))
            for e, w in zip(ema.parameters(), net.parameters()):
                e.lerp_(w, 1 - k)
        total += float(loss.detach()) if step % 20 == 0 else 0
        if step % a.check == 0 or step == a.steps:
            scores = test(ema, held, d)
            scores = [f"{s:.2f}" for s in scores] + [f"{test_photos(ema, held_photos, d):.4f}"]
            line = f"{step},{total / (a.check / 20):.5f}," + ",".join(scores)
            print(line, f"{(time.time() - since) / a.check * 1000:.0f} ms/step", flush=True)
            with open(run / "log.csv", "a") as f:
                f.write(line + "\n")
            total, since = 0.0, time.time()
            state = {"net": net.state_dict(), "ema": ema.state_dict(), "opt": opt.state_dict(), "step": step, "config": net.config}
            torch.save(state, run / "new.pt")
            os.replace(run / "new.pt", run / "last.pt")


if __name__ == "__main__":
    main()
