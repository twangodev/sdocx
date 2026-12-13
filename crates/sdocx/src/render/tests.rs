mod airbrush;
mod calligraphy;
mod chinesebrush;
mod defaultpen;
#[cfg(feature = "serde")]
mod fountain;
mod highlighter_composition;
mod images;
mod inkpen;
mod inkpen2;
mod inkpen2_v1;
mod line_gradients;
mod magicpen;
mod marker;
mod oblique;
mod pencil3;
mod radial_line_gradients;
mod svg_pages;
mod text_markup;
mod themes;

use super::{RenderOptions, RenderTheme, render_document_svg};
use crate::{
    BoundingBox, Color, Document, DocumentMetadata, Page, Point, RichTextBox, Stroke,
    StrokeProperties, StrokeRendering, StrokeStyle, layout_document,
};

#[cfg(feature = "pdf")]
fn pdf_object_dictionary(object: &lopdf::Object) -> Option<&lopdf::Dictionary> {
    match object {
        lopdf::Object::Stream(stream) => Some(&stream.dict),
        lopdf::Object::Dictionary(dict) => Some(dict),
        _ => None,
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn oblique_saved_stroke(selected_v1: bool) -> Stroke {
    let (points, pressures, timestamps, pen_size) = if selected_v1 {
        (
            vec![(10.0, 20.0), (18.0, 25.0), (26.0, 20.0)],
            vec![0.5; 3],
            vec![0, 8, 16],
            4.0,
        )
    } else {
        (
            vec![(0.0, 0.0), (5.0, 0.0)],
            vec![0.5, 0.75],
            vec![100, 110],
            1.0,
        )
    };
    let argb = 0x8011_2233;
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.ObliquePen".into()),
            advanced_settings: (!selected_v1).then(|| "4;".into()),
            tool_type_raw: 0,
            properties: StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: true,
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
                color_argb: Some(argb),
                pen_size: Some(pen_size),
                stroke_type_raw: Some(0),
                color_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: points.into_iter().map(|(x, y)| Point { x, y }).collect(),
        pressures,
        timestamps,
        tilts: Vec::new(),
        orientations: Vec::new(),
        color: Some(Color {
            r: 0x11,
            g: 0x22,
            b: 0x33,
        }),
        pen_width: pen_size,
    }
}

fn render_objects(objects: Vec<crate::PageObject>, replay: bool) -> String {
    let mut page = page_with_uncolored_stroke();
    page.objects = objects;
    let document = document(page);
    if replay {
        let layout = layout_document(&document);
        super::render_layout_page_replay_svg(&document, &layout, 0, &RenderOptions::default())
            .unwrap()
            .svg
    } else {
        render_document_svg(&document, &RenderOptions::default())[0]
            .svg
            .clone()
    }
}

pub(super) fn page_with_uncolored_stroke() -> Page {
    Page {
        uuid: "page".into(),
        width: 100,
        height: 100,
        content_bbox: BoundingBox::default(),
        background_color: None,
        template: None,
        background: Default::default(),
        objects: vec![
            Stroke {
                rendering: None,
                bbox: BoundingBox::default(),
                points: vec![Point { x: 1.0, y: 1.0 }, Point { x: 9.0, y: 9.0 }],
                pressures: Vec::new(),
                timestamps: Vec::new(),
                tilts: Vec::new(),
                orientations: Vec::new(),
                color: None,
                pen_width: 2.0,
            }
            .into(),
        ],
    }
}

fn inkpen_v1_stroke() -> Stroke {
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into()),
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
                binary_added: false,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: StrokeStyle {
                color_argb: Some(0x8033_6699),
                pen_size: Some(10.0),
                stroke_type_raw: Some(0),
                color_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: vec![
            Point { x: 0.0, y: 0.0 },
            Point { x: 10.0, y: 0.0 },
            Point { x: 20.0, y: 0.0 },
            Point { x: 30.0, y: 10.0 },
        ],
        pressures: vec![0.25, 0.5, 0.75, 1.0],
        timestamps: vec![10, 20, 30, 40],
        tilts: vec![0.0; 4],
        orientations: vec![0.0; 4],
        color: None,
        pen_width: 10.0,
    }
}

