#![cfg(all(feature = "render", feature = "serde"))]

#[path = "helpers/pencil2_stroke.rs"]
mod pencil2_stroke;

use pencil2_stroke::{canvas_context as context, stroke};
use sdocx::{
    InkRasterCanvas, InkRasterContext, InkRasterError, InkRasterInverseScale, InkRasterOrigin,
    InkRasterProfile,
};
use sha2::{Digest, Sha256};

fn profile(inverse_scale: InkRasterInverseScale) -> InkRasterProfile {
    InkRasterProfile::Pencil2V14 { inverse_scale }
}

#[test]
fn pencil2_translation_bounds_and_zero_preserve_canvas_contract() {
    let stroke = stroke("pressure_ramp", 0xff000000);
    for origin in [InkRasterOrigin::TopLeft, InkRasterOrigin::BottomLeft] {
        for scale in [1, 2] {
            let prior: Vec<_> = (0..192 * 192)
                .map(|i| {
                    let v = (i % 256) as u8;
                    [v, v / 2, 0, 255]
                })
                .collect();
            let mut ordinary =
                InkRasterCanvas::from_pixels(context(origin, scale), prior.clone()).unwrap();
            let mut translated =
                InkRasterCanvas::from_pixels(context(origin, scale), prior.clone()).unwrap();
            ordinary
                .paint(&stroke, profile(InkRasterInverseScale::One))
                .unwrap();
            for invalid in [
                [f32::INFINITY, 0.],
                [0., f32::NAN],
                [16_385., 0.],
                [0., -16_385.],
            ] {
                assert!(matches!(
                    translated.paint_pencil2_translated(
                        &stroke,
                        InkRasterInverseScale::One,
                        invalid
                    ),
                    Err(InkRasterError::InvalidContext)
                ));
                assert_eq!(translated.pixels(), prior);
            }
            translated
                .paint_pencil2_translated(&stroke, InkRasterInverseScale::One, [0., 0.])
                .unwrap();
            assert_eq!(translated.pixels(), ordinary.pixels());
        }
    }
}

#[test]
fn unsupported_inputs_and_work_exhaustion_preserve_the_canvas() {
    let mut canvas =
        InkRasterCanvas::new(context(InkRasterOrigin::TopLeft, 1), [64, 32, 96, 128]).unwrap();
    let original = canvas.pixels().to_vec();
    let mut source = stroke("channel_baseline", 0x80336699);
    source.pressures.push(0.5);
    assert!(matches!(
        canvas.paint(&source, profile(InkRasterInverseScale::One)),
        Err(InkRasterError::InvalidStroke(_))
    ));
    assert_eq!(canvas.pixels(), original);
    source.pressures.pop();
    source.rendering.as_mut().unwrap().pen_name =
        Some("com.samsung.android.sdk.pen.pen.preload.WaterColorBrush".into());
    assert!(matches!(
        canvas.paint(&source, profile(InkRasterInverseScale::One)),
        Err(InkRasterError::UnsupportedStroke(_))
    ));
    assert_eq!(canvas.pixels(), original);
    source.rendering.as_mut().unwrap().pen_name =
        Some("com.samsung.android.sdk.pen.pen.preload.Pencil2".into());
    source.points.last_mut().unwrap().x = 100_000.;
    assert!(matches!(
        canvas.paint(&source, profile(InkRasterInverseScale::One)),
        Err(InkRasterError::WorkLimit)
    ));
    assert_eq!(canvas.pixels(), original);
    source = stroke("channel_baseline", 0x80336699);
    canvas
        .paint(&source, profile(InkRasterInverseScale::One))
        .unwrap();
    assert_ne!(canvas.pixels(), original);
}

