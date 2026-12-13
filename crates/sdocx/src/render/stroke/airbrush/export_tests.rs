use crate::render::tests::sha256_hex;
use crate::render::{
    self, RenderOptions, RenderTheme, render_document_svg, render_layout_page_replay_svg,
    render_layout_page_svg,
};
use crate::{BoundingBox, Color, Document, Point, Stroke, layout_document};

#[test]
fn saved_v2_tool0_matches_native_and_tool2_exports() {
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = (0..5)
        .map(|i| Point {
            x: 128.453125 + i as f64 * 3.0,
            y: 128.515625 + (i * i) as f64 * 0.5,
        })
        .collect();
    stroke.pressures = vec![0.3; 5];
    stroke.tilts = vec![0.12; 5];
    stroke.orientations = vec![0.2; 5];
    stroke.timestamps = vec![300, 315, 330, 345, 360];
    stroke.rendering.as_mut().unwrap().tool_type_raw = 0;
    stroke.rendering.as_mut().unwrap().style.color_argb = Some(0xff44aaee);
    let sampled = crate::ink::airbrush::saved_v2_from_stroke(stroke).unwrap();
    let stream: Vec<u8> = sampled
        .rows
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    assert_eq!(
        sha256_hex(&stream),
        "cdd3c234551c8798841253275b6f01ea42a8174c0a3cd87d61499f17064d2315"
    );
    let mut unsupported = stroke.clone();
    unsupported.rendering.as_mut().unwrap().advanced_settings = Some("2;".into());
    let literal = crate::ink::airbrush::saved_v2_from_stroke(&unsupported).unwrap();
    assert_eq!(literal.rows, sampled.rows);
    unsupported.rendering.as_mut().unwrap().advanced_settings = None;
    assert!(
        crate::ink::airbrush::saved_from_stroke(
            &unsupported,
            crate::ink::airbrush::SavedVersion::V1
        )
        .is_some()
    );
    let mut other = document.clone();
    other.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .tool_type_raw = 4;
    assert!(
        crate::ink::airbrush::saved_v2_from_stroke(other.pages[0].strokes().next().unwrap())
            .is_none()
    );
    other.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .tool_type_raw = 2;
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let page = |doc: &Document| {
        let layout = layout_document(doc);
        render_layout_page_svg(doc, &layout, 0, &options).unwrap()
    };
    let first = page(&document);
    let second = page(&other);
    assert_eq!(first.svg, second.svg);
    #[cfg(feature = "pdf")]
    {
        let scene = |doc: &Document| {
            let layout = layout_document(doc);
            let request =
                render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
            render::DocumentTextCache::default()
                .render_layout_page_scene_requests(
                    doc,
                    &[request],
                    &options,
                    &render::fonts::FontBook::default(),
                    &mut |_| {},
                )
                .remove(0)
        };
        let first = scene(&document);
        let second = scene(&other);
        let tree =
            resvg::usvg::Tree::from_str(&first.page.svg, &resvg::usvg::Options::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        let bottom_up = pixmap
            .data()
            .as_chunks::<{ 256 * 4 }>()
            .0
            .iter()
            .rev()
            .flatten()
            .copied()
            .collect::<Vec<_>>();
        assert_eq!(
            sha256_hex(&bottom_up),
            "2d5ceec07d29c5fe44b79bc73610891c468857d6c5e97a40bf65f7e6d045e3cb"
        );
        let pdf = |scene| {
            crate::pdf::render_scenes_pdf_with_progress(
                std::slice::from_ref(scene),
                &crate::PdfOptions::default(),
                &mut |_| {},
            )
            .unwrap()
        };
        assert_eq!(pdf(&first), pdf(&second));
    }
}

fn public_airbrush_v2_document() -> Document {
    let mut document = crate::parse_bytes(include_bytes!(
        "../../../../tests/assets/chinesebrush/synthetic_v3.sdocx"
    ))
    .unwrap();
    let mut stroke = document.pages[0].strokes().next().unwrap().clone();
    stroke.points = vec![
        Point { x: 1.0, y: -2.0 },
        Point { x: 3.0, y: 1.0 },
        Point { x: 6.0, y: 4.0 },
    ];
    stroke.pressures = vec![0.3, 0.6, 0.85];
    stroke.timestamps = vec![300, 315, 340];
    stroke.tilts = vec![0.12, 0.32, 0.55];
    stroke.orientations = vec![0.2, 0.35, 0.55];
    stroke.color = None;
    stroke.pen_width = 3.144;
    stroke.bbox = BoundingBox {
        x_min: 1.0,
        y_min: -2.0,
        x_max: 6.0,
        y_max: 4.0,
    };
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.AirBrushPen".into());
    rendering.advanced_settings = Some(String::new());
    rendering.tool_type_raw = 2;
    rendering.properties.compressed = true;
    rendering.properties.replay_only = false;
    rendering.properties.eraser = false;
    rendering.properties.fixed_width = false;
    rendering.properties.top_layer_pen = false;
    rendering.properties.alpha_lock = false;
    rendering.properties.fixed_opacity = false;
    rendering.properties.rainbow_effect = false;
    rendering.properties.straighten = false;
    rendering.properties.reveal_mode = false;
    rendering.style.pen_size = Some(3.144);
    rendering.style.color_argb = Some(0xff6c_dd8f);
    rendering.style.stroke_type_raw = Some(0);
    rendering.style.color_type_raw = Some(0);
    let page = &mut document.pages[0];
    page.width = 256;
    page.height = 256;
    page.background_color = None;
    page.objects = vec![stroke.into()];
    document.metadata.dark_mode_compatibility = Some(false);
    document
}

#[test]
fn saved_v1_profile_keeps_unsupported_fallbacks() {
    let mut document = public_airbrush_v2_document();
    document.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = None;
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV1),
        ..RenderOptions::default()
    };
    let default = RenderOptions::default();
    let svg = |doc: &Document, opts: &RenderOptions| render_document_svg(doc, opts).remove(0).svg;
    assert!(svg(&document, &options).contains("data:image/png;base64,"));
    for setting in ["", "2;", "3;"] {
        document.pages[0]
            .strokes_mut()
            .next()
            .unwrap()
            .rendering
            .as_mut()
            .unwrap()
            .advanced_settings = Some(setting.into());
        assert_eq!(
            svg(&document, &options),
            svg(&document, &default),
            "setting {setting:?}"
        );
    }

    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.rendering.as_mut().unwrap().advanced_settings = None;
    stroke.points = vec![
        Point {
            x: 128.453125,
            y: 128.515625
        };
        5
    ];
    stroke.pressures = vec![0.3; 5];
    stroke.tilts = vec![0.12; 5];
    stroke.orientations = vec![0.2; 5];
    stroke.timestamps = vec![300, 315, 330, 345, 360];
    let mut empty = document.clone();
    empty.pages[0].objects.clear();
    for size in [3.144, 8.0] {
        document.pages[0]
            .strokes_mut()
            .next()
            .unwrap()
            .rendering
            .as_mut()
            .unwrap()
            .style
            .pen_size = Some(size);
        assert_eq!(svg(&document, &options), svg(&empty, &options));
        assert_ne!(svg(&document, &options), svg(&document, &default));
        let layout = layout_document(&document);
        let replay = render_layout_page_replay_svg(&document, &layout, 0, &options).unwrap();
        crate::render::tests::assert_empty_replay_stroke(&replay.svg);
        assert!(!replay.svg.contains("data-replay-part"));
        assert!(!replay.svg.contains("data:image/png;base64,"));
    }
    document.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = Some(String::new());
    assert_eq!(svg(&document, &options), svg(&document, &default));
    document.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = None;
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points.truncate(3);
    stroke.pressures.truncate(3);
    stroke.tilts.truncate(3);
    stroke.orientations.truncate(3);
    stroke.timestamps.truncate(3);
    assert!(
        svg(&document, &options).contains("data:image/png;base64,"),
        "native three-point stationary stroke emits one stamp"
    );
}

