//! Any rich text a document can carry lays out and renders.
//!
//! Text fixes kept repairing one script, control or style edge: bidi context
//! across wrapped lines (d7ded250), RTL defaults around isolates (c2ec5f53),
//! per-grapheme CJK fallback (739d3ad0), combining marks under italics
//! (b9ab253b), markers in empty bullet paragraphs (ee85bcbe), invalid runs
//! before pagination (c31190e7) and overflowing style scales (2686edab).
//! These properties mix all of them with arbitrary span and paragraph records.
#![cfg(feature = "render")]

use proptest::collection::vec;
use proptest::prelude::*;
use sdocx::{
    BoundingBox, Color, Document, DocumentMetadata, Page, RenderColorMode, RenderOptions,
    RichTextBox, RichTextParagraph, RichTextParagraphType, RichTextRun, RichTextSpan,
    RichTextSpanType, SpanIntervalType, render_page_svg,
};

fn fragment() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-zA-Z]{1,8}".prop_map(String::from),
        Just(" ".to_owned()),
        Just("\n".to_owned()),
        Just("\t".to_owned()),
        Just("שלום עולם".to_owned()),
        Just("مرحبا بالعالم".to_owned()),
        Just("漢字かなカナ한글".to_owned()),
        Just("e\u{301}\u{328}".to_owned()),
        Just("👩\u{200d}👩\u{200d}👧🏽".to_owned()),
        Just("\u{fffc}".to_owned()),
        prop_oneof![
            Just("\u{2066}"),
            Just("\u{2067}"),
            Just("\u{2068}"),
            Just("\u{2069}"),
            Just("\u{202a}"),
            Just("\u{202b}"),
            Just("\u{202e}"),
            Just("\u{202c}"),
            Just("\u{200b}"),
            Just("\u{feff}"),
        ]
        .prop_map(str::to_owned),
        "\\PC{1,3}".prop_map(String::from),
    ]
}

fn text() -> impl Strategy<Value = String> {
    vec(fragment(), 0..24).prop_map(|fragments| fragments.concat())
}

/// Ranges that are usually inside the text but may be empty, reversed,
/// split a surrogate pair or run past the end.
fn utf16_range(len: u32) -> impl Strategy<Value = (u32, u32)> {
    let point = prop_oneof![8 => 0..=len, 1 => Just(u32::MAX), 1 => len..len.saturating_add(4)];
    (point.clone(), point)
}

fn number() -> impl Strategy<Value = f32> {
    prop_oneof![
        8 => 1.0_f32..120.0,
        1 => Just(0.0),
        1 => Just(-12.0),
        1 => Just(f32::NAN),
        1 => Just(f32::INFINITY),
        1 => Just(1e30),
    ]
}

fn payload() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        number().prop_map(|value| value.to_le_bytes().to_vec()),
        any::<u32>().prop_map(|value| value.to_le_bytes().to_vec()),
        vec(any::<u8>(), 0..24),
    ]
}

fn spans(len: u32) -> impl Strategy<Value = Vec<RichTextSpan>> {
    vec((0_u32..20, utf16_range(len), 0_u32..4, payload()), 0..6).prop_map(|spans| {
        spans
            .into_iter()
            .map(|(kind, (start, end), interval, payload)| RichTextSpan {
                kind: RichTextSpanType::from(kind),
                start_utf16: start,
                end_utf16: end,
                interval_type: SpanIntervalType::from(interval),
                payload,
            })
            .collect()
    })
}

fn paragraphs() -> impl Strategy<Value = Vec<RichTextParagraph>> {
    vec((0_u32..12, 0_u32..6, 0_u32..8, payload()), 0..5).prop_map(|paragraphs| {
        paragraphs
            .into_iter()
            .map(|(kind, start, end, payload)| RichTextParagraph {
                kind: RichTextParagraphType::from(kind),
                start_paragraph: start,
                end_paragraph: end,
                payload,
            })
            .collect()
    })
}

fn runs(len: usize) -> impl Strategy<Value = Vec<RichTextRun>> {
    vec((0..=len + 2, 0..=len + 2, any::<(bool, bool)>()), 0..4).prop_map(|runs| {
        runs.into_iter()
            .map(|(start, end, (bold, italic))| RichTextRun {
                start,
                end,
                bold,
                italic,
            })
            .collect()
    })
}

fn text_box() -> impl Strategy<Value = RichTextBox> {
    text().prop_flat_map(|text| {
        let utf16 = text.encode_utf16().count() as u32;
        let chars = text.chars().count();
        (
            Just(text),
            spans(utf16),
            paragraphs(),
            runs(chars),
            (1.0_f64..400.0, 1.0_f64..300.0),
            proptest::option::of(number()),
            proptest::option::of(prop_oneof![Just(0.0), Just(90.0), -360.0_f64..360.0]),
            proptest::option::of(proptest::array::uniform4(number())),
            proptest::option::of(0_u8..4),
        )
            .prop_map(
                |(
                    text,
                    spans,
                    paragraphs,
                    runs,
                    (width, height),
                    font_size,
                    rotation,
                    margins,
                    gravity,
                )| {
                    RichTextBox {
                        bbox: BoundingBox {
                            x_min: 8.0,
                            y_min: 8.0,
                            x_max: 8.0 + width,
                            y_max: 8.0 + height,
                        },
                        rotation_degrees: rotation,
                        text,
                        color: Some(Color {
                            r: 20,
                            g: 20,
                            b: 20,
                        }),
                        font_size,
                        runs,
                        spans,
                        paragraphs,
                        margins,
                        gravity,
                        ..RichTextBox::default()
                    }
                },
            )
    })
}

