#![cfg(all(feature = "render", feature = "serde"))]

#[path = "support/render_page.rs"]
mod render_page;

#[path = "support/table_fixture.rs"]
mod table_fixture;

#[path = "support/svg_geometry.rs"]
mod svg_geometry;

#[path = "support/text_fixture.rs"]
mod text_fixture;

#[path = "support/svg_fonts.rs"]
mod svg_fonts;

use base64::Engine;
use render_page::preview_and_replay;
use sdocx::fonts::FontBook;
use sdocx::{
    BoundingBox, Color, Document, DocumentMetadata, MediaAsset, ObjectDiagnosticKind,
    ObjectSpanLayoutConstraint, ObjectSpanLayoutOption, ObjectType, Page, PageElement, PlacedImage,
    RenderedPage, RichTextBox, RichTextCodeBlock, RichTextObjectContent, RichTextObjectSpan,
    RichTextParagraph, RichTextParagraphType,
};
use svg_geometry::{inherited_position, tspan_text};
use text_fixture::bounds_at;

fn text(source: &str, density: u32) -> RichTextBox {
    RichTextBox {
        color: Some(Color { r: 0, g: 0, b: 0 }),
        ..text_fixture::plain_text(source, BoundingBox::default(), 45.0 / density as f32)
    }
}

fn object(anchor: i32, content: RichTextObjectContent) -> RichTextObjectSpan {
    let object_type = match &content {
        RichTextObjectContent::Image(_) => ObjectType::Image,
        RichTextObjectContent::CodeBlock(_) => ObjectType::CodeBlock,
        RichTextObjectContent::Table(_) => ObjectType::Table,
        _ => panic!("unsupported test object"),
    };
    RichTextObjectSpan {
        object_type,
        object_data: Vec::new(),
        content: Some(content),
        text_index_utf16: anchor,
        layout_option: ObjectSpanLayoutOption::Inline,
        layout_constraint: ObjectSpanLayoutConstraint::Normal,
    }
}

fn image(anchor: i32, bbox: BoundingBox) -> RichTextObjectSpan {
    object(
        anchor,
        RichTextObjectContent::Image(Box::new(
            serde_json::from_value::<PlacedImage>(serde_json::json!({
                "bbox": bbox, "rotation_degrees": null, "media_id": null, "media_index": 0,
                "crop_rect": null, "original_bbox": null, "border_media_id": null,
                "original_media_id": null
            }))
            .unwrap(),
        )),
    )
}

fn code(anchor: i32, child: RichTextBox) -> RichTextObjectSpan {
    object(
        anchor,
        RichTextObjectContent::CodeBlock(Box::new(RichTextCodeBlock {
            bbox: bounds_at(-31.0, -19.0, 600.0, 300.0),
            rotation_degrees: None,
            title: None,
            body: Some(child),
        })),
    )
}

fn table(anchor: i32, child: RichTextBox) -> RichTextObjectSpan {
    let frame = bounds_at(-31.0, -19.0, 600.0, 180.0);
    object(
        anchor,
        RichTextObjectContent::Table(Box::new(table_fixture::single_cell_table(
            frame, 600.0, 180.0, child,
        ))),
    )
}

fn document(mut content: RichTextBox, width: u32, density: u32, flow: bool) -> Document {
    if !flow {
        content.bbox = bounds_at(10.0, 20.0, f64::from(width), 1200.0);
    }
    Document {
        metadata: DocumentMetadata {
            default_page_dimensions: Some((360 * density, 1400 * density)),
            orientation: Some(0),
            media_assets: vec![MediaAsset {
                name: "media/bidi.png".into(), archive_id: None, mime_type: "image/png".into(),
                data: base64::engine::general_purpose::STANDARD.decode(
                    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC"
                ).unwrap(),
            }],
            ..Default::default()
        },
        pages: vec![Page {
            uuid: "vector-bidi-objects".into(), width: width + 96, height: 1400,
            content_bbox: content.bbox,
            background_color: Some(Color { r: 255, g: 255, b: 255 }),
            template: None, background: Default::default(),
            objects: vec![PageElement::TextBox(content).into()],
        }],
    }
}

fn assert_supported(page: &RenderedPage, xml: &roxmltree::Document<'_>, expected: &str) {
    assert_eq!(tspan_text(xml), expected);
    assert!(
        page.object_diagnostics.is_empty() && page.text_diagnostics.is_empty(),
        "object diagnostics {:?}, text diagnostics {:?}",
        page.object_diagnostics,
        page.text_diagnostics
    );
}

