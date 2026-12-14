use crate::render::tests::{document, page_with_uncolored_stroke, theme_test_text};
use crate::render::{self, RenderOptions};
use crate::{
    BoundingBox, Document, MediaAsset, ObjectSpanLayoutConstraint, ObjectSpanLayoutOption,
    ObjectType, PageElement, PageObjectContent, PlacedImage, RichTextObjectContent,
    RichTextObjectSpan, RichTextSection, layout_document,
};
use std::rc::Rc;

// Measured Block Image cases only; this does not claim a generic native query adapter.
#[test]
fn continuous_body_block_image_lines_match_native_layout_cases() {
    // anchor, image height, page width, density, font delta, native top/bottom bits
    let cases = [
        (0, 100.0, 1080, 1, 0, [1092616192, 1122494185]),
        (1, 100.0, 1080, 1, 0, [1107545293, 1124787880]),
        (7, 100.0, 1080, 1, 0, [1126868582, 1133137133]),
        (1, 200.0, 1080, 1, 0, [1107545293, 1131341480]),
        (1, 681.36181640625, 1080, 1, 0, [1107545293, 1144262866]),
        (1, 1000.0, 1080, 1, 0, [1107545293, 1149361365]),
        // Native 36px / 48,30px maps to logical 17px / 16,10px at density 3, delta -5.
        (7, 681.36181640625, 1812, 3, -5, [1136204187, 1149568310]),
        (112, 681.36181640625, 1812, 3, -5, [1168837030, 1170258266]),
    ];

    for (anchor, image_height, width, density, delta, native_bits) in cases {
        let quiz = anchor == 112;
        let frame_width = if quiz { 1_080 } else { width };
        let page_height = 9_162;
        let flow_width = if quiz { 1_080 } else { width };
        let image_top = if quiz { 5_473.2021484375 } else { 100.0 };
        let mut body = theme_test_text();
        body.bbox = if quiz {
            BoundingBox::default()
        } else {
            BoundingBox {
                x_min: 0.0,
                y_min: 0.0,
                x_max: f64::from(width),
                y_max: f64::from(page_height),
            }
        };
        body.text = format!("{}\u{fffc}\n\n\n", "\n".repeat(anchor));
        body.font_size = Some(17.0);
        body.margins = Some([16.0, 10.0, 16.0, 10.0]);
        let left = 16.0 * density as f32;
        body.object_spans = vec![RichTextObjectSpan {
            object_type: ObjectType::Image,
            object_data: Vec::new(),
            content: Some(RichTextObjectContent::Image(Box::new(PlacedImage {
                bbox: BoundingBox {
                    x_min: f64::from(left),
                    y_min: image_top,
                    x_max: f64::from(left + 519.48206),
                    y_max: image_top + image_height,
                },
                rotation_degrees: None,
                media_id: Some(0),
                media_index: Some(0),
                crop_rect: None,
                original_bbox: None,
                border_media_id: None,
                original_media_id: None,
                nine_patch: None,
                fill_effect_transparency: 0.0,
            }))),
            text_index_utf16: anchor as i32,
            layout_option: ObjectSpanLayoutOption::Block,
            layout_constraint: ObjectSpanLayoutConstraint::Normal,
        }];

        let mut page = page_with_uncolored_stroke();
        page.width = frame_width;
        page.height = page_height;
        let mut document = document(page);
        document.metadata.page_mode = Some(1);
        document.metadata.default_page_dimensions = Some((360 * density, 1_527));
        document.metadata.flow_dimensions = Some((flow_width, 9_162));
        document.metadata.flow_page_padding = Some((0, 24));
        document.metadata.body_font_size_delta = Some(delta);
        document.metadata.note_text = Some(body);
        if quiz {
            document.metadata.media_assets = vec![MediaAsset {
                name: "0.png".to_owned(),
                archive_id: Some(0),
                mime_type: "image/png".to_owned(),
                data: include_bytes!("../../../tests/assets/crop-quadrants.png").to_vec(),
            }];
        }

        let layout = layout_document(&document);
        let fonts = render::fonts::FontBook::default();
        let mut cache = render::DocumentTextCache::default();
        let _ =
            cache.render_layout_page_svg(&document, &layout, 0, &RenderOptions::default(), &fonts);
        let plan = &cache
            .plans
            .first()
            .expect("continuous body plan prepared")
            .1;
        let source = &plan.text.text;
        let utf16 = source.encode_utf16().collect::<Vec<_>>();
        let to_utf16 = |i: usize| source.chars().take(i).map(char::len_utf16).sum::<usize>();
        assert_eq!(source.chars().nth(anchor), Some('\u{fffc}'));
        assert_eq!(plan.layout.lines.len(), anchor + 4);
        let (line_index, line) = plan
            .layout
            .lines
            .iter()
            .enumerate()
            .find(|(_, line)| line.line.source.start <= anchor && anchor < line.line.source.end)
            .expect("image marker belongs to an SDK line");
        assert_eq!(line_index, anchor);
        let image_range = to_utf16(line.line.source.start)..to_utf16(line.line.source.end);
        assert_eq!(image_range, anchor..anchor + 1);
        assert!(render::text::native_text_range_has_visible_content(
            &utf16,
            image_range,
            &[]
        ));
        assert_eq!(
            (line.top as f32).to_bits(),
            native_bits[0],
            "top at anchor {anchor}"
        );
        assert_eq!(
            (line.bottom as f32).to_bits(),
            native_bits[1],
            "bottom at anchor {anchor}"
        );

        let (top, bottom) = (
            f32::from_bits(native_bits[0]),
            f32::from_bits(native_bits[1]),
        );
        let visible = |a: f32, b: f32| {
            if a >= b {
                return false;
            }
            let selected = plan
                .layout
                .lines
                .iter()
                .filter(|line| line.top < f64::from(b) && line.bottom > f64::from(a))
                .collect::<Vec<_>>();
            let Some(first) = selected.first() else {
                return false;
            };
            let last = selected.last().unwrap();
            render::text::native_text_range_has_visible_content(
                &utf16,
                to_utf16(first.line.source.start)..to_utf16(last.line.source.end),
                &[],
            )
        };
        let mid = (top + bottom) * 0.5;
        for (a, b, expected) in [
            (top - 1.0, top, false),
            (top, top + 1.0, true),
            (top, bottom, true),
            (bottom - 1.0, bottom, true),
            (bottom, bottom + 1.0, false),
            (top, top, false),
            (mid, mid, false),
            (bottom, bottom, false),
        ] {
            assert_eq!(visible(a, b), expected, "band {a}..{b} at anchor {anchor}");
        }
        if quiz {
            assert!((line.baseline - 6_154.56884765625).abs() < 0.001);
            for (a, b, expected) in [
                (5_424.60595703125_f64, 5_473.2060546875_f64, false),
                (5_473.2060546875, 5_474.2060546875, true),
                (6_065.0, 6_066.0, true),
                (6_154.0, 6_155.0, true),
                (6_166.1689453125, 6_167.1689453125, true),
                (6_167.1689453125, 6_168.1689453125, false),
            ] {
                assert_eq!(visible(a as f32, b as f32), expected, "quiz band {a}..{b}");
            }

            let cached_plan = Rc::clone(&cache.plans[0].1);
            let snapshot = cache
                .continuous_body_query_snapshot(
                    &document,
                    &layout.pages[0],
                    &RenderOptions::default(),
                    &fonts,
                )
                .expect("bounded LF-plus-resolved-image body query snapshot");
            assert!(Rc::ptr_eq(&cached_plan, &cache.plans[0].1));
            let first_line = snapshot.line_rect(0).unwrap();
            assert_eq!(first_line[0].to_bits(), 0.0_f32.to_bits());
            assert_eq!(first_line[2].to_bits(), 0.0_f32.to_bits());
            let image_line = snapshot.line_rect(112).unwrap();
            assert_eq!(image_line[0].to_bits(), 48.0_f32.to_bits());
            assert_eq!(image_line[1].to_bits(), native_bits[0]);
            assert_eq!(
                image_line[2].to_bits(),
                f32::from_bits(0x440ddeda).to_bits()
            );
            assert_eq!(image_line[3].to_bits(), native_bits[1]);
            assert_eq!(
                snapshot
                    .query([
                        0.0,
                        f32::from_bits(0x45ab09a6),
                        1_080.0,
                        f32::from_bits(0x45ab11a6)
                    ])
                    .line_count,
                116
            );
            assert_eq!(
                snapshot.line_index(f32::from_bits(native_bits[0])),
                Some(111)
            );
            assert_eq!(
                snapshot.line_index(f32::from_bits(native_bits[0] + 1)),
                Some(112)
            );
            for (left, top, right, bottom, expected) in [
                (
                    0.0,
                    f32::from_bits(0x45a984d9),
                    1_080.0,
                    f32::from_bits(0x45ab09a6),
                    false,
                ),
                (
                    0.0,
                    f32::from_bits(0x45ab09a6),
                    1_080.0,
                    f32::from_bits(0x45ab11a6),
                    true,
                ),
                (0.0, 6_155.0, 1_080.0, 6_160.0, true),
                (
                    0.0,
                    f32::from_bits(0x45c0b15a),
                    1_080.0,
                    f32::from_bits(0x45c0b95a),
                    true,
                ),
                (
                    0.0,
                    f32::from_bits(0x45c0b95a),
                    1_080.0,
                    f32::from_bits(0x45c0c15a),
                    false,
                ),
                (0.0, 6_170.0, 1_080.0, 6_180.0, false),
                (2_000.0, 5_500.0, 2_010.0, 5_510.0, false),
            ] {
                assert_eq!(
                    snapshot.query([left, top, right, bottom]).visible,
                    expected,
                    "native body query band ({left}, {top}, {right}, {bottom})"
                );
            }
        }
    }
}

