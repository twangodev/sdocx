#[path = "support/text_fixture.rs"]
mod text_fixture;

use sdocx::{
    BoundingBox, Document, DocumentMetadata, ObjectSpanLayoutConstraint, ObjectSpanLayoutOption,
    ObjectType, Page, PageElement, PageObjectContent, RichTextCodeBlock, RichTextObjectContent,
    RichTextObjectSpan, RichTextSection, RichTextSpan, RichTextSpanType, SpanIntervalType,
};

#[test]
fn overlapping_later_pages_keep_the_code_separator_and_its_style() {
    let bounds = BoundingBox::default();
    let mut body = text_fixture::plain_text("😀\nB\n\u{fffc}\n", bounds, 10.0);
    body.text_sections = [(0, 2), (2, 4), (4, 3)]
        .map(|(start_utf16, length_utf16)| RichTextSection {
            start_utf16,
            length_utf16,
        })
        .to_vec();
    body.spans.push(RichTextSpan {
        kind: RichTextSpanType::FontSize,
        start_utf16: 3,
        end_utf16: 6,
        interval_type: SpanIntervalType::ClosedOpen,
        payload: 15.0_f32.to_le_bytes().to_vec(),
    });
    body.object_spans.push(RichTextObjectSpan {
        text_index_utf16: 5,
        object_type: ObjectType::CodeBlock,
        object_data: Vec::new(),
        content: Some(RichTextObjectContent::CodeBlock(Box::new(
            RichTextCodeBlock {
                bbox: bounds,
                rotation_degrees: None,
                title: None,
                body: Some(text_fixture::plain_text("code", bounds, 10.0)),
            },
        ))),
        layout_option: ObjectSpanLayoutOption::Inline,
        layout_constraint: ObjectSpanLayoutConstraint::Normal,
    });
    let document = Document {
        pages: (0..3)
            .map(|index| Page {
                uuid: format!("page-{index}"),
                width: 360,
                height: 360,
                content_bbox: bounds,
                background_color: None,
                template: None,
                background: Default::default(),
                objects: Vec::new(),
            })
            .collect(),
        metadata: DocumentMetadata {
            page_mode: Some(0),
            default_page_dimensions: Some((360, 360)),
            note_text: Some(body),
            ..Default::default()
        },
    };
    let layout = sdocx::layout_document(&document);
    let page = &layout.pages[2];
    let inspection = page.body_text_slice().unwrap();
    assert_eq!(inspection.source_range, 4..6);
    let window = inspection.capture_window.as_ref().unwrap();
    assert_eq!(
        (window.first_page_index, window.requested_page_index),
        (1, 2)
    );
    assert_eq!(window.saved_source_range, 1..6);
    assert_eq!(window.source_range, 2..6);
    assert_eq!(window.reported_source_start, 2);

    let capture = page.body_text_capture(&document).unwrap();
    assert_eq!(capture.text, "B\n\u{fffc}\n");
    let font = &capture.spans[0];
    assert_eq!((font.start_utf16, font.end_utf16), (0, 3));
    assert_eq!(font.font_size_value(), Some(15.0));
    let object = &capture.object_spans[0];
    assert_eq!(object.text_index_utf16, 2);
    assert!(matches!(
        object.content,
        Some(RichTextObjectContent::CodeBlock(_))
    ));
    let PageObjectContent::Element(PageElement::TextBox(display)) =
        &page.page.objects[inspection.object_index].content
    else {
        panic!("expected body text")
    };
    assert_eq!(display.text, "\u{fffc}\n");
}