#[derive(Debug)]
struct Glyph {
    text: String,
    x: f64,
    y: f64,
}

fn glyphs(page: &RenderedPage) -> Vec<Glyph> {
    let mut glyphs = Vec::new();
    svg_fonts::for_each_glyph(&page.svg, &FontBook::default(), |text, glyph| {
        let transform = text.abs_transform().pre_concat(glyph.transform());
        glyphs.push(Glyph {
            text: glyph.text.clone(),
            x: f64::from(transform.tx),
            y: f64::from(transform.ty),
        });
    });
    glyphs
}

fn glyph<'a>(glyphs: &'a [Glyph], character: &str) -> &'a Glyph {
    glyphs
        .iter()
        .find(|glyph| glyph.text == character)
        .unwrap_or_else(|| panic!("missing {character:?}: {glyphs:?}"))
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 0.0001, "{actual} != {expected}");
}

#[test]
fn inline_images_follow_native_visual_order_and_context_specific_margins() {
    for density in [1, 3] {
        for flow in [false, true] {
            for (left, top) in [(0.0, 0.0), (13.0, 25.0), (-31.0, -19.0)] {
                let mut content = text("A\u{202e}B\u{fffc}C\u{202c}D", density);
                content
                    .object_spans
                    .push(image(3, bounds_at(left, top, 20.0, 12.0)));
                for page in preview_and_replay(&document(content, 900, density, flow)) {
                    let xml = roxmltree::Document::parse(&page.svg).unwrap();
                    let image = xml
                        .descendants()
                        .find(|node| node.has_tag_name("image"))
                        .unwrap();
                    let actual = glyphs(&page);
                    let origin = glyph(&actual, "A").x;
                    let margin = if flow { 4.0 * f64::from(density) } else { 0.0 };
                    close(
                        inherited_position(image).0,
                        origin + 58.64501953125 + margin,
                    );
                    close(glyph(&actual, "C").x, origin + 29.35546875);
                    close(
                        glyph(&actual, "B").x,
                        origin + 78.64501953125 + 2.0 * margin,
                    );
                    close(glyph(&actual, "D").x, origin + 106.66015625 + 2.0 * margin);
                    close(inherited_position(image).1 + 12.0, glyph(&actual, "A").y);
                    assert_supported(&page, &xml, "A\u{202e}BC\u{202c}D");
                    #[cfg(feature = "pdf")]
                    if density == 1 && left < 0.0 {
                        assert_pdf_image(&page, flow);
                    }
                }
            }
        }
    }
}

#[test]
fn multiple_images_reverse_visually_while_retaining_logical_child_order() {
    for density in [1, 3] {
        for flow in [false, true] {
            let mut content = text("A\u{202e}B\u{fffc}\u{fffc}C\u{202c}D", density);
            content.object_spans = vec![
                image(3, bounds_at(13.0, 25.0, 20.0, 12.0)),
                image(4, bounds_at(-31.0, -19.0, 30.0, 12.0)),
            ];
            for page in preview_and_replay(&document(content, 900, density, flow)) {
                let xml = roxmltree::Document::parse(&page.svg).unwrap();
                let images = xml
                    .descendants()
                    .filter(|node| node.has_tag_name("image"))
                    .collect::<Vec<_>>();
                assert_eq!(images.len(), 2);
                assert_eq!(
                    images
                        .iter()
                        .map(|node| node.attribute("width").unwrap().parse::<f64>().unwrap())
                        .collect::<Vec<_>>(),
                    [20.0, 30.0]
                );
                let actual = glyphs(&page);
                let origin = glyph(&actual, "A").x;
                let margin = if flow { 4.0 * f64::from(density) } else { 0.0 };
                close(
                    inherited_position(images[1]).0,
                    origin + 58.64501953125 + margin,
                );
                close(
                    inherited_position(images[0]).0,
                    origin + 88.64501953125 + 3.0 * margin,
                );
                close(
                    glyph(&actual, "B").x,
                    origin + 108.64501953125 + 4.0 * margin,
                );
                close(glyph(&actual, "D").x, origin + 136.66015625 + 4.0 * margin);
                assert_supported(&page, &xml, "A\u{202e}BC\u{202c}D");
            }
        }
    }
}

