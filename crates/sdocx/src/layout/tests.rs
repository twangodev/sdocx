use super::body_text::{native_capture_window, section_char_range};
use super::layout_document;
use crate::model::text_index::TextIndex;
use crate::{
    BoundingBox, Document, DocumentMetadata, Page, PageElement, PageObjectContent, RichTextBox,
    RichTextObjectContent, RichTextParagraph, RichTextParagraphType, RichTextRun, RichTextSection,
    RichTextSpan, RichTextSpanType,
};

fn blank_page(index: usize) -> Page {
    Page {
        uuid: format!("page-{index}"),
        width: 1080,
        height: 1527,
        content_bbox: BoundingBox::default(),
        background_color: None,
        template: None,
        background: Default::default(),
        objects: Vec::new(),
    }
}

fn body_with_sections(text: &str, sections: &[(i32, i32)]) -> RichTextBox {
    RichTextBox {
        text_area_type: None,
        bbox: BoundingBox::default(),
        rotation_degrees: None,
        text: text.into(),
        color: None,
        highlight_color: None,
        underline: false,
        font_size: None,
        runs: Vec::new(),
        spans: Vec::new(),
        paragraphs: Vec::new(),
        object_spans: Vec::new(),
        text_sections: sections
            .iter()
            .map(|&(start_utf16, length_utf16)| RichTextSection {
                start_utf16,
                length_utf16,
            })
            .collect(),
        margins: None,
        gravity: None,
    }
}

fn capture_document(text: &str, sections: &[(i32, i32)]) -> Document {
    Document {
        pages: (0..sections.len().max(1)).map(blank_page).collect(),
        metadata: DocumentMetadata {
            page_mode: Some(0),
            note_text: Some(body_with_sections(text, sections)),
            ..Default::default()
        },
    }
}

fn capture(document: &Document, page: usize) -> Option<super::BodyTextCaptureWindow> {
    let index = TextIndex::new(&document.metadata.note_text.as_ref()?.text);
    native_capture_window(document, &index, page)
}

#[test]
fn saved_empty_bullet_body_keeps_its_inspection_owner() {
    let mut document = capture_document("", &[(0, 0)]);
    let body = document.metadata.note_text.as_mut().unwrap();
    body.paragraphs.push(RichTextParagraph {
        kind: RichTextParagraphType::Bullet,
        start_paragraph: 0,
        end_paragraph: 1,
        payload: [1_u32, 1, 0, 1]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect(),
    });

    let layout = layout_document(&document);
    let page = &layout.pages[0];
    let slice = page.body_text_slice().expect("empty bullet body owner");
    assert_eq!(slice.source_range, 0..0);
    let PageObjectContent::Element(PageElement::TextBox(text_box)) =
        &page.page.objects[slice.object_index].content
    else {
        panic!("inspection owner is a text box");
    };
    assert!(text_box.text.is_empty());
    assert_eq!(text_box.paragraphs.len(), 1);
    assert_eq!(
        text_box.paragraphs[0].bullet().unwrap().kind,
        crate::BulletType::Arrow
    );
    let body = document.metadata.note_text.as_mut().unwrap();
    let mut override_bullet = body.paragraphs[0].clone();
    override_bullet.payload[..4].copy_from_slice(&0_u32.to_le_bytes());
    body.paragraphs.push(override_bullet);
    assert!(
        layout_document(&document).pages[0]
            .body_text_slice()
            .is_none()
    );
}

#[test]
fn saved_empty_unbulleted_body_still_has_no_inspection_owner() {
    let document = capture_document("", &[(0, 0)]);
    let layout = layout_document(&document);
    assert!(layout.pages[0].body_text_slice().is_none());
}

#[test]
fn capture_groups_strict_overlaps_without_joining_equal_boundaries() {
    let overlap = capture_document("abcdefghij", &[(0, 5), (4, 4), (7, 3)]);
    let window = capture(&overlap, 2).unwrap();
    assert_eq!(window.first_page_index, 0);
    assert_eq!(window.requested_page_index, 2);
    assert_eq!(window.source_range, 0..10);

    let touching = capture_document("abcdefghij", &[(0, 4), (4, 3), (7, 3)]);
    let window = capture(&touching, 2).unwrap();
    assert_eq!(window.first_page_index, 2);
    assert_eq!(window.source_range, 7..10);
}

#[test]
fn capture_uses_requested_end_not_the_largest_overlapping_end() {
    let document = capture_document("abcdefghij", &[(0, 10), (4, 2)]);
    let window = capture(&document, 1).unwrap();
    assert_eq!(window.first_page_index, 0);
    assert_eq!(window.source_range, 0..6);
    let unsorted = capture_document("abcdefghij", &[(4, 4), (2, 4)]);
    assert!(capture(&unsorted, 1).is_none());
}

#[test]
fn capture_maps_utf16_boundaries_and_rejects_surrogate_interiors() {
    let document = capture_document("A😀BC\nD", &[(0, 4), (3, 4)]);
    let window = capture(&document, 1).unwrap();
    assert_eq!(window.source_range, 0..6);
    let layout = layout_document(&document);
    assert_eq!(
        layout.pages[1].body_text_slice().unwrap().source_range,
        2..6
    );

    for sections in [[(0, 4), (2, 5)], [(0, 2), (3, 4)], [(0, 4), (3, 5)]] {
        assert!(capture(&capture_document("A😀BC\nD", &sections), 1).is_none());
    }
}

#[test]
fn capture_keeps_measurement_lf_removal_separate_from_output_mapping() {
    let document = capture_document("a\nbc", &[(0, 1), (1, 3)]);
    let window = capture(&document, 1).unwrap();
    assert_eq!(window.saved_source_range, 1..4);
    assert_eq!(window.source_range, 2..4);
    assert_eq!(window.reported_source_start, 2);

    let final_lf = capture_document("a\n", &[(0, 1), (1, 1)]);
    let window = capture(&final_lf, 1).unwrap();
    assert_eq!(window.saved_source_range, 1..2);
    assert_eq!(window.source_range, 2..2);
    assert_eq!(window.reported_source_start, 1);

    let grouped = capture_document("a\nb\nc", &[(0, 3), (2, 3)]);
    assert_eq!(capture(&grouped, 1).unwrap().source_range, 0..5);

    let leading_lf = capture_document("\naB", &[(0, 0), (0, 3)]);
    let window = capture(&leading_lf, 1).unwrap();
    assert_eq!(window.source_range, 0..3);
    assert_eq!(window.reported_source_start, 0);
    let previous_nonempty = capture_document("\naB", &[(0, 1), (0, 0), (0, 3)]);
    let window = capture(&previous_nonempty, 2).unwrap();
    assert_eq!(window.source_range, 1..3);
    assert_eq!(window.saved_source_range, 0..3);
}

