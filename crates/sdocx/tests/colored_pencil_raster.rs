#![cfg(all(feature = "render", feature = "serde"))]

use sdocx::{
    BoundingBox, Color, InkRasterCanvas, InkRasterContext, InkRasterDepthContext, InkRasterError,
    InkRasterOrigin, InkRasterProfile, Point, Stroke, StrokeRendering, StrokeStyle,
};
use serde_json::json;
use sha2::{Digest, Sha256};

#[path = "colored_pencil_raster/display.rs"]
mod display;

#[path = "colored_pencil_raster/lifecycle.rs"]
mod lifecycle;

fn pencil(size: f32, argb: u32) -> Stroke {
    let mut style = StrokeStyle::default();
    style.color_argb = Some(argb);
    style.pen_size = Some(size);
    let rendering: StrokeRendering = serde_json::from_value(json!({
        "metadata": null,
        "pen_name": "com.samsung.android.sdk.pen.pen.preload.ColoredPencil",
        "advanced_settings": "4;",
        "tool_type_raw": 2,
        "style": style,
        "properties": {
            "compressed": true, "stylus_channels": true, "replay_only": false,
            "eraser": false, "fixed_width": false, "millisecond_timestamps": false,
            "top_layer_pen": false, "alpha_lock": false, "binary_added": false,
            "generated": false, "fixed_opacity": false, "rainbow_effect": false,
            "straighten": false, "reveal_mode": false
        }
    }))
    .unwrap();
    Stroke {
        bbox: BoundingBox::default(),
        points: [(0., 0.), (10., 0.), (20., 5.), (30., 5.)]
            .map(|(x, y)| Point { x, y })
            .into(),
        pressures: vec![0.5; 4],
        timestamps: vec![0; 4],
        tilts: [0_f32, 0.2, 0.4, 0.6].map(f64::from).into(),
        orientations: vec![0., 0.25, 0.5, 0.75],
        pen_width: size,
        color: Some(Color {
            r: (argb >> 16) as u8,
            g: (argb >> 8) as u8,
            b: argb as u8,
        }),
        rendering: Some(rendering),
    }
}

fn pressure_ramp(size: f32, argb: u32) -> Stroke {
    let mut stroke = pencil(size, argb);
    stroke.pressures = vec![0., 0.25, 0.75, 1.];
    stroke.timestamps = vec![0, 8, 19, 37];
    stroke
}

fn profile() -> InkRasterProfile {
    InkRasterProfile::ColoredPencilV4Host {
        pen_data_width: 1920,
        pen_data_height: 1080,
    }
}

fn canvas_context(origin: InkRasterOrigin, pixels_per_unit: u32) -> InkRasterContext {
    InkRasterContext {
        width: 256,
        height: 256,
        origin,
        pixels_per_unit,
    }
}

fn assert_native_frame(canvas: &InkRasterCanvas, expected: &str) {
    assert_eq!(
        format!("{:x}", Sha256::digest(canvas.pixels().as_flattened())),
        expected
    );
}

#[cfg(feature = "pdf")]
fn assert_svg_pixels(canvas: &InkRasterCanvas) {
    let page = canvas.rendered_page(0).unwrap();
    let tree = resvg::usvg::Tree::from_str(&page.svg, &Default::default()).unwrap();
    let mut image =
        resvg::tiny_skia::Pixmap::new(canvas.context().width, canvas.context().height).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut image.as_mut(),
    );
    assert_eq!(image.data(), canvas.pixels().as_flattened());
}

#[test]
fn saved_colored_strokes_match_native_paint_on_multiple_backdrops() {
    use InkRasterOrigin::{BottomLeft, TopLeft};
    for (size, argb, origin, scale, prior, expected) in [
        (
            8.,
            0x8044aaee,
            TopLeft,
            1,
            [255, 255, 255, 255],
            "f964c37335eed11f6c945340e1c550aab20901d162f747f40638f27dd513d58e",
        ),
        (
            8.,
            0xff44aaee,
            BottomLeft,
            2,
            [64, 32, 96, 128],
            "d5771b354a3a39221a8cfd878c60ae9d5ba4310aa61d11f40266d9b12efdf5ec",
        ),
        (
            8.,
            0x0044aaee,
            TopLeft,
            1,
            [64, 32, 96, 128],
            "adfeb95af82709a4b8b5cfa685831c86b290df3de24bf9da0a3ac9721ba4aa2d",
        ),
        (
            16.,
            0x8044aaee,
            BottomLeft,
            1,
            [0, 0, 0, 0],
            "3b1fb29416f3d4210e4f0e9bb2bf2944f16b9ae483224cadbcb5126a7bbbb785",
        ),
    ] {
        let mut canvas = InkRasterCanvas::new(canvas_context(origin, scale), prior).unwrap();
        canvas.paint(&pencil(size, argb), profile()).unwrap();
        assert_native_frame(&canvas, expected);
        #[cfg(feature = "pdf")]
        if prior == [255; 4] {
            assert_svg_pixels(&canvas);
        }
    }
}

