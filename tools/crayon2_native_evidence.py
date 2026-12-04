"""Check a Crayon2 capture against its retained receipt and binary evidence."""

import base64
import hashlib
import json
from pathlib import Path
import zlib


def read_receipt_and_capture(case_directory: Path, capture_path: Path) -> tuple[dict, dict]:
    receipt = json.loads((case_directory / "receipt.json").read_text())
    capture = json.loads(capture_path.read_text())
    return receipt, capture


def verify_retained_artifacts(
    case_directory: Path,
    vector_path: Path,
    receipt: dict,
    paint: dict,
    *,
    vector_evidence: dict,
) -> None:
    vector = bytes.fromhex(paint["native_vector_hex"])
    frame = zlib.decompress(base64.b64decode(paint["readback"]["rgba8_zlib_base64"]))
    # Resolve assertion-only receipt fields inside the assertion for legacy -O runs.
    assert (
        hashlib.sha256(vector).hexdigest()
        == paint["native_vector_sha256"]
        == vector_evidence["native_vector_sha256"]
    )
    assert (
        hashlib.sha256(frame).hexdigest()
        == paint["readback"]["sha256"]
        == receipt["native_frame_sha256"]
    )
    assert vector == vector_path.read_bytes()
    assert frame == zlib.decompress((case_directory / "frame.rgba.zlib").read_bytes())
    assert (
        hashlib.sha256((case_directory / "capture.py").read_bytes()).hexdigest()
        == receipt["capture_script_sha256"]
    )


def verify_document_capture(
    case_directory: Path,
    capture_path: Path,
    vector_path: Path,
    *,
    translated: bool = False,
) -> None:
    receipt, capture = read_receipt_and_capture(case_directory, capture_path)
    paint = capture["paint"]
    evidence = receipt["native_evidence"]
    assert capture["source_capture"]["source_input"] == receipt["source"]
    assert paint["target_size"] == receipt["target_size"]
    assert paint["view_translation"] == receipt["view_translation"]
    if translated:
        assert [
            call for call in paint["paint_gl_calls"] if call["call"] == "glUniformMatrix4fv"
        ] == receipt["clip_matrix"]
        assert [
            call for call in paint["paint_gl_calls"] if call["call"] == "glUniform2fv"
        ] == receipt["texture_uniforms"]
    assert paint["observed_color_uniform_calls"] == evidence["color_uniform"]
    assert [
        call for call in paint["paint_gl_calls"]
        if call["call"] == "glUniform2fv" and call["location"] == 6
    ] == evidence["scale_uniform"]
    assert paint["texture_allocations"][:2] == evidence["texture_allocations"]
    assert paint["native_blend_calls"] == evidence["blend_calls"]
    assert paint["draw_calls"] == evidence["draw_calls"]
    assert paint["gl_errors_final"] == evidence["gl_errors_final"] == 0
    assert paint["target_initial_background"] == evidence["background"]
    verify_retained_artifacts(
        case_directory, vector_path, receipt, paint, vector_evidence=receipt
    )
    print(
        "native capture matches retained source, vector, frame, uniforms, textures, "
        "blend and draw evidence"
    )


def verify_grid_capture(
    case_directory: Path, capture_path: Path, vector_path: Path
) -> None:
    receipt, capture = read_receipt_and_capture(case_directory, capture_path)
    paint = capture["paint"]
    assert capture["source_capture"]["source_input"] == receipt["source"]
    evidence = receipt["native_evidence"]
    for key, value in evidence.items():
        assert paint[key] == value, key
    assert [
        call for call in paint["paint_gl_calls"]
        if call["call"] in ("glUniform2fv", "glUniformMatrix4fv")
    ] == receipt["uniform_calls"]
    assert paint["gl_errors_final"] == 0
    verify_retained_artifacts(
        case_directory, vector_path, receipt, paint, vector_evidence=evidence
    )
    print("native source, frame, vector, uniforms, texture allocations, blend and draw match")