#[test]
fn capture_backs_up_bullet_paragraphs_without_requiring_a_bullet_payload() {
    let mut document = capture_document("abcde\nfghij", &[(0, 2), (2, 3), (5, 6)]);
    assert_eq!(capture(&document, 1).unwrap().first_page_index, 1);
    document
        .metadata
        .note_text
        .as_mut()
        .unwrap()
        .paragraphs
        .push(RichTextParagraph {
            kind: RichTextParagraphType::Bullet,
            start_paragraph: 0,
            end_paragraph: 1,
            payload: Vec::new(),
        });
    let window = capture(&document, 1).unwrap();
    assert_eq!(window.first_page_index, 0);
    assert_eq!(window.source_range, 0..5);
    assert_eq!(capture(&document, 2).unwrap().first_page_index, 2);
}

#[test]
fn body_metadata_requires_its_inspection_object_and_keeps_native_objects() {
    let mut document = capture_document("body", &[(0, 4)]);
    document.pages[0].objects.push(
        PageElement::Image {
            bbox: BoundingBox::default(),
            media_index: 9,
        }
        .into(),
    );
    let mut layout = layout_document(&document);
    let page = &mut layout.pages[0];
    assert_eq!(page.body_text_slice().unwrap().object_index, 0);
    assert!(matches!(
        page.page.objects[1].content,
        crate::PageObjectContent::Element(PageElement::Image { media_index: 9, .. })
    ));
    page.page.clear_strokes();
    assert!(page.body_text_slice().is_some());
    page.page.objects.clear();
    assert!(page.body_text_slice().is_none());
}

#[test]
fn body_capture_rejects_replaced_reordered_or_cleared_inspection_content() {
    let mut document = capture_document("body", &[(0, 4)]);
    let mut native = document.metadata.note_text.as_ref().unwrap().clone();
    native.text = "native".into();
    document.pages[0]
        .objects
        .push(PageElement::TextBox(native).into());
    let page = layout_document(&document).pages.remove(0);
    assert!(page.body_text_capture(&document).is_some());

    let mut reordered = page.clone();
    reordered.page.objects.swap(0, 1);
    assert!(reordered.body_text_capture(&document).is_none());
    let mut cleared = page.clone();
    cleared.page.objects.clear();
    assert!(cleared.body_text_capture(&document).is_none());
    let mut changed = page.clone();
    let PageObjectContent::Element(PageElement::TextBox(body)) =
        &mut changed.page.objects[0].content
    else {
        unreachable!()
    };
    body.font_size = Some(37.0);
    assert!(changed.body_text_capture(&document).is_none());
    let mut stored = page.clone();
    stored.page.objects[0].source_offset = Some(42);
    assert!(stored.body_text_capture(&document).is_none());
    let mut top = page.clone();
    top.page.objects[0].render_layer = crate::ObjectRenderLayer::Top;
    assert!(top.body_text_capture(&document).is_none());
}

#[test]
fn positive_body_source_bounds_preserve_capture_and_reflow_ownership() {
    let bounds = BoundingBox {
        x_min: 0.0,
        y_min: 0.0,
        x_max: 240.0,
        y_max: 600.0,
    };
    for sections in [Vec::new(), vec![(0, 6)]] {
        let mut document = capture_document("AV abc", &sections);
        document.pages[0].width = 240;
        document.pages[0].height = 600;
        let source = document.metadata.note_text.as_mut().unwrap();
        source.bbox = bounds;
        let original = source.clone();
        let page = layout_document(&document).pages.remove(0);
        let is_reflow = sections.is_empty();
        let owned = if is_reflow {
            page.body_text_reflow(&document)
        } else {
            page.body_text_capture(&document)
        }
        .unwrap();
        assert_eq!(owned.bbox, bounds);
        assert_eq!(owned.text, original.text);
        for coordinate in 0..4 {
            let mut altered = page.clone();
            let PageObjectContent::Element(PageElement::TextBox(inspection)) =
                &mut altered.page.objects[0].content
            else {
                unreachable!()
            };
            match coordinate {
                0 => inspection.bbox.x_min += 1.0,
                1 => inspection.bbox.y_min += 1.0,
                2 => inspection.bbox.x_max += 1.0,
                3 => inspection.bbox.y_max += 1.0,
                _ => unreachable!(),
            }
            assert!(altered.body_text_capture(&document).is_none());
            assert!(altered.body_text_reflow(&document).is_none());
        }
        assert_eq!(document.metadata.note_text.as_ref().unwrap(), &original);
    }
}

#[test]
fn parsed_positive_body_bounds_keep_the_authoritative_inspection_bridge() {
    let document = crate::parse_bytes(include_bytes!(
        "../../tests/fixtures/native_body_table.sdocx"
    ))
    .unwrap();
    let source = document.metadata.note_text.as_ref().unwrap();
    assert_eq!(
        source.bbox,
        BoundingBox {
            x_min: 0.0,
            y_min: 0.0,
            x_max: 240.0,
            y_max: 600.0,
        }
    );
    let original = source.clone();
    let page = layout_document(&document).pages.remove(0);
    let body = page.body_text_reflow(&document).unwrap();
    assert_eq!(body, original);
    let mut altered = page;
    let PageObjectContent::Element(PageElement::TextBox(inspection)) =
        &mut altered.page.objects[0].content
    else {
        unreachable!()
    };
    inspection.bbox = BoundingBox::default();
    assert!(altered.body_text_reflow(&document).is_none());
    assert_eq!(document.metadata.note_text.as_ref().unwrap(), &original);
}

