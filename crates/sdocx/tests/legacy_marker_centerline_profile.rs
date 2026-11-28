#![cfg(feature = "pdf")]

#[path = "helpers/legacy_marker_render.rs"]
mod native;

use sdocx::{
    Color, Document, LegacyMarkerCenterlineProfile, PageObjectContent, PdfOptions, Point,
    RenderOptions, Stroke, parse_bytes, render_document_pdf, render_document_svg,
};

const STRAIGHT: &[(f64, f64)] = &[(10., 20.), (18., 20.), (26., 20.), (35., 20.)];
const BEND: &[(f64, f64)] = &[(10., 20.), (10., 28.), (18., 28.), (18., 36.)];
const LONG_TURNS: &[(f64, f64)] = &[
    (10., 20.),
    (10., 28.),
    (18., 28.),
    (18., 36.),
    (26., 36.),
    (26., 44.),
];
const STRAIGHT_PNG: &[u8] =
    include_bytes!("fixtures/native/render_pens/legacy-marker/straight.png");
const BEND_PNG: &[u8] = include_bytes!("fixtures/native/render_pens/legacy-marker/bend.png");
const ALPHA40_PNG: &[u8] = include_bytes!("fixtures/native/render_pens/legacy-marker/alpha40.png");

type NativeMarkerCase = (&'static [(f64, f64)], u32, &'static [u8]);

fn observed_colors() -> [NativeMarkerCase; 4] {
    [
        (STRAIGHT, 0x80ffcb30, STRAIGHT_PNG),
        (BEND, 0x80ffcb30, BEND_PNG),
        (STRAIGHT, 0x40ffcb30, ALPHA40_PNG),
        (
            LONG_TURNS,
            0xc844aaee,
            include_bytes!("fixtures/native/itest_pens/legacy-marker/long-blue.png"),
        ),
    ]
}

fn marker_document(
    points: &[(f64, f64)],
    size: f32,
    argb: Option<u32>,
    setting: Option<&str>,
) -> Document {
    let original = parse_bytes(include_bytes!(
        "assets/legacy-marker/synthetic-serialized.sdocx"
    ))
    .unwrap();
    let mut stroke = original.pages[0].strokes().next().unwrap().clone();
    stroke.points = points.iter().map(|&(x, y)| Point { x, y }).collect();
    stroke.pressures = vec![0.5; points.len()];
    stroke.pen_width = size;
    stroke.color = argb.map(|c| Color {
        r: (c >> 16) as u8,
        g: (c >> 8) as u8,
        b: c as u8,
    });
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.style.pen_size = Some(size);
    rendering.style.color_argb = argb;
    rendering.advanced_settings = setting.map(str::to_owned);
    let mut page = original.pages.into_iter().next().unwrap();
    page.objects = vec![stroke.into()];
    page.width = 1920;
    page.height = 1080;
    page.template = None;
    page.background = Default::default();
    page.background_color = None;
    Document {
        pages: vec![page],
        metadata: Default::default(),
    }
}

fn stroke_mut(document: &mut Document) -> &mut Stroke {
    match &mut document.pages[0].objects[0].content {
        PageObjectContent::Stroke(stroke) => stroke,
        _ => unreachable!("marker fixture contains one stroke"),
    }
}

fn set_setting(document: &mut Document, setting: &str) {
    stroke_mut(document)
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = Some(setting.to_owned());
}

fn profile(screen_width: u32, screen_height: u32) -> RenderOptions {
    let mut options = RenderOptions::default();
    options.legacy_marker_centerline_profile = Some(LegacyMarkerCenterlineProfile {
        screen_width,
        screen_height,
    });
    options
}

