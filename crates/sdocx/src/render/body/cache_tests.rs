use crate::render::tests::{document, page_with_uncolored_stroke, theme_test_text};
use crate::render::{self, RenderOptions, render_layout_page_svg};
use crate::{BoundingBox, Color, Document, DocumentMetadata, Page, layout_document};
use std::rc::Rc;

pub(super) fn preparation_document() -> Document {
    let mut body = theme_test_text();
    body.bbox = BoundingBox::default();
    body.text = "visible body ".repeat(40);
    let mut page = page_with_uncolored_stroke();
    page.objects.clear();
    let mut document = document(page.clone());
    document.pages = vec![page; 4];
    document.metadata.note_text = Some(body);
    document.metadata.default_page_dimensions = Some((360, 100));
    document.metadata.page_mode = Some(0);
    document.metadata.flow_page_padding = Some((0, 0));
    document
}

#[test]
fn body_preparation_reuses_identity_across_svg_replay_and_native_pdf_paint() {
    let document = preparation_document();
    let layout = layout_document(&document);
    let fonts = render::fonts::FontBook::default();
    let options = RenderOptions::default();
    let mut cache = render::DocumentTextCache::default();
    cache.render_layout_page_svg(&document, &layout, 0, &options, &fonts);
    let plan = Rc::clone(&cache.plans[0].1);
    for index in 0..layout.pages.len() {
        cache.render_layout_page_svg(&document, &layout, index, &options, &fonts);
        cache.render_layout_page_replay_svg(&document, &layout, index, &options, &fonts);
        assert_eq!(cache.plans.len(), 1);
        assert!(Rc::ptr_eq(&plan, &cache.plans[0].1));
    }
    #[cfg(feature = "pdf")]
    {
        let pages = layout.pages.iter().collect::<Vec<_>>();
        let scenes =
            cache.render_layout_page_scenes(&document, &pages, &options, &fonts, &mut |_| {});
        assert!(scenes.iter().all(|scene| scene.text_error.is_none()));
        assert!(Rc::ptr_eq(&plan, &cache.plans[0].1));
    }
}