#[test]
fn wrapping_filters_objects_into_the_retained_paragraph_order() {
    let mut content = text("A\u{202e}B\u{fffc}C\u{202c}D", 1);
    content
        .object_spans
        .push(image(3, bounds_at(-31.0, -19.0, 20.0, 12.0)));
    for page in preview_and_replay(&document(content, 85, 1, false)) {
        let xml = roxmltree::Document::parse(&page.svg).unwrap();
        let image = xml
            .descendants()
            .find(|node| node.has_tag_name("image"))
            .unwrap();
        let actual = glyphs(&page);
        let first = glyph(&actual, "A");
        close(inherited_position(image).0, first.x + 29.35546875);
        close(glyph(&actual, "B").x, first.x + 49.35546875);
        close(glyph(&actual, "C").x, first.x);
        close(glyph(&actual, "D").x, first.x + 29.28955078125);
        close(glyph(&actual, "C").y - first.y, 60.75);
        assert_supported(&page, &xml, "A\u{202e}BC\u{202c}D");
    }
}

#[test]
fn justification_expands_visual_spaces_without_expanding_object_margins() {
    for flow in [false, true] {
        let mut content = text("A\u{202e}B \u{fffc}C\u{202c}D", 1);
        content.paragraphs.push(RichTextParagraph {
            kind: RichTextParagraphType::Alignment,
            start_paragraph: 0,
            end_paragraph: 1,
            payload: 3_u32.to_le_bytes().to_vec(),
        });
        content
            .object_spans
            .push(image(4, bounds_at(-31.0, -19.0, 20.0, 12.0)));
        for page in preview_and_replay(&document(content, 300, 1, flow)) {
            let xml = roxmltree::Document::parse(&page.svg).unwrap();
            let image = xml
                .descendants()
                .find(|node| node.has_tag_name("image"))
                .unwrap();
            let actual = glyphs(&page);
            let origin = glyph(&actual, "A").x;
            close(glyph(&actual, "C").x, origin + 29.35546875);
            close(
                inherited_position(image).0,
                origin + 58.64501953125 + if flow { 4.0 } else { 0.0 },
            );
            close(glyph(&actual, "B").x, origin + 242.4755859375);
            close(glyph(&actual, "D").x, origin + 270.49072265625);
            assert_supported(&page, &xml, "A\u{202e}B C\u{202c}D");
        }
    }
}

#[test]
fn nested_code_and_table_frames_keep_zero_inline_margins() {
    for density in [1, 3] {
        for container in [code as fn(i32, RichTextBox) -> RichTextObjectSpan, table] {
            let mut child = text("A\u{202e}B\u{fffc}C\u{202c}D", density);
            child
                .object_spans
                .push(image(3, bounds_at(-31.0, -19.0, 20.0, 12.0)));
            let mut parent = text("\u{fffc}", density);
            parent.object_spans.push(container(0, child));
            for flow in [false, true] {
                for page in preview_and_replay(&document(parent.clone(), 900, density, flow)) {
                    let xml = roxmltree::Document::parse(&page.svg).unwrap();
                    let image = xml
                        .descendants()
                        .find(|node| node.has_tag_name("image"))
                        .unwrap();
                    let actual = glyphs(&page);
                    let origin = glyph(&actual, "A").x;
                    close(inherited_position(image).0, origin + 58.64501953125);
                    close(glyph(&actual, "B").x, origin + 78.64501953125);
                    close(glyph(&actual, "C").x, origin + 29.35546875);
                    assert_supported(&page, &xml, "A\u{202e}BC\u{202c}D");
                }
            }
        }
    }
}

