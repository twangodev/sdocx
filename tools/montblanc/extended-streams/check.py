#!/usr/bin/env python3
"""Replay the extended synthetic native streams against their retained records."""
from replay_cases import verify_replay_cases

checked = verify_replay_cases('capture.py', 'montblanc-extended-native-streams.json')
print(f'verified {checked} extended native streams')
