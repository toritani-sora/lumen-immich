"""What a sensor does to a clean picture. Everything is in units of white = 1."""
import torch
import torch.nn.functional as F


def between(n, low, high, d):
    """n numbers, evenly spread over the powers between low and high."""
    low, high = torch.log(torch.tensor(float(low))), torch.log(torch.tensor(float(high)))
    return torch.exp(low + (high - low) * torch.rand(n, 1, 1, 1, device=d))


def mosaic(rgb):
    """RGGB cells [N, 4, h, w] of a picture [N, 3, 2h, 2w]."""
    return torch.stack([rgb[:, 0, ::2, ::2], rgb[:, 1, ::2, 1::2], rgb[:, 1, 1::2, ::2], rgb[:, 2, 1::2, 1::2]], 1)


def noisy(clean, gain=None, read=None, simple=False):
    """`gain`: signal of one electron. About 5e-6 x ISO / 25 on a full-frame sensor
    (ISO 100: 2e-5, 12800: 2.5e-3, 204800: 4e-2). `read`: read noise in electrons."""
    n, d = clean.shape[0], clean.device
    a = between(n, 1.5e-5, 5e-2, d) if gain is None else torch.full((n, 1, 1, 1), float(gain), device=d)
    r = between(n, 0.7, 8, d) if read is None else torch.full((n, 1, 1, 1), float(read), device=d)
    z = torch.poisson(clean.clamp_min(0) / a) * a + r * a * torch.randn_like(clean)
    if not simple:
        h, w = clean.shape[-2:]
        # Rows are read out together. A cell has two of them: R G and G B.
        rows = torch.randn(n, 2, h, 1, device=d)[:, [0, 0, 1, 1]]
        z = z + rows * r * a * 0.3 * torch.rand(n, 1, 1, 1, device=d) ** 2
        # The black level is never known exactly.
        z = z + torch.randn(n, 1, 1, 1, device=d) * r * a * 0.03
        # A part of the sensor values is too high, or sometimes too low, by some electrons.
        # The more there are, the smaller they are. A camera's black level allows for them.
        share = between(n, 2e-4, 8e-2, d) * (torch.rand(n, 1, 1, 1, device=d) < 0.8)
        size = torch.minimum(between(n, 1.5, 40, d), (1.5 / share.clamp_min(1e-6)).sqrt())
        up = 0.5 + 0.5 * torch.rand(n, 1, 1, 1, device=d)
        jump = -torch.log(torch.rand_like(z).clamp_min(1e-9)) * (torch.rand_like(z) < share) * size
        jump = jump * (torch.rand_like(z) < up).float().mul(2).sub(1)
        z = z + (jump - share * size * (2 * up - 1)) * a
        # Hot pixels.
        share = between(n, 1e-6, 3e-4, d) * (torch.rand(n, 1, 1, 1, device=d) < 0.4)
        hot = torch.rand_like(z) < share
        z = torch.where(hot, z + torch.rand_like(z) ** 2, z)
    step = torch.where(torch.rand(n, 1, 1, 1, device=d) < 0.3, 1 / 3700.0, 1 / 15800.0)
    return (torch.round(z / step) * step).clamp_max(1)


def transplanted(clean, dark, level, gain):
    """`clean`, a picture [N, 3, 2h, 2w], with real noise. `dark` [N, 4, h, w] holds the sensor
    values of flat dark places in electrons: the light there, `level`, and all that a
    sensor adds. The light that is missing brings only its own, known noise, so the sum
    has the camera's true noise, whatever its shape. Returns the sensor values and the
    picture, whose shadows end at the level."""
    floor = level.amax((2, 3), keepdim=True)
    floor = torch.cat([floor[:, :1], floor[:, 1:3].amax(1, keepdim=True), floor[:, 3:]], 1)
    clean = torch.maximum(clean, floor * gain)
    light = (mosaic(clean) / gain - level).clamp_min(0)
    return ((torch.poisson(light) + dark) * gain).clamp_max(1), clean