fn svg(document: &Document, options: &RenderOptions) -> String {
    render_document_svg(document, options).remove(0).svg
}
fn pdf(document: &Document, options: &RenderOptions) -> Vec<u8> {
    render_document_pdf(document, options, &PdfOptions::default()).unwrap()
}
fn assert_profile_pdf(document: &Document, options: &RenderOptions) {
    let exported = pdf(document, options);
    assert_ne!(exported, pdf(document, &RenderOptions::default()));
    assert_eq!(
        lopdf::Document::load_mem(&exported)
            .unwrap()
            .get_pages()
            .len(),
        1
    );
}
fn assert_fallback(document: &Document, profile: &RenderOptions) {
    assert_eq!(
        svg(document, profile),
        svg(document, &RenderOptions::default())
    );
}

#[test]
fn profile_improves_varied_native_controls_and_falls_back_for_unsupported_metadata() {
    let options = profile(1920, 1080);
    let cases: &[NativeMarkerCase] = &[
        (STRAIGHT, 0x80ffcb30, STRAIGHT_PNG),
        (STRAIGHT, 0x40ffcb30, ALPHA40_PNG),
        (BEND, 0x80ffcb30, BEND_PNG),
        (
            &[(10., 20.), (10., 28.), (18., 28.), (18., 28.)],
            0x80ffcb30,
            include_bytes!("fixtures/native/itest_pens/legacy-marker/repeat-final.png"),
        ),
        (
            &[(10., 20.), (18., 20.), (10., 25.), (2., 30.)],
            0x80ffcb30,
            include_bytes!("fixtures/native/itest_pens/legacy-marker/turn.png"),
        ),
        (
            &[(10., 20.), (18., 20.), (10., 15.), (2., 10.)],
            0x80ffcb30,
            include_bytes!("fixtures/native/itest_pens/legacy-marker/mirrored.png"),
        ),
        (
            &[(10., 20.), (18., 20.), (10., 20.), (2., 20.)],
            0x80ffcb30,
            include_bytes!("fixtures/native/itest_pens/legacy-marker/reverse.png"),
        ),
        (
            &[
                (10., 20.),
                (10.5, 20.),
                (10., 28.),
                (10.5, 28.),
                (18., 28.),
                (18., 36.),
            ],
            0x80ffcb30,
            BEND_PNG,
        ),
        (
            LONG_TURNS,
            0x80ffcb30,
            include_bytes!("fixtures/native/itest_pens/legacy-marker/long-turns.png"),
        ),
    ];
    for &(points, color, png) in cases {
        let doc = marker_document(points, 12., Some(color), None);
        let improved = native::white_rgb_error(&svg(&doc, &options), png);
        let fallback = native::white_rgb_error(&svg(&doc, &RenderOptions::default()), png);
        assert!(improved <= fallback, "{points:?}: {improved} > {fallback}");
        assert_profile_pdf(&doc, &options);
    }
    let bend = marker_document(BEND, 12., Some(0x80ffcb30), None);
    let mut unknown = bend.clone();
    set_setting(&mut unknown, "unknown");
    assert_fallback(&unknown, &options);
    for points in [
        vec![(10., 20.); 16_385],
        vec![(f64::NAN, 20.), (20., 20.), (30., 20.)],
        vec![(10., 20.), (10.5, 20.), (11., 20.)],
        vec![(10., 20.), (30., 20.)],
        vec![(10., 20.), (20., 20.), (20., 20.)],
    ] {
        assert_fallback(
            &marker_document(&points, 12., Some(0x80ffcb30), None),
            &options,
        );
    }
    for (w, h) in [(0, 1080), (1920, 0), (u32::MAX, 1080), (1920, u32::MAX)] {
        assert_fallback(&bend, &profile(w, h));
    }
    let mut rotated = bend;
    stroke_mut(&mut rotated)
        .rendering
        .as_mut()
        .unwrap()
        .metadata
        .as_mut()
        .unwrap()
        .rotation_degrees = Some(45.);
    assert_fallback(&rotated, &options);
}
#[test]
fn profile_improves_varied_screen_native_control() {
    let points = &[
        (50., 50.),
        (58., 56.),
        (65., 49.),
        (69., 58.),
        (78., 61.),
        (84., 53.),
    ];
    let doc = marker_document(points, 8., Some(0xc84080f0), None);
    let options = profile(720, 480);
    let png = include_bytes!("fixtures/native/render_pens/legacy-marker/varied-screen.png");
    assert!(
        native::white_rgb_error(&svg(&doc, &options), png)
            < native::white_rgb_error(&svg(&doc, &RenderOptions::default()), png)
    );
    assert_profile_pdf(&doc, &options);
}
#[test]
fn explicit_empty_setting_uses_only_opt_in_profile_for_observed_colors() {
    let options = profile(1920, 1080);
    for (points, argb, png) in observed_colors() {
        let mut doc = marker_document(points, 12., Some(argb), Some(""));
        let generic = sdocx::prepare_stroke(doc.pages[0].strokes().next().unwrap(), false);
        assert_eq!(generic.opacity, 1.);
        assert!((generic.width - 4.8).abs() < 1e-12);
        assert!(
            native::white_rgb_error(&svg(&doc, &options), png)
                < native::white_rgb_error(&svg(&doc, &RenderOptions::default()), png)
        );
        assert_profile_pdf(&doc, &options);
        set_setting(&mut doc, "unknown");
        assert_fallback(&doc, &options);
    }
}
#[test]
fn empty_setting_missing_color_uses_native_black_only_in_opt_in_profile() {
    let options = profile(1920, 1080);
    for (points, png) in [
        (
            STRAIGHT,
            include_bytes!("fixtures/native/itest_pens/legacy-marker/omitted-straight.png")
                .as_slice(),
        ),
        (
            BEND,
            include_bytes!("fixtures/native/itest_pens/legacy-marker/omitted-bend.png").as_slice(),
        ),
    ] {
        let mut doc = marker_document(points, 12., None, Some(""));
        let generic = sdocx::prepare_stroke(doc.pages[0].strokes().next().unwrap(), false);
        assert_eq!(generic.color, "#1a1a1a");
        assert!((generic.width - 4.8).abs() < 1e-12);
        let new = svg(&doc, &options);
        assert!(new.contains("#000000"));
        assert!(
            native::white_rgb_error(&new, png)
                < native::white_rgb_error(&svg(&doc, &RenderOptions::default()), png)
        );
        assert_profile_pdf(&doc, &options);
        let new_pdf = pdf(&doc, &options);
        set_setting(&mut doc, "1;");
        assert_eq!(new, svg(&doc, &options));
        assert_eq!(new_pdf, pdf(&doc, &options));
        set_setting(&mut doc, "");
        stroke_mut(&mut doc).color = Some(Color {
            r: 0x33,
            g: 0x66,
            b: 0x99,
        });
        assert!(svg(&doc, &options).contains("#336699"));
        set_setting(&mut doc, "unsupported");
        assert_fallback(&doc, &options);
    }
}
#[test]
fn literal_one_setting_matches_empty_opt_in_without_changing_generic() {
    let options = profile(1920, 1080);
    for (points, argb, _) in observed_colors() {
        let mut doc = marker_document(points, 12., Some(argb), Some("1;"));
        let generic = sdocx::prepare_stroke(doc.pages[0].strokes().next().unwrap(), false);
        assert_eq!(generic.opacity, 1.);
        assert!((generic.width - 4.8).abs() < 1e-12);
        let literal_svg = svg(&doc, &options);
        let literal_pdf = pdf(&doc, &options);
        assert_ne!(literal_svg, svg(&doc, &RenderOptions::default()));
        set_setting(&mut doc, "");
        assert_eq!(literal_svg, svg(&doc, &options));
        assert_eq!(literal_pdf, pdf(&doc, &options));
        for setting in ["2;", "01;", "1;extra"] {
            set_setting(&mut doc, setting);
            assert_fallback(&doc, &options);
        }
    }
}
