use super::{
    RenderOptions, SimpleBrushRenderProfile, render_document_svg, render_layout_page_replay_svg,
};
use crate::ink::simplebrush::{
    Profile::{HostV25, TwoPixelsPerPageUnit},
    prepare_native_stroke,
};
use crate::{
    BoundingBox, Color, Document, Page, Point, Stroke, StrokeProperties, StrokeRendering,
    StrokeStyle, layout_document,
};
use sha2::Digest;

fn stroke() -> Stroke {
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.Brush".into()),
            advanced_settings: None,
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
                color_argb: Some(0x8044_aaee),
                pen_size: Some(8.0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: vec![
            Point { x: 10.0, y: 20.0 },
            Point { x: 20.0, y: 20.0 },
            Point { x: 30.0, y: 25.0 },
        ],
        pressures: vec![0.5, 0.25, 0.75],
        timestamps: vec![],
        tilts: vec![],
        orientations: vec![],
        color: Some(Color {
            r: 0x12,
            g: 0x34,
            b: 0x56,
        }),
        pen_width: 8.0,
    }
}

fn document(stroke: Stroke) -> Document {
    Document {
        pages: vec![Page {
            uuid: "simplebrush".into(),
            width: 100,
            height: 100,
            content_bbox: BoundingBox::default(),
            background_color: None,
            template: None,
            background: Default::default(),
            objects: vec![stroke.into()],
        }],
        metadata: Default::default(),
    }
}

fn options() -> RenderOptions {
    RenderOptions {
        simplebrush_profile: Some(SimpleBrushRenderProfile::HostV25),
        ..RenderOptions::default()
    }
}

#[test]
fn compressed_frame_reaches_opted_in_dispatch() {
    let mut fixed = Vec::new();
    fixed.extend_from_slice(&3_u16.to_le_bytes());
    fixed.extend_from_slice(&10_f64.to_le_bytes());
    fixed.extend_from_slice(&20_f64.to_le_bytes());
    for word in [320_u16, 0, 320, 160] {
        fixed.extend_from_slice(&word.to_le_bytes());
    }
    fixed.extend_from_slice(&0.5_f32.to_le_bytes());
    for word in [0x8400_u16, 0x0800] {
        fixed.extend_from_slice(&word.to_le_bytes());
    }
    fixed.extend_from_slice(&0_i32.to_le_bytes());
    for word in [1_u16, 1, 2] {
        fixed.extend_from_slice(&word.to_le_bytes());
    }
    let size = 14 + fixed.len();
    let mut payload =
        include_bytes!("../../tests/fixtures/native/render_brush/stroke_channels_prefix.bin")
            .to_vec();
    payload.extend_from_slice(&(size as u32).to_le_bytes());
    payload.extend_from_slice(&1_i16.to_le_bytes());
    payload.extend_from_slice(&0_u32.to_le_bytes());
    payload.extend_from_slice(&[2, 1, 4, 0]);
    payload.extend_from_slice(&fixed);
    let mut decoded =
        crate::decode::decode_stroke(&payload, &crate::ParseLimits::default()).unwrap();
    assert_eq!(decoded.points, stroke().points);
    assert_eq!(decoded.pressures, stroke().pressures);
    assert_eq!(decoded.timestamps, [0, 1, 2]);
    let rendering = decoded.rendering.as_mut().unwrap();
    rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Brush".into());
    rendering.style.pen_size = Some(8.0);
    rendering.style.color_argb = Some(0x8044_aaee);
    decoded.pen_width = 8.0;
    assert!(prepare_native_stroke(&decoded, HostV25, 32_768).is_ok());
    let doc = document(decoded);
    assert_ne!(
        render_document_svg(&doc, &options())[0].svg,
        render_document_svg(&doc, &RenderOptions::default())[0].svg
    );
}

#[test]
fn size_four_admits_three_and_four_points() {
    let mut source = stroke();
    source.pen_width = 4.0;
    source.rendering.as_mut().unwrap().style.pen_size = Some(4.0);
    let doc = document(source.clone());
    assert_ne!(
        render_document_svg(&doc, &options()).remove(0).svg,
        render_document_svg(&doc, &RenderOptions::default())
            .remove(0)
            .svg
    );
    source.points.push(Point { x: 39.0, y: 31.0 });
    source.pressures.push(f64::from(0.4_f32));
    let doc = document(source);
    assert_ne!(
        render_document_svg(&doc, &options()).remove(0).svg,
        render_document_svg(&doc, &RenderOptions::default())
            .remove(0)
            .svg
    );
}

#[test]
fn size_sixteen_admits_five_points() {
    let mut source = stroke();
    source.pen_width = 16.0;
    source.rendering.as_mut().unwrap().style.pen_size = Some(16.0);
    assert!(prepare_native_stroke(&source, HostV25, 32_768).is_ok());
    source.points.push(Point { x: 39.0, y: 31.0 });
    source.pressures.push(f64::from(0.4_f32));
    assert!(prepare_native_stroke(&source, HostV25, 32_768).is_ok());
    source.points.push(Point { x: 45.0, y: 35.0 });
    source.pressures.push(f64::from(0.4_f32));
    assert!(prepare_native_stroke(&source, HostV25, 32_768).is_ok());
    let doc = document(source);
    assert_ne!(
        render_document_svg(&doc, &options()).remove(0).svg,
        render_document_svg(&doc, &RenderOptions::default())
            .remove(0)
            .svg
    );
}

#[test]
fn profile_accepts_six_points_across_captured_sizes() {
    let mut source = stroke();
    for point in [
        Point { x: 39.0, y: 31.0 },
        Point { x: 45.0, y: 35.0 },
        Point { x: 52.0, y: 39.0 },
    ] {
        source.points.push(point);
        source.pressures.push(f64::from(0.4_f32));
    }
    for size in [4.0, 8.0, 12.0, 16.0] {
        source.pen_width = size;
        source.rendering.as_mut().unwrap().style.pen_size = Some(size);
        assert!(prepare_native_stroke(&source, HostV25, 32_768).is_ok());
    }
    for i in 6..320 {
        source.points.push(Point {
            x: 60.0 + (i as f64) * 8.0,
            y: 42.0,
        });
        source.pressures.push(f64::from(0.4_f32));
    }
    assert!(prepare_native_stroke(&source, HostV25, 32_768).is_ok());
    source.points.push(Point { x: 200.0, y: 42.0 });
    source.pressures.push(f64::from(0.4_f32));
    assert!(prepare_native_stroke(&source, HostV25, 32_768).is_err());
}

#[cfg(feature = "serde")]
#[test]
fn options_default_for_legacy_data_and_roundtrip_profile() {
    let mut legacy = serde_json::to_value(RenderOptions::default()).unwrap();
    legacy
        .as_object_mut()
        .unwrap()
        .remove("simplebrush_profile");
    let restored: RenderOptions = serde_json::from_value(legacy).unwrap();
    assert_eq!(restored.simplebrush_profile, None);
    let restored: RenderOptions =
        serde_json::from_value(serde_json::to_value(options()).unwrap()).unwrap();
    assert_eq!(
        restored.simplebrush_profile,
        Some(SimpleBrushRenderProfile::HostV25)
    );
}

#[test]
fn opted_in_paint_uses_explicit_color_and_unsupported_setting_falls_back() {
    let mut source = stroke();
    assert!(prepare_native_stroke(&source, HostV25, 32_768).is_ok());
    let doc = document(source.clone());
    let profiled = render_document_svg(&doc, &options()).remove(0).svg;
    let baseline = render_document_svg(&doc, &RenderOptions::default())
        .remove(0)
        .svg;
    assert_ne!(profiled, baseline);
    assert!(profiled.contains("#123456"));
    source.rendering.as_mut().unwrap().advanced_settings = Some(String::new());
    let empty_setting = document(source.clone());
    assert_eq!(
        render_document_svg(&empty_setting, &options())
            .remove(0)
            .svg,
        profiled
    );
    #[cfg(feature = "pdf")]
    assert_eq!(
        crate::render_document_pdf(&empty_setting, &options(), &Default::default()).unwrap(),
        crate::render_document_pdf(&doc, &options(), &Default::default()).unwrap()
    );
    source.rendering.as_mut().unwrap().advanced_settings = Some("1;".into());
    let literal_one = document(source.clone());
    assert_eq!(
        render_document_svg(&literal_one, &options()).remove(0).svg,
        profiled
    );
    #[cfg(feature = "pdf")]
    assert_eq!(
        crate::render_document_pdf(&literal_one, &options(), &Default::default()).unwrap(),
        crate::render_document_pdf(&doc, &options(), &Default::default()).unwrap()
    );
    source.rendering.as_mut().unwrap().advanced_settings = Some("2;".into());
    let unsupported = document(source);
    assert_eq!(
        render_document_svg(&unsupported, &options()).remove(0).svg,
        render_document_svg(&unsupported, &RenderOptions::default())
            .remove(0)
            .svg
    );
}

#[test]
fn replay_remains_on_generic_route() {
    let doc = document(stroke());
    let layout = layout_document(&doc);
    let profiled = render_layout_page_replay_svg(&doc, &layout, 0, &options())
        .unwrap()
        .svg;
    let baseline = render_layout_page_replay_svg(&doc, &layout, 0, &RenderOptions::default())
        .unwrap()
        .svg;
    assert_eq!(profiled, baseline);
    assert!(profiled.contains("data-replay-part"));
}