#[test]
fn continuous_body_two_block_images_keep_one_sdk_owner_per_anchor() {
    let mut body = theme_test_text();
    body.bbox = BoundingBox::default();
    body.text = "\u{fffc}\n\u{fffc}".into();
    body.font_size = Some(20.0);
    body.margins = Some([0.0; 4]);
    body.object_spans = [(0_i32, 0.0_f64, 0_u32), (2, 24.0, 1)]
        .into_iter()
        .map(|(anchor, x, media_id)| RichTextObjectSpan {
            object_type: ObjectType::Image,
            object_data: Vec::new(),
            content: Some(RichTextObjectContent::Image(Box::new(PlacedImage {
                bbox: BoundingBox {
                    x_min: x,
                    y_min: 0.0,
                    x_max: x + 20.0,
                    y_max: 20.0,
                },
                rotation_degrees: None,
                media_id: Some(media_id),
                media_index: Some(media_id as usize),
                crop_rect: None,
                original_bbox: None,
                border_media_id: None,
                original_media_id: None,
                nine_patch: None,
                fill_effect_transparency: 0.0,
            }))),
            text_index_utf16: anchor,
            layout_option: ObjectSpanLayoutOption::Block,
            layout_constraint: ObjectSpanLayoutConstraint::Normal,
        })
        .collect();

    let mut page = page_with_uncolored_stroke();
    page.width = 200;
    page.height = 200;
    page.objects.clear();
    let mut document = document(page);
    document.metadata.page_mode = Some(1);
    // Density 1 preserves the native 20px body font and 200px Widget width.
    document.metadata.default_page_dimensions = Some((360, 1_527));
    document.metadata.flow_dimensions = Some((200, 200));
    document.metadata.flow_page_padding = Some((0, 0));
    document.metadata.note_text = Some(body);
    document.metadata.media_assets = [0_u32, 1_u32]
        .into_iter()
        .map(|archive_id| MediaAsset {
            name: format!("{archive_id}.png"),
            archive_id: Some(archive_id),
            mime_type: "image/png".to_owned(),
            data: include_bytes!("../../../tests/assets/crop-quadrants.png").to_vec(),
        })
        .collect();

    let layout = layout_document(&document);
    let fonts = render::fonts::FontBook::default();
    let mut cache = render::DocumentTextCache::default();
    cache
        .render_layout_page_svg(&document, &layout, 0, &RenderOptions::default(), &fonts)
        .expect("page renders");
    let plan = &cache.plans[0].1;
    assert_eq!(plan.text.text, "\u{fffc}\n\u{fffc}");
    assert_eq!(plan.text.object_spans.len(), 2);
    assert!(plan.object_issues.is_empty());
    assert_eq!(plan.layout.lines.len(), 2);
    let owners = plan
        .layout
        .lines
        .iter()
        .flat_map(|line| line.line.objects.iter())
        .map(|object| (object.object.span_index, object.object.source.clone()))
        .collect::<Vec<_>>();
    assert_eq!(owners, [(0, 0..1), (1, 2..3)]);
    for (span_index, anchor) in [(0, 0), (1, 2)] {
        assert_eq!(
            plan.text.text.chars().nth(anchor),
            Some('\u{fffc}'),
            "span {span_index} must own a replacement-character anchor"
        );
        let span = &plan.text.object_spans[span_index];
        assert_eq!(span.text_index_utf16, anchor as i32);
        let Some(RichTextObjectContent::Image(image)) = span.content.as_ref() else {
            panic!("span {span_index} should retain resolved image content");
        };
        assert_eq!(image.media_index, Some(span_index));
        assert_eq!(image.media_id, Some(span_index as u32));
    }

    // Reject duplicate anchors before layout can collapse distinct spans.
    let mut duplicate_anchor = document.metadata.note_text.clone().unwrap();
    duplicate_anchor.object_spans[1].text_index_utf16 = 0;
    assert!(super::query::query_image_sources(&duplicate_anchor, &document).is_none());

    // The recovered multi-image contract has LF-separated Block objects.
    let mut adjacent = document.metadata.note_text.clone().unwrap();
    adjacent.text = "\u{fffc}\u{fffc}".into();
    adjacent.object_spans[1].text_index_utf16 = 1;
    assert!(super::query::query_image_sources(&adjacent, &document).is_none());

    let mut missing_span = document.metadata.note_text.clone().unwrap();
    missing_span.object_spans.pop();
    assert!(super::query::query_image_sources(&missing_span, &document).is_none());

    let mut extra_span = document.metadata.note_text.clone().unwrap();
    extra_span
        .object_spans
        .push(extra_span.object_spans[0].clone());
    assert!(super::query::query_image_sources(&extra_span, &document).is_none());

    let mut out_of_range_anchor = document.metadata.note_text.clone().unwrap();
    out_of_range_anchor.object_spans[1].text_index_utf16 = 3;
    assert!(super::query::query_image_sources(&out_of_range_anchor, &document).is_none());

    let snapshot = cache
        .continuous_body_query_snapshot(
            &document,
            &layout.pages[0],
            &RenderOptions::default(),
            &fonts,
        )
        .expect("both resolved image anchors have one measured owner");
    let expected_lines = [
        [0, 0, 1_101_004_800, 1_104_675_340],
        [0, 1_104_675_340, 1_101_004_800, 1_113_063_948],
    ];
    for (index, expected) in expected_lines.into_iter().enumerate() {
        assert_eq!(
            snapshot.line_rect(index).unwrap().map(f32::to_bits),
            expected,
            "native two-image Block line {index}"
        );
    }
    let second_top = f32::from_bits(1_104_675_340);
    assert!(snapshot.query([0.0, 0.0, 200.0, 20.0]).visible);
    assert!(
        snapshot
            .query([0.0, second_top, 200.0, second_top + 20.0])
            .visible
    );
    assert!(!snapshot.query([0.0, second_top, 200.0, second_top]).visible);
    assert_eq!(snapshot.line_index(second_top), Some(0));
    assert_eq!(
        snapshot.line_index(f32::from_bits(second_top.to_bits() + 1)),
        Some(1)
    );

    let mut gap_document = document.clone();
    let gap_body = gap_document.metadata.note_text.as_mut().unwrap();
    gap_body.text = "\u{fffc}\n\n\u{fffc}".into();
    gap_body.object_spans[1].text_index_utf16 = 3;
    let gap_layout = layout_document(&gap_document);
    let mut gap_cache = render::DocumentTextCache::default();
    gap_cache
        .render_layout_page_svg(
            &gap_document,
            &gap_layout,
            0,
            &RenderOptions::default(),
            &fonts,
        )
        .expect("LF-gap page renders");
    let gap_plan = &gap_cache.plans[0].1;
    assert_eq!(gap_plan.layout.lines.len(), 3);
    let gap_owners = gap_plan
        .layout
        .lines
        .iter()
        .flat_map(|line| line.line.objects.iter())
        .map(|object| (object.object.span_index, object.object.source.clone()))
        .collect::<Vec<_>>();
    assert_eq!(gap_owners, [(0, 0..1), (1, 3..4)]);
    let gap_snapshot = gap_cache
        .continuous_body_query_snapshot(
            &gap_document,
            &gap_layout.pages[0],
            &RenderOptions::default(),
            &fonts,
        )
        .expect("LF-gap image anchors retain unique owners");
    let expected_gap_lines = [
        [0, 0, 1_101_004_800, 1_104_675_340],
        [0, 1_104_675_340, 0, 1_113_063_686],
        [0, 1_113_063_686, 1_101_004_800, 1_117_913_350],
    ];
    for (index, expected) in expected_gap_lines.into_iter().enumerate() {
        assert_eq!(
            gap_snapshot.line_rect(index).unwrap().map(f32::to_bits),
            expected,
            "native two-image LF-gap line {index}"
        );
    }
    let gap_top = f32::from_bits(1_104_675_340);
    let second_image_top = f32::from_bits(1_113_063_686);
    assert!(!gap_snapshot.query([0.0, 30.0, 200.0, 50.0]).visible);
    assert!(
        !gap_snapshot
            .query([0.0, gap_top, 200.0, second_image_top])
            .visible
    );
    assert!(gap_snapshot.query([0.0, 0.0, 200.0, 20.0]).visible);
    assert!(
        gap_snapshot
            .query([0.0, second_image_top, 200.0, f32::from_bits(1_116_995_715)])
            .visible
    );
    assert_eq!(gap_snapshot.line_index(gap_top), Some(0));
    assert_eq!(
        gap_snapshot.line_index(f32::from_bits(gap_top.to_bits() + 1)),
        Some(1)
    );
    assert_eq!(gap_snapshot.line_index(second_image_top), Some(1));
    assert_eq!(
        gap_snapshot.line_index(f32::from_bits(second_image_top.to_bits() + 1)),
        Some(2)
    );
}

