use super::*;

pub(super) fn depth_grid() -> Vec<[u8; 4]> {
    (0..17)
        .flat_map(|y| (0..31).map(move |x| [(37 * x + 61 * y) as u8, 11, 229, 255]))
        .collect()
}

#[test]
fn display_scale_matches_native_bits_and_rejects_invalid_extents() {
    for ([width, height], bits) in [
        ([1920, 1080], 0x3f400000),
        ([1080, 1920], 0x3f400000),
        ([800, 600], 0x3ed55555),
        ([640, 480], 0x3eaaaaab),
        ([2560, 1440], 0x3f800000),
        ([3840, 2160], 0x3fc00000),
        ([1, 16384], 0x3a360b61),
        ([16384, 16384], 0x41360b61),
    ] {
        let depth =
            InkRasterDepthContext::from_colored_pencil_display(31, 17, width, height).unwrap();
        assert_eq!(depth.background_scale.to_bits(), bits);
    }
    for display in [[0, 1080], [1920, 0], [16_385, 1080], [1920, 16_385]] {
        assert!(matches!(
            InkRasterDepthContext::from_colored_pencil_display(31, 17, display[0], display[1]),
            Err(InkRasterError::InvalidContext)
        ));
    }
    assert!(matches!(
        InkRasterDepthContext::from_colored_pencil_display(0, 17, 1920, 1080),
        Err(InkRasterError::InvalidDepthMap)
    ));
}

#[test]
fn display_depth_preserves_the_native_grid_phase() {
    let ctx = canvas_context(InkRasterOrigin::BottomLeft, 1);
    let mut canvas = InkRasterCanvas::new(ctx, [255; 4]).unwrap();
    let stroke = pressure_ramp(8., 0x8044aaee);
    let depth = InkRasterDepthContext::from_colored_pencil_display(31, 17, 800, 600).unwrap();
    let profile = InkRasterProfile::ColoredPencilV4Host {
        pen_data_width: 800,
        pen_data_height: 600,
    };
    let grid = depth_grid();
    canvas
        .paint_with_depth_map(&stroke, profile, depth, &grid)
        .unwrap();
    assert_native_frame(
        &canvas,
        "5881f81ba15c38507e866c5e170597a7a656522d2e6032c37f514c99cf0b04b1",
    );
    let mut fixed = InkRasterCanvas::new(ctx, [255; 4]).unwrap();
    fixed
        .paint_with_depth_map(
            &stroke,
            profile,
            InkRasterDepthContext {
                background_scale: 0.75,
                ..depth
            },
            &grid,
        )
        .unwrap();
    assert_ne!(canvas.pixels(), fixed.pixels());
    #[cfg(feature = "pdf")]
    assert_svg_pixels(&canvas);
}
