//! Exercise mixed scripts, paragraph settings, and text cache invalidation.
#[cfg(feature = "pdf")]
#[path = "support/pdf_page.rs"]
mod pdf_page;
#[cfg(feature = "pdf")]
#[path = "support/text_fixture.rs"]
mod text_fixture;

use proptest::collection::vec;
use proptest::prelude::*;
use sdocx::{
    BoundingBox, Color, Document, DocumentMetadata, Page, RenderColorMode, RenderOptions,
    RichTextBox, RichTextParagraph, RichTextParagraphType, RichTextRun, RichTextSpan,
    RichTextSpanType, SpanIntervalType, render_page_svg,
};

const PAGE_SIZE: (u32, u32) = (480, 360);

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
                        text_area_type: None,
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
                        highlight_color: None,
                        underline: false,
                        font_size,
                        runs,
                        spans,
                        paragraphs,
                        object_spans: Vec::new(),
                        text_sections: Vec::new(),
                        margins,
                        gravity,
                    }
                },
            )
    })
}

fn document(text_box: RichTextBox) -> Document {
    Document {
        pages: vec![Page {
            uuid: "page".into(),
            width: PAGE_SIZE.0,
            height: PAGE_SIZE.1,
            content_bbox: BoundingBox::default(),
            background_color: None,
            template: None,
            background: Default::default(),
            objects: vec![sdocx::PageElement::TextBox(text_box).into()],
        }],
        metadata: DocumentMetadata::default(),
    }
}

/// Check numeric attributes only. The text itself may contain "inf".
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

#[cfg(feature = "pdf")]
fn pdf(document: &Document) -> Result<Vec<u8>, sdocx::PdfError> {
    sdocx::render_document_pdf(
        document,
        &RenderOptions::default(),
        &sdocx::PdfOptions::default(),
    )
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
        let has_text = !text_box.text.is_empty();
        let document = document(text_box);
        match pdf(&document) {
            Ok(bytes) => {
                pdf_page::read_single_page_at_96_dpi(&bytes, PAGE_SIZE)?;
            }
            Err(sdocx::PdfError::UnsupportedText { page_index: 0, message })
            | Err(sdocx::PdfError::Conversion(message)) if has_text => {
                prop_assert!(!message.trim().is_empty());
            }
            Err(error) => prop_assert!(false, "unexpected single-page text error: {error}"),
        }
    }
}

#[cfg(feature = "pdf")]
proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn bounded_rich_text_exports_single_page_pdf(
        text in "[a-zA-Z]{1,12}",
        font_size in 14.0_f32..24.0,
    ) {
        let text_box = text_fixture::plain_text(
            &text,
            BoundingBox {
                x_min: 8.0,
                y_min: 8.0,
                x_max: 408.0,
                y_max: 108.0,
            },
            font_size,
        );
        let document = document(text_box);
        let bytes = pdf(&document)?;
        let exported = pdf_page::read_single_page_at_96_dpi(&bytes, PAGE_SIZE)?;
        let extracted = exported.extract_text(&[1])?;
        prop_assert_eq!(extracted.trim(), text);
    }
}

fn body_document(body: RichTextBox) -> Document {
    Document {
        pages: (0..2)
            .map(|index| Page {
                uuid: format!("page-{index}"),
                width: 1080,
                height: 1527,
                content_bbox: Default::default(),
                background_color: None,
                template: None,
                background: Default::default(),
                objects: vec![],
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

    /// Changes to the source, fonts or options must invalidate cached body plans.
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
                        .map(|page| (page.svg, page.text_diagnostics))
                };
                prop_assert_eq!(render(&mut shared), render(&mut sdocx::DocumentTextCache::default()));
            }
        }
    }
}