#[test]
fn displacement_at_the_native_gate_changes_the_accepted_stroke() {
    for (middle, expected) in [
        (
            23.999_f32,
            "97f4e86a7b2bb049a21050a35de3fb45b041b9e251d5362e5922322f58e837cc",
        ),
        (
            24.0_f32,
            "4b8213f5aef2830650a160d993b9d83e4c7ea00776ec14da693948536d01efad",
        ),
        (
            24.001_f32,
            "4b8213f5aef2830650a160d993b9d83e4c7ea00776ec14da693948536d01efad",
        ),
    ] {
        let mut stroke = pencil(800., 0x8044aaee);
        stroke.points = [0., middle, 40.]
            .map(|x| Point {
                x: f64::from(x),
                y: 0.,
            })
            .into();
        stroke.timestamps = vec![0, 1, 2];
        stroke.pressures = vec![0.5; 3];
        stroke.orientations = vec![0.75; 3];
        stroke.tilts = vec![f64::from(0.2_f32); 3];
        let mut canvas =
            InkRasterCanvas::new(canvas_context(InkRasterOrigin::TopLeft, 1), [255; 4]).unwrap();
        canvas.paint(&stroke, profile()).unwrap();
        assert_native_frame(&canvas, expected);
    }
}

#[test]
fn clamped_sizes_and_swapped_screen_dimensions_match_native_paint() {
    for (size, screen, expected) in [
        (
            0.0_f32,
            [1920, 1080],
            "99c915309df4a596cf778c6e7c1529e73992ff83147647673c44719e9619b8e5",
        ),
        (
            0.4_f32,
            [1920, 1080],
            "99c915309df4a596cf778c6e7c1529e73992ff83147647673c44719e9619b8e5",
        ),
        (
            800.0_f32,
            [1920, 1080],
            "97f4e86a7b2bb049a21050a35de3fb45b041b9e251d5362e5922322f58e837cc",
        ),
        (
            1024.0_f32,
            [1920, 1080],
            "97f4e86a7b2bb049a21050a35de3fb45b041b9e251d5362e5922322f58e837cc",
        ),
        (
            8.0_f32,
            [1080, 1920],
            "f964c37335eed11f6c945340e1c550aab20901d162f747f40638f27dd513d58e",
        ),
        (
            8.0_f32,
            [1, 16384],
            "b97720907b1901be11db8c114efd74fa62404bacb162d00d6160eb01ae7d0e56",
        ),
    ] {
        let mut canvas =
            InkRasterCanvas::new(canvas_context(InkRasterOrigin::TopLeft, 1), [255; 4]).unwrap();
        canvas
            .paint(
                &pressure_ramp(size, 0x8044aaee),
                InkRasterProfile::ColoredPencilV4Host {
                    pen_data_width: screen[0],
                    pen_data_height: screen[1],
                },
            )
            .unwrap();
        assert_native_frame(&canvas, expected);
    }
}

#[test]
fn depth_texture_changes_the_colored_pencil_frame() {
    for (red, expected) in [
        (
            255,
            "f964c37335eed11f6c945340e1c550aab20901d162f747f40638f27dd513d58e",
        ),
        (
            128,
            "2c9acaa273efcea95aa960635c6bc7f25d3016c9c0b25ed696409928f27fcbca",
        ),
        (
            0,
            "3b874d3ba46c638fc3094f8e92fb744ca974893873f8885f54e23760f9b6311b",
        ),
    ] {
        let mut canvas =
            InkRasterCanvas::new(canvas_context(InkRasterOrigin::TopLeft, 1), [255; 4]).unwrap();
        let depth = InkRasterDepthContext {
            width: 1,
            height: 1,
            background_scale: 0.75,
        };
        canvas
            .paint_with_depth_map(
                &pressure_ramp(8., 0x8044aaee),
                profile(),
                depth,
                &[[red, 77, 199, 255]],
            )
            .unwrap();
        assert_native_frame(&canvas, expected);
        #[cfg(feature = "pdf")]
        assert_svg_pixels(&canvas);
    }
}

