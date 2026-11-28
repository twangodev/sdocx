#!/usr/bin/env python3
"""Replay the extended native transitions against their retained records."""
from replay_cases import verify_replay_cases

checked = verify_replay_cases('trace.py', 'montblanc-extended-transition-trace.json')
print(f'verified {checked} extended native transition traces')
