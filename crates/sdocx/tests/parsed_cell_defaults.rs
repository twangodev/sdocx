use sdocx::{RichTextBox, RichTextObjectContent, RichTextSpanType, SpanIntervalType, StoredNote};

#[path = "support/binary_records.rs"]
mod binary_records;
use binary_records::{frame, sized};

#[derive(Clone, Copy, Debug)]
struct CellText {
    text: Option<&'static str>,
    style_record: Option<[u32; 6]>,
}

impl CellText {
    const fn new(text: Option<&'static str>, style_record: Option<[u32; 6]>) -> Self {
        Self { text, style_record }
    }

    fn payload(self) -> Vec<u8> {
        let Some(text) = self.text else {
            return Vec::new();
        };
        let mut common = (text.encode_utf16().count() as u32).to_le_bytes().to_vec();
        common.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        common.extend(u32::from(self.style_record.is_some()).to_le_bytes());
        if let Some(words) = self.style_record {
            common.extend(24_u16.to_le_bytes());
            common.extend(words.into_iter().flat_map(u32::to_le_bytes));
        }
        common.extend([0; 31]);
        sized(&common)
    }
}

const PLAIN: CellText = CellText::new(Some("AV"), None);
const FONT: [u32; 6] = [3, 0, 2, 1, 50.0_f32.to_bits(), 0];
const CARET: [u32; 6] = [3, 0, 0, 1, 50.0_f32.to_bits(), 0];
const COLOR: [u32; 6] = [1, 0, 2, 1, 0xff123456, 0];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Span {
    Font { end: u32 },
    Foreground { end: u32, argb: u32 },
}

const CASES: &[(CellText, &[Span], Option<f32>)] = &[
    (CellText::new(None, None), &[], None),
    (
        CellText::new(Some(""), None),
        &[
            Span::Font { end: 0 },
            Span::Foreground {
                end: 0,
                argb: 0xff252525,
            },
        ],
        None,
    ),
    (
        PLAIN,
        &[
            Span::Font { end: 2 },
            Span::Foreground {
                end: 2,
                argb: 0xff252525,
            },
        ],
        Some(50.0),
    ),
    (
        CellText::new(Some("AV"), Some(COLOR)),
        &[Span::Foreground {
            end: 2,
            argb: 0xff123456,
        }],
        Some(17.0),
    ),
    (
        CellText::new(Some("AV"), Some(FONT)),
        &[Span::Font { end: 2 }],
        Some(50.0),
    ),
    (
        CellText::new(Some(""), Some(CARET)),
        &[Span::Font { end: 0 }],
        None,
    ),
    (
        CellText::new(Some("AV"), Some(CARET)),
        &[Span::Font { end: 0 }],
        Some(17.0),
    ),
];

fn object_base() -> Vec<u8> {
    let fixed = [
        5500_u32.to_le_bytes().to_vec(),
        0_u16.to_le_bytes().to_vec(),
        0_i64.to_le_bytes().to_vec(),
        [0.0_f64, 0.0, 400.0, 1000.0]
            .into_iter()
            .flat_map(f64::to_le_bytes)
            .collect(),
        vec![0; 5],
    ]
    .concat();
    frame(0, &[], &fixed, &[])
}

fn text_object(common_present: bool, payload: &[u8]) -> Vec<u8> {
    binary_records::text_object(&object_base(), common_present, payload)
}

fn table_object(cell_text: &[u8]) -> Vec<u8> {
    binary_records::single_cell_table(&object_base(), cell_text, 400.0, 1000.0)
}

fn body_object(table: &[u8]) -> Vec<u8> {
    let object_span = [
        (table.len() as u32).to_le_bytes().to_vec(),
        22_u32.to_le_bytes().to_vec(),
        table.to_vec(),
        [0_u32, 1, 2]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect(),
    ]
    .concat();
    let common = [
        1_u32.to_le_bytes().to_vec(),
        0xfffc_u16.to_le_bytes().to_vec(),
        vec![0; 8 + 16 + 1 + 2],
        [1_u32, 0, 1]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect(),
        sized(&object_span),
    ]
    .concat();
    text_object(true, &sized(&common))
}

