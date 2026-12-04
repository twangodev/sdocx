"""Verify a fresh capture against the retained native evidence."""

from pathlib import Path
import sys


if __name__ == "__main__":
    here = Path(__file__).resolve().parent
    sys.path.insert(0, str(here.parent))
    from crayon2_native_evidence import verify_grid_capture

    verify_grid_capture(
        here,
        Path(sys.argv[1]),
        here.parent / "crayon2-document-holdout/vector.bin",
    )
