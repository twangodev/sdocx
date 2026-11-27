"""Verify a fresh native capture against the retained holdout evidence."""

from pathlib import Path
import sys


if __name__ == "__main__":
    here = Path(__file__).resolve().parent
    sys.path.insert(0, str(here.parent))
    from crayon2_native_evidence import verify_document_capture

    verify_document_capture(
        here,
        Path(sys.argv[1]),
        here.parent / "crayon2-document-holdout/vector.bin",
        translated=True,
    )