#[test]
fn canvas_limits_cover_prior_pixels_and_cumulative_work() {
    assert!(matches!(
        InkRasterCanvas::new(
            InkRasterContext {
                width: u32::MAX,
                height: u32::MAX,
                ..context(InkRasterOrigin::TopLeft, 1)
            },
            [0; 4]
        ),
        Err(InkRasterError::InvalidContext)
    ));
    assert!(matches!(
        InkRasterCanvas::new(
            InkRasterContext {
                width: 8192,
                height: 1025,
                ..context(InkRasterOrigin::TopLeft, 1)
            },
            [0; 4]
        ),
        Err(InkRasterError::InvalidContext)
    ));
    assert!(matches!(
        InkRasterCanvas::new(context(InkRasterOrigin::TopLeft, 1), [255, 0, 0, 0]),
        Err(InkRasterError::InvalidBackdrop)
    ));
    assert!(matches!(
        InkRasterCanvas::from_pixels(context(InkRasterOrigin::TopLeft, 1), vec![[0; 4]; 10]),
        Err(InkRasterError::InvalidBackdrop)
    ));
    let mut canvas = InkRasterCanvas::new(
        InkRasterContext {
            width: 4096,
            height: 1024,
            ..context(InkRasterOrigin::TopLeft, 1)
        },
        [255; 4],
    )
    .unwrap();
    let source = stroke("channel_baseline", 0x80336699);
    let mut submitted = 0;
    loop {
        match canvas.paint(&source, profile(InkRasterInverseScale::One)) {
            Ok(()) => submitted += 1,
            Err(InkRasterError::WorkLimit) => break,
            Err(error) => panic!("unexpected paint failure: {error}"),
        }
        assert!(submitted <= 256);
    }
    assert!(submitted > 0 && submitted < 256);
    let before = canvas.pixels().to_vec();
    assert!(matches!(
        canvas.paint(&source, profile(InkRasterInverseScale::One)),
        Err(InkRasterError::WorkLimit)
    ));
    assert_eq!(canvas.pixels(), before);
}

#[test]
fn public_raster_page_round_trips_through_svg_preview() {
    let mut canvas = InkRasterCanvas::new(context(InkRasterOrigin::TopLeft, 1), [255; 4]).unwrap();
    canvas
        .paint(
            &stroke("channel_baseline", 0x80336699),
            profile(InkRasterInverseScale::One),
        )
        .unwrap();
    let page = canvas.rendered_page(7).unwrap();
    assert_eq!(page.source_page_index, 7);
    let tree = resvg::usvg::Tree::from_str(&page.svg, &Default::default()).unwrap();
    let mut pixels = resvg::tiny_skia::Pixmap::new(192, 192).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixels.as_mut(),
    );
    assert_eq!(pixels.data().as_chunks::<4>().0, canvas.pixels());
    #[cfg(feature = "pdf")]
    {
        let mut options = sdocx::PdfOptions::default();
        options.dpi = 72.;
        let bytes = sdocx::render_svg_pages_pdf(&[page], &options).unwrap();
        assert!(bytes.starts_with(b"%PDF-"));
    }
}

fn assert_exported_frame(canvas: &InkRasterCanvas, expected: &str) {
    assert_eq!(
        format!("{:x}", Sha256::digest(canvas.pixels().as_flattened())),
        expected
    );
    let page = canvas.rendered_page(0).unwrap();
    let tree = resvg::usvg::Tree::from_str(&page.svg, &Default::default()).unwrap();
    let mut image = resvg::tiny_skia::Pixmap::new(192, 192).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut image.as_mut(),
    );
    assert_eq!(image.data(), canvas.pixels().as_flattened());
    #[cfg(feature = "pdf")]
    {
        let mut options = sdocx::PdfOptions::default();
        options.dpi = 72.;
        let bytes = canvas.to_pdf(&options).unwrap();
        let doc = lopdf::Document::load_mem(&bytes).unwrap();
        assert_eq!(doc.get_pages().len(), 1);
    }
}

