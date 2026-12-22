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
        # Single values that jump up or down by some electrons.
        share = between(n, 1e-5, 4e-3, d) * (torch.rand(n, 1, 1, 1, device=d) < 0.7)
        jump = -torch.log(torch.rand_like(z).clamp_min(1e-9)) * between(n, 3, 40, d) * a
        jump = jump * (torch.rand_like(z) < 0.5).float().mul(2).sub(1)
        z = torch.where(torch.rand_like(z) < share, z + jump, z)
        # Hot pixels.
        share = between(n, 1e-6, 3e-4, d) * (torch.rand(n, 1, 1, 1, device=d) < 0.4)
        hot = torch.rand_like(z) < share
        z = torch.where(hot, z + torch.rand_like(z) ** 2, z)
    step = torch.where(torch.rand(n, 1, 1, 1, device=d) < 0.3, 1 / 3700.0, 1 / 15800.0)
    return (torch.round(z / step) * step).clamp_max(1)


def calm(z):
    """Each sensor value's surroundings, without the value itself."""
    k = torch.ones(1, 1, 5, 5, device=z.device)
    k[..., 2, 2] = 0
    n, c, h, w = z.shape
    return F.conv2d(F.pad(z.reshape(n * c, 1, h, w), (2, 2, 2, 2), "reflect"), k / 24).view(n, c, h, w)


def ordinary(z, power):
    """1, but 0 for single values far outside of all that surround them. The variance
    says nothing about those, so halves() would teach to keep them. What to do with them is
    learnt from made-up noise."""
    n, c, h, w = z.shape
    near = F.unfold(F.pad(z.reshape(n * c, 1, h, w), (1, 1, 1, 1), "reflect"), 3).view(n, c, 9, h, w)
    near = near[:, :, [0, 1, 2, 3, 5, 6, 7, 8]]
    far = 2.5 * power.sqrt()
    return ((z < near.amax(2) + far) & (z > near.amin(2) - far)).to(z.dtype)


def halves(z, gain, square, split=0.5):
    """Two pictures from one noisy photo whose errors have nothing to do with each
    other: the network gets the first and is measured on the second, which needs no
    clean picture ("Recorrupted-to-Recorrupted", CVPR 2021). Also returns the variance of
    the photo's noise. The first has 1 + split^2 times that, the second 1 + 1 / split^2."""
    power = gain * calm(z).clamp_min(0) + square
    n = torch.randn_like(z) * power.sqrt()
    return z + split * n, z - n / split, power