#[test]
fn descendant_stroke_remains_on_generic_route() {
    let mut doc = document(stroke());
    assert!(
        render_document_svg(&doc, &options())[0]
            .svg
            .contains("radialGradient")
    );
    let content = &mut doc.pages[0].objects[0].content;
    *content = crate::PageObjectContent::Descendant(Box::new(content.clone()));

    let baseline = render_document_svg(&doc, &RenderOptions::default())
        .remove(0)
        .svg;
    assert!(baseline.contains("#123456"));
    assert_eq!(
        render_document_svg(&doc, &options()).remove(0).svg,
        baseline
    );
}

#[test]
fn unsupported_effects_types_and_channels_use_whole_stroke_fallback() {
    let mutations: &[fn(&mut Stroke)] = &[
        |s| s.rendering.as_mut().unwrap().properties.rainbow_effect = true,
        |s| s.rendering.as_mut().unwrap().properties.fixed_opacity = true,
        |s| s.rendering.as_mut().unwrap().properties.stylus_channels = true,
        |s| s.rendering.as_mut().unwrap().style.stroke_type_raw = Some(1),
        |s| s.rendering.as_mut().unwrap().style.color_type_raw = Some(1),
        |s| {
            s.pressures.pop();
        },
        |s| s.tilts = vec![0.0],
        |s| s.orientations = vec![0.0, f64::NAN, 0.0],
        |s| s.pressures[1] = f64::INFINITY,
    ];
    for mutate in mutations {
        let mut source = stroke();
        mutate(&mut source);
        assert!(prepare_native_stroke(&source, HostV25, 32_768).is_err());
        let doc = document(source);
        assert_eq!(
            render_document_svg(&doc, &options()).remove(0).svg,
            render_document_svg(&doc, &RenderOptions::default())
                .remove(0)
                .svg
        );
    }
}

#[test]
fn stamp_extent_rejection_keeps_fallback_and_following_gradient_ids() {
    fn children(svg: &str) -> Vec<&str> {
        roxmltree::Document::parse(svg)
            .unwrap()
            .root_element()
            .children()
            .filter(|node| node.is_element())
            .map(|node| &svg[node.range()])
            .collect()
    }

    let following = stroke();
    let mut edge = following.clone();
    for point in &mut edge.points {
        point.x += 9_999_970.0;
    }
    // Keep the stroke in the viewport while its stamp extents cross the paint limit.
    let prepared = prepare_native_stroke(&edge, HostV25, 32_768).unwrap();
    let mut right_edges = prepared
        .samples
        .into_iter()
        .map(|[x, _, radius]| f64::from(x) + f64::from(radius));
    assert!(right_edges.next().unwrap() < 10_000_000.0);
    assert!(right_edges.any(|extent| extent > 10_000_000.0));

    let at_wide_viewport = |source| {
        let mut doc = document(source);
        doc.pages[0].width = 10_000_064;
        doc
    };
    let render =
        |doc: &Document, opts: &RenderOptions| render_document_svg(doc, opts).remove(0).svg;
    let mut mixed = at_wide_viewport(edge);
    let fallback = render(&mixed, &RenderOptions::default());
    let native = render(&at_wide_viewport(following.clone()), &options());
    mixed.pages[0].objects.push(following.into());
    let combined = render(&mixed, &options());

    assert!(fallback.contains("stroke=\"#123456\""));
    assert!(native.contains("<radialGradient"));
    let mut expected = children(&fallback);
    let native_children = children(&native);
    assert_eq!(expected.first(), native_children.first());
    expected.extend(native_children.into_iter().skip(1));
    assert_eq!(children(&combined), expected);
}

#[test]
fn rejected_vector_samples_do_not_mutate_scene_or_consume_definition_ids() {
    use super::vector::{Scene, Svg};

    let mut expected = Scene::new(Svg::new());
    let mut actual = Scene::new(Svg::new());
    let valid = [[10.0, 20.0, 3.0]];
    assert!(super::simplebrush::render(
        &mut expected,
        &valid,
        "#123456",
        None
    ));
    assert!(super::simplebrush::render(
        &mut actual,
        &valid,
        "#123456",
        None
    ));
    for invalid in [
        vec![],
        vec![[f32::NAN, 20.0, 3.0]],
        vec![[10.0, 20.0, 0.0]],
        vec![[10.0, 20.0, 3.0]; 32_769],
    ] {
        assert!(!super::simplebrush::render(
            &mut actual,
            &invalid,
            "#123456",
            None
        ));
    }
    assert!(!super::simplebrush::render(
        &mut actual,
        &valid,
        "invalid-color",
        None
    ));
    assert!(super::simplebrush::render(
        &mut expected,
        &valid,
        "#123456",
        None
    ));
    assert!(super::simplebrush::render(
        &mut actual,
        &valid,
        "#123456",
        None
    ));
    assert_eq!(actual.finish(), expected.finish());
}