#[test]
fn body_capture_rejects_source_and_window_changes() {
    let mut document = capture_document("a😀bc", &[(0, 5)]);
    let page = layout_document(&document).pages.remove(0);
    let mut bad_range = page.clone();
    bad_range.body_text.as_mut().unwrap().source_range = 0..usize::MAX;
    assert!(bad_range.body_text_capture(&document).is_none());
    let mut bad_window = page.clone();
    bad_window
        .body_text
        .as_mut()
        .unwrap()
        .capture_window
        .as_mut()
        .unwrap()
        .first_page_index = 1;
    assert!(bad_window.body_text_capture(&document).is_none());
    let mut wrong_page = page.clone();
    wrong_page.source_page_index = 1;
    assert!(wrong_page.body_text_capture(&document).is_none());
    document.metadata.note_text.as_mut().unwrap().font_size = Some(23.0);
    assert!(page.body_text_capture(&document).is_none());
    document.metadata.note_text.as_mut().unwrap().font_size = None;
    document.metadata.note_text.as_mut().unwrap().text = "z😀bc".into();
    assert!(page.body_text_capture(&document).is_none());
}

fn add_capture_object(document: &mut Document) {
    document
        .metadata
        .note_text
        .as_mut()
        .unwrap()
        .object_spans
        .push(crate::RichTextObjectSpan {
            object_type: crate::ObjectType::CodeBlock,
            object_data: Vec::new(),
            content: Some(RichTextObjectContent::CodeBlock(Box::new(
                crate::RichTextCodeBlock {
                    bbox: BoundingBox {
                        x_min: 10.0,
                        y_min: 205.0,
                        x_max: 100.0,
                        y_max: 235.0,
                    },
                    rotation_degrees: None,
                    title: None,
                    body: None,
                },
            ))),
            text_index_utf16: 2,
            layout_option: crate::ObjectSpanLayoutOption::Block,
            layout_constraint: crate::ObjectSpanLayoutConstraint::OverPages,
        });
}

#[test]
fn source_identity_preserves_nested_nan_payloads_and_accepts_signed_zero() {
    let mut document = capture_document("ab\u{fffc}cd", &[]);
    add_capture_object(&mut document);
    let body = document.metadata.note_text.as_mut().unwrap();
    let mut nested = body.clone();
    nested.object_spans.clear();
    nested.font_size = Some(f32::from_bits(0x7fc0_0011));
    nested.bbox.x_min = f64::from_bits(0x7ff8_0000_0000_0011);
    nested.bbox.y_min = -0.0;
    let Some(RichTextObjectContent::CodeBlock(code)) = body.object_spans[0].content.as_mut() else {
        unreachable!()
    };
    code.body = Some(nested);
    let snapshot = super::SourceSnapshot::capture(body);
    let mut edited = body.clone();
    let Some(RichTextObjectContent::CodeBlock(code)) = edited.object_spans[0].content.as_mut()
    else {
        unreachable!()
    };
    let nested = code.body.as_mut().unwrap();
    nested.bbox.y_min = 0.0;
    assert!(
        snapshot.matches(&edited),
        "signed zero must not invalidate a cloned NaN source"
    );
    let Some(RichTextObjectContent::CodeBlock(code)) = edited.object_spans[0].content.as_mut()
    else {
        unreachable!()
    };
    code.body.as_mut().unwrap().font_size = Some(f32::from_bits(0x7fc0_0012));
    assert!(
        !snapshot.matches(&edited),
        "different f32 NaN payloads must invalidate source ownership"
    );
    let Some(RichTextObjectContent::CodeBlock(code)) = edited.object_spans[0].content.as_mut()
    else {
        unreachable!()
    };
    code.body.as_mut().unwrap().font_size = Some(f32::from_bits(0x7fc0_0011));
    code.body.as_mut().unwrap().bbox.x_min = f64::from_bits(0x7ff8_0000_0000_0012);
    assert!(
        !snapshot.matches(&edited),
        "different f64 NaN payloads must invalidate source ownership"
    );
}

fn code_top(text: &RichTextBox) -> f64 {
    let Some(RichTextObjectContent::CodeBlock(code)) = text.object_spans[0].content.as_ref() else {
        unreachable!()
    };
    code.bbox.y_min
}

#[test]
fn capture_rebuilds_group_objects_from_source_and_preserves_debugger_clones() {
    let mut document = capture_document("ab\u{fffc}cd", &[(0, 3), (2, 3)]);
    add_capture_object(&mut document);
    document.pages[1].objects.push(
        crate::Stroke {
            rendering: None,
            bbox: BoundingBox::default(),
            points: Vec::new(),
            pressures: Vec::new(),
            timestamps: Vec::new(),
            tilts: Vec::new(),
            orientations: Vec::new(),
            color: None,
            pen_width: 1.0,
        }
        .into(),
    );
    let layout = layout_document(&document);
    let mut preview = layout.pages[1].clone();
    let PageObjectContent::Element(PageElement::TextBox(inspection)) =
        &preview.page.objects[0].content
    else {
        unreachable!()
    };
    assert_eq!(code_top(inspection), 205.0 - 1527.0);
    assert_eq!(preview.page.strokes().count(), 1);
    preview.page.clear_strokes();
    assert_eq!(preview.page.strokes().count(), 0);
    let capture = preview.body_text_capture(&document).unwrap();
    assert_eq!(capture.text, "ab\u{fffc}cd");
    assert_eq!(capture.object_spans[0].text_index_utf16, 2);
    assert_eq!(code_top(&capture), 205.0);
    let PageObjectContent::Element(PageElement::TextBox(inspection)) =
        &mut preview.page.objects[0].content
    else {
        unreachable!()
    };
    let Some(RichTextObjectContent::CodeBlock(code)) = inspection.object_spans[0].content.as_mut()
    else {
        unreachable!()
    };
    code.bbox.y_min += 1.0;
    assert!(preview.body_text_capture(&document).is_none());
}

#[test]
fn capture_translates_only_objects_anchored_before_its_first_page_once() {
    let mut document = capture_document("ab\u{fffc}cd", &[(0, 5), (2, 0), (2, 3)]);
    add_capture_object(&mut document);
    let page = layout_document(&document).pages.remove(2);
    let capture = page.body_text_capture(&document).unwrap();
    assert_eq!(capture.object_spans[0].text_index_utf16, 0);
    assert_eq!(code_top(&capture), 205.0 - 3054.0);
    assert_eq!(
        code_top(document.metadata.note_text.as_ref().unwrap()),
        205.0
    );
    assert_eq!(
        code_top(&page.body_text_capture(&document).unwrap()),
        205.0 - 3054.0
    );
}

