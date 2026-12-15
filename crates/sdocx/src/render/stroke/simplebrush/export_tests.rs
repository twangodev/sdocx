use crate::ink::simplebrush::{
    Profile::{HostV25, TwoPixelsPerPageUnit},
    prepare_native_stroke,
    tests::{assert_native_capture, folded_capture, saved_stroke, set_pen_size},
};
#[cfg(feature = "pdf")]
use crate::render::{DocumentTextCache, PageSceneRequest, fonts::FontBook};
use crate::render::{
    RenderOptions, RenderTheme, SimpleBrushRenderProfile, render_document_svg,
    render_layout_page_replay_svg,
};
use crate::{BoundingBox, Color, Document, Page, Point, Stroke, layout_document};

fn stroke() -> Stroke {
    let mut source = saved_stroke();
    let rendering = source.rendering.as_mut().unwrap();
    rendering.advanced_settings = None;
    rendering.style.color_argb = Some(0x8044_aaee);
    source.points = vec![
        Point { x: 10.0, y: 20.0 },
        Point { x: 20.0, y: 20.0 },
        Point { x: 30.0, y: 25.0 },
    ];
    source.color = Some(Color {
        r: 0x12,
        g: 0x34,
        b: 0x56,
    });
    source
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

fn host_options() -> RenderOptions {
    RenderOptions {
        simplebrush_profile: Some(SimpleBrushRenderProfile::HostV25),
        ..RenderOptions::default()
    }
}

fn two_pixel_options() -> RenderOptions {
    RenderOptions {
        simplebrush_two_pixels_per_page_unit: true,
        ..RenderOptions::default()
    }
}

#[cfg(feature = "pdf")]
fn scene_svg(doc: &Document, request: PageSceneRequest<'_>, options: &RenderOptions) -> String {
    DocumentTextCache::default()
        .render_layout_page_scene_requests(
            doc,
            &[request],
            options,
            &FontBook::default(),
            &mut |_| {},
        )
        .remove(0)
        .page
        .svg
}

#[cfg(feature = "pdf")]
fn rasterize_svg(svg: &str, width: u32, height: u32) -> resvg::tiny_skia::Pixmap {
    let tree = resvg::usvg::Tree::from_str(svg, &Default::default()).unwrap();
    let mut pixels = resvg::tiny_skia::Pixmap::new(width, height).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixels.as_mut(),
    );
    pixels
}

fn long_two_pixel_stroke(count: usize) -> Stroke {
    let mut source = stroke();
    set_pen_size(&mut source, 12.0);
    source.points = (0..count)
        .map(|i| Point {
            x: 10.0 + 2.0 * i as f64,
            y: 20.0 + 2.0 * (i % 5) as f64,
        })
        .collect();
    source.pressures = vec![0.5; count];
    source
}

fn wave_capture(count: usize, step: f32, reverse: bool) -> (Vec<[f32; 2]>, Vec<f32>) {
    let indices = (0..count).map(|i| if reverse { count - 1 - i } else { i });
    indices
        .map(|i| {
            (
                [
                    25.0 + i as f32 * step,
                    40.0 + [0, 2, 5, 7, 8, 7, 5, 2][i % 8] as f32,
                ],
                [0.25, 0.5, 0.75, 1.0][i % 4],
            )
        })
        .unzip()
}

fn alternate_wave_capture(count: usize, step: f32) -> (Vec<[f32; 2]>, Vec<f32>) {
    (0..count)
        .map(|i| {
            (
                [
                    27.0 + i as f32 * step,
                    48.0 + [0, -3, -5, -4, 0, 5, 7, 3][i % 8] as f32,
                ],
                [1.0, 0.3, 0.6, 0.8, 0.4][i % 5],
            )
        })
        .unzip()
}

fn zigzag_capture(count: usize) -> (Vec<[f32; 2]>, Vec<f32>) {
    let points = (0..count)
        .map(|i| [32.0 + i as f32 * 6.0, 32.0 + (i % 3) as f32 * 3.0])
        .collect();
    (points, vec![0.5; count])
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
        include_bytes!("../../../../tests/fixtures/native/render_brush/stroke_channels_prefix.bin")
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
        render_document_svg(&doc, &host_options())[0].svg,
        render_document_svg(&doc, &RenderOptions::default())[0].svg
    );
}

