"""Rebuild the bundled NAFNet SIDD model. No PyTorch dependency at runtime.

Network by Liangyu Chen, Xiaojie Chu, Xiangyu Zhang and Jian Sun.
Copyright (c) 2022 megvii-model. See NAFNet-LICENSE and NAFNet-NOTICE.
"""

from __future__ import annotations

import hashlib
import shutil
import tempfile
import urllib.request
from pathlib import Path

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper
import torch


URL = ("https://huggingface.co/LibreYOLO/LibreNAFNetl-restore-sidd/resolve/"
       "98351e18aeb71db815ce07dfd8e583c95f0135cc/LibreNAFNetl-restore-sidd.pt")
SHA256 = "ac5aa7c9485c0f9ad76c5abad59f2a5ce3318898f3c5892f71bf7a0c17aac1ee"
HERE = Path(__file__).resolve().parent
TARGET = HERE / "NAFNet-SIDD-64.onnx"


def checksum(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def load_weights():
    with tempfile.TemporaryDirectory() as tmp:
        path = HERE / "NAFNet.pt"
        if not path.exists():
            path = Path(tmp) / path.name
            with urllib.request.urlopen(URL, timeout=120) as data, path.open("wb") as out:
                shutil.copyfileobj(data, out)
        if checksum(path) != SHA256:
            raise ValueError("NAFNet checkpoint SHA-256 mismatch")
        return torch.load(path, weights_only=True, map_location="cpu")["model"]


def build(weights: dict):
    # Encode only the inference path, using static tensor shapes for DirectML.
    nodes, tensors = [], []
    for key, weight in weights.items():
        array = weight.numpy()
        if ".norm" in key:
            array = array.reshape(1, -1, 1, 1)
        tensors.append(numpy_helper.from_array(array, key))
    tensors.append(numpy_helper.from_array(np.array([1e-6], np.float32), "eps"))

    def op(name, *inputs, **kwargs):
        out = f"x{len(nodes)}"
        nodes.append(helper.make_node(name, inputs, [out], **kwargs))
        return out

    def conv(x, name, stride=1):
        kernel = name + ".weight"
        inputs = [x, kernel]
        if name + ".bias" in weights:
            inputs.append(name + ".bias")
        w = weights[kernel]
        pad = 1 if w.shape[2] == 3 else 0
        groups = w.shape[0] if w.shape[1] == 1 else 1
        return op("Conv", *inputs, pads=[pad] * 4, strides=[stride] * 2, group=groups)

    def norm(x, name):
        centered = op("Sub", x, op("ReduceMean", x, axes=[1]))
        variance = op("ReduceMean", op("Mul", centered, centered), axes=[1])
        z = op("Div", centered, op("Sqrt", op("Add", variance, "eps")))
        return op("Add", op("Mul", z, name + ".weight"), name + ".bias")

    def gate(x):
        a, b = f"left{len(nodes)}", f"right{len(nodes)}"
        nodes.append(helper.make_node("Split", [x], [a, b], axis=1))
        return op("Mul", a, b)

    def blocks(x, name, count):
        for i in range(count):
            key = f"{name}.{i}."
            first = conv(norm(x, key + "norm1"), key + "conv1")
            features = gate(conv(first, key + "conv2"))
            attention = conv(op("GlobalAveragePool", features), key + "sca.1")
            projected = conv(op("Mul", features, attention), key + "conv3")
            x = op("Add", x, op("Mul", projected, key + "beta"))
            hidden = gate(conv(norm(x, key + "norm2"), key + "conv4"))
            x = op("Add", x, op("Mul", conv(hidden, key + "conv5"), key + "gamma"))
        return x

    x = conv("rgb", "intro")
    skips = []
    for i, layers in enumerate([2, 2, 4, 8]):
        skips.append(blocks(x, f"encoders.{i}", layers))
        x = conv(skips[-1], f"downs.{i}", 2)
    x = blocks(x, "middle_blks", 12)
    for i, skip in enumerate(reversed(skips)):
        up = op("DepthToSpace", conv(x, f"ups.{i}.0"), blocksize=2, mode="CRD")
        x = blocks(op("Add", up, skip), f"decoders.{i}", 2)
    nodes.append(helper.make_node("Add", ["rgb", conv(x, "ending")], ["clean"]))

    def descriptor(name):
        return helper.make_tensor_value_info(name, TensorProto.FLOAT, [1, 3, 384, 384])

    graph = helper.make_graph(nodes, "NAFNet-SIDD-width64",
                              [descriptor("rgb")], [descriptor("clean")], tensors)
    return helper.make_model(graph, ir_version=9, opset_imports=[helper.make_opsetid("", 17)])


if __name__ == "__main__":
    model = build(load_weights())
    onnx.checker.check_model(model)
    staging = TARGET.with_suffix(".onnx.tmp")
    onnx.save_model(model, staging)
    staging.replace(TARGET)
    print(TARGET, checksum(TARGET))
