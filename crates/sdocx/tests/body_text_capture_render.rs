#![cfg(feature = "render")]

#[path = "support/text_fixture.rs"]
mod text_fixture;

#[path = "support/render_page.rs"]
mod render_page;
#[path = "support/svg_geometry.rs"]
mod svg_geometry;

use base64::Engine;
use render_page::render;
use sdocx::{
    BoundingBox, Document, DocumentMetadata, ObjectSpanLayoutConstraint, ObjectSpanLayoutOption,
    ObjectType, Page, PageElement, PageObjectContent, RichTextBox, RichTextCodeBlock,
    RichTextObjectContent, RichTextObjectSpan, RichTextSection,
};
use svg_geometry::{svg_position, svg_text};
use text_fixture::font_name;

fn document(styled: bool) -> Document {
    let body = RichTextBox {
        spans: if styled {
            vec![
                font_name(0, 5, "Unavailable First Face"),
                font_name(6, 12, "Roboto Mono"),
            ]
        } else {
            Vec::new()
        },
        text_sections: vec![
            RichTextSection {
                start_utf16: 0,
                length_utf16: 6,
            },
            RichTextSection {
                start_utf16: 5,
                length_utf16: 8,
            },
        ],
        ..text_fixture::plain_text("First\nSecond\n", BoundingBox::default(), 10.0)
    };
    Document {
        pages: (0..2)
            .map(|index| Page {
                uuid: format!("capture-page-{index}"),
                width: 360,
                height: 40,
                content_bbox: BoundingBox {
                    x_min: 0.0,
                    y_min: 0.0,
                    x_max: 360.0,
                    y_max: 40.0,
                },
                background_color: None,
                template: None,
                background: Default::default(),
                objects: Vec::new(),
            })
            .collect(),
        metadata: DocumentMetadata {
            note_text: Some(body),
            page_mode: Some(0),
            orientation: Some(0),
            default_page_dimensions: Some((360, 40)),
            flow_page_padding: Some((10, 0)),
            ..Default::default()
        },
    }
}

fn assert_visible_line(page: &sdocx::RenderedPage, expected: &str, source_page: usize) {
    assert_eq!(svg_text(&page.svg), expected);
    assert_eq!(page.source_page_index, source_page);
    let xml = roxmltree::Document::parse(&page.svg).unwrap();
    let spans: Vec<_> = xml
        .descendants()
        .filter(|node| node.has_tag_name("tspan"))
        .collect();
    assert_eq!(spans.len(), 1);
    assert_eq!(svg_position(spans[0]), (10.0, 20.0));
}

fn font_css(svg: &str) -> Vec<String> {
    roxmltree::Document::parse(svg)
        .unwrap()
        .descendants()
        .filter(|node| node.has_tag_name("style"))
        .filter_map(|node| node.text())
        .map(str::to_owned)
        .collect()
}

#[test]
fn grouped_capture_emits_only_its_requested_viewport() {
    let doc = document(false);
    let layout = sdocx::layout_document(&doc);
    assert_eq!(layout.pages.len(), 2);
    let capture = layout.pages[1]
        .body_text_slice()
        .unwrap()
        .capture_window
        .as_ref()
        .unwrap();
    assert_eq!(capture.first_page_index, 0);
    assert_eq!(capture.requested_page_index, 1);
    assert_eq!(capture.source_range, 0..13);
    let fonts = sdocx::fonts::FontBook::default();
    // Native bands around 0/40/80 shift 10px-font baselines to 20 and 60.
    // The second viewport removes 40 from the retained second-line baseline.
    for replay in [false, true] {
        let second = render(&doc, &layout, 1, replay, &fonts);
        assert_visible_line(&second, "Second", 1);
        let first = render(&doc, &layout, 0, replay, &fonts);
        assert_visible_line(&first, "First", 0);
    }
}

