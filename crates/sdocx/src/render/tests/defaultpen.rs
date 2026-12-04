#[cfg(feature = "pdf")]
use super::marker;
use super::{document, inkpen_v1_stroke, page_with_uncolored_stroke, render_objects};
#[cfg(feature = "pdf")]
use crate::render::{self, render_layout_page_replay_svg};
use crate::render::{RenderColorMode, RenderOptions, render_document_svg};
use crate::{BoundingBox, Color, Point, Stroke, StrokeProperties, StrokeRendering, StrokeStyle};
#[cfg(feature = "pdf")]
use crate::{Document, layout_document};

#[test]
fn defaultpen_tool_four_uses_the_captured_tool_three_paint() {
    let mut stroke = inkpen_v1_stroke();
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.DefaultPen".into());
    rendering.tool_type_raw = 3;
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.clone().into()];
    let tool_three = document(page.clone());
    stroke.rendering.as_mut().unwrap().tool_type_raw = 4;
    page.objects = vec![stroke.into()];
    let tool_four = document(page);
    let options = RenderOptions::default();
    let svg_three = &render_document_svg(&tool_three, &options)[0].svg;
    let svg_four = &render_document_svg(&tool_four, &options)[0].svg;
    assert_eq!(svg_three, svg_four);
    assert!(svg_four.contains("<circle"));
    #[cfg(feature = "pdf")]
    {
        let contents = |source: &Document| {
            let bytes = crate::render_document_pdf(source, &options, &Default::default()).unwrap();
            let pdf = lopdf::Document::load_mem(&bytes).unwrap();
            pdf.get_page_content(*pdf.get_pages().values().next().unwrap())
                .unwrap()
        };
        assert_eq!(contents(&tool_three), contents(&tool_four));
    }
}

#[test]
fn defaultpen_public_replay_keeps_each_native_instance_in_source_order() {
    let native: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/defaultpen-saved-caller-native.json"
    ))
    .unwrap();
    let native = &native["cases"]["straight_curve_tool1_default"]["streams"]["draw_object_stroke"]
        ["values_f32_bits"];
    let native_values = native
        .as_array()
        .unwrap()
        .iter()
        .map(|value| {
            let value = value.as_str().unwrap();
            let bytes = std::array::from_fn(|index| {
                u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).unwrap()
            });
            f32::from_le_bytes(bytes)
        })
        .collect::<Vec<_>>();
    let expected = native_values
        .as_chunks::<3>()
        .0
        .iter()
        .map(|triple| [triple[0], triple[1], triple[2]])
        .collect::<Vec<_>>();
    let points = [(0., 0.), (10., 0.), (20., 0.), (30., 10.)];
    let stroke = Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.DefaultPen".into()),
            advanced_settings: None,
            tool_type_raw: 1,
            properties: StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: true,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: StrokeStyle {
                color_argb: Some(0x0033_6699),
                pen_size: Some(10.),
                stroke_type_raw: Some(0),
                color_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: points.iter().map(|&(x, y)| Point { x, y }).collect(),
        pressures: vec![0.25, 0.5, 0.75, 1.],
        timestamps: vec![10, 20, 30, 40],
        tilts: vec![0.; 4],
        orientations: vec![0.; 4],
        color: Some(Color {
            r: 0x33,
            g: 0x66,
            b: 0x99,
        }),
        pen_width: 10.,
    };
    let rendered = render_objects(vec![stroke.into()], true);
    let xml = roxmltree::Document::parse(&rendered).unwrap();
    let circles = xml
        .descendants()
        .filter(|node| node.has_tag_name("circle"))
        .collect::<Vec<_>>();
    assert_eq!(circles.len(), expected.len());
    assert!(
        circles
            .iter()
            .all(|node| node.attribute("fill") == Some("#336699"))
    );
    assert!(
        circles
            .iter()
            .all(|node| node.attribute("data-replay-part") == Some("4"))
    );
    for (node, expected) in circles.iter().zip(expected) {
        for (attribute, value) in [("cx", expected[0]), ("cy", expected[1]), ("r", expected[2])] {
            let actual = node.attribute(attribute).unwrap().parse::<f32>().unwrap();
            assert!(
                (actual - value).abs() <= 0.000_051,
                "public SVG {attribute}={actual} differs from native callback {value}"
            );
        }
    }
    assert!(xml.descendants().any(
            |node| node.has_tag_name("g") && node.attribute("data-replay-stroke") == Some("0")
        ));
}