fn document(text_box: RichTextBox) -> Document {
    Document {
        pages: vec![Page {
            uuid: "page".into(),
            width: 480,
            height: 360,
            objects: vec![sdocx::PageElement::TextBox(text_box).into()],
            ..Page::default()
        }],
        metadata: DocumentMetadata::default(),
    }
}

/// Whether an attribute carries a non-finite number; text content may say "inf".
fn has_non_finite_number(svg: &roxmltree::Document<'_>) -> bool {
    svg.descendants()
        .flat_map(|node| node.attributes())
        .filter(|attribute| !attribute.name().contains("href"))
        .flat_map(|attribute| {
            attribute
                .value()
                .split(|c: char| !c.is_ascii_alphanumeric())
        })
        .any(|token| matches!(token, "NaN" | "inf" | "infinity" | "Infinity"))
}

fn svg(document: &Document, dark: bool) -> String {
    let mut options = RenderOptions::default();
    options.color_mode = if dark {
        RenderColorMode::Dark
    } else {
        RenderColorMode::Light
    };
    render_page_svg(document, 0, &options)
        .expect("one visible page")
        .svg
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn arbitrary_rich_text_renders_deterministic_finite_svg(text_box in text_box(), dark in any::<bool>()) {
        let document = document(text_box);
        let rendered = svg(&document, dark);
        let parsed = roxmltree::Document::parse(&rendered);
        prop_assert!(parsed.as_ref().is_ok_and(|svg| !has_non_finite_number(svg)), "{rendered}");
        prop_assert_eq!(svg(&document, dark), rendered);
    }
}

#[cfg(feature = "pdf")]
proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn arbitrary_rich_text_exports_pdf_or_reports_why(text_box in text_box()) {
        let pdf = sdocx::render_document_pdf(
            &document(text_box),
            &RenderOptions::default(),
            &sdocx::PdfOptions::default(),
        );
        if let Ok(bytes) = pdf {
            prop_assert!(lopdf::Document::load_mem(&bytes).is_ok());
        }
    }
}

/// Native indent arithmetic saturates a negative 32-bit level to -2^31 pixels;
/// writing that coordinate once aborted debug PDF export inside pdf-writer.
#[cfg(feature = "pdf")]
#[test]
fn saturated_native_indent_exports_pdf() {
    let text_box = RichTextBox {
        bbox: BoundingBox {
            x_min: 8.0,
            y_min: 8.0,
            x_max: 224.0,
            y_max: 197.0,
        },
        text: "\u{200b}\u{fffc} \u{202c}مرحبا بالعالمe\u{301}\u{328}\u{fffc}\n\ne\u{301}\u{328}ApafWqtNsjGqjs\tمرحبا بالعالم 6\u{fffd}\nYk".into(),
        color: Some(Color { r: 20, g: 20, b: 20 }),
        font_size: Some(118.22274),
        paragraphs: vec![RichTextParagraph {
            kind: RichTextParagraphType::IndentLevel,
            start_paragraph: 0,
            end_paragraph: 4,
            payload: [0x8a13_18bc_u32.to_le_bytes(), 0xb0fa_20b4_u32.to_le_bytes()].concat(),
        }],
        margins: Some([34.504364, 31.943457, 52.217197, 28.988148]),
        ..RichTextBox::default()
    };
    let pdf = sdocx::render_document_pdf(
        &document(text_box),
        &RenderOptions::default(),
        &sdocx::PdfOptions::default(),
    );
    if let Ok(bytes) = pdf {
        assert!(lopdf::Document::load_mem(&bytes).is_ok());
    }
}

fn body_document(body: RichTextBox) -> Document {
    Document {
        pages: (0..2)
            .map(|index| Page {
                uuid: format!("page-{index}"),
                width: 1080,
                height: 1527,
                ..Page::default()
            })
            .collect(),
        metadata: DocumentMetadata {
            page_mode: Some(0),
            default_page_dimensions: Some((1080, 1527)),
            note_text: Some(body),
            ..Default::default()
        },
    }
}

/// A book whose sans-serif face measures differently from the default book.
fn monospace_book() -> sdocx::fonts::FontBook {
    let mut database = sdocx::fonts::fontdb::Database::new();
    for face in sdocx::fonts::FontBook::default().database().faces() {
        database.load_font_source(face.source.clone());
    }
    database.set_sans_serif_family("Roboto Mono");
    sdocx::fonts::FontBook::new(std::sync::Arc::new(database))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// Regressions c7c1125c, e93532b0: changing source, fonts or options must
    /// invalidate cached body plans, so a shared cache renders what fresh ones do.
    #[test]
    fn shared_text_cache_renders_what_fresh_caches_render(
        bodies in vec(text_box(), 1..3),
        requests in vec((any::<proptest::sample::Index>(), any::<bool>(), any::<bool>()), 1..6),
    ) {
        let documents: Vec<_> = bodies.into_iter().map(body_document).collect();
        let layouts: Vec<_> = documents.iter().map(sdocx::layout_document).collect();
        let books = [sdocx::fonts::FontBook::default(), monospace_book()];
        let mut shared = sdocx::DocumentTextCache::default();
        for (choice, dark, monospace) in requests {
            let index = choice.index(documents.len());
            let (document, layout) = (&documents[index], &layouts[index]);
            let mut options = RenderOptions::default();
            options.color_mode = if dark { RenderColorMode::Dark } else { RenderColorMode::Light };
            let fonts = &books[usize::from(monospace)];
            for page in 0..layout.pages.len() {
                let render = |cache: &mut sdocx::DocumentTextCache| {
                    cache
                        .render_layout_page_svg(document, layout, page, &options, fonts)
                        .map(|page| (page.svg, format!("{:?}", page.text_diagnostics)))
                };
                prop_assert_eq!(render(&mut shared), render(&mut sdocx::DocumentTextCache::default()));
            }
        }
    }
}