#[test]
fn offscreen_font_fallback_diagnostics_and_faces_do_not_leak_into_the_requested_page() {
    let doc = document(true);
    let layout = sdocx::layout_document(&doc);
    let mut debugger = layout.clone();
    debugger.pages = vec![layout.pages[1].clone()];
    let fonts = sdocx::fonts::FontBook::default();
    for replay in [false, true] {
        let second = render(&doc, &layout, 1, replay, &fonts);
        assert_visible_line(&second, "Second", 1);
        assert_eq!(
            second.text_diagnostics,
            [sdocx::TextDiagnostic {
                kind: sdocx::TextDiagnosticKind::UnsupportedMeasurementFont,
                family: "Roboto Mono".into(),
                codepoints: vec![83, 99, 100, 101, 110, 111],
            }],
        );
        assert!(second.object_diagnostics.is_empty());
        let css = font_css(&second.svg);
        assert_eq!(css.len(), 1);
        assert_eq!(css[0].matches("@font-face").count(), 1);
        let selected = fonts.resolve("Roboto Mono", false, false).unwrap();
        assert!(css[0].contains(&format!("font-family:\"{}\";", selected.svg_family())));
        let encoded = css[0]
            .split_once("data:font/ttf;base64,")
            .unwrap()
            .1
            .split_once('"')
            .unwrap()
            .0;
        assert_eq!(
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .unwrap(),
            include_bytes!("../assets/fonts/RobotoMono-Regular.ttf")
        );
        let first = render(&doc, &layout, 0, replay, &fonts);
        assert_visible_line(&first, "First", 0);
        assert_eq!(first.text_diagnostics.len(), 1);
        assert_eq!(
            first.text_diagnostics[0].kind,
            sdocx::TextDiagnosticKind::UnavailableFamily
        );
        assert_eq!(first.text_diagnostics[0].family, "Unavailable First Face");
        assert_eq!(render(&doc, &debugger, 0, replay, &fonts), second);
    }
}

#[test]
fn edited_or_removed_body_objects_are_not_resurrected_from_capture_metadata() {
    let doc = document(true);
    let layout = sdocx::layout_document(&doc);
    let fonts = sdocx::fonts::FontBook::default();
    let mut edited = layout.clone();
    let index = edited.pages[1].body_text_slice().unwrap().object_index;
    let PageObjectContent::Element(PageElement::TextBox(body)) =
        &mut edited.pages[1].page.objects[index].content
    else {
        panic!()
    };
    body.text = "Edited".into();
    let mut removed = layout.clone();
    removed.pages[1].page.objects.clear();
    for replay in [false, true] {
        assert_eq!(
            svg_text(&render(&doc, &edited, 1, replay, &fonts).svg),
            "Edited"
        );
        let empty = render(&doc, &removed, 1, replay, &fonts);
        assert_eq!(svg_text(&empty.svg), "");
        assert!(empty.text_diagnostics.is_empty());
        assert!(font_css(&empty.svg).is_empty());
    }
}

#[cfg(feature = "pdf")]
#[test]
fn capture_pdf_contains_only_selectable_visible_text_and_its_embedded_face() {
    let doc = document(true);
    let layout = sdocx::layout_document(&doc);
    let fonts = sdocx::fonts::FontBook::default();
    for replay in [false, true] {
        let page = render(&doc, &layout, 1, replay, &fonts);
        assert_visible_line(&page, "Second", 1);
        let bytes = sdocx::render_svg_pages_pdf(&[page], &Default::default()).unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        assert_eq!(
            pdf.extract_text(&[1]).unwrap().replace(['\n', ' '], ""),
            "Second"
        );
        let mut font_names = Vec::new();
        for object in pdf.objects.values() {
            if let Ok(stream) = object.as_stream() {
                assert!(
                    !stream
                        .dict
                        .get(b"Subtype")
                        .is_ok_and(|value| value.as_name().is_ok_and(|name| name == b"Image"))
                );
            }
            if let Ok(dictionary) = object.as_dict()
                && dictionary
                    .get(b"Type")
                    .is_ok_and(|value| value.as_name().is_ok_and(|name| name == b"FontDescriptor"))
            {
                font_names.push(
                    std::str::from_utf8(dictionary.get(b"FontName").unwrap().as_name().unwrap())
                        .unwrap(),
                );
            }
        }
        assert_eq!(font_names.len(), 1);
        assert!(font_names[0].contains("RobotoMono"), "{:?}", font_names);
    }
}

