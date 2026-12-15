#![cfg(all(feature = "render", feature = "serde"))]

#[path = "support/text_fixture.rs"]
mod text_fixture;

#[path = "support/render_page.rs"]
mod render_page;

#[path = "support/svg_geometry.rs"]
mod svg_geometry;

use base64::Engine;
use render_page::preview_and_replay;
use sdocx::{
    BoundingBox, Document, DocumentMetadata, MediaAsset, ObjectSpanLayoutConstraint,
    ObjectSpanLayoutOption, ObjectType, Page, PageElement, PlacedImage, RichTextBox,
    RichTextObjectContent, RichTextObjectSpan, RichTextParagraph, RichTextParagraphType,
    RichTextSpan, RichTextSpanType,
};
use svg_geometry::{node_or_parent_number, transformed_point, tspan_text};
use text_fixture::bounds_at_origin;

fn document(
    source: &str,
    anchor: i32,
    option: ObjectSpanLayoutOption,
    spacing: Option<(u32, f32)>,
    anchor_font: f32,
) -> Document {
    let content = RichTextBox {
        spans: vec![RichTextSpan {
            kind: RichTextSpanType::FontSize,
            start_utf16: anchor as u32,
            end_utf16: anchor as u32 + 1,
            interval_type: sdocx::SpanIntervalType::from(0),
            payload: anchor_font.to_le_bytes().to_vec(),
        }],
        paragraphs: spacing.map_or_else(Vec::new, |(kind, value)| {
            vec![RichTextParagraph {
                kind: RichTextParagraphType::LineSpacing,
                start_paragraph: 0,
                end_paragraph: 1,
                payload: [kind.to_le_bytes(), value.to_le_bytes()].concat(),
            }]
        }),
        object_spans: vec![RichTextObjectSpan {
            object_type: ObjectType::Image,
            object_data: Vec::new(),
            content: Some(RichTextObjectContent::Image(Box::new(
                serde_json::from_value::<PlacedImage>(serde_json::json!({
                    "bbox": bounds_at_origin(30.0, 100.0), "rotation_degrees": null,
                    "media_id": null, "media_index": 0, "crop_rect": null,
                    "original_bbox": null, "border_media_id": null, "original_media_id": null,
                }))
                .unwrap(),
            ))),
            text_index_utf16: anchor,
            layout_option: option,
            layout_constraint: ObjectSpanLayoutConstraint::Normal,
        }],
        ..text_fixture::plain_text(source, BoundingBox::default(), 20.0)
    };
    Document {
        pages: vec![Page { uuid: "object-font".into(), width: 360, height: 800,
            content_bbox: bounds_at_origin(360.0, 800.0), background_color: None, template: None,
            background: Default::default(), objects: vec![PageElement::TextBox(content).into()],
        }],
        metadata: DocumentMetadata {
            default_page_dimensions: Some((360, 800)), flow_page_padding: Some((0, 0)),
            media_assets: vec![MediaAsset {
                name: "media/metrics.png".into(), archive_id: None, mime_type: "image/png".into(),
                data: base64::engine::general_purpose::STANDARD.decode(
                    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC"
                ).unwrap(),
            }], ..Default::default()
        },
    }
}

fn image_baseline(xml: &roxmltree::Document<'_>) -> f64 {
    let image = xml
        .descendants()
        .find(|node| node.has_tag_name("image"))
        .unwrap();
    transformed_point(
        image,
        (
            node_or_parent_number(image, "x"),
            node_or_parent_number(image, "y") + node_or_parent_number(image, "height"),
        ),
    )
    .1
}

fn baseline(xml: &roxmltree::Document<'_>, value: &str) -> f64 {
    node_or_parent_number(
        xml.descendants()
            .find(|node| node.has_tag_name("tspan") && node.text() == Some(value))
            .unwrap(),
        "y",
    )
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 0.0001, "{actual} != {expected}");
}