#[test]
fn body_preparation_invalidates_native_name_configuration_with_shared_database() {
    let mut document = preparation_document();
    let body = document.metadata.note_text.as_mut().unwrap();
    body.text = "AV To office".into();
    body.font_size = Some(17.0);
    let layout = layout_document(&document);
    let native_fonts = render::fonts::FontBook::default();
    let compatibility_fonts = render::fonts::FontBook::new(native_fonts.database());
    let equivalent_fonts = render::fonts::FontBook::new(native_fonts.database())
        .with_native_name_config(native_fonts.native_name_config().unwrap().clone());
    let options = RenderOptions::default();
    let cold = |fonts: &render::fonts::FontBook| {
        let mut cache = render::DocumentTextCache::default();
        let page = cache
            .render_layout_page_svg(&document, &layout, 0, &options, fonts)
            .unwrap();
        (page, Rc::clone(&cache.plans[0].1))
    };
    let has_native_facts = |plan: &super::PreparedBodyPlan| {
        plan.layout.lines[0].line.placements[0]
            .cluster
            .run
            .native_entries
            .as_ref()
            .is_some_and(|native| {
                native
                    .entry_facts_at_utf16(native.geometry().source_range_utf16().start)
                    .is_some()
            })
    };
    let (native_page, native_cold_plan) = cold(&native_fonts);
    let (compatibility_page, _) = cold(&compatibility_fonts);
    assert!(has_native_facts(&native_cold_plan));
    let positions = |svg: &str| {
        roxmltree::Document::parse(svg)
            .unwrap()
            .descendants()
            .filter(|node| node.has_tag_name("tspan"))
            .map(|node| node.attribute("x").map(str::to_owned))
            .collect::<Vec<_>>()
    };
    assert_ne!(
        positions(&native_page.svg),
        positions(&compatibility_page.svg)
    );

    let mut cache = render::DocumentTextCache::default();
    cache.render_layout_page_svg(&document, &layout, 0, &options, &native_fonts);
    let native_plan = Rc::clone(&cache.plans[0].1);
    cache.render_layout_page_svg(&document, &layout, 0, &options, &native_fonts.clone());
    assert!(Rc::ptr_eq(&native_plan, &cache.plans[0].1));
    let equivalent_warm = cache
        .render_layout_page_svg(&document, &layout, 0, &options, &equivalent_fonts)
        .unwrap();
    let (equivalent_cold, equivalent_cold_plan) = cold(&equivalent_fonts);
    assert_eq!(
        equivalent_warm.text_diagnostics,
        equivalent_cold.text_diagnostics
    );
    assert_eq!(equivalent_warm.svg, equivalent_cold.svg);
    assert!(!Rc::ptr_eq(&native_plan, &cache.plans[0].1));
    assert!(!has_native_facts(&equivalent_cold_plan));
    assert_eq!(
        has_native_facts(&cache.plans[0].1),
        has_native_facts(&equivalent_cold_plan)
    );
    let equivalent_plan = Rc::clone(&cache.plans[0].1);
    let rebuilt_fonts = render::fonts::FontBook::new(native_fonts.database())
        .with_native_name_config(native_fonts.native_name_config().unwrap().clone());
    cache.render_layout_page_svg(&document, &layout, 0, &options, &rebuilt_fonts);
    assert!(Rc::ptr_eq(&equivalent_plan, &cache.plans[0].1));

    let compatibility_warm = cache
        .render_layout_page_svg(&document, &layout, 0, &options, &compatibility_fonts)
        .unwrap();
    assert!(!Rc::ptr_eq(&equivalent_plan, &cache.plans[0].1));
    assert_eq!(compatibility_warm.svg, compatibility_page.svg);
    assert_eq!(
        compatibility_warm.text_diagnostics,
        compatibility_page.text_diagnostics
    );
    let compatibility_plan = Rc::clone(&cache.plans[0].1);
    let native_warm = cache
        .render_layout_page_svg(&document, &layout, 0, &options, &native_fonts)
        .unwrap();
    assert!(!Rc::ptr_eq(&compatibility_plan, &cache.plans[0].1));
    assert_eq!(native_warm.svg, native_page.svg);
    assert_eq!(native_warm.text_diagnostics, native_page.text_diagnostics);
    assert_eq!(
        has_native_facts(&cache.plans[0].1),
        has_native_facts(&native_cold_plan)
    );
}

#[test]
fn body_preparation_keeps_distinct_capture_windows_and_themes_bounded() {
    let mut document = preparation_document();
    let fonts = render::fonts::FontBook::default();
    let options = RenderOptions::default();
    let mut cache = render::DocumentTextCache::default();
    for (index, page) in document.pages.iter_mut().enumerate() {
        let gray = (index * 70) as u8;
        page.background_color = Some(Color {
            r: gray,
            g: gray,
            b: gray,
        });
    }
    let layout = layout_document(&document);
    for index in 0..layout.pages.len() {
        cache.render_layout_page_svg(&document, &layout, index, &options, &fonts);
        assert_eq!(
            cache.plans.len(),
            (index + 1).min(super::BODY_PLAN_CACHE_CAPACITY)
        );
    }
    let source = document.metadata.note_text.as_mut().unwrap();
    source.text_sections = (0..4)
        .map(|index| crate::RichTextSection {
            start_utf16: index * 40,
            length_utf16: 40,
        })
        .collect();
    let layout = layout_document(&document);
    for index in 0..layout.pages.len() {
        cache.render_layout_page_svg(&document, &layout, index, &options, &fonts);
        assert_eq!(
            cache.plans.len(),
            (index + 1).min(super::BODY_PLAN_CACHE_CAPACITY)
        );
        assert_eq!(cache.plans.last().unwrap().0.last_page_index, index);
    }
}

