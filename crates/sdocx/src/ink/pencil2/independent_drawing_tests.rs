use super::drawing_controls::pressure_ramp_stroke;
use super::frame_tests::native_pixels;
use super::offset_candidate;
use super::prepare_stroke;
use super::test_stroke::record_bytes;
use crate::{
    Color, InkRasterCanvas, InkRasterContext, InkRasterInverseScale, InkRasterOrigin, Point,
};

#[test]
fn drawing_a_second_stroke_updates_grain_origin_and_exported_pixels() {
    let first = pressure_ramp_stroke();
    let mut second = first.clone();
    second.points = vec![
        Point { x: 0., y: 2. },
        Point { x: 10., y: 2. },
        Point { x: 20., y: 4. },
        Point { x: 30., y: 12. },
    ];
    second.pressures = vec![0.9, 0.7, 0.5, 0.3];
    second.pen_width = 10.;
    second.color = Some(Color {
        r: 0xcc,
        g: 0x33,
        b: 0x44,
    });
    let style = &mut second.rendering.as_mut().unwrap().style;
    style.pen_size = Some(10.);
    style.color_argb = Some(0xc0cc3344);
    assert_eq!(
        record_bytes(&prepare_stroke(&second, 1.).unwrap()),
        include_bytes!("test_assets/drawing/independent-drawing/second.vbo")
    );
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
    for (stroke, translation, offset, frame) in [
        (
            &first,
            [6., 9.],
            [6., 9.],
            include_bytes!("test_assets/drawing/independent-drawing/first.zlib").as_slice(),
        ),
        (
            &second,
            [12., 12.],
            [12., 13.999_998],
            include_bytes!("test_assets/drawing/independent-drawing/second.zlib").as_slice(),
        ),
    ] {
        let mut matrix = [0.; 16];
        for i in 0..4 {
            matrix[5 * i] = 1.;
        }
        matrix[12] = translation[0];
        matrix[13] = translation[1];
        grain.set_start_point([stroke.points[0].x as f32, stroke.points[0].y as f32]);
        let computed = grain.draw(projection, matrix, [192, 192]).unwrap();
        assert_eq!(computed.map(f32::to_bits), offset.map(f32::to_bits));
        canvas
            .paint_pencil2_with_grain_offset(
                stroke,
                InkRasterInverseScale::One,
                translation,
                computed,
            )
            .unwrap();
        assert_eq!(canvas.pixels(), native_pixels(frame));
        let page = canvas.rendered_page(0).unwrap();
        let tree = resvg::usvg::Tree::from_str(&page.svg, &Default::default()).unwrap();
        let mut rendered = resvg::tiny_skia::Pixmap::new(192, 192).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut rendered.as_mut(),
        );
        assert_eq!(
            rendered.data().as_chunks::<4>().0,
            canvas.pixels(),
            "SVG after translation {translation:?}"
        );
    }
}