#[test]
fn pencil2_paint_matches_native_frames_across_backdrops() {
    use InkRasterInverseScale::{Half, One};
    use InkRasterOrigin::{BottomLeft, TopLeft};
    for (source, color, inverse, origin, scale, expected) in [
        (
            "channel_baseline",
            0x80336699,
            One,
            TopLeft,
            1,
            "13e7ce5a5069fed2f068202e719a527d9cecad861f0d6a962b26e2f5551fe095",
        ),
        (
            "v5_exact_combined",
            0xff000000,
            Half,
            TopLeft,
            1,
            "c4ca4bacb081793afaed16e0cb11e18eb168fa98a6c11c220aa6dcd8f492ecd9",
        ),
        (
            "v5_exact_combined",
            0xff000000,
            Half,
            TopLeft,
            2,
            "68147680ed43fc98a42589df0eb8a96b53e25442390cd217b3b540eda86a7a35",
        ),
        (
            "channel_baseline",
            0x80336699,
            One,
            BottomLeft,
            1,
            "699cb872054f23d40ae3f615a403bdd2a1480bfc3df0f02c2cf8d3c22cb46875",
        ),
        (
            "v5_exact_combined",
            0xff000000,
            Half,
            BottomLeft,
            1,
            "6d233aa59b105b4a1a4974ad3e487acd483a4b8da216920ba99e1219b02dc2a4",
        ),
        (
            "channel_baseline",
            0x80336699,
            One,
            BottomLeft,
            2,
            "da7bdf8078679526a72e8e293df6a532d4374d662ed61b218b772a9f4ad7904b",
        ),
        (
            "v5_exact_combined",
            0xff000000,
            Half,
            BottomLeft,
            2,
            "f14abd0e518c4f18add036133ba3b233b7be70ea73b2a0193808df447f5884ee",
        ),
    ] {
        let stroke = stroke(source, color);
        let mut frames = Sha256::new();
        for prior in [[0; 4], [64, 32, 96, 128], [255; 4], [64, 32, 96, 255]] {
            let mut canvas = InkRasterCanvas::new(context(origin, scale), prior).unwrap();
            canvas.paint(&stroke, profile(inverse)).unwrap();
            frames.update(Sha256::digest(canvas.pixels().as_flattened()));
        }
        assert_eq!(
            format!("{:x}", frames.finalize()),
            expected,
            "{source} {origin:?} {scale}x"
        );
    }
}

#[test]
fn doubled_top_origin_color_stays_within_native_channel_rounding() {
    let expected = resvg::tiny_skia::Pixmap::decode_png(include_bytes!(
        "fixtures/native/itest_pens/pencil2-white-2x.png"
    ))
    .unwrap();
    let mut canvas = InkRasterCanvas::new(context(InkRasterOrigin::TopLeft, 2), [255; 4]).unwrap();
    canvas
        .paint(
            &stroke("channel_baseline", 0x80336699),
            profile(InkRasterInverseScale::One),
        )
        .unwrap();
    let actual = canvas.pixels().as_flattened();
    assert_eq!(actual.len(), expected.data().len());
    let mut delta_channels = 0;
    for (&a, &b) in actual.iter().zip(expected.data()) {
        assert!(a.abs_diff(b) <= 1);
        delta_channels += usize::from(a != b);
    }
    assert!(delta_channels <= 2);
}

#[test]
fn pencil2_transparent_page_exports_native_frame() {
    let mut canvas = InkRasterCanvas::new(context(InkRasterOrigin::TopLeft, 1), [0; 4]).unwrap();
    canvas
        .paint(
            &stroke("channel_baseline", 0x80336699),
            profile(InkRasterInverseScale::One),
        )
        .unwrap();
    assert_exported_frame(
        &canvas,
        "4fe8b886bc8ec3473465cec8254095e3142e95f0eeca38730d5f66a5cc7a985b",
    );
}

fn patterned_prior(alpha: u8) -> Vec<[u8; 4]> {
    (0..192 * 192)
        .map(|i| {
            let (x, y) = (i % 192, i / 192);
            let divisor = if alpha == 255 { 1 } else { 2 };
            [
                ((x * 3 + y) as u8) / divisor,
                ((x + y * 5) as u8) / divisor,
                ((x * 7 + y * 3) as u8) / divisor,
                alpha,
            ]
        })
        .collect()
}

#[test]
fn pencil2_translation_matrix_and_nonuniform_prior_match_host() {
    use InkRasterOrigin::{BottomLeft, TopLeft};
    for (origin, scale, dy, expected) in [
        (
            BottomLeft,
            1,
            9.,
            "7ed1a4a898ffab3840850ddde453a78dc1f9e98f7a6675443fc2dccaf6baa869",
        ),
        (
            BottomLeft,
            2,
            9.,
            "f64a8ebbfc0c4bff30f40c2a6d6c105176be561f2e432bbd7bdd1a57d74f4317",
        ),
        (
            TopLeft,
            2,
            -7.,
            "d9839a28bf7e55d5df5c1da40a13a8a726e473bb46a7117c3efe2e46292d45f4",
        ),
    ] {
        let mut canvas =
            InkRasterCanvas::from_pixels(context(origin, scale), patterned_prior(255)).unwrap();
        canvas
            .paint_pencil2_translated(
                &stroke("pressure_ramp", 0xff000000),
                InkRasterInverseScale::One,
                [6., dy],
            )
            .unwrap();
        assert_exported_frame(&canvas, expected);
    }
}

