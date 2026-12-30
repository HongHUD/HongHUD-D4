"""Pack the pinned FP32 equipment recognizer for a channel-last compute pipeline.

Default invocation is read only. Only --write --output NEW_DIRECTORY writes.
"""
from argparse import ArgumentParser
from hashlib import sha256
from pathlib import Path
import numpy as np
import onnx
from onnx import numpy_helper, helper

ASSETS = Path(__file__).resolve().parents[2] / 'data/assets/ocr'
MODEL_SHA256 = '9ef676d6ed3c88256a2d92c640c44f25b0c40947e111b14b8be8f594091563e6'
DICTIONARY_LF_SHA256 = 'c5cbe34ef40c29c4df07ed012bf96569cb69a2d2a01a07027e9f13cb832bd9cd'


def export(raw, dictionary):
    dictionary = dictionary.replace(b'\r\n', b'\n')
    if sha256(raw).hexdigest() != MODEL_SHA256:
        raise ValueError('Review the new OCR graph before converting it')
    if sha256(dictionary).hexdigest() != DICTIONARY_LF_SHA256:
        raise ValueError('Review the OCR alphabet order before converting it')
    model = onnx.load_model_from_string(raw)
    onnx.checker.check_model(model)
    graph = model.graph
    params = {v.name: numpy_helper.to_array(v) for v in graph.initializer}
    chunks = []
    layers = []
    for i, layer in enumerate(graph.node):
        if layer.op_type not in ('Conv', 'MatMul'):
            continue
        w = params[layer.input[1]]
        following = graph.node[i + 1]
        if following.op_type == 'Squeeze':
            following = graph.node[i + 2]
        if following.op_type == 'BatchNormalization':
            gamma, beta, mean, variance = [params[k] for k in following.input[1:]]
            attrs = {a.name: helper.get_attribute_value(a) for a in following.attribute}
            scale = gamma / np.sqrt(variance + np.float32(attrs['epsilon']))
            w = w * scale[:, None, None, None]
            bias = beta - mean * scale
        elif following.op_type == 'Add':
            bias = params[following.input[1]].ravel()
        else:
            raise ValueError(f'Unexpected layer after {layer.name}')
        if layer.op_type == 'MatMul':
            w = w.T[:, :, None, None]
        outputs, inputs, kh, kw = w.shape
        if layer.name == 'MatMul.1':
            if outputs != len(dictionary.decode('utf-8').splitlines()) + 2 or outputs != 6906:
                raise ValueError('Expected the full CTC alphabet')
            # Unused SIMD lanes never win. The selection kernel also checks
            # the alphabet size before returning any winning index.
            w = np.pad(w, ((0, 2), (0, 0), (0, 0), (0, 0)))
            bias = np.pad(bias, (0, 2), constant_values=np.finfo(np.float32).min)
        if len(bias) % 4 or len(bias) != w.shape[0]:
            raise ValueError('Unexpected filter dimensions')
        # Bias followed by [y, x, input, output / 4, 4]. Depthwise layers
        # have one input coefficient per output channel at each position.
        chunks.extend([bias, w.transpose(2, 3, 1, 0)])
        layers.append(layer.name)
    if layers != [f'Conv.{i}' for i in range(37)] + ['MatMul.0', 'MatMul.1']:
        raise ValueError('Unexpected OCR layers')
    if not all(np.isfinite(c).all() and c.dtype == np.float32 for c in chunks):
        raise ValueError('Invalid OCR parameters')
    return b''.join(c.astype('<f4', copy=False).tobytes() for c in chunks)


def main():
    parser = ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument('--write', action='store_true')
    parser.add_argument('--output', type=Path)
    args = parser.parse_args()
    if args.write and (args.output is None or args.output.exists()):
        parser.error('--write requires --output NEW_DIRECTORY')
    data = export((ASSETS / 'tiny_rec.onnx').read_bytes(), (ASSETS / 'tiny_dict.txt').read_bytes())
    name = 'tiny_rec_gpu.bin'
    if args.write:
        args.output.mkdir(parents=True, exist_ok=False)
        with (args.output / name).open('xb') as dest:
            dest.write(data)
    print(sha256(data).hexdigest(), name, len(data))


if __name__ == '__main__':
    main()