fn code_capture_document(styled: bool) -> Document {
    let mut doc = document(false);
    for page in &mut doc.pages {
        page.height = 80;
        page.content_bbox.y_max = 80.0;
    }
    doc.metadata.default_page_dimensions = Some((360, 80));
    doc.metadata.flow_page_padding = Some((0, 0));
    let text = |value: &str| RichTextBox {
        text: value.into(),
        text_sections: Vec::new(),
        ..doc.metadata.note_text.as_ref().unwrap().clone()
    };
    let mut title = text("Hidden title");
    let mut body = text("A\nB\nC\nD");
    if styled {
        title.spans = vec![font_name(0, 12, "Unavailable Code Title")];
        body.spans = vec![font_name(0, 7, "Roboto Mono")];
    }
    let parent = doc.metadata.note_text.as_mut().unwrap();
    parent.text = "\u{fffc}\nEnd".into();
    parent.text_sections = vec![
        RichTextSection {
            start_utf16: 0,
            length_utf16: 2,
        },
        RichTextSection {
            start_utf16: 0,
            length_utf16: 5,
        },
    ];
    parent.object_spans.push(RichTextObjectSpan {
        object_type: ObjectType::CodeBlock,
        object_data: Vec::new(),
        content: Some(RichTextObjectContent::CodeBlock(Box::new(
            RichTextCodeBlock {
                bbox: BoundingBox {
                    x_min: 0.0,
                    y_min: 0.0,
                    x_max: 300.0,
                    y_max: 10.0,
                },
                rotation_degrees: None,
                title: Some(title),
                body: Some(body),
            },
        ))),
        text_index_utf16: 0,
        layout_option: ObjectSpanLayoutOption::Inline,
        layout_constraint: ObjectSpanLayoutConstraint::Normal,
    });
    doc
}

fn assert_visible_code_body(page: &sdocx::RenderedPage) {
    assert_eq!(page.source_page_index, 1);
    assert_eq!(svg_text(&page.svg), "CD");
    let xml = roxmltree::Document::parse(&page.svg).unwrap();
    let spans: Vec<_> = xml
        .descendants()
        .filter(|node| node.has_tag_name("tspan"))
        .collect();
    assert_eq!(spans.len(), 2);
    // Native chrome places the body 44px below the object. Four 13.5px lines
    // plus its bottom gap and padding give 118px, despite the saved 10px box.
    for (span, expected) in spans.into_iter().zip([(20.0, 11.001), (20.0, 24.501)]) {
        let actual = svg_position(span);
        assert!((actual.0 - expected.0).abs() < 1e-8, "{actual:?}");
        assert!((actual.1 - expected.1).abs() < 1e-8, "{actual:?}");
    }
    let panel = xml
        .descendants()
        .find(|node| node.has_tag_name("rect") && node.attribute("fill") == Some("#efefef"))
        .unwrap();
    assert_eq!(
        panel.attribute("width").unwrap().parse::<f64>().unwrap(),
        300.0
    );
    assert_eq!(
        panel.attribute("height").unwrap().parse::<f64>().unwrap(),
        118.0
    );
}

#[test]
fn visible_prepared_code_bounds_survive_an_offscreen_saved_reservation() {
    let doc = code_capture_document(false);
    let layout = sdocx::layout_document(&doc);
    let fonts = sdocx::fonts::FontBook::default();
    for replay in [false, true] {
        let page = render(&doc, &layout, 1, replay, &fonts);
        assert_visible_code_body(&page);
        assert!(page.text_diagnostics.is_empty());
        assert!(page.object_diagnostics.is_empty());
        #[cfg(feature = "pdf")]
        {
            let bytes = sdocx::render_svg_pages_pdf(&[page], &Default::default()).unwrap();
            let pdf = lopdf::Document::load_mem(&bytes).unwrap();
            assert_eq!(
                pdf.extract_text(&[1]).unwrap().replace(['\n', ' '], ""),
                "CD"
            );
        }
    }
}