#[test]
fn stamp_budget_is_cumulative_and_rejection_is_atomic() {
    use super::vector::{Scene, Svg};
    use std::cell::Cell;

    fn render_one(source: &Stroke, remaining: &Cell<usize>, profile: bool, scaled: bool) -> String {
        let doc = document(source.clone());
        let theme = super::RenderTheme::resolve(
            &doc.pages[0],
            &doc.metadata,
            RenderOptions::default().color_mode,
        );
        let mut scene = Scene::new(Svg::new());
        let mut session = crate::ink::calligraphy::CalligraphySession::new();
        let options = RenderOptions {
            simplebrush_profile: profile.then_some(SimpleBrushRenderProfile::HostV25),
            simplebrush_two_pixels_per_page_unit: scaled,
            ..RenderOptions::default()
        };
        let budgets = super::RenderBudgets::new(&options);
        budgets.simplebrush_remaining_stamps.set(remaining.get());
        budgets
            .simplebrush_long_remaining_stamps
            .set(remaining.get());
        super::render_stroke(
            &mut scene,
            source,
            theme,
            super::PageStrokeTarget::Canonical {
                page_size: [100, 100],
                replay_index: None,
                slice: None,
            },
            &mut session,
            &super::BrushPolicy::new(&options),
            &budgets,
        );
        remaining.set(if scaled && !profile && source.points.len() > 128 {
            budgets.simplebrush_long_remaining_stamps.get()
        } else {
            budgets.simplebrush_remaining_stamps.get()
        });
        scene.finish()
    }

    let mut source = stroke();
    let mut small = source.clone();
    for i in 3..224 {
        source.points.push(Point {
            x: (i * 8) as f64,
            y: (4 + i % 3 * 4) as f64,
        });
        source.pressures.push(f64::from(0.4_f32));
    }
    let count = prepare_native_stroke(&source, HostV25, 32_768)
        .unwrap()
        .samples
        .len();
    small.points[1] = Point { x: 12.0, y: 20.0 };
    small.points[2] = Point { x: 14.0, y: 20.0 };
    let small_count = prepare_native_stroke(&small, HostV25, 32_768)
        .unwrap()
        .samples
        .len();
    assert!(small_count < count);

    let budget = Cell::new(count + small_count);
    let native = render_one(&source, &budget, true, false);
    assert_eq!(budget.get(), small_count);
    let rejected = render_one(&source, &budget, true, false);
    assert_eq!(
        budget.get(),
        small_count,
        "rejection must not consume budget"
    );
    assert_eq!(
        rejected,
        render_one(&source, &Cell::new(0), false, false),
        "an exhausted stroke must use the entire generic fallback"
    );
    assert_ne!(native, rejected);
    let small_native = render_one(&small, &budget, true, false);
    assert_eq!(budget.get(), 0);
    assert_ne!(
        small_native,
        render_one(&small, &Cell::new(0), false, false)
    );

    // A new page composition starts with a fresh budget.
    let fresh_page_budget = Cell::new(count + small_count);
    assert_eq!(render_one(&source, &fresh_page_budget, true, false), native);
    assert_eq!(fresh_page_budget.get(), small_count);

    for point_count in [129, 256] {
        let mut long = stroke();
        long.points = (0..point_count)
            .map(|i| Point {
                x: 10.0 + 2.0 * i as f64,
                y: 20.0 + 2.0 * (i % 5) as f64,
            })
            .collect();
        long.pressures = vec![0.5; point_count];
        long.pen_width = 12.0;
        long.rendering.as_mut().unwrap().style.pen_size = Some(12.0);
        let n = prepare_native_stroke(&long, TwoPixelsPerPageUnit, 32_768)
            .unwrap()
            .samples
            .len();
        let budget = Cell::new(n - 1);
        let rejected = render_one(&long, &budget, false, true);
        assert_eq!(budget.get(), n - 1);
        assert_eq!(rejected, render_one(&long, &Cell::new(0), false, false));
        let budget = Cell::new(n);
        assert_ne!(render_one(&long, &budget, false, true), rejected);
        assert_eq!(budget.get(), 0);
    }

    source.points.truncate(32);
    source.pressures.truncate(32);
    source.pen_width = 12.0;
    source.rendering.as_mut().unwrap().style.pen_size = Some(12.0);
    let long_count = prepare_native_stroke(&source, HostV25, 32_768)
        .unwrap()
        .samples
        .len();
    let budget = Cell::new(long_count - 1);
    let rejected = render_one(&source, &budget, false, true);
    assert_eq!(budget.get(), long_count - 1);
    assert_eq!(rejected, render_one(&source, &Cell::new(0), false, false));
    let budget = Cell::new(long_count);
    let admitted = render_one(&source, &budget, false, true);
    assert_eq!(budget.get(), 0);
    assert_ne!(admitted, rejected);
}
#[cfg(feature = "pdf")]
#[test]
fn simplebrush_pdf_slice_scene_matches_full_page_across_stamp() {
    fn raster(svg: &str, height: u32) -> resvg::tiny_skia::Pixmap {
        let tree = resvg::usvg::Tree::from_str(svg, &Default::default()).unwrap();
        let mut pixels = resvg::tiny_skia::Pixmap::new(100, height).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixels.as_mut(),
        );
        pixels
    }

    let mut source = stroke();
    for point in &mut source.points {
        point.y += 30.0;
    }
    let paint = prepare_native_stroke(&source, HostV25, 32_768).unwrap();
    assert!(
        paint
            .samples
            .iter()
            .any(|sample| sample[1] - sample[2] < 50.0 && sample[1] + sample[2] > 50.0),
        "fixture must contain a stamp crossing the split"
    );
    let doc = document(source);
    let layout = layout_document(&doc);
    let page = &layout.pages[0];
    let requests = [
        super::PageSceneRequest::full_page(page),
        super::PageSceneRequest::sliced(page, 0, 50, true).unwrap(),
        super::PageSceneRequest::sliced(page, 50, 50, true).unwrap(),
    ];
    let mut cache = super::DocumentTextCache::default();
    let scenes = cache.render_layout_page_scene_requests(
        &doc,
        &requests,
        &options(),
        &super::fonts::FontBook::default(),
        &mut |_| {},
    );
    for scene in &scenes {
        assert!(
            scene.page.svg.contains("radialGradient"),
            "experimental route must be active"
        );
    }
    let vector_elements = |svg: &str| {
        let document = roxmltree::Document::parse(svg).unwrap();
        document
            .descendants()
            .filter(|node| node.has_tag_name("radialGradient") || node.has_tag_name("circle"))
            .map(|node| {
                let y = node.attribute("cy").unwrap().parse::<f64>().unwrap();
                let radius = node.attribute("r").unwrap().parse::<f64>().unwrap();
                let stops = node
                    .children()
                    .filter(|child| child.has_tag_name("stop"))
                    .map(|stop| {
                        format!(
                            "{:?}:{:?}:{:?}",
                            stop.attribute("offset"),
                            stop.attribute("stop-color"),
                            stop.attribute("stop-opacity")
                        )
                    })
                    .collect::<Vec<_>>();
                let signature = format!(
                    "{}:{:?}:{y}:{radius}:{stops:?}",
                    node.tag_name().name(),
                    node.attribute("cx")
                );
                (y, radius, signature)
            })
            .collect::<Vec<_>>()
    };
    let expected_vectors = vector_elements(&scenes[0].page.svg);
    assert_eq!(expected_vectors.len(), paint.samples.len() * 2);
    for (scene, (top, bottom)) in scenes[1..].iter().zip([(0.0, 50.0), (50.0, 100.0)]) {
        let visible: Vec<_> = expected_vectors
            .iter()
            .filter(|(y, radius, _)| y + radius >= top && y - radius <= bottom)
            .cloned()
            .collect();
        assert_eq!(vector_elements(&scene.page.svg), visible);
    }
    let full = raster(&scenes[0].page.svg, 100);
    let upper = raster(&scenes[1].page.svg, 50);
    let lower = raster(&scenes[2].page.svg, 50);
    let row_bytes = 100 * 4;
    for (name, actual, expected) in [
        ("upper", upper.data(), &full.data()[..50 * row_bytes]),
        ("lower", lower.data(), &full.data()[50 * row_bytes..]),
    ] {
        let differences: Vec<_> = actual
            .iter()
            .zip(expected)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .collect();
        let max = differences
            .iter()
            .map(|(_, (a, b))| a.abs_diff(**b))
            .max()
            .unwrap_or(0);
        eprintln!(
            "{name}: {} differing bytes, max {max}, first {:?}",
            differences.len(),
            differences.first()
        );
        // resvg may quantize the clipped gradient differently when the root
        // viewBox changes. Geometry is exact above; bound the residual pixels.
        assert!(
            max <= 8 && differences.len() <= 24,
            "{name}: {} differing channels, max {max}",
            differences.len()
        );
    }
}

#[cfg(feature = "pdf")]
#[test]
fn tool_zero_large_curve_svg_improves_against_native_frame() {
    for (size, native, max_error, support) in [
        (
            20.0,
            include_bytes!(
                "../../tests/fixtures/native/render_brush/simplebrush-tool0-multi-large-crop.alpha"
            ),
            1_200,
            462,
        ),
        (
            32.0,
            include_bytes!(
                "../../tests/fixtures/native/render_brush/simplebrush-tool0-size32-crop.alpha"
            ),
            1_500,
            698,
        ),
    ] {
        let mut input = stroke();
        input.rendering.as_mut().unwrap().tool_type_raw = 0;
        input.rendering.as_mut().unwrap().style.pen_size = Some(size);
        input.pen_width = size;
        input.color = Some(Color {
            r: 0x44,
            g: 0xaa,
            b: 0xee,
        });
        input.points = [(0., 4.), (8., 8.), (16., 4.), (24., 12.)]
            .into_iter()
            .map(|(x, y)| Point { x, y: 256. - y })
            .collect();
        input.pressures = vec![0.25, 0.5, 0.75, 1.0];
        let mut doc = document(input);
        doc.pages[0].width = 256;
        doc.pages[0].height = 256;
        let metrics = |options: &RenderOptions| {
            let layout = crate::layout_document(&doc);
            let request =
                crate::render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
            let svg = crate::render::DocumentTextCache::default()
                .render_layout_page_scene_requests(
                    &doc,
                    &[request],
                    options,
                    &crate::render::fonts::FontBook::default(),
                    &mut |_| {},
                )
                .remove(0)
                .page
                .svg;
            let tree = resvg::usvg::Tree::from_str(&svg, &Default::default()).unwrap();
            let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::identity(),
                &mut pixmap.as_mut(),
            );
            let mut error = 0_u64;
            let mut intersection = 0_usize;
            let mut union = 0_usize;
            for y in 0..48 {
                for x in 0..48 {
                    let expected = native[y * 48 + x];
                    let actual = pixmap.data()[((255 - y) * 256 + x) * 4 + 3];
                    error += u64::from(expected.abs_diff(actual));
                    intersection += usize::from(expected != 0 && actual != 0);
                    union += usize::from(expected != 0 || actual != 0);
                }
            }
            (error, intersection, union)
        };
        let profiled = metrics(&options());
        let fallback = metrics(&RenderOptions::default());
        eprintln!(
            "native alpha error, intersection, union: profile {profiled:?}, fallback {fallback:?}"
        );
        assert!(profiled.0 <= max_error && profiled.0 < fallback.0);
        assert_eq!((profiled.1, profiled.2), (support, support));
        assert!(profiled.1 > fallback.1);
    }
}

#[cfg(feature = "pdf")]
#[test]
fn tool_zero_short_terminal_svg_improves_against_native_frame() {
    for (second_x, third_x, third_y, native) in [
        (
            20.0,
            20.5,
            10.5,
            include_bytes!(
                "../../tests/fixtures/native/render_brush/simplebrush-tool0-short-terminal-crop.alpha"
            ),
        ),
        (
            11.5,
            12.0,
            10.0,
            include_bytes!(
                "../../tests/fixtures/native/render_brush/simplebrush-tool0-boundary-crop.alpha"
            ),
        ),
    ] {
        let mut input = stroke();
        input.rendering.as_mut().unwrap().tool_type_raw = 0;
        input.color = Some(Color {
            r: 0x44,
            g: 0xaa,
            b: 0xee,
        });
        input.points = [(10.0, 10.0), (second_x, 10.0), (third_x, third_y)]
            .into_iter()
            .map(|(x, y)| Point { x, y: 256.0 - y })
            .collect();
        input.pressures = vec![0.75, 0.25, 1.0];
        let mut doc = document(input);
        doc.pages[0].width = 256;
        doc.pages[0].height = 256;
        let error = |options: &RenderOptions| {
            let layout = crate::layout_document(&doc);
            let request =
                crate::render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
            let svg = crate::render::DocumentTextCache::default()
                .render_layout_page_scene_requests(
                    &doc,
                    &[request],
                    options,
                    &crate::render::fonts::FontBook::default(),
                    &mut |_| {},
                )
                .remove(0)
                .page
                .svg;
            let tree = resvg::usvg::Tree::from_str(&svg, &Default::default()).unwrap();
            let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::identity(),
                &mut pixmap.as_mut(),
            );
            (0..48)
                .flat_map(|y| (0..48).map(move |x| (x, y)))
                .map(|(x, y)| {
                    u64::from(
                        native[y * 48 + x].abs_diff(pixmap.data()[((255 - y) * 256 + x) * 4 + 3]),
                    )
                })
                .sum::<u64>()
        };
        let profile = error(&options());
        let fallback = error(&RenderOptions::default());
        eprintln!("profile {profile}, fallback {fallback}");
        assert!(profile < fallback);
    }
}