#[test]
fn saved_v1_public_replay_uses_native_curve_boundaries() {
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = [(0., 0.), (8., 5.), (16., 0.), (24., -5.), (32., 0.)]
        .map(|(x, y)| Point { x, y })
        .into();
    stroke.pressures = vec![0.3; 5];
    stroke.tilts = vec![0.12; 5];
    stroke.orientations = vec![0.2; 5];
    stroke.timestamps = vec![300, 315, 330, 345, 360];
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.advanced_settings = None;
    rendering.style.pen_size = Some(10.0);
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV1),
        ..RenderOptions::default()
    };
    let layout = layout_document(&document);
    let replay = render_layout_page_replay_svg(&document, &layout, 0, &options).unwrap();
    let xml = roxmltree::Document::parse(&replay.svg).unwrap();
    let mut parts = std::collections::BTreeMap::new();
    for part in xml
        .descendants()
        .filter_map(|node| node.attribute("data-replay-part"))
    {
        *parts.entry(part.parse::<usize>().unwrap()).or_insert(0) += 1;
    }
    // Each native stamp is rendered as two triangle images. Native drawLine
    // exits are 4, 4, 20 and the terminal endPen exit is 32.
    assert_eq!(parts, [(2, 8), (4, 32), (5, 24)].into());

    document.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = Some(String::new());
    let v2_options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let v2_layout = layout_document(&document);
    let v2_replay = render_layout_page_replay_svg(&document, &v2_layout, 0, &v2_options).unwrap();
    assert_eq!(replay.svg, v2_replay.svg);
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_stationary_public_route_matches_native_frame() {
    use sha2::{Digest, Sha256};
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = vec![
        Point {
            x: 128.453125,
            y: 128.515625
        };
        4
    ];
    stroke.pressures = vec![0.3; 4];
    stroke.tilts = vec![0.12; 4];
    stroke.orientations = vec![0.2; 4];
    stroke.timestamps = vec![300, 315, 330, 345];
    stroke.rendering.as_mut().unwrap().style.color_argb = Some(0xff44aaee);
    let sampled = crate::ink::airbrush::saved_v2_from_stroke(stroke).unwrap();
    let bytes: Vec<u8> = sampled
        .rows
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, "0074004300840043000000000000803f");
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let layout = layout_document(&document);
    let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
    let mut cache = render::DocumentTextCache::default();
    let scene = cache
        .render_layout_page_scene_requests(
            &document,
            &[request],
            &options,
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0);
    let tree =
        resvg::usvg::Tree::from_str(&scene.page.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let bottom_up: Vec<u8> = pixmap
        .data()
        .as_chunks::<{ 256 * 4 }>()
        .0
        .iter()
        .rev()
        .flatten()
        .copied()
        .collect();
    assert_eq!(
        format!("{:x}", Sha256::digest(bottom_up)),
        "e599cd574bf4c556ecf7118156508443b478e6752a0e0fa23261cf0f6e127b34"
    );
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v1_public_short_stroke_matches_native_frame() {
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = [128.453125, 128.484375, 128.515625, 128.546875, 128.578125]
        .into_iter()
        .map(|x| Point { x, y: 128.515625 })
        .collect();
    stroke.pressures = vec![0.3; 5];
    stroke.tilts = vec![0.12; 5];
    stroke.orientations = vec![0.2; 5];
    stroke.timestamps = vec![300, 315, 330, 345, 360];
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.advanced_settings = None;
    rendering.style.color_argb = Some(0xff44aaee);
    let mut expected = vec![0_u8; 256 * 256 * 4];
    for (x, y, rgba) in [
        (127, 126, [0, 1, 1, 1]),
        (128, 126, [6, 16, 22, 23]),
        (129, 126, [0, 1, 1, 1]),
        (127, 127, [6, 14, 20, 22]),
        (128, 127, [14, 34, 48, 52]),
        (129, 127, [3, 8, 11, 12]),
        (127, 128, [0, 1, 1, 1]),
        (128, 128, [4, 9, 13, 14]),
        (129, 128, [0, 1, 1, 1]),
    ] {
        let offset = (y * 256 + x) * 4;
        expected[offset..offset + 4].copy_from_slice(&rgba);
    }
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV1),
        ..RenderOptions::default()
    };
    let layout = layout_document(&document);
    let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
    let mut cache = render::DocumentTextCache::default();
    let scene = cache
        .render_layout_page_scene_requests(
            &document,
            &[request],
            &options,
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0);
    let rendered = scene.page;
    let tree =
        resvg::usvg::Tree::from_str(&rendered.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let flipped: Vec<u8> = expected
        .as_chunks::<{ 256 * 4 }>()
        .0
        .iter()
        .rev()
        .flatten()
        .copied()
        .collect();
    assert_eq!(
        sha256_hex(pixmap.data()),
        sha256_hex(&flipped),
        "public V1 SVG versus native host frame"
    );
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v1_literal_one_matches_native_and_null_public_exports() {
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = [128.453125, 128.484375]
        .into_iter()
        .map(|x| Point { x, y: 128.515625 })
        .collect();
    stroke.pressures = vec![0.3; 2];
    stroke.tilts = vec![0.12; 2];
    stroke.orientations = vec![0.2; 2];
    stroke.timestamps = vec![300, 315];
    stroke.rendering.as_mut().unwrap().style.color_argb = Some(0xff44aaee);
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV1),
        ..RenderOptions::default()
    };
    let mut outputs = Vec::new();
    for setting in [None, Some("1;")] {
        document.pages[0]
            .strokes_mut()
            .next()
            .unwrap()
            .rendering
            .as_mut()
            .unwrap()
            .advanced_settings = setting.map(str::to_owned);
        let layout = layout_document(&document);
        let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
        let scene = render::DocumentTextCache::default()
            .render_layout_page_scene_requests(
                &document,
                &[request],
                &options,
                &render::fonts::FontBook::default(),
                &mut |_| {},
            )
            .remove(0);
        let pdf =
            crate::render_document_pdf(&document, &options, &crate::PdfOptions::default()).unwrap();
        outputs.push((scene.page.svg, pdf));
    }
    assert_eq!(outputs[0], outputs[1]);
    let tree =
        resvg::usvg::Tree::from_str(&outputs[1].0, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let mut expected = vec![0_u8; 256 * 256 * 4];
    for (x, y, rgba) in [
        (127, 126, [2, 4, 6, 6]),
        (128, 126, [1, 2, 3, 3]),
        (127, 127, [1, 3, 5, 5]),
        (128, 127, [6, 16, 22, 24]),
        (129, 127, [1, 2, 3, 3]),
        (127, 128, [1, 3, 4, 4]),
        (128, 128, [4, 9, 13, 14]),
    ] {
        let offset = ((255 - y) * 256 + x) * 4;
        expected[offset..offset + 4].copy_from_slice(&rgba);
    }
    assert_eq!(pixmap.data(), expected);
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_advanced_two_public_route_matches_native_v29_full_rgba() {
    use sha2::{Digest, Sha256};

    const NATIVE_INSTANCE_SHA256: &str =
        "086947babde38e1f14f1dbd4a7fe419a3fc64cee8f2921515d5a3b2f8d2154ca";
    const NATIVE_FRAME_SHA256: &str =
        "c0a0b566e23fda9f7aef64415849abd682da9f8260dbc8ec915571546b2edbda";
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.rendering.as_mut().unwrap().advanced_settings = Some("2;".into());
    assert_eq!(
        stroke
            .rendering
            .as_ref()
            .unwrap()
            .advanced_settings
            .as_deref(),
        Some("2;")
    );
    let sampler = crate::ink::airbrush::saved_v2_from_stroke(stroke)
        .expect("explicit advanced 2; SavedV2 tool-2 source-zero stroke");
    assert_eq!(sampler.rows.len(), 26);
    assert_eq!(sampler.native_argb, 0x326cdd8f);
    let model_instance_bytes: Vec<u8> = sampler
        .rows
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    assert_eq!(model_instance_bytes.len(), 26 * 16);
    assert_eq!(
        format!("{:x}", Sha256::digest(&model_instance_bytes)),
        NATIVE_INSTANCE_SHA256,
        "native V29 26-row AddPoint buffer"
    );

    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let layout = layout_document(&document);
    let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
    let mut cache = render::DocumentTextCache::default();
    let rendered = cache
        .render_layout_page_scene_requests(
            &document,
            &[request],
            &options,
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0)
        .page;
    assert_eq!((rendered.width, rendered.height), (256, 256));
    let tree =
        resvg::usvg::Tree::from_str(&rendered.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(pixmap.data())),
        NATIVE_FRAME_SHA256,
        "public SavedV2 PageScene RGBA8 versus native V29 advanced-two frame"
    );
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_overlay_profile_matches_native_pageflip_full_rgba() {
    let document = public_airbrush_v2_document();
    let source_stroke = document.pages[0].strokes().next().unwrap();
    let sampler = crate::ink::airbrush::saved_v2_from_stroke(source_stroke)
        .expect("explicit-empty SavedV2 tool-2 source-zero stroke");
    let model_rows: Vec<u8> = sampler
        .rows
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    assert_eq!(
        sha256_hex(&model_rows),
        "086947babde38e1f14f1dbd4a7fe419a3fc64cee8f2921515d5a3b2f8d2154ca"
    );
    assert_eq!(sampler.native_argb, 0x326cdd8f);

    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    // The native control starts with a transparent canvas. Exercise the same
    // page-content renderer used by PDF overlays, which omits the paper fill.
    let layout = layout_document(&document);
    let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
    let mut cache = render::DocumentTextCache::default();
    let rendered = cache
        .render_layout_page_scene_requests(
            &document,
            &[request],
            &options,
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0)
        .page;
    assert_eq!((rendered.width, rendered.height), (256, 256));
    assert_eq!(rendered.svg.matches("data:image/png;base64,").count(), 1);
    let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("image"))
            .count(),
        1
    );
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("use"))
            .count(),
        52
    );
    assert!(
        xml.descendants()
            .filter(|node| node.has_tag_name("g"))
            .all(|node| node.attribute("opacity").is_none())
    );

    let tree =
        resvg::usvg::Tree::from_str(&rendered.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    assert_eq!(
        sha256_hex(pixmap.data()),
        "c0a0b566e23fda9f7aef64415849abd682da9f8260dbc8ec915571546b2edbda"
    );
    let fallback = cache
        .render_layout_page_scene_requests(
            &document,
            &[request],
            &RenderOptions::default(),
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0)
        .page;
    let fallback_tree =
        resvg::usvg::Tree::from_str(&fallback.svg, &resvg::usvg::Options::default()).unwrap();
    let mut fallback_pixels = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &fallback_tree,
        resvg::tiny_skia::Transform::identity(),
        &mut fallback_pixels.as_mut(),
    );
    let fallback_error: u64 = fallback_pixels
        .data()
        .iter()
        .zip(pixmap.data())
        .map(|(actual, native)| u64::from(actual.abs_diff(*native)))
        .sum();
    assert_eq!(fallback_error, 2634, "generic fallback absolute RGBA error");
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_integer_edge_overlay_matches_native_full_rgba() {
    use sha2::{Digest, Sha256};

    const FRAME_SHA256: &str = "3ad2010aa04fb518253e6acaa6fd8f733a1a9954bf919b1d90db13c5aadf2613";

    let mut document = public_airbrush_v2_document();
    let mut stroke = document.pages[0].strokes().next().unwrap().clone();
    stroke.points = vec![
        Point { x: 128.0, y: 128.0 },
        Point {
            x: 128.03125,
            y: 128.0,
        },
    ];
    stroke.pressures = vec![0.3, 0.6];
    stroke.timestamps = vec![300, 315];
    stroke.tilts = vec![0.12, 0.32];
    stroke.orientations = vec![0.2, 0.35];
    stroke.bbox = BoundingBox {
        x_min: 128.0,
        y_min: 128.0,
        x_max: 128.03125,
        y_max: 128.0,
    };
    document.pages[0].objects = vec![stroke.into()];
    let source_stroke = document.pages[0].strokes().next().unwrap();
    assert_eq!(
        source_stroke.points,
        [
            Point { x: 128.0, y: 128.0 },
            Point {
                x: 128.03125,
                y: 128.0
            }
        ]
    );
    assert_eq!(source_stroke.pressures, [0.3, 0.6]);
    assert_eq!(source_stroke.timestamps, [300, 315]);
    assert_eq!(source_stroke.tilts, [0.12, 0.32]);
    assert_eq!(source_stroke.orientations, [0.2, 0.35]);
    let sampler = crate::ink::airbrush::saved_v2_from_stroke(source_stroke)
        .expect("explicit-empty SavedV2 tool-2 source-zero integer-edge stroke");
    let native_rows = [128.0_f32, 128.0, 0.0, 1.0].map(f32::to_le_bytes).concat();
    let model_rows: Vec<u8> = sampler
        .rows
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    assert_eq!(
        model_rows, native_rows,
        "production SavedV2 native one-stamp row"
    );
    assert_eq!(sampler.rows.len(), 1);
    assert_eq!(sampler.native_argb, 0x326cdd8f);

    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let layout = layout_document(&document);
    let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
    let mut cache = render::DocumentTextCache::default();
    let rendered = cache
        .render_layout_page_scene_requests(
            &document,
            &[request],
            &options,
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0)
        .page;
    assert_eq!((rendered.width, rendered.height), (256, 256));
    let tree =
        resvg::usvg::Tree::from_str(&rendered.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(pixmap.data())),
        FRAME_SHA256,
        "all PageScene RGBA8 pixels versus native full-frame oracle"
    );
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_public_document_background_matches_native_pageflip_rgba() {
    use sha2::{Digest, Sha256};

    const NATIVE_FRAME_SHA256: &str =
        "46749a09577a07f94bb21bc1cd532f7d913a3a3db85eec44c1e685d2766c2f65";
    let document = public_airbrush_v2_document();
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let rendered = render_document_svg(&document, &options).remove(0);
    assert_eq!((rendered.width, rendered.height), (256, 256));
    assert_eq!(rendered.svg.matches("data:image/png;base64,").count(), 1);
    let tree =
        resvg::usvg::Tree::from_str(&rendered.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(pixmap.data())),
        NATIVE_FRAME_SHA256
    );
}

