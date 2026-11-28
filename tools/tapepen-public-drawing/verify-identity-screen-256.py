#!/usr/bin/env python3
"""Verify the identity-matrix display intervention and its retained native frame."""
from pathlib import Path
import sys
import zlib

from identity_screen_frames import verify_identity_screen_frames

here = Path(__file__).resolve().parent
receipt, raw, crop, original = verify_identity_screen_frames(256, Path(sys.argv[1]))
assert receipt['crop_vs_v173_1x_exact'] and crop == original
other = zlib.decompress((here / 'identity-screen-512-frame.rgba.zlib').read_bytes())
diff = [abs(a - b) for a, b in zip(raw, other, strict=True)]
assert sum(diff) == receipt['against_identity_512_display']['absolute_rgba_error']
assert sum(v != 0 for v in diff) == receipt['against_identity_512_display']['different_channels']
assert max(diff) == receipt['against_identity_512_display']['maximum_channel_error']
print('verified fixed-bitmap native display intervention and frame difference')
