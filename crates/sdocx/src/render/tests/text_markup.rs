use super::{document, page_with_uncolored_stroke};
use crate::render::{self, RenderOptions, render_document_svg, sanitize_hyperlink_target};
use crate::{
    BoundingBox, PageElement, RichTextBox, RichTextParagraph, RichTextParagraphType,
    RichTextSection, RichTextSpan, RichTextSpanType, layout_document,
};

fn empty_bullet_body(kind: u32) -> RichTextBox {
    RichTextBox {
        text_area_type: None,
        bbox: BoundingBox::default(),
        rotation_degrees: None,
        text: String::new(),
        color: None,
        highlight_color: None,
        underline: false,
        font_size: Some(18.0),
        runs: Vec::new(),
        spans: Vec::new(),
        paragraphs: vec![RichTextParagraph {
            kind: RichTextParagraphType::Bullet,
            start_paragraph: 0,
            end_paragraph: 1,
            payload: [kind, 1, 0, 1]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect(),
        }],
        object_spans: Vec::new(),
        text_sections: vec![RichTextSection {
            start_utf16: 0,
            length_utf16: 0,
        }],
        margins: None,
        gravity: None,
    }
}

#[test]
fn empty_arrow_body_marker_survives_svg_replay_and_pdf() {
    let mut page = page_with_uncolored_stroke();
    page.objects.clear();
    let mut source = document(page);
    source.metadata.page_mode = Some(0);
    source.metadata.note_text = Some(empty_bullet_body(1));
    let layout = layout_document(&source);
    assert!(layout.pages[0].body_text_slice().is_some());

    let normal = render_document_svg(&source, &RenderOptions::default())
        .remove(0)
        .svg;
    let replay =
        render::render_layout_page_replay_svg(&source, &layout, 0, &RenderOptions::default())
            .unwrap()
            .svg;
    assert!(
        normal.contains("<circle"),
        "empty Arrow marker missing from SVG"
    );
    assert!(
        replay.contains("<circle"),
        "empty Arrow marker missing from replay"
    );

    #[cfg(feature = "pdf")]
    {
        let arrow = crate::render_document_pdf(
            &source,
            &RenderOptions::default(),
            &crate::PdfOptions::default(),
        )
        .unwrap();
        let arrow = lopdf::Document::load_mem(&arrow).unwrap();
        let arrow_page = *arrow.get_pages().values().next().unwrap();
        let arrow_content = arrow.get_page_content(arrow_page).unwrap();
        assert!(
            lopdf::content::Content::decode(&arrow_content)
                .unwrap()
                .operations
                .iter()
                .any(|operation| operation.operator == "c"),
            "the marker's curved path must survive PDF lowering"
        );

        let mut no_bullet = source.clone();
        no_bullet.metadata.note_text = Some(empty_bullet_body(0));
        let blank = crate::render_document_pdf(
            &no_bullet,
            &RenderOptions::default(),
            &crate::PdfOptions::default(),
        )
        .unwrap();
        let blank = lopdf::Document::load_mem(&blank).unwrap();
        let blank_page = *blank.get_pages().values().next().unwrap();
        assert_ne!(arrow_content, blank.get_page_content(blank_page).unwrap());
    }
}

#[test]
fn renders_hyperlink_color_and_target_from_sdk_span() {
    let target = "https://example.com/markdown-test";
    let mut payload = Vec::new();
    payload.extend_from_slice(&3_u32.to_le_bytes());
    payload.extend_from_slice(&0_u32.to_le_bytes());
    payload.extend_from_slice(&(target.encode_utf16().count() as u32).to_le_bytes());
    payload.extend(target.encode_utf16().flat_map(u16::to_le_bytes));
    let mut page = page_with_uncolored_stroke();
    page.width = 1080;
    page.clear_strokes();
    page.objects.push(
        PageElement::TextBox(RichTextBox {
            text_area_type: None,
            bbox: BoundingBox::default(),
            rotation_degrees: None,
            text: "Example link".into(),
            color: None,
            highlight_color: None,
            underline: false,
            font_size: Some(15.0),
            runs: Vec::new(),
            spans: vec![RichTextSpan {
                kind: RichTextSpanType::Hyperlink,
                start_utf16: 0,
                end_utf16: 12,
                interval_type: crate::SpanIntervalType::from(0),
                payload,
            }],
            paragraphs: Vec::new(),
            object_spans: Vec::new(),
            text_sections: Vec::new(),
            margins: None,
            gravity: None,
        })
        .into(),
    );
    let pages = render_document_svg(&document(page), &RenderOptions::default());

    assert!(
        pages[0]
            .svg
            .contains(r##"<a href="https://example.com/markdown-test">"##)
    );
    assert!(pages[0].svg.contains(r##"fill="#0054ff""##));
    let xml = roxmltree::Document::parse(&pages[0].svg).unwrap();
    assert!(
        xml.descendants()
            .any(|node| node.has_tag_name("rect") && node.attribute("fill") == Some("#0054ff"))
    );
}

#[test]
fn allows_only_safe_svg_hyperlink_targets() {
    for target in [
        "https://example.com/note",
        "HTTP://example.com/note",
        "mailto:notes@example.com",
        "tel:+15551234567",
        "/notes/one",
        "./notes/one",
        "../notes/one",
        "notes/one?mode=preview#section",
        "#section",
        "?page=2",
    ] {
        assert_eq!(
            sanitize_hyperlink_target(target.to_string()).as_deref(),
            Some(target),
            "expected {target:?} to remain linkable"
        );
    }

    for target in [
        "javascript:alert(1)",
        "JaVaScRiPt:alert(1)",
        "data:text/html,unsafe",
        "file:///tmp/note",
        "blob:https://example.com/id",
        "//example.com/note",
        "/\\",
        r"\\example.com\note",
        "https://example.com/line\nfeed",
    ] {
        assert_eq!(
            sanitize_hyperlink_target(target.to_string()),
            None,
            "expected {target:?} to be stripped"
        );
    }

    assert_eq!(
        sanitize_hyperlink_target("  https://example.com/note  ".to_string()).as_deref(),
        Some("https://example.com/note")
    );
}
