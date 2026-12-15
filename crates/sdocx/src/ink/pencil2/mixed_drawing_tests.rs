use super::drawing_controls::pressure_ramp_stroke;
use super::frame_tests::native_pixels;
use super::independent_drawing_tests::independent_second_stroke;
use crate::{
    InkRasterCanvas, InkRasterContext, InkRasterInverseScale, InkRasterOrigin,
    Pencil2V14HostGrainState, Stroke,
};

#[track_caller]
fn paint_and_assert_native_frame(
    canvas: &mut InkRasterCanvas,
    grain: &mut Pencil2V14HostGrainState,
    stroke: &Stroke,
    translation: [f32; 2],
    offset: [f32; 2],
    frame: &[u8],
) {
    let projection = [
        0x3c2aaaab, 0, 0, 0, 0, 0x3c2aaaab, 0, 0, 0, 0, 0xb8000100, 0, 0xbf800000, 0xbf800000,
        0x80000000, 0x3f800000,
    ]
    .map(f32::from_bits);
    let [x, y] = translation;
    let matrix = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., x, y, 0., 1.];
    let computed = grain.draw(projection, matrix, [192, 192]).unwrap();
    assert_eq!(computed.map(f32::to_bits), offset.map(f32::to_bits));
    canvas
        .paint_pencil2_with_grain_offset(stroke, InkRasterInverseScale::One, translation, computed)
        .unwrap();
    assert_eq!(canvas.pixels(), native_pixels(frame));
}

#[test]
fn cached_and_updated_grain_origins_match_native_drawing_frames() {
    let first = pressure_ramp_stroke();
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
    let mut grain = Pencil2V14HostGrainState::default();
    grain.set_start_point([first.points[0].x as f32, first.points[0].y as f32]);
    paint_and_assert_native_frame(
        &mut canvas,
        &mut grain,
        &first,
        [6., 9.],
        [6., 9.],
        include_bytes!("test_assets/drawing/independent-drawing/first.zlib"),
    );

    let mut redraw =
        InkRasterCanvas::from_pixels(canvas.context(), canvas.pixels().to_vec()).unwrap();
    paint_and_assert_native_frame(
        &mut redraw,
        &mut grain,
        &first,
        [12., 12.],
        [6., 9.],
        include_bytes!("test_assets/drawing/mixed-drawing/second.zlib"),
    );

    let second = independent_second_stroke();
    grain.set_start_point([second.points[0].x as f32, second.points[0].y as f32]);
    paint_and_assert_native_frame(
        &mut canvas,
        &mut grain,
        &second,
        [12., 12.],
        [12., 13.999_998],
        include_bytes!("test_assets/drawing/independent-drawing/second.zlib"),
    );

    let page = canvas.rendered_page(0).unwrap();
    let tree = resvg::usvg::Tree::from_str(&page.svg, &Default::default()).unwrap();
    let mut rendered = resvg::tiny_skia::Pixmap::new(192, 192).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut rendered.as_mut(),
    );
    assert_eq!(rendered.data(), canvas.pixels().as_flattened());
}