#[test]
fn translated_overlapping_strokes_match_native_frames_and_exports() {
    use InkRasterOrigin::{BottomLeft, TopLeft};
    for (origin, scale, alpha, colored, ys, expected) in [
        (
            BottomLeft,
            1,
            255,
            false,
            [9.0, 11.0],
            "5d04837171a905778c2a084bd688105ed6fee47b3b088642d3e802c5e7e6e016",
        ),
        (
            BottomLeft,
            1,
            255,
            true,
            [9.0, 11.0],
            "9701a2238a661925b3b46d62e6d36cc4dff2400b6388c11f521855cdde661347",
        ),
        (
            TopLeft,
            2,
            128,
            true,
            [-7.0, -9.0],
            "27703590474923863ca71840923361136a95eb8694956e11f281afa60df6a640",
        ),
    ] {
        let mut canvas =
            InkRasterCanvas::from_pixels(context(origin, scale), patterned_prior(alpha)).unwrap();
        for (source, dx, dy, argb, tilt) in [
            ("pressure_ramp", 6., ys[0], 0x80336699, 0.4),
            ("channel_baseline", 9., ys[1], 0xffdd4411, 0.8),
        ] {
            let mut input = stroke(source, if colored { argb } else { 0xff000000 });
            if colored {
                input.tilts.fill(tilt);
            }
            canvas
                .paint_pencil2_translated(&input, InkRasterInverseScale::One, [dx, dy])
                .unwrap();
        }
        assert_exported_frame(&canvas, expected);
    }
}

#[test]
fn changed_input_native_grain_offset_and_canvas_match() {
    use std::io::Read;
    let doc = sdocx::parse_bytes(include_bytes!(
        "fixtures/native/itest_pens/fountain-v14.sdocx"
    ))
    .unwrap();
    let mut changed = doc.pages[0].strokes().nth(4).unwrap().clone();
    for point in &mut changed.points {
        point.x += 3.25;
        point.y -= 2.5;
    }
    for pressure in &mut changed.pressures {
        *pressure *= 0.75;
    }
    changed.pen_width = f32::from_bits(0x4111de6a);
    let template = stroke("channel_baseline", 4294425088);
    changed.rendering = template.rendering;
    changed.rendering.as_mut().unwrap().style.pen_size = Some(changed.pen_width);
    let mut bottom_up = Vec::new();
    flate2::read::ZlibDecoder::new(
        include_bytes!("../src/ink/pencil2/test_assets/drawing/independent-drawing/first.zlib")
            .as_slice(),
    )
    .read_to_end(&mut bottom_up)
    .unwrap();
    assert_eq!(bottom_up.len(), 192 * 192 * 4);
    let prior = bottom_up
        .as_chunks::<768>()
        .0
        .iter()
        .rev()
        .flat_map(|row| row.as_chunks::<4>().0.iter().copied())
        .collect();
    let mut canvas =
        InkRasterCanvas::from_pixels(context(InkRasterOrigin::BottomLeft, 1), prior).unwrap();
    let projection = [
        0x3c2aaaab, 0, 0, 0, 0, 0x3c2aaaab, 0, 0, 0, 0, 0xb8000100, 0, 0xbf800000, 0xbf800000,
        0x80000000, 0x3f800000,
    ]
    .map(f32::from_bits);
    let mut matrix = [0.; 16];
    for i in 0..4 {
        matrix[5 * i] = 1.;
    }
    matrix[12] = 12.;
    matrix[13] = 12.;
    let mut grain = sdocx::Pencil2V14HostGrainState::default();
    grain.set_start_point([changed.points[0].x as f32, changed.points[0].y as f32]);
    let offset = grain.draw(projection, matrix, [192, 192]).unwrap();
    assert_eq!(offset.map(f32::to_bits), [0x4333eda0, 0x42fb2629]);
    canvas
        .paint_pencil2_with_grain_offset(&changed, InkRasterInverseScale::One, [12., 12.], offset)
        .unwrap();
    assert_exported_frame(
        &canvas,
        "aecbbb01b381465c87450aa3c88af29206712e36712d93375d6802e5026ec071",
    );
    let png = resvg::tiny_skia::Pixmap::decode_png(&canvas.to_png().unwrap()).unwrap();
    assert_eq!(png.data(), canvas.pixels().as_flattened());
}