#[test]
fn capture_does_not_promote_balanced_inspection_ranges_to_native_sections() {
    let document = capture_document("body", &[]);
    let layout = layout_document(&document);
    let body = layout.pages[0].body_text_slice().unwrap();
    assert_eq!(body.source_range, 0..4);
    assert!(body.capture_window.is_none());
    for mode in [None, Some(1), Some(99)] {
        let mut document = capture_document("body", &[(0, 4)]);
        document.metadata.page_mode = mode;
        assert!(capture(&document, 0).is_none());
    }
}

#[test]
fn native_exhausted_page_sentinel_preserves_preceding_saved_capture() {
    let document = capture_document("abcdef", &[(0, 6), (6, 0), (-1, 0)]);
    let layout = layout_document(&document);
    assert_eq!(layout.pages.len(), 3);
    let first = &layout.pages[0];
    let body = first.body_text_slice().unwrap();
    assert_eq!(body.source_range, 0..6);
    assert!(body.reflow.is_none());
    assert!(body.capture_window.is_some());
    assert_eq!(first.body_text_capture(&document).unwrap().text, "abcdef");
    for page in &layout.pages[1..] {
        assert!(page.body_text_slice().is_none());
        assert!(page.page.objects.is_empty());
    }
    assert_eq!(
        document.metadata.note_text.as_ref().unwrap().text_sections[2],
        RichTextSection {
            start_utf16: -1,
            length_utf16: 0,
        }
    );
}

#[test]
fn malformed_negative_saved_sections_still_require_full_source_reflow() {
    for section in [(-1, 1), (-2, 0), (0, -1)] {
        let document = capture_document("abcdef", &[(0, 6), (6, 0), section]);
        let layout = layout_document(&document);
        for page in &layout.pages {
            let body = page.body_text_slice().unwrap();
            assert!(body.capture_window.is_none());
            assert!(body.reflow.is_some());
            assert_eq!(page.body_text_reflow(&document).unwrap().text, "abcdef");
        }
    }
}

#[test]
fn saved_sections_after_absent_pages_do_not_bypass_capture_validation() {
    for sections in [[(-1, 0), (0, 6), (6, 0)], [(0, 3), (-1, 0), (3, 3)]] {
        let document = capture_document("abcdef", &sections);
        let layout = layout_document(&document);
        for page in &layout.pages {
            let body = page.body_text_slice().unwrap();
            assert!(body.capture_window.is_none());
            assert!(body.reflow.is_some());
        }
    }
}

fn reflow_document() -> Document {
    let mut document = capture_document(&"a".repeat(300), &[]);
    document.pages = (0..2).map(blank_page).collect();
    document.pages[1].objects.push(
        PageElement::Image {
            bbox: BoundingBox::default(),
            media_index: 9,
        }
        .into(),
    );
    document
}

#[test]
fn reflow_returns_full_source_for_nonempty_and_empty_inspection_pages() {
    let document = reflow_document();
    let layout = layout_document(&document);
    for (page_index, page) in layout.pages.iter().enumerate() {
        let metadata = page.body_text_slice().unwrap();
        let reflow = metadata.reflow.as_ref().unwrap();
        assert_eq!(reflow.source_range, 0..300);
        assert_eq!(reflow.first_page_index, 0);
        assert_eq!(reflow.requested_page_index, page_index);
        assert!(metadata.capture_window.is_none());
        assert!(page.body_text_capture(&document).is_none());
        assert_eq!(
            page.body_text_reflow(&document).as_ref(),
            document.metadata.note_text.as_ref()
        );
    }
    assert_eq!(
        layout.pages[0].body_text_slice().unwrap().source_range,
        0..300
    );
    assert_eq!(
        layout.pages[1].body_text_slice().unwrap().source_range,
        300..300
    );
    let first = layout.pages[0]
        .body_text
        .as_ref()
        .unwrap()
        .reflow
        .as_ref()
        .unwrap();
    let second = layout.pages[1]
        .body_text
        .as_ref()
        .unwrap()
        .reflow
        .as_ref()
        .unwrap();
    assert!(std::sync::Arc::ptr_eq(
        first.source_snapshot.as_ref().unwrap(),
        second.source_snapshot.as_ref().unwrap()
    ));
}

#[test]
fn mode1_empty_saved_section_reflow_preserves_full_body_image() {
    let mut document = capture_document("before\u{fffc}after", &[(0, 0)]);
    document.metadata.page_mode = Some(1);
    document
        .metadata
        .note_text
        .as_mut()
        .unwrap()
        .object_spans
        .push(crate::RichTextObjectSpan {
            object_type: crate::ObjectType::Image,
            object_data: Vec::new(),
            content: Some(RichTextObjectContent::Image(Box::new(crate::PlacedImage {
                bbox: BoundingBox {
                    x_min: 10.0,
                    y_min: 20.0,
                    x_max: 40.0,
                    y_max: 60.0,
                },
                rotation_degrees: None,
                media_id: None,
                media_index: Some(7),
                crop_rect: None,
                original_bbox: None,
                border_media_id: None,
                original_media_id: None,
                nine_patch: None,
                fill_effect_transparency: 0.0,
            }))),
            text_index_utf16: 6,
            layout_option: crate::ObjectSpanLayoutOption::Inline,
            layout_constraint: crate::ObjectSpanLayoutConstraint::Normal,
        });
    let source = document.metadata.note_text.as_ref().unwrap().clone();

    let page = layout_document(&document).pages.remove(0);
    let inspection = page.body_text_slice().unwrap();
    assert_eq!(
        inspection.source_range,
        0..TextIndex::new(&source.text).len()
    );
    assert!(inspection.reflow.is_some());
    assert!(page.body_text_capture(&document).is_none());

    let full = page.body_text_reflow(&document).unwrap();
    assert_eq!(full, source);
    assert_eq!(full.object_spans.len(), 1);
    assert_eq!(full.object_spans[0].text_index_utf16, 6);
    let Some(RichTextObjectContent::Image(image)) = full.object_spans[0].content.as_ref() else {
        panic!("full body image object should survive reflow");
    };
    assert_eq!(image.media_index, Some(7));

    let mut removed_inspection = page.clone();
    removed_inspection.page.objects.clear();
    assert!(removed_inspection.body_text_reflow(&document).is_none());
}

