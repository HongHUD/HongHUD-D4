"""Reorder unmodified tiny_det FP32 coefficients for the D3D11 kernels.

Default invocation is read only. Only --write --output NEW_DIRECTORY writes.
"""

import argparse
from hashlib import sha256
from pathlib import Path

import numpy as np
import onnx
from onnx import helper, numpy_helper

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / 'data/assets/ocr/tiny_det.onnx'
SOURCE_HASH = '193bab7a04fca699a6c82e6abb5b81bdb28177f0abd4062552b04908dafb19f8'


def export(source):
    if sha256(source).hexdigest() != SOURCE_HASH:
        raise ValueError('Review the changed detector graph before converting it')
    graph = onnx.load_model_from_string(source).graph
    params = {tensor.name: numpy_helper.to_array(tensor) for tensor in graph.initializer}
    offsets = [0] * len(graph.node)
    packed = bytearray()

    def emit(values):
        if values.size % 4 or values.dtype != np.float32 or not np.isfinite(values).all():
            raise ValueError('Expected finite FP32 groups of four')
        packed.extend(values.astype('<f4', copy=False).tobytes())

    for i, node in enumerate(graph.node):
        if node.op_type not in ('Conv', 'ConvTranspose'):
            continue
        offsets[i] = len(packed) // 16
        kernel = params[node.input[1]]
        if node.op_type == 'ConvTranspose':
            bias = params[graph.node[i + 1].input[1]].reshape(-1)
            if i == 236 and kernel.shape == (16, 16, 2, 2):
                emit(bias)
                emit(kernel.reshape(16, 4, 4, 2, 2).transpose(3, 4, 1, 0, 2))
            elif i == 239 and kernel.shape == (16, 1, 2, 2):
                emit(np.repeat(bias, 4))
                emit(kernel)
            else:
                raise ValueError('Unexpected upsampling layer')
            continue
        oc, ic, kh, kw = kernel.shape
        attrs = {a.name: helper.get_attribute_value(a) for a in node.attribute}
        groups = attrs.get('group', 1)
        if groups != 1 and (groups != oc or ic != 1):
            raise ValueError('Expected a dense or a depthwise convolution')
        bias = params[node.input[2]] if len(node.input) == 3 else np.zeros(oc, np.float32)
        emit(bias)
        # Output channels are stored in four-wide vectors. Within each
        # spatial kernel position keep the original input-channel order.
        emit(kernel.reshape(oc // 4, 4, ic, kh, kw).transpose(0, 3, 4, 2, 1))
    return bytes(packed), offsets


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument('--write', action='store_true')
    parser.add_argument('--output', type=Path)
    args = parser.parse_args()
    if args.write and (args.output is None or args.output.exists()):
        parser.error('--write requires --output NEW_DIRECTORY')
    packed, _ = export(SOURCE.read_bytes())
    name = 'tiny_det_gpu.bin'
    if args.write:
        args.output.mkdir(parents=True, exist_ok=False)
        with (args.output / name).open('xb') as handle:
            handle.write(packed)
    print(sha256(packed).hexdigest(), name, len(packed))


if __name__ == '__main__':
    main()
