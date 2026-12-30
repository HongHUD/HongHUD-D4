"""Build fixed-capacity DirectML text detection from the existing game OCR model.

Only --write --output NEW_DIRECTORY writes. Never resample the original tensor.
"""

import argparse
from hashlib import sha256
from pathlib import Path

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "data/assets/ocr/tiny_det.onnx"
SOURCE_HASH = "193bab7a04fca699a6c82e6abb5b81bdb28177f0abd4062552b04908dafb19f8"
HEIGHT = 1280
WIDTH = 544


def shape_of(node):
    return tuple(dim.dim_value for dim in node.type.tensor_type.shape.dim)


def fixed_source(source, height, width):
    if sha256(source).hexdigest() != SOURCE_HASH:
        raise ValueError("Review the changed OCR detector before converting it")
    if min(height, width) < 32 or height % 32 or width % 32:
        raise ValueError("Detector dimensions must be integral multiples of 32")
    model = onnx.load_model_from_string(source)
    graph = model.graph
    del graph.value_info[:]
    for v, channels in [(graph.input[0], 3), (graph.output[0], 1)]:
        v.CopyFrom(
            helper.make_tensor_value_info(
                v.name, TensorProto.FLOAT, [1, channels, height, width]
            )
        )
    # Infer layout once on the immutable copy. This graph is never executed.
    return onnx.shape_inference.infer_shapes(model, strict_mode=True)


def phase_kernel(graph, conv):
    # Each original 3x3 offset d splits into d = 2*q + r. Place the same
    # coefficient at (q+1) of a 2x2 kernel and select parity r within the
    # input channel. The original stride-two receptive field is unchanged.
    weight = next(w for w in graph.initializer if w.name == conv.input[1])
    source = numpy_helper.to_array(weight)
    if source.shape != (16, 3, 3, 3) or len(conv.input) != 3:
        raise ValueError("Unexpected detector input convolution")
    kernel = np.zeros((16, 12, 2, 2), np.float32)
    for c in range(3):
        for y in range(3):
            for x in range(3):
                qy, ry = divmod(y - 1, 2)
                qx, rx = divmod(x - 1, 2)
                kernel[:, 4 * c + 2 * ry + rx, 1 + qy, 1 + qx] = source[:, c, y, x]
    weight.CopyFrom(numpy_helper.from_array(kernel, "phase_kernel"))
    graph.node.append(
        helper.make_node(
            "Conv",
            ["samples", "phase_kernel", conv.input[2]],
            list(conv.output),
            name="phase_conv",
            strides=[1, 1],
            pads=[1, 1, 0, 0],
            kernel_shape=[2, 2],
            group=1,
        )
    )


def convert(source, height=HEIGHT, width=WIDTH):
    model = fixed_source(source, height, width)
    graph = model.graph
    shapes = {v.name: shape_of(v) for v in graph.value_info}
    nodes = list(graph.node)
    del graph.input[:]
    del graph.value_info[:]
    del graph.node[:]

    def parameter(name, shape, dtype=TensorProto.FLOAT):
        graph.input.append(helper.make_tensor_value_info(name, dtype, shape))

    def op(kind, inputs, name, **attrs):
        graph.node.append(helper.make_node(kind, inputs, [name], name=name, **attrs))
        return name

    # Only the packed prefix [3,h,w] of initialized storage is accessible.
    # base and dx are clamped before Gather, including for inactive phases.
    # All valid h,w are even: the last receptive field ends at h-1,w-1.
    parameter("storage", [3 * height * width])
    parameter("base", [1, 12, height // 2, 1], TensorProto.INT32)
    parameter("dx", [1, 12, 1, width // 2], TensorProto.INT32)
    parameter("rows", [1, 1, height // 2, 1])
    parameter("cols", [1, 1, 1, width // 2])
    parameter("scale", [1, 1, 1, 1])
    op("Add", ["base", "dx"], "offsets")
    op("Gather", ["storage", "offsets"], "samples", axis=0)
    phase_kernel(graph, nodes[0])
    op("Mul", ["rows", "cols"], "mask2")
    for d in (4, 8, 16, 32):
        op(
            "MaxPool",
            [f"mask{d // 2}"],
            f"mask{d}",
            kernel_shape=[2, 2],
            strides=[2, 2],
        )

    masked = {}

    def valid(name, index):
        if name not in masked:
            _, _, h, w = shapes[name]
            d = height // h
            if d not in (2, 4, 8, 16, 32) or (h * d, w * d) != (height, width):
                raise ValueError(f"Unexpected detector feature shape {shapes[name]}")
            masked[name] = op("Mul", [name, f"mask{d}"], f"valid_{index}")
        return masked[name]

    for i, node in enumerate(nodes[1:], 1):
        attrs = {a.name: helper.get_attribute_value(a) for a in node.attribute}
        if node.op_type == "MaxPool" or (
            node.op_type == "Conv" and attrs["kernel_shape"] != [1, 1]
        ):
            # A bias, residual or nonlinearity can repopulate inactive cells.
            # The only MaxPool follows ReLU, so zero cannot raise a maximum.
            node.input[0] = valid(node.input[0], i)
        elif node.op_type in ("ReduceMean", "GlobalAveragePool"):
            if node.op_type == "ReduceMean" and attrs["axes"] != [2, 3]:
                raise ValueError("Unexpected reduction axes")
            # Every resolution has the same valid fraction because both
            # original and capacity extents are integral multiples of 32.
            node.input[0] = valid(node.input[0], i)
            output = node.output[0]
            node.output[0] = f"mean_{i}"
            graph.node.append(node)
            op("Mul", [node.output[0], "scale"], output)
            continue
        elif node.op_type == "Resize":
            # Nearest asymmetric integer upscaling maps a valid prefix to
            # the same valid prefix by floor(position/scale).
            if (
                attrs["mode"] != b"nearest"
                or attrs["coordinate_transformation_mode"] != b"asymmetric"
                or attrs["nearest_mode"] != b"floor"
            ):
                raise ValueError("Unexpected detector resize policy")
        # These two 2x2, stride-2 kernels never mix adjacent cells.
        elif node.op_type == "ConvTranspose" and (
            attrs["strides"] != [2, 2]
            or attrs["kernel_shape"] != [2, 2]
            or any(attrs["pads"])
        ):
            raise ValueError("Unexpected detector upsampling kernel")
        graph.node.append(node)
    model = onnx.shape_inference.infer_shapes(model, strict_mode=True)
    onnx.checker.check_model(model, full_check=True)
    return model.SerializeToString(deterministic=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--write", action="store_true")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if args.write and (args.output is None or args.output.exists()):
        parser.error("--write requires --output NEW_DIRECTORY")
    data = convert(SOURCE.read_bytes())
    name = "tiny_det_gpu.onnx"
    if args.write:
        args.output.mkdir(parents=True, exist_ok=False)
        with (args.output / name).open("xb") as handle:
            handle.write(data)
    print(sha256(data).hexdigest(), name)


if __name__ == "__main__":
    main()
