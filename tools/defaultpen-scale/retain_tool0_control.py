"""Retain the common receipt format for DefaultPen tool-0 path controls."""

import argparse
import base64
import hashlib
import json
import struct
import zlib
from pathlib import Path


def retain_control(control):
    parser = argparse.ArgumentParser()
    parser.add_argument('capture', type=Path)
    args = parser.parse_args()

    cases = {}
    for scale in (1, 2, 4):
        capture = json.loads((args.capture / f'tool0-{scale}.json').read_text())
        native = next(iter(capture['cases'].values()))
        rgba = base64.b64decode(native['rgba_base64'], validate=True)
        stream = bytes.fromhex(native['native_stream_hex'])
        assert hashlib.sha256(rgba).hexdigest() == native['readback_sha256']
        stream_sha256 = hashlib.sha256(stream).hexdigest()
        assert (
            stream_sha256
            == native['native_stream_sha256']
            == native['native_drawing_phase_stream_sha256']
        )
        assert native['gl_error'] == 0 and len(stream) == native['instance_count'] * 12
        assert len(native['uniform_color_values']) == len(native['uniform_matrix_values']) == 1
        color = [
            struct.pack('<f', float.fromhex(value)).hex()
            for value in native['uniform_color_values'][0]
        ]
        projection = [float.fromhex(value) for value in native['uniform_matrix_values'][0]]
        assert color == ['cdcc4c3e', 'cdcccc3e', '9a99193f', '0000803f']

        cases[f'tool0-{scale}x'] = {
            'native_uniform_color_f32_bits': color,
            'projection': projection,
            'paint_argb': 'ff336699',
            'input': capture['sources']['caller_input'],
            'native_libraries': capture['sources']['caller_loaded_dsos'],
            'framebuffer': native['framebuffer'],
            'native_stream_sha256': native['native_stream_sha256'],
            'instance_count': native['instance_count'],
            'rgba_sha256': native['readback_sha256'],
            'rgba_zlib_base64': base64.b64encode(zlib.compress(rgba, 9)).decode(),
            'gl_error': native['gl_error'],
            'renderer': native['host_renderer'],
            'native_route': native['native_route'],
            'native_stream_hex': native['native_stream_hex'],
        }

    receipt = {
        'schema': f'defaultpen-tool0-{control}-native-control-v1',
        'scope': 'Synthetic native Model/Drawing with explicit host vector bridge and Mesa RGBA8; not serialized-note or device parity.',
        'cases': cases,
    }
    print(json.dumps(receipt, indent=2))