#[test]
fn source_first_object_uses_its_font_for_leading_and_preserves_its_own_height() {
    for option in [
        ObjectSpanLayoutOption::Inline,
        ObjectSpanLayoutOption::Block,
    ] {
        for (spacing, object_baseline, cursor) in [
            (None, 100.001, 107.001),
            (Some((1, 1.6)), 105.001, 112.001),
            (Some((0, 20.0)), 113.001, 120.001),
        ] {
            for page in preview_and_replay(&document("\u{fffc}\nB", 0, option, spacing, 20.0)) {
                assert!(
                    page.text_diagnostics.is_empty(),
                    "{:?}",
                    page.text_diagnostics
                );
                assert!(page.object_diagnostics.is_empty());
                let xml = roxmltree::Document::parse(&page.svg).unwrap();
                assert_eq!(tspan_text(&xml), "B");
                close(image_baseline(&xml), object_baseline);
                close(baseline(&xml, "B"), cursor + 20.0);
            }
        }
    }
}

#[test]
fn an_anchor_font_changes_percentage_leading_without_inflating_the_object_height() {
    for page in preview_and_replay(&document(
        "A\u{fffc}B\nC",
        1,
        ObjectSpanLayoutOption::Inline,
        None,
        900.0,
    )) {
        assert!(page.text_diagnostics.is_empty());
        assert!(page.object_diagnostics.is_empty());
        let xml = roxmltree::Document::parse(&page.svg).unwrap();
        assert_eq!(tspan_text(&xml), "ABC");
        close(image_baseline(&xml), 100.001);
        close(baseline(&xml, "A"), 100.001);
        close(baseline(&xml, "B"), 100.001);
        close(baseline(&xml, "C"), 435.001);
        assert!(
            xml.descendants()
                .filter(|node| node.has_tag_name("tspan"))
                .all(|node| node.attribute("font-size") == Some("20.00"))
        );
    }
}

#[test]
fn margin_bearing_objects_use_the_separate_native_baseline_branch() {
    for spacing in [None, Some((1, 1.6)), Some((0, 20.0))] {
        for page in preview_and_replay(&document(
            "\u{fffc}\nB",
            0,
            ObjectSpanLayoutOption::BlockWithSmallMargin,
            spacing,
            20.0,
        )) {
            let xml = roxmltree::Document::parse(&page.svg).unwrap();
            close(image_baseline(&xml), 110.001);
            close(baseline(&xml, "B"), 140.001);
            assert!(page.text_diagnostics.is_empty());
            assert!(page.object_diagnostics.is_empty());
        }
    }
}

#[test]
fn a_later_object_paragraph_preserves_full_source_separator_context() {
    for page in preview_and_replay(&document(
        "\n\u{fffc}\nB",
        1,
        ObjectSpanLayoutOption::Inline,
        None,
        20.0,
    )) {
        let xml = roxmltree::Document::parse(&page.svg).unwrap();
        assert_eq!(tspan_text(&xml), "B");
        close(image_baseline(&xml), 127.001);
        close(baseline(&xml, "B"), 154.001);
        assert!(page.text_diagnostics.is_empty());
        assert!(page.object_diagnostics.is_empty());
    }
}

#[cfg(feature = "pdf")]
#[test]
fn object_font_metrics_keep_neighboring_text_selectable_in_pdf() {
    let fonts = sdocx::fonts::FontBook::default();
    let document = document(
        "A\u{fffc}B\nC",
        1,
        ObjectSpanLayoutOption::Inline,
        None,
        900.0,
    );
    let page = sdocx::render_page_svg(&document, 0, &Default::default()).unwrap();
    let bytes =
        sdocx::render_svg_pages_pdf(&[page], &sdocx::PdfOptions::new(fonts.database())).unwrap();
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    assert_eq!(pdf.extract_text(&[1]).unwrap().replace('\n', ""), "ABC");
}
