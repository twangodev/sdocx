"""Verify the retained TapePen identity-screen frames."""

import base64
import hashlib
import json
from pathlib import Path
import zlib


def verify_identity_screen_frames(display: int, log_path: Path):
    here = Path(__file__).resolve().parent
    stem = f'identity-screen-{display}'
    receipt = json.loads((here / f'{stem}-receipt.json').read_text())
    assert hashlib.sha256((here / f'{stem}.py').read_bytes()).hexdigest() == receipt['wrapper_sha256']
    text = log_path.read_text()
    result, _ = json.JSONDecoder().raw_decode(text[text.index('\n{') + 1:])
    for key in ('input', 'native_hashes', 'profile'):
        assert result[key] == receipt[key]
    frame = result['mesa_frame_observations'][-1]
    bitmap = result['native_execution_evidence']['native_canvases']['caller_bitmap']['native_texture_object']
    assert bitmap['name_matches_actual_glGenTextures'] and bitmap['name_matches_actual_uploads']
    assert frame['color_attachment_object_name'] == bitmap['gl_texture_name']
    assert frame['color_attachment_object_type'] == 5890 and frame['framebuffer_status'] == 36053
    readback = frame['rgba8_readback_bound']
    assert readback['status'] == 'ok'
    raw = zlib.decompress(base64.b64decode(readback['data_base64']))
    assert hashlib.sha256(raw).hexdigest() == readback['sha256'] == receipt['frame_sha256']
    assert raw == zlib.decompress((here / f'{stem}-frame.rgba.zlib').read_bytes())

    framebuffer_row_bytes = 512 * 4
    reference_size = 256
    reference_row_bytes = reference_size * 4
    crop = b''.join(
        raw[row_start:row_start + reference_row_bytes]
        for row_start in range(0, reference_size * framebuffer_row_bytes, framebuffer_row_bytes)
    )
    original = zlib.decompress((here / 'v173-1x-frame.rgba.zlib').read_bytes())
    return receipt, raw, crop, original
