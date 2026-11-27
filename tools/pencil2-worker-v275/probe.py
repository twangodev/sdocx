from pathlib import Path
import sys


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
    from pencil2_worker_manager import Mode, run_probe

    run_probe(Mode.RELEASE_DISPATCH)