#[test]
fn unknown_mode_keeps_blank_physical_pages_for_unsectioned_reflow() {
    let mut document = capture_document(&"a".repeat(300), &[]);
    document.metadata.page_mode = None;
    document.pages = (0..2).map(blank_page).collect();
    let layout = layout_document(&document);
    assert_eq!(layout.pages.len(), 2);
    assert!(!layout.omitted_trailing_blank_page);
    assert_eq!(layout.pages[1].source_page_index, 1);
    assert!(
        layout.pages[1]
            .body_text_slice()
            .unwrap()
            .source_range
            .is_empty()
    );
    for page in &layout.pages {
        assert_eq!(page.body_text_reflow(&document).unwrap().text.len(), 300);
    }
}

#[test]
fn reflow_rejects_removed_reordered_and_edited_empty_inspection_nodes() {
    let document = reflow_document();
    let page = layout_document(&document).pages.remove(1);
    let mut changed = page.clone();
    changed.page.objects.clear();
    assert!(changed.body_text_reflow(&document).is_none());
    let mut changed = page.clone();
    changed.page.objects.swap(0, 1);
    assert!(changed.body_text_reflow(&document).is_none());
    let mut changed = page.clone();
    let PageObjectContent::Element(PageElement::TextBox(inspection)) =
        &mut changed.page.objects[0].content
    else {
        unreachable!()
    };
    inspection.font_size = Some(39.0);
    assert!(changed.body_text_reflow(&document).is_none());
    let mut changed = page.clone();
    changed.page.objects[0].source_offset = Some(1);
    assert!(changed.body_text_reflow(&document).is_none());
    let mut changed = page.clone();
    changed.page.objects[0].render_layer = crate::ObjectRenderLayer::Top;
    assert!(changed.body_text_reflow(&document).is_none());
    let mut preview = page.clone();
    preview.page.clear_strokes();
    assert!(preview.body_text_reflow(&document).is_some());
}

#[test]
fn reflow_rejects_changes_outside_the_empty_inspection_slice() {
    let mut document = reflow_document();
    let page = layout_document(&document).pages.remove(1);
    document
        .metadata
        .note_text
        .as_mut()
        .unwrap()
        .runs
        .push(RichTextRun {
            start: 0,
            end: 1,
            bold: true,
            italic: false,
        });
    assert!(page.body_text_reflow(&document).is_none());
    document.metadata.note_text.as_mut().unwrap().runs.clear();
    document
        .metadata
        .note_text
        .as_mut()
        .unwrap()
        .text
        .replace_range(..1, "z");
    assert!(page.body_text_reflow(&document).is_none());
}

#[test]
fn reflow_rejects_stale_bounds_and_native_section_replacement() {
    let mut document = reflow_document();
    let page = layout_document(&document).pages.remove(1);
    let mut changed = page.clone();
    changed
        .body_text
        .as_mut()
        .unwrap()
        .reflow
        .as_mut()
        .unwrap()
        .source_range = 0..usize::MAX;
    assert!(changed.body_text_reflow(&document).is_none());
    let mut changed = page.clone();
    changed
        .body_text
        .as_mut()
        .unwrap()
        .reflow
        .as_mut()
        .unwrap()
        .requested_page_index = 0;
    assert!(changed.body_text_reflow(&document).is_none());
    let mut changed = page.clone();
    changed.body_text.as_mut().unwrap().source_range = 0..0;
    assert!(changed.body_text_reflow(&document).is_none());
    document.metadata.note_text.as_mut().unwrap().text_sections = vec![
        RichTextSection {
            start_utf16: 0,
            length_utf16: 150,
        },
        RichTextSection {
            start_utf16: 150,
            length_utf16: 150,
        },
    ];
    assert!(page.body_text_reflow(&document).is_none());
}

#[test]
fn reflow_handles_invalid_saved_sections_without_slicing_surrogate_pairs() {
    for sections in [
        vec![(0, 2), (2, 2)],
        vec![(3, 1), (0, 3)],
        vec![(0, 0), (0, 0)],
    ] {
        let mut document = capture_document("A😀B", &sections);
        document.pages[1].objects.push(
            PageElement::Image {
                bbox: BoundingBox::default(),
                media_index: 9,
            }
            .into(),
        );
        let layout = layout_document(&document);
        for page in &layout.pages {
            assert_eq!(page.body_text_reflow(&document).unwrap().text, "A😀B");
            assert_eq!(
                page.body_text_slice()
                    .unwrap()
                    .reflow
                    .as_ref()
                    .unwrap()
                    .source_range,
                0..3
            );
            assert!(page.body_text_capture(&document).is_none());
        }
    }
}

#[cfg(feature = "serde")]
#[test]
fn serialized_reflow_metadata_requires_rebuilt_source_identity() {
    let document = reflow_document();
    let layout = layout_document(&document);
    let serialized = serde_json::to_value(&layout).unwrap();
    assert!(
        serialized["pages"][0]["body_text"]["reflow"]
            .get("source_snapshot")
            .is_none()
    );
    let decoded: super::LayoutDocument = serde_json::from_value(serialized).unwrap();
    for page in &decoded.pages {
        assert!(page.body_text_reflow(&document).is_none());
    }
}

#[cfg(feature = "serde")]
#[test]
fn layout_pages_deserialize_without_new_body_metadata() {
    let document = capture_document("body", &[(0, 4)]);
    let mut serialized = serde_json::to_value(layout_document(&document)).unwrap();
    serialized["pages"][0]
        .as_object_mut()
        .unwrap()
        .remove("body_text");
    let layout: super::LayoutDocument = serde_json::from_value(serialized).unwrap();
    assert!(layout.pages[0].body_text_slice().is_none());
    assert_eq!(layout.pages[0].page.elements().count(), 1);
}