#[cfg(feature = "pdf")]
#[test]
fn defaultpen_scale_profile_matches_native_controls_and_preserves_replay() {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    use std::io::Read;
    assert!(RenderOptions::default().defaultpen_output_scale.is_none());
    #[cfg(feature = "serde")]
    {
        let mut old = serde_json::to_value(RenderOptions::default()).unwrap();
        old.as_object_mut()
            .unwrap()
            .remove("defaultpen_output_scale");
        let options: RenderOptions = serde_json::from_value(old).unwrap();
        assert!(options.defaultpen_output_scale.is_none());
        for profile in [
            render::DefaultPenOutputScale::Half,
            render::DefaultPenOutputScale::One,
            render::DefaultPenOutputScale::Two,
            render::DefaultPenOutputScale::Four,
            render::DefaultPenOutputScale::Eight,
        ] {
            let value = RenderOptions {
                defaultpen_output_scale: Some(profile),
                ..RenderOptions::default()
            };
            let encoded = serde_json::to_string(&value).unwrap();
            let decoded: RenderOptions = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded.defaultpen_output_scale, Some(profile));
        }
    }
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/defaultpen-scale-native.json"
    ))
    .unwrap();
    let mut checked = 0;
    for (name, case) in fixture["cases"].as_object().unwrap() {
        let input = &case["input"];
        assert_eq!(
            input["pen_name"],
            "com.samsung.android.sdk.pen.pen.preload.DefaultPen"
        );
        let tool = input["tool_type"].as_u64().unwrap();
        assert!((1..=4).contains(&tool));
        assert_eq!(input["stroke_type"], 0);
        assert_eq!(input["curve_enabled"], true);
        assert_eq!(input["advanced_getter_pointer_nonnull"], false);
        let argb = u32::from_str_radix(case["paint_argb"].as_str().unwrap(), 16).unwrap();
        let f = |v: &serde_json::Value| {
            let hex = v.as_str().unwrap();
            f32::from_le_bytes(std::array::from_fn(|i| {
                u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()
            }))
        };
        let color_channels = [
            (argb >> 16) as u8,
            (argb >> 8) as u8,
            argb as u8,
            (argb >> 24) as u8,
        ];
        for (native, expected) in case["native_uniform_color_f32_bits"]
            .as_array()
            .unwrap()
            .iter()
            .zip(color_channels)
        {
            assert!(
                (f(native) - f32::from(expected) / 255.0).abs() < 0.000001,
                "{name} uniform color"
            );
        }
        let floats = |key: &str| {
            input[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| f(v) as f64)
                .collect::<Vec<_>>()
        };
        let mut stroke = marker(false, 0.0);
        stroke.points = input["points_f32_bits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| Point {
                x: f(&p[0]) as f64,
                y: f(&p[1]) as f64,
            })
            .collect();
        stroke.pressures = floats("pressure_f32_bits");
        stroke.tilts = floats("tilt_f32_bits");
        stroke.orientations = floats("orientation_f32_bits");
        stroke.timestamps = input["timestamps_i32"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect();
        stroke.pen_width = f(&input["pen_size_f32_bits"]);
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.DefaultPen".into());
        rendering.advanced_settings = None;
        rendering.tool_type_raw = tool as u16;
        rendering.properties.compressed = true;
        rendering.properties.binary_added = false;
        rendering.style.pen_size = Some(stroke.pen_width);
        rendering.style.stroke_type_raw = Some(0);
        rendering.style.color_type_raw = Some(0);
        rendering.style.color_argb = Some(argb);
        stroke.color = Some(Color {
            r: (argb >> 16) as u8,
            g: (argb >> 8) as u8,
            b: argb as u8,
        });
        let mut page = page_with_uncolored_stroke();
        page.width = 64;
        page.height = 32;
        page.objects = vec![stroke.into()];
        let document = document(page);
        let (scale, profile) = match name.rsplit_once('-').unwrap().1 {
            "half" => (0.5, render::DefaultPenOutputScale::Half),
            "1" => (1.0, render::DefaultPenOutputScale::One),
            "2" => (2.0, render::DefaultPenOutputScale::Two),
            "4" => (4.0, render::DefaultPenOutputScale::Four),
            "8" => (8.0, render::DefaultPenOutputScale::Eight),
            _ => panic!("unexpected capture scale"),
        };
        let mut options = RenderOptions::default();
        let baseline = render_document_svg(&document, &options).remove(0);
        let stream_hex = case["stream_hex"].as_str().unwrap();
        let stream: Vec<u8> = (0..stream_hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&stream_hex[i..i + 2], 16).unwrap())
            .collect();
        assert_eq!(
            format!("{:x}", Sha256::digest(&stream)),
            case["stream_sha256"].as_str().unwrap()
        );
        let native_values: Vec<f32> = stream
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| f32::from_le_bytes(*v))
            .collect();
        let xml = roxmltree::Document::parse(&baseline.svg).unwrap();
        let circles: Vec<_> = xml
            .descendants()
            .filter(|node| node.has_tag_name("circle"))
            .collect();
        assert_eq!(
            circles.len() * 3,
            native_values.len(),
            "{name} stream length"
        );
        for (circle, native) in circles.iter().zip(native_values.as_chunks::<3>().0.iter()) {
            for (attr, expected) in ["cx", "cy", "r"].into_iter().zip(native) {
                let actual = circle.attribute(attr).unwrap().parse::<f32>().unwrap();
                assert!(
                    (actual - expected).abs() < 0.0001,
                    "{name} {attr}: {actual} != {expected}"
                );
            }
        }
        let projection: Vec<f64> = case["projection"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect();
        assert_eq!(
            projection,
            [
                2.0 / 128.0,
                0.0,
                0.0,
                0.0,
                0.0,
                2.0 / 64.0,
                0.0,
                0.0,
                0.0,
                0.0,
                1.0,
                0.0,
                -1.0,
                -1.0,
                0.0,
                1.0
            ]
        );
        let baseline_pdf =
            crate::render_document_pdf(&document, &options, &Default::default()).unwrap();
        let layout = layout_document(&document);
        let replay = render_layout_page_replay_svg(&document, &layout, 0, &options).unwrap();
        options.defaultpen_output_scale = Some(profile);
        let candidate = render_document_svg(&document, &options).remove(0);
        let candidate_pdf =
            crate::render_document_pdf(&document, &options, &Default::default()).unwrap();
        assert_eq!(
            replay.svg,
            render_layout_page_replay_svg(&document, &layout, 0, &options)
                .unwrap()
                .svg
        );
        let compressed = base64::engine::general_purpose::STANDARD
            .decode(case["rgba_zlib_base64"].as_str().unwrap())
            .unwrap();
        let mut native = Vec::new();
        flate2::read::ZlibDecoder::new(compressed.as_slice())
            .read_to_end(&mut native)
            .unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&native)),
            case["rgba_sha256"].as_str().unwrap()
        );
        let w = (64.0 * scale) as usize;
        let h = (32.0 * scale) as usize;
        let native_width = case["width"].as_u64().unwrap() as usize;
        let native_height = case["height"].as_u64().unwrap() as usize;
        assert_eq!(
            (native_width, native_height),
            ((128.0 * scale) as usize, (64.0 * scale) as usize)
        );
        assert_eq!(native.len(), native_width * native_height * 4);
        let measure = |svg: &str| {
            let tree = resvg::usvg::Tree::from_str(svg, &Default::default()).unwrap();
            let mut pixmap = resvg::tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(scale as f32, scale as f32),
                &mut pixmap.as_mut(),
            );
            let mut error = 0_u64;
            for y in 0..h {
                for x in 0..w {
                    let ni = (y * native_width + x) * 4;
                    let ai = (y * w + x) * 4;
                    let alpha = u32::from(native[ni + 3]);
                    for c in 0..3 {
                        let expected =
                            (u32::from(native[ni + c]) * alpha + 252 * (255 - alpha) + 127) / 255;
                        error += u64::from(pixmap.data()[ai + c].abs_diff(expected as u8));
                    }
                }
            }
            error
        };
        let before = measure(&baseline.svg);
        let after = measure(&candidate.svg);
        assert!(
            after < before,
            "{name}: candidate {after}, baseline {before}"
        );
        if let Some(dir) = std::env::var_os("SDOCX_DEFAULTPEN_SCALE_EXPORT") {
            let dir = std::path::Path::new(&dir);
            std::fs::write(dir.join(format!("{name}-baseline.pdf")), baseline_pdf).unwrap();
            std::fs::write(dir.join(format!("{name}-profile.pdf")), candidate_pdf).unwrap();
        }
        checked += 1;
    }
    assert_eq!(checked, 29);
}

