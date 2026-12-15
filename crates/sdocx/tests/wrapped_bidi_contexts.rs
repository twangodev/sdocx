#![cfg(feature = "render")]

#[path = "support/text_fixture.rs"]
mod text_fixture;

use sdocx::{
    BoundingBox, Color, Document, DocumentMetadata, Page, PageElement, RenderedPage, RichTextBox,
    RichTextSpan, RichTextSpanType, TextDiagnosticKind,
};

#[derive(Clone, Copy, Debug)]
enum Context {
    Placed,
    Flow,
}

fn render_modes(context: Context, source: &str, width: u32) -> [RenderedPage; 2] {
    let mut text = RichTextBox {
        color: Some(Color { r: 0, g: 0, b: 0 }),
        spans: vec![RichTextSpan {
            kind: RichTextSpanType::BackgroundColor,
            start_utf16: 0,
            end_utf16: source.encode_utf16().count() as u32,
            interval_type: sdocx::SpanIntervalType::ClosedOpen,
            payload: 0xff00ff00_u32.to_le_bytes().to_vec(),
        }],
        ..text_fixture::plain_text(
            source,
            BoundingBox {
                x_min: 10.0,
                y_min: 20.0,
                x_max: 10.0 + f64::from(width),
                y_max: 320.0,
            },
            20.0,
        )
    };
    if matches!(context, Context::Flow) {
        text.bbox = BoundingBox::default();
    }
    let document = Document {
        metadata: DocumentMetadata {
            default_page_dimensions: Some((360, 400)),
            orientation: Some(0),
            ..Default::default()
        },
        pages: vec![Page {
            uuid: "wrapped-bidi-contexts".into(),
            width: width + 96,
            height: 400,
            content_bbox: text.bbox,
            background_color: Some(Color {
                r: 255,
                g: 255,
                b: 255,
            }),
            template: None,
            background: Default::default(),
            objects: vec![PageElement::TextBox(text).into()],
        }],
    };
    let layout = sdocx::layout_document(&document);
    [
        sdocx::render_layout_page_svg(&document, &layout, 0, &Default::default()).unwrap(),
        sdocx::render_layout_page_replay_svg(&document, &layout, 0, &Default::default()).unwrap(),
    ]
}

const CONTEXTS: [Context; 2] = [Context::Placed, Context::Flow];
const EVEN_CONTROLS: [(char, char); 2] = [('\u{202d}', '\u{202c}'), ('\u{2066}', '\u{2069}')];

fn diagnostic(page: &RenderedPage, kind: TextDiagnosticKind, scalar: char) -> bool {
    page.text_diagnostics
        .iter()
        .any(|issue| issue.kind == kind && issue.codepoints.contains(&u32::from(scalar)))
}

fn spans<'a, 'input>(
    xml: &'a roxmltree::Document<'input>,
) -> impl Iterator<Item = roxmltree::Node<'a, 'input>> {
    xml.descendants().filter(|node| node.has_tag_name("tspan"))
}

fn assert_source(xml: &roxmltree::Document<'_>, expected: &str) {
    assert_eq!(
        spans(xml)
            .filter_map(|node| node.text())
            .collect::<String>(),
        expected
    );
}

fn baseline(xml: &roxmltree::Document<'_>, scalar: char) -> f64 {
    let span = span_containing(xml, scalar);
    number(span, "y")
}

fn span_containing<'a, 'input>(
    xml: &'a roxmltree::Document<'input>,
    scalar: char,
) -> roxmltree::Node<'a, 'input> {
    spans(xml)
        .find(|node| node.text().is_some_and(|text| text.contains(scalar)))
        .unwrap()
}

fn number(node: roxmltree::Node<'_, '_>, attribute: &str) -> f64 {
    node.attribute(attribute).unwrap().parse().unwrap()
}

fn backgrounds<'a, 'input>(
    xml: &'a roxmltree::Document<'input>,
) -> impl Iterator<Item = roxmltree::Node<'a, 'input>> {
    xml.descendants()
        .filter(|node| node.has_tag_name("rect") && node.attribute("fill") == Some("#00ff00"))
}

