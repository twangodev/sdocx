#![cfg(feature = "render")]

#[path = "support/text_fixture.rs"]
mod text_fixture;

#[cfg(feature = "pdf")]
#[path = "support/pdf_objects.rs"]
mod pdf_objects;

#[cfg(feature = "pdf")]
#[path = "support/pdf_cid.rs"]
mod pdf_cid;
#[cfg(feature = "pdf")]
#[path = "support/pdf_operators.rs"]
mod pdf_operators;

#[cfg(feature = "serde")]
#[path = "support/table_fixture.rs"]
mod table_fixture;

#[cfg(any(feature = "pdf", feature = "serde"))]
#[path = "support/svg_geometry.rs"]
mod svg_geometry;

use base64::Engine;
use sdocx::fonts::{FontBook, fontdb};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use text_fixture::{closed_span as span, font_name};

use sdocx::{
    BoundingBox, Color, Document, DocumentMetadata, ObjectSpanLayoutConstraint,
    ObjectSpanLayoutOption, ObjectType, Page, PageElement, RichTextBox, RichTextCodeBlock,
    RichTextObjectContent, RichTextObjectSpan, RichTextRun, RichTextSpan, RichTextSpanType,
};

#[derive(Clone, Copy, Debug)]
enum Context {
    Standalone,
    Flow,
    Code,
    #[cfg(feature = "serde")]
    Table,
}

const CONTEXTS: &[Context] = &[
    Context::Standalone,
    Context::Flow,
    Context::Code,
    #[cfg(feature = "serde")]
    Context::Table,
];

#[cfg(feature = "pdf")]
fn uses_prepared_table_drawing(context: Context) -> bool {
    match context {
        #[cfg(feature = "serde")]
        Context::Table => true,
        _ => false,
    }
}

fn bounds() -> BoundingBox {
    BoundingBox {
        x_min: 20.0,
        y_min: 20.0,
        x_max: 1620.0,
        y_max: 420.0,
    }
}

fn text(value: &str) -> RichTextBox {
    RichTextBox {
        color: Some(Color { r: 0, g: 0, b: 0 }),
        ..text_fixture::plain_text(value, bounds(), 10.0)
    }
}

fn hyperlink(start: u32, end: u32) -> RichTextSpan {
    let target = "https://example.com/styled";
    let payload = [
        9_u32.to_le_bytes().to_vec(),
        0_u32.to_le_bytes().to_vec(),
        (target.encode_utf16().count() as u32)
            .to_le_bytes()
            .to_vec(),
        target.encode_utf16().flat_map(u16::to_le_bytes).collect(),
    ]
    .concat();
    span(RichTextSpanType::Hyperlink, start, end, &payload)
}

#[cfg(feature = "serde")]
fn table(content: RichTextBox) -> RichTextObjectContent {
    RichTextObjectContent::Table(Box::new(table_fixture::single_cell_table(
        bounds(),
        1600.0,
        400.0,
        content,
    )))
}

fn document(context: Context, mut content: RichTextBox) -> Document {
    let embedded = match context {
        Context::Standalone => None,
        Context::Flow => {
            content.bbox = BoundingBox::default();
            None
        }
        Context::Code => Some((
            ObjectType::CodeBlock,
            RichTextObjectContent::CodeBlock(Box::new(RichTextCodeBlock {
                bbox: bounds(),
                rotation_degrees: None,
                title: None,
                body: Some(content.clone()),
            })),
        )),
        #[cfg(feature = "serde")]
        Context::Table => Some((ObjectType::Table, table(content.clone()))),
    };
    if let Some((object_type, embedded)) = embedded {
        content = text("\u{fffc}");
        content.bbox = BoundingBox::default();
        content.object_spans.push(RichTextObjectSpan {
            object_type,
            object_data: Vec::new(),
            content: Some(embedded),
            text_index_utf16: 0,
            layout_option: ObjectSpanLayoutOption::Block,
            layout_constraint: ObjectSpanLayoutConstraint::Normal,
        });
    }
    Document {
        pages: vec![Page {
            uuid: "styles".into(),
            width: 1800,
            height: 800,
            content_bbox: bounds(),
            background_color: Some(Color {
                r: 255,
                g: 255,
                b: 255,
            }),
            template: None,
            background: Default::default(),
            objects: vec![PageElement::TextBox(content).into()],
        }],
        metadata: DocumentMetadata {
            default_page_dimensions: Some((1080, 1527)),
            orientation: Some(0),
            ..DocumentMetadata::default()
        },
    }
}

fn render(context: Context, content: RichTextBox) -> String {
    sdocx::render_page_svg(&document(context, content), 0, &Default::default())
        .unwrap()
        .svg
}

fn tspan<'a>(xml: &'a roxmltree::Document<'a>, value: &str) -> roxmltree::Node<'a, 'a> {
    xml.descendants()
        .find(|node| node.has_tag_name("tspan") && node.text() == Some(value))
        .unwrap_or_else(|| panic!("missing text span {value:?}"))
}

fn assert_italic_presentation(
    node: roxmltree::Node<'_, '_>,
    native_synthetic: bool,
    context: impl std::fmt::Debug,
) {
    if native_synthetic {
        assert_ne!(node.attribute("font-style"), Some("italic"), "{context:?}");
        assert!(
            node.ancestors().any(|ancestor| {
                ancestor.has_tag_name("g")
                    && ancestor
                        .attribute("transform")
                        .is_some_and(|value| value.contains("-0.25000"))
            }),
            "{context:?}: native synthetic italic lacks its shear"
        );
    } else {
        assert_eq!(node.attribute("font-style"), Some("italic"), "{context:?}");
    }
}

fn assert_decoration(
    xml: &roxmltree::Document<'_>,
    node: roxmltree::Node<'_, '_>,
    expected: Option<&str>,
) {
    if node.attribute("text-decoration") == expected {
        return;
    }
    assert_eq!(node.attribute("text-decoration"), None);
    let offset = match expected.unwrap() {
        "underline" => f64::from(1.0_f32 / 9.0),
        "line-through" => f64::from(-2.0_f32 / 7.0),
        other => panic!("unexpected decoration {other}"),
    };
    let size: f64 = node.attribute("font-size").unwrap().parse().unwrap();
    let x: f64 = node
        .attribute("x")
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let baseline: f64 = node.attribute("y").unwrap().parse().unwrap();
    assert!(
        xml.descendants().any(|rectangle| {
            if !rectangle.has_tag_name("rect")
                || rectangle.attribute("fill") != node.attribute("fill")
            {
                return false;
            }
            let number = |name| {
                rectangle
                    .attribute(name)
                    .and_then(|value| value.parse::<f64>().ok())
            };
            number("x").is_some_and(|value| (value - x).abs() < 0.0001)
                && number("y")
                    .is_some_and(|value| (value - baseline - size * offset).abs() < 0.0001)
                && number("height").is_some_and(|value| (value - size / 18.0).abs() < 0.0001)
                && number("width").is_some_and(|value| value > 0.0)
        }),
        "missing {expected:?} on {:?}",
        node.text()
    );
}

fn font_css(svg: &str) -> Vec<String> {
    let xml = roxmltree::Document::parse(svg).unwrap();
    xml.descendants()
        .filter(|node| node.has_tag_name("style"))
        .map(|node| node.text().unwrap().to_owned())
        .collect()
}

fn embedded_font_bytes(css: &str) -> Vec<u8> {
    let encoded = css
        .split_once("data:font/ttf;base64,")
        .unwrap()
        .1
        .split_once('"')
        .unwrap()
        .0;
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap()
}

#[test]
fn unstyled_text_uses_native_defaults_in_each_context() {
    for &context in CONTEXTS {
        let mut content = text("default");
        content.color = None;
        content.font_size = None;
        let svg = render(context, content);
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let node = tspan(&xml, "default");
        assert_eq!(node.attribute("fill"), Some("#262626"), "{context:?}");
        assert_eq!(node.attribute("font-size"), Some("51.00"), "{context:?}");
    }
}

#[test]
fn font_size_conversion_preserves_native_minimum_and_large_sizes() {
    for (small, contexts) in [
        (0.5_f32, CONTEXTS),
        (0.0, &[Context::Standalone][..]),
        (-2.0, &[Context::Standalone][..]),
    ] {
        for (default, local, sizes) in [
            (small, 80.0_f32, ["3.00", "240.00"]),
            (80.0, small, ["240.00", "3.00"]),
        ] {
            let mut content = text("AB");
            content.font_size = Some(default);
            content.spans = vec![span(RichTextSpanType::FontSize, 1, 2, &local.to_le_bytes())];
            for &context in contexts {
                let svg = render(context, content.clone());
                let xml = roxmltree::Document::parse(&svg).unwrap();
                for (value, size) in ["A", "B"].into_iter().zip(sizes) {
                    assert_eq!(
                        tspan(&xml, value).attribute("font-size"),
                        Some(size),
                        "{context:?}: default {default}, local {local}, {value}"
                    );
                }
            }
        }
    }
}

#[test]
fn body_font_delta_precedes_minimum_clamping_and_density_in_each_context() {
    let mut content = text("AB");
    content.spans.push(span(
        RichTextSpanType::FontSize,
        1,
        2,
        &20.0_f32.to_le_bytes(),
    ));
    let portrait = Some((720, 1527));
    let landscape = Some((1527, 720));
    for (dimensions, orientation, delta, default_size, local_size) in [
        (portrait, 0, None, "20.00", "40.00"),
        (landscape, 1, None, "20.00", "40.00"),
        (None, 0, None, "10.00", "20.00"),
        (portrait, 0, Some(2), "24.00", "44.00"),
        (portrait, 0, Some(-20), "2.00", "2.00"),
        (portrait, 0, Some(i32::MIN), "20.00", "40.00"),
    ] {
        for &context in CONTEXTS {
            let mut document = document(context, content.clone());
            document.metadata.default_page_dimensions = dimensions;
            document.metadata.orientation = Some(orientation);
            document.metadata.body_font_size_delta = delta;
            let svg = sdocx::render_page_svg(&document, 0, &Default::default())
                .unwrap()
                .svg;
            let xml = roxmltree::Document::parse(&svg).unwrap();
            for (value, size) in [("A", default_size), ("B", local_size)] {
                assert_eq!(
                    tspan(&xml, value).attribute("font-size"),
                    Some(size),
                    "{context:?} {dimensions:?} orientation {orientation} delta {delta:?} span {value}"
                );
            }
        }
    }
}

#[test]
fn flow_alignment_uses_native_paragraph_ordinals_after_crlf() {
    let mut content = text("a\r\nb");
    content.paragraphs = vec![sdocx::RichTextParagraph {
        kind: sdocx::RichTextParagraphType::Alignment,
        start_paragraph: 2,
        end_paragraph: 3,
        payload: 1_u32.to_le_bytes().to_vec(),
    }];
    let svg = render(Context::Flow, content);
    let xml = roxmltree::Document::parse(&svg).unwrap();
    let node = tspan(&xml, "b").parent().unwrap();
    assert_eq!(node.attribute("text-anchor"), Some("start"));
    assert_eq!(node.attribute("x"), Some("1735.17"));
    assert_eq!(
        tspan(&xml, "a").parent().unwrap().attribute("text-anchor"),
        Some("start")
    );
}

