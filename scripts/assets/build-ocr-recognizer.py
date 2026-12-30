"""Build equipment OCR recognizers for DirectML from the shipped CPU model.

Requires onnx (verified with 1.24.0). By default, verify the graphs and print
their digests only. Use --write --output NEW_DIRECTORY to create a new set.
"""

import argparse
from hashlib import sha256
from pathlib import Path

import onnx
from onnx import TensorProto, helper

ASSETS = Path(__file__).resolve().parents[2] / "data/assets/ocr"
MODEL_SHA256 = "9ef676d6ed3c88256a2d92c640c44f25b0c40947e111b14b8be8f594091563e6"
DICTIONARY_LF_SHA256 = "c5cbe34ef40c29c4df07ed012bf96569cb69a2d2a01a07027e9f13cb832bd9cd"
MAX_BATCH = 6
MIN_STRIDE = 320
CAPACITIES = (MIN_STRIDE, 768, 1280)


def load_source():
    source = (ASSETS / "tiny_rec.onnx").read_bytes()
    # Git can check out the dictionary with CRLF. Rust reads it with lines().
    dictionary = (ASSETS / "tiny_dict.txt").read_bytes().replace(b"\r\n", b"\n")
    if sha256(source).hexdigest() != MODEL_SHA256:
        raise ValueError("Review the new recognizer graph before converting it")
    if sha256(dictionary).hexdigest() != DICTIONARY_LF_SHA256:
        raise ValueError("Review the OCR dictionary and class order")
    model = onnx.load_model_from_string(source)
    onnx.checker.check_model(model)
    classes = model.graph.output[0].type.tensor_type.shape.dim[2].dim_value
    if classes != len(dictionary.decode("utf-8").splitlines()) + 2:
        raise ValueError("Expected dictionary entries plus blank and space")
    return source


def mask_features(graph, capacity):
    """Keep the original input and exact stride through Conv.0 and GELU.

    Let w2=ceil(stride/2), w4=ceil(stride/4), w8=floor(w4/2). The caller
    supplies prefix masks of those lengths and in-bounds Gather indices
    min(i, w2-1) and min(i, batch-1). No layer mixes batch elements.
    Only the original n rows and first w8 time steps are decoded. A larger
    stride stays on the original model rather than being truncated.
    """
    def parameter(name, shape, dtype=TensorProto.FLOAT):
        graph.input.append(helper.make_tensor_value_info(name, dtype, shape))

    def operation(op, inputs, output, **attributes):
        graph.node.append(helper.make_node(op, inputs, [output], name=output, **attributes))
        return output

    for divisor in (2, 4, 8):
        parameter(f"mask{divisor}", [1, 1, 1, capacity // divisor])
    parameter("scale", [1, 1, 1, 1])
    parameter("widx", [capacity // 2], TensorProto.INT32)
    parameter("nidx", [MAX_BATCH], TensorProto.INT32)

    nodes = list(graph.node)
    del graph.node[:]
    pooled = False
    for i, node in enumerate(nodes):
        attrs = {a.name: helper.get_attribute_value(a) for a in node.attribute}
        if node.name == "Conv.1":
            # Expand only intermediate features. The first two convolutions
            # use stride 2 and symmetric padding. Mask before the second one.
            wide = operation("Gather", [node.input[0], "widx"], "gather_w", axis=3)
            full = operation("Gather", [wide, "nidx"], "gather_n", axis=0)
            node.input[0] = operation("Mul", [full, "mask2"], "zero_extra_features")
        elif node.op_type == "Conv" and node.name != "Conv.0" and attrs["kernel_shape"][1] > 1:
            # Biases and residuals may make invalid columns nonzero again.
            # Restore the exact right boundary before each spatial kernel.
            mask = "mask8" if pooled else "mask4"
            node.input[0] = operation("Mul", [node.input[0], mask], f"mask_dw_{i}")
        elif node.op_type == "ReduceMean":
            # All three channel gates average over H and W. Exclude inactive
            # columns and restore the denominator with scale=(capacity/4)/w4.
            if pooled or attrs["axes"] != [2, 3]:
                raise ValueError("Unexpected OCR reduction axes")
            node.input[0] = operation("Mul", [node.input[0], "mask4"], f"mask_mean_{i}")
            output = node.output[0]
            node.output[0] = f"wide_mean_{i}"
            graph.node.append(node)
            operation("Mul", [node.output[0], "scale"], output)
            continue
        elif node.op_type == "AveragePool":
            # Width 2, stride 2, no padding. Every retained time step has
            # both columns in range. The next 1x5 convolution uses mask8.
            pooled = True
        graph.node.append(node)


def convert(source, capacity):
    model = onnx.load_model_from_string(source)
    graph = model.graph
    del graph.value_info[:]  # Regenerate intermediate shapes for this graph.
    if capacity == MIN_STRIDE:
        # Only the exact [6,3,48,320] shape uses this specialization.
        dims = graph.input[0].type.tensor_type.shape.dim
        dims[0].dim_value = MAX_BATCH
        dims[3].dim_value = MIN_STRIDE
    else:
        mask_features(graph, capacity)

    # Keep the original Softmax. Opset 11 ArgMax selects the first maximum
    # on a tie, matching the CPU decoder. CTC collapse stays in Rust.
    scores = graph.output[0].name
    graph.node.append(helper.make_node(
        "ArgMax", [scores], ["selected"], name="OCRArgMax", axis=2, keepdims=0,
    ))
    graph.node.append(helper.make_node(
        "Cast", ["selected"], ["tokens"], name="OCRTokenIds", to=TensorProto.INT32,
    ))
    graph.output[0].CopyFrom(helper.make_tensor_value_info(
        "tokens", TensorProto.INT32, [MAX_BATCH, capacity // 8],
    ))
    model = onnx.shape_inference.infer_shapes(model, strict_mode=True)
    onnx.checker.check_model(model, full_check=True)
    return model.SerializeToString(deterministic=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--output", type=Path, help="New directory for the three ONNX files")
    parser.add_argument("--write", action="store_true")
    args = parser.parse_args()
    if args.write and args.output is None:
        parser.error("--write requires --output NEW_DIRECTORY")
    if args.write and args.output.exists():
        parser.error("Choose a new output directory to keep existing files intact")
    source = load_source()
    files = {f"tiny_rec_{cap}.onnx": convert(source, cap) for cap in CAPACITIES}
    if args.write:
        args.output.mkdir(parents=True, exist_ok=False)
    for name, data in files.items():
        if args.write:
            with (args.output / name).open("xb") as file:
                file.write(data)
        print(sha256(data).hexdigest(), name)


if __name__ == "__main__":
    main()