#[test]
fn tool_zero_unsupported_size_and_terminal_step_fall_back() {
    let mut input = stroke();
    input.rendering.as_mut().unwrap().tool_type_raw = 0;
    input.points[1] = Point { x: 11.0, y: 20.0 };
    input.points.push(Point { x: 30.5, y: 25.5 });
    input.pressures.push(0.5);
    let terminal = document(input.clone());
    assert_eq!(
        render_document_svg(&terminal, &options())[0].svg,
        render_document_svg(&terminal, &RenderOptions::default())[0].svg
    );
    input.points.pop();
    input.pressures.pop();
    input.pen_width = 33.0;
    input.rendering.as_mut().unwrap().style.pen_size = Some(33.0);
    let size = document(input);
    assert_eq!(
        render_document_svg(&size, &options())[0].svg,
        render_document_svg(&size, &RenderOptions::default())[0].svg
    );
}

#[test]
fn two_pixel_profile_is_explicit_and_conflicts_fall_back() {
    let doc = document(stroke());
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    let baseline = render_document_svg(&doc, &RenderOptions::default())[0]
        .svg
        .clone();
    let one = render_document_svg(&doc, &options())[0].svg.clone();
    let scaled = render_document_svg(&doc, &two)[0].svg.clone();
    assert_ne!(scaled, baseline);
    assert_ne!(scaled, one);
    let conflict = RenderOptions {
        simplebrush_profile: Some(SimpleBrushRenderProfile::HostV25),
        ..two.clone()
    };
    assert_eq!(render_document_svg(&doc, &conflict)[0].svg, baseline);
    for (tool, size, setting) in [
        (0, 2.99, None),
        (0, 32.01, None),
        (3, 2.99, None),
        (3, 32.01, None),
        (2, 2.99, None),
        (2, 32.01, None),
    ] {
        let mut unsupported = stroke();
        let rendering = unsupported.rendering.as_mut().unwrap();
        rendering.tool_type_raw = tool;
        rendering.advanced_settings = setting.map(str::to_owned);
        rendering.style.pen_size = Some(size);
        unsupported.pen_width = size;
        let unsupported = document(unsupported);
        assert_eq!(
            render_document_svg(&unsupported, &two)[0].svg,
            render_document_svg(&unsupported, &RenderOptions::default())[0].svg
        );
    }
    for tool in [0, 2, 3] {
        for setting in ["2;", "1", "1; "] {
            let mut unsupported = stroke();
            let rendering = unsupported.rendering.as_mut().unwrap();
            rendering.tool_type_raw = tool;
            rendering.advanced_settings = Some(setting.into());
            let unsupported = document(unsupported);
            assert_eq!(
                render_document_svg(&unsupported, &two)[0].svg,
                render_document_svg(&unsupported, &RenderOptions::default())[0].svg
            );
        }
    }
    let mut unsupported = stroke();
    unsupported.points = (0..257)
        .map(|i| Point {
            x: i as f64 * 2.0,
            y: 20.0,
        })
        .collect();
    unsupported.pressures = vec![0.5; 257];
    let unsupported = document(unsupported);
    assert_eq!(
        render_document_svg(&unsupported, &two)[0].svg,
        render_document_svg(&unsupported, &RenderOptions::default())[0].svg
    );
}

#[test]
fn two_pixel_tool_two_size_boundaries_reach_svg_and_pdf() {
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    for (tool, size) in [(2, 3.0), (2, 4.0), (2, 32.0), (3, 3.0), (3, 32.0)] {
        let mut source = stroke();
        source.rendering.as_mut().unwrap().tool_type_raw = tool;
        source.pen_width = size;
        source.rendering.as_mut().unwrap().style.pen_size = Some(size);
        let doc = document(source);
        assert_ne!(
            render_document_svg(&doc, &two)[0].svg,
            render_document_svg(&doc, &RenderOptions::default())[0].svg
        );
        #[cfg(feature = "pdf")]
        assert_ne!(
            crate::render_document_pdf(&doc, &two, &Default::default()).unwrap(),
            crate::render_document_pdf(&doc, &RenderOptions::default(), &Default::default())
                .unwrap()
        );
    }
}

#[test]
fn two_pixel_tool_three_three_point_gate_falls_back_outside_bounds() {
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    for count in [2, 4] {
        for size in [3.0, 32.0] {
            let mut source = stroke();
            source.points.truncate(count);
            source.pressures.truncate(count);
            if count == 4 {
                source.points.push(Point { x: 40.0, y: 20.0 });
                source.pressures.push(0.5);
            }
            source.pen_width = size;
            let rendering = source.rendering.as_mut().unwrap();
            rendering.tool_type_raw = 3;
            rendering.style.pen_size = Some(size);
            let doc = document(source);
            assert_eq!(
                render_document_svg(&doc, &two)[0].svg,
                render_document_svg(&doc, &RenderOptions::default())[0].svg
            );
        }
    }
    let mut source = stroke();
    source.pen_width = 3.0;
    let rendering = source.rendering.as_mut().unwrap();
    rendering.tool_type_raw = 3;
    rendering.style.pen_size = Some(3.0);
    let conflict = RenderOptions {
        simplebrush_profile: Some(SimpleBrushRenderProfile::HostV25),
        ..two.clone()
    };
    let eligible = document(source.clone());
    assert_eq!(
        render_document_svg(&eligible, &conflict)[0].svg,
        render_document_svg(&eligible, &RenderOptions::default())[0].svg
    );
    source.rendering.as_mut().unwrap().properties.rainbow_effect = true;
    let doc = document(source);
    assert_eq!(
        render_document_svg(&doc, &two)[0].svg,
        render_document_svg(&doc, &RenderOptions::default())[0].svg
    );
}

#[test]
fn two_pixel_tool_zero_and_three_match_two() {
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    for size in [8.0, 12.0, 20.0] {
        let mut source = stroke();
        source.pen_width = size;
        source.rendering.as_mut().unwrap().style.pen_size = Some(size);
        let reference = document(source.clone());
        let svg = render_document_svg(&reference, &two)[0].svg.clone();
        #[cfg(feature = "pdf")]
        let pdf = crate::render_document_pdf(&reference, &two, &Default::default()).unwrap();
        assert_ne!(
            svg,
            render_document_svg(&reference, &RenderOptions::default())[0].svg
        );
        for tool in [0, 3] {
            source.rendering.as_mut().unwrap().tool_type_raw = tool;
            let doc = document(source.clone());
            assert_eq!(render_document_svg(&doc, &two)[0].svg, svg);
            #[cfg(feature = "pdf")]
            assert_eq!(
                crate::render_document_pdf(&doc, &two, &Default::default()).unwrap(),
                pdf
            );
        }
    }
}

#[cfg(feature = "serde")]
#[test]
fn two_pixel_profile_deserializes_old_options_and_roundtrips() {
    let mut value = serde_json::to_value(RenderOptions::default()).unwrap();
    value
        .as_object_mut()
        .unwrap()
        .remove("simplebrush_two_pixels_per_page_unit");
    let old: RenderOptions = serde_json::from_value(value).unwrap();
    assert!(!old.simplebrush_two_pixels_per_page_unit);
    let value = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    let restored: RenderOptions =
        serde_json::from_value(serde_json::to_value(value).unwrap()).unwrap();
    assert!(restored.simplebrush_two_pixels_per_page_unit);
}

