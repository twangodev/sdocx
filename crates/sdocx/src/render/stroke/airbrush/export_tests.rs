use crate::render::tests::sha256_hex;
use crate::render::{
    self, RenderOptions, RenderTheme, render_document_svg, render_layout_page_replay_svg,
    render_layout_page_svg,
};
use crate::{BoundingBox, Color, Document, Point, Stroke, layout_document};

fn airbrush_options(profile: render::AirBrushRenderProfile) -> RenderOptions {
    RenderOptions {
        airbrush_profile: Some(profile),
        ..RenderOptions::default()
    }
}

fn row_bytes(rows: &[[f32; 4]]) -> Vec<u8> {
    rows.iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

#[cfg(feature = "pdf")]
fn render_overlay(document: &Document, options: &RenderOptions) -> render::RenderedScene {
    let layout = layout_document(document);
    // Match the native control's transparent canvas.
    let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
    render::DocumentTextCache::default()
        .render_layout_page_scene_requests(
            document,
            &[request],
            options,
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0)
}

#[cfg(feature = "pdf")]
fn overlay_pdf(scene: &render::RenderedScene) -> Vec<u8> {
    crate::pdf::render_scenes_pdf_with_progress(
        std::slice::from_ref(scene),
        &crate::PdfOptions::default(),
        &mut |_| {},
    )
    .unwrap()
}

#[cfg(feature = "pdf")]
fn raster_frame(page: &render::RenderedPage) -> resvg::tiny_skia::Pixmap {
    assert_eq!((page.width, page.height), (256, 256));
    let tree = resvg::usvg::Tree::from_str(&page.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    pixmap
}

#[cfg(feature = "pdf")]
fn bottom_up_rgba(rgba: &[u8]) -> Vec<u8> {
    rgba.as_chunks::<{ 256 * 4 }>()
        .0
        .iter()
        .rev()
        .flatten()
        .copied()
        .collect()
}

#[cfg(feature = "pdf")]
fn assert_svg_elements(xml: &roxmltree::Document<'_>, counts: &[(&str, usize)]) {
    for &(tag, expected) in counts {
        let actual = xml
            .descendants()
            .filter(|node| node.has_tag_name(tag))
            .count();
        assert_eq!(actual, expected, "SVG <{tag}> count");
    }
}

#[test]
fn saved_v2_tool0_matches_native_and_tool2_exports() {
    let mut document = saved_v2_motion_document(curved_motion_points());
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.rendering.as_mut().unwrap().tool_type_raw = 0;
    stroke.rendering.as_mut().unwrap().style.color_argb = Some(0xff44aaee);
    let sampled = crate::ink::airbrush::saved_v2_from_stroke(stroke).unwrap();
    assert_eq!(
        sha256_hex(&row_bytes(&sampled.rows)),
        "cdd3c234551c8798841253275b6f01ea42a8174c0a3cd87d61499f17064d2315"
    );
    let mut literal = stroke.clone();
    literal.rendering.as_mut().unwrap().advanced_settings = Some("2;".into());
    let literal = crate::ink::airbrush::saved_v2_from_stroke(&literal).unwrap();
    assert_eq!(literal.rows, sampled.rows);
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
    let options = airbrush_options(render::AirBrushRenderProfile::SavedV2);
    let page = |doc: &Document| {
        let layout = layout_document(doc);
        render_layout_page_svg(doc, &layout, 0, &options).unwrap()
    };
    let first = page(&document);
    let second = page(&other);
    assert_eq!(first.svg, second.svg);
    #[cfg(feature = "pdf")]
    {
        let first = render_overlay(&document, &options);
        let second = render_overlay(&other, &options);
        let bottom_up = bottom_up_rgba(raster_frame(&first.page).data());
        assert_eq!(
            sha256_hex(&bottom_up),
            "2d5ceec07d29c5fe44b79bc73610891c468857d6c5e97a40bf65f7e6d045e3cb"
        );
        assert_eq!(overlay_pdf(&first), overlay_pdf(&second));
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

fn curved_motion_points() -> [Point; 5] {
    std::array::from_fn(|i| Point {
        x: 128.453125 + i as f64 * 3.0,
        y: 128.515625 + (i * i) as f64 * 0.5,
    })
}

fn saved_v2_motion_document(points: [Point; 5]) -> Document {
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = points.into();
    stroke.pressures = vec![0.3; 5];
    stroke.tilts = vec![0.12; 5];
    stroke.orientations = vec![0.2; 5];
    stroke.timestamps = vec![300, 315, 330, 345, 360];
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
const FRACTIONAL_STAMP_ROW: [u8; 16] = [
    0x00, 0x74, 0x00, 0x43, 0x00, 0x84, 0x00, 0x43, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x3f,
];

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_stationary_public_route_matches_native_frame() {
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
    assert_eq!(row_bytes(&sampled.rows), FRACTIONAL_STAMP_ROW);

    let options = airbrush_options(render::AirBrushRenderProfile::SavedV2);
    let scene = render_overlay(&document, &options);
    let frame = raster_frame(&scene.page);
    assert_eq!(
        sha256_hex(&bottom_up_rgba(frame.data())),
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
    let options = airbrush_options(render::AirBrushRenderProfile::SavedV1);
    let scene = render_overlay(&document, &options);
    let frame = raster_frame(&scene.page);
    assert_eq!(
        sha256_hex(&bottom_up_rgba(frame.data())),
        sha256_hex(&expected),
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
    let options = airbrush_options(render::AirBrushRenderProfile::SavedV1);
    stroke.rendering.as_mut().unwrap().advanced_settings = None;
    let render_exports = |doc: &Document| {
        let scene = render_overlay(doc, &options);
        let pdf = crate::render_document_pdf(doc, &options, &crate::PdfOptions::default()).unwrap();
        (scene.page, pdf)
    };
    let (null_page, null_pdf) = render_exports(&document);
    document.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = Some("1;".into());
    let (literal_page, literal_pdf) = render_exports(&document);
    assert_eq!(null_page.svg, literal_page.svg);
    assert_eq!(null_pdf, literal_pdf);
    let frame = raster_frame(&literal_page);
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
    assert_eq!(frame.data(), expected);
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_empty_and_advanced_two_overlay_match_native_pageflip() {
    let document = public_airbrush_v2_document();
    let options = airbrush_options(render::AirBrushRenderProfile::SavedV2);
    let baseline = render_overlay(&document, &options);
    let stroke = document.pages[0].strokes().next().unwrap();
    let sampler = crate::ink::airbrush::saved_v2_from_stroke(stroke).unwrap();
    let native_rows = row_bytes(&sampler.rows);
    assert_eq!(sampler.rows.len(), 26);
    assert_eq!(sampler.native_argb, 0x326cdd8f);
    assert_eq!(
        sha256_hex(&native_rows),
        "086947babde38e1f14f1dbd4a7fe419a3fc64cee8f2921515d5a3b2f8d2154ca",
        "native V29 26-row AddPoint buffer"
    );

    let mut literal_document = document.clone();
    let stroke = literal_document.pages[0].strokes_mut().next().unwrap();
    stroke.rendering.as_mut().unwrap().advanced_settings = Some("2;".into());
    let literal = crate::ink::airbrush::saved_v2_from_stroke(stroke).unwrap();
    assert_eq!(row_bytes(&literal.rows), native_rows);
    assert_eq!(literal.native_argb, sampler.native_argb);
    let overlay = render_overlay(&literal_document, &options);
    assert_eq!((overlay.page.width, overlay.page.height), (256, 256));
    assert_eq!(overlay.page.svg, baseline.page.svg);

    let svg = &baseline.page.svg;
    assert_eq!(svg.matches("data:image/png;base64,").count(), 1);
    let xml = roxmltree::Document::parse(svg).unwrap();
    assert_svg_elements(&xml, &[("image", 1), ("use", 52)]);
    assert!(
        xml.descendants()
            .filter(|node| node.has_tag_name("g"))
            .all(|node| node.attribute("opacity").is_none())
    );
    let frame = raster_frame(&baseline.page);
    assert_eq!(
        sha256_hex(frame.data()),
        "c0a0b566e23fda9f7aef64415849abd682da9f8260dbc8ec915571546b2edbda",
        "public SavedV2 PageScene RGBA8 versus native V29 frame"
    );

    let fallback = render_overlay(&document, &RenderOptions::default());
    let fallback_frame = raster_frame(&fallback.page);
    let fallback_error: u64 = fallback_frame
        .data()
        .iter()
        .zip(frame.data())
        .map(|(actual, native)| u64::from(actual.abs_diff(*native)))
        .sum();
    assert_eq!(fallback_error, 2634, "generic fallback absolute RGBA error");
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_single_stamp_overlays_match_native_frames() {
    let options = airbrush_options(render::AirBrushRenderProfile::SavedV2);
    let integer_edge_row = [128.0_f32, 128.0, 0.0, 1.0].map(f32::to_le_bytes).concat();
    for (name, x, y, native_row, frame_digest) in [
        (
            "integer edge",
            128.0,
            128.0,
            integer_edge_row.as_slice(),
            "3ad2010aa04fb518253e6acaa6fd8f733a1a9954bf919b1d90db13c5aadf2613",
        ),
        (
            "transparent material R125",
            128.453125,
            128.515625,
            FRACTIONAL_STAMP_ROW.as_slice(),
            "a2fd2de1b00bb90edff32b2c083468dac9c8f2839b8ed7a69fcbae746d148acc",
        ),
    ] {
        let mut document = public_airbrush_v2_document();
        let stroke = document.pages[0].strokes_mut().next().unwrap();
        let end_x = x + 0.03125;
        stroke.points = vec![Point { x, y }, Point { x: end_x, y }];
        stroke.pressures = vec![0.3, 0.6];
        stroke.timestamps = vec![300, 315];
        stroke.tilts = vec![0.12, 0.32];
        stroke.orientations = vec![0.2, 0.35];
        stroke.bbox = BoundingBox {
            x_min: x,
            y_min: y,
            x_max: end_x,
            y_max: y,
        };
        let sampler = crate::ink::airbrush::saved_v2_from_stroke(stroke).unwrap();
        assert_eq!(
            row_bytes(&sampler.rows),
            native_row,
            "{name}: native AddPoint row"
        );
        assert_eq!(sampler.native_argb, 0x326cdd8f, "{name}");

        let scene = render_overlay(&document, &options);
        let xml = roxmltree::Document::parse(&scene.page.svg).unwrap();
        assert_svg_elements(
            &xml,
            &[("image", 1), ("use", 2), ("mask", 6), ("linearGradient", 6)],
        );
        assert_eq!(
            sha256_hex(raster_frame(&scene.page).data()),
            frame_digest,
            "{name}"
        );
    }
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_public_document_background_matches_native_pageflip_rgba() {
    let document = public_airbrush_v2_document();
    let options = airbrush_options(render::AirBrushRenderProfile::SavedV2);
    let rendered = render_document_svg(&document, &options).remove(0);
    assert_eq!(rendered.svg.matches("data:image/png;base64,").count(), 1);
    assert_eq!(
        sha256_hex(raster_frame(&rendered).data()),
        "46749a09577a07f94bb21bc1cd532f7d913a3a3db85eec44c1e685d2766c2f65"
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
fn saved_v2_tool1_and_tool3_match_native_motion_exports() {
    struct MotionCase {
        name: &'static str,
        points: [Point; 5],
        size: f32,
        argb: u32,
        setting: &'static str,
        stream_digest: &'static str,
        #[cfg(feature = "pdf")]
        frame_digest: Option<&'static str>,
    }
    let cases = [
        MotionCase {
            name: "zigzag",
            points: std::array::from_fn(|i| Point {
                x: 128.453125 + i as f64 * 4.0,
                y: 128.515625 + (i % 2) as f64 * 7.0,
            }),
            size: 8.75,
            argb: 0x8044_ee11,
            setting: "",
            stream_digest: "b7576be41dd930c056b6eda16348cd76ea45ca9dd244f00ca5acbbf26699cfab",
            #[cfg(feature = "pdf")]
            frame_digest: Some("e89820f1c715d7e1e9c6dfa197d44427eeb74a1b9b58fa0af951f84c0d6a9a6e"),
        },
        MotionCase {
            name: "descending line",
            points: std::array::from_fn(|i| Point {
                x: 128.453125 - i as f64 * 2.5,
                y: 128.515625 - i as f64 * 1.25,
            }),
            size: 2.25,
            argb: 0xffdf_2255,
            setting: "",
            stream_digest: "1f30ac46288754eb71291d6dec80f4a78c6574adb9f0dad4b1f1616f1293c49e",
            #[cfg(feature = "pdf")]
            frame_digest: Some("6422d11f110bffce7d88ca08594a8676a69a929de2fd0523b27c825c077e2761"),
        },
        MotionCase {
            name: "explicit V2 curve",
            points: curved_motion_points(),
            size: 3.144,
            argb: 0xff44_aaee,
            setting: "2;",
            stream_digest: "3eb0ebce121bce0970f53914f36705b6361e43f3166a4ade442fbbcb21e01a2a",
            #[cfg(feature = "pdf")]
            frame_digest: None,
        },
    ];
    #[cfg(feature = "pdf")]
    let options = airbrush_options(render::AirBrushRenderProfile::SavedV2);
    for case in cases {
        let mut document = saved_v2_motion_document(case.points);
        let stroke = document.pages[0].strokes_mut().next().unwrap();
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.style.pen_size = Some(case.size);
        rendering.style.color_argb = Some(case.argb);
        rendering.advanced_settings = Some(case.setting.into());
        rendering.tool_type_raw = 1;
        let tool1 = crate::ink::airbrush::saved_v2_from_stroke(stroke).unwrap();
        let tool1_rows = row_bytes(&tool1.rows);
        assert_eq!(sha256_hex(&tool1_rows), case.stream_digest, "{}", case.name);
        if case.setting == "2;" {
            let mut empty = stroke.clone();
            empty.rendering.as_mut().unwrap().advanced_settings = Some(String::new());
            let empty = crate::ink::airbrush::saved_v2_from_stroke(&empty).unwrap();
            assert_eq!(row_bytes(&empty.rows), tool1_rows, "{}", case.name);
        }
        #[cfg(feature = "pdf")]
        let tool1_scene = render_overlay(&document, &options);

        let stroke = document.pages[0].strokes_mut().next().unwrap();
        stroke.rendering.as_mut().unwrap().tool_type_raw = 3;
        let tool3 = crate::ink::airbrush::saved_v2_from_stroke(stroke).unwrap();
        assert_eq!(row_bytes(&tool3.rows), tool1_rows, "{}", case.name);
        #[cfg(feature = "pdf")]
        {
            let tool3_scene = render_overlay(&document, &options);
            assert_eq!(tool3_scene.page.svg, tool1_scene.page.svg, "{}", case.name);
            assert_eq!(
                overlay_pdf(&tool3_scene),
                overlay_pdf(&tool1_scene),
                "{}",
                case.name
            );
            if let Some(expected) = case.frame_digest {
                let frame = raster_frame(&tool1_scene.page);
                assert_eq!(
                    sha256_hex(&bottom_up_rgba(frame.data())),
                    expected,
                    "{}",
                    case.name
                );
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
            assert_eq!(
                sha256_hex(&row_bytes(&output.unwrap().rows)),
                "48dd5d4b6fd51d8d44fed2b5b044f8ce366b793fd8908d09528a340a9075fd2f"
            );
        }
    }
}