pub(super) fn document(page: Page) -> Document {
    Document {
        pages: vec![page],
        metadata: DocumentMetadata {
            default_page_dimensions: Some((1080, 1527)),
            orientation: Some(0),
            ..DocumentMetadata::default()
        },
    }
}

#[test]
fn saved_singleton_strokes_are_not_admitted_to_page_paint_or_replay() {
    let page = page_with_uncolored_stroke();
    let crate::PageObjectContent::Stroke(generic) = page.objects[0].content.leaf() else {
        panic!("expected stroke fixture");
    };
    let mut generic = generic.clone();
    generic.points.truncate(1);
    generic.points[0] = Point { x: 40.0, y: 40.0 };
    generic.pressures.truncate(1);
    generic.timestamps.truncate(1);
    generic.tilts.truncate(1);
    generic.orientations.truncate(1);

    let mut native = inkpen2_color_stroke(0xff00_0000, None);
    native.points.truncate(1);
    native.points[0] = Point { x: 40.0, y: 40.0 };
    native.pressures.truncate(1);
    native.timestamps.truncate(1);
    native.tilts.truncate(1);
    native.orientations.truncate(1);
    let mut chinese = native.clone();
    chinese.rendering.as_mut().unwrap().pen_name = Some("ChineseBrush".into());

    for stroke in [&generic, &chinese, &native] {
        let options = RenderOptions::default();
        let prepared = [
            super::prepare_stroke_for_page(stroke, false),
            super::prepare_stroke_for_page_with_theme(
                stroke,
                RenderTheme::for_canvas(false),
                &options,
            ),
            super::prepare_stroke_for_viewport_with_theme(
                stroke,
                RenderTheme::for_canvas(false),
                &options,
                [100, 100],
            ),
        ];
        for prepared in &prepared {
            assert!(prepared.points.is_empty());
            assert!(prepared.bounds.is_none());
            assert_eq!(prepared.sample_ends.as_deref(), Some(&[0][..]));
        }
        #[cfg(feature = "serde")]
        {
            let serialized = serde_json::to_value(&prepared[1]).unwrap();
            assert_eq!(serialized["points"], serde_json::json!([]));
            assert_eq!(serialized["bounds"], serde_json::Value::Null);
        }

        let mut page = page_with_uncolored_stroke();
        page.objects = vec![stroke.clone().into()];
        let source = document(page);
        let normal = render_document_svg(&source, &RenderOptions::default())[0]
            .svg
            .clone();
        let replay = super::render_layout_page_replay_svg(
            &source,
            &layout_document(&source),
            0,
            &RenderOptions::default(),
        )
        .unwrap()
        .svg;
        assert!(!normal.contains("<path"), "singleton page export painted");
        assert!(!normal.contains("<circle"), "singleton page export painted");
        assert!(!replay.contains("<path"), "singleton replay painted");
        assert!(!replay.contains("<circle"), "singleton replay painted");

        #[cfg(feature = "pdf")]
        {
            let bytes = crate::render_document_pdf(
                &source,
                &RenderOptions::default(),
                &crate::PdfOptions::default(),
            )
            .unwrap();
            let pdf = lopdf::Document::load_mem(&bytes).unwrap();
            let page_id = *pdf.get_pages().values().next().unwrap();
            let content = pdf.get_page_content(page_id).unwrap();
            let mut blank_page = page_with_uncolored_stroke();
            blank_page.objects.clear();
            let blank = document(blank_page);
            let blank_bytes = crate::render_document_pdf(
                &blank,
                &RenderOptions::default(),
                &crate::PdfOptions::default(),
            )
            .unwrap();
            let blank_pdf = lopdf::Document::load_mem(&blank_bytes).unwrap();
            let blank_id = *blank_pdf.get_pages().values().next().unwrap();
            assert_eq!(
                content,
                blank_pdf.get_page_content(blank_id).unwrap(),
                "singleton PDF export must match a page with no stroke"
            );
        }
    }

    let mut coincident = generic.clone();
    coincident.points.push(coincident.points[0]);
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![coincident.into()];
    let svg = render_document_svg(&document(page), &RenderOptions::default())[0]
        .svg
        .clone();
    assert!(
        svg.contains("<polyline"),
        "two-point tap was rejected: {svg}"
    );

    assert_eq!(crate::prepare_stroke(&generic, false).points.len(), 1);
}