#[test]
fn rejected_depth_contexts_storage_and_profiles_are_atomic() {
    let context = InkRasterContext {
        width: 256,
        height: 256,
        pixels_per_unit: 1,
        origin: InkRasterOrigin::TopLeft,
    };
    let stroke = pencil(8., 0x8044aaee);
    let mut canvas = InkRasterCanvas::new(context, [255; 4]).unwrap();
    let valid = InkRasterDepthContext {
        width: 1,
        height: 1,
        background_scale: 0.75,
    };
    for invalid in [
        InkRasterDepthContext { width: 0, ..valid },
        InkRasterDepthContext { height: 0, ..valid },
        InkRasterDepthContext {
            width: 8193,
            ..valid
        },
        InkRasterDepthContext {
            background_scale: 0.0001,
            ..valid
        },
        InkRasterDepthContext {
            background_scale: 12.,
            ..valid
        },
        InkRasterDepthContext {
            background_scale: f32::NAN,
            ..valid
        },
        InkRasterDepthContext {
            background_scale: f32::INFINITY,
            ..valid
        },
    ] {
        assert!(matches!(
            canvas.paint_with_depth_map(&stroke, profile(), invalid, &[[255; 4]]),
            Err(InkRasterError::InvalidDepthMap)
        ));
    }
    assert!(matches!(
        canvas.paint_with_depth_map(
            &stroke,
            profile(),
            InkRasterDepthContext {
                width: 8192,
                height: 8192,
                ..valid
            },
            &[]
        ),
        Err(InkRasterError::WorkLimit)
    ));
    assert!(matches!(
        canvas.paint_with_depth_map(
            &stroke,
            sdocx::InkRasterProfile::Pencil2V14 {
                inverse_scale: sdocx::InkRasterInverseScale::One
            },
            valid,
            &[[255; 4]]
        ),
        Err(InkRasterError::UnsupportedStroke(_))
    ));
    for _ in 0..300 {
        assert!(matches!(
            canvas.paint_with_depth_map(&stroke, profile(), valid, &[]),
            Err(InkRasterError::InvalidDepthMap)
        ));
    }
    assert!(canvas.pixels().iter().all(|&p| p == [255; 4]));
    canvas
        .paint_with_depth_map(&stroke, profile(), valid, &[[255, 0, 0, 0]])
        .unwrap();
    assert_native_frame(
        &canvas,
        "f964c37335eed11f6c945340e1c550aab20901d162f747f40638f27dd513d58e",
    );
}

#[test]
fn unsupported_profiles_invalid_channels_and_resource_failures_are_atomic() {
    let ctx = canvas_context(InkRasterOrigin::TopLeft, 1);
    let prior = vec![[255; 4]; ctx.pixel_count().unwrap()];
    let stroke = pencil(8., 0x8044aaee);
    let mut canvas = InkRasterCanvas::from_pixels(ctx, prior.clone()).unwrap();
    let mut rejected = stroke.clone();
    rejected.rendering.as_mut().unwrap().advanced_settings = None;
    for _ in 0..300 {
        assert!(matches!(
            canvas.paint(&rejected, profile()),
            Err(InkRasterError::UnsupportedStroke(_))
        ));
    }
    assert!(matches!(
        canvas.paint(
            &stroke,
            InkRasterProfile::ColoredPencilV4Host {
                pen_data_width: 0,
                pen_data_height: 1920
            }
        ),
        Err(InkRasterError::InvalidContext)
    ));
    assert!(matches!(
        canvas.paint(
            &stroke,
            InkRasterProfile::ColoredPencilV4Host {
                pen_data_width: 16_385,
                pen_data_height: 1080
            }
        ),
        Err(InkRasterError::InvalidContext)
    ));
    rejected = stroke.clone();
    rejected.pressures[0] = f64::NAN;
    assert!(matches!(
        canvas.paint(&rejected, profile()),
        Err(InkRasterError::InvalidStroke(_))
    ));
    rejected = stroke.clone();
    rejected.tilts.pop();
    assert!(matches!(
        canvas.paint(&rejected, profile()),
        Err(InkRasterError::InvalidStroke(_))
    ));
    rejected = stroke.clone();
    rejected.timestamps[0] = i64::MAX;
    assert!(matches!(
        canvas.paint(&rejected, profile()),
        Err(InkRasterError::InvalidStroke(_))
    ));
    rejected = stroke.clone();
    rejected.tilts[1] = f64::from(f32::MAX);
    assert!(matches!(
        canvas.paint(&rejected, profile()),
        Err(InkRasterError::InvalidStroke(_))
    ));
    rejected = stroke.clone();
    rejected.points.resize(4097, Point { x: 0., y: 0. });
    assert!(matches!(
        canvas.paint(&rejected, profile()),
        Err(InkRasterError::WorkLimit)
    ));
    rejected = stroke.clone();
    rejected.pen_width = 4.;
    assert!(matches!(
        canvas.paint(&rejected, profile()),
        Err(InkRasterError::InvalidStroke(_))
    ));
    assert_eq!(canvas.pixels(), prior);
    canvas.paint(&stroke, profile()).unwrap();
    assert_native_frame(
        &canvas,
        "f964c37335eed11f6c945340e1c550aab20901d162f747f40638f27dd513d58e",
    );
}

