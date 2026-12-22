"""The network: Bayer cells in, camera RGB at twice the size out.

Only layers that LightCraft's own executor knows are used (3x3 and 1x1 convolutions,
leaky ReLU, 2x2 max-pooling and transposed convolution, concatenation, addition,
depth-to-space), so it runs without ONNX Runtime and on phones. No layer has a bias:
f(k x) = k f(x), which carries what is learnt over to other exposures and gains.
"""
import torch
from torch import nn

SLOPE = 0.1


def conv(a, b, k=3):
    return nn.Conv2d(a, b, k, padding=k // 2, bias=False)


class Block(nn.Module):
    def __init__(self, n):
        super().__init__()
        self.a, self.act, self.b = conv(n, n), nn.LeakyReLU(SLOPE), conv(n, n)
        nn.init.zeros_(self.b.weight)

    def forward(self, x):
        return x + self.b(self.act(self.a(x)))


class RawNet(nn.Module):
    def __init__(self, width=48, blocks=(2, 2, 2, 4), grow=(1, 2, 4, 8)):
        super().__init__()
        n = [width * g for g in grow]
        self.config = {"width": width, "blocks": list(blocks), "grow": list(grow)}
        act = lambda: nn.LeakyReLU(SLOPE)
        run = lambda c, k: nn.Sequential(*[Block(c) for _ in range(k)])
        self.head = nn.Sequential(conv(4, n[0]), act())
        self.down = nn.ModuleList(run(n[i], blocks[i]) for i in range(len(n) - 1))
        self.pool = nn.MaxPool2d(2)
        self.wider = nn.ModuleList(nn.Sequential(conv(n[i], n[i + 1]), act()) for i in range(len(n) - 1))
        self.deep = run(n[-1], blocks[-1])
        self.up = nn.ModuleList(nn.ConvTranspose2d(n[i + 1], n[i], 2, 2, bias=False) for i in range(len(n) - 1))
        self.join = nn.ModuleList(nn.Sequential(conv(2 * n[i], n[i]), act()) for i in range(len(n) - 1))
        self.back = nn.ModuleList(run(n[i], blocks[i]) for i in range(len(n) - 1))
        self.tail = conv(n[0], 12)
        self.skip = conv(4, 12, 1)
        self.shuffle = nn.PixelShuffle(2)
        # Start as the plain picture: every pixel of a cell gets the cell's colours.
        nn.init.zeros_(self.tail.weight)
        with torch.no_grad():
            self.skip.weight.zero_()
            for k in range(4):
                self.skip.weight[k, 0] = 1
                self.skip.weight[4 + k, 1:3] = 0.5
                self.skip.weight[8 + k, 3] = 1

    def features(self, z):
        x, kept = self.head(z), []
        for run, wider in zip(self.down, self.wider):
            x = run(x)
            kept.append(x)
            x = wider(self.pool(x))
        x = self.deep(x)
        for i in reversed(range(len(kept))):
            x = self.back[i](self.join[i](torch.cat([self.up[i](x), kept[i]], 1)))
        return x

    def forward(self, z):
        x = self.features(z)
        if torch.is_autocast_enabled(z.device.type):
            # The result itself needs full precision.
            with torch.autocast(z.device.type, enabled=False):
                return self.shuffle(self.tail(x.float()) + self.skip(z.float()))
        return self.shuffle(self.tail(x) + self.skip(z))