#[test]
fn all_text_contexts_preserve_mixed_unicode_styles_and_hyperlinks() {
    let mut content = text("A😀B  C");
    content.spans = vec![
        span(RichTextSpanType::ForegroundColor, 1, 3, &[0, 0, 255, 255]),
        span(RichTextSpanType::FontSize, 1, 3, &20.0_f32.to_le_bytes()),
        span(RichTextSpanType::Underline, 1, 3, &[1, 0]),
        span(RichTextSpanType::Strikethrough, 3, 4, &[1, 0]),
        hyperlink(6, 7),
    ];
    for &context in CONTEXTS {
        let svg = render(context, content.clone());
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let values = xml
            .descendants()
            .filter(|node| node.has_tag_name("tspan"))
            .map(|node| {
                assert!(
                    node.ancestors().any(|parent| parent
                        .attribute(("http://www.w3.org/XML/1998/namespace", "space"))
                        == Some("preserve")),
                    "{context:?}"
                );
                node.text().unwrap()
            })
            .collect::<Vec<_>>();
        assert_eq!(values, ["A", "😀", "B", "  ", "C"], "{context:?}");
        for (value, color, size, decoration) in [
            ("A", "#000000", "30.00", None),
            ("😀", "#ff0000", "60.00", Some("underline")),
            ("B", "#000000", "30.00", Some("line-through")),
            ("  ", "#000000", "30.00", None),
            ("C", "#0054ff", "30.00", Some("underline")),
        ] {
            let node = tspan(&xml, value);
            assert_eq!(node.attribute("fill"), Some(color), "{context:?} {value}");
            assert_eq!(
                node.attribute("font-size"),
                Some(size),
                "{context:?} {value}"
            );
            assert_decoration(&xml, node, decoration);
        }
        let anchor = tspan(&xml, "C").parent().unwrap();
        assert!(anchor.has_tag_name("a"));
        assert_eq!(anchor.attribute("href"), Some("https://example.com/styled"));
    }
}