fn note_binary(cell_text: CellText) -> Vec<u8> {
    let title = text_object(cell_text.text.is_some(), &cell_text.payload());
    let body = body_object(&table_object(&title));
    let mut note = [
        vec![0; 6],
        5500_u32.to_le_bytes().to_vec(),
        0_u16.to_le_bytes().to_vec(),
        0_u32.to_le_bytes().to_vec(),
        vec![0; 16],
        [500_u32, 1600, 0, 0, 4000]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect(),
        sized(&title),
        sized(&body),
    ]
    .concat();
    let length = note.len() as u32;
    note[..4].copy_from_slice(&length.to_le_bytes());
    note
}

fn parse_cell(input: CellText) -> StoredNote {
    sdocx::parse_note_bytes(&note_binary(input)).unwrap()
}

fn cell(body: &RichTextBox) -> &RichTextBox {
    let Some(RichTextObjectContent::Table(table)) = &body.object_spans[0].content else {
        panic!("expected parsed table");
    };
    &table.rows[0].cells[0].content
}

#[test]
fn parsed_cells_retain_native_constructor_spans_only_for_zero_serialized_count() {
    for &(input, expected_spans, _) in CASES {
        let note = parse_cell(input);
        let content = cell(&note.body);
        assert_eq!(content.text, input.text.unwrap_or(""));
        assert_eq!(content.spans.len(), expected_spans.len(), "{:?}", input);
        for &expected in expected_spans {
            let kind = match expected {
                Span::Font { .. } => RichTextSpanType::FontSize,
                Span::Foreground { .. } => RichTextSpanType::ForegroundColor,
            };
            let span = content.spans.iter().find(|span| span.kind == kind).unwrap();
            assert_eq!(span.start_utf16, 0);
            assert_eq!(span.interval_type.raw(), 1);
            match expected {
                Span::Font { end } => {
                    assert_eq!(span.end_utf16, end);
                    assert_eq!(span.font_size_value(), Some(50.0));
                }
                Span::Foreground { end, argb } => {
                    assert_eq!(span.end_utf16, end);
                    assert_eq!(span.argb_value(), Some(argb));
                    assert_eq!(&span.payload[4..8], &[0; 4]);
                }
            }
        }
        if input.text.is_some() && input.style_record.is_none() {
            assert!(note.title.spans.is_empty());
            assert_eq!(note.title.font_size, None);
            assert_eq!(note.title.color, None);
        }
        assert!(note.body.spans.is_empty());
    }
}