#[test]
fn offscreen_code_title_does_not_leak_its_font_or_diagnostic_into_visible_body() {
    for title_source in ["Hidden title", "CD"] {
        let mut doc = code_capture_document(true);
        let Some(RichTextObjectContent::CodeBlock(code)) =
            doc.metadata.note_text.as_mut().unwrap().object_spans[0]
                .content
                .as_mut()
        else {
            panic!("code block")
        };
        let title = code.title.as_mut().unwrap();
        title.text = title_source.into();
        title.spans = vec![font_name(
            0,
            title_source.len() as u32,
            "Unavailable Code Title",
        )];
        let layout = sdocx::layout_document(&doc);
        let fonts = sdocx::fonts::FontBook::default();
        for replay in [false, true] {
            let page = render(&doc, &layout, 1, replay, &fonts);
            assert_visible_code_body(&page);
            assert_eq!(
                page.text_diagnostics,
                [sdocx::TextDiagnostic {
                    kind: sdocx::TextDiagnosticKind::UnsupportedMeasurementFont,
                    family: "Roboto Mono".into(),
                    codepoints: vec![67, 68],
                }],
            );
            let css = font_css(&page.svg);
            assert_eq!(css.len(), 1);
            assert_eq!(css[0].matches("@font-face").count(), 1);
            let selected = fonts.resolve("Roboto Mono", false, false).unwrap();
            assert!(css[0].contains(&format!("font-family:\"{}\";", selected.svg_family())));
            let first = render(&doc, &layout, 0, replay, &fonts);
            assert!(first.text_diagnostics.iter().any(|diagnostic| {
                diagnostic.kind == sdocx::TextDiagnosticKind::UnavailableFamily
                    && diagnostic.family == "Unavailable Code Title"
            }));
            assert_eq!(render(&doc, &layout, 1, replay, &fonts), page);
        }
    }
}

#[test]
fn child_text_diagnostics_follow_the_visible_lines_in_preview_and_replay() {
    use sdocx::{TextDiagnostic, TextDiagnosticKind};

    let fonts = sdocx::fonts::FontBook::default();
    for (source, monospace_space, visible, warned_page) in [
        ("A\nB\ne\u{301}\nQ", None, ["XAB", "e\u{301}Q"], 1),
        ("e\u{301}\nB\nC\nQ", None, ["Xe\u{301}B", "CQ"], 0),
        ("A\nB\n \nQ", Some(4), ["XAB", " Q"], 1),
        (" \nB\nC\nQ", Some(0), ["X B", "CQ"], 0),
    ] {
        let mut doc = code_capture_document(false);
        let Some(RichTextObjectContent::CodeBlock(code)) =
            doc.metadata.note_text.as_mut().unwrap().object_spans[0]
                .content
                .as_mut()
        else {
            panic!("expected a code block");
        };
        let title = code.title.as_mut().unwrap();
        title.text = "X".into();
        title.font_size = Some(1.0);
        let body = code.body.as_mut().unwrap();
        body.text = source.into();
        let issue = if let Some(index) = monospace_space {
            body.spans = vec![font_name(index, index + 1, "Roboto Mono")];
            TextDiagnostic {
                kind: TextDiagnosticKind::UnsupportedMeasurementFont,
                family: "Roboto Mono".into(),
                codepoints: vec![32],
            }
        } else {
            code.bbox.x_max = 33.0;
            TextDiagnostic {
                kind: TextDiagnosticKind::UnsupportedNativeWrapping,
                family: "native".into(),
                codepoints: vec![101, 769],
            }
        };

        let layout = sdocx::layout_document(&doc);
        for replay in [false, true] {
            for (index, expected_text) in visible.iter().enumerate() {
                let page = render(&doc, &layout, index, replay, &fonts);
                let expected = if index == warned_page {
                    std::slice::from_ref(&issue)
                } else {
                    &[]
                };
                assert_eq!(svg_text(&page.svg), *expected_text);
                assert_eq!(
                    page.text_diagnostics, expected,
                    "{source:?} on page {index} with replay {replay}"
                );
                assert!(page.object_diagnostics.is_empty());
            }
        }
    }
}

#[test]
fn native_wrap_fallback_retains_a_complete_combining_cluster_in_a_narrow_root_frame() {
    let mut doc = document(false);
    let mut content = doc.metadata.note_text.take().unwrap();
    content.text = "e\u{301}".into();
    content.text_sections.clear();
    content.bbox = BoundingBox {
        x_min: 0.0,
        y_min: 0.0,
        x_max: 1.0,
        y_max: 40.0,
    };
    doc.metadata = DocumentMetadata::default();
    doc.pages.truncate(1);
    doc.pages[0].objects = vec![PageElement::TextBox(content).into()];
    let layout = sdocx::layout_document(&doc);
    let fonts = sdocx::fonts::FontBook::default();
    for replay in [false, true] {
        let page = render(&doc, &layout, 0, replay, &fonts);
        assert_eq!(svg_text(&page.svg), "e\u{301}");
        assert_eq!(
            page.text_diagnostics,
            [sdocx::TextDiagnostic {
                kind: sdocx::TextDiagnosticKind::UnsupportedNativeWrapping,
                family: "native".into(),
                codepoints: vec![101, 769],
            }],
        );
    }
}