#[test]
fn single_page_continuous_uses_full_source_without_replacing_inspection_slice() {
    let mut body = theme_test_text();
    body.text = format!("{}\u{fffc}tail", "\n".repeat(112));
    body.text_sections = vec![RichTextSection {
        start_utf16: 0,
        length_utf16: 36,
    }];
    body.object_spans = vec![RichTextObjectSpan {
        object_type: ObjectType::Image,
        object_data: Vec::new(),
        content: Some(RichTextObjectContent::Image(Box::new(PlacedImage {
            bbox: BoundingBox {
                x_min: 40.0,
                y_min: 5_400.0,
                x_max: 180.0,
                y_max: 5_600.0,
            },
            rotation_degrees: None,
            media_id: Some(7),
            media_index: Some(0),
            crop_rect: None,
            original_bbox: None,
            border_media_id: None,
            original_media_id: None,
            nine_patch: None,
            fill_effect_transparency: 0.0,
        }))),
        text_index_utf16: 112,
        layout_option: ObjectSpanLayoutOption::Block,
        layout_constraint: ObjectSpanLayoutConstraint::Normal,
    }];
    let mut page = page_with_uncolored_stroke();
    page.width = 1_812;
    page.height = 15_372;
    let mut document = document(page);
    document.metadata.page_mode = Some(1);
    document.metadata.default_page_dimensions = Some((1_080, 1_527));
    document.metadata.flow_dimensions = Some((1_080, 9_162));
    document.metadata.note_text = Some(body);
    document.metadata.media_assets = vec![MediaAsset {
            name: "0.svg".to_owned(),
            archive_id: Some(0),
            mime_type: "image/svg+xml".to_owned(),
            data: br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="red"/></svg>"#.to_vec(),
        }];

    let layout = layout_document(&document);
    let layout_page = &layout.pages[0];
    let inspection = layout_page.body_text_slice().unwrap();
    assert_eq!(inspection.source_range, 0..36);
    let PageObjectContent::Element(PageElement::TextBox(inspection_text)) =
        layout_page.page.objects[inspection.object_index]
            .content
            .leaf()
    else {
        panic!("expected the generated inspection text box");
    };
    assert_eq!(inspection_text.text.encode_utf16().count(), 36);
    assert!(inspection_text.object_spans.is_empty());

    let fonts = render::fonts::FontBook::default();
    let options = RenderOptions::default();
    let mut cache = render::DocumentTextCache::default();
    let inspection_svg = cache
        .render_layout_page_svg(&document, &layout, 0, &options, &fonts)
        .unwrap();
    assert!(inspection_svg.svg.contains("data:image/svg+xml;base64,"));
    assert_eq!(cache.plans[0].1.text.text.encode_utf16().count(), 117);
    assert_eq!(cache.plans[0].1.text.object_spans[0].text_index_utf16, 112);
    let first_plan = Rc::clone(&cache.plans[0].1);

    let replay_svg = cache
        .render_layout_page_replay_svg(&document, &layout, 0, &options, &fonts)
        .unwrap();
    assert!(replay_svg.svg.contains("data:image/svg+xml;base64,"));
    assert!(Rc::ptr_eq(&first_plan, &cache.plans[0].1));

    let requests = [render::PageSceneRequest::full_page(layout_page)];
    let scene = cache.render_layout_page_scene_requests(
        &document,
        &requests,
        &options,
        &fonts,
        &mut |_| {},
    );
    assert!(scene[0].page.svg.contains("data:image/svg+xml;base64,"));
    assert_eq!(cache.plans[0].1.text.text.encode_utf16().count(), 117);
    assert_eq!(cache.plans[0].1.text.object_spans[0].text_index_utf16, 112);
    assert!(Rc::ptr_eq(&first_plan, &cache.plans[0].1));
    document
        .metadata
        .note_text
        .as_mut()
        .unwrap()
        .text
        .push_str(" changed-source");
    let edited_layout = layout_document(&document);
    let request = [render::PageSceneRequest::full_page(&edited_layout.pages[0])];
    let changed =
        cache.render_layout_page_scene_requests(&document, &request, &options, &fonts, &mut |_| {});
    assert!(changed[0].page.svg.contains("data:image/svg+xml;base64,"));
    assert_eq!(cache.plans.len(), 1);
    assert!(!Rc::ptr_eq(&first_plan, &cache.plans[0].1));
    assert!(cache.plans[0].1.text.text.ends_with(" changed-source"));

    let mut edited_layout = layout_document(&document);
    let object_index = edited_layout.pages[0]
        .body_text_slice()
        .unwrap()
        .object_index;
    let PageObjectContent::Element(PageElement::TextBox(inspection_text)) =
        &mut edited_layout.pages[0].page.objects[object_index].content
    else {
        panic!("expected the generated inspection text box");
    };
    inspection_text.text.push_str(" edited-layout");
    let request = [render::PageSceneRequest::full_page(&edited_layout.pages[0])];
    let edited =
        cache.render_layout_page_scene_requests(&document, &request, &options, &fonts, &mut |_| {});
    assert!(!edited[0].page.svg.contains("data:image/svg+xml;base64,"));

    let mut stale_document = Document {
        pages: document.pages.clone(),
        metadata: document.metadata.clone(),
    };
    stale_document
        .metadata
        .note_text
        .as_mut()
        .unwrap()
        .text
        .replace_range(..1, "x");
    let request = [render::PageSceneRequest::full_page(&layout.pages[0])];
    let stale = cache.render_layout_page_scene_requests(
        &stale_document,
        &request,
        &options,
        &fonts,
        &mut |_| {},
    );
    assert!(!stale[0].page.svg.contains("data:image/svg+xml;base64,"));
}