#[test]
fn hyperlink_actions_match_native_hypertext_flags_in_every_context() {
    for &context in CONTEXTS {
        let control = render(context, text("Link"));
        for (kind, enabled) in [(0u32, false), (1, true), (10, false), (u32::MAX, false)] {
            let mut content = text("Link");
            let mut link = hyperlink(0, 4);
            link.payload[..4].copy_from_slice(&kind.to_le_bytes());
            content.spans.push(link);
            let svg = render(context, content);
            let xml = roxmltree::Document::parse(&svg).unwrap();
            let node = tspan(&xml, "Link");
            if enabled {
                assert_eq!(node.attribute("fill"), Some("#0054ff"));
                assert_decoration(&xml, node, Some("underline"));
                assert!(node.parent().unwrap().has_tag_name("a"));
            } else {
                assert_eq!(svg, control, "{context:?}/{kind}");
                assert!(!xml.descendants().any(|node| node.has_tag_name("a")));
            }
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn ignored_native_styles_report_the_same_diagnostics_in_svg_and_vector_pdf() {
    use sdocx::TextDiagnosticKind::{
        UnsupportedCompositionStyle, UnsupportedCorrectionStyle, UnsupportedMeasurementStyle,
        UnsupportedSuggestionStyle,
    };
    let fonts = FontBook::default();
    let mut content = text("ABCDE");
    for (index, kind) in [
        RichTextSpanType::ComposingBackgroundColor,
        RichTextSpanType::Composing,
        RichTextSpanType::ComposingTag,
        RichTextSpanType::Suggestion,
        RichTextSpanType::SpellCorrection,
    ]
    .into_iter()
    .enumerate()
    {
        content
            .spans
            .push(span(kind, index as u32, index as u32 + 1, &[]));
    }
    for &context in CONTEXTS {
        let document = document(context, content.clone());
        let layout = sdocx::layout_document(&document);
        let svg = sdocx::render_layout_page_svg_with_fonts(
            &document,
            &layout,
            0,
            &Default::default(),
            &fonts,
        )
        .unwrap();
        let mut expected = vec![
            sdocx::TextDiagnostic {
                kind: UnsupportedCompositionStyle,
                family: "Roboto".into(),
                codepoints: vec![65, 66, 67],
            },
            sdocx::TextDiagnostic {
                kind: UnsupportedSuggestionStyle,
                family: "Roboto".into(),
                codepoints: vec![68],
            },
            sdocx::TextDiagnostic {
                kind: UnsupportedCorrectionStyle,
                family: "Roboto".into(),
                codepoints: vec![69],
            },
            sdocx::TextDiagnostic {
                kind: UnsupportedMeasurementStyle,
                family: "Roboto".into(),
                codepoints: vec![65, 66, 67, 68, 69],
            },
        ];
        if uses_prepared_table_drawing(context) {
            expected.rotate_right(1);
        }
        assert_eq!(svg.text_diagnostics, expected, "{context:?}");
        let pdf = sdocx::pdf::render_layout_pages_pdf_detailed_with_fonts(
            &document,
            &layout,
            &[0],
            &Default::default(),
            &Default::default(),
            &fonts,
        )
        .unwrap();
        assert_eq!(
            pdf.pages[0].text_diagnostics, svg.text_diagnostics,
            "{context:?}"
        );
        let parsed = lopdf::Document::load_mem(&pdf.bytes).unwrap();
        let composition = PdfComposition::read(&pdf.bytes);
        composition.assert_source("ABCDE", &format!("{context:?}"));
        assert_eq!(
            composition.actual_text,
            [b"ABCDE".to_vec()],
            "{context:?}: complete selectable source survives run boundaries"
        );
        assert_eq!(
            parsed.extract_text(&[1]).unwrap().replace('\n', ""),
            "ABCDE",
            "{context:?}: glyph source survives extractor run separators"
        );
    }
}

fn style_documents(content: &RichTextBox) -> Vec<(String, Document)> {
    let documents: Vec<_> = CONTEXTS
        .iter()
        .map(|&context| (format!("{context:?}"), document(context, content.clone())))
        .collect();
    #[cfg(feature = "serde")]
    let documents = {
        let mut documents = documents;
        let mut cell = text("\u{fffc}");
        cell.object_spans.push(RichTextObjectSpan {
            object_type: ObjectType::CodeBlock,
            object_data: Vec::new(),
            content: Some(RichTextObjectContent::CodeBlock(Box::new(
                RichTextCodeBlock {
                    bbox: bounds(),
                    rotation_degrees: None,
                    title: None,
                    body: Some(content.clone()),
                },
            ))),
            text_index_utf16: 0,
            layout_option: ObjectSpanLayoutOption::Block,
            layout_constraint: ObjectSpanLayoutConstraint::Normal,
        });
        documents.push(("NestedTableCode".into(), document(Context::Table, cell)));
        documents
    };
    documents
}

fn modern_composition_flag(kind: RichTextSpanType, start: u32, enabled: bool) -> RichTextSpan {
    span(
        kind,
        start,
        start + 1,
        &[u8::from(enabled), 0xab, 0xcd, 0xef, 0x12, 0x34, 0x56, 0x78],
    )
}

#[test]
fn modern_composition_flags_preserve_native_styling_in_every_text_context() {
    let mut content = text("A B C D");
    content.spans = vec![
        span(
            RichTextSpanType::BackgroundColor,
            6,
            7,
            &0xff34_6578_u32.to_le_bytes(),
        ),
        modern_composition_flag(RichTextSpanType::Composing, 0, false),
        modern_composition_flag(RichTextSpanType::Composing, 2, true),
        modern_composition_flag(RichTextSpanType::ComposingTag, 4, true),
        modern_composition_flag(RichTextSpanType::ComposingTag, 6, false),
    ];
    let fonts = FontBook::default();
    for (context, document) in style_documents(&content) {
        let layout = sdocx::layout_document(&document);
        let rendered = sdocx::render_layout_page_svg_with_fonts(
            &document,
            &layout,
            0,
            &Default::default(),
            &fonts,
        )
        .unwrap();
        assert_eq!(
            rendered.text_diagnostics,
            vec![sdocx::TextDiagnostic {
                kind: sdocx::TextDiagnosticKind::UnsupportedMeasurementStyle,
                family: "Roboto".into(),
                codepoints: vec![u32::from('D')],
            }],
            "{context}",
        );
        let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
        for value in ["A", "B", "D"] {
            assert_decoration(&xml, tspan(&xml, value), Some("underline"));
        }
        let tag_false = tspan(&xml, "D");
        assert_italic_presentation(tag_false, context != "Standalone", &context);
        assert!(
            tag_false.attribute("font-weight") == Some("bold")
                || tag_false.attribute("stroke").is_some(),
            "{context}: tag=false lost bold"
        );
        let backgrounds: Vec<_> = xml
            .descendants()
            .filter(|node| node.has_tag_name("rect"))
            .collect();
        let tag_background = backgrounds
            .iter()
            .find(|node| node.attribute("fill") == Some("#252525"))
            .unwrap_or_else(|| panic!("{context}: tag=true lost background"));
        let opacity: f64 = tag_background
            .attribute("fill-opacity")
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            (opacity - 25.0 / 255.0).abs() < 0.00001,
            "{context}: {opacity}"
        );
        assert!(
            backgrounds
                .iter()
                .any(|node| node.attribute("fill") == Some("#346578")),
            "{context}: tag=false erased prior background"
        );
        assert_eq!(tspan(&xml, "C").attribute("font-style"), None, "{context}");
        #[cfg(feature = "pdf")]
        {
            let retained = sdocx::pdf::render_layout_pages_pdf_detailed_with_fonts(
                &document,
                &layout,
                &[0],
                &Default::default(),
                &Default::default(),
                &fonts,
            )
            .unwrap();
            assert_eq!(
                retained.pages[0].text_diagnostics, rendered.text_diagnostics,
                "{context}"
            );
            let inspected = PdfComposition::read(&retained.bytes);
            inspected.assert_source("A B C D", &context);
            inspected.assert_background(
                &[[37; 3]],
                Some(([37; 3], 25.0 / 255.0, svg_rectangle_bounds(*tag_background))),
                &context,
            );
            assert!(
                inspected.fill_colors.contains(&[52, 101, 120]),
                "{context}: retained PDF lost the ordinary background: {:?}",
                inspected.fill_colors
            );
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn composing_background_is_preview_only_and_svg_pdf_preserves_supplied_appearance() {
    use sdocx::RenderColorMode::{Auto, Dark};

    const COMPOSING_COLOR: u32 = 0x8012_3456;
    let fonts = FontBook::default();
    for (color_mode, composing, ordinary_rgb, paints_ordinary, paints_composing) in [
        (Auto, 0, [52, 101, 120], true, false),
        (Auto, 0x0012_3456, [52, 101, 120], false, false),
        (Auto, COMPOSING_COLOR, [52, 101, 120], false, true),
        (Dark, 0, [135, 184, 203], false, false),
        (Dark, 0x00ff_ffff, [135, 184, 203], true, false),
    ] {
        let mut content = text("Mark");
        content.spans = vec![
            span(
                RichTextSpanType::BackgroundColor,
                0,
                4,
                &0xff34_6578_u32.to_le_bytes(),
            ),
            span(
                RichTextSpanType::ComposingBackgroundColor,
                0,
                4,
                &[composing.to_le_bytes(), 0xdead_beef_u32.to_le_bytes()].concat(),
            ),
        ];
        let mut options = sdocx::RenderOptions::default();
        options.color_mode = color_mode;
        let [r, g, b] = ordinary_rgb;
        let ordinary_fill = format!("#{r:02x}{g:02x}{b:02x}");
        for (context, document) in style_documents(&content) {
            if color_mode == Auto
                && composing != COMPOSING_COLOR
                && !matches!(context.as_str(), "Standalone" | "Flow")
            {
                continue;
            }
            let case = format!("{context}: {color_mode:?}: {composing:#010x}");
            let layout = sdocx::layout_document(&document);
            let rendered =
                sdocx::render_layout_page_svg_with_fonts(&document, &layout, 0, &options, &fonts)
                    .unwrap();
            assert!(rendered.text_diagnostics.is_empty(), "{case}");
            let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
            let rectangle = |color: &str| {
                xml.descendants()
                    .find(|node| node.has_tag_name("rect") && node.attribute("fill") == Some(color))
            };
            assert_eq!(
                rectangle(&ordinary_fill).is_some(),
                paints_ordinary,
                "{case}"
            );
            let composing_rectangle = rectangle("#123456");
            assert_eq!(composing_rectangle.is_some(), paints_composing, "{case}");
            if let Some(rectangle) = composing_rectangle {
                let opacity: f64 = rectangle
                    .attribute("fill-opacity")
                    .unwrap()
                    .parse()
                    .unwrap();
                assert!(
                    (opacity - 128.0 / 255.0).abs() < 0.00001,
                    "{case}: {opacity}"
                );
            }

            let retained = sdocx::pdf::render_layout_pages_pdf_detailed_with_fonts(
                &document,
                &layout,
                &[0],
                &options,
                &Default::default(),
                &fonts,
            )
            .unwrap();
            assert!(retained.pages[0].text_diagnostics.is_empty(), "{case}");
            let retained = PdfComposition::read(&retained.bytes);
            retained.assert_source("Mark", &case);
            assert!(retained.fill_colors.contains(&ordinary_rgb), "{case}");
            let composing_rgb = [18, 52, 86];
            assert!(!retained.fill_colors.contains(&composing_rgb), "{case}");

            let supplied = sdocx::render_svg_pages_pdf(&[rendered], &Default::default()).unwrap();
            let supplied = PdfComposition::read(&supplied);
            supplied.assert_source("Mark", &case);
            assert_eq!(
                supplied.fill_colors.contains(&ordinary_rgb),
                paints_ordinary,
                "{case}"
            );
            assert_eq!(
                supplied.fill_colors.contains(&composing_rgb),
                paints_composing,
                "{case}"
            );
        }
    }
}

#[test]
fn object_composition_styles_keep_preview_and_pdf_diagnostics_consistent() {
    let fonts = FontBook::default();
    for layout_option in [
        ObjectSpanLayoutOption::Inline,
        ObjectSpanLayoutOption::Block,
    ] {
        for enabled in [false, true] {
            let mut content = text("\u{fffc}");
            content.spans = vec![modern_composition_flag(
                RichTextSpanType::ComposingTag,
                0,
                enabled,
            )];
            content.object_spans.push(RichTextObjectSpan {
                object_type: ObjectType::CodeBlock,
                object_data: Vec::new(),
                content: Some(RichTextObjectContent::CodeBlock(Box::new(
                    RichTextCodeBlock {
                        bbox: bounds(),
                        rotation_degrees: None,
                        title: None,
                        body: Some(text("Inside")),
                    },
                ))),
                text_index_utf16: 0,
                layout_option,
                layout_constraint: ObjectSpanLayoutConstraint::Normal,
            });
            for context in [Context::Standalone, Context::Flow] {
                let document = document(context, content.clone());
                let layout = sdocx::layout_document(&document);
                let rendered = sdocx::render_layout_page_svg_with_fonts(
                    &document,
                    &layout,
                    0,
                    &Default::default(),
                    &fonts,
                )
                .unwrap();
                assert!(
                    rendered.text_diagnostics.iter().all(|issue| {
                        issue.kind != sdocx::TextDiagnosticKind::UnsupportedCompositionStyle
                    }),
                    "{context:?}: {layout_option:?}: {enabled}: {:?}",
                    rendered.text_diagnostics
                );
                #[cfg(feature = "pdf")]
                {
                    let retained = sdocx::pdf::render_layout_pages_pdf_detailed_with_fonts(
                        &document,
                        &layout,
                        &[0],
                        &Default::default(),
                        &Default::default(),
                        &fonts,
                    )
                    .unwrap();
                    assert_eq!(
                        retained.pages[0].text_diagnostics, rendered.text_diagnostics,
                        "{context:?}: {layout_option:?}: {enabled}"
                    );
                }
            }
        }
    }
}

#[cfg(feature = "serde")]
fn composition_image_text(source: &str, layout_option: ObjectSpanLayoutOption) -> RichTextBox {
    let mut content = text(source);
    let length = source.encode_utf16().count() as u32;
    let anchor = source
        .chars()
        .position(|character| character == '\u{fffc}')
        .unwrap() as u32;
    let image: sdocx::PlacedImage = serde_json::from_value(serde_json::json!({
        "bbox": {"x_min":0.0,"y_min":0.0,"x_max":30.0,"y_max":40.0},
        "rotation_degrees": null, "media_id": null, "media_index": 0,
        "crop_rect": null, "original_bbox": null,
        "border_media_id": null, "original_media_id": null
    }))
    .unwrap();
    content.object_spans.push(RichTextObjectSpan {
        object_type: ObjectType::Image,
        object_data: Vec::new(),
        content: Some(RichTextObjectContent::Image(Box::new(image))),
        text_index_utf16: anchor as i32,
        layout_option,
        layout_constraint: ObjectSpanLayoutConstraint::Normal,
    });
    content.spans = vec![
        span(
            RichTextSpanType::FontSize,
            0,
            length,
            &1.0_f32.to_le_bytes(),
        ),
        span(
            RichTextSpanType::ForegroundColor,
            0,
            length,
            &0xff34_6578_u32.to_le_bytes(),
        ),
    ];
    if source.starts_with('A') {
        content.spans.push(span(
            RichTextSpanType::BackgroundColor,
            0,
            1,
            &0xff12_3456_u32.to_le_bytes(),
        ));
    }
    content
}

#[cfg(feature = "serde")]
fn add_composition_image_asset(document: &mut Document) {
    document.metadata.media_assets.push(sdocx::MediaAsset {
        name: "media/composition-object.png".into(),
        archive_id: None,
        mime_type: "image/png".into(),
        data: base64::engine::general_purpose::STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC").unwrap(),
    });
}

#[cfg(any(feature = "pdf", feature = "serde"))]
fn svg_style_point(node: roxmltree::Node<'_, '_>) -> [f64; 2] {
    let (x, y) = svg_geometry::inherited_position(node);
    [x, y]
}

#[cfg(feature = "pdf")]
fn svg_rectangle_bounds(node: roxmltree::Node<'_, '_>) -> [f64; 4] {
    let [x, y] = svg_style_point(node);
    [
        x,
        y,
        node.attribute("width").unwrap().parse().unwrap(),
        node.attribute("height").unwrap().parse().unwrap(),
    ]
}

#[cfg(feature = "serde")]
#[test]
fn composing_tag_object_bands_use_the_measured_object_line() {
    let fonts = FontBook::default();
    for source in ["A\u{fffc}B", "\u{fffc}"] {
        for option in [
            ObjectSpanLayoutOption::Inline,
            ObjectSpanLayoutOption::Block,
        ] {
            let baseline = composition_image_text(source, option);
            let anchor = baseline.object_spans[0].text_index_utf16 as u32;
            let mut tagged = baseline.clone();
            tagged.spans.push(modern_composition_flag(
                RichTextSpanType::ComposingTag,
                anchor,
                true,
            ));
            let baselines = style_documents(&baseline);
            for ((context, mut document), (_, mut control_document)) in
                style_documents(&tagged).into_iter().zip(baselines)
            {
                add_composition_image_asset(&mut document);
                add_composition_image_asset(&mut control_document);
                let layout = sdocx::layout_document(&document);
                let rendered = sdocx::render_layout_page_svg_with_fonts(
                    &document,
                    &layout,
                    0,
                    &Default::default(),
                    &fonts,
                )
                .unwrap();
                let control =
                    sdocx::render_page_svg(&control_document, 0, &Default::default()).unwrap();
                let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
                let control_xml = roxmltree::Document::parse(&control.svg).unwrap();
                let band = xml
                    .descendants()
                    .find(|node| {
                        node.has_tag_name("rect") && node.attribute("fill") == Some("#252525")
                    })
                    .unwrap_or_else(|| {
                        panic!("{context}: {source:?}: {option:?}: object band missing")
                    });
                let image = xml
                    .descendants()
                    .find(|node| node.has_tag_name("image"))
                    .unwrap();
                let image_point = svg_style_point(image);
                let band_point = svg_style_point(band);
                let margin = if context == "Flow" && option == ObjectSpanLayoutOption::Inline {
                    12.0
                } else {
                    0.0
                };
                let width: f64 = band.attribute("width").unwrap().parse().unwrap();
                assert!(
                    (band_point[0] - image_point[0] + margin).abs() < 0.0001,
                    "{context}: {source:?}: {option:?}: object band origin"
                );
                assert!(
                    (width - 30.0 - 2.0 * margin).abs() < 0.0001,
                    "{context}: {source:?}: {option:?}: object band width {width}"
                );
                let height: f64 = band.attribute("height").unwrap().parse().unwrap();
                assert!(
                    height >= 40.0
                        && band_point[1] <= image_point[1]
                        && band_point[1] + height >= image_point[1] + 40.0,
                    "{context}: {source:?}: {option:?}: measured line must cover object"
                );
                if source.starts_with('A') && option == ObjectSpanLayoutOption::Inline {
                    let glyph_band = xml
                        .descendants()
                        .find(|node| {
                            node.has_tag_name("rect") && node.attribute("fill") == Some("#123456")
                        })
                        .unwrap();
                    assert!(
                        (band_point[1] - svg_style_point(glyph_band)[1]).abs() < 0.0001,
                        "{context}: object/glyph line top"
                    );
                    assert!(
                        (height
                            - glyph_band
                                .attribute("height")
                                .unwrap()
                                .parse::<f64>()
                                .unwrap())
                        .abs()
                            < 0.0001,
                        "{context}: object/glyph line height"
                    );
                }
                for value in ["A", "B"].into_iter().filter(|_| source.starts_with('A')) {
                    let node = tspan(&xml, value);
                    let control_node = tspan(&control_xml, value);
                    assert_eq!(
                        svg_style_point(node),
                        svg_style_point(control_node),
                        "{context}: {value}: glyph geometry changed"
                    );
                    assert_eq!(
                        node.attribute("fill"),
                        control_node.attribute("fill"),
                        "{context}: {value}: glyph color changed"
                    );
                }
                #[cfg(feature = "pdf")]
                {
                    let retained = sdocx::pdf::render_layout_pages_pdf_detailed_with_fonts(
                        &document,
                        &layout,
                        &[0],
                        &Default::default(),
                        &Default::default(),
                        &fonts,
                    )
                    .unwrap();
                    let pdf = PdfComposition::read(&retained.bytes);
                    pdf.assert_background(
                        &[[37; 3]],
                        (context != "Flow").then_some((
                            [37; 3],
                            25.0 / 255.0,
                            [band_point[0], band_point[1], width, height],
                        )),
                        &format!("{context}: {source:?}: {option:?}"),
                    );
                    assert_eq!(
                        pdf.source,
                        if source.starts_with('A') { "AB" } else { "" },
                        "{context}: {source:?}: {option:?}"
                    );
                    assert_eq!(
                        pdf.image_resources, 1,
                        "{context}: embedded image preserved"
                    );
                    assert!(
                        pdf.text_positions
                            .iter()
                            .all(|glyph| glyph.fill_color == [52, 101, 120]),
                        "{context}: {source:?}: {option:?}: glyph color changed"
                    );
                }
            }
        }
    }
}

#[cfg(feature = "serde")]
#[test]
fn mixed_object_backgrounds_survive_transparent_glyph_overwrites_in_widget_contexts() {
    let fonts = FontBook::default();
    let mut content = composition_image_text("A\u{fffc}B", ObjectSpanLayoutOption::Inline);
    content
        .spans
        .retain(|span| span.kind != RichTextSpanType::BackgroundColor);
    let mut tag = modern_composition_flag(RichTextSpanType::ComposingTag, 0, true);
    tag.end_utf16 = 3;
    content.spans.extend([
        tag,
        span(
            RichTextSpanType::BackgroundColor,
            0,
            3,
            &0x0011_2233_u32.to_le_bytes(),
        ),
    ]);
    for (context, mut document) in style_documents(&content) {
        add_composition_image_asset(&mut document);
        let layout = sdocx::layout_document(&document);
        let rendered = sdocx::render_layout_page_svg_with_fonts(
            &document,
            &layout,
            0,
            &Default::default(),
            &fonts,
        )
        .unwrap();
        let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
        let bands: Vec<_> = xml
            .descendants()
            .filter(|node| {
                node.has_tag_name("rect")
                    && matches!(
                        node.attribute("fill"),
                        Some("#112233" | "#123456" | "#252525")
                    )
            })
            .collect();
        let widget = matches!(context.as_str(), "Flow" | "Table");
        assert_eq!(bands.len(), usize::from(widget), "{context}");
        if widget {
            let band = bands[0];
            assert_eq!(band.attribute("fill"), Some("#252525"), "{context}");
            let image = xml
                .descendants()
                .find(|node| node.has_tag_name("image"))
                .unwrap();
            let margin = if context == "Flow" { 12.0 } else { 0.0 };
            let band_point = svg_style_point(band);
            assert!(
                (band_point[0] - svg_style_point(image)[0] + margin).abs() < 0.0001,
                "{context}: surviving object band origin"
            );
            let width: f64 = band.attribute("width").unwrap().parse().unwrap();
            assert!(
                (width - 30.0 - 2.0 * margin).abs() < 0.0001,
                "{context}: surviving object band width"
            );
        }
        for value in ["A", "B"] {
            assert_eq!(
                tspan(&xml, value).attribute("fill"),
                Some("#346578"),
                "{context}"
            );
        }
        #[cfg(feature = "pdf")]
        {
            let retained = sdocx::pdf::render_layout_pages_pdf_detailed_with_fonts(
                &document,
                &layout,
                &[0],
                &Default::default(),
                &Default::default(),
                &fonts,
            )
            .unwrap();
            let pdf = PdfComposition::read(&retained.bytes);
            let expected = (context == "Table")
                .then(|| ([37; 3], 25.0 / 255.0, svg_rectangle_bounds(bands[0])));
            pdf.assert_background(&[[17, 34, 51], [18, 52, 86], [37; 3]], expected, &context);
            assert_eq!(pdf.source, "AB", "{context}: selectable source");
            assert_eq!(pdf.image_resources, 1, "{context}: image preserved");
            for glyph in &pdf.text_positions {
                assert_eq!(glyph.fill_color, [52, 101, 120], "{context}");
                let node = tspan(&xml, &glyph.source);
                assert!(
                    (glyph.x - svg_style_point(node)[0]).abs() < 0.002,
                    "{context}: {} glyph advance changed",
                    glyph.source
                );
            }
        }
    }
}

#[cfg(feature = "serde")]
#[test]
fn object_backgrounds_keep_converter_guards_and_span_overwrite_order() {
    let fonts = FontBook::default();
    let ordinary = span(
        RichTextSpanType::BackgroundColor,
        0,
        1,
        &0xff11_2233_u32.to_le_bytes(),
    );
    let composing = span(
        RichTextSpanType::ComposingBackgroundColor,
        0,
        1,
        &[0x8012_3456_u32.to_le_bytes(), [0; 4]].concat(),
    );
    let tag = modern_composition_flag(RichTextSpanType::ComposingTag, 0, true);
    for (name, spans, drawing_color, widget_color, _retained_drawing_color) in [
        (
            "ordinary",
            vec![ordinary.clone()],
            Some("#112233"),
            None,
            Some("#112233"),
        ),
        (
            "composing",
            vec![composing.clone()],
            Some("#123456"),
            None,
            None,
        ),
        (
            "ordinary then tag",
            vec![ordinary.clone(), tag.clone()],
            Some("#252525"),
            Some("#252525"),
            Some("#252525"),
        ),
        (
            "tag then ordinary",
            vec![tag.clone(), ordinary],
            Some("#112233"),
            Some("#252525"),
            Some("#112233"),
        ),
        (
            "composing then tag",
            vec![composing.clone(), tag.clone()],
            Some("#123456"),
            Some("#252525"),
            Some("#252525"),
        ),
        (
            "tag then composing",
            vec![tag, composing],
            Some("#123456"),
            Some("#252525"),
            Some("#252525"),
        ),
    ] {
        let mut content = composition_image_text("\u{fffc}", ObjectSpanLayoutOption::Inline);
        content.spans.extend(spans);
        for (context, mut document) in style_documents(&content) {
            add_composition_image_asset(&mut document);
            let drawing = !matches!(context.as_str(), "Flow" | "Table");
            let expected = if drawing { drawing_color } else { widget_color };
            let layout = sdocx::layout_document(&document);
            let rendered = sdocx::render_layout_page_svg_with_fonts(
                &document,
                &layout,
                0,
                &Default::default(),
                &fonts,
            )
            .unwrap();
            let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
            let bands: Vec<_> = xml
                .descendants()
                .filter(|node| {
                    node.has_tag_name("rect")
                        && matches!(
                            node.attribute("fill"),
                            Some("#112233" | "#123456" | "#252525")
                        )
                })
                .collect();
            assert_eq!(
                bands.len(),
                usize::from(expected.is_some()),
                "{context}: {name}: converter guard"
            );
            if let Some(expected) = expected {
                assert_eq!(
                    bands[0].attribute("fill"),
                    Some(expected),
                    "{context}: {name}: span overwrite order"
                );
                let opacity: f64 = bands[0]
                    .attribute("fill-opacity")
                    .unwrap_or("1")
                    .parse()
                    .unwrap();
                let alpha = match expected {
                    "#123456" => 128.0,
                    "#252525" => 25.0,
                    _ => 255.0,
                };
                assert!(
                    (opacity - alpha / 255.0).abs() < 0.00001,
                    "{context}: {name}: alpha"
                );
            }
            #[cfg(feature = "pdf")]
            {
                let retained = sdocx::pdf::render_layout_pages_pdf_detailed_with_fonts(
                    &document,
                    &layout,
                    &[0],
                    &Default::default(),
                    &Default::default(),
                    &fonts,
                )
                .unwrap();
                let pdf = PdfComposition::read(&retained.bytes);
                let expected = if context == "Flow" {
                    None
                } else if drawing {
                    _retained_drawing_color
                } else {
                    widget_color
                };
                pdf.assert_background(
                    &[[17, 34, 51], [18, 52, 86], [37; 3]],
                    expected.map(|color| {
                        let (rgb, alpha) = match color {
                            "#112233" => ([17, 34, 51], 1.0),
                            "#252525" => ([37; 3], 25.0 / 255.0),
                            _ => unreachable!(),
                        };
                        (rgb, alpha, svg_rectangle_bounds(bands[0]))
                    }),
                    &format!("{context}: {name}"),
                );
                assert_eq!(pdf.source, "", "{context}: {name}: object-only source");
                assert_eq!(
                    pdf.image_resources, 1,
                    "{context}: {name}: embedded image preserved"
                );
            }
        }
    }
}

struct MeasureJoinCase {
    name: &'static str,
    spans: Vec<RichTextSpan>,
    joined: bool,
    dark: bool,
    paint_colors: [&'static str; 2],
}

fn measure_join_cases() -> Vec<MeasureJoinCase> {
    vec![
        MeasureJoinCase {
            name: "unchanged source",
            spans: vec![],
            joined: true,
            dark: false,
            paint_colors: ["#334455"; 2],
        },
        MeasureJoinCase {
            name: "alpha-only foreground",
            spans: vec![alpha_only_foreground_change()],
            joined: false,
            dark: false,
            paint_colors: ["#334455"; 2],
        },
        MeasureJoinCase {
            name: "null versus empty family",
            spans: vec![font_name(1, 2, "")],
            joined: false,
            dark: false,
            paint_colors: ["#334455"; 2],
        },
        MeasureJoinCase {
            name: "hyperlink paint only",
            spans: vec![hyperlink(1, 2)],
            joined: true,
            dark: false,
            paint_colors: ["#334455", "#0054ff"],
        },
        MeasureJoinCase {
            name: "source foreground beneath hyperlink",
            spans: vec![
                hyperlink(0, 2),
                span(
                    RichTextSpanType::ForegroundColor,
                    1,
                    2,
                    &0xff77_8899_u32.to_le_bytes(),
                ),
            ],
            joined: false,
            dark: false,
            paint_colors: ["#0054ff"; 2],
        },
        MeasureJoinCase {
            name: "native mapped foreground versus display contrast",
            spans: vec![
                span(
                    RichTextSpanType::ForegroundColor,
                    0,
                    1,
                    &0xff26_2626_u32.to_le_bytes(),
                ),
                span(
                    RichTextSpanType::ForegroundColor,
                    1,
                    2,
                    &0xffd9_d9d9_u32.to_le_bytes(),
                ),
            ],
            joined: false,
            dark: true,
            paint_colors: ["#d9d9d9"; 2],
        },
    ]
}

fn alpha_only_foreground_change() -> RichTextSpan {
    span(
        RichTextSpanType::ForegroundColor,
        1,
        2,
        &0x8033_4455_u32.to_le_bytes(),
    )
}

fn measure_join_text(source: &str, spans: &[RichTextSpan]) -> RichTextBox {
    let mut content = text(source);
    let length = source.encode_utf16().count() as u32;
    content.spans = vec![
        span(
            RichTextSpanType::FontSize,
            0,
            length,
            &20.0_f32.to_le_bytes(),
        ),
        span(
            RichTextSpanType::ForegroundColor,
            0,
            length,
            &0xff33_4455_u32.to_le_bytes(),
        ),
        span(
            RichTextSpanType::BackgroundColor,
            0,
            2,
            &0xff12_3456_u32.to_le_bytes(),
        ),
    ];
    if source.ends_with('|') {
        content.spans.push(span(
            RichTextSpanType::Underline,
            length - 1,
            length,
            &[1, 0],
        ));
    }
    content.spans.extend_from_slice(spans);
    content
}

fn roboto_advance(source: &str) -> f64 {
    const FONT: &[u8] = include_bytes!("../assets/fonts/Roboto-Regular.ttf");
    let face = rustybuzz::Face::from_slice(FONT, 0).unwrap();
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(source);
    buffer.guess_segment_properties();
    let shaped = rustybuzz::shape(&face, &[], buffer);
    let units: i32 = shaped
        .glyph_positions()
        .iter()
        .map(|glyph| glyph.x_advance)
        .sum();
    f64::from(units) * 60.0 / f64::from(face.units_per_em())
}

#[test]
fn native_measure_join_identity_preserves_font_advances_across_text_contexts() {
    let fonts = FontBook::default();
    let joined = roboto_advance("AV");
    let separated = roboto_advance("A") + roboto_advance("V");
    assert!(
        separated - joined > 1.0,
        "font must distinguish joined and split AV"
    );
    assert!((roboto_advance("AV|") - roboto_advance("|") - joined).abs() < 0.0001);
    for case in measure_join_cases() {
        let expected = if case.joined { joined } else { separated };
        let mut options = sdocx::RenderOptions::default();
        if case.dark {
            options.color_mode = sdocx::RenderColorMode::Dark;
        }
        for (context, document) in style_documents(&measure_join_text("AV|", &case.spans)) {
            let layout = sdocx::layout_document(&document);
            let rendered =
                sdocx::render_layout_page_svg_with_fonts(&document, &layout, 0, &options, &fonts)
                    .unwrap();
            assert!(
                rendered.text_diagnostics.is_empty(),
                "{context}: {}: {:?}",
                case.name,
                rendered.text_diagnostics
            );
            let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
            assert_eq!(
                xml.descendants()
                    .filter(|node| node.has_tag_name("tspan"))
                    .filter_map(|node| node.text())
                    .collect::<String>(),
                "AV|",
                "{context}: {}",
                case.name
            );
            let background_color = if case.dark { "#a9cbed" } else { "#123456" };
            let background = xml
                .descendants()
                .find(|node| {
                    node.has_tag_name("rect") && node.attribute("fill") == Some(background_color)
                })
                .unwrap();
            let width: f64 = background.attribute("width").unwrap().parse().unwrap();
            assert!(
                (width - expected).abs() < 0.0001,
                "{context}: {}: background width {width} != {expected}",
                case.name
            );
            let first = xml
                .descendants()
                .find(|node| {
                    node.has_tag_name("tspan")
                        && node.text().is_some_and(|text| text.starts_with('A'))
                })
                .unwrap();
            let paint_colors: Vec<_> = xml
                .descendants()
                .filter(|node| node.has_tag_name("tspan"))
                .flat_map(|node| {
                    node.text()
                        .unwrap_or_default()
                        .chars()
                        .filter(|character| matches!(character, 'A' | 'V'))
                        .map(move |_| node.attribute("fill").unwrap())
                })
                .collect();
            assert_eq!(paint_colors, case.paint_colors, "{context}: {}", case.name);
            let x = |node: roxmltree::Node<'_, '_>| {
                node.attribute("x")
                    .unwrap()
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .parse::<f64>()
                    .unwrap()
            };
            assert!(
                (x(tspan(&xml, "|")) - x(first) - expected).abs() < 0.0001,
                "{context}: {}: SVG retained advance",
                case.name
            );
            #[cfg(feature = "pdf")]
            {
                let retained = sdocx::pdf::render_layout_pages_pdf_detailed_with_fonts(
                    &document,
                    &layout,
                    &[0],
                    &options,
                    &Default::default(),
                    &fonts,
                )
                .unwrap();
                let pdf = PdfComposition::read(&retained.bytes);
                pdf.assert_source("AV|", &context);
                let origin = pdf
                    .text_positions
                    .iter()
                    .find(|glyph| glyph.source.starts_with('A'))
                    .unwrap()
                    .x;
                let suffix = pdf
                    .text_positions
                    .iter()
                    .find(|glyph| glyph.source == "|")
                    .unwrap_or_else(|| {
                        panic!(
                            "{context}: {}: missing suffix position: {:?}",
                            case.name, pdf.text_positions
                        )
                    })
                    .x;
                assert!(
                    (suffix - origin - expected).abs() < 0.001,
                    "{context}: {}: PDF retained advance {} != {expected}",
                    case.name,
                    suffix - origin
                );
                let actual_colors: Vec<_> = pdf
                    .text_positions
                    .iter()
                    .flat_map(|glyph| {
                        glyph
                            .source
                            .chars()
                            .filter(|character| matches!(character, 'A' | 'V'))
                            .map(move |_| glyph.fill_color)
                    })
                    .collect();
                let expected_colors = case.paint_colors.map(|color| {
                    std::array::from_fn(|channel| {
                        u8::from_str_radix(&color[1 + channel * 2..3 + channel * 2], 16).unwrap()
                    })
                });
                assert_eq!(
                    actual_colors, expected_colors,
                    "{context}: {}: PDF glyph colors",
                    case.name
                );
            }
        }
    }
}

fn narrow_measure_document(document: &mut Document, width: f64) {
    fn narrow_text(content: &mut RichTextBox, width: f64) {
        if content.bbox != BoundingBox::default() {
            content.bbox.x_max = content.bbox.x_min + width;
        }
        for object in &mut content.object_spans {
            match object.content.as_mut() {
                Some(RichTextObjectContent::CodeBlock(code)) => {
                    code.bbox.x_max = code.bbox.x_min + width + 96.0;
                    if let Some(body) = &mut code.body {
                        narrow_text(body, width);
                    }
                }
                Some(RichTextObjectContent::Table(table)) => {
                    let nested_code = table.rows[0].cells[0]
                        .content
                        .object_spans
                        .iter()
                        .any(|object| object.object_type == ObjectType::CodeBlock);
                    let cell_width = width + if nested_code { 96.0 } else { 0.0 };
                    table.bbox.x_max = table.bbox.x_min + cell_width;
                    table.column_widths = vec![cell_width as f32];
                    table.rows[0].cells[0].bbox.x_max =
                        table.rows[0].cells[0].bbox.x_min + cell_width;
                    narrow_text(&mut table.rows[0].cells[0].content, width);
                }
                _ => {}
            }
        }
    }
    let page = &mut document.pages[0];
    for object in &mut page.objects {
        if let sdocx::PageObjectContent::Element(PageElement::TextBox(content)) =
            &mut object.content
        {
            if content.bbox == BoundingBox::default() && content.object_spans.is_empty() {
                page.width = width as u32 + 96;
            }
            narrow_text(content, width);
        }
    }
}

#[test]
fn native_measure_join_identity_changes_wraps_at_the_actual_font_width() {
    let fonts = FontBook::default();
    let joined = roboto_advance("AV");
    let separated = roboto_advance("A") + roboto_advance("V");
    let width = ((joined + separated) * 0.5).round();
    assert!(joined < width && width < separated);
    for (spans, expected_lines) in [
        (vec![hyperlink(1, 2)], 1),
        (vec![alpha_only_foreground_change()], 2),
    ] {
        let options = sdocx::RenderOptions::default();
        for (context, mut document) in style_documents(&measure_join_text("AV", &spans)) {
            narrow_measure_document(&mut document, width);
            let layout = sdocx::layout_document(&document);
            let rendered =
                sdocx::render_layout_page_svg_with_fonts(&document, &layout, 0, &options, &fonts)
                    .unwrap();
            let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
            let spans: Vec<_> = xml
                .descendants()
                .filter(|node| node.has_tag_name("tspan"))
                .collect();
            assert_eq!(
                spans
                    .iter()
                    .filter_map(|node| node.text())
                    .collect::<String>(),
                "AV",
                "{context}"
            );
            let baselines: std::collections::HashSet<_> = spans
                .iter()
                .map(|node| {
                    node.ancestors()
                        .find_map(|node| node.attribute("y"))
                        .unwrap()
                        .split_whitespace()
                        .next()
                        .unwrap()
                        .parse::<f64>()
                        .unwrap()
                        .to_bits()
                })
                .collect();
            assert_eq!(
                baselines.len(),
                expected_lines,
                "{context}: viewport {width}, joined advance {joined}, split advance {separated}"
            );
            #[cfg(feature = "pdf")]
            {
                let retained = sdocx::pdf::render_layout_pages_pdf_detailed_with_fonts(
                    &document,
                    &layout,
                    &[0],
                    &options,
                    &Default::default(),
                    &fonts,
                )
                .unwrap();
                let pdf = PdfComposition::read(&retained.bytes);
                pdf.assert_source("AV", &context);
                let baselines: std::collections::HashSet<_> = pdf
                    .text_positions
                    .iter()
                    .map(|glyph| (glyph.y * 1000.0).round() as i64)
                    .collect();
                assert_eq!(baselines.len(), expected_lines, "{context}: PDF wrapping");
            }
        }
    }
}

#[cfg(feature = "pdf")]
#[derive(Default)]
struct PdfComposition {
    source: String,
    actual_text: Vec<Vec<u8>>,
    text_positions: Vec<PdfTextGlyph>,
    fill_colors: Vec<[u8; 3]>,
    rectangles: Vec<PdfRectangle>,
    image_resources: usize,
}

#[cfg(feature = "pdf")]
#[derive(Debug)]
struct PdfTextGlyph {
    source: String,
    x: f64,
    y: f64,
    fill_color: [u8; 3],
}

#[cfg(feature = "pdf")]
#[derive(Debug)]
struct PdfRectangle {
    bounds: [f64; 4],
    fill_color: [u8; 3],
    opacity: f64,
}

#[cfg(feature = "pdf")]
impl PdfComposition {
    fn assert_background(
        &self,
        colors: &[[u8; 3]],
        expected: Option<([u8; 3], f64, [f64; 4])>,
        context: &str,
    ) {
        let backgrounds: Vec<_> = self
            .rectangles
            .iter()
            .filter(|rectangle| colors.contains(&rectangle.fill_color))
            .collect();
        assert_eq!(
            backgrounds.len(),
            usize::from(expected.is_some()),
            "{context}: {backgrounds:?}"
        );
        if let Some((color, opacity, bounds)) = expected {
            let rectangle = backgrounds[0];
            assert_eq!(
                rectangle.fill_color, color,
                "{context}: painted background color"
            );
            assert!(
                (rectangle.opacity - opacity).abs() < 0.00001,
                "{context}: {rectangle:?}"
            );
            for (actual, expected) in rectangle.bounds.into_iter().zip(bounds) {
                assert!(
                    (actual - expected).abs() < 0.002,
                    "{context}: {rectangle:?}, expected {bounds:?}"
                );
            }
        }
    }

    fn assert_source(&self, expected: &str, context: &str) {
        assert_eq!(self.source, expected, "{context}");
        assert_eq!(
            self.image_resources, 0,
            "{context}: text exported as an image"
        );
    }

    fn read(bytes: &[u8]) -> Self {
        use pdf_cid::{descendant_font, visit_cids};
        use pdf_operators::{compose, dictionary, matrix, number};

        #[derive(Clone)]
        struct PaintState {
            fill: [u8; 3],
            font: Vec<u8>,
            transform: svgtypes::Transform,
            text_matrix: svgtypes::Transform,
            font_size: f64,
            text_cursor: f64,
            opacity: f64,
        }
        impl Default for PaintState {
            fn default() -> Self {
                Self {
                    fill: [0; 3],
                    font: Vec::new(),
                    transform: svgtypes::Transform::default(),
                    text_matrix: svgtypes::Transform::default(),
                    font_size: 0.0,
                    text_cursor: 0.0,
                    opacity: 1.0,
                }
            }
        }
        #[derive(Default)]
        struct RectanglePath {
            points: Vec<[f64; 2]>,
            subpaths: usize,
            curved: bool,
        }
        impl RectanglePath {
            fn point(&mut self, state: &PaintState, x: f64, y: f64) {
                let matrix = state.transform;
                self.points.push([
                    matrix.a * x + matrix.c * y + matrix.e,
                    matrix.b * x + matrix.d * y + matrix.f,
                ]);
            }
            fn rectangle(&self, state: &PaintState, page_height: f64) -> Option<PdfRectangle> {
                if self.curved || self.subpaths != 1 || self.points.len() != 4 {
                    return None;
                }
                let minimum = |axis| {
                    self.points
                        .iter()
                        .map(|point| point[axis])
                        .fold(f64::INFINITY, f64::min)
                };
                let maximum = |axis| {
                    self.points
                        .iter()
                        .map(|point| point[axis])
                        .fold(f64::NEG_INFINITY, f64::max)
                };
                let (left, bottom, right, top) = (minimum(0), minimum(1), maximum(0), maximum(1));
                let corners: std::collections::HashSet<_> = self
                    .points
                    .iter()
                    .map(|point| (point[0].to_bits(), point[1].to_bits()))
                    .collect();
                if corners.len() != 4
                    || right <= left
                    || top <= bottom
                    || !self.points.iter().all(|point| {
                        (point[0] == left || point[0] == right)
                            && (point[1] == bottom || point[1] == top)
                    })
                {
                    return None;
                }
                Some(PdfRectangle {
                    bounds: [left, page_height - top, right - left, top - bottom]
                        .map(|value| value * 96.0 / 72.0),
                    fill_color: state.fill,
                    opacity: state.opacity,
                })
            }
        }
        fn visit(
            pdf: &lopdf::Document,
            data: &[u8],
            resources: &lopdf::Dictionary,
            mut state: PaintState,
            page_height: f64,
            result: &mut PdfComposition,
        ) {
            let mut stack = Vec::new();
            let mut path = RectanglePath::default();
            for operation in lopdf::content::Content::decode(data).unwrap().operations {
                match operation.operator.as_str() {
                    "BDC" => {
                        if let Some(bytes) = operation
                            .operands
                            .get(1)
                            .and_then(|value| value.as_dict().ok())
                            .and_then(|properties| properties.get(b"ActualText").ok())
                            .and_then(|value| value.as_str().ok())
                        {
                            result.actual_text.push(bytes.to_vec());
                        }
                    }
                    "q" => stack.push(state.clone()),
                    "Q" => state = stack.pop().unwrap(),
                    "gs" => {
                        let states = dictionary(pdf, resources.get(b"ExtGState").unwrap());
                        let attributes = dictionary(
                            pdf,
                            states
                                .get(operation.operands[0].as_name().unwrap())
                                .unwrap(),
                        );
                        if let Ok(alpha) = attributes.get(b"ca") {
                            state.opacity = number(alpha);
                        }
                    }
                    "m" | "l" => {
                        if operation.operator == "m" {
                            path.subpaths += 1;
                        }
                        path.point(
                            &state,
                            number(&operation.operands[0]),
                            number(&operation.operands[1]),
                        );
                    }
                    "re" => {
                        path.subpaths += 1;
                        let values: Vec<_> = operation.operands.iter().map(number).collect();
                        let [x, y, width, height] = values.as_slice() else {
                            unreachable!()
                        };
                        for (x, y) in [
                            (*x, *y),
                            (x + width, *y),
                            (x + width, y + height),
                            (*x, y + height),
                        ] {
                            path.point(&state, x, y);
                        }
                    }
                    "c" | "v" | "y" => path.curved = true,
                    "n" | "S" | "s" => path = RectanglePath::default(),
                    "cm" => state.transform = compose(state.transform, matrix(&operation.operands)),
                    "Tm" => {
                        state.text_matrix = matrix(&operation.operands);
                        state.text_cursor = 0.0;
                    }
                    "rg" | "scn" | "g" => {
                        let values: Vec<_> = operation
                            .operands
                            .iter()
                            .filter_map(|value| value.as_float().ok())
                            .collect();
                        match values.as_slice() {
                            [gray] => state.fill = [(*gray * 255.0).round() as u8; 3],
                            [red, green, blue] => {
                                state.fill =
                                    [*red, *green, *blue].map(|value| (value * 255.0).round() as u8)
                            }
                            _ => {}
                        }
                    }
                    "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" => {
                        result.fill_colors.push(state.fill);
                        if let Some(rectangle) = path.rectangle(&state, page_height) {
                            result.rectangles.push(rectangle);
                        }
                        path = RectanglePath::default();
                    }
                    "Tf" => {
                        state.font = operation.operands[0].as_name().unwrap().to_vec();
                        state.font_size = number(&operation.operands[1]);
                    }
                    "Tj" | "TJ" => {
                        let fonts = dictionary(pdf, resources.get(b"Font").unwrap());
                        let font = dictionary(pdf, fonts.get(&state.font).unwrap());
                        let encoding = font.get_font_encoding(pdf).unwrap();
                        let descendant = descendant_font(pdf, font);
                        let transform = compose(state.transform, state.text_matrix);
                        visit_cids(
                            &operation.operands,
                            descendant,
                            state.font_size,
                            &mut state.text_cursor,
                            |cid, offset| {
                                let source =
                                    lopdf::Document::decode_text(&encoding, &cid.to_be_bytes())
                                        .unwrap();
                                result.source.push_str(&source);
                                result.text_positions.push(PdfTextGlyph {
                                    source,
                                    x: (transform.e + transform.a * offset) * 96.0 / 72.0,
                                    y: (transform.f + transform.b * offset) * 96.0 / 72.0,
                                    fill_color: state.fill,
                                });
                            },
                        );
                    }
                    "Do" => {
                        let objects = dictionary(pdf, resources.get(b"XObject").unwrap());
                        let stream = pdf
                            .get_object(
                                objects
                                    .get(operation.operands[0].as_name().unwrap())
                                    .unwrap()
                                    .as_reference()
                                    .unwrap(),
                            )
                            .unwrap()
                            .as_stream()
                            .unwrap();
                        if stream.dict.get(b"Subtype").unwrap().as_name().unwrap() == b"Form" {
                            let child_resources = stream
                                .dict
                                .get(b"Resources")
                                .map(|value| dictionary(pdf, value))
                                .unwrap_or(resources);
                            visit(
                                pdf,
                                &stream.decompressed_content().unwrap(),
                                child_resources,
                                state.clone(),
                                page_height,
                                result,
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
        let pdf = lopdf::Document::load_mem(bytes).unwrap();
        let mut result = Self {
            image_resources: pdf
                .objects
                .values()
                .filter(|object| {
                    object.as_stream().is_ok_and(|stream| {
                        stream
                            .dict
                            .get(b"Subtype")
                            .is_ok_and(|value| value.as_name().is_ok_and(|name| name == b"Image"))
                    })
                })
                .count(),
            ..Self::default()
        };
        let page = pdf.get_pages()[&1];
        let page_height = f64::from(
            pdf.get_dictionary(page)
                .unwrap()
                .get(b"MediaBox")
                .unwrap()
                .as_array()
                .unwrap()[3]
                .as_float()
                .unwrap(),
        );
        let resources = dictionary(
            &pdf,
            pdf.get_dictionary(page).unwrap().get(b"Resources").unwrap(),
        );
        visit(
            &pdf,
            &pdf.get_page_content(page).unwrap(),
            resources,
            PaintState::default(),
            page_height,
            &mut result,
        );
        result
    }
}

#[test]
fn explicit_false_spans_override_legacy_runs_and_prior_true_spans() {
    let mut content = text("abc");
    content.runs = vec![RichTextRun {
        start: 0,
        end: 3,
        bold: true,
        italic: true,
    }];
    for kind in [
        RichTextSpanType::Bold,
        RichTextSpanType::Italic,
        RichTextSpanType::Underline,
        RichTextSpanType::Strikethrough,
    ] {
        content.spans.push(span(kind, 0, 3, &[1, 0]));
        content.spans.push(span(kind, 1, 2, &[0, 0]));
    }
    for &context in CONTEXTS {
        let svg = render(context, content.clone());
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let plain = tspan(&xml, "b");
        for attribute in ["font-weight", "font-style", "text-decoration", "stroke"] {
            assert_eq!(plain.attribute(attribute), None, "{context:?} {attribute}");
        }
        for value in ["a", "c"] {
            let node = tspan(&xml, value);
            assert_italic_presentation(node, !matches!(context, Context::Standalone), context);
            assert_eq!(node.attribute("text-decoration"), None, "{context:?}");
            match context {
                Context::Standalone => assert_eq!(node.attribute("font-weight"), Some("bold")),
                _ => {
                    assert_eq!(node.attribute("font-weight"), None, "{context:?}");
                    assert_eq!(node.attribute("stroke"), Some("#000000"), "{context:?}");
                    assert_eq!(node.attribute("stroke-width"), Some("0.45"), "{context:?}");
                }
            }
        }
        let position = |value| {
            tspan(&xml, value)
                .attribute("x")
                .unwrap()
                .split_whitespace()
                .next()
                .unwrap()
                .parse::<f64>()
                .unwrap()
        };
        let plain_start = position("b");
        let plain_end = position("c");
        let decorations = xml
            .descendants()
            .filter(|node| {
                node.has_tag_name("rect")
                    && node.attribute("fill") == Some("#000000")
                    && node
                        .attribute("fill-opacity")
                        .is_none_or(|opacity| opacity.parse::<f64>().unwrap() > 0.0)
            })
            .collect::<Vec<_>>();
        assert_eq!(decorations.len(), 4, "{context:?}");
        let mut before_plain = 0;
        let mut after_plain = 0;
        for rectangle in decorations {
            let start = rectangle.attribute("x").unwrap().parse::<f64>().unwrap();
            let width = rectangle
                .attribute("width")
                .unwrap()
                .parse::<f64>()
                .unwrap();
            assert!(width > 0.0, "{context:?}");
            if start < plain_start {
                assert!(
                    start + width <= plain_start,
                    "{context:?}: decoration crosses plain b"
                );
                before_plain += 1;
            } else {
                assert!(
                    start >= plain_end,
                    "{context:?}: decoration crosses plain b"
                );
                after_plain += 1;
            }
        }
        assert_eq!((before_plain, after_plain), (2, 2), "{context:?}");
    }
}

#[test]
fn font_name_spans_apply_locally_in_each_text_context() {
    let mut content = text("A😀B C");
    content.spans = vec![
        font_name(1, 3, "Roboto Mono"),
        font_name(3, 4, "sans-serif"),
    ];
    for &context in CONTEXTS {
        let svg = render(context, content.clone());
        let xml = roxmltree::Document::parse(&svg).unwrap();
        for (value, family) in [("😀", "Roboto Mono"), ("B", "Roboto")] {
            let attribute = tspan(&xml, value)
                .attribute("font-family")
                .unwrap_or_else(|| panic!("{context:?}: missing family on {value:?}"));
            assert_eq!(
                svgtypes::parse_font_families(attribute).unwrap(),
                [
                    svgtypes::FontFamily::Named(
                        FontBook::default()
                            .resolve(family, false, false)
                            .unwrap()
                            .svg_family()
                            .to_string()
                    ),
                    svgtypes::FontFamily::SansSerif,
                ],
                "{context:?} {value}"
            );
        }
        let regular = FontBook::default().resolve("Roboto", false, false).unwrap();
        for value in ["A", " C"] {
            assert_eq!(
                svgtypes::parse_font_families(tspan(&xml, value).attribute("font-family").unwrap())
                    .unwrap(),
                [
                    svgtypes::FontFamily::Named(regular.svg_family().to_string()),
                    svgtypes::FontFamily::SansSerif
                ],
            );
        }
    }
}

#[test]
fn font_names_are_one_css_family_and_preserve_raw_source() {
    let family = r#"ACME "Ink", Serif\ <svg onload="boom"> & 'quoted'"#;
    let defaults = FontBook::default();
    let regular = defaults.resolve("Roboto", false, false).unwrap();
    let mut alias = defaults.database().face(regular.id).unwrap().clone();
    alias.id = fontdb::ID::dummy();
    alias.families[0].0 = family.into();
    alias.families.truncate(1);
    let mut database = fontdb::Database::new();
    database.push_face_info(alias);
    database.set_sans_serif_family(family);
    let fonts = FontBook::new(Arc::new(database));
    let mut content = text("safe");
    content.spans = vec![font_name(0, 4, family)];
    let original = content.spans[0].payload.clone();
    assert_eq!(content.spans[0].font_name_value(), Some(family));
    for &context in CONTEXTS {
        let document = document(context, content.clone());
        let page = sdocx::render_document_svg_with_fonts(&document, &Default::default(), &fonts)
            .pop()
            .unwrap();
        assert_eq!(
            page.text_diagnostics,
            vec![sdocx::TextDiagnostic {
                kind: sdocx::TextDiagnosticKind::UnsupportedMeasurementFont,
                family: family.into(),
                codepoints: vec![97, 101, 102, 115],
            }],
            "{context:?}",
        );
        let svg = page.svg;
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let attribute = tspan(&xml, "safe").attribute("font-family").unwrap();
        let selected = fonts.resolve(family, false, false).unwrap();
        assert_eq!(
            attribute,
            format!("\"{}\", sans-serif", selected.svg_family()),
            "{context:?}"
        );
        let families = svgtypes::parse_font_families(attribute).unwrap();
        assert!(
            matches!(
                families.as_slice(),
                [
                    svgtypes::FontFamily::Named(_),
                    svgtypes::FontFamily::SansSerif
                ]
            ),
            "{context:?}: {families:?}"
        );
        assert_eq!(
            xml.descendants()
                .filter(|node| node.has_tag_name("svg"))
                .count(),
            1,
            "{context:?}"
        );
        assert!(
            !xml.descendants()
                .any(|node| node.attribute("onload").is_some()),
            "{context:?}"
        );
        assert_eq!(content.spans[0].payload, original, "{context:?}");
        assert_eq!(&original[10..original.len() - 1], family.as_bytes());
    }
}

#[test]
fn unavailable_and_unusable_caller_fonts_report_distinct_errors_and_keep_text() {
    use sdocx::TextDiagnosticKind::{
        MeasurementFailure, UnavailableFamily, UnsupportedMeasurementFont, UnusableFontData,
    };

    let empty = FontBook::new(Arc::new(fontdb::Database::new()));
    let damaged_family = "Damaged Native Typeface";
    let defaults = FontBook::default();
    let regular = defaults.resolve("Roboto", false, false).unwrap();
    let mut database = defaults.database().as_ref().clone();
    let mut invalid = database.face(regular.id).unwrap().clone();
    invalid.id = fontdb::ID::dummy();
    invalid.families[0].0 = damaged_family.into();
    invalid.families.truncate(1);
    invalid.source = fontdb::Source::Binary(Arc::new(vec![0, 1, 2, 3]));
    database.push_face_info(invalid);
    let damaged = FontBook::new(Arc::new(database));

    for (fonts, family, error) in [
        (empty, "Unavailable in empty database", UnavailableFamily),
        (damaged, damaged_family, UnusableFontData),
    ] {
        let mut content = text("font");
        content.spans.push(font_name(0, 4, family));
        let expected = [
            sdocx::TextDiagnostic {
                kind: UnsupportedMeasurementFont,
                family: family.into(),
                codepoints: ['f', 'n', 'o', 't'].map(u32::from).into(),
            },
            sdocx::TextDiagnostic {
                kind: error,
                family: family.into(),
                codepoints: Vec::new(),
            },
            sdocx::TextDiagnostic {
                kind: MeasurementFailure,
                family: family.into(),
                codepoints: Vec::new(),
            },
        ];
        for &context in CONTEXTS {
            let document = document(context, content.clone());
            let page =
                sdocx::render_document_svg_with_fonts(&document, &Default::default(), &fonts)
                    .pop()
                    .unwrap();
            assert_eq!(page.text_diagnostics, expected, "{context:?}: {family}");
            assert!(font_css(&page.svg).is_empty(), "{context:?}: {family}");
            let xml = roxmltree::Document::parse(&page.svg).unwrap();
            tspan(&xml, "font");

            if matches!(context, Context::Standalone | Context::Flow) {
                let layout = sdocx::layout_document(&document);
                let replay = sdocx::render_layout_page_replay_svg_with_fonts(
                    &document,
                    &layout,
                    0,
                    &Default::default(),
                    &fonts,
                )
                .unwrap();
                assert_eq!(replay.text_diagnostics, expected, "{context:?}: {family}");
            }
        }
    }
}

#[test]
fn embedded_faces_match_mixed_native_weight_and_slant_selection() {
    let mut content = text("abcd");
    content.spans = vec![
        span(RichTextSpanType::Bold, 1, 2, &[1, 0]),
        span(RichTextSpanType::Italic, 2, 3, &[1, 0]),
        span(RichTextSpanType::Bold, 3, 4, &[1, 0]),
        span(RichTextSpanType::Italic, 3, 4, &[1, 0]),
    ];
    for &context in CONTEXTS {
        let document = document(context, content.clone());
        let layout = sdocx::layout_document(&document);
        let page =
            sdocx::render_layout_page_svg(&document, &layout, 0, &Default::default()).unwrap();
        let replay =
            sdocx::render_layout_page_replay_svg(&document, &layout, 0, &Default::default())
                .unwrap();
        assert_eq!(
            page.text_diagnostics,
            vec![sdocx::TextDiagnostic {
                kind: sdocx::TextDiagnosticKind::UnsupportedMeasurementStyle,
                family: "Roboto".into(),
                codepoints: vec![99, 100],
            }],
            "{context:?}",
        );
        let css = font_css(&page.svg);
        assert_eq!(font_css(&replay.svg), css, "{context:?}");
        assert_eq!(
            replay.text_diagnostics, page.text_diagnostics,
            "{context:?}"
        );
        let placed = matches!(context, Context::Standalone);
        assert_eq!(css.len(), if placed { 3 } else { 1 }, "{context:?}");
        for style in &css {
            assert_eq!(style.matches("@font-face").count(), 1, "{context:?}");
        }
        let xml = roxmltree::Document::parse(&page.svg).unwrap();
        for value in ["c", "d"] {
            assert_italic_presentation(
                tspan(&xml, value),
                !matches!(context, Context::Standalone),
                context,
            );
        }
        for (weight, slant, hash) in [
            (
                400,
                "normal",
                "56a45233d29f11b4dfb86d248e921939d115778f87325e7ae8cc108383d6664d",
            ),
            (
                400,
                "italic",
                "fa0b17bb4aaac4a1b2ee149dd4ca3b55e97d3077aa6ba9bb02541b316e7c46ce",
            ),
            (
                700,
                "normal",
                "61f89f8db49261c2f6106e8dccc35df7b2f7ed909020db40a3fc905e95f99334",
            ),
            (
                700,
                "italic",
                "40083ed54338397cf49d2c49f59eddcd963a30fdb301813d4bd3abbb37a13d12",
            ),
        ] {
            let descriptor = format!("font-weight:{weight};font-style:{slant};");
            let selected = css.iter().find(|style| style.contains(&descriptor));
            if (!placed && slant == "italic") || (weight == 700 && (!placed || slant == "normal")) {
                assert!(
                    selected.is_none(),
                    "{context:?}: native synthesis keeps regular faces"
                );
            } else {
                let selected = selected.unwrap();
                let face = FontBook::default()
                    .resolve("Roboto", weight == 700, slant == "italic")
                    .unwrap();
                assert!(
                    selected.contains(&format!(
                        "font-family:\"{}\";{descriptor}",
                        face.svg_family()
                    )),
                    "{context:?}: {descriptor}"
                );
                let bytes = embedded_font_bytes(selected);
                assert_eq!(
                    format!("{:x}", Sha256::digest(bytes)),
                    hash,
                    "{context:?}: {descriptor}"
                );
            }
        }
    }
}

#[test]
fn coverage_fallback_preserves_requested_synthetic_italic_and_bold() {
    let defaults = FontBook::default();
    let mut database = fontdb::Database::new();
    for (family, italic) in [("Roboto", true), ("Roboto Mono", false)] {
        let face = defaults.resolve(family, false, italic).unwrap();
        database.load_font_data(face.bytes().to_vec());
    }
    database.set_sans_serif_family("Roboto");
    let fonts = FontBook::new(Arc::new(database));
    let mut content = text("A∕B");
    content.spans = vec![
        font_name(0, 3, "Roboto"),
        span(RichTextSpanType::Italic, 0, 3, &[1, 0]),
        span(RichTextSpanType::Bold, 0, 3, &[1, 0]),
    ];
    for &context in CONTEXTS {
        let document = document(context, content.clone());
        let page = sdocx::render_document_svg_with_fonts(&document, &Default::default(), &fonts)
            .pop()
            .unwrap();
        let xml = roxmltree::Document::parse(&page.svg).unwrap();
        let fallback = tspan(&xml, "∕");
        assert_eq!(
            fallback.attribute("font-family"),
            Some(
                format!(
                    "\"{}\", sans-serif",
                    fonts
                        .resolve("Roboto Mono", false, false)
                        .unwrap()
                        .svg_family()
                )
                .as_str()
            )
        );
        assert_eq!(fallback.attribute("font-style"), Some("italic"));
        if matches!(context, Context::Standalone) {
            assert_eq!(fallback.attribute("font-weight"), Some("bold"));
        } else {
            assert_eq!(fallback.attribute("font-weight"), Some("400"));
            assert_eq!(fallback.attribute("stroke-width"), Some("0.45"));
        }
        assert_eq!(
            page.text_diagnostics,
            vec![sdocx::TextDiagnostic {
                kind: sdocx::TextDiagnosticKind::UnsupportedMeasurementStyle,
                family: "Roboto".into(),
                codepoints: vec![65, 66, 8725],
            }],
            "{context:?}",
        );
        assert_eq!(
            xml.descendants()
                .filter(|node| node.has_tag_name("tspan"))
                .filter_map(|node| node.text())
                .collect::<String>(),
            "A∕B"
        );
    }
}

#[test]
fn complex_svg_fallback_keeps_synthesis_local_to_the_requested_span() {
    let mut database = fontdb::Database::new();
    database.load_font_data(include_bytes!("assets/fonts/DejaVuSans.ttf").to_vec());
    let fonts = FontBook::new(Arc::new(database));
    let mut content = text("لالا");
    content.spans = vec![
        font_name(0, 4, "DejaVu Sans"),
        span(RichTextSpanType::Italic, 0, 2, &[1, 0]),
        span(RichTextSpanType::Bold, 0, 2, &[1, 0]),
    ];
    for &context in CONTEXTS {
        let document = document(context, content.clone());
        let page = sdocx::render_document_svg_with_fonts(&document, &Default::default(), &fonts)
            .pop()
            .unwrap();
        let xml = roxmltree::Document::parse(&page.svg).unwrap();
        let spans: Vec<_> = xml
            .descendants()
            .filter(|node| node.has_tag_name("tspan"))
            .collect();
        assert_eq!(
            spans
                .iter()
                .filter_map(|node| node.text())
                .collect::<String>(),
            "لالا"
        );
        assert_eq!(spans.len(), 2, "{context:?}: {}", page.svg);
        assert_eq!(spans[0].attribute("font-style"), Some("italic"));
        assert_ne!(
            spans[1].attribute("font-style"),
            Some("italic"),
            "{context:?}"
        );
        assert_ne!(
            spans[1].attribute("font-weight"),
            Some("bold"),
            "{context:?}"
        );
        let expected = vec![
            sdocx::TextDiagnostic {
                kind: sdocx::TextDiagnosticKind::UnsupportedMeasurementStyle,
                family: "DejaVu Sans".into(),
                codepoints: vec![0x627, 0x644],
            },
            sdocx::TextDiagnostic {
                kind: sdocx::TextDiagnosticKind::UnsupportedMeasurementFont,
                family: "DejaVu Sans".into(),
                codepoints: vec![0x627, 0x644],
            },
            sdocx::TextDiagnostic {
                kind: sdocx::TextDiagnosticKind::UnsupportedGlyphPositioning,
                family: "DejaVu Sans".into(),
                codepoints: vec![0x627, 0x644],
            },
        ];
        assert_eq!(page.text_diagnostics, expected, "{context:?}");
    }
}

#[test]
fn caller_controlled_oblique_face_keeps_actual_weight_and_style_in_css() {
    let family = "Caller Controlled";
    let defaults = FontBook::default();
    let italic = defaults.resolve("Roboto", false, true).unwrap();
    let mut face = defaults.database().face(italic.id).unwrap().clone();
    face.id = fontdb::ID::dummy();
    face.families[0].0 = family.into();
    face.families.truncate(1);
    face.weight = fontdb::Weight(550);
    face.style = fontdb::Style::Oblique;
    let mut database = fontdb::Database::new();
    database.push_face_info(face);
    database.set_sans_serif_family(family);
    let fonts = FontBook::new(Arc::new(database));
    let mut content = text("oblique");
    content.spans = vec![
        font_name(0, 7, family),
        span(RichTextSpanType::Italic, 0, 7, &[1, 0]),
    ];
    for &context in CONTEXTS {
        let document = document(context, content.clone());
        let page = sdocx::render_document_svg_with_fonts(&document, &Default::default(), &fonts)
            .pop()
            .unwrap();
        assert_eq!(
            page.text_diagnostics,
            vec![sdocx::TextDiagnostic {
                kind: sdocx::TextDiagnosticKind::UnsupportedMeasurementStyle,
                family: family.into(),
                codepoints: vec![98, 101, 105, 108, 111, 113, 117],
            }],
            "{context:?}",
        );
        let css = font_css(&page.svg);
        assert_eq!(css.len(), 1, "{context:?}");
        assert!(
            css[0].contains(&format!(
                "font-family:\"{}\";font-weight:550;font-style:oblique;",
                fonts.resolve(family, false, true).unwrap().svg_family()
            )),
            "{context:?}"
        );
        assert_eq!(embedded_font_bytes(&css[0]), italic.bytes(), "{context:?}");
        let xml = roxmltree::Document::parse(&page.svg).unwrap();
        assert_eq!(
            svgtypes::parse_font_families(tspan(&xml, "oblique").attribute("font-family").unwrap())
                .unwrap(),
            [
                svgtypes::FontFamily::Named(
                    fonts
                        .resolve(family, false, true)
                        .unwrap()
                        .svg_family()
                        .to_string()
                ),
                svgtypes::FontFamily::SansSerif
            ]
        );
    }
}

#[test]
fn stroke_only_pages_do_not_embed_font_styles() {
    let mut document = document(Context::Standalone, text("replaced"));
    document.pages[0].objects = vec![
        sdocx::Stroke {
            bbox: bounds(),
            rendering: None,
            points: vec![
                sdocx::Point { x: 20.0, y: 20.0 },
                sdocx::Point { x: 40.0, y: 40.0 },
            ],
            pressures: Vec::new(),
            timestamps: Vec::new(),
            tilts: Vec::new(),
            orientations: Vec::new(),
            color: None,
            pen_width: 2.0,
        }
        .into(),
    ];
    let page = sdocx::render_page_svg(&document, 0, &Default::default()).unwrap();
    let xml = roxmltree::Document::parse(&page.svg).unwrap();
    assert!(page.text_diagnostics.is_empty());
    assert!(
        !xml.descendants()
            .any(|node| node.has_tag_name("text") || node.has_tag_name("style"))
    );
    assert!(!page.svg.contains("data:font/"));
}

#[test]
fn unavailable_cesu8_font_family_uses_roboto_and_reports_the_original_request() {
    let payload = b"\0\0\0\0\0\0\0\0\x0d\0\xe5\xad\x97\xe4\xbd\x93\xed\xa0\xb4\xed\xb4\x9e\0";
    let family = "字体𝄞";
    let mut content = text("safe");
    content.spans = vec![span(RichTextSpanType::FontName, 0, 4, payload)];
    for &context in CONTEXTS {
        let document = document(context, content.clone());
        let page = sdocx::render_page_svg(&document, 0, &Default::default()).unwrap();
        assert_eq!(
            page.text_diagnostics,
            vec![sdocx::TextDiagnostic {
                kind: sdocx::TextDiagnosticKind::UnavailableFamily,
                family: family.into(),
                codepoints: Vec::new(),
            }],
            "{context:?}"
        );
        let xml = roxmltree::Document::parse(&page.svg).unwrap();
        assert_eq!(
            svgtypes::parse_font_families(tspan(&xml, "safe").attribute("font-family").unwrap())
                .unwrap(),
            [
                svgtypes::FontFamily::Named(
                    FontBook::default()
                        .resolve("Roboto", false, false)
                        .unwrap()
                        .svg_family()
                        .to_string()
                ),
                svgtypes::FontFamily::SansSerif
            ],
            "{context:?}"
        );
        assert_eq!(
            content.spans[0].decoded_font_name_value().as_deref(),
            Some(family)
        );
        assert_eq!(content.spans[0].payload, payload.as_slice());
    }
}

#[test]
fn missing_cjk_and_emoji_glyphs_are_reported_without_losing_text() {
    for &context in CONTEXTS {
        let document = document(context, text("中😀中😀"));
        let page = sdocx::render_page_svg(&document, 0, &Default::default()).unwrap();
        let expected = vec![
            sdocx::TextDiagnostic {
                kind: sdocx::TextDiagnosticKind::UnsupportedMeasurementFont,
                family: "Roboto".into(),
                codepoints: vec![0x4e2d, 0x1f600],
            },
            sdocx::TextDiagnostic {
                kind: sdocx::TextDiagnosticKind::MissingGlyphs,
                family: "Roboto".into(),
                codepoints: vec![0x4e2d, 0x1f600],
            },
        ];
        assert_eq!(page.text_diagnostics, expected, "{context:?}");
        let xml = roxmltree::Document::parse(&page.svg).unwrap();
        assert_eq!(tspan(&xml, "中😀中😀").text(), Some("中😀中😀"));
    }
}

#[test]
fn ordinary_line_spacing_uses_the_largest_local_size_and_native_spacing_units() {
    for (spacing, first_baseline, next_baseline) in [
        (None, 60.0, 111.0),
        (Some((0_u32, 4.0_f32)), 51.0, 103.5),
        (Some((1_u32, 1.5_f32)), 69.0, 124.5),
    ] {
        for (context, top) in [(Context::Standalone, 20.0), (Context::Flow, 0.0)] {
            let mut content = text("aB\nc");
            content.spans = vec![span(
                RichTextSpanType::FontSize,
                1,
                2,
                &20.0_f32.to_le_bytes(),
            )];
            if let Some((kind, value)) = spacing {
                content.paragraphs.push(sdocx::RichTextParagraph {
                    kind: sdocx::RichTextParagraphType::LineSpacing,
                    start_paragraph: 0,
                    end_paragraph: 2,
                    payload: [kind.to_le_bytes(), value.to_le_bytes()].concat(),
                });
            }
            let svg = render(context, content);
            let xml = roxmltree::Document::parse(&svg).unwrap();
            for (value, baseline, size) in [
                ("a", first_baseline, "30.00"),
                ("B", first_baseline, "60.00"),
                ("c", next_baseline, "30.00"),
            ] {
                let span = tspan(&xml, value);
                assert_eq!(
                    span.parent().unwrap().attribute("y"),
                    Some(format!("{:.2}", top + baseline).as_str()),
                    "{context:?}, {spacing:?}: {value}"
                );
                assert_eq!(span.attribute("font-size"), Some(size));
            }
        }
    }
}

#[test]
fn wrapped_flow_lines_do_not_inherit_a_previous_lines_largest_font_size() {
    let mut content = text("aB c");
    content.spans = vec![span(
        RichTextSpanType::FontSize,
        1,
        2,
        &20.0_f32.to_le_bytes(),
    )];
    let mut document = document(Context::Flow, content);
    document.pages[0].width = 160;
    let svg = sdocx::render_page_svg(&document, 0, &Default::default())
        .unwrap()
        .svg;
    let xml = roxmltree::Document::parse(&svg).unwrap();
    assert_eq!(
        tspan(&xml, "B").parent().unwrap().attribute("y"),
        Some("60.00")
    );
    assert_eq!(
        tspan(&xml, "c").parent().unwrap().attribute("y"),
        Some("111.00")
    );
    assert_eq!(tspan(&xml, "c").attribute("font-size"), Some("30.00"));
}

#[test]
fn wrapping_keeps_spaces_in_selectable_text() {
    let source = "a  b    c  d";
    let mut document = document(Context::Flow, text(source));
    document.pages[0].width = 160;
    let page = sdocx::render_page_svg(&document, 0, &Default::default()).unwrap();
    let xml = roxmltree::Document::parse(&page.svg).unwrap();
    assert!(
        xml.descendants()
            .filter(|node| node.has_tag_name("text"))
            .count()
            > 1
    );
    let rendered = xml
        .descendants()
        .filter(|node| node.has_tag_name("tspan"))
        .filter_map(|node| node.text())
        .collect::<String>();
    assert_eq!(rendered, source);
}

#[test]
fn crlf_offsets_preserve_second_line_unicode_styles() {
    let mut content = text("a\r\n😀b");
    content.spans = vec![
        span(RichTextSpanType::ForegroundColor, 3, 5, &[0, 0, 255, 255]),
        span(RichTextSpanType::FontSize, 3, 5, &20.0_f32.to_le_bytes()),
        span(RichTextSpanType::Underline, 5, 6, &[1, 0]),
    ];
    for context in [Context::Standalone, Context::Flow, Context::Code] {
        let svg = render(context, content.clone());
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let values = xml
            .descendants()
            .filter(|node| node.has_tag_name("tspan"))
            .map(|node| node.text().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(values, ["a", "😀", "b"], "{context:?}");
        assert_eq!(tspan(&xml, "a").attribute("fill"), Some("#000000"));
        assert_eq!(tspan(&xml, "😀").attribute("fill"), Some("#ff0000"));
        assert_eq!(tspan(&xml, "😀").attribute("font-size"), Some("60.00"));
        assert_eq!(tspan(&xml, "b").attribute("fill"), Some("#000000"));
        assert_decoration(&xml, tspan(&xml, "b"), Some("underline"));
    }
}

#[test]
fn spans_with_half_surrogate_boundaries_are_ignored_entirely() {
    let mut content = text("a😀b");
    content.spans = vec![
        span(RichTextSpanType::ForegroundColor, 1, 2, &[0, 0, 255, 255]),
        span(RichTextSpanType::FontSize, 2, 4, &20.0_f32.to_le_bytes()),
        span(RichTextSpanType::Underline, 0, 2, &[1, 0]),
        span(RichTextSpanType::Strikethrough, 2, 4, &[1, 0]),
        hyperlink(1, 2),
    ];
    for &context in CONTEXTS {
        let svg = render(context, content.clone());
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let spans: Vec<_> = xml
            .descendants()
            .filter(|node| node.has_tag_name("tspan"))
            .collect();
        assert_eq!(
            spans
                .iter()
                .filter_map(|node| node.text())
                .collect::<String>(),
            "a😀b"
        );
        for node in spans {
            assert_eq!(node.attribute("fill"), Some("#000000"), "{context:?}");
            assert_eq!(node.attribute("font-size"), Some("30.00"), "{context:?}");
            assert_eq!(node.attribute("text-decoration"), None, "{context:?}");
        }
        assert!(
            !xml.descendants().any(|node| node.has_tag_name("a")),
            "{context:?}"
        );
    }
}

#[cfg(feature = "pdf")]
#[test]
fn mixed_styles_remain_selectable_vector_text_with_bundled_roboto() {
    let mut fonts = sdocx::pdf::fontdb::Database::new();
    fonts.load_font_data(include_bytes!("../assets/fonts/Roboto-Regular.ttf").to_vec());
    fonts.load_font_data(include_bytes!("../assets/fonts/Roboto-Italic.ttf").to_vec());
    fonts.set_sans_serif_family("Roboto");
    let options = sdocx::PdfOptions::new(std::sync::Arc::new(fonts));
    let mut content = text("Alpha Beta");
    content.spans = vec![
        span(RichTextSpanType::ForegroundColor, 0, 5, &[0, 0, 255, 255]),
        span(RichTextSpanType::FontSize, 0, 5, &14.0_f32.to_le_bytes()),
        span(RichTextSpanType::Italic, 6, 10, &[1, 0]),
        span(RichTextSpanType::Strikethrough, 0, 5, &[1, 0]),
        hyperlink(6, 10),
    ];
    for &context in CONTEXTS {
        let document = document(context, content.clone());
        let rendered = sdocx::render_page_svg(&document, 0, &Default::default()).unwrap();
        let exports = [
            sdocx::render_svg_pages_pdf(&[rendered], &options).unwrap(),
            sdocx::render_document_pdf(&document, &Default::default(), &options).unwrap(),
        ];
        for bytes in exports {
            let pdf = lopdf::Document::load_mem(&bytes).unwrap();
            let extracted = pdf.extract_text(&[1]).unwrap().replace('\n', "");
            let alpha = extracted
                .find("Alpha")
                .unwrap_or_else(|| panic!("{context:?}: {extracted:?}"));
            let beta = extracted
                .find("Beta")
                .unwrap_or_else(|| panic!("{context:?}: {extracted:?}"));
            assert!(alpha < beta, "{context:?}: {extracted:?}");
            assert!(
                pdf.objects.values().any(|object| object
                    .as_dict()
                    .is_ok_and(|dict| dict.has(b"FontFile2") || dict.has(b"FontFile3"))),
                "{context:?}"
            );
            assert!(!pdf_objects::has_image_stream(&pdf), "{context:?}");
        }
    }
}