#[test]
fn saved_v2_strokes_share_texture_and_keep_unique_mask_resources() {
    let mut document = public_airbrush_v2_document();
    let object = document.pages[0].objects[0].clone();
    document.pages[0].objects.push(object);
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let rendered = render_document_svg(&document, &options).remove(0);
    let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
    assert_eq!(
        xml.descendants()
            .filter(|n| n.has_tag_name("image"))
            .count(),
        1
    );
    assert_eq!(
        xml.descendants().filter(|n| n.has_tag_name("use")).count(),
        104
    );
    let mut ids = std::collections::HashSet::new();
    for id in xml.descendants().filter_map(|n| n.attribute("id")) {
        assert!(ids.insert(id), "duplicate scene resource {id}");
    }
}

#[test]
fn saved_v2_over_budget_stroke_keeps_whole_generic_fallback() {
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points[1].x = 6_000.0;
    stroke.points[2].x = 12_000.0;
    stroke.bbox.x_max = 12_000.0;
    let source = crate::ink::airbrush::saved_v2_from_stroke(stroke).unwrap();
    assert!(
        super::prepare_paint(
            source,
            stroke.color,
            RenderTheme::for_canvas(false),
            [256, 256]
        )
        .is_none()
    );
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let selected = render_document_svg(&document, &options).remove(0);
    let fallback = render_document_svg(&document, &RenderOptions::default()).remove(0);
    assert_eq!(
        selected.svg, fallback.svg,
        "budget rejection must not drop any part of the stroke"
    );
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_public_transparent_material_r125_matches_native_full_rgba() {
    use sha2::{Digest, Sha256};

    const FRAME_SHA256: &str = "a2fd2de1b00bb90edff32b2c083468dac9c8f2839b8ed7a69fcbae746d148acc";
    const NATIVE_VBO_HEX: &str = "0074004300840043000000000000803f";

    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = vec![
        Point {
            x: 128.453125,
            y: 128.515625,
        },
        Point {
            x: 128.484375,
            y: 128.515625,
        },
    ];
    stroke.pressures = vec![0.3, 0.6];
    stroke.timestamps = vec![300, 315];
    stroke.tilts = vec![0.12, 0.32];
    stroke.orientations = vec![0.2, 0.35];
    stroke.bbox = BoundingBox {
        x_min: 128.453125,
        y_min: 128.515625,
        x_max: 128.484375,
        y_max: 128.515625,
    };
    let sampler = crate::ink::airbrush::saved_v2_from_stroke(stroke)
        .expect("explicit-empty SavedV2 R8 material control");
    assert_eq!(sampler.rows.len(), 1);
    let model_rows: Vec<u8> = sampler
        .rows
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let native_vbo: Vec<u8> = NATIVE_VBO_HEX
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    assert_eq!(
        model_rows, native_vbo,
        "production sampler row versus captured native AddPoint VBO"
    );
    assert_eq!(sampler.native_argb, 0x326cdd8f);

    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let layout = layout_document(&document);
    let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
    let mut cache = render::DocumentTextCache::default();
    let rendered = cache
        .render_layout_page_scene_requests(
            &document,
            &[request],
            &options,
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0)
        .page;
    assert_eq!((rendered.width, rendered.height), (256, 256));
    let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("image"))
            .count(),
        1
    );
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("use"))
            .count(),
        2
    );
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("mask"))
            .count(),
        6
    );
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("linearGradient"))
            .count(),
        6
    );
    let tree =
        resvg::usvg::Tree::from_str(&rendered.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(pixmap.data())),
        FRAME_SHA256,
        "public AirBrush transparent RGBA versus native material control"
    );
}