#[test]
fn list_mode_omits_only_the_trailing_compatibility_record() {
    let template = crate::PageTemplate {
        id: 7,
        source: crate::PageTemplateSource::BuiltIn,
    };
    let mut document = Document {
        pages: (0..3).map(blank_page).collect(),
        metadata: DocumentMetadata {
            page_mode: Some(0),
            flow_dimensions: Some((1080, 3 * 1527 + 2 * 41)),
            flow_page_padding: Some((0, 41)),
            ..Default::default()
        },
    };
    for page in &mut document.pages {
        page.template = Some(template);
    }
    // Empty body text does not prevent list-mode compatibility handling;
    // the two intentionally blank/template-only pages remain visible.
    let layout = layout_document(&document);
    assert_eq!(layout.pages.len(), 2);
    assert_eq!(document.pages.len(), 3);
    assert!(layout.omitted_trailing_blank_page);
    assert_eq!(layout.pages[1].source_page_index, 1);
    assert_eq!(layout.pages[1].page.template, Some(template));
    for mode in [None, Some(1), Some(99)] {
        document.metadata.page_mode = mode;
        assert_eq!(layout_document(&document).pages.len(), 3);
    }
    document.metadata.page_mode = Some(0);
    document.pages[2].template = None;
    assert_eq!(layout_document(&document).pages.len(), 3);
    document.pages[2].template = Some(template);
    document.metadata.flow_dimensions = Some((1080, 1527));
    assert_eq!(layout_document(&document).pages.len(), 3);
    document.pages.truncate(1);
    assert_eq!(layout_document(&document).pages.len(), 1);
}

#[test]
fn list_mode_recognizes_the_default_blank_sheet_after_pdf_paper() {
    let mut imported = blank_page(0);
    imported.height = 834;
    imported.background.pdf_paper = Some(vec![crate::PdfPaperRecord {
        media_id: 3,
        page_index: 9,
        rectangle: crate::PdfPaperRectangle::Integer([0, 0, 1080, 834]),
    }]);
    let mut last = blank_page(1);
    last.background.image_mode = Some(2);
    last.background.width = Some(1080);
    let document = Document {
        pages: vec![imported, last],
        metadata: DocumentMetadata {
            page_mode: Some(0),
            default_page_dimensions: Some((1080, 1527)),
            flow_dimensions: Some((1080, 834 + 24 + 1527)),
            flow_page_padding: Some((0, 24)),
            ..Default::default()
        },
    };
    let layout = layout_document(&document);
    assert!(layout.omitted_trailing_blank_page);
    assert_eq!(layout.stored_page_count, 2);
    assert_eq!(layout.pages.len(), 1);
    assert_eq!(layout.pages[0].page.height, 834);

    let keeps_both = |mutated: &Document| assert_eq!(layout_document(mutated).pages.len(), 2);
    let mut annotated = document.clone();
    annotated.pages[1].objects.push(
        PageElement::Image {
            bbox: BoundingBox::default(),
            media_index: 1,
        }
        .into(),
    );
    keeps_both(&annotated);
    let mut typed = document.clone();
    typed.metadata.note_text = Some(body_with_sections("last", &[(0, 0), (0, 4)]));
    keeps_both(&typed);
    let mut empty = document.clone();
    empty.metadata.note_text = Some(body_with_sections("", &[(-1, 1), (0, 0)]));
    assert!(layout_document(&empty).omitted_trailing_blank_page);
    let mut different_paper = document.clone();
    different_paper.pages[1].background.image_id = Some(7);
    keeps_both(&different_paper);
    let mut incomplete = document.clone();
    incomplete.metadata.flow_dimensions = Some((1080, 834));
    keeps_both(&incomplete);
    let mut wrong_size = document.clone();
    wrong_size.metadata.default_page_dimensions = Some((1080, 834));
    keeps_both(&wrong_size);
    let mut partial_pdf = document;
    partial_pdf.pages[0].background.pdf_paper.as_mut().unwrap()[0].rectangle =
        crate::PdfPaperRectangle::Integer([0, 0, 1080, 800]);
    keeps_both(&partial_pdf);
}

#[test]
fn list_mode_omits_default_pdf_tail_with_blank_lines_on_the_imported_sheets() {
    let mut document = capture_document(&"\n".repeat(17), &[(0, 17), (17, 0)]);
    let body = document.metadata.note_text.as_mut().unwrap();
    body.paragraphs = (0..18)
        .map(|index| RichTextParagraph {
            kind: RichTextParagraphType::ParsingState,
            start_paragraph: index,
            end_paragraph: index + 1,
            payload: vec![0; 8],
        })
        .collect();
    for (index, page) in document.pages.iter_mut().enumerate() {
        page.height = 1397;
        page.background.pdf_paper = Some(vec![crate::PdfPaperRecord {
            media_id: 0,
            page_index: index as i32,
            rectangle: crate::PdfPaperRectangle::Integer([0, 0, 1080, 1397]),
        }]);
    }
    let mut tail = blank_page(2);
    tail.background.image_mode = Some(2);
    tail.background.width = Some(1080);
    document.pages.push(tail);
    document.metadata.default_page_dimensions = Some((1080, 1527));
    document.metadata.flow_dimensions = Some((1080, 4369));
    document.metadata.flow_page_padding = Some((0, 24));

    let layout = layout_document(&document);
    assert!(layout.omitted_trailing_blank_page);
    assert_eq!(layout.stored_page_count, 3);
    assert_eq!(layout.pages.len(), 2);
    assert_eq!(
        layout.pages[0].body_text_capture(&document).unwrap().text,
        "\n".repeat(17)
    );
    assert!(layout.pages[1].body_text_slice().is_none());

    let keeps_tail = |body: RichTextBox| {
        let mut changed = document.clone();
        changed.metadata.note_text = Some(body);
        assert_eq!(layout_document(&changed).pages.len(), 3);
    };
    let original = document.metadata.note_text.as_ref().unwrap();
    let mut typed = original.clone();
    typed.text.replace_range(..1, "x");
    keeps_tail(typed);
    let mut bullet = original.clone();
    bullet.paragraphs[0].kind = RichTextParagraphType::Bullet;
    bullet.paragraphs[0].payload = [1_u32, 1, 0, 1]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    keeps_tail(bullet);
    let mut gap = original.clone();
    gap.text_sections[0].length_utf16 = 16;
    keeps_tail(gap);
    let mut assigned_tail = original.clone();
    assigned_tail.text_sections.push(RichTextSection {
        start_utf16: 17,
        length_utf16: 0,
    });
    keeps_tail(assigned_tail);
    let mut embedded = document;
    add_capture_object(&mut embedded);
    assert_eq!(layout_document(&embedded).pages.len(), 3);
}

