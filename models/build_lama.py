"""Create Lumen's DirectML-compatible ONNX graph from Carve's Big LaMa port.

Model and ONNX export licensed under Apache 2.0. See LaMa-NOTICE and
LaMa-LICENSE. Modifications include fixed batch size and equivalent MatMuls.
"""

import hashlib
from pathlib import Path
import shutil
import tempfile
import urllib.request

import numpy as np
import onnx
from onnx import helper, numpy_helper

URL = ("https://huggingface.co/Carve/LaMa-ONNX/resolve/"
       "c3c0c9e468934d62e79c329e35d82dd09ff8c444/lama_fp32.onnx")
ORIGINAL = "1faef5301d78db7dda502fe59966957ec4b79dd64e16f03ed96913c7a4eb68d6"
HERE = Path(__file__).resolve().parent


def load():
    with tempfile.TemporaryDirectory() as tmp:
        path = HERE / "lama_fp32.onnx"
        if not path.exists():
            path = Path(tmp) / path.name
            with urllib.request.urlopen(URL, timeout=120) as response, path.open("wb") as out:
                shutil.copyfileobj(response, out)
        if hashlib.sha256(path.read_bytes()).hexdigest() != ORIGINAL:
            raise ValueError("Invalid LaMa model checksum")
        return onnx.load(path)


def convert(model):
    for value in list(model.graph.input) + list(model.graph.output):
        value.type.tensor_type.shape.dim[0].dim_value = 1
    nodes = []
    for op in model.graph.node:
        if (op.op_type == "MatMul" and "/rttn/MatMul_" in op.name
                and int(op.name.rsplit("_", 1)[1]) >= 2):
            # The source multiplies a matrix by a 5-D batch of column
            # vectors. DirectML accepts the same computation as rows
            # multiplied by the transposed matrix, with rank 4.
            out = op.output[0]
            axis = out + "-axes"
            index = numpy_helper.from_array(np.array([-1], dtype=np.int64))
            nodes.append(helper.make_node("Constant", [], [axis], value=index))
            nodes.append(helper.make_node("Transpose", [op.input[0]], [out + "-matrix"], perm=[1, 0]))
            nodes.append(helper.make_node("Squeeze", [op.input[1], axis], [out + "-x"]))
            nodes.append(helper.make_node("MatMul", [out + "-x", out + "-matrix"], [out + "-out"]))
            nodes.append(helper.make_node("Unsqueeze", [out + "-out", axis], [out]))
        elif op.op_type == "Einsum" and op.attribute[0].s == b"ij,jk->ik":
            nodes.append(helper.make_node("MatMul", op.input, op.output))
        else:
            nodes.append(op)
    del model.graph.node[:]
    model.graph.node.extend(nodes)
    model.doc_string = ("Big LaMa by Suvorov et al. ONNX by Carve. Apache-2.0. "
                        "Modified for Lumen: fixed batch, replaced rank-5 MatMul and Einsum.")
    onnx.checker.check_model(model)
    return model


if __name__ == "__main__":
    result = convert(load())
    stage = HERE / "lama-512.onnx.tmp"
    onnx.save_model(result, stage)
    print(hashlib.sha256(stage.read_bytes()).hexdigest())
    stage.replace(HERE / "lama-512.onnx")
