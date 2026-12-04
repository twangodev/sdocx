use super::device_raster::{Context, render};
use super::frame_tests::native_frame_hash;
use super::mixed_rgb_tests::mixed_records;

fn page_context() -> Context {
    Context {
        scale: 2.,
        y_up: false,
        ..Context::default()
    }
}

#[test]
fn clipped_stamps_match_expanded_viewport_and_period_shifted_native_frames() {
    let records = mixed_records();
    // The zero-translation reference used an expanded viewport during native capture.
    for (translation_y, native_sha256) in [
        (
            0.,
            "670f06d4acbdc82bef97d1b2b614888b484afc96e778a5444ad890bb980b4edd",
        ),
        (
            -150.,
            "d2a6e115d209f00cf1a5eaeec4e5143050c9a0a40952288e55cb1cb105d99b09",
        ),
    ] {
        let context = Context {
            translation: [0., translation_y],
            ..page_context()
        };
        let image = render(&records, context).unwrap();
        assert_eq!(
            native_frame_hash(&image),
            native_sha256,
            "dy={translation_y}"
        );
    }
}

#[test]
fn overlapping_stamp_prefixes_match_native_edge_pixels() {
    let records = mixed_records();
    // Bottom-origin readback at y=190. Each pair brackets a colored stamp
    // over a nontransparent destination in the original native pipeline.
    for (count, x, expected) in [
        (15, 11, [3, 1, 0, 47]),
        (16, 11, [4, 2, 2, 49]),
        (30, 23, [2, 1, 0, 20]),
        (31, 23, [2, 1, 1, 21]),
    ] {
        let pixels = render(&records[..count], page_context()).unwrap();
        assert_eq!(pixels[192 + x], expected, "prefix={count}, x={x}");
    }
}
