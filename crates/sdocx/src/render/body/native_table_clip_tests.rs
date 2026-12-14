use crate::fonts::FontBook;
use crate::render::text::{TextRenderer, paint_text_layout, paint_text_layout_with_target};
use crate::render::vector::{Group, Styled, Transform};
use crate::render::*;
use sha2::{Digest, Sha256};

#[test]
fn parsed_consecutive_newlines_preserve_certified_cell_positions() {
    let bytes = include_bytes!("../../../tests/fixtures/native_cell_consecutive.sdocx");
    assert_eq!(
        format!("{:x}", Sha256::digest(bytes)),
        "6fd7a46b894e5640c321af751f1d63e52cb7964fd6f23e6ff3c33a0cd12d1e8d"
    );
    let document = crate::parse_bytes(bytes).unwrap();
    let original = document.metadata.note_text.clone();
    let source = document.metadata.note_text.as_ref().unwrap();
    assert_eq!(
        source.bbox,
        BoundingBox {
            x_min: 0.0,
            y_min: 0.0,
            x_max: 80.0,
            y_max: 1000.0
        }
    );
    assert_eq!(source.text_sections.len(), 1);
    assert_eq!(
        source.object_spans[0].layout_option,
        crate::ObjectSpanLayoutOption::Inline
    );
    assert_eq!(
        source.object_spans[0].layout_constraint,
        crate::ObjectSpanLayoutConstraint::Normal
    );
    let rendered = render_document_svg(&document, &Default::default());
    let xml = roxmltree::Document::parse(&rendered[0].svg).unwrap();
    let groups = xml
        .descendants()
        .filter(|node| node.has_tag_name("text"))
        .collect::<Vec<_>>();
    let expected: &[(&[f64], f64)] = &[
        (&[33.40609359741211, 43.77390670776367], 27.0),
        (&[4.0, 13.31820297241211], 72.90000534057617),
    ];
    assert_eq!(groups.len(), expected.len());
    for (group, &(xs, baseline)) in groups.iter().zip(expected) {
        let spans = group
            .descendants()
            .filter(|node| node.has_tag_name("tspan"))
            .collect::<Vec<_>>();
        let positions = spans
            .iter()
            .flat_map(|node| node.attribute("x").unwrap().split_whitespace())
            .map(|value| value.parse::<f64>().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(positions, xs);
        for span in spans {
            assert_eq!(
                span.attribute("y").unwrap().parse::<f64>().unwrap(),
                baseline
            );
        }
    }
    assert!(!rendered[0].svg.contains("<image"));
    #[cfg(feature = "pdf")]
    {
        let bytes = crate::render_document_pdf(&document, &Default::default(), &Default::default())
            .unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let page = pdf.get_pages().keys().copied().next().unwrap();
        let text = pdf.extract_text(&[page]).unwrap();
        assert!(text.contains("AV"));
        assert!(text.contains("To"));
    }
    assert_eq!(document.metadata.note_text, original);
}

#[test]
fn native_page_line_selection_limits_paint_and_diagnostics_without_an_ink_viewport() {
    use text::native_page_index::{NativePageLineRange, NativePageSection};

    let mut source = text::native_object_capture_source();
    source.text = "hidden\t\nvisible\nhidden\t".into();
    source.object_spans.clear();
    source.spans.push(crate::RichTextSpan {
        kind: crate::RichTextSpanType::BackgroundColor,
        start_utf16: 0,
        end_utf16: source.text.len() as u32,
        interval_type: crate::SpanIntervalType::from(0),
        payload: 0xffff0000_u32.to_le_bytes().to_vec(),
    });
    let fonts = FontBook::default();
    let settings = TextSettings::resolved();
    let theme = RenderTheme::for_canvas(false);
    let renderer = TextRenderer::new(settings, &fonts);
    let styled = StyledText::new(&source, TextContext::Flow, settings);
    let layout = text::layout_capture_text(
        &styled,
        text::TextFrame {
            bbox: BoundingBox {
                x_min: 0.0,
                y_min: 0.0,
                x_max: 240.0,
                y_max: 0.0,
            },
            gravity: None,
            exclusions: &[],
        },
        theme,
        &renderer,
    );
    assert_eq!(layout.lines.len(), 3);
    let lines = NativePageLineRange::new(NativePageSection { start: 1, count: 1 }, 3).unwrap();
    for (range, expected) in [(lines, "visible"), (NativePageLineRange::EMPTY, "")] {
        let renderer = TextRenderer::new(settings, &fonts);
        let mut scene = Scene::new(Svg::new());
        paint_text_layout_with_target(
            &mut scene,
            &styled,
            &layout,
            &[],
            theme,
            &renderer,
            text::NativePaintTarget::new(false, None).with_native_lines(range),
        );
        let svg = scene.finish();
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let emitted = xml
            .descendants()
            .filter(|node| {
                node.is_text()
                    && node
                        .parent()
                        .is_some_and(|parent| parent.has_tag_name("tspan"))
            })
            .filter_map(|node| node.text())
            .collect::<String>();
        assert_eq!(emitted, expected);
        assert!(
            renderer.diagnostics().is_empty(),
            "{:?}",
            renderer.diagnostics()
        );
        assert!(renderer.object_diagnostics().is_empty());
        let backgrounds = xml
            .descendants()
            .filter(|node| node.has_tag_name("rect"))
            .collect::<Vec<_>>();
        assert_eq!(backgrounds.is_empty(), expected.is_empty());
        for rectangle in backgrounds {
            let top = rectangle.attribute("y").unwrap().parse::<f64>().unwrap();
            assert!(top > layout.lines[0].background_top);
            assert!(top < layout.lines[2].background_top);
        }
    }
    let renderer = TextRenderer::new(settings, &fonts);
    let mut scene = Scene::new(Svg::new());
    paint_text_layout(&mut scene, &styled, &layout, &[], theme, &renderer);
    assert!(
        renderer
            .diagnostics()
            .iter()
            .any(|issue| { issue.kind == TextDiagnosticKind::UnsupportedTabMeasurement })
    );
}

#[test]
fn uncertified_fit_and_target_controls_keep_conservative_selectable_cell_text() {
    let (table, layout) = text::native_object_capture_profile();
    let entry = layout.native_object_entry.unwrap();
    let Some(Ok(embedded::PreparedObject::Table(prepared))) =
        &layout.lines[0].line.objects[0].prepared
    else {
        panic!("captured parent callback table required");
    };
    let fonts = FontBook::default();
    let theme = RenderTheme::for_canvas(false);
    for control in [
        "horizontal-fit",
        "width-cap",
        "height-cap",
        "translated-target",
    ] {
        let mut source = table.clone();
        let [x_min, y_min, x_max, y_max] = entry.text_bound().map(f64::from);
        let mut target = BoundingBox {
            x_min,
            y_min,
            x_max,
            y_max,
        };
        match control {
            "horizontal-fit" => source.style.auto_fit = Some(crate::TableAutoFit::Horizontal),
            "width-cap" => source.style.max_width = Some(200.0),
            "height-cap" => source.style.max_height = Some(200.0),
            "translated-target" => {
                target.x_min += 1.0;
                target.x_max += 1.0;
            }
            _ => unreachable!(),
        }
        let before = source.clone();
        let renderer = TextRenderer::new(TextSettings::resolved(), &fonts);
        let drawing = table::prepare_table_clone_drawing(
            &source,
            crate::ObjectSpanLayoutConstraint::OverPages,
            target,
            theme,
            &renderer,
            Some(table::NativeTableDocumentSource::from_entry(
                entry, prepared,
            )),
        )
        .unwrap()
        .unwrap();
        assert!(!drawing.has_native_text_clipping(), "{control}");
        assert!(
            drawing
                .rows
                .iter()
                .flat_map(|row| &row.cells)
                .all(|cell| { cell.native_text_placement().unwrap().transport().is_none() }),
            "{control}"
        );
        let mut scene = Scene::new(Svg::new());
        table::render_table(
            &mut scene,
            &source,
            0,
            Some((&drawing).into()),
            0.0,
            &[],
            theme,
            &renderer,
            None,
        );
        let svg = scene.finish();
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let groups = xml
            .descendants()
            .filter(|node| node.has_tag_name("text"))
            .collect::<Vec<_>>();
        assert!(!groups.is_empty());
        let clip_ids = groups
            .iter()
            .map(|group| {
                let clips = group
                    .ancestors()
                    .filter_map(|node| node.attribute("clip-path"))
                    .collect::<Vec<_>>();
                assert_eq!(clips.len(), 1, "{control}");
                clips[0]
            })
            .collect::<Vec<_>>();
        assert!(clip_ids.iter().all(|id| *id == clip_ids[0]), "{control}");
        let text = groups
            .iter()
            .flat_map(|group| group.descendants())
            .filter(|node| node.is_text())
            .filter_map(|node| node.text())
            .collect::<String>();
        assert_eq!(text, "AVTolastToA\u{301}Blast", "{control}");
        assert!(!svg.contains("<image"));
        assert_eq!(
            renderer.object_diagnostics(),
            [ObjectDiagnostic {
                anchor_utf16: 0,
                kind: ObjectDiagnosticKind::UnsupportedCellClipping
            }],
            "{control}"
        );
        assert_eq!(source, before);
    }
}

#[test]
fn later_page_context_withholds_local_parent_clip_provenance() {
    let source = text::native_object_capture_source();
    let (_, layout) = text::native_object_capture_profile();
    assert!(layout.native_object_entry.is_some());
    let page = crate::Page {
        uuid: "translated-parent-clip".into(),
        width: 300,
        height: 600,
        content_bbox: BoundingBox::default(),
        background_color: None,
        template: None,
        background: Default::default(),
        objects: Vec::new(),
    };
    let page = table::TableExportPage::for_page(&page, &Default::default()).unwrap();
    assert!(page.has_zero_origin());
    let fonts = FontBook::default();
    let renderer = TextRenderer::new(TextSettings::resolved(), &fonts)
        .with_table_export_page(Some(page))
        .translated_paint(0.0, 50.0);
    assert!(!renderer.table_export_page.unwrap().has_zero_origin());
    let styled = StyledText::new(&source, TextContext::Flow, renderer.settings);
    let mut scene = Scene::new(Svg::new());
    scene.scope(
        Group::new().transformed(Transform::translate(0.0, -50.0, 5)),
        |scene| {
            paint_text_layout(
                scene,
                &styled,
                &layout,
                &[],
                RenderTheme::for_canvas(false),
                &renderer,
            );
        },
    );
    let svg = scene.finish();
    let xml = roxmltree::Document::parse(&svg).unwrap();
    let groups = xml
        .descendants()
        .filter(|node| node.has_tag_name("text"))
        .collect::<Vec<_>>();
    assert_eq!(groups.len(), 6);
    let clips = groups
        .iter()
        .map(|group| {
            let clips = group
                .ancestors()
                .filter_map(|node| node.attribute("clip-path"))
                .collect::<Vec<_>>();
            assert_eq!(clips.len(), 1);
            clips[0]
        })
        .collect::<Vec<_>>();
    assert!(clips.iter().all(|id| *id == clips[0]));
    assert_eq!(
        renderer.object_diagnostics(),
        [ObjectDiagnostic {
            anchor_utf16: 0,
            kind: ObjectDiagnosticKind::UnsupportedCellClipping,
        }]
    );
    assert!(!svg.contains("<image"));
}

#[test]
fn public_document_render_activates_the_captured_parent_clips() {
    let source = text::native_object_capture_source();
    let width = source.bbox.x_max as u32;
    let height = source.bbox.y_max as u32;
    let document = Document {
        pages: vec![crate::Page {
            uuid: "public-native-parent-clip".into(),
            width,
            height,
            content_bbox: source.bbox,
            background_color: None,
            template: None,
            background: Default::default(),
            objects: Vec::new(),
        }],
        metadata: crate::DocumentMetadata {
            note_text: Some(source),
            default_page_dimensions: Some((360, height)),
            flow_page_padding: Some((0, 0)),
            ..Default::default()
        },
    };
    assert_public_parent_clips(&document, 0.0);
}

#[test]
fn parsed_document_exports_preserve_the_captured_parent_clips() {
    let bytes = include_bytes!("../../../tests/fixtures/native_body_table.sdocx");
    assert_eq!(
        format!("{:x}", Sha256::digest(bytes)),
        "68d94a73f18d44e28ecc41de819171f01fbca2d497808680797a2ecc654e735a"
    );
    let document = crate::parse_bytes(bytes).unwrap();
    let source = document.metadata.note_text.as_ref().unwrap();
    assert_eq!(source.text, "\u{fffc}");
    assert_eq!(source.font_size, None);
    assert!(source.spans.is_empty());
    assert!(source.text_sections.is_empty());
    let Some(crate::RichTextObjectContent::Table(table)) = source.object_spans[0].content.as_ref()
    else {
        panic!("captured source must contain the declared table");
    };
    assert_eq!(table.style.content_bbox, Some(table.bbox));
    assert_eq!(document.metadata.flow_page_padding, Some((0, 0)));
    assert_eq!(document.metadata.default_page_dimensions, Some((360, 600)));
    assert_eq!(document.metadata.page_mode, Some(0));
    assert_eq!(document.metadata.document_density(), 1.0);
    let exclusions = text::PageExclusions::for_document(
        &document,
        TextSettings::from_document(&document.metadata),
    )
    .unwrap();
    assert_eq!(
        exclusions
            .line_bands()
            .iter()
            .map(|band| [band.top, band.bottom])
            .collect::<Vec<_>>(),
        [[-10.0, 10.0], [590.0, 610.0]]
    );
    assert_eq!(document.pages[0].width, 240);
    assert_eq!(document.pages[0].height, 600);
    assert_public_parent_clips(&document, 10.0);
}

#[test]
fn parsed_explicit_parent_font_preserves_geometry_without_certifying_its_style() {
    let bytes = include_bytes!("../../../tests/fixtures/native_body_table_explicit_font.sdocx");
    assert_eq!(
        format!("{:x}", Sha256::digest(bytes)),
        "5db6e8396fdf313badce5770b387c37626d223dfeed52c59cc54d8b368b29345"
    );
    let explicit = crate::parse_bytes(bytes).unwrap();
    let default = crate::parse_bytes(include_bytes!(
        "../../../tests/fixtures/native_body_table.sdocx"
    ))
    .unwrap();
    let fonts = FontBook::default();
    let mut layouts = Vec::new();
    for (document, certified) in [(&default, true), (&explicit, false)] {
        let source = document.metadata.note_text.as_ref().unwrap();
        let original = source.clone();
        assert_eq!(source.font_size, (!certified).then_some(17.0));
        assert_eq!(source.spans.len(), usize::from(!certified));
        let settings = TextSettings::from_document(&document.metadata);
        let renderer = TextRenderer::new(settings, &fonts);
        let styled = StyledText::new(source, TextContext::Flow, settings);
        let layout = text::layout_flow_text(
            &styled,
            text::TextFrame {
                bbox: source.bbox,
                gravity: Some(0),
                exclusions: &[],
            },
            RenderTheme::for_canvas(false),
            &renderer,
        );
        assert_eq!(layout.native_object_entry.is_some(), certified);
        assert_eq!(source, &original);
        layouts.push(layout);
    }
    let [default, explicit] = layouts.as_slice() else {
        unreachable!()
    };
    assert_eq!(default.lines.len(), 1);
    assert_eq!(explicit.lines.len(), 1);
    assert_eq!(default.lines[0].baseline, explicit.lines[0].baseline);
    assert_eq!(default.lines[0].bottom, explicit.lines[0].bottom);
    assert_eq!(
        default.lines[0].line.advance,
        explicit.lines[0].line.advance
    );
}

fn assert_public_parent_clips(document: &Document, page_padding: f64) {
    let original = document.metadata.note_text.clone();
    let layout = crate::layout_document(document);
    let page = render_layout_page_svg(document, &layout, 0, &Default::default()).unwrap();
    let fonts = FontBook::default();
    let mut cache = DocumentTextCache::default();
    let cached = cache
        .render_layout_page_svg(document, &layout, 0, &Default::default(), &fonts)
        .unwrap();
    assert_eq!(page.svg, cached.svg);
    assert_eq!(page.object_diagnostics, cached.object_diagnostics);
    assert_eq!(cache.plans.len(), 1);
    let parent = cache.plans[0]
        .1
        .layout
        .native_object_entry
        .expect("public source must retain the native parent geometry");
    assert_eq!(
        parent.position.map(f64::from),
        [0.0, 92.8010025024414 + page_padding]
    );
    assert_eq!(
        parent.layout.map(f64::from),
        [0.0, page_padding, 161.0, 98.7509994506836 + page_padding]
    );
    assert_eq!(
        parent.ink.map(f64::from),
        [
            0.0,
            0.00099945068359375 + page_padding,
            161.0,
            92.8010025024414 + page_padding
        ]
    );
    let [line] = cache.plans[0].1.layout.lines.as_slice() else {
        panic!("captured parent has one measured line");
    };
    let [object] = line.line.objects.as_slice() else {
        panic!("captured parent has one table callback");
    };
    let Some(Ok(embedded::PreparedObject::Table(prepared))) = object.prepared.as_ref() else {
        panic!("captured callback must preserve prepared table geometry");
    };
    assert_eq!(prepared.measured_bbox.f32_edges(), [0.0, 0.0, 161.0, 92.8]);
    let cells = prepared
        .rows
        .iter()
        .flat_map(|row| &row.cells)
        .map(|cell| cell.frame.f32_edges())
        .collect::<Vec<_>>();
    assert_eq!(
        cells,
        [
            [0.5, 0.5, 80.5, 69.350_006],
            [80.5, 0.5, 160.5, 69.350_006],
            [0.5, 69.350_006, 80.5, 92.3],
            [80.5, 69.350_006, 160.5, 92.3]
        ]
    );
    assert!(
        page.object_diagnostics.is_empty(),
        "{:?}",
        page.object_diagnostics
    );
    let xml = roxmltree::Document::parse(&page.svg).unwrap();
    let groups = xml
        .descendants()
        .filter(|node| node.has_tag_name("text"))
        .collect::<Vec<_>>();
    assert_eq!(groups.len(), 6);
    type Run = (&'static str, &'static [f64], f64, Option<[f64; 4]>);
    let expected: &[Run] = &[
        ("AV", &[29.40609359741211, 39.77390670776367], 21.0, None),
        ("To", &[0.0, 9.31820297241211], 43.95000076293945, None),
        (
            "last",
            &[
                0.0,
                4.130000114440918,
                13.380000114440918,
                22.150001525878906,
            ],
            66.90000534057617,
            None,
        ),
        ("To", &[110.49089813232422, 119.80910110473633], 21.0, None),
        (
            "ÁB",
            &[29.165000915527344, 40.255001068115234],
            90.0,
            Some([
                29.165000915527344,
                74.50656127929688,
                50.834999084472656,
                95.94999694824219,
            ]),
        ),
        (
            "last",
            &[
                106.1500015258789,
                110.28000259399414,
                119.53000259399414,
                128.3000030517578,
            ],
            90.0,
            Some([
                106.1500015258789,
                74.50656127929688,
                133.85000610351562,
                95.94999694824219,
            ]),
        ),
    ];
    for (group, &(text, xs, baseline, clip)) in groups.iter().zip(expected) {
        let actual_text = group
            .descendants()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .collect::<String>();
        assert_eq!(actual_text, text);
        assert_eq!(group.attribute("x").unwrap().parse::<f64>().unwrap(), xs[0]);
        assert_eq!(
            group.attribute("y").unwrap().parse::<f64>().unwrap(),
            baseline + page_padding
        );
        let positions = group
            .descendants()
            .filter(|node| node.has_tag_name("tspan"))
            .flat_map(|node| node.attribute("x").unwrap().split_whitespace())
            .map(|v| v.parse::<f64>().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(positions, xs);
        let clips = group
            .ancestors()
            .filter_map(|node| node.attribute("clip-path"))
            .collect::<Vec<_>>();
        assert_eq!(clips.len(), 1 + usize::from(clip.is_some()));
        if let Some([left, top, right, bottom]) = clip {
            let id = clips[0]
                .strip_prefix("url(#")
                .unwrap()
                .strip_suffix(')')
                .unwrap();
            let rect = xml
                .descendants()
                .find(|n| n.attribute("id") == Some(id))
                .unwrap()
                .descendants()
                .find(|n| n.has_tag_name("rect"))
                .unwrap();
            for (attr, value) in [
                ("x", left),
                ("y", top + page_padding),
                ("width", right - left),
                ("height", bottom - top),
            ] {
                assert_eq!(rect.attribute(attr).unwrap().parse::<f64>().unwrap(), value);
            }
        }
    }
    assert!(!page.svg.contains("<image"));
    #[cfg(feature = "pdf")]
    {
        let pdf =
            crate::render_document_pdf(document, &Default::default(), &Default::default()).unwrap();
        let pdf = lopdf::Document::load_mem(&pdf).unwrap();
        assert!(!pdf.objects.values().any(|object| {
            object.as_stream().is_ok_and(|stream| {
                stream
                    .dict
                    .get(b"Subtype")
                    .is_ok_and(|value| value.as_name().is_ok_and(|name| name == b"Image"))
            })
        }));
        let page = pdf.get_pages().keys().copied().next().unwrap();
        let source = pdf.extract_text(&[page]).unwrap();
        for text in ["AV", "To", "last", "A\u{301}B"] {
            assert!(source.contains(text), "{source:?}");
        }
    }
    assert_eq!(document.metadata.note_text, original);
}
