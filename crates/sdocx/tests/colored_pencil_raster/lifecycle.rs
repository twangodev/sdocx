use super::*;

#[test]
fn replacing_depth_maps_between_strokes_preserves_native_compositing() {
    let ctx = canvas_context(InkRasterOrigin::TopLeft, 1);
    let mut canvas = InkRasterCanvas::new(ctx, [255; 4]).unwrap();
    let grid = display::depth_grid();
    let dark = [[0, 77, 199, 255]];
    for (size, argb, use_grid, expected) in [
        (
            8.,
            0x8044aaee,
            true,
            "e834f90bce3021569aa958974782a562f9f02cd721cdd62b4a8c20f9f5acab9b",
        ),
        (
            16.,
            0x80c04020,
            true,
            "d998459856f1c4c8ee36641f5fac00a50c631d93f69bc916bf5ae6a9d508482c",
        ),
        (
            8.,
            0x8044aaee,
            true,
            "98ffb80f53ad6f6040862fa94914684430a18334ddcaa7b289652f5f8f119820",
        ),
        (
            16.,
            0x80c04020,
            true,
            "67caba0d05d3a550f8303e40f2d56607b1775707fc9a8f9579c36a5a40fa3715",
        ),
        (
            8.,
            0x8044aaee,
            true,
            "0e8176336337fda1ec79e3d43fa261efee7c9f5981d46aa1791d2c65782890a4",
        ),
        (
            16.,
            0x80c04020,
            false,
            "0e8176336337fda1ec79e3d43fa261efee7c9f5981d46aa1791d2c65782890a4",
        ),
        (
            8.,
            0x8044aaee,
            false,
            "0e8176336337fda1ec79e3d43fa261efee7c9f5981d46aa1791d2c65782890a4",
        ),
        (
            8.,
            0xff44aaee,
            true,
            "e5e00d1b286d1ade98e5b3895b036fc0b7b3e2d7572c090326ba7ce0ede048c4",
        ),
    ] {
        let (w, h, pixels) = if use_grid {
            (31, 17, grid.as_slice())
        } else {
            (1, 1, dark.as_slice())
        };
        let depth = InkRasterDepthContext::from_colored_pencil_display(w, h, 1920, 1080).unwrap();
        canvas
            .paint_with_depth_map(&pressure_ramp(size, argb), profile(), depth, pixels)
            .unwrap();
        assert_native_frame(&canvas, expected);
        #[cfg(feature = "pdf")]
        assert_svg_pixels(&canvas);
    }
}

#[test]
fn ordered_pencil_backdrops_remain_distinct_after_depth_mapped_paint() {
    let grid = display::depth_grid();
    let depth = InkRasterDepthContext::from_colored_pencil_display(31, 17, 1920, 1080).unwrap();
    for (prior_png, expected_frames) in [
        (
            include_bytes!("../fixtures/native/itest_pens/mixed-pencil-prior.png").as_slice(),
            [
                "c3d44af6431bcca10ae5241c3e8b1181565c41f3572afd9bf0ed5cd9e8bf8bb8",
                "7891f2d9836c809d8bc3b09c361ad04a2c24ec68c9a85978b1c54306ffe076d4",
                "af8dd0ec00c1cf27838c6401c6bd31e8ff61f16a2cb9c220ab5f2824c467ae1c",
            ],
        ),
        (
            include_bytes!("../fixtures/native/itest_pens/reversed-pencil-prior.png").as_slice(),
            [
                "abef16c3f81aad9d7668a4901e09b665971de227985e4ea513f112f4b1306de8",
                "551b86b40b26bad126315969862ceac7ef037f0d7c82c8424bd1068a8f48d80e",
                "a1ab0e0323e09d1754f22c6bbf7296e90853345774a0b328b824e2934526ed97",
            ],
        ),
    ] {
        let prior = resvg::tiny_skia::Pixmap::decode_png(prior_png).unwrap();
        let mut canvas = InkRasterCanvas::from_pixels(
            canvas_context(InkRasterOrigin::TopLeft, 1),
            prior.data().as_chunks::<4>().0.to_vec(),
        )
        .unwrap();
        for ((size, argb), expected) in [(8., 0x8044aaee), (16., 0x80c04020), (8., 0x8044aaee)]
            .into_iter()
            .zip(expected_frames)
        {
            canvas
                .paint_with_depth_map(&pressure_ramp(size, argb), profile(), depth, &grid)
                .unwrap();
            assert_native_frame(&canvas, expected);
        }
        #[cfg(feature = "pdf")]
        assert_svg_pixels(&canvas);
    }
}
