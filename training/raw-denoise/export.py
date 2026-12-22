"""python export.py RUN/last.pt OUT [ID NAME VERSION]: OUT/ID.onnx and denoise-model.json."""
import hashlib, json, sys
from pathlib import Path

import onnx
import torch

from model import RawNet

KNOWN = {"Conv", "LeakyRelu", "ConvTranspose", "MaxPool", "Concat", "Add", "DepthToSpace"}
TILE, OVERLAP = 512, 64


def main():
    state, out = torch.load(sys.argv[1], map_location="cpu"), Path(sys.argv[2])
    id, name, version = (sys.argv[3:6] + ["lumen-raw", "Lumen RAW", "1.0"][len(sys.argv[3:6]) :])
    net = RawNet(state["config"]["width"], state["config"]["blocks"], state["config"]["grow"]).eval()
    net.load_state_dict(state["ema"])
    out.mkdir(parents=True, exist_ok=True)
    f = out / f"{id}.onnx"
    kw = {"dynamo": False} if tuple(int(v) for v in torch.__version__.split(".")[:2]) >= (2, 5) else {}
    torch.onnx.export(net, torch.zeros(1, 4, TILE, TILE), str(f), input_names=["cells"], output_names=["rgb"], opset_version=17, **kw)
    ops = {n.op_type for n in onnx.load(f).graph.node}
    assert ops <= KNOWN, ops - KNOWN
    manifest = {
        "id": id, "name": name, "version": version,
        "licence": {"name": "Same as Lumen", "commercial": "yes", "url": None, "notice": ""},
        "source": None, "sha256": hashlib.sha256(f.read_bytes()).hexdigest(), "sizeBytes": f.stat().st_size,
        "provenance": "Trained for Lumen on low-ISO RAW photos with simulated sensor noise.",
        "domain": "bayerToRgb", "tile": TILE, "overlap": OVERLAP, "gain": {"kind": "none"},
    }
    (out / "denoise-model.json").write_text(json.dumps(manifest, indent=2))
    print(f, f.stat().st_size, sorted(ops))


if __name__ == "__main__":
    main()
