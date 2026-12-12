"""Reproduce Lumen's compact UPerNet ONNX file with onnx==1.23.2 and NumPy.

Conversion of the srom5 release based on OpenMMLab, MIT License.
See LICENSE-upernet.txt and ../SEMANTIC.md for provenance.
"""
import hashlib
from pathlib import Path
import sys
from urllib.request import urlopen

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper


URL = ("https://huggingface.co/srom5/upernet-convnext-tiny-ade20k-onnx/resolve/"
       "816f06ba45c465de97342e5e5832d62d82fc4f38/upernet-convnext-tiny.onnx")
INPUT = "43a455772b3603afafc5d909cd9c178fadc863f2edad6ddc0ffb9d6f92cf76ca"
OUTPUT = "ef2ae3ae946fc1ae294dd2884a1d62f66d9729c27c6097359b725836b9fdb873"


def convert(data):
    if hashlib.sha256(data).hexdigest() != INPUT:
        raise ValueError("Input SHA-256 mismatch")
    model = onnx.load_model_from_string(data)
    casts = []
    for tensor in model.graph.initializer:
        if tensor.data_type != TensorProto.FLOAT or np.prod(tensor.dims) < 1024:
            continue
        name = tensor.name
        weights = numpy_helper.to_array(tensor).astype(np.float16)
        if not np.isfinite(weights).all():
            raise ValueError("A weight would overflow in half precision")
        tensor.CopyFrom(numpy_helper.from_array(weights, name=name + "_compact"))
        casts.append(helper.make_node("Cast", [tensor.name], [name],
                                     name=name + "_restore", to=TensorProto.FLOAT))
    for node in reversed(casts):
        model.graph.node.insert(0, node)
    onnx.checker.check_model(model)
    output = model.SerializeToString()
    if hashlib.sha256(output).hexdigest() != OUTPUT:
        raise ValueError("Output SHA-256 mismatch. Check ONNX and NumPy versions.")
    return output


if __name__ == "__main__":
    if len(sys.argv) > 1:
        source = Path(sys.argv[1]).read_bytes()
    else:
        with urlopen(URL, timeout=120) as response:
            source = response.read(237482686)
    target = Path(__file__).with_name("upernet-tiny.onnx")
    target.write_bytes(convert(source))
    print(target.name, OUTPUT)