#[test]
fn list_mode_keeps_a_final_page_with_decoded_content() {
    let mut document = Document {
        pages: (0..2).map(blank_page).collect(),
        metadata: DocumentMetadata {
            page_mode: Some(0),
            flow_dimensions: Some((1080, 3054)),
            flow_page_padding: Some((0, 0)),
            ..Default::default()
        },
    };
    document.pages[1].objects.push(
        PageElement::Image {
            bbox: BoundingBox::default(),
            media_index: 0,
        }
        .into(),
    );
    assert_eq!(layout_document(&document).pages.len(), 2);
}

#[test]
fn keeps_ambiguous_storage_pages_with_unsectioned_flow() {
    let text = "one\ntwo 😀\nthree\nfour\nfive\n";
    let body = RichTextBox {
        runs: vec![RichTextRun {
            start: 4,
            end: 9,
            bold: true,
            italic: false,
        }],
        spans: vec![RichTextSpan {
            kind: RichTextSpanType::Bold,
            start_utf16: 4,
            end_utf16: 10,
            interval_type: crate::SpanIntervalType::from(0),
            payload: 1_u16.to_le_bytes().to_vec(),
        }],
        ..body_with_sections(text, &[])
    };
    let document = Document {
        pages: (0..6).map(blank_page).collect(),
        metadata: DocumentMetadata {
            note_text: Some(body),
            ..DocumentMetadata::default()
        },
    };

    let layout = layout_document(&document);

    assert_eq!(layout.stored_page_count, 6);
    assert!(!layout.omitted_trailing_blank_page);
    assert_eq!(layout.pages.len(), 6);
    let reconstructed = layout
        .pages
        .iter()
        .filter_map(|page| page.page.elements().last())
        .map(|element| match element {
            PageElement::TextBox(text) => text.text.as_str(),
            _ => "",
        })
        .collect::<String>();
    assert_eq!(reconstructed, text);
}

#[test]
fn uses_stored_text_sections_instead_of_balancing_content() {
    let text = "short\nthis page is intentionally much longer\nlast\n";
    let first_end = "short\n".encode_utf16().count() as i32;
    let second_end = "short\nthis page is intentionally much longer\n"
        .encode_utf16()
        .count() as i32;
    let mut body = body_with_sections(
        text,
        &[
            (0, first_end),
            (first_end, second_end - first_end),
            (second_end, text.encode_utf16().count() as i32 - second_end),
        ],
    );
    body.spans.push(RichTextSpan {
        kind: RichTextSpanType::Bold,
        start_utf16: first_end as u32,
        end_utf16: second_end as u32,
        interval_type: crate::SpanIntervalType::from(0),
        payload: 1_u16.to_le_bytes().to_vec(),
    });
    let document = Document {
        pages: (0..4).map(blank_page).collect(),
        metadata: DocumentMetadata {
            note_text: Some(body),
            page_mode: Some(0),
            flow_dimensions: Some((1080, 4 * 1527)),
            flow_page_padding: Some((0, 0)),
            ..DocumentMetadata::default()
        },
    };

    let layout = layout_document(&document);
    let page_text = layout
        .pages
        .iter()
        .map(|page| match page.page.elements().next().unwrap() {
            PageElement::TextBox(text) => text.text.as_str(),
            _ => unreachable!(),
        })
        .collect::<Vec<_>>();

    assert_eq!(
        page_text,
        vec![
            "short\n",
            "this page is intentionally much longer\n",
            "last\n"
        ]
    );
}

#[test]
fn continuation_sections_preserve_native_text_margins() {
    let text = "first\n\nsecond\n";
    let first_end = "first\n".encode_utf16().count() as i32;
    let overlapping_start = first_end - 1;
    let mut body = body_with_sections(
        text,
        &[
            (0, first_end),
            (
                overlapping_start,
                text.encode_utf16().count() as i32 - overlapping_start,
            ),
        ],
    );
    body.margins = Some([16.0, 10.0, 16.0, 10.0]);
    let document = Document {
        pages: (0..3).map(blank_page).collect(),
        metadata: DocumentMetadata {
            note_text: Some(body),
            page_mode: Some(0),
            flow_dimensions: Some((1080, 3 * 1527)),
            flow_page_padding: Some((0, 0)),
            ..DocumentMetadata::default()
        },
    };

    let layout = layout_document(&document);
    let PageElement::TextBox(first) = layout.pages[0].page.elements().next().unwrap() else {
        panic!("first page text")
    };
    let PageElement::TextBox(second) = layout.pages[1].page.elements().next().unwrap() else {
        panic!("second page text")
    };

    assert_eq!(first.text, "first\n");
    assert_eq!(second.text, "\nsecond\n");
    assert_eq!(first.margins.unwrap()[1], 10.0);
    assert_eq!(second.margins, first.margins);
}

fn crlf_body() -> RichTextBox {
    RichTextBox {
        runs: vec![RichTextRun {
            start: 5,
            end: 9,
            bold: true,
            italic: false,
        }],
        spans: vec![
            RichTextSpan {
                kind: RichTextSpanType::Bold,
                start_utf16: 5,
                end_utf16: 10,
                interval_type: crate::SpanIntervalType::from(0),
                payload: 1_u16.to_le_bytes().to_vec(),
            },
            RichTextSpan {
                kind: RichTextSpanType::Italic,
                start_utf16: 9,
                end_utf16: 13,
                interval_type: crate::SpanIntervalType::from(0),
                payload: 1_u16.to_le_bytes().to_vec(),
            },
        ],
        paragraphs: vec![
            RichTextParagraph {
                kind: RichTextParagraphType::Alignment,
                start_paragraph: 0,
                end_paragraph: 1,
                payload: 0_u32.to_le_bytes().to_vec(),
            },
            RichTextParagraph {
                kind: RichTextParagraphType::Alignment,
                start_paragraph: 1,
                end_paragraph: 2,
                payload: 1_u32.to_le_bytes().to_vec(),
            },
            RichTextParagraph {
                kind: RichTextParagraphType::Alignment,
                start_paragraph: 2,
                end_paragraph: 5,
                payload: 2_u32.to_le_bytes().to_vec(),
            },
        ],
        ..body_with_sections("one\r\n😀two\r\nlast", &[])
    }
}