#[test]
fn host_v25_dispatches_short_strokes_across_captured_sizes() {
    let mut source = stroke();
    source.points.extend([
        Point { x: 39.0, y: 31.0 },
        Point { x: 45.0, y: 35.0 },
        Point { x: 52.0, y: 39.0 },
    ]);
    source.pressures.extend([f64::from(0.4_f32); 3]);
    for (size, count) in [(4.0, 3), (4.0, 4), (16.0, 5), (12.0, 6)] {
        let mut candidate = source.clone();
        candidate.points.truncate(count);
        candidate.pressures.truncate(count);
        set_pen_size(&mut candidate, size);
        let doc = document(candidate);
        assert_ne!(
            render_document_svg(&doc, &host_options())[0].svg,
            render_document_svg(&doc, &RenderOptions::default())[0].svg,
            "size={size} count={count}"
        );
    }
}

#[test]
fn opted_in_paint_uses_explicit_color_and_unsupported_setting_falls_back() {
    let mut source = stroke();
    let doc = document(source.clone());
    let host = host_options();
    let profiled = render_document_svg(&doc, &host).remove(0).svg;
    let baseline = render_document_svg(&doc, &RenderOptions::default())
        .remove(0)
        .svg;
    assert_ne!(profiled, baseline);
    assert!(profiled.contains("#123456"));
    #[cfg(feature = "pdf")]
    let pdf = crate::render_document_pdf(&doc, &host, &Default::default()).unwrap();
    for setting in ["", "1;"] {
        source.rendering.as_mut().unwrap().advanced_settings = Some(setting.into());
        let alias = document(source.clone());
        assert_eq!(render_document_svg(&alias, &host)[0].svg, profiled);
        #[cfg(feature = "pdf")]
        assert_eq!(
            crate::render_document_pdf(&alias, &host, &Default::default()).unwrap(),
            pdf
        );
    }
    source.rendering.as_mut().unwrap().advanced_settings = Some("2;".into());
    let unsupported = document(source);
    assert_eq!(
        render_document_svg(&unsupported, &host_options())
            .remove(0)
            .svg,
        render_document_svg(&unsupported, &RenderOptions::default())
            .remove(0)
            .svg
    );
}

#[test]
fn replay_remains_on_generic_route() {
    let doc = document(stroke());
    let layout = layout_document(&doc);
    let profiled = render_layout_page_replay_svg(&doc, &layout, 0, &host_options())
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
        render_document_svg(&doc, &host_options())[0]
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
        render_document_svg(&doc, &host_options()).remove(0).svg,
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
            render_document_svg(&doc, &host_options()).remove(0).svg,
            render_document_svg(&doc, &RenderOptions::default())
                .remove(0)
                .svg
        );
    }
    let mut source = stroke();
    let rendering = source.rendering.as_mut().unwrap();
    rendering.tool_type_raw = 3;
    rendering.properties.rainbow_effect = true;
    set_pen_size(&mut source, 3.0);
    let doc = document(source);
    let two = two_pixel_options();
    assert_eq!(
        render_document_svg(&doc, &two)[0].svg,
        render_document_svg(&doc, &RenderOptions::default())[0].svg
    );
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
    let native = render(&at_wide_viewport(following.clone()), &host_options());
    mixed.pages[0].objects.push(following.into());
    let combined = render(&mixed, &host_options());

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
    use crate::render::vector::{Scene, Svg};

    let mut expected = Scene::new(Svg::new());
    let mut actual = Scene::new(Svg::new());
    let valid = [[10.0, 20.0, 3.0]];
    assert!(super::render(&mut expected, &valid, "#123456", None));
    assert!(super::render(&mut actual, &valid, "#123456", None));
    for invalid in [
        vec![],
        vec![[f32::NAN, 20.0, 3.0]],
        vec![[10.0, 20.0, 0.0]],
        vec![[10.0, 20.0, 3.0]; 32_769],
    ] {
        assert!(!super::render(&mut actual, &invalid, "#123456", None));
    }
    assert!(!super::render(&mut actual, &valid, "invalid-color", None));
    assert!(super::render(&mut expected, &valid, "#123456", None));
    assert!(super::render(&mut actual, &valid, "#123456", None));
    assert_eq!(actual.finish(), expected.finish());
}