fn inkpen2_color_stroke(argb: u32, color_override: Option<Color>) -> Stroke {
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.InkPen2".into()),
            advanced_settings: Some("9;".into()),
            tool_type_raw: 2,
            properties: StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: true,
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
                color_argb: Some(argb),
                pen_size: Some(4.0),
                initial_tolerance: Some(0.0),
                line_type_raw: Some(0),
                stroke_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: vec![Point { x: 0.0, y: 0.0 }, Point { x: 8.0, y: 0.0 }],
        pressures: vec![0.25, 0.5],
        timestamps: vec![100, 110],
        tilts: vec![0.0, 0.0],
        orientations: vec![0.0, 0.0],
        color: color_override,
        pen_width: 4.0,
    }
}

#[cfg(feature = "serde")]
fn fountain_color_stroke(advanced_setting: &str) -> Stroke {
    let mut stroke = super::fountain::test_stroke();
    stroke.points = vec![
        Point { x: 10., y: 10. },
        Point { x: 30., y: 20. },
        Point { x: 40., y: 40. },
    ];
    stroke.pressures = vec![0.2, 0.7, 0.4];
    stroke.timestamps = vec![0, 10, 20];
    stroke.tilts = vec![0.4, 0.6, 0.5];
    stroke.color = None;
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.advanced_settings = Some(advanced_setting.into());
    rendering.style.color_argb = None;
    rendering.style.color_type_raw = Some(0);
    rendering.style.pen_size = Some(2.5);
    rendering.style.initial_tolerance = (advanced_setting == "14;").then_some(0.0);
    stroke.pen_width = 2.5;
    stroke
}

