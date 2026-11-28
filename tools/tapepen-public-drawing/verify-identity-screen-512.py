#!/usr/bin/env python3
"""Verify the identity-matrix display intervention and its retained native frame."""
from pathlib import Path
import sys

from identity_screen_frames import verify_identity_screen_frames

receipt, _, crop, original = verify_identity_screen_frames(512, Path(sys.argv[1]))
diff = [abs(a - b) for a, b in zip(crop, original, strict=True)]
assert sum(diff) == receipt['crop_vs_v173_1x']['absolute_rgba_error']
assert sum(v != 0 for v in diff) == receipt['crop_vs_v173_1x']['different_channels']
print('verified identity-matrix native input, framebuffer, frame and cropped difference')