#[test]
fn defaultpen_gradual_motion_is_visible_in_public_svg_and_pdf() {
    let points = [(0., 0.), (1., 1.), (2., 2.), (3., 3.), (4., 4.)];
    let stroke = Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.DefaultPen".into()),
            advanced_settings: None,
            tool_type_raw: 1,
            properties: StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: true,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: StrokeStyle {
                color_argb: Some(0x0033_6699),
                pen_size: Some(10.),
                stroke_type_raw: Some(0),
                color_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: points.iter().map(|&(x, y)| Point { x, y }).collect(),
        pressures: vec![0.5; 5],
        timestamps: vec![0, 1, 2, 3, 4],
        tilts: vec![0.; 5],
        orientations: vec![0.; 5],
        color: Some(Color {
            r: 0x33,
            g: 0x66,
            b: 0x99,
        }),
        pen_width: 10.,
    };
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.into()];
    let source = document(page);
    let svg = render_document_svg(&source, &RenderOptions::default())[0]
        .svg
        .clone();
    let xml = roxmltree::Document::parse(&svg).unwrap();
    let circles: Vec<_> = xml
        .descendants()
        .filter(|node| node.has_tag_name("circle"))
        .collect();
    let native: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/defaultpen-gradual-native.json"
    ))
    .unwrap();
    let expected = native["cases"]["gradual_diagonal"]["add_points"]
        .as_array()
        .unwrap();
    assert_eq!(circles.len(), expected.len());
    for (circle, point) in circles.iter().zip(expected) {
        for (index, attribute) in ["cx", "cy", "r"].iter().enumerate() {
            let actual: f32 = circle.attribute(*attribute).unwrap().parse().unwrap();
            let expected =
                point[index].as_f64().unwrap() as f32 + if index == 2 { 0.5 } else { 0.0 };
            assert!((actual - expected).abs() < 0.0001);
        }
    }
    #[cfg(feature = "pdf")]
    {
        let options = crate::PdfOptions::default();
        let bytes =
            crate::render_document_pdf(&source, &RenderOptions::default(), &options).unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let page_id = *pdf.get_pages().values().next().unwrap();
        let content = pdf.get_page_content(page_id).unwrap();
        let mut blank = page_with_uncolored_stroke();
        blank.objects.clear();
        let bytes =
            crate::render_document_pdf(&document(blank), &RenderOptions::default(), &options)
                .unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let page_id = *pdf.get_pages().values().next().unwrap();
        assert_ne!(content, pdf.get_page_content(page_id).unwrap());
    }
}