#[test]
fn saved_textured_brush_rgb_is_bounded_to_observed_profiles() {
    const PENCIL2: &str = "com.samsung.android.sdk.pen.pen.preload.Pencil2";
    const COLORED_PENCIL: &str = "com.samsung.android.sdk.pen.pen.preload.ColoredPencil";
    const WATERCOLOR: &str = "com.samsung.android.sdk.pen.pen.preload.WaterColorBrush";
    const SIMPLE_BRUSH: &str = "com.samsung.android.sdk.pen.pen.preload.Brush";
    let source = crate::parse_bytes(include_bytes!(
        "../../tests/assets/chinesebrush/synthetic_v3.sdocx"
    ))
    .unwrap();
    let make_document = |pen_name: &str, advanced_setting: Option<&str>| {
        let mut document = source.clone();
        let stroke = document.pages[0].strokes_mut().next().unwrap();
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.pen_name = Some(pen_name.to_owned());
        rendering.advanced_settings = advanced_setting.map(str::to_owned);
        rendering.tool_type_raw = 2;
        rendering.style.color_argb = Some(0x8044_aaee);
        rendering.style.color_type_raw = Some(0);
        rendering.style.stroke_type_raw = Some(0);
        rendering.properties.replay_only = false;
        rendering.properties.eraser = false;
        rendering.properties.fixed_width = false;
        rendering.properties.top_layer_pen = false;
        rendering.properties.alpha_lock = false;
        rendering.properties.fixed_opacity = false;
        rendering.properties.rainbow_effect = false;
        rendering.properties.straighten = false;
        rendering.properties.reveal_mode = false;
        stroke.color = None;
        document
    };

    // Native Drawing controls preserve saved RGB for the selected factory
    // routes; the SimpleBrush color control is synthetic and uses an identity
    // host conversion. These SVG
    // checks cover RGB selection only; they do not assert mask/texture
    // paint or whole-stroke alpha parity.
    for (pen_name, setting) in [
        (PENCIL2, Some("")),
        (PENCIL2, Some("14;")),
        (COLORED_PENCIL, Some("4;")),
        (WATERCOLOR, None),
        (WATERCOLOR, Some("")),
        (SIMPLE_BRUSH, None),
    ] {
        let document = make_document(pen_name, setting);
        let stroke = document.pages[0].strokes().next().unwrap();
        assert_eq!(
            super::stroke_source_color(stroke),
            Some(Color {
                r: 0x44,
                g: 0xaa,
                b: 0xee,
            })
        );
        assert_eq!(super::stroke_paint(stroke, false).color, "#44aaee");
        assert_eq!(super::prepare_stroke_for_page(stroke, false).opacity, 1.0);
        let svg = render_document_svg(&document, &RenderOptions::default())[0]
            .svg
            .clone();
        assert!(
            svg.contains(r##"stroke="#44aaee""##),
            "{pen_name} {setting:?}"
        );
    }

    let mut public_override = make_document(SIMPLE_BRUSH, None);
    public_override.pages[0].strokes_mut().next().unwrap().color = Some(Color {
        r: 0x12,
        g: 0x34,
        b: 0x56,
    });
    let public_stroke = public_override.pages[0].strokes().next().unwrap();
    assert_eq!(super::stroke_paint(public_stroke, false).color, "#123456");
    assert!(
        render_document_svg(&public_override, &RenderOptions::default())[0]
            .svg
            .contains(r##"stroke="#123456""##)
    );

    let mut pencil = make_document(PENCIL2, Some("14;"));
    pencil.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .style
        .color_argb = Some(0x8033_6699);
    assert_eq!(
        super::stroke_paint(pencil.pages[0].strokes().next().unwrap(), false).color,
        "#336699"
    );
    let mut explicit = pencil.clone();
    explicit.pages[0].strokes_mut().next().unwrap().color = Some(Color {
        r: 0x33,
        g: 0x66,
        b: 0x99,
    });
    assert_eq!(
        render_document_svg(&pencil, &RenderOptions::default())[0].svg,
        render_document_svg(&explicit, &RenderOptions::default())[0].svg
    );
    #[cfg(feature = "pdf")]
    {
        let pdf = |doc| {
            crate::render_document_pdf(
                doc,
                &RenderOptions::default(),
                &crate::PdfOptions::default(),
            )
            .unwrap()
        };
        assert_eq!(pdf(&pencil), pdf(&explicit));
    }
    let mut override_color = pencil.clone();
    override_color.pages[0].strokes_mut().next().unwrap().color = Some(Color {
        r: 0x12,
        g: 0x34,
        b: 0x56,
    });
    assert_eq!(
        super::stroke_paint(override_color.pages[0].strokes().next().unwrap(), false).color,
        "#123456"
    );
    for setting in [None, Some("1;"), Some("13;")] {
        let unsupported = make_document(PENCIL2, setting);
        assert_eq!(
            super::stroke_paint(unsupported.pages[0].strokes().next().unwrap(), false).color,
            "#1a1a1a"
        );
        let mut default_color = unsupported.clone();
        default_color.pages[0].strokes_mut().next().unwrap().color = Some(Color {
            r: 0x1a,
            g: 0x1a,
            b: 0x1a,
        });
        assert_eq!(
            render_document_svg(&unsupported, &RenderOptions::default())[0].svg,
            render_document_svg(&default_color, &RenderOptions::default())[0].svg
        );
        #[cfg(feature = "pdf")]
        assert_eq!(
            crate::render_document_pdf(
                &unsupported,
                &RenderOptions::default(),
                &crate::PdfOptions::default()
            )
            .unwrap(),
            crate::render_document_pdf(
                &default_color,
                &RenderOptions::default(),
                &crate::PdfOptions::default()
            )
            .unwrap()
        );
    }

    type RejectedCase = (&'static str, fn(&mut Stroke));
    let rejected: [RejectedCase; 16] = [
        ("unobserved ColoredPencil version", |s| {
            s.rendering.as_mut().unwrap().advanced_settings = Some("3;".into())
        }),
        ("unobserved WaterColor version", |s| {
            s.rendering.as_mut().unwrap().advanced_settings = Some("1;".into())
        }),
        ("tool type", |s| {
            s.rendering.as_mut().unwrap().tool_type_raw = 1
        }),
        ("color type", |s| {
            s.rendering.as_mut().unwrap().style.color_type_raw = Some(1)
        }),
        ("stroke type", |s| {
            s.rendering.as_mut().unwrap().style.stroke_type_raw = Some(1)
        }),
        ("rainbow effect", |s| {
            s.rendering.as_mut().unwrap().properties.rainbow_effect = true
        }),
        ("replay only", |s| {
            s.rendering.as_mut().unwrap().properties.replay_only = true
        }),
        ("eraser", |s| {
            s.rendering.as_mut().unwrap().properties.eraser = true
        }),
        ("fixed width", |s| {
            s.rendering.as_mut().unwrap().properties.fixed_width = true
        }),
        ("top layer", |s| {
            s.rendering.as_mut().unwrap().properties.top_layer_pen = true
        }),
        ("alpha lock", |s| {
            s.rendering.as_mut().unwrap().properties.alpha_lock = true
        }),
        ("fixed opacity", |s| {
            s.rendering.as_mut().unwrap().properties.fixed_opacity = true
        }),
        ("straighten", |s| {
            s.rendering.as_mut().unwrap().properties.straighten = true
        }),
        ("reveal mode", |s| {
            s.rendering.as_mut().unwrap().properties.reveal_mode = true
        }),
        ("metadata", |s| {
            s.rendering.as_mut().unwrap().metadata = None
        }),
        ("missing saved color", |s| {
            s.rendering.as_mut().unwrap().style.color_argb = None
        }),
    ];
    for (reason, mutate) in rejected {
        for (pen, setting) in [
            (WATERCOLOR, None),
            (SIMPLE_BRUSH, None),
            (PENCIL2, Some("14;")),
        ] {
            let mut unsupported = make_document(pen, setting);
            let stroke = unsupported.pages[0].strokes_mut().next().unwrap();
            mutate(stroke);
            assert_eq!(
                super::stroke_paint(stroke, false).color,
                "#1a1a1a",
                "{pen}: {reason}"
            );
        }
    }

    let unsupported = make_document(SIMPLE_BRUSH, Some(""));
    assert_eq!(
        super::stroke_paint(unsupported.pages[0].strokes().next().unwrap(), false).color,
        "#1a1a1a"
    );

    let unsupported = make_document(COLORED_PENCIL, Some("3;"));
    assert!(
        render_document_svg(&unsupported, &RenderOptions::default())[0]
            .svg
            .contains(r##"stroke="#1a1a1a""##)
    );
}

pub(super) fn theme_test_text() -> RichTextBox {
    RichTextBox {
        text_area_type: None,
        bbox: BoundingBox {
            x_min: 10.,
            y_min: 20.,
            x_max: 95.,
            y_max: 90.,
        },
        rotation_degrees: None,
        text: "visible".into(),
        color: Some(Color { r: 0, g: 0, b: 0 }),
        highlight_color: None,
        underline: false,
        font_size: Some(12.),
        runs: vec![],
        spans: vec![],
        paragraphs: vec![],
        object_spans: vec![],
        text_sections: vec![],
        margins: None,
        gravity: None,
    }
}

#[test]
fn clamps_pressure_while_rendering_strokes() {
    let mut page = page_with_uncolored_stroke();
    page.strokes_mut().next().unwrap().pressures = vec![f64::MAX, f64::MAX];
    let pages = render_document_svg(&document(page), &RenderOptions::default());

    assert!(pages[0].svg.contains(r#"stroke-width="0.80""#));
    assert!(!pages[0].svg.contains("inf"));
}

fn marker(top_layer: bool, x: f64) -> Stroke {
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.Marker2".into()),
            advanced_settings: Some("2;".into()),
            tool_type_raw: 2,
            properties: StrokeProperties {
                compressed: false,
                replay_only: false,
                stylus_channels: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: top_layer,
                alpha_lock: false,
                binary_added: true,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: StrokeStyle {
                color_argb: Some(0x80ff_ee00),
                pen_size: Some(8.),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        // Saved Drawing requires two source events even for a stationary tap.
        points: vec![Point { x, y: 20. }; 2],
        pressures: vec![0.4; 2],
        timestamps: vec![],
        tilts: vec![],
        orientations: vec![],
        color: Some(Color {
            r: 255,
            g: 238,
            b: 0,
        }),
        pen_width: 8.,
    }
}