#[test]
fn stamp_budget_is_cumulative_and_rejection_is_atomic() {
    use crate::render::vector::{Scene, Svg};
    use std::cell::Cell;

    fn render_one(source: &Stroke, remaining: &Cell<usize>, profile: bool, scaled: bool) -> String {
        let doc = document(source.clone());
        let theme = RenderTheme::resolve(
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
        let renderer = super::super::StrokeRenderer::new(theme, [100, 100], None, &options);
        let budgets = &renderer.budgets;
        budgets.simplebrush_remaining_stamps.set(remaining.get());
        budgets
            .simplebrush_long_remaining_stamps
            .set(remaining.get());
        renderer.render(
            &mut scene,
            source,
            super::super::ObjectPlacement::Native,
            None,
            &mut session,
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
        let long = long_two_pixel_stroke(point_count);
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
    set_pen_size(&mut source, 12.0);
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
        PageSceneRequest::full_page(page),
        PageSceneRequest::sliced(page, 0, 50, true).unwrap(),
        PageSceneRequest::sliced(page, 50, 50, true).unwrap(),
    ];
    let mut cache = DocumentTextCache::default();
    let scenes = cache.render_layout_page_scene_requests(
        &doc,
        &requests,
        &host_options(),
        &FontBook::default(),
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
    let full = rasterize_svg(&scenes[0].page.svg, 100, 100);
    let upper = rasterize_svg(&scenes[1].page.svg, 100, 50);
    let lower = rasterize_svg(&scenes[2].page.svg, 100, 50);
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
fn tool_zero_svg_improves_against_native_frames() {
    struct Capture {
        name: &'static str,
        size: f32,
        points: &'static [(f64, f64)],
        pressures: &'static [f64],
        alpha: &'static [u8; 48 * 48],
        // Large curves have an exact nonzero footprint and a bounded alpha error.
        large_curve_limits: Option<(u64, usize)>,
    }

    let curve_points = &[(0., 4.), (8., 8.), (16., 4.), (24., 12.)];
    let curve_pressures = &[0.25, 0.5, 0.75, 1.0];
    for capture in [
        Capture {
            name: "size 20 curve",
            size: 20.0,
            points: curve_points,
            pressures: curve_pressures,
            alpha: include_bytes!(
                "../../../../tests/fixtures/native/render_brush/simplebrush-tool0-multi-large-crop.alpha"
            ),
            large_curve_limits: Some((1_200, 462)),
        },
        Capture {
            name: "size 32 curve",
            size: 32.0,
            points: curve_points,
            pressures: curve_pressures,
            alpha: include_bytes!(
                "../../../../tests/fixtures/native/render_brush/simplebrush-tool0-size32-crop.alpha"
            ),
            large_curve_limits: Some((1_500, 698)),
        },
        Capture {
            name: "short terminal",
            size: 8.0,
            points: &[(10.0, 10.0), (20.0, 10.0), (20.5, 10.5)],
            pressures: &[0.75, 0.25, 1.0],
            alpha: include_bytes!(
                "../../../../tests/fixtures/native/render_brush/simplebrush-tool0-short-terminal-crop.alpha"
            ),
            large_curve_limits: None,
        },
        Capture {
            name: "movement boundary",
            size: 8.0,
            points: &[(10.0, 10.0), (11.5, 10.0), (12.0, 10.0)],
            pressures: &[0.75, 0.25, 1.0],
            alpha: include_bytes!(
                "../../../../tests/fixtures/native/render_brush/simplebrush-tool0-boundary-crop.alpha"
            ),
            large_curve_limits: None,
        },
    ] {
        let mut input = stroke();
        set_pen_size(&mut input, capture.size);
        input.rendering.as_mut().unwrap().tool_type_raw = 0;
        input.color = Some(Color {
            r: 0x44,
            g: 0xaa,
            b: 0xee,
        });
        input.points = capture
            .points
            .iter()
            .map(|&(x, y)| Point { x, y: 256.0 - y })
            .collect();
        input.pressures = capture.pressures.to_vec();
        let mut doc = document(input);
        doc.pages[0].width = 256;
        doc.pages[0].height = 256;
        let layout = layout_document(&doc);
        let request = PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
        let metrics = |options: &RenderOptions| {
            let svg = scene_svg(&doc, request, options);
            native_alpha_metrics(&rasterize_svg(&svg, 256, 256), capture.alpha)
        };
        let profiled = metrics(&host_options());
        let fallback = metrics(&RenderOptions::default());
        let name = capture.name;
        assert!(
            profiled.error < fallback.error,
            "{name}: profile {profiled:?}, fallback {fallback:?}"
        );
        if let Some((max_error, support)) = capture.large_curve_limits {
            assert!(profiled.error <= max_error, "{name}: {profiled:?}");
            assert_eq!(
                (profiled.intersection, profiled.union),
                (support, support),
                "{name}"
            );
            assert!(profiled.intersection > fallback.intersection, "{name}");
        }
    }
}

#[cfg(feature = "pdf")]
#[derive(Debug, Default)]
struct AlphaMetrics {
    error: u64,
    intersection: usize,
    union: usize,
}

#[cfg(feature = "pdf")]
fn native_alpha_metrics(pixmap: &resvg::tiny_skia::Pixmap, native: &[u8; 48 * 48]) -> AlphaMetrics {
    let mut metrics = AlphaMetrics::default();
    for (i, &expected) in native.iter().enumerate() {
        // Native captures start at the bottom left, SVG rasters at the top left.
        let (x, y) = (i % 48, 255 - i / 48);
        let actual = pixmap.data()[(y * 256 + x) * 4 + 3];
        metrics.error += u64::from(expected.abs_diff(actual));
        metrics.intersection += usize::from(expected != 0 && actual != 0);
        metrics.union += usize::from(expected != 0 || actual != 0);
    }
    metrics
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
        render_document_svg(&terminal, &host_options())[0].svg,
        render_document_svg(&terminal, &RenderOptions::default())[0].svg
    );
    input.points.pop();
    input.pressures.pop();
    set_pen_size(&mut input, 33.0);
    let size = document(input);
    assert_eq!(
        render_document_svg(&size, &host_options())[0].svg,
        render_document_svg(&size, &RenderOptions::default())[0].svg
    );
}

#[test]
fn two_pixel_profile_is_explicit_and_conflicts_fall_back() {
    let doc = document(stroke());
    let two = two_pixel_options();
    let baseline = render_document_svg(&doc, &RenderOptions::default())
        .remove(0)
        .svg;
    let one = render_document_svg(&doc, &host_options()).remove(0).svg;
    let scaled = render_document_svg(&doc, &two).remove(0).svg;
    assert_ne!(scaled, baseline);
    assert_ne!(scaled, one);
    let conflict = RenderOptions {
        simplebrush_profile: Some(SimpleBrushRenderProfile::HostV25),
        ..two.clone()
    };
    assert_eq!(render_document_svg(&doc, &conflict)[0].svg, baseline);
    #[cfg(feature = "pdf")]
    {
        let pdf = |opts: &RenderOptions| {
            crate::render_document_pdf(&doc, opts, &Default::default()).unwrap()
        };
        let baseline = pdf(&RenderOptions::default());
        assert_ne!(pdf(&two), baseline);
        assert_eq!(pdf(&conflict), baseline);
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
}

#[test]
fn two_pixel_tool_zero_and_three_match_two() {
    let two = two_pixel_options();
    for size in [8.0, 12.0, 20.0] {
        let mut source = stroke();
        set_pen_size(&mut source, size);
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

fn assert_two_pixel_replay_and_slice_fall_back(doc: &Document) {
    let layout = layout_document(doc);
    let two = two_pixel_options();
    let baseline = RenderOptions::default();
    let replay = |options: &RenderOptions| {
        render_layout_page_replay_svg(doc, &layout, 0, options)
            .unwrap()
            .svg
    };
    assert_eq!(replay(&two), replay(&baseline));
    #[cfg(feature = "pdf")]
    {
        let request = PageSceneRequest::sliced(&layout.pages[0], 0, 50, true).unwrap();
        assert_eq!(
            scene_svg(doc, request, &two),
            scene_svg(doc, request, &baseline)
        );
    }
}

#[test]
fn two_pixel_profile_falls_back_for_replay_and_slices() {
    for tool in [0, 2, 3] {
        let mut source = stroke();
        set_pen_size(&mut source, 3.0);
        source.rendering.as_mut().unwrap().tool_type_raw = tool;
        assert_two_pixel_replay_and_slice_fall_back(&document(source));
    }
}

#[test]
fn tool0_long_two_pixel_profile_boundaries() {
    let mut source = stroke();
    source.rendering.as_mut().unwrap().tool_type_raw = 0;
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
    let two = two_pixel_options();
    let generic = RenderOptions::default();
    let profiled = render_document_svg(&doc, &two).remove(0).svg;
    let fallback = render_document_svg(&doc, &generic).remove(0).svg;
    assert_eq!(profiled, render_document_svg(&paired_doc, &two)[0].svg);
    assert_ne!(profiled, fallback);
    assert_ne!(render_document_svg(&doc, &host_options())[0].svg, fallback);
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
    set_pen_size(&mut size3_terminal, 3.0);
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
    let two = two_pixel_options();
    let generic = RenderOptions::default();
    for tool in [0, 2, 3] {
        let check_exports = |count, size, admitted, _check_pdf| {
            let mut source = stroke();
            source.points = (0..count)
                .map(|i| Point {
                    x: 10.0 + 4.0 * i as f64,
                    y: 20.0 + 2.0 * (i % 2) as f64,
                })
                .collect();
            source.pressures = vec![0.5; count];
            set_pen_size(&mut source, size);
            source.rendering.as_mut().unwrap().tool_type_raw = tool;
            let doc = document(source);
            let fallback = &render_document_svg(&doc, &generic)[0].svg;
            assert_eq!(
                render_document_svg(&doc, &two)[0].svg != *fallback,
                admitted,
                "count={count} tool={tool} size={size}"
            );
            if tool == 0 && size == 3.0 && matches!(count, 3 | 4 | 128) {
                assert_eq!(render_document_svg(&doc, &host_options())[0].svg, *fallback);
            }
            #[cfg(feature = "pdf")]
            if _check_pdf {
                let fallback =
                    crate::render_document_pdf(&doc, &generic, &Default::default()).unwrap();
                assert_eq!(
                    crate::render_document_pdf(&doc, &two, &Default::default()).unwrap()
                        != fallback,
                    admitted,
                    "PDF count={count} tool={tool} size={size}"
                );
                if tool == 0 && size == 3.0 && matches!(count, 128 | 129) {
                    assert_eq!(
                        crate::render_document_pdf(&doc, &host_options(), &Default::default())
                            .unwrap(),
                        fallback
                    );
                }
            }
        };

        // Size eight exercises the ordinary point limits independently of
        // the exceptions for three points and tool 0's size-three route.
        for count in [2, 4, 7, 15, 16, 17, 32, 33, 64, 65, 66, 128, 129, 224, 256] {
            check_exports(count, 8.0, true, false);
        }
        for (count, size, admitted) in [
            (2, 32.0, false),
            (4, 3.01, false),
            (4, 7.99, false),
            (4, 20.0, true),
            (4, 20.01, false),
            (4, 32.0, false),
            (32, 3.0, tool == 0),
            (256, 3.0, false),
            (256, 32.0, false),
            (257, 8.0, false),
        ] {
            check_exports(count, size, admitted, false);
        }
        for (size, admitted) in [
            (2.99, false),
            (3.0, true),
            (5.5, true),
            (32.0, true),
            (32.01, false),
        ] {
            let check_pdf = tool == 0 || size == 3.0 || size == 32.0;
            check_exports(3, size, admitted, check_pdf);
        }
        if tool == 2 {
            check_exports(3, 4.0, true, true);
        }
        for (count, admitted) in [(2, false), (4, tool == 0), (128, tool == 0), (129, false)] {
            check_exports(count, 3.0, admitted, tool == 0);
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
    set_pen_size(&mut source, 3.0);
    source.rendering.as_mut().unwrap().tool_type_raw = 0;
    let prepare = |budget| prepare_native_stroke(&source, TwoPixelsPerPageUnit, budget);
    let count = prepare(32_768).unwrap().samples.len();
    assert!(count > 0);
    assert!(prepare(count - 1).is_err());
    assert_eq!(prepare(count).unwrap().samples.len(), count);
}

#[test]
fn size_three_128_point_controls_match_native_geometry() {
    assert_native_capture(
        wave_capture(128, 0.75, false),
        3.0,
        0,
        "34ded7eff00633eb9c4ed50e5ba560514409e06d013a067e9579f3134846419c",
    );
    assert_native_capture(
        alternate_wave_capture(128, 1.0),
        3.0,
        0,
        "0832767b289f873a734d880496a3acb5ef0228e3d99ecaf2ba053579b45d41bc",
    );
}

#[test]
fn two_pixel_setting_aliases_match_null_svg_and_pdf() {
    let two = two_pixel_options();
    let size = 12.0;
    let points = [(32.0, 32.0), (42.0, 32.0), (52.0, 37.0)];
    for tool in [0, 2, 3] {
        let mut source = stroke();
        set_pen_size(&mut source, size);
        source.points = points.into_iter().map(|(x, y)| Point { x, y }).collect();
        source.rendering.as_mut().unwrap().tool_type_raw = tool;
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

#[test]
fn long_and_short_budgets_are_independent_and_fallback_is_ordered() {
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
    assert!((1..=4096).contains(&count), "{count}");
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
    assert!(short_count > 0);
    let options = two_pixel_options();
    let mut doc = document(long.clone());
    doc.pages[0].objects.clear();
    for _ in 0..4096 / count {
        doc.pages[0].objects.push(short.clone().into());
        doc.pages[0].objects.push(long.clone().into());
    }
    doc.pages[0].objects.push(rejected.clone().into());
    doc.pages[0].objects.push(short.clone().into());
    doc.pages.push(doc.pages[0].clone());
    let pages = render_document_svg(&doc, &options);
    let svg = &pages[0].svg;
    assert_eq!(*svg, pages[1].svg);
    #[cfg(feature = "pdf")]
    assert_ne!(
        crate::render_document_pdf(&doc, &options, &Default::default()).unwrap(),
        crate::render_document_pdf(&doc, &RenderOptions::default(), &Default::default()).unwrap()
    );
    let expected = render_document_svg(&document(rejected), &RenderOptions::default())
        .remove(0)
        .svg;
    let lines = |xml: &str| -> Vec<String> {
        let tree = roxmltree::Document::parse(xml).unwrap();
        tree.descendants()
            .filter(|n| n.has_tag_name("line") && n.attribute("stroke") == Some("#deadbe"))
            .map(|n| xml[n.range()].to_owned())
            .collect()
    };
    let fallback = lines(&expected);
    assert!(!fallback.is_empty());
    assert_eq!(lines(svg), fallback);
    let first = svg.find(&fallback[0]).unwrap();
    let last = svg.rfind(fallback.last().unwrap()).unwrap();
    assert!(svg[..first].contains("radialGradient"));
    assert!(svg[last..].contains("#00ff00"));
    let xml = roxmltree::Document::parse(svg).unwrap();
    let circles: Vec<_> = xml
        .descendants()
        .filter(|n| n.has_tag_name("circle"))
        .collect();
    assert_eq!(
        circles.len(),
        (4096 / count) * (count + short_count) + short_count
    );
    let short_tail = &circles[circles.len() - short_count..];
    for (first, last) in circles[..short_count].iter().zip(short_tail) {
        for attribute in ["cx", "cy", "r"] {
            assert_eq!(
                first.attribute(attribute).unwrap(),
                last.attribute(attribute).unwrap()
            );
        }
    }
    assert!(short_tail[0].range().start > last);
}

#[test]
fn long_two_pixel_route_preserves_replay_slice_and_channel_guards() {
    let two = two_pixel_options();
    for tool in [0, 2, 3] {
        let mut source = long_two_pixel_stroke(129);
        source.rendering.as_mut().unwrap().tool_type_raw = tool;
        assert!(prepare_native_stroke(&source, TwoPixelsPerPageUnit, 32_768).is_ok());
        assert_two_pixel_replay_and_slice_fall_back(&document(source.clone()));
        source.pressures.pop();
        let invalid = document(source);
        assert_eq!(
            render_document_svg(&invalid, &two)[0].svg,
            render_document_svg(&invalid, &RenderOptions::default())[0].svg
        );
    }
}

#[test]
fn long_candidate_preserves_public_one_pixel_boundaries_and_mixed_order() {
    let two = two_pixel_options();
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
            let actual = &render_document_svg(&doc, &host_options())[0].svg;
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
        let xml = roxmltree::Document::parse(svg).unwrap();
        let gradient_ids: std::collections::HashSet<_> = xml
            .descendants()
            .filter(|node| node.has_tag_name("radialGradient"))
            .filter_map(|node| node.attribute("id"))
            .collect();
        let mut paint_order: Vec<_> = xml
            .descendants()
            .filter(|node| {
                !node
                    .ancestors()
                    .any(|ancestor| ancestor.has_tag_name("defs"))
            })
            .filter_map(|node| match node.tag_name().name() {
                "circle" => {
                    let id = node
                        .attribute("fill")?
                        .strip_prefix("url(#")?
                        .strip_suffix(')')?;
                    gradient_ids.contains(id).then_some("brush")
                }
                "line" if node.attribute("stroke") == Some("#deadbe") => Some("fallback"),
                _ => None,
            })
            .collect();
        paint_order.dedup();
        let expected = if reverse {
            ["fallback", "brush"]
        } else {
            ["brush", "fallback"]
        };
        assert_eq!(paint_order, expected);
    }
}

#[test]
fn tool1_two_pixel_profile_admits_short_movement() {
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
    let two = two_pixel_options();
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
        set_pen_size(&mut source, size);
        source.rendering.as_mut().unwrap().tool_type_raw = 1;
        let doc = document(source);
        let svg = |options: &RenderOptions| render_document_svg(&doc, options).remove(0).svg;
        let pdf = |options: &RenderOptions| {
            crate::render_document_pdf(&doc, options, &Default::default()).unwrap()
        };
        let fallback_svg = svg(&fallback);
        assert_eq!(
            svg(&two) != fallback_svg,
            admitted,
            "SVG count {count}, size {size}"
        );
        assert_eq!(
            pdf(&two) != pdf(&fallback),
            admitted,
            "PDF count {count}, size {size}"
        );
        assert_eq!(svg(&host_options()), fallback_svg);
    }
}

#[test]
fn visible_128_point_native_geometry_matches_captured_stream() {
    assert_native_capture(
        folded_capture(128, true),
        3.0,
        0,
        "58acbea0936c5ad189e329eef7594844045730362c1adf8d85e9bfedd6fbc70b",
    );
}

#[test]
fn one_pixel_long_native_geometry_matches_captured_streams() {
    assert_native_capture(
        folded_capture(225, false),
        20.0,
        2,
        "91b627020a7bf8de6b0d70179c9ba42a9edeb8ae118dbff6b55f506eb27deee1",
    );
    assert_native_capture(
        folded_capture(320, true),
        8.0,
        2,
        "6760d82a6260dfaeac1fd3903dd2715fa57f5754a0e340d9de85512732e1f865",
    );
}

#[test]
fn tool0_size3_32_point_native_control_and_dispatch_guards() {
    let (points, pressures) = wave_capture(32, 2.0, false);
    let mut source = stroke();
    source.points = points
        .iter()
        .map(|&[x, y]| Point {
            x: f64::from(x),
            y: 256.0 - f64::from(y),
        })
        .collect();
    source.pressures = pressures.iter().copied().map(f64::from).collect();
    set_pen_size(&mut source, 3.0);
    source.rendering.as_mut().unwrap().tool_type_raw = 0;
    assert_native_capture(
        (points, pressures),
        3.0,
        0,
        "8bac8c3309b0fac16196218db220082b55feeaf717f73b8202714e121cf02b63",
    );
    let two = two_pixel_options();
    let render =
        |s: Stroke, opts: &RenderOptions| render_document_svg(&document(s), opts).remove(0).svg;
    assert_ne!(
        render(source.clone(), &two),
        render(source.clone(), &RenderOptions::default())
    );
    let mut below = source.clone();
    set_pen_size(&mut below, 2.99);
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
        assert_native_capture(zigzag_capture(count), 3.0, 0, expected);
    }
}

#[test]
fn tool0_size3_stalled_terminal_falls_back() {
    let two = two_pixel_options();
    let mut stalled = stroke();
    stalled.points = (0..6)
        .map(|i| Point {
            x: 32.0 + 6.0 * i as f64,
            y: 224.0 - 3.0 * (i % 3) as f64,
        })
        .collect();
    stalled.points.push(stalled.points[5]);
    stalled.pressures = vec![0.5; 7];
    set_pen_size(&mut stalled, 3.0);
    stalled.rendering.as_mut().unwrap().tool_type_raw = 0;
    let doc = document(stalled);
    assert_eq!(
        render_document_svg(&doc, &two)[0].svg,
        render_document_svg(&doc, &RenderOptions::default())[0].svg
    );
}

#[test]
fn two_pixel_point_counts_match_native_geometry() {
    for (count, size, tool, reverse, expected) in [
        (
            3,
            12.0,
            1,
            false,
            "662e7b7a8bf556f48d8e06f01f2dadbc8faa67a86ad701d6f999fdcc76dbab66",
        ),
        (
            16,
            8.0,
            1,
            false,
            "6c5c5399525679ab51fe9ea713b45f560828f84eff16d0cfe4329d1fd2aae8c2",
        ),
        (
            32,
            12.0,
            1,
            true,
            "d3429925b6673b671833ed8408440cd7f75025cfc108d63aeddc67fac0155edb",
        ),
        (
            2,
            12.0,
            2,
            false,
            "fab9240aa5a7f20fd543c71554a02bd1a9bf2f92d92e2facae2972d818e97e7a",
        ),
        (
            4,
            12.0,
            2,
            false,
            "e775f8352acfbdf7e02d084ad97d87f8cd83b13095767e1b01ecb66eebd5df5a",
        ),
        (
            7,
            12.0,
            2,
            false,
            "13fa2c6e07c155ac018d4b34dddda4108c14cd175f6073a13e598a2b5490aab7",
        ),
        (
            16,
            12.0,
            2,
            false,
            "bc2ed1dd1f654a47469c40167860ab839d06147cb12de85f190202841425a8e2",
        ),
        (
            32,
            12.0,
            2,
            false,
            "27cb3c10b5d55920eea418cc0ea5e996113e621fcc5323970bdc05e9164f9b74",
        ),
    ] {
        let capture = if count >= 16 {
            wave_capture(count, 2.0, reverse)
        } else {
            zigzag_capture(count)
        };
        assert_native_capture(capture, size, tool, expected);
    }
}

#[test]
fn two_pixel_long_controls_match_native_geometry() {
    assert_native_capture(
        wave_capture(32, 2.0, true),
        12.0,
        2,
        "afb4bf12c19f133e1a0cbdaab983b3dec99297941ac8abaaae0086930b127b6a",
    );
    assert_native_capture(
        alternate_wave_capture(32, 2.0),
        12.0,
        2,
        "4763507a68c933caed39f49974fb6fbd0a82420b8e1bb3c83686da24a2ea46d8",
    );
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
        assert_native_capture((points, pressures), size, 3, expected);
    }
}