#[test]
fn supplied_unknown_span_payload_and_interval_survive_cell_loading() {
    let unknown = [0xffff, 0, 2, 99, 0x04030201, 0x08070605];
    let note = parse_cell(CellText::new(Some("AV"), Some(unknown)));
    let content = cell(&note.body);
    assert_eq!(content.spans.len(), 1);
    let span = &content.spans[0];
    assert_eq!(span.kind, RichTextSpanType::Other(0xffff));
    assert_eq!(span.interval_type, SpanIntervalType::Other(99));
    assert_eq!(span.payload, [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(content.font_size, None);
    assert_eq!(content.color, None);
    #[cfg(feature = "serde")]
    {
        let source = serde_json::to_value(&note.body).unwrap();
        let restored: RichTextBox = serde_json::from_value(source.clone()).unwrap();
        assert_eq!(serde_json::to_value(restored).unwrap(), source);
    }
}

#[test]
fn retained_constructor_spans_respect_the_effective_object_span_limit() {
    let data = note_binary(PLAIN);
    for limit in [0, 1, 2] {
        let result = sdocx::parse_note_bytes_with_limits(
            &data,
            &sdocx::ParseLimits {
                max_text_spans: limit,
                ..Default::default()
            },
        );
        if limit < 2 {
            assert!(matches!(
                result,
                Err(sdocx::Error::LimitExceeded {
                    resource: "text spans",
                    limit: actual_limit,
                    actual: 2,
                }) if actual_limit == limit as u64
            ));
        } else {
            assert_eq!(cell(&result.unwrap().body).spans.len(), 2);
        }
    }
}

#[cfg(feature = "render")]
fn document(body: RichTextBox) -> sdocx::Document {
    sdocx::Document {
        pages: vec![sdocx::Page {
            uuid: "parsed-cell".into(),
            width: 500,
            height: 1600,
            content_bbox: Default::default(),
            background_color: None,
            template: None,
            background: Default::default(),
            objects: vec![],
        }],
        metadata: sdocx::DocumentMetadata {
            note_text: Some(body),
            page_mode: Some(0),
            default_page_dimensions: Some((360, 1600)),
            orientation: Some(0),
            flow_page_padding: Some((0, 0)),
            ..Default::default()
        },
    }
}

#[cfg(feature = "render")]
#[test]
fn parsed_native_cell_sizes_reach_normal_and_replay_vector_svg() {
    for &(input, expected_spans, svg_font_size) in CASES {
        let document = document(parse_cell(input).body);
        let source = document.metadata.note_text.clone();
        let layout = sdocx::layout_document(&document);
        for replay in [false, true] {
            let page = if replay {
                sdocx::render_layout_page_replay_svg(&document, &layout, 0, &Default::default())
            } else {
                sdocx::render_layout_page_svg(&document, &layout, 0, &Default::default())
            }
            .unwrap();
            assert!(
                page.object_diagnostics.is_empty(),
                "{:?}: {:?}",
                input,
                page.object_diagnostics
            );
            assert!(
                page.text_diagnostics.is_empty(),
                "{:?}: {:?}",
                input,
                page.text_diagnostics
            );
            let xml = roxmltree::Document::parse(&page.svg).unwrap();
            assert!(!xml.descendants().any(|node| node.has_tag_name("image")));
            let text = xml
                .descendants()
                .find(|node| node.has_tag_name("tspan") && node.text() == Some("AV"));
            if let Some(size) = svg_font_size {
                let text = text.unwrap();
                let size_attribute = text
                    .ancestors()
                    .find_map(|node| node.attribute("font-size"))
                    .unwrap();
                assert_eq!(size_attribute.parse::<f32>().unwrap(), size, "{:?}", input);
                if let Some(Span::Foreground { argb, .. }) = expected_spans
                    .iter()
                    .find(|span| matches!(span, Span::Foreground { .. }))
                {
                    let fill = text
                        .ancestors()
                        .find_map(|node| node.attribute("fill"))
                        .unwrap();
                    assert_eq!(fill, format!("#{:06x}", argb & 0xffffff));
                }
            } else {
                assert!(text.is_none());
            }
        }
        assert_eq!(document.metadata.note_text, source);
    }
}

#[cfg(feature = "pdf")]
#[path = "support/pdf_geometry.rs"]
mod pdf_geometry;

#[cfg(feature = "pdf")]
#[test]
fn parsed_constructor_styles_export_selectable_vector_pdf() {
    let document = document(parse_cell(PLAIN).body);
    let layout = sdocx::layout_document(&document);
    let page = sdocx::render_layout_page_svg(&document, &layout, 0, &Default::default()).unwrap();
    let bytes = sdocx::render_svg_pages_pdf(&[page], &Default::default()).unwrap();
    let pdf = pdf_geometry::read(&bytes, 96.0);
    assert_eq!(
        pdf.extracted_text.split_whitespace().collect::<String>(),
        "AV"
    );
    assert_eq!(pdf.source, "AV");
    assert_eq!(pdf.image_resources, 0);
    assert!(pdf.images.is_empty());
}