#[test]
fn raw_transform_and_unknown_metadata_masks_are_rejected_atomically() {
    let stroke = pencil(8., 0x8044aaee);
    let context = InkRasterContext {
        width: 256,
        height: 256,
        pixels_per_unit: 1,
        origin: InkRasterOrigin::TopLeft,
    };
    let mut canvas = InkRasterCanvas::new(context, [255; 4]).unwrap();
    for (property_mask, field_mask) in [
        (vec![0x80], vec![]),
        (vec![0, 4], vec![]),
        (vec![0, 0, 1], vec![]),
        (vec![], vec![1]),
        (vec![], vec![2]),
        (vec![], vec![0, 1]),
    ] {
        let mut rejected = stroke.clone();
        rejected.rendering.as_mut().unwrap().metadata = Some(
            serde_json::from_value(json!({
                "format_version": 0, "uuid": "", "modified_time_raw": 0,
                "bbox": {"x_min": 0., "y_min": 0., "x_max": 0., "y_max": 0.},
                "replay_timestamp_raw": 0, "resize_mode_raw": 0,
                "rotatable": false, "selectable": false, "movable": false,
                "visible": true, "replayable": false, "out_of_canvas_enabled": false,
                "template": false, "flip_enabled": false, "float_drawn_rect": false,
                "locked": false, "removable": true, "rotation_degrees": null,
                "property_mask": property_mask, "field_mask": field_mask,
                "fixed_trailing_data": [], "flexible_trailing_data": []
            }))
            .unwrap(),
        );
        assert!(matches!(
            canvas.paint(&rejected, profile()),
            Err(InkRasterError::UnsupportedStroke(_))
        ));
        assert!(canvas.pixels().iter().all(|p| *p == [255; 4]));
    }
    let mut control = InkRasterCanvas::new(context, [255; 4]).unwrap();
    control.paint(&stroke, profile()).unwrap();
    canvas.paint(&stroke, profile()).unwrap();
    assert_eq!(canvas.pixels(), control.pixels());
}

#[test]
fn exhausted_submission_budget_preserves_pixels() {
    let stroke = pencil(8., 0x8044aaee);
    let context = InkRasterContext {
        width: 1,
        height: 1,
        pixels_per_unit: 1,
        origin: InkRasterOrigin::TopLeft,
    };
    let mut canvas = InkRasterCanvas::new(context, [255; 4]).unwrap();
    for _ in 0..256 {
        canvas.paint(&stroke, profile()).unwrap();
    }
    let before = canvas.pixels().to_vec();
    assert!(matches!(
        canvas.paint(&stroke, profile()),
        Err(InkRasterError::WorkLimit)
    ));
    assert_eq!(canvas.pixels(), before);
}

#[test]
fn scale_change_preserves_prior_paint_and_matches_fresh_context() {
    let stroke = pencil(8., 0x8044aaee);
    let profile = profile();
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
            let mut fresh = InkRasterCanvas::from_pixels(canvas.context(), prior.clone()).unwrap();
            canvas.paint(&stroke, profile).unwrap();
            fresh.paint(&stroke, profile).unwrap();
            assert_eq!(canvas.pixels(), fresh.pixels());
            assert_ne!(canvas.pixels(), prior);
        }
    }
}
