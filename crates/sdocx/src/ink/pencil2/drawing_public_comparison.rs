use super::drawing_controls::pressure_ramp_stroke;
use super::frame_tests::native_pixels;
use crate::{InkRasterCanvas, InkRasterContext, InkRasterInverseScale, InkRasterOrigin};

fn assert_native_translation(
    translation: [f32; 2],
    offset: [f32; 2],
    frame: &[u8],
    origin: InkRasterOrigin,
    scale: u32,
) {
    let stroke = pressure_ramp_stroke();
    let context = InkRasterContext {
        width: 192,
        height: 192,
        pixels_per_unit: scale,
        origin,
    };
    let mut legacy = InkRasterCanvas::new(context, [0; 4]).unwrap();
    legacy
        .paint_pencil2_translated(&stroke, InkRasterInverseScale::One, translation)
        .unwrap();
    let mut zero = InkRasterCanvas::new(context, [0; 4]).unwrap();
    zero.paint_pencil2_with_grain_offset(
        &stroke,
        InkRasterInverseScale::One,
        translation,
        [0., 0.],
    )
    .unwrap();
    assert_eq!(legacy.pixels(), zero.pixels());
    let mut canvas = InkRasterCanvas::new(context, [0; 4]).unwrap();
    canvas
        .paint_pencil2_with_grain_offset(&stroke, InkRasterInverseScale::One, translation, offset)
        .unwrap();
    let native = native_pixels(frame);
    let mut differences = 0;
    for (&actual, &expected) in canvas
        .pixels()
        .as_flattened()
        .iter()
        .zip(native.as_flattened())
    {
        if actual != expected {
            assert_eq!(actual.abs_diff(expected), 1, "{origin:?} scale {scale}");
            differences += 1;
        }
    }
    assert!(
        differences <= usize::from(origin == InkRasterOrigin::TopLeft && scale == 1),
        "{origin:?} scale {scale}: {differences} channel differences"
    );
}

#[test]
fn translated_canvas_matches_native_grain_alignment() {
    assert_native_translation(
        [32., 32.],
        [f32::from_bits(32f32.to_bits() + 1); 2],
        include_bytes!(
            "test_assets/drawing/public-replay/drawing-native-target-translated.rgba.zlib"
        ),
        InkRasterOrigin::BottomLeft,
        1,
    );
}

#[test]
fn drawing_origins_and_scales_match_native_pixels() {
    for (origin, scale, offset, frame) in [
        (
            InkRasterOrigin::BottomLeft,
            1,
            [6., 9.],
            &include_bytes!("test_assets/drawing/origin-offset/bottom-1.zlib")[..],
        ),
        (
            InkRasterOrigin::TopLeft,
            1,
            [6., 151.],
            &include_bytes!("test_assets/drawing/origin-offset/top-1.zlib")[..],
        ),
        (
            InkRasterOrigin::BottomLeft,
            2,
            [6., 9.],
            &include_bytes!("test_assets/drawing/origin-offset/bottom-2.zlib")[..],
        ),
        (
            InkRasterOrigin::TopLeft,
            2,
            [6., 151.],
            &include_bytes!("test_assets/drawing/origin-offset/top-2.zlib")[..],
        ),
    ] {
        assert_native_translation(
            [
                6.,
                if origin == InkRasterOrigin::TopLeft {
                    -41.
                } else {
                    9.
                },
            ],
            offset,
            frame,
            origin,
            scale,
        );
    }
}
