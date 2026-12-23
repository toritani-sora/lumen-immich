"""python export.py RUN/last.pt OUT [ID NAME VERSION]: OUT/ID.onnx and denoise-model.json."""
import hashlib, json, sys
from pathlib import Path

import onnx
import torch
from torch import nn

from model import RawNet, conv

KNOWN = {"Conv", "LeakyRelu", "ConvTranspose", "MaxPool", "Concat", "DepthToSpace"}
TILE, OVERLAP = 512, 64


class Sum(nn.Module):
    """a + b as a 1x1 convolution: LightCraft's GPU code has no addition."""

    def __init__(self, n):
        super().__init__()
        self.conv = conv(2 * n, n, 1)
        with torch.no_grad():
            self.conv.weight[:, :, 0, 0] = torch.eye(n).repeat(1, 2)

    def forward(self, a, b):
        return self.conv(torch.cat([a, b], 1))


class SumBlock(nn.Module):
    def __init__(self, block):
        super().__init__()
        self.block, self.sum = block, Sum(block.b.out_channels)

    def forward(self, x):
        return self.sum(self.block.b(self.block.act(self.block.a(x))), x)


class End(nn.Module):
    """tail(x) + skip(z), as the convolution to 12 channels that the GPU code wants last."""

    def __init__(self, tail, skip):
        super().__init__()
        self.join, self.last = conv(tail.in_channels + skip.in_channels, 12), conv(12, 12, 1)
        with torch.no_grad():
            self.join.weight.zero_()
            self.join.weight[:, : tail.in_channels] = tail.weight
            self.join.weight[:, tail.in_channels :, 1, 1] = skip.weight[:, :, 0, 0]
            self.last.weight[:, :, 0, 0] = torch.eye(12)

    def forward(self, x, z):
        return self.last(self.join(torch.cat([x, z], 1)))


class ForGpu(nn.Module):
    """The same network and result as `net`, from layers that LightCraft also runs on the GPU."""

    def __init__(self, net):
        super().__init__()
        self.net, self.end = net, End(net.tail, net.skip)
        for run in [*net.down, net.deep, *net.back]:
            for i, block in enumerate(run):
                run[i] = SumBlock(block)

    def forward(self, z):
        net = self.net
        return net.shuffle(self.end(net.features(z), z))


def without_identity(graph):
    """PyTorch shares equal weights through Identity nodes, which LightCraft doesn't know."""
    same = {n.output[0]: n.input[0] for n in graph.node if n.op_type == "Identity"}
    for node in graph.node:
        for i, name in enumerate(node.input):
            while name in same:
                name = same[name]
            node.input[i] = name
    keep = [n for n in graph.node if n.op_type != "Identity"]
    del graph.node[:]
    graph.node.extend(keep)


def main():
    state, out = torch.load(sys.argv[1], map_location="cpu"), Path(sys.argv[2])
    id, name, version = (sys.argv[3:6] + ["lumen-raw", "Lumen RAW", "1.0"][len(sys.argv[3:6]) :])
    net = RawNet(state["config"]["width"], state["config"]["blocks"], state["config"]["grow"]).eval()
    net.load_state_dict(state["ema"])
    sample = torch.rand(1, 4, 64, 64)
    with torch.no_grad():
        before = net(sample)
        net = ForGpu(net)
        assert (net(sample) - before).abs().max() < 1e-4
    out.mkdir(parents=True, exist_ok=True)
    f = out / f"{id}.onnx"
    kw = {"dynamo": False} if tuple(int(v) for v in torch.__version__.split(".")[:2]) >= (2, 5) else {}
    torch.onnx.export(net, torch.zeros(1, 4, TILE, TILE), str(f), input_names=["cells"], output_names=["rgb"], opset_version=17, **kw)
    model = onnx.load(f)
    without_identity(model.graph)
    onnx.save(model, f)
    ops = {n.op_type for n in model.graph.node}
    assert ops <= KNOWN, ops - KNOWN
    manifest = {
        "id": id, "name": name, "version": version,
        "licence": {"name": "Same as Lumen", "commercial": "yes", "url": None, "notice": ""},
        "source": None, "sha256": hashlib.sha256(f.read_bytes()).hexdigest(), "sizeBytes": f.stat().st_size,
        "provenance": "Trained for Lumen on low-ISO RAW photos, with simulated noise and with the sensor noise of high-ISO photos.",
        "domain": "bayerToRgb", "tile": TILE, "overlap": OVERLAP, "gain": {"kind": "none"},
    }
    (out / "denoise-model.json").write_text(json.dumps(manifest, indent=2))
    print(f, f.stat().st_size, sorted(ops))


if __name__ == "__main__":
    main()
