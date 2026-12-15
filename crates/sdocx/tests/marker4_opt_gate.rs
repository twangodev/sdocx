#![cfg(feature = "pdf")]

use sdocx::{
    BoundingBox, Color, Document, DocumentMetadata, Page, PageObject, PageObjectContent,
    RenderOptions, Stroke,
};
fn stroke() -> Stroke {
    let template = sdocx::parse_bytes(include_bytes!(
        "assets/legacy-marker/synthetic-serialized.sdocx"
    ))
    .unwrap();
    let mut s = template.pages[0].strokes().next().unwrap().clone();
    s.bbox = BoundingBox::default();
    s.orientations.clear();
    s.points = vec![
        sdocx::Point { x: 30., y: 30. },
        sdocx::Point { x: 50., y: 40. },
        sdocx::Point { x: 70., y: 55. },
    ];
    s.pressures = vec![0.5; 3];
    s.tilts = vec![0.; 3];
    s.timestamps = vec![0, 8, 16];
    let r = s.rendering.as_mut().unwrap();
    r.metadata = None;
    r.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Marker4".into());
    r.advanced_settings = Some("7;".into());
    r.tool_type_raw = 0;
    r.properties.straighten = false;
    r.properties.fixed_width = false;
    r.properties.replay_only = false;
    r.properties.eraser = false;
    r.properties.alpha_lock = false;
    r.properties.fixed_opacity = false;
    r.properties.rainbow_effect = false;
    r.properties.reveal_mode = false;
    r.properties.generated = false;
    r.style = sdocx::StrokeStyle::default();
    r.style.color_argb = Some(0x803396ff);
    r.style.pen_size = Some(4.);
    s.pen_width = 4.;
    s.color = Some(Color {
        r: 0x33,
        g: 0x96,
        b: 0xff,
    });
    s
}
fn document(object: PageObject) -> Document {
    Document {
        pages: vec![Page {
            uuid: "test".into(),
            width: 256,
            height: 256,
            content_bbox: BoundingBox::default(),
            background_color: Some(Color {
                r: 255,
                g: 255,
                b: 255,
            }),
            template: None,
            background: Default::default(),
            objects: vec![object],
        }],
        metadata: DocumentMetadata::default(),
    }
}

fn options(scale: Option<u32>) -> RenderOptions {
    let mut options = RenderOptions::default();
    options.marker4_v7_finger_output_scale = scale;
    options
}

fn svg(doc: &Document, scale: Option<u32>) -> String {
    sdocx::render_page_svg(doc, 0, &options(scale)).unwrap().svg
}

#[track_caller]
fn assert_fallback(stroke: Stroke, case: impl std::fmt::Debug) {
    let doc = document(stroke.into());
    assert!(svg(&doc, Some(1)) == svg(&doc, None), "{case:?}");
}

#[test]
fn gate_and_fallback() {
    let s = stroke();
    let mut upper = s.clone();
    upper.rendering.as_mut().unwrap().style.pen_size = Some(35.);
    upper.pen_width = 35.;
    let opts = options(Some(1));
    let pdf = |doc: &Document| sdocx::render_document_pdf(doc, &opts, &Default::default()).unwrap();
    let doc = document(s.clone().into());
    let fallback = svg(&doc, None);
    let upper_doc = document(upper.clone().into());
    let upper_fallback = svg(&upper_doc, None);
    // Both public exporters must accept the alias at the lower and upper widths.
    for (source, doc, fallback) in [
        (&s, &doc, fallback.as_str()),
        (&upper, &upper_doc, upper_fallback.as_str()),
    ] {
        let mut alias = source.clone();
        alias.rendering.as_mut().unwrap().pen_name =
            Some("com.samsung.android.sdk.pen.pen.preload.StraightHighlighter".into());
        let alias = document(alias.into());
        let profiled = svg(doc, Some(1));
        assert_ne!(profiled, fallback);
        assert_eq!(svg(&alias, Some(1)), profiled);
        assert_eq!(pdf(&alias), pdf(doc));
    }
    for scale in [0, 3, 5, u32::MAX] {
        assert_eq!(svg(&doc, Some(scale)), fallback, "scale {scale}");
    }
    for width in [0.4, 2., 3.99, 35.01, 800.] {
        let mut v = s.clone();
        v.rendering.as_mut().unwrap().style.pen_size = Some(width);
        assert_fallback(v, width);
    }
    macro_rules! rejected {
        ($field:ident $(.$nested:ident)* = $value:expr) => {{
            let mut variant = s.clone();
            variant.rendering.as_mut().unwrap().$field$(.$nested)* = $value;
            assert_fallback(variant, stringify!($field$(.$nested)*));
        }};
    }
    rejected!(tool_type_raw = 2);
    rejected!(advanced_settings = Some("8;".into()));
    rejected!(pen_name = Some("com.samsung.android.sdk.pen.pen.preload.UnknownMarker".into()));
    rejected!(properties.fixed_width = true);
    rejected!(properties.straighten = true);
    rejected!(properties.replay_only = true);
    rejected!(properties.alpha_lock = true);
    rejected!(properties.fixed_opacity = true);
    rejected!(properties.rainbow_effect = true);
    rejected!(properties.reveal_mode = true);
    rejected!(properties.generated = true);
    rejected!(style.color_type_raw = Some(1));
    rejected!(style.line_type_raw = Some(1));
    rejected!(style.color_argb = None);
    for color in [None, Some(Color { r: 1, g: 2, b: 3 })] {
        let mut variant = s.clone();
        variant.color = color;
        assert_fallback(variant, color);
    }
    let mut missing = s.clone();
    missing.pressures.pop();
    assert_fallback(missing, "missing pressure");
    let mut outside = s;
    outside.points[1].x = 10000.;
    assert_fallback(outside, "point outside canvas");
}

#[test]
fn replay_and_descendants_use_fallback() {
    let s = stroke();
    let doc = document(s.clone().into());
    let layout = sdocx::layout_document(&doc);
    let fallback = options(None);
    let selected = options(Some(1));
    assert_eq!(
        sdocx::render_layout_page_replay_svg(&doc, &layout, 0, &fallback)
            .unwrap()
            .svg,
        sdocx::render_layout_page_replay_svg(&doc, &layout, 0, &selected)
            .unwrap()
            .svg
    );
    let mut child: PageObject = s.into();
    child.content = PageObjectContent::Descendant(Box::new(child.content));
    let descendant = document(child);
    assert_eq!(svg(&descendant, None), svg(&descendant, Some(1)));
}