#[test]
fn valid_code_and_table_children_follow_parent_rtl_object_placement() {
    for (container, width, placed_child_x, flow_child_x) in [
        (
            code as fn(i32, RichTextBox) -> RichTextObjectSpan,
            600.0,
            84.64501953125,
            126.64501953125,
        ),
        (table, 601.0, 68.0, 110.0),
    ] {
        for flow in [false, true] {
            let mut parent = text("A\u{202e}B\u{fffc}C\u{202c}D", 1);
            parent.object_spans.push(container(3, text("K", 1)));
            for page in preview_and_replay(&document(parent, 900, 1, flow)) {
                let actual = glyphs(&page);
                let margin = if flow { 4.0 } else { 0.0 };
                let offsets = [
                    ("A", 0.0),
                    ("B", 58.64501953125 + width + 2.0 * margin),
                    ("C", 29.35546875),
                    ("D", 86.66015625 + width + 2.0 * margin),
                ];
                let svg_origin = glyph(&actual, "A").x;
                for (character, x) in offsets {
                    close(glyph(&actual, character).x, svg_origin + x);
                }
                let child_x = if flow { flow_child_x } else { placed_child_x };
                close(glyph(&actual, "K").x, child_x);
                let xml = roxmltree::Document::parse(&page.svg).unwrap();
                let expected = "A\u{202e}BC\u{202c}DK";
                assert_supported(&page, &xml, expected);
                #[cfg(feature = "pdf")]
                {
                    let pdf = read_svg_pdf(&page);
                    assert_pdf_source(&pdf, expected, "ABCDK");
                    assert_eq!(pdf.image_resources, 0);
                    assert!(pdf.images.is_empty());
                    let origin = if flow { 48.0 } else { 10.0 };
                    for (character, x) in offsets {
                        close(pdf_glyph_position(&pdf, character).0, origin + x);
                    }
                    close(pdf_glyph_position(&pdf, "K").0, child_x);
                }
            }
        }
    }
}

#[test]
fn rejected_code_retains_its_replacement_and_typed_recovery_diagnostic() {
    for flow in [false, true] {
        let mut parent = text("A\u{202e}B\u{fffc}C\u{202c}D", 1);
        let mut child = text("K", 1);
        child.margins = Some([0.0, -1000.0, 0.0, 0.0]);
        parent.object_spans.push(code(3, child));
        for page in preview_and_replay(&document(parent, 900, 1, flow)) {
            let xml = roxmltree::Document::parse(&page.svg).unwrap();
            assert_eq!(tspan_text(&xml), "A\u{202e}B\u{fffc}C\u{202c}D");
            assert!(
                page.object_diagnostics
                    .iter()
                    .any(|issue| issue.anchor_utf16 == 3
                        && issue.kind == ObjectDiagnosticKind::InvalidBounds)
            );
            assert!(
                !xml.descendants()
                    .any(|node| node.attribute("data-sdocx-object") == Some("code-block"))
            );
        }
    }
}

#[cfg(feature = "pdf")]
#[path = "support/pdf_geometry.rs"]
mod pdf_geometry;

#[cfg(feature = "pdf")]
fn read_svg_pdf(page: &RenderedPage) -> pdf_geometry::PdfGeometry {
    let bytes =
        sdocx::render_svg_pages_pdf(std::slice::from_ref(page), &Default::default()).unwrap();
    pdf_geometry::read(&bytes, 96.0)
}

#[cfg(feature = "pdf")]
fn assert_pdf_source(pdf: &pdf_geometry::PdfGeometry, source: &str, visible: &str) {
    assert_eq!(pdf.source, source);
    assert_eq!(
        pdf.extracted_text
            .chars()
            .filter(|character| visible.contains(*character))
            .collect::<String>(),
        visible
    );
    assert!(pdf.actual_text.iter().any(|text| text.contains('\u{202c}')));
}

#[cfg(feature = "pdf")]
fn pdf_glyph_position(pdf: &pdf_geometry::PdfGeometry, character: &str) -> (f64, f64) {
    let (_, x, y) = pdf
        .text
        .iter()
        .find(|(text, _, _)| text == character)
        .unwrap();
    (*x, *y)
}

#[cfg(feature = "pdf")]
fn assert_pdf_image(page: &RenderedPage, flow: bool) {
    let pdf = read_svg_pdf(page);
    assert_pdf_source(&pdf, "A\u{202e}BC\u{202c}D", "ABCD");
    assert_eq!(pdf.image_resources, 1);
    assert_eq!(pdf.images.len(), 1);
    let origin = if flow { 48.0 } else { 10.0 };
    let margin = if flow { 4.0 } else { 0.0 };
    let baseline = pdf_glyph_position(&pdf, "A").1;
    for (character, x) in [
        ("A", 0.0),
        ("B", 78.64501953125 + 2.0 * margin),
        ("C", 29.35546875),
        ("D", 106.66015625 + 2.0 * margin),
    ] {
        let (actual_x, y) = pdf_glyph_position(&pdf, character);
        close(actual_x, origin + x);
        close(y, baseline);
    }
    let [left, top, right, bottom] = pdf.images[0];
    close(left, origin + 58.64501953125 + margin);
    close(right - left, 20.0);
    close(bottom - top, 12.0);
    close(bottom, baseline);
}
