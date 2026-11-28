#![cfg(all(feature = "render", feature = "serde"))]

use sdocx::{
    BoundingBox, Color, InkRasterCanvas, InkRasterContext, InkRasterError, InkRasterOrigin,
    InkRasterProfile, Point, Stroke, StrokeRendering, StrokeStyle,
};
use serde_json::json;
use sha2::{Digest, Sha256};

fn stroke(version: u32, argb: u32) -> Stroke {
    let mut style = StrokeStyle::default();
    style.color_argb = Some(argb);
    style.pen_size = Some(8.);
    let rendering: StrokeRendering = serde_json::from_value(json!({
        "metadata": null,
        "pen_name": "com.samsung.android.sdk.pen.pen.preload.WaterColorBrush",
        "advanced_settings": (version == 2).then_some(""),
        "tool_type_raw": 2,
        "style": style,
        "properties": {
            "compressed": true,
            "stylus_channels": true,
            "replay_only": false,
            "eraser": false,
            "fixed_width": false,
            "millisecond_timestamps": false,
            "top_layer_pen": false,
            "alpha_lock": false,
            "binary_added": false,
            "generated": false,
            "fixed_opacity": false,
            "rainbow_effect": false,
            "straighten": false,
            "reveal_mode": false
        }
    }))
    .unwrap();
    Stroke {
        bbox: BoundingBox::default(),
        points: [(0., 0.), (10., 0.), (20., 5.), (30., 5.)]
            .map(|(x, y)| Point { x, y })
            .into(),
        pressures: vec![0.1, 0.35, 0.7, 1.0],
        tilts: Vec::new(),
        orientations: Vec::new(),
        timestamps: vec![0, 8, 19, 37],
        pen_width: 8.,
        color: Some(Color {
            r: (argb >> 16) as u8,
            g: (argb >> 8) as u8,
            b: argb as u8,
        }),
        rendering: Some(rendering),
    }
}

fn profile() -> InkRasterProfile {
    InkRasterProfile::WaterColorHostRtv1 {
        screen_width: 1920,
        screen_height: 1080,
    }
}

fn native_frame_digest(pixels: &[[u8; 4]], width: usize) -> String {
    let mut digest = Sha256::new();
    for row in pixels.chunks_exact(width).rev() {
        digest.update(row.as_flattened());
    }
    format!("{:x}", digest.finalize())
}

#[cfg(feature = "pdf")]
fn svg_pixels(page: &sdocx::RenderedPage) -> Vec<[u8; 4]> {
    let tree = resvg::usvg::Tree::from_str(&page.svg, &resvg::usvg::Options::default()).unwrap();
    let size = tree.size().to_int_size();
    let mut image = resvg::tiny_skia::Pixmap::new(size.width(), size.height()).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut image.as_mut(),
    );
    image.data().as_chunks::<4>().0.to_vec()
}

#[test]
fn public_source_profiles_match_native_rgb_and_svg_at_both_scales() {
    for (version, argb, scale, digest) in [
        (
            1,
            0x8044aaee,
            1,
            "f9123384e1af65f14bdeb7857b6c4c5f7e82322dc18c4a105609aee2d5b3159c",
        ),
        (
            1,
            0xff44aaee,
            1,
            "a66c25a23a496abd8a313d2a6205ec9d453a536b722e0a0551b8bd1b37d3bf8e",
        ),
        (
            1,
            0x8044aaee,
            2,
            "f7fb46674fa466530fe321e8ad990a2d58a2ba48d7da56f52fe36f5a5fcb21e1",
        ),
        (
            1,
            0xff44aaee,
            2,
            "bc4749ebc71c19ab5cfbdb71c10c2a3963cceb86d688abf4c2cbe034c59ca37d",
        ),
        (
            2,
            0x8044aaee,
            1,
            "de09f3e79daf0eab509d47a5cf7a0f945e8b33c13bd9c08be0b575c7e7e255af",
        ),
        (
            2,
            0xff44aaee,
            1,
            "1eb8516a8458cd6d1ee3d6680ab472ddab27baa0b24ef61044abb78fadace671",
        ),
        (
            2,
            0x8044aaee,
            2,
            "0b3a6f78dcf73419cce1dd34fffab298c0e55a0ca1015f5545a21a3b838757c0",
        ),
        (
            2,
            0xff44aaee,
            2,
            "6325348e9bc286ce7d06b83748fd79926381dfc9ad80f5405f530b1a725f463a",
        ),
    ] {
        let name = format!("v{version}_scale{scale}_{argb:08x}");
        let context = InkRasterContext {
            width: 384 * scale,
            height: 320 * scale,
            pixels_per_unit: scale,
            origin: InkRasterOrigin::TopLeft,
        };
        let mut canvas = InkRasterCanvas::new(context, [255; 4]).unwrap();
        let input = stroke(version, argb);
        canvas.paint(&input, profile()).unwrap();
        assert_eq!(
            native_frame_digest(canvas.pixels(), context.width as usize),
            digest,
            "{name}"
        );
        let page = canvas.rendered_page(0).unwrap();
        if let Some(directory) = std::env::var_os("SDOCX_WATERCOLOR_ARTIFACTS") {
            let directory = std::path::Path::new(&directory);
            std::fs::create_dir_all(directory).unwrap();
            std::fs::write(
                directory.join(format!("{name}.stroke.json")),
                serde_json::to_vec(&input).unwrap(),
            )
            .unwrap();
            let rgba: Vec<u8> = canvas.pixels().iter().flatten().copied().collect();
            std::fs::write(directory.join(format!("{name}.rgba")), rgba).unwrap();
            std::fs::write(directory.join(format!("{name}.svg")), &page.svg).unwrap();
        }
        #[cfg(feature = "pdf")]
        assert!(
            svg_pixels(&page) == canvas.pixels(),
            "{name}: intrinsic SVG pixels differ"
        );
    }
}