#[test]
fn defaultpen_threshold_equality_matches_native_svg_and_reaches_pdf() {
    let points = [(0., 0.), (10., 0.), (60., 0.), (100., 25.), (110., 30.)];
    let stroke = Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.DefaultPen".into()),
            advanced_settings: None,
            tool_type_raw: 1,
            properties: StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: true,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: StrokeStyle {
                color_argb: Some(0x0033_6699),
                pen_size: Some(10.),
                stroke_type_raw: Some(0),
                color_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: points.iter().map(|&(x, y)| Point { x, y }).collect(),
        pressures: vec![0.5; 5],
        timestamps: vec![0, 1, 2, 3, 4],
        tilts: vec![0.; 5],
        orientations: vec![0.; 5],
        color: Some(Color {
            r: 0x33,
            g: 0x66,
            b: 0x99,
        }),
        pen_width: 10.,
    };
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.into()];
    let source = document(page);
    let svg = render_document_svg(&source, &RenderOptions::default())[0]
        .svg
        .clone();
    let xml = roxmltree::Document::parse(&svg).unwrap();
    let circles: Vec<_> = xml
        .descendants()
        .filter(|node| node.has_tag_name("circle"))
        .collect();
    let native: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/defaultpen-threshold-native.json"
    ))
    .unwrap();
    let expected = native["cases"]["tool1_equal"]["add_points"]
        .as_array()
        .unwrap();
    assert_eq!(circles.len(), expected.len());
    for (circle, point) in circles.iter().zip(expected) {
        for (index, attribute) in ["cx", "cy", "r"].iter().enumerate() {
            let actual: f32 = circle.attribute(*attribute).unwrap().parse().unwrap();
            let expected =
                point[index].as_f64().unwrap() as f32 + if index == 2 { 0.5 } else { 0.0 };
            assert!((actual - expected).abs() < 0.0001);
        }
    }
    #[cfg(feature = "pdf")]
    {
        let options = crate::PdfOptions::default();
        let bytes =
            crate::render_document_pdf(&source, &RenderOptions::default(), &options).unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let page_id = *pdf.get_pages().values().next().unwrap();
        let content = pdf.get_page_content(page_id).unwrap();
        let mut blank = page_with_uncolored_stroke();
        blank.objects.clear();
        let bytes =
            crate::render_document_pdf(&document(blank), &RenderOptions::default(), &options)
                .unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let page_id = *pdf.get_pages().values().next().unwrap();
        assert_ne!(content, pdf.get_page_content(page_id).unwrap());
    }
}