fn background_at<'a, 'input>(
    xml: &'a roxmltree::Document<'input>,
    baseline: f64,
) -> Option<roxmltree::Node<'a, 'input>> {
    backgrounds(xml).find(|&node| (number(node, "y") - (baseline - 20.0)).abs() < 0.0001)
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 0.0001, "{actual} != {expected}");
}

#[test]
fn wrapped_even_override_and_isolate_keep_proven_positions_and_backgrounds() {
    for context in CONTEXTS {
        for (open, close_control) in EVEN_CONTROLS {
            let source = format!("A{open}BC{close_control}Z");
            for page in render_modes(context, &source, 14) {
                assert!(
                    page.text_diagnostics.is_empty(),
                    "{context:?} {source:?}: {:?}",
                    page.text_diagnostics
                );
                let xml = roxmltree::Document::parse(&page.svg).unwrap();
                assert_source(&xml, &source);
                let continuation = span_containing(&xml, 'C');
                let continued_baseline = number(continuation, "y");
                close(continued_baseline - baseline(&xml, 'B'), 27.0);
                let left = match context {
                    Context::Placed => 10.0,
                    Context::Flow => 48.0,
                };
                let x = svgtypes::NumberListParser::from(continuation.attribute("x").unwrap())
                    .next()
                    .unwrap()
                    .unwrap();
                close(x, left);
                let background = background_at(&xml, continued_baseline).unwrap();
                close(number(background, "width"), f64::from(1302.0_f32 / 100.0));
                close(number(background, "height"), 27.0);
            }
        }
    }
}

#[test]
fn unclosed_override_stops_at_each_native_cr_and_lf_boundary() {
    for context in CONTEXTS {
        for page in render_modes(context, "\u{202d}B\rC\nD\r\nE", 100) {
            assert!(
                page.text_diagnostics.is_empty(),
                "{context:?}: {:?}",
                page.text_diagnostics
            );
            let xml = roxmltree::Document::parse(&page.svg).unwrap();
            assert_source(&xml, "\u{202d}BCDE");
            assert_eq!(backgrounds(&xml).count(), 4);
        }
    }
}

#[test]
fn unproven_continuation_keeps_the_guard_from_an_earlier_line() {
    for context in CONTEXTS {
        for (open, close_control) in EVEN_CONTROLS {
            let source = format!("A{open}BB C中{close_control}Z");
            for page in render_modes(context, &source, 30) {
                assert!(diagnostic(&page, TextDiagnosticKind::MissingGlyphs, '中'));
                assert!(
                    diagnostic(&page, TextDiagnosticKind::UnsupportedGlyphPositioning, 'C'),
                    "{context:?} {source:?}: {:?}",
                    page.text_diagnostics
                );
                let xml = roxmltree::Document::parse(&page.svg).unwrap();
                assert_source(&xml, &source);
                let continued_baseline = baseline(&xml, 'C');
                assert_eq!(continued_baseline, baseline(&xml, '中'));
                assert!(continued_baseline > baseline(&xml, open));
                assert!(background_at(&xml, continued_baseline).is_none());
            }
        }
    }
}

#[test]
fn fallback_after_cr_or_lf_does_not_inherit_the_previous_paragraph_override() {
    for context in CONTEXTS {
        for separator in ["\r", "\n", "\r\n"] {
            let source = format!("\u{202d}B{separator}C中");
            for page in render_modes(context, &source, 100) {
                assert!(diagnostic(&page, TextDiagnosticKind::MissingGlyphs, '中'));
                assert!(
                    !page.text_diagnostics.iter().any(|issue| matches!(
                        issue.kind,
                        TextDiagnosticKind::UnsupportedGlyphPositioning
                            | TextDiagnosticKind::UnsupportedBackgroundPositioning
                    )),
                    "{context:?} {separator:?}: {:?}",
                    page.text_diagnostics
                );
                let xml = roxmltree::Document::parse(&page.svg).unwrap();
                assert!(background_at(&xml, baseline(&xml, 'C')).is_some());
            }
        }
    }
}