#[test]
fn slices_inside_crlf_paragraphs_rebase_unicode_styles_once() {
    let mut body = crlf_body();
    body.runs.push(RichTextRun {
        start: 0,
        end: 16,
        bold: false,
        italic: true,
    });
    body.spans.push(RichTextSpan {
        kind: RichTextSpanType::FontSize,
        start_utf16: 6,
        end_utf16: 14,
        interval_type: crate::SpanIntervalType::from(0),
        payload: 72_f32.to_le_bytes().to_vec(),
    });
    let emoji = body.slice_chars(5..9).unwrap();
    assert_eq!(emoji.text, "😀two");
    assert_eq!(body.runs.len(), 2);
    assert_eq!(body.runs[1].end, 16);
    assert_eq!(emoji.runs.len(), 1);
    assert!(emoji.runs[0].bold);
    assert!(!emoji.runs[0].italic);
    assert_eq!(emoji.paragraphs.len(), 1);
    assert_eq!(emoji.paragraphs[0].payload, 2_u32.to_le_bytes());
    assert_eq!(
        (
            emoji.paragraphs[0].start_paragraph,
            emoji.paragraphs[0].end_paragraph
        ),
        (0, 1)
    );
    let slice = body.slice_chars(7..11).unwrap();
    assert_eq!(body.spans.len(), 3);
    assert_eq!(slice.text, "wo\r\n");
    assert_eq!(slice.runs.len(), 1);
    assert_eq!((slice.runs[0].start, slice.runs[0].end), (0, 2));
    assert_eq!(
        slice
            .spans
            .iter()
            .map(|span| (span.start_utf16, span.end_utf16))
            .collect::<Vec<_>>(),
        [(0, 2), (1, 4)]
    );
    assert_eq!(slice.paragraphs.len(), 1);
    assert_eq!(
        (
            slice.paragraphs[0].start_paragraph,
            slice.paragraphs[0].end_paragraph
        ),
        (0, 3)
    );
    assert_eq!(slice.paragraphs[0].payload, 2_u32.to_le_bytes());
    assert_eq!(slice.text_sections[0].start_utf16, 0);
    assert_eq!(slice.text_sections[0].length_utf16, 4);
    let last = body.slice_chars(11..15).unwrap();
    assert_eq!(last.text, "last");
    assert_eq!(
        (
            last.paragraphs[0].start_paragraph,
            last.paragraphs[0].end_paragraph
        ),
        (0, 1)
    );
    assert_eq!(last.spans[0].kind, RichTextSpanType::Italic);
    assert_eq!((last.spans[0].start_utf16, last.spans[0].end_utf16), (0, 1));
}

#[test]
fn slices_accept_full_and_empty_boundaries_and_reject_invalid_ranges() {
    let body = crlf_body();
    let full = body.slice_chars(0..15).unwrap();
    assert_eq!(full.text, "one\r\n😀two\r\nlast");
    assert_eq!(full.text_sections[0].length_utf16, 16);
    assert_eq!(
        (full.spans[0].start_utf16, full.spans[0].end_utf16),
        (5, 10)
    );
    assert_eq!(
        (
            full.paragraphs[2].start_paragraph,
            full.paragraphs[2].end_paragraph
        ),
        (2, 5)
    );
    for range in [0..0, 7..7, 15..15] {
        let empty = body.slice_chars(range).unwrap();
        assert_eq!(empty.text, "");
        assert!(empty.spans.is_empty());
        assert!(empty.runs.is_empty());
        assert_eq!(empty.paragraphs.len(), 1);
        assert_eq!(
            (
                empty.paragraphs[0].start_paragraph,
                empty.paragraphs[0].end_paragraph
            ),
            (0, 1)
        );
        assert_eq!(empty.text_sections[0].length_utf16, 0);
    }
    assert!(
        body.slice_chars(std::ops::Range { start: 8, end: 7 })
            .is_none()
    );
    assert!(body.slice_chars(0..16).is_none());
    assert!(body.slice_chars(16..16).is_none());
    let index = TextIndex::new(&body.text);
    for (section, expected) in [
        (
            RichTextSection {
                start_utf16: 0,
                length_utf16: 16,
            },
            Some(0..15),
        ),
        (
            RichTextSection {
                start_utf16: 5,
                length_utf16: 2,
            },
            Some(5..6),
        ),
        (
            RichTextSection {
                start_utf16: 16,
                length_utf16: 0,
            },
            Some(15..15),
        ),
        (
            RichTextSection {
                start_utf16: 6,
                length_utf16: 1,
            },
            None,
        ),
        (
            RichTextSection {
                start_utf16: 5,
                length_utf16: 1,
            },
            None,
        ),
        (
            RichTextSection {
                start_utf16: 17,
                length_utf16: 0,
            },
            None,
        ),
        (
            RichTextSection {
                start_utf16: -1,
                length_utf16: 1,
            },
            None,
        ),
        (
            RichTextSection {
                start_utf16: 0,
                length_utf16: -1,
            },
            None,
        ),
    ] {
        assert_eq!(section_char_range(&index, section), expected);
    }
}
#[test]
fn empty_slices_keep_the_containing_native_paragraph_style() {
    let mut body = crlf_body();
    body.text = "ab\r\ncd\n".into();
    body.spans.clear();
    body.runs.clear();
    body.paragraphs = (0..4)
        .map(|ordinal| RichTextParagraph {
            kind: RichTextParagraphType::Alignment,
            start_paragraph: ordinal,
            end_paragraph: ordinal + 1,
            payload: ordinal.to_le_bytes().to_vec(),
        })
        .collect();
    for (offset, ordinal) in [(0, 0_u32), (1, 0), (3, 1), (5, 2), (7, 3)] {
        let slice = body.slice_chars(offset..offset).unwrap();
        assert_eq!(slice.text, "");
        assert_eq!(slice.paragraphs.len(), 1);
        assert_eq!(slice.paragraphs[0].payload, ordinal.to_le_bytes());
        assert_eq!(
            (
                slice.paragraphs[0].start_paragraph,
                slice.paragraphs[0].end_paragraph
            ),
            (0, 1)
        );
    }
}
