"""python train.py DATA RUN [--width 48] [--batch 16] [--real 0.5] [--steps 200000] [--start OTHER/last.pt]

Goes on where RUN/last.pt left off. A new run can start with the weights of another. While RUN/pause exists, it waits without using the
card. Each step takes --batch clean pictures. If DATA has dark places of real photos, the
share --real of them gets the noise from there and the others made-up noise. RUN/log.csv:
step, loss, the PSNR of the test photos at six noise levels, and how uneven real dark
places stay, in areas (blotches) and in single pixels (grain), 1 = unfiltered pixels.
"""
import argparse, copy, json, os, time
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

from model import RawNet
from noise import mosaic, noisy, transplanted

LEVELS = (3e-5, 3e-4, 1.2e-3, 2.5e-3, 1e-2, 3e-2)
# Roughly a camera's colours to sRGB, after white balance.
MATRIX = [[1.7, -0.6, -0.1], [-0.2, 1.5, -0.3], [0.0, -0.5, 1.5]]


class Crops:
    def __init__(self, folder, test):
        self.parts = []
        for f in sorted(Path(folder).glob("*.json")):
            info = json.loads(f.read_text())
            if info.get("dark"):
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


class Dark:
    """Flat dark places of real photos, which hold the camera's noise and nothing else."""

    def __init__(self, folder, test):
        self.photos = []
        for f in sorted(Path(folder).glob("*.json")):
            info = json.loads(f.read_text())
            if not info.get("dark"):
                continue
            size = info["size"]
            data = np.memmap(f.with_suffix(".f32"), np.float32, "r", shape=(info["count"], 4, size, size))
            for k, ((at, n), gain) in enumerate(zip(info["photos"], info["gain"])):
                # Every 20th photo is never trained on.
                if (k % 20 == 7) == test:
                    self.photos.append((data, at, n, gain))

    def __len__(self):
        return len(self.photos)

    def get(self, picks, cells, r):
        """Electrons [N, 4, cells, cells], their mean at each place, and the photos' gain. Each
        picture is laid out with places of one photo."""
        out, level, gains = [], [], []
        for i in picks:
            data, at, n, gain = self.photos[i]
            size = data.shape[-1]
            m = np.empty((4, cells, cells), np.float32)
            l = np.empty_like(m)
            for y in range(0, cells, size):
                for x in range(0, cells, size):
                    p = data[at + int(r.integers(n))][:, :: r.choice((1, -1)), :: r.choice((1, -1))] / gain
                    p = p[:, : cells - y, : cells - x]
                    m[:, y : y + size, x : x + size] = p
                    l[:, y : y + size, x : x + size] = p.mean((1, 2), keepdims=True)
            out.append(m); level.append(l); gains.append(gain)
        gains = torch.tensor(gains, dtype=torch.float32).view(-1, 1, 1, 1)
        return torch.from_numpy(np.stack(out)), torch.from_numpy(np.stack(level)), gains


def softened(x, r):
    """Some of the pictures a little out of focus. Those that were made smaller are sharper
    than a lens draws, and a network that knows no others sharpens what it should keep."""
    n, c, h, w = x.shape
    sigma = np.where(r.random(n) < 0.35, r.uniform(0.3, 1.0, n), 0.05)
    at = np.arange(-3, 4)
    k = np.exp(-(at**2) / (2 * sigma[:, None] ** 2))
    k = torch.from_numpy((k / k.sum(1, keepdims=True)).astype(np.float32)).to(x.device).repeat_interleave(c, 0)
    x = F.pad(x.reshape(1, n * c, h, w), (3, 3, 3, 3), mode="reflect")
    x = F.conv2d(F.conv2d(x, k[:, None, None], groups=n * c), k[:, None, :, None], groups=n * c)
    return x.reshape(n, c, h, w)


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