#[test]
fn two_pixel_profile_falls_back_for_replay_and_slices() {
    for tool in [0, 2, 3] {
        let mut source = stroke();
        source.pen_width = 3.0;
        source.rendering.as_mut().unwrap().style.pen_size = Some(3.0);
        source.rendering.as_mut().unwrap().tool_type_raw = tool;
        let doc = document(source);
        let layout = layout_document(&doc);
        let two = RenderOptions {
            simplebrush_two_pixels_per_page_unit: true,
            ..Default::default()
        };
        let baseline = RenderOptions::default();
        let replay = |options: &RenderOptions| {
            render_layout_page_replay_svg(&doc, &layout, 0, options)
                .unwrap()
                .svg
        };
        assert_eq!(replay(&two), replay(&baseline));
        #[cfg(feature = "pdf")]
        {
            let request = super::PageSceneRequest::sliced(&layout.pages[0], 0, 50, true).unwrap();
            let scene = |options: &RenderOptions| {
                super::DocumentTextCache::default()
                    .render_layout_page_scene_requests(
                        &doc,
                        &[request],
                        options,
                        &super::fonts::FontBook::default(),
                        &mut |_| {},
                    )
                    .remove(0)
                    .page
                    .svg
            };
            assert_eq!(scene(&two), scene(&baseline));
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn two_pixel_profile_reaches_direct_pdf() {
    let doc = document(stroke());
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    let render = |options: &RenderOptions| {
        crate::render_document_pdf(&doc, options, &Default::default()).unwrap()
    };
    assert_ne!(render(&two), render(&RenderOptions::default()));
    let conflict = RenderOptions {
        simplebrush_profile: Some(SimpleBrushRenderProfile::HostV25),
        ..two
    };
    assert_eq!(render(&conflict), render(&RenderOptions::default()));
}

#[test]
fn tool0_long_two_pixel_profile_boundaries() {
    let mut source = stroke();
    source.pen_width = 8.0;
    let rendering = source.rendering.as_mut().unwrap();
    rendering.style.pen_size = Some(8.0);
    rendering.tool_type_raw = 0;
    source.points = (0..64)
        .map(|i| Point {
            x: 25.0 + i as f64 * 0.75,
            y: 216.0 - [0, 2, 5, 7, 8, 7, 5, 2][i % 8] as f64,
        })
        .collect();
    source.pressures = (0..64).map(|i| [0.25, 0.5, 0.75, 1.0][i % 4]).collect();
    assert!(prepare_native_stroke(&source, HostV25, 32_768).is_ok());
    let long = prepare_native_stroke(&source, TwoPixelsPerPageUnit, 32_768).unwrap();
    assert!(prepare_native_stroke(&source, TwoPixelsPerPageUnit, long.samples.len() - 1).is_err());
    let mut paired = source.clone();
    paired.rendering.as_mut().unwrap().tool_type_raw = 2;
    assert_eq!(
        long.samples,
        prepare_native_stroke(&paired, TwoPixelsPerPageUnit, 32_768)
            .unwrap()
            .samples
    );
    let doc = document(source.clone());
    let paired_doc = document(paired);
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    let generic = RenderOptions::default();
    assert_eq!(
        render_document_svg(&doc, &two)[0].svg,
        render_document_svg(&paired_doc, &two)[0].svg
    );
    assert_ne!(
        render_document_svg(&doc, &two)[0].svg,
        render_document_svg(&doc, &generic)[0].svg
    );
    assert_ne!(
        render_document_svg(&doc, &options())[0].svg,
        render_document_svg(&doc, &generic)[0].svg
    );
    #[cfg(feature = "pdf")]
    assert_eq!(
        crate::render_document_pdf(&doc, &two, &Default::default()).unwrap(),
        crate::render_document_pdf(&paired_doc, &two, &Default::default()).unwrap()
    );
    let mut short_terminal = source.clone();
    let previous = short_terminal.points[62];
    short_terminal.points[63] = Point {
        x: previous.x + 0.5,
        y: previous.y + 0.5,
    };
    assert!(prepare_native_stroke(&short_terminal, TwoPixelsPerPageUnit, 32_768).is_ok());
    assert!(prepare_native_stroke(&short_terminal, HostV25, 32_768).is_err());
    let mut size3_terminal = short_terminal.clone();
    size3_terminal.pen_width = 3.0;
    size3_terminal.rendering.as_mut().unwrap().style.pen_size = Some(3.0);
    assert!(prepare_native_stroke(&size3_terminal, TwoPixelsPerPageUnit, 32_768).is_err());
    let short_doc = document(short_terminal);
    assert_ne!(
        render_document_svg(&short_doc, &two)[0].svg,
        render_document_svg(&short_doc, &generic)[0].svg
    );
    for i in 64..257 {
        source.points.push(Point {
            x: 25.0 + i as f64 * 0.75,
            y: 216.0 - [0, 2, 5, 7, 8, 7, 5, 2][i % 8] as f64,
        });
        source.pressures.push(0.25);
    }
    let boundary = document(source);
    assert_eq!(
        render_document_svg(&boundary, &two)[0].svg,
        render_document_svg(&boundary, &generic)[0].svg
    );
    #[cfg(feature = "pdf")]
    assert_eq!(
        crate::render_document_pdf(&boundary, &two, &Default::default()).unwrap(),
        crate::render_document_pdf(&boundary, &generic, &Default::default()).unwrap()
    );
}

#[test]
fn two_pixel_point_and_size_boundaries() {
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    for count in [
        2, 3, 4, 15, 16, 17, 32, 33, 64, 65, 66, 128, 129, 224, 256, 257,
    ] {
        for tool in [0, 2, 3] {
            for size in [2.99, 3.0, 3.01, 7.0, 8.0, 20.0, 21.0, 32.0] {
                let mut source = stroke();
                source.points = (0..count)
                    .map(|i| Point {
                        x: 10.0 + 4.0 * i as f64,
                        y: 20.0 + 2.0 * (i % 2) as f64,
                    })
                    .collect();
                source.pressures = vec![0.5; count];
                source.pen_width = size;
                let rendering = source.rendering.as_mut().unwrap();
                rendering.tool_type_raw = tool;
                rendering.style.pen_size = Some(size);
                let doc = document(source);
                let admitted = count <= 256
                    && (count == 3 && (3.0..=32.0).contains(&size)
                        || (8.0..=20.0).contains(&size)
                        || (tool == 0 && size == 3.0 && (4..=128).contains(&count)));
                let actual = &render_document_svg(&doc, &two)[0].svg;
                let fallback = &render_document_svg(&doc, &RenderOptions::default())[0].svg;
                assert_eq!(
                    actual != fallback,
                    admitted,
                    "count={count} tool={tool} size={size}"
                );
                if tool == 0 && size == 3.0 && count == 128 {
                    assert_eq!(render_document_svg(&doc, &options())[0].svg, *fallback);
                }
                #[cfg(feature = "pdf")]
                if tool == 0 && size == 3.0 && (count == 128 || count == 129) {
                    let generic = crate::render_document_pdf(
                        &doc,
                        &RenderOptions::default(),
                        &Default::default(),
                    )
                    .unwrap();
                    assert_eq!(
                        crate::render_document_pdf(&doc, &two, &Default::default()).unwrap()
                            != generic,
                        count == 128
                    );
                    assert_eq!(
                        crate::render_document_pdf(&doc, &options(), &Default::default()).unwrap(),
                        generic
                    );
                }
            }
        }
    }
}

#[test]
fn tool_zero_size_three_128_point_sample_budget_is_enforced() {
    let mut source = stroke();
    source.points = (0..128)
        .map(|i| Point {
            x: 25.0 + i as f64 * 0.75,
            y: 216.0 - [0, 2, 5, 7, 8, 7, 5, 2][i % 8] as f64,
        })
        .collect();
    source.pressures = vec![0.5; 128];
    source.pen_width = 3.0;
    let rendering = source.rendering.as_mut().unwrap();
    rendering.tool_type_raw = 0;
    rendering.style.pen_size = Some(3.0);
    let prepare = |budget| prepare_native_stroke(&source, TwoPixelsPerPageUnit, budget);
    let count = prepare(32_768).unwrap().samples.len();
    assert!(count > 0 && count <= 32_768);
    assert!(prepare(count - 1).is_err());
    assert_eq!(prepare(count).unwrap().samples.len(), count);
}

#[test]
fn size_three_128_point_controls_match_native_geometry() {
    for (alternate, expected) in [
        (
            false,
            "34ded7eff00633eb9c4ed50e5ba560514409e06d013a067e9579f3134846419c",
        ),
        (
            true,
            "0832767b289f873a734d880496a3acb5ef0228e3d99ecaf2ba053579b45d41bc",
        ),
    ] {
        let points: Vec<[f32; 2]> = (0..128)
            .map(|i| {
                if alternate {
                    [
                        27.0 + i as f32,
                        48.0 + [0, -3, -5, -4, 0, 5, 7, 3][i % 8] as f32,
                    ]
                } else {
                    [
                        25.0 + i as f32 * 0.75,
                        40.0 + [0, 2, 5, 7, 8, 7, 5, 2][i % 8] as f32,
                    ]
                }
            })
            .collect();
        let pressures: Vec<f32> = (0..128)
            .map(|i| {
                if alternate {
                    [1.0, 0.3, 0.6, 0.8, 0.4][i % 5]
                } else {
                    [0.25, 0.5, 0.75, 1.0][i % 4]
                }
            })
            .collect();
        let samples = crate::ink::simplebrush::generate(crate::ink::simplebrush::NativeInput {
            points: &points,
            pressures: &pressures,
            size: 3.0,
            tool_type: 0,
            curve_enabled: true,
            max_samples: 32_768,
        })
        .unwrap();
        let bytes: Vec<u8> = samples
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(format!("{:x}", sha2::Sha256::digest(bytes)), expected);
    }
}

#[test]
fn two_pixel_setting_aliases_match_null_svg_and_pdf() {
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    for (size, points) in [
        (12.0, [(32.0, 32.0), (42.0, 32.0), (52.0, 37.0)]),
        (20.0, [(80.0, 70.0), (65.0, 78.0), (48.0, 67.0)]),
    ] {
        for tool in [0, 2, 3] {
            let mut source = stroke();
            source.pen_width = size;
            source.points = points.into_iter().map(|(x, y)| Point { x, y }).collect();
            let rendering = source.rendering.as_mut().unwrap();
            rendering.style.pen_size = Some(size);
            rendering.tool_type_raw = tool;
            rendering.advanced_settings = None;
            let reference = document(source.clone());
            let svg = render_document_svg(&reference, &two)[0].svg.clone();
            assert_ne!(
                svg,
                render_document_svg(&reference, &RenderOptions::default())[0].svg
            );
            #[cfg(feature = "pdf")]
            let pdf = crate::render_document_pdf(&reference, &two, &Default::default()).unwrap();
            for setting in ["", "1;"] {
                source.rendering.as_mut().unwrap().advanced_settings = Some(setting.into());
                let doc = document(source.clone());
                assert_eq!(render_document_svg(&doc, &two)[0].svg, svg);
                #[cfg(feature = "pdf")]
                assert_eq!(
                    crate::render_document_pdf(&doc, &two, &Default::default()).unwrap(),
                    pdf
                );
            }
        }
    }
}

#[test]
fn tool_zero_three_point_two_pixel_bounds_and_fallback() {
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    for (size, admitted) in [
        (2.99, false),
        (3.0, true),
        (5.5, true),
        (32.0, true),
        (32.01, false),
    ] {
        let mut source = stroke();
        source.pen_width = size;
        let rendering = source.rendering.as_mut().unwrap();
        rendering.tool_type_raw = 0;
        rendering.style.pen_size = Some(size);
        let doc = document(source);
        let generic = RenderOptions::default();
        assert_eq!(
            render_document_svg(&doc, &two)[0].svg != render_document_svg(&doc, &generic)[0].svg,
            admitted
        );
        #[cfg(feature = "pdf")]
        assert_eq!(
            crate::render_document_pdf(&doc, &two, &Default::default()).unwrap()
                != crate::render_document_pdf(&doc, &generic, &Default::default()).unwrap(),
            admitted
        );
        if size == 3.0 {
            assert_eq!(
                render_document_svg(&doc, &options())[0].svg,
                render_document_svg(&doc, &generic)[0].svg
            );
        }
    }
    for count in [2, 4] {
        let mut source = stroke();
        source.points.truncate(count);
        source.pressures.truncate(count);
        if count == 4 {
            source.points.push(Point { x: 40.0, y: 20.0 });
            source.pressures.push(0.5);
        }
        source.pen_width = 3.0;
        let rendering = source.rendering.as_mut().unwrap();
        rendering.tool_type_raw = 0;
        rendering.style.pen_size = Some(3.0);
        let doc = document(source);
        assert_eq!(
            render_document_svg(&doc, &two)[0].svg
                != render_document_svg(&doc, &RenderOptions::default())[0].svg,
            count == 4
        );
        #[cfg(feature = "pdf")]
        assert_eq!(
            crate::render_document_pdf(&doc, &two, &Default::default()).unwrap()
                != crate::render_document_pdf(&doc, &RenderOptions::default(), &Default::default())
                    .unwrap(),
            count == 4
        );
    }
}

#[cfg(feature = "pdf")]
#[test]
fn exploratory_long_budget_preserves_short_export() {
    let mut long = stroke();
    long.points = (0..256)
        .map(|i| Point {
            x: 5.0 + (i % 64) as f64,
            y: 70.0 - (i / 64) as f64 * 18.0 - [0, 2, 5, 7, 8, 7, 5, 2][i % 8] as f64,
        })
        .collect();
    long.pressures = vec![0.5; 256];
    let count = prepare_native_stroke(&long, TwoPixelsPerPageUnit, 32768)
        .unwrap()
        .samples
        .len();
    assert!(count > 0 && count <= 4096, "{count}");
    let short = stroke();
    let options = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    let short_svg = render_document_svg(&document(short.clone()), &options)[0]
        .svg
        .clone();
    let mut doc = document(long.clone());
    let copies = 4096 / count + 2;
    doc.pages[0].objects = (0..copies).map(|_| long.clone().into()).collect();
    doc.pages[0].objects.push(short.clone().into());
    let svg = render_document_svg(&doc, &options)[0].svg.clone();
    let circles = |xml: &str| -> Vec<(String, String, String)> {
        roxmltree::Document::parse(xml)
            .unwrap()
            .descendants()
            .filter(|n| n.has_tag_name("circle"))
            .map(|n| {
                (
                    n.attribute("cx").unwrap().into(),
                    n.attribute("cy").unwrap().into(),
                    n.attribute("r").unwrap().into(),
                )
            })
            .collect()
    };
    let expected = circles(&short_svg);
    let observed = circles(&svg);
    assert_eq!(&observed[observed.len() - expected.len()..], expected);
    assert_eq!(observed.len(), (4096 / count) * count + expected.len());
    let pdf = crate::render_document_pdf(&doc, &options, &Default::default()).unwrap();
    let generic_pdf =
        crate::render_document_pdf(&doc, &RenderOptions::default(), &Default::default()).unwrap();
    assert_ne!(pdf, generic_pdf);
    let mut twice = doc.clone();
    twice.pages.push(doc.pages[0].clone());
    let both = render_document_svg(&twice, &options);
    assert_eq!(both[0].svg, both[1].svg);
    let twice_pdf = crate::render_document_pdf(&twice, &options, &Default::default()).unwrap();
    eprintln!(
        "samples={count} copies={copies} circles={} pdf={} two_page_pdf={}",
        observed.len(),
        pdf.len(),
        twice_pdf.len()
    );
}

#[test]
fn exploratory_long_and_short_budgets_are_independent_and_fallback_is_ordered() {
    let mut long = stroke();
    long.points = (0..256)
        .map(|i| Point {
            x: 5.0 + (i % 64) as f64,
            y: 70.0 - (i / 64) as f64 * 18.0 - [0, 2, 5, 7, 8, 7, 5, 2][i % 8] as f64,
        })
        .collect();
    long.pressures = vec![0.5; 256];
    let count = prepare_native_stroke(&long, TwoPixelsPerPageUnit, 32768)
        .unwrap()
        .samples
        .len();
    let mut rejected = long.clone();
    rejected.color = Some(Color {
        r: 0xde,
        g: 0xad,
        b: 0xbe,
    });
    rejected.rendering.as_mut().unwrap().style.color_argb = Some(0xffde_adbe);
    let mut short = stroke();
    short.color = Some(Color { r: 0, g: 255, b: 0 });
    short.rendering.as_mut().unwrap().style.color_argb = Some(0xff00_ff00);
    let short_count = prepare_native_stroke(&short, TwoPixelsPerPageUnit, 32768)
        .unwrap()
        .samples
        .len();
    let options = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    let mut doc = document(long.clone());
    doc.pages[0].objects.clear();
    for _ in 0..4096 / count {
        doc.pages[0].objects.push(short.clone().into());
        doc.pages[0].objects.push(long.clone().into());
    }
    doc.pages[0].objects.push(rejected.clone().into());
    doc.pages[0].objects.push(short.clone().into());
    let svg = render_document_svg(&doc, &options)[0].svg.clone();
    let expected = render_document_svg(&document(rejected), &RenderOptions::default())[0]
        .svg
        .clone();
    let lines = |xml: &str| -> Vec<String> {
        let tree = roxmltree::Document::parse(xml).unwrap();
        tree.descendants()
            .filter(|n| n.has_tag_name("line") && n.attribute("stroke") == Some("#deadbe"))
            .map(|n| xml[n.range()].to_owned())
            .collect()
    };
    let fallback = lines(&expected);
    assert!(!fallback.is_empty());
    assert_eq!(lines(&svg), fallback);
    let first = svg.find(&fallback[0]).unwrap();
    let last = svg.rfind(fallback.last().unwrap()).unwrap();
    assert!(svg[..first].contains("radialGradient"));
    assert!(svg[last..].contains("#00ff00"));
    assert_eq!(
        svg.matches("<circle").count(),
        (4096 / count) * (count + short_count) + short_count
    );
}

#[test]
fn long_two_pixel_route_preserves_guards_and_one_pixel_limits() {
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    for count in [129, 256] {
        for tool in [0, 2, 3] {
            let mut source = stroke();
            source.points = (0..count)
                .map(|i| Point {
                    x: 10.0 + 2.0 * i as f64,
                    y: 20.0 + 2.0 * (i % 5) as f64,
                })
                .collect();
            source.pressures = vec![0.5; count];
            source.pen_width = 12.0;
            source.rendering.as_mut().unwrap().style.pen_size = Some(12.0);
            source.rendering.as_mut().unwrap().tool_type_raw = tool;
            assert!(prepare_native_stroke(&source, TwoPixelsPerPageUnit, 32_768).is_ok());
            assert_eq!(
                prepare_native_stroke(&source, HostV25, 32_768).is_ok(),
                tool != 0
            );
            let doc = document(source.clone());
            let layout = layout_document(&doc);
            assert_eq!(
                render_layout_page_replay_svg(&doc, &layout, 0, &two)
                    .unwrap()
                    .svg,
                render_layout_page_replay_svg(&doc, &layout, 0, &RenderOptions::default())
                    .unwrap()
                    .svg
            );
            #[cfg(feature = "pdf")]
            {
                let request =
                    super::PageSceneRequest::sliced(&layout.pages[0], 0, 50, true).unwrap();
                let scene = |o: &RenderOptions| {
                    super::DocumentTextCache::default()
                        .render_layout_page_scene_requests(
                            &doc,
                            &[request],
                            o,
                            &super::fonts::FontBook::default(),
                            &mut |_| {},
                        )
                        .remove(0)
                        .page
                        .svg
                };
                assert_eq!(scene(&two), scene(&RenderOptions::default()));
            }
            source.pressures.pop();
            let invalid = document(source);
            assert_eq!(
                render_document_svg(&invalid, &two)[0].svg,
                render_document_svg(&invalid, &RenderOptions::default())[0].svg
            );
        }
    }
}

#[test]
fn long_candidate_preserves_public_one_pixel_boundaries_and_mixed_order() {
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    let generic = RenderOptions::default();
    for (tool, boundary) in [(0, 128), (2, 320), (3, 256)] {
        for count in [boundary, boundary + 1] {
            let mut s = stroke();
            s.points = (0..count)
                .map(|i| Point {
                    x: 10.0 + i as f64 * 2.0,
                    y: 20.0 + (i % 5) as f64,
                })
                .collect();
            s.pressures = vec![0.5; count];
            s.rendering.as_mut().unwrap().tool_type_raw = tool;
            let doc = document(s);
            let actual = &render_document_svg(&doc, &options())[0].svg;
            let fallback = &render_document_svg(&doc, &generic)[0].svg;
            assert_eq!(
                actual != fallback,
                count == boundary,
                "tool={tool} count={count}"
            );
        }
    }
    let mut admitted = stroke();
    admitted.points = (0..129)
        .map(|i| Point {
            x: 10.0 + i as f64 * 2.0,
            y: 20.0 + (i % 5) as f64,
        })
        .collect();
    admitted.pressures = vec![0.5; 129];
    let mut fallback = stroke();
    fallback.color = Some(Color {
        r: 0xde,
        g: 0xad,
        b: 0xbe,
    });
    fallback.rendering.as_mut().unwrap().advanced_settings = Some("unsupported".into());
    for reverse in [false, true] {
        let mut doc = document(if reverse {
            fallback.clone()
        } else {
            admitted.clone()
        });
        doc.pages[0].objects.push(if reverse {
            admitted.clone().into()
        } else {
            fallback.clone().into()
        });
        let svg = &render_document_svg(&doc, &two)[0].svg;
        let native_pos = svg.find("radialGradient").unwrap();
        let fallback_pos = svg.find("#deadbe").unwrap();
        assert_eq!(fallback_pos < native_pos, reverse);
        assert!(svg.contains("<line stroke=\"#deadbe\""));
        assert_ne!(svg, &render_document_svg(&doc, &generic)[0].svg);
    }
}

#[test]
fn tool1_two_pixel_profile_matches_native_geometry_and_short_movement() {
    for (count, size, reverse, native) in [
        (
            3,
            12.0,
            false,
            "662e7b7a8bf556f48d8e06f01f2dadbc8faa67a86ad701d6f999fdcc76dbab66",
        ),
        (
            16,
            8.0,
            false,
            "6c5c5399525679ab51fe9ea713b45f560828f84eff16d0cfe4329d1fd2aae8c2",
        ),
        (
            32,
            12.0,
            true,
            "d3429925b6673b671833ed8408440cd7f75025cfc108d63aeddc67fac0155edb",
        ),
    ] {
        let heights = [0, 2, 5, 7, 8, 7, 5, 2];
        let mut points: Vec<[f32; 2]> = (0..count)
            .map(|i| {
                if count >= 16 {
                    [25.0 + i as f32 * 2.0, 40.0 + heights[i % 8] as f32]
                } else {
                    [32.0 + i as f32 * 6.0, 32.0 + (i % 3) as f32 * 3.0]
                }
            })
            .collect();
        let mut pressures: Vec<f32> = (0..count)
            .map(|i| {
                if count >= 16 {
                    [0.25, 0.5, 0.75, 1.0][i % 4]
                } else {
                    0.5
                }
            })
            .collect();
        if reverse {
            points.reverse();
            pressures.reverse();
        }
        let samples = crate::ink::simplebrush::generate(crate::ink::simplebrush::NativeInput {
            points: &points,
            pressures: &pressures,
            size,
            tool_type: 1,
            curve_enabled: true,
            max_samples: 32_768,
        })
        .unwrap();
        let bytes: Vec<u8> = samples
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(format!("{:x}", sha2::Sha256::digest(&bytes)), native);
    }
    let mut short = stroke();
    short.rendering.as_mut().unwrap().tool_type_raw = 1;
    short.points = vec![
        Point { x: 32.0, y: 224.0 },
        Point { x: 32.25, y: 224.0 },
        Point { x: 32.5, y: 224.0 },
    ];
    short.pressures = vec![0.5; 3];
    assert!(prepare_native_stroke(&short, TwoPixelsPerPageUnit, 32_768).is_ok());
}

#[cfg(feature = "pdf")]
#[test]
fn tool1_two_pixel_public_dispatch_and_boundaries() {
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    let fallback = RenderOptions::default();
    for (count, size, admitted) in [
        (3, 8.0, true),
        (32, 12.0, true),
        (2, 8.0, false),
        (33, 8.0, false),
        (3, 7.0, false),
        (3, 13.0, false),
    ] {
        let mut source = stroke();
        source.points = (0..count)
            .map(|i| Point {
                x: 30.0 + i as f64 * 2.0,
                y: 50.0 + (i % 3) as f64 * 2.0,
            })
            .collect();
        source.pressures = vec![0.5; count];
        source.pen_width = size;
        let rendering = source.rendering.as_mut().unwrap();
        rendering.tool_type_raw = 1;
        rendering.style.pen_size = Some(size);
        let doc = document(source);
        let svg = |options: &RenderOptions| render_document_svg(&doc, options).remove(0).svg;
        let pdf = |options: &RenderOptions| {
            crate::render_document_pdf(&doc, options, &Default::default()).unwrap()
        };
        assert_eq!(
            svg(&two) != svg(&fallback),
            admitted,
            "SVG count {count}, size {size}"
        );
        assert_eq!(
            pdf(&two) != pdf(&fallback),
            admitted,
            "PDF count {count}, size {size}"
        );
        let one = RenderOptions {
            simplebrush_profile: Some(SimpleBrushRenderProfile::HostV25),
            ..Default::default()
        };
        assert_eq!(svg(&one), svg(&fallback));
    }
}

#[test]
fn visible_128_point_native_geometry_matches_captured_stream() {
    let heights = [0, 2, 5, 7, 8, 7, 5, 2];
    let mut points: Vec<[f32; 2]> = (0..128)
        .map(|i| {
            [
                25.0 + (i % 64) as f32,
                35.0 + (i / 64) as f32 * 18.0 + heights[i % 8] as f32,
            ]
        })
        .collect();
    let mut pressures: Vec<f32> = (0..128).map(|i| [0.25, 0.5, 0.75, 1.0][i % 4]).collect();
    points.reverse();
    pressures.reverse();
    let actual = crate::ink::simplebrush::generate(crate::ink::simplebrush::NativeInput {
        points: &points,
        pressures: &pressures,
        size: 3.0,
        tool_type: 0,
        curve_enabled: true,
        max_samples: 32_768,
    })
    .unwrap();
    let bytes: Vec<u8> = actual
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    assert_eq!(
        format!("{:x}", sha2::Sha256::digest(bytes)),
        "58acbea0936c5ad189e329eef7594844045730362c1adf8d85e9bfedd6fbc70b"
    );
}

#[test]
fn one_pixel_long_native_geometry_matches_captured_streams() {
    for (count, size, reverse, expected) in [
        (
            225,
            20.0,
            false,
            "91b627020a7bf8de6b0d70179c9ba42a9edeb8ae118dbff6b55f506eb27deee1",
        ),
        (
            256,
            8.0,
            true,
            "3982e7ea072fec02f78999db3d4ef60388a4412006652f4493a767d446987848",
        ),
        (
            320,
            8.0,
            true,
            "6760d82a6260dfaeac1fd3903dd2715fa57f5754a0e340d9de85512732e1f865",
        ),
    ] {
        let mut points: Vec<[f32; 2]> = (0..count)
            .map(|i| {
                [
                    25.0 + (i % 64) as f32,
                    35.0 + (i / 64) as f32 * 18.0 + [0, 2, 5, 7, 8, 7, 5, 2][i % 8] as f32,
                ]
            })
            .collect();
        let mut pressures: Vec<f32> = (0..count).map(|i| [0.25, 0.5, 0.75, 1.0][i % 4]).collect();
        if reverse {
            points.reverse();
            pressures.reverse();
        }
        let actual = crate::ink::simplebrush::generate(crate::ink::simplebrush::NativeInput {
            points: &points,
            pressures: &pressures,
            size,
            tool_type: 2,
            curve_enabled: true,
            max_samples: 32_768,
        })
        .unwrap();
        let bytes: Vec<u8> = actual
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(
            format!("{:x}", sha2::Sha256::digest(&bytes)),
            expected,
            "count={count}"
        );
    }
}

#[test]
fn tool0_size3_32_point_native_control_and_dispatch_guards() {
    let heights = [0, 2, 5, 7, 8, 7, 5, 2];
    let mut source = stroke();
    source.points = (0..32)
        .map(|i| Point {
            x: 25.0 + 2.0 * i as f64,
            y: 216.0 - heights[i % 8] as f64,
        })
        .collect();
    source.pressures = (0..32).map(|i| [0.25, 0.5, 0.75, 1.0][i % 4]).collect();
    source.pen_width = 3.0;
    let rendering = source.rendering.as_mut().unwrap();
    rendering.style.pen_size = Some(3.0);
    rendering.tool_type_raw = 0;
    let points: Vec<[f32; 2]> = source
        .points
        .iter()
        .map(|p| [p.x as f32, (256.0 - p.y) as f32])
        .collect();
    let pressures: Vec<f32> = source.pressures.iter().map(|p| *p as f32).collect();
    let samples = crate::ink::simplebrush::generate(crate::ink::simplebrush::NativeInput {
        points: &points,
        pressures: &pressures,
        size: 3.0,
        tool_type: 0,
        curve_enabled: true,
        max_samples: 32_768,
    })
    .unwrap();
    let bytes: Vec<u8> = samples
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    assert_eq!(
        format!("{:x}", sha2::Sha256::digest(bytes)),
        "8bac8c3309b0fac16196218db220082b55feeaf717f73b8202714e121cf02b63"
    );
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    let render =
        |s: Stroke, opts: &RenderOptions| render_document_svg(&document(s), opts).remove(0).svg;
    assert_ne!(
        render(source.clone(), &two),
        render(source.clone(), &RenderOptions::default())
    );
    let mut below = source.clone();
    below.pen_width = 2.99;
    below.rendering.as_mut().unwrap().style.pen_size = Some(2.99);
    let mut settings = source.clone();
    settings.rendering.as_mut().unwrap().advanced_settings = Some("unsupported".into());
    let mut tool = source.clone();
    tool.rendering.as_mut().unwrap().tool_type_raw = 1;
    for rejected in [below, settings, tool] {
        assert_eq!(
            render(rejected.clone(), &two),
            render(rejected, &RenderOptions::default())
        );
    }
}

#[test]
fn tool0_size3_short_native_geometry() {
    for (count, expected) in [
        (
            4,
            "c6a049a7df356677fc912977cc26080d44abe9b949112c1b6336458cccf3782c",
        ),
        (
            7,
            "8a7acbf14a9f0acac1791e04b0750b945084819b97dc5bbe7fd6050db240c367",
        ),
    ] {
        let points: Vec<[f32; 2]> = (0..count)
            .map(|i| [32.0 + i as f32 * 6.0, 32.0 + (i % 3) as f32 * 3.0])
            .collect();
        let samples = crate::ink::simplebrush::generate(crate::ink::simplebrush::NativeInput {
            points: &points,
            pressures: &vec![0.5; count],
            size: 3.0,
            tool_type: 0,
            curve_enabled: true,
            max_samples: 32_768,
        })
        .unwrap();
        let bytes: Vec<u8> = samples
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(format!("{:x}", sha2::Sha256::digest(bytes)), expected);
    }
}

#[test]
fn tool0_size3_short_profile_guards() {
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    let one = options();
    let fallback = RenderOptions::default();
    let render = |s: Stroke, o: &RenderOptions| render_document_svg(&document(s), o).remove(0).svg;
    let make = |count: usize| {
        let mut s = stroke();
        s.points = (0..count)
            .map(|i| Point {
                x: 32.0 + 6.0 * i as f64,
                y: 224.0 - 3.0 * (i % 3) as f64,
            })
            .collect();
        s.pressures = vec![0.5; count];
        s.pen_width = 3.0;
        let r = s.rendering.as_mut().unwrap();
        r.style.pen_size = Some(3.0);
        r.tool_type_raw = 0;
        s
    };
    let short = make(4);
    assert_eq!(render(short.clone(), &one), render(short, &fallback));
    for count in [2, 129] {
        let s = make(count);
        assert_eq!(render(s.clone(), &two), render(s, &fallback));
    }
    let mut stalled = make(7);
    stalled.points[6] = stalled.points[5];
    assert_eq!(render(stalled.clone(), &two), render(stalled, &fallback));
}

#[test]
fn two_pixel_point_counts_match_native_geometry_and_dispatch() {
    let two = RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..Default::default()
    };
    for (count, expected) in [
        (
            2,
            "fab9240aa5a7f20fd543c71554a02bd1a9bf2f92d92e2facae2972d818e97e7a",
        ),
        (
            4,
            "e775f8352acfbdf7e02d084ad97d87f8cd83b13095767e1b01ecb66eebd5df5a",
        ),
        (
            7,
            "13fa2c6e07c155ac018d4b34dddda4108c14cd175f6073a13e598a2b5490aab7",
        ),
        (
            16,
            "bc2ed1dd1f654a47469c40167860ab839d06147cb12de85f190202841425a8e2",
        ),
        (
            32,
            "27cb3c10b5d55920eea418cc0ea5e996113e621fcc5323970bdc05e9164f9b74",
        ),
    ] {
        let heights = [0, 2, 5, 7, 8, 7, 5, 2];
        let points: Vec<[f32; 2]> = (0..count)
            .map(|i| {
                if count >= 16 {
                    [25.0 + i as f32 * 2.0, 40.0 + heights[i % 8] as f32]
                } else {
                    [32.0 + i as f32 * 6.0, 32.0 + (i % 3) as f32 * 3.0]
                }
            })
            .collect();
        let pressure: Vec<f32> = (0..count)
            .map(|i| {
                if count >= 16 {
                    [0.25, 0.5, 0.75, 1.0][i % 4]
                } else {
                    0.5
                }
            })
            .collect();
        let samples = crate::ink::simplebrush::generate(crate::ink::simplebrush::NativeInput {
            points: &points,
            pressures: &pressure,
            size: 12.0,
            tool_type: 2,
            curve_enabled: true,
            max_samples: 32_768,
        })
        .unwrap();
        let bytes: Vec<u8> = samples
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(format!("{:x}", sha2::Sha256::digest(bytes)), expected);
        let mut source = stroke();
        source.points = points
            .iter()
            .map(|p| Point {
                x: f64::from(p[0]),
                y: 256.0 - f64::from(p[1]),
            })
            .collect();
        source.pressures = pressure.iter().map(|p| f64::from(*p)).collect();
        source.pen_width = 12.0;
        source.rendering.as_mut().unwrap().style.pen_size = Some(12.0);
        let doc = document(source);
        let actual = &render_document_svg(&doc, &two)[0].svg;
        let fallback = &render_document_svg(&doc, &RenderOptions::default())[0].svg;
        if count <= 128 {
            assert_ne!(actual, fallback);
        } else {
            assert_eq!(actual, fallback);
        }
    }
}

#[test]
fn two_pixel_long_controls_match_native_geometry() {
    for (name, expected) in [
        (
            "reverse",
            "afb4bf12c19f133e1a0cbdaab983b3dec99297941ac8abaaae0086930b127b6a",
        ),
        (
            "alternate",
            "4763507a68c933caed39f49974fb6fbd0a82420b8e1bb3c83686da24a2ea46d8",
        ),
    ] {
        let mut points: Vec<[f32; 2]> = (0..32)
            .map(|i| {
                if name == "reverse" {
                    [
                        25.0 + 2.0 * i as f32,
                        40.0 + [0, 2, 5, 7, 8, 7, 5, 2][i % 8] as f32,
                    ]
                } else {
                    [
                        27.0 + 2.0 * i as f32,
                        48.0 + [0, -3, -5, -4, 0, 5, 7, 3][i % 8] as f32,
                    ]
                }
            })
            .collect();
        let mut pressures: Vec<f32> = (0..32)
            .map(|i| {
                if name == "reverse" {
                    [0.25, 0.5, 0.75, 1.0][i % 4]
                } else {
                    [1.0, 0.3, 0.6, 0.8, 0.4][i % 5]
                }
            })
            .collect();
        if name == "reverse" {
            points.reverse();
            pressures.reverse();
        }
        let samples = crate::ink::simplebrush::generate(crate::ink::simplebrush::NativeInput {
            points: &points,
            pressures: &pressures,
            size: 12.0,
            tool_type: 2,
            curve_enabled: true,
            max_samples: 32_768,
        })
        .unwrap();
        let bytes: Vec<u8> = samples
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(format!("{:x}", sha2::Sha256::digest(bytes)), expected);
    }
}

#[test]
fn tool3_two_pixel_interior_sizes_match_native_geometry() {
    for (size, points, pressures, expected) in [
        (
            5.5,
            [[32.0, 32.0], [42.0, 32.0], [52.0, 37.0]],
            [0.5, 0.25, 0.75],
            "98cd902caa1799b46175cfee856bc180eb8c06ec4b4978374b90fb4ac1df8a19",
        ),
        (
            13.25,
            [[80.0, 70.0], [65.0, 78.0], [48.0, 67.0]],
            [0.5, 0.25, 0.75],
            "873c39752bc4d27e85e26240b096a052d6f67f21986ea2b79580a9c978e3ba61",
        ),
        (
            27.5,
            [[32.0, 32.0], [42.0, 32.0], [52.0, 37.0]],
            [0.75, 0.25, 1.0],
            "a7bdd5a33b8229e19c1824b997532280897dfe5b18dfbec906abc268c1344be8",
        ),
    ] {
        let samples = crate::ink::simplebrush::generate(crate::ink::simplebrush::NativeInput {
            points: &points,
            pressures: &pressures,
            size,
            tool_type: 3,
            curve_enabled: true,
            max_samples: 32_768,
        })
        .unwrap();
        let bytes: Vec<u8> = samples
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(format!("{:x}", sha2::Sha256::digest(bytes)), expected);
    }
}
