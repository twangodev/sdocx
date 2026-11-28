from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import subprocess


def verify_replay_cases(capture_name, receipt_name):
    capture = Path(__file__).resolve().with_name(capture_name)
    root = capture.parents[3]
    receipt = json.loads((root / 'conformance' / receipt_name).read_text())
    if hashlib.sha256(capture.read_bytes()).hexdigest() != receipt['capture_script_sha256']:
        raise SystemExit('capture script hash mismatch')

    def verify_case(item):
        name, case = item
        env = os.environ.copy()
        env['PYTHONPATH'] = str(root / 'scratch/apk-analysis-runtime/python')
        env['MB_CASE'] = json.dumps(case['input'])
        run = subprocess.run(
            ['python3', str(capture)], cwd=root, env=env, text=True, capture_output=True, check=True
        )
        if json.loads(run.stdout.splitlines()[-1]) != case['result']:
            raise RuntimeError(f'{name}: native stream mismatch')

    with ThreadPoolExecutor(max_workers=3) as pool:
        return len(list(pool.map(verify_case, receipt['cases'].items())))