@torch.no_grad()
def test_dark(net, dark, d):
    """What a filter makes of flat dark places that should come out even: the unevenness of
    16 x 16 pixel areas and of single pixels, against that of the sensor values."""
    if not len(dark):
        return float("nan"), float("nan")
    r, out = np.random.default_rng(1), []
    picks = np.linspace(0, len(dark) - 1, min(64, len(dark))).astype(int)
    for part in np.array_split(picks, -(-len(picks) // 8)):
        z, level, gain = (v.to(d) for v in dark.get(part, 128, r))
        z = z - level + level.mean((2, 3), keepdim=True)
        x = net(z * gain).float() / gain
        # Areas of one place: the places' own levels differ a little.
        areas = F.avg_pool2d(x, 16)
        noise = (z - z.mean((2, 3), keepdim=True)).pow(2).mean((1, 2, 3))
        spread = lambda v: (v - v.mean((2, 3), keepdim=True)).pow(2).mean((1, 2, 3))
        out.append(torch.stack([spread(areas) / noise, (spread(x) - spread(areas)) / noise]))
    return tuple(float(v) for v in torch.cat(out, 1).mean(1).clamp_min(0).sqrt())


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
    p.add_argument("--real", type=float, default=0.5, help="share of the pictures that get real noise")
    p.add_argument("--side", type=int, default=256)
    p.add_argument("--steps", type=int, default=200000)
    p.add_argument("--rate", type=float, default=3e-4)
    p.add_argument("--check", type=int, default=2500)
    p.add_argument("--start", help="the last.pt of another run, to begin with its weights")
    a = p.parse_args()
    d = "cuda" if torch.cuda.is_available() else "cpu"
    run = Path(a.run)
    run.mkdir(parents=True, exist_ok=True)
    torch.backends.cudnn.benchmark = True
    crops, held = Crops(a.data, False), Crops(a.data, True)
    dark, held_dark = Dark(a.data, False), Dark(a.data, True)
    print(len(crops), "crops,", len(held), "for tests; real noise of", len(dark), "photos,", len(held_dark), "for tests", flush=True)
    real = round(a.real * a.batch) if len(dark) else 0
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
    elif a.start:
        weights = torch.load(a.start, map_location=d)["ema"]
        net.load_state_dict(weights); ema.load_state_dict(weights)
        print("starting with", a.start, "PSNR", [f"{s:.2f}" for s in test(ema, held, d)], flush=True)
    if step == 0:
        print("unfiltered:", [f"{s:.2f}" for s in test(None, held, d)], [f"{v:.4f}" for v in test_dark(plain, held_dark, d)], flush=True)
    r, total, since = np.random.default_rng(step), 0.0, time.time()
    while step < a.steps:
        while (run / "pause").exists():
            time.sleep(5)
        clean = crops.get(r.integers(0, len(crops), a.batch), a.side, r)
        clean = (clean.pin_memory() if d == "cuda" else clean).to(d, non_blocking=True) ** 2
        if r.random() < 0.5: clean = clean.flip(-1)
        if r.random() < 0.5: clean = clean.flip(-2)
        if r.random() < 0.5: clean = clean.transpose(-1, -2)
        clean = softened(clean, r)
        # Other exposures and other light.
        n = clean.shape[0]
        clean = clean * 2 ** (torch.rand(n, 1, 1, 1, device=d) * 5.5 - 5)
        clean = (clean * (0.8 + 0.45 * torch.rand(n, 3, 1, 1, device=d))).clamp_max(1)
        z = noisy(mosaic(clean[real:]))
        if real:
            y, level, gain = (v.to(d, non_blocking=True) for v in dark.get(r.integers(0, len(dark), real), a.side // 2, r))
            first, clean[:real] = transplanted(clean[:real], y, level, gain)
            z = torch.cat([first, z])
        z = z.to(memory_format=torch.channels_last)
        for g in opt.param_groups:
            g["lr"] = float(a.rate * rate(step))
        with torch.autocast(d, torch.bfloat16, enabled=d == "cuda"):
            x = net(z)
        v = view(clean, r)
        target = shown(clean, *v)
        with torch.no_grad():
            # Every noise level counts alike, not mostly the hopeless ones.
            scale = 1 / (difference(shown(plain(z), *v), target) + 0.02)
        # Areas must keep their brightness and colour, whatever becomes of the detail.
        areas = lambda p, k: shown(F.avg_pool2d(p.float(), k), *v)
        wide = sum((areas(x, k) - areas(clean, k)).abs().mean((1, 2, 3)) for k in (8, 16, 32, 64)) / 2
        loss = ((difference(shown(x, *v), target) + wide) * scale).mean()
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
            scores = [f"{s:.2f}" for s in scores] + [f"{v:.4f}" for v in test_dark(ema, held_dark, d)]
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