#[test]
fn public_saved_v2_profile_fails_closed_for_unset_v1_and_unsupported_setting() {
    let mut document = public_airbrush_v2_document();
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    for setting in [None, Some("3;")] {
        let stroke = document.pages[0].strokes_mut().next().unwrap();
        stroke.rendering.as_mut().unwrap().advanced_settings = setting.map(str::to_owned);
        let selected = render_document_svg(&document, &options).remove(0).svg;
        let fallback = render_document_svg(&document, &RenderOptions::default())
            .remove(0)
            .svg;
        assert_eq!(selected, fallback);
    }
}

#[test]
fn parsed_airbrush_missing_color_recovers_native_rgb_without_group_opacity() {
    let source = crate::parse_bytes(include_bytes!(
        "../../../../tests/assets/chinesebrush/synthetic_v3.sdocx"
    ))
    .unwrap();
    let make_airbrush = |mut document: Document, metadata_present: bool| {
        let stroke = document.pages[0].strokes_mut().next().unwrap();
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.AirBrushPen".into());
        rendering.advanced_settings = None;
        rendering.tool_type_raw = 2;
        rendering.style.color_argb = None;
        if !metadata_present {
            rendering.metadata = None;
        }
        stroke.color = None;
        document
    };
    let generic = make_airbrush(source.clone(), false);
    let corrected = make_airbrush(source, true);
    let stroke = corrected.pages[0].strokes().next().unwrap();

    // This is an authored parsed-fixture mutation to exercise rendering
    // integration; the native evidence comes from the separate Drawing
    // caller control (null/empty settings -> black GetColor/SetPenData).
    // Native per-stamp alpha remains outside the generic path, whose group
    // opacity must stay unchanged.
    assert!(
        render_document_svg(&generic, &RenderOptions::default())[0]
            .svg
            .contains(r##"stroke="#1a1a1a""##)
    );
    assert!(
        render_document_svg(&corrected, &RenderOptions::default())[0]
            .svg
            .contains(r##"stroke="#000000""##)
    );
    assert_eq!(crate::stroke_paint(stroke, false).color, "#000000");
    let prepared = render::prepare_stroke_for_page(stroke, false);
    assert_eq!(prepared.color, "#000000");
    assert_eq!(prepared.opacity, 1.0);
    let layout = layout_document(&corrected);
    assert!(
        render::render_layout_page_replay_svg(&corrected, &layout, 0, &RenderOptions::default())
            .unwrap()
            .svg
            .contains(r##"stroke="#000000""##)
    );

    let mut empty_setting = stroke.clone();
    empty_setting.rendering.as_mut().unwrap().advanced_settings = Some(String::new());
    assert_eq!(crate::stroke_paint(&empty_setting, false).color, "#000000");
    assert_eq!(
        render::prepare_stroke_for_page(&empty_setting, false).opacity,
        1.0
    );

    let mut public_color = stroke.clone();
    public_color.color = Some(Color {
        r: 0x33,
        g: 0x66,
        b: 0x99,
    });
    assert_eq!(crate::stroke_paint(&public_color, false).color, "#336699");

    let mut saved_color = stroke.clone();
    saved_color.color = None;
    saved_color.rendering.as_mut().unwrap().style.color_argb = Some(0x326c_dd8f);
    assert_eq!(crate::stroke_paint(&saved_color, false).color, "#6cdd8f");
    assert_eq!(
        render::prepare_stroke_for_page(&saved_color, false).opacity,
        1.0
    );

    type RejectedCase = (&'static str, fn(&mut Stroke));
    let rejected: [RejectedCase; 5] = [
        ("setting", |s| {
            s.rendering.as_mut().unwrap().advanced_settings = Some("3;".into())
        }),
        ("tool", |s| s.rendering.as_mut().unwrap().tool_type_raw = 1),
        ("fixed opacity", |s| {
            s.rendering.as_mut().unwrap().properties.fixed_opacity = true
        }),
        ("rainbow", |s| {
            s.rendering.as_mut().unwrap().properties.rainbow_effect = true
        }),
        ("metadata", |s| {
            s.rendering.as_mut().unwrap().metadata = None
        }),
    ];
    for (reason, mutate) in rejected {
        let mut unsupported = stroke.clone();
        mutate(&mut unsupported);
        assert_eq!(
            crate::stroke_paint(&unsupported, false).color,
            "#1a1a1a",
            "{reason}"
        );
    }
}

#[test]
fn saved_v2_tool1_native_motion_exports() {
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = (0..5)
        .map(|i| Point {
            x: 128.453125 + i as f64 * 3.0,
            y: 128.515625 + (i * i) as f64 * 0.5,
        })
        .collect();
    stroke.pressures = vec![0.3; 5];
    stroke.tilts = vec![0.12; 5];
    stroke.orientations = vec![0.2; 5];
    stroke.timestamps = vec![300, 315, 330, 345, 360];
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.tool_type_raw = 1;
    rendering.style.color_argb = Some(0xff44aaee);
    let sampled = crate::ink::airbrush::saved_v2_from_stroke(stroke).unwrap();
    let bytes: Vec<u8> = sampled
        .rows
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    assert_eq!(
        sha256_hex(&bytes),
        "3eb0ebce121bce0970f53914f36705b6361e43f3166a4ade442fbbcb21e01a2a"
    );
    let mut unsupported = stroke.clone();
    unsupported.rendering.as_mut().unwrap().advanced_settings = Some("2;".into());
    let alias_sampled = crate::ink::airbrush::saved_v2_from_stroke(&unsupported).unwrap();
    assert_eq!(alias_sampled.rows, sampled.rows);
    struct MotionCase {
        points: [Point; 5],
        tools: &'static [u16],
        size: f32,
        argb: u32,
        advanced_setting: &'static str,
        stream_digest: &'static str,
        #[cfg(feature = "pdf")]
        frame_digest: Option<&'static str>,
    }
    let zigzag = MotionCase {
        points: std::array::from_fn(|i| Point {
            x: 128.453125 + i as f64 * 4.0,
            y: 128.515625 + (i % 2) as f64 * 7.0,
        }),
        tools: &[1, 3],
        size: 8.75,
        argb: 0x8044_ee11,
        advanced_setting: "",
        stream_digest: "b7576be41dd930c056b6eda16348cd76ea45ca9dd244f00ca5acbbf26699cfab",
        #[cfg(feature = "pdf")]
        frame_digest: Some("e89820f1c715d7e1e9c6dfa197d44427eeb74a1b9b58fa0af951f84c0d6a9a6e"),
    };
    let descending_line = MotionCase {
        points: std::array::from_fn(|i| Point {
            x: 128.453125 - i as f64 * 2.5,
            y: 128.515625 - i as f64 * 1.25,
        }),
        tools: &[1, 3],
        size: 2.25,
        argb: 0xffdf_2255,
        advanced_setting: "",
        stream_digest: "1f30ac46288754eb71291d6dec80f4a78c6574adb9f0dad4b1f1616f1293c49e",
        #[cfg(feature = "pdf")]
        frame_digest: Some("6422d11f110bffce7d88ca08594a8676a69a929de2fd0523b27c825c077e2761"),
    };
    let explicit_v2_curve = MotionCase {
        points: std::array::from_fn(|i| Point {
            x: 128.453125 + i as f64 * 3.0,
            y: 128.515625 + (i * i) as f64 * 0.5,
        }),
        tools: &[3],
        size: 3.144,
        argb: 0xff44_aaee,
        advanced_setting: "2;",
        stream_digest: "3eb0ebce121bce0970f53914f36705b6361e43f3166a4ade442fbbcb21e01a2a",
        #[cfg(feature = "pdf")]
        frame_digest: None,
    };
    for case in [zigzag, descending_line, explicit_v2_curve] {
        for &tool in case.tools {
            let mut probe = stroke.clone();
            probe.points = case.points.to_vec();
            let rendering = probe.rendering.as_mut().unwrap();
            rendering.style.pen_size = Some(case.size);
            rendering.style.color_argb = Some(case.argb);
            rendering.tool_type_raw = tool;
            rendering.advanced_settings = Some(case.advanced_setting.to_owned());
            let output = crate::ink::airbrush::saved_v2_from_stroke(&probe).unwrap();
            let bytes: Vec<u8> = output
                .rows
                .iter()
                .flatten()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            assert_eq!(sha256_hex(&bytes), case.stream_digest);
            #[cfg(feature = "pdf")]
            {
                let mut probe_document = public_airbrush_v2_document();
                *probe_document.pages[0].strokes_mut().next().unwrap() = probe;
                let probe_layout = layout_document(&probe_document);
                let options = RenderOptions {
                    airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
                    ..RenderOptions::default()
                };
                let request =
                    render::PageSceneRequest::sliced(&probe_layout.pages[0], 0, 256, false)
                        .unwrap();
                let mut cache = render::DocumentTextCache::default();
                let scene = cache
                    .render_layout_page_scene_requests(
                        &probe_document,
                        &[request],
                        &options,
                        &render::fonts::FontBook::default(),
                        &mut |_| {},
                    )
                    .remove(0);
                if tool == 3 {
                    let mut reference = probe_document.clone();
                    reference.pages[0]
                        .strokes_mut()
                        .next()
                        .unwrap()
                        .rendering
                        .as_mut()
                        .unwrap()
                        .tool_type_raw = 1;
                    let reference_layout = layout_document(&reference);
                    let reference_request =
                        render::PageSceneRequest::sliced(&reference_layout.pages[0], 0, 256, false)
                            .unwrap();
                    let reference_scene = cache
                        .render_layout_page_scene_requests(
                            &reference,
                            &[reference_request],
                            &options,
                            &render::fonts::FontBook::default(),
                            &mut |_| {},
                        )
                        .remove(0);
                    assert_eq!(scene.page.svg, reference_scene.page.svg);
                    let pdf = |value| {
                        crate::pdf::render_scenes_pdf_with_progress(
                            std::slice::from_ref(value),
                            &crate::PdfOptions::default(),
                            &mut |_| {},
                        )
                        .unwrap()
                    };
                    assert_eq!(pdf(&scene), pdf(&reference_scene));
                }
                let tree =
                    resvg::usvg::Tree::from_str(&scene.page.svg, &resvg::usvg::Options::default())
                        .unwrap();
                let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
                resvg::render(
                    &tree,
                    resvg::tiny_skia::Transform::identity(),
                    &mut pixmap.as_mut(),
                );
                let bottom_up = pixmap
                    .data()
                    .as_chunks::<{ 256 * 4 }>()
                    .0
                    .iter()
                    .rev()
                    .flatten()
                    .copied()
                    .collect::<Vec<_>>();
                if let Some(expected) = case.frame_digest {
                    assert_eq!(sha256_hex(&bottom_up), expected);
                }
            }
        }
    }
}

#[test]
fn saved_v1_airbrush_tool_matrix_matches_native_vectors() {
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = [
        [120.0, 120.0],
        [120.125, 120.25],
        [122.0, 121.0],
        [124.0, 118.0],
        [124.0625, 118.0],
        [126.0, 123.0],
    ]
    .map(|[x, y]| Point { x, y })
    .to_vec();
    stroke.pressures = vec![0.0, 0.1, 0.9, 0.3, 1.0, 0.5];
    stroke.tilts = vec![0.0, 0.1, 0.5, 0.2, 0.7, 0.3];
    stroke.orientations = vec![0.0, 0.2, 0.9, 0.4, 1.2, 0.6];
    stroke.timestamps = vec![300, 301, 310, 450, 451, 900];
    stroke.pen_width = 8.75;
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.advanced_settings = None;
    rendering.style.pen_size = Some(stroke.pen_width);
    rendering.style.color_argb = Some(0x8044ee11);
    for tool in [0, 1, 2, 3] {
        stroke.rendering.as_mut().unwrap().tool_type_raw = tool;
        let output =
            crate::ink::airbrush::saved_from_stroke(stroke, crate::ink::airbrush::SavedVersion::V1);
        if tool == 1 {
            assert!(output.is_none());
        } else {
            let rows = output.unwrap().rows;
            let bytes: Vec<u8> = rows
                .iter()
                .flatten()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            assert_eq!(
                sha256_hex(&bytes),
                "48dd5d4b6fd51d8d44fed2b5b044f8ce366b793fd8908d09528a340a9075fd2f"
            );
        }
    }
}