#[test]
fn invalid_source_context_and_exhausted_work_preserve_the_canvas() {
    let context = InkRasterContext {
        width: 384,
        height: 320,
        pixels_per_unit: 1,
        origin: InkRasterOrigin::TopLeft,
    };
    let mut canvas = InkRasterCanvas::new(context, [255; 4]).unwrap();
    let valid = stroke(1, 0x8044aaee);
    let mut invalid = valid.clone();
    invalid.rendering.as_mut().unwrap().advanced_settings = Some("1;".into());
    for _ in 0..300 {
        assert!(matches!(
            canvas.paint(&invalid, profile()),
            Err(InkRasterError::UnsupportedStroke(_))
        ));
    }
    assert!(matches!(
        canvas.paint(
            &valid,
            InkRasterProfile::WaterColorHostRtv1 {
                screen_width: 0,
                screen_height: 1080
            }
        ),
        Err(InkRasterError::InvalidContext)
    ));
    invalid = valid.clone();
    invalid.pressures[0] = f64::NAN;
    assert!(matches!(
        canvas.paint(&invalid, profile()),
        Err(InkRasterError::InvalidStroke(_))
    ));
    assert!(canvas.pixels().iter().all(|p| *p == [255; 4]));
    let mut closed = valid.clone();
    closed.points = vec![
        Point { x: 0., y: 0. },
        Point { x: 2., y: 0. },
        Point { x: 0., y: 0. },
    ];
    closed.pressures = vec![1.; 3];
    closed.timestamps = vec![0, 8, 16];
    assert!(matches!(
        canvas.paint(&closed, profile()),
        Err(InkRasterError::UnsupportedStroke(_))
    ));
    canvas.paint(&valid, profile()).unwrap();
    let mut reference = InkRasterCanvas::new(context, [255; 4]).unwrap();
    reference.paint(&valid, profile()).unwrap();
    assert_eq!(canvas.pixels(), reference.pixels());
    let mut invalid = valid.clone();
    invalid.points[3].x = 100_000.;
    let before = canvas.pixels().to_vec();
    assert!(matches!(
        canvas.paint(&invalid, profile()),
        Err(InkRasterError::WorkLimit)
    ));
    assert_eq!(canvas.pixels(), before);
    let mut heavy = InkRasterCanvas::new(
        InkRasterContext {
            width: 1024,
            height: 1024,
            ..context
        },
        [255; 4],
    )
    .unwrap();
    let mut succeeded = 0;
    loop {
        let before = heavy.pixels().to_vec();
        match heavy.paint(&valid, profile()) {
            Ok(()) => {
                succeeded += 1;
                assert!(succeeded < 40);
            }
            Err(InkRasterError::WorkLimit) => {
                assert_eq!(heavy.pixels(), before);
                break;
            }
            Err(error) => panic!("unexpected paint error: {error}"),
        }
    }
    assert!(succeeded > 0);
}

#[path = "helpers/pencil2_stroke.rs"]
mod pencil2_stroke;

fn pencil_stroke() -> Stroke {
    pencil2_stroke::stroke("channel_baseline", 0x80336699)
}

#[test]
fn watercolor_continuation_matches_native_pixel_handoff_and_pencil_precision_limit() {
    for (scale, native_prior, final_digest) in [
        (
            1,
            include_bytes!("fixtures/native/itest_pens/pencil2-white-1x.png").as_slice(),
            "30586fc05b4bf088048dab10f14994b3e177455529c8c96e36feb1f653b40818",
        ),
        (
            2,
            include_bytes!("fixtures/native/itest_pens/pencil2-white-2x.png").as_slice(),
            "cfdb8ddf3bbf08ef870bdfea463792b1e7076aa890d5caada2301b086b3ab3dd",
        ),
    ] {
        let context = pencil2_stroke::canvas_context(InkRasterOrigin::TopLeft, scale);
        let decoder = png::Decoder::new(std::io::Cursor::new(native_prior));
        let mut reader = decoder.read_info().unwrap();
        let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut rgba).unwrap();
        assert_eq!((frame.width, frame.height), (192, 192));
        assert_eq!(frame.color_type, png::ColorType::Rgba);
        let prior = rgba.as_chunks::<4>().0.to_vec();
        let water = stroke(1, 0x8044aaee);
        let mut seeded = InkRasterCanvas::from_pixels(context, prior).unwrap();
        seeded.paint(&water, profile()).unwrap();
        assert_eq!(native_frame_digest(seeded.pixels(), 192), final_digest);
        let mut joined = InkRasterCanvas::new(context, [255; 4]).unwrap();
        joined
            .paint(
                &pencil_stroke(),
                InkRasterProfile::Pencil2V14 {
                    inverse_scale: sdocx::InkRasterInverseScale::One,
                },
            )
            .unwrap();
        joined.paint(&water, profile()).unwrap();
        for (index, (observed, native)) in joined.pixels().iter().zip(seeded.pixels()).enumerate() {
            if scale == 2 && index == 192 + 11 {
                assert_eq!(*native, [240, 243, 249, 255]);
                assert!(*observed == *native || *observed == [241, 244, 249, 255]);
            } else {
                assert_eq!(observed, native, "scale {scale}, pixel {index}");
            }
        }
        #[cfg(feature = "pdf")]
        assert!(
            svg_pixels(&joined.rendered_page(0).unwrap()) == joined.pixels(),
            "scale {scale}: mixed SVG transport differs"
        );
    }
}

