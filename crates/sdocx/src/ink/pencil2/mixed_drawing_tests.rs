use super::drawing_controls::pressure_ramp_stroke;
use super::frame_tests::native_pixels;
use super::offset_candidate;
use crate::{InkRasterCanvas, InkRasterContext, InkRasterInverseScale, InkRasterOrigin};

#[test]
fn redrawing_the_same_stroke_reuses_its_cached_grain_origin() {
    let stroke = pressure_ramp_stroke();
    let mut canvas = InkRasterCanvas::new(
        InkRasterContext {
            width: 192,
            height: 192,
            pixels_per_unit: 1,
            origin: InkRasterOrigin::BottomLeft,
        },
        [64, 128, 191, 255],
    )
    .unwrap();
    let projection = [
        0x3c2aaaab, 0, 0, 0, 0, 0x3c2aaaab, 0, 0, 0, 0, 0xb8000100, 0, 0xbf800000, 0xbf800000,
        0x80000000, 0x3f800000,
    ]
    .map(f32::from_bits);
    let mut grain = offset_candidate::Pencil2V14HostGrainState::default();
    for (translation, offset, frame) in [
        (
            [6., 9.],
            [6., 9.],
            include_bytes!("test_assets/drawing/independent-drawing/first.zlib").as_slice(),
        ),
        (
            [12., 12.],
            [6., 9.],
            include_bytes!("test_assets/drawing/mixed-drawing/second.zlib").as_slice(),
        ),
    ] {
        let mut matrix = [0.; 16];
        for i in 0..4 {
            matrix[5 * i] = 1.;
        }
        matrix[12] = translation[0];
        matrix[13] = translation[1];
        if translation == [6., 9.] {
            grain.set_start_point([stroke.points[0].x as f32, stroke.points[0].y as f32]);
        }
        let computed = grain.draw(projection, matrix, [192, 192]).unwrap();
        assert_eq!(computed.map(f32::to_bits), offset.map(f32::to_bits));
        canvas
            .paint_pencil2_with_grain_offset(
                &stroke,
                InkRasterInverseScale::One,
                translation,
                computed,
            )
            .unwrap();
        assert_eq!(canvas.pixels(), native_pixels(frame));
    }
}