#[test]
fn body_preparation_reuses_unchanged_nan_and_invalidates_changed_nan() {
    let mut document = preparation_document();
    document.metadata.note_text.as_mut().unwrap().font_size = Some(f32::from_bits(0x7fc00001));
    let fonts = render::fonts::FontBook::default();
    let options = RenderOptions::default();
    let layout = layout_document(&document);
    let mut cache = render::DocumentTextCache::default();
    cache.render_layout_page_svg(&document, &layout, 0, &options, &fonts);
    let plan = Rc::clone(&cache.plans[0].1);
    cache.render_layout_page_replay_svg(&document, &layout, 1, &options, &fonts);
    assert!(Rc::ptr_eq(&plan, &cache.plans[0].1));
    document.metadata.note_text.as_mut().unwrap().font_size = Some(f32::from_bits(0x7fc00002));
    cache.render_layout_page_svg(&document, &layout, 0, &options, &fonts);
    assert!(cache.plans.is_empty());
    let layout = layout_document(&document);
    cache.render_layout_page_svg(&document, &layout, 0, &options, &fonts);
    assert!(!Rc::ptr_eq(&plan, &cache.plans[0].1));
}

#[test]
fn collapsed_native_clone_keeps_source_without_stale_code_artwork() {
    let fixture = |padding: u32| {
        let mut body = theme_test_text();
        body.bbox = BoundingBox::default();
        body.text = "A\u{fffc}".into();
        body.object_spans.push(crate::RichTextObjectSpan {
            object_type: crate::ObjectType::CodeBlock,
            object_data: Vec::new(),
            content: Some(crate::RichTextObjectContent::CodeBlock(Box::new(
                crate::RichTextCodeBlock {
                    bbox: BoundingBox {
                        x_min: 0.0,
                        y_min: 0.0,
                        x_max: 1.0,
                        y_max: 20.0,
                    },
                    rotation_degrees: None,
                    title: None,
                    body: None,
                },
            ))),
            text_index_utf16: 1,
            layout_option: crate::ObjectSpanLayoutOption::Inline,
            layout_constraint: crate::ObjectSpanLayoutConstraint::Normal,
        });
        Document {
            pages: vec![Page {
                uuid: "collapsed-clone".into(),
                width: 2 * padding + 100,
                height: 500,
                content_bbox: BoundingBox::default(),
                background_color: None,
                template: None,
                background: Default::default(),
                objects: Vec::new(),
            }],
            metadata: DocumentMetadata {
                note_text: Some(body),
                page_mode: Some(0),
                default_page_dimensions: Some((360, 500)),
                orientation: Some(0),
                flow_page_padding: Some((padding, 0)),
                ..Default::default()
            },
        }
    };
    for padding in [0, 16_777_216] {
        let document = fixture(padding);
        let layout = layout_document(&document);
        for rendered in [
            render_layout_page_svg(&document, &layout, 0, &Default::default()).unwrap(),
            render::render_layout_page_replay_svg(&document, &layout, 0, &Default::default())
                .unwrap(),
        ] {
            let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
            let source = xml
                .descendants()
                .filter(|node| node.has_tag_name("tspan"))
                .filter_map(|node| node.text())
                .collect::<String>();
            let artwork = xml
                .descendants()
                .any(|node| node.attribute("data-sdocx-object") == Some("code-block"));
            if padding == 0 {
                assert_eq!(source, "A");
                assert!(artwork);
                assert!(rendered.object_diagnostics.is_empty());
            } else {
                assert_eq!(source, "A\u{fffc}");
                assert!(!artwork);
                assert!(
                    rendered
                        .object_diagnostics
                        .iter()
                        .any(|issue| issue.anchor_utf16 == 1
                            && issue.kind == crate::ObjectDiagnosticKind::InvalidBounds)
                );
            }
        }
    }
}