#[test]
fn translucent_source_profiles_match_native_canvas_and_svg() {
    for (version, argb, scale, prior, digest) in [
        (
            1,
            0x8044aaee,
            1,
            [0, 0, 0, 0],
            "f43699ad19e0807384246cd0c0c15cd42a19378649ac29af5cb025efc0d74a44",
        ),
        (
            1,
            0x8044aaee,
            1,
            [64, 32, 96, 128],
            "cdf31d4fa6dfa107131b80c311613ba3e4a4d7747d2c0acecb75624387798a7d",
        ),
        (
            1,
            0x8044aaee,
            2,
            [0, 0, 0, 0],
            "443712e18dcf3c9d27e63f1afdd914b729add5fd76df3900b1a6d3d28197b892",
        ),
        (
            1,
            0x8044aaee,
            2,
            [64, 32, 96, 128],
            "88e92267ab65a1899d051eda4694efa82f6c8aff7727de108901ca3581eeb760",
        ),
        (
            2,
            0x8044aaee,
            1,
            [0, 0, 0, 0],
            "b53557c22411cb9a2cddd2dff80f6efb6f0d9840809e7d8b226dc2329ebc801e",
        ),
        (
            2,
            0x8044aaee,
            1,
            [64, 32, 96, 128],
            "37e928b897c019a732f1c554584deb9c1a530129c27fba50f3e001d1ae60b3b7",
        ),
        (
            2,
            0x8044aaee,
            2,
            [0, 0, 0, 0],
            "ba46f6d89bc1c1e94bc7f287fc3da77e380921ea00e43d906827381ced26ff6a",
        ),
        (
            2,
            0x8044aaee,
            2,
            [64, 32, 96, 128],
            "6b66879c33f7a514f9d4180c26fd65f93ab9b9ededfebebe5805b7856c122853",
        ),
    ] {
        let name = format!("v{version}_scale{scale}_{argb:08x}");
        let context = InkRasterContext {
            width: 384 * scale,
            height: 320 * scale,
            pixels_per_unit: scale,
            origin: InkRasterOrigin::TopLeft,
        };
        let mut canvas = InkRasterCanvas::new(context, prior).unwrap();
        canvas.paint(&stroke(version, argb), profile()).unwrap();
        assert_eq!(
            native_frame_digest(canvas.pixels(), context.width as usize),
            digest,
            "{name}"
        );
        #[cfg(feature = "pdf")]
        assert_eq!(
            svg_pixels(&canvas.rendered_page(0).unwrap()),
            canvas.pixels(),
            "{name}: SVG pixels differ"
        );
    }
}

#[test]
fn scale_change_preserves_prior_paint_and_matches_fresh_context() {
    for (stroke, profile) in [
        (stroke(1, 0x80336699), profile()),
        (
            pencil_stroke(),
            InkRasterProfile::Pencil2V14 {
                inverse_scale: sdocx::InkRasterInverseScale::One,
            },
        ),
    ] {
        for origin in [InkRasterOrigin::TopLeft, InkRasterOrigin::BottomLeft] {
            let mut canvas = InkRasterCanvas::new(
                InkRasterContext {
                    width: 256,
                    height: 256,
                    pixels_per_unit: 1,
                    origin,
                },
                [30, 20, 10, 128],
            )
            .unwrap();
            canvas.paint(&stroke, profile).unwrap();
            for scale in [2, 1] {
                let prior = canvas.pixels().to_vec();
                canvas.set_pixels_per_unit(scale).unwrap();
                assert_eq!(canvas.pixels(), prior);
                let mut fresh =
                    InkRasterCanvas::from_pixels(canvas.context(), prior.clone()).unwrap();
                canvas.paint(&stroke, profile).unwrap();
                fresh.paint(&stroke, profile).unwrap();
                assert_eq!(canvas.pixels(), fresh.pixels());
                assert_ne!(canvas.pixels(), prior);
            }
        }
    }
}