#[test]
fn defaultpen_terminal_only_cases_replay_at_the_terminal_event() {
    for (points, terminal_part) in [
        (vec![(0., 0.), (10., 0.)], 2),
        (vec![(0., 0.), (0., 0.), (0., 0.), (0., 0.)], 4),
    ] {
        let mut stroke = Stroke {
            rendering: Some(StrokeRendering {
                metadata: None,
                pen_name: Some("com.samsung.android.sdk.pen.pen.preload.DefaultPen".into()),
                advanced_settings: Some("anything".into()),
                tool_type_raw: 2,
                properties: StrokeProperties {
                    compressed: true,
                    replay_only: false,
                    stylus_channels: false,
                    eraser: false,
                    fixed_width: false,
                    millisecond_timestamps: false,
                    top_layer_pen: false,
                    alpha_lock: false,
                    binary_added: true,
                    generated: false,
                    fixed_opacity: false,
                    rainbow_effect: false,
                    straighten: false,
                    reveal_mode: false,
                },
                style: StrokeStyle {
                    pen_size: Some(10.),
                    color_argb: Some(0xff00_0000),
                    color_type_raw: Some(0),
                    stroke_type_raw: Some(0),
                    ..StrokeStyle::default()
                },
            }),
            bbox: BoundingBox::default(),
            points: points.iter().map(|&(x, y)| Point { x, y }).collect(),
            pressures: vec![1.; points.len()],
            timestamps: (0..points.len() as i64).collect(),
            tilts: vec![0.; points.len()],
            orientations: vec![0.; points.len()],
            color: Some(Color { r: 0, g: 0, b: 0 }),
            pen_width: 10.,
        };
        // Keep the stored curve bit explicit even though these terminal-only
        // captures produce one native EndPen stamp in either mode.
        stroke.rendering.as_mut().unwrap().properties.compressed = true;
        let svg = render_objects(vec![stroke.into()], true);
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let circles = xml
            .descendants()
            .filter(|node| node.has_tag_name("circle"))
            .collect::<Vec<_>>();
        assert_eq!(circles.len(), 1);
        let part = terminal_part.to_string();
        assert_eq!(
            circles[0].attribute("data-replay-part"),
            Some(part.as_str())
        );
        let expected = (0.0, 0.0);
        assert_eq!(
            circles[0].attribute("cx").unwrap().parse::<f32>().unwrap(),
            expected.0
        );
        assert_eq!(
            circles[0].attribute("cy").unwrap().parse::<f32>().unwrap(),
            expected.1
        );
    }
}

#[test]
fn defaultpen_keeps_theme_foreground_adaptation() {
    let mut stroke = Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.DefaultPen".into()),
            advanced_settings: None,
            tool_type_raw: 1,
            properties: StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: true,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: StrokeStyle {
                color_argb: Some(0xff00_0000),
                pen_size: Some(10.),
                color_type_raw: Some(0),
                stroke_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: vec![Point { x: 0., y: 0. }, Point { x: 10., y: 0. }],
        pressures: vec![1.; 2],
        timestamps: vec![0, 10],
        tilts: vec![0.; 2],
        orientations: vec![0.; 2],
        color: Some(Color { r: 0, g: 0, b: 0 }),
        pen_width: 10.,
    };
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.clone().into()];
    let svg = render_document_svg(
        &document(page),
        &RenderOptions {
            color_mode: RenderColorMode::Dark,
            ..Default::default()
        },
    )[0]
    .svg
    .clone();
    assert!(svg.contains(r##"fill="#ffffff""##));

    // A caller-edited Stroke.color remains the public paint override even
    // when the native style ARGB retained its earlier RGB channels.
    stroke.color = Some(Color { r: 255, g: 0, b: 0 });
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.into()];
    let svg = render_document_svg(&document(page), &RenderOptions::default())[0]
        .svg
        .clone();
    assert!(svg.contains(r##"fill="#ff0000""##));
}
