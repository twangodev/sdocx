#![cfg(feature = "pdf")]

#[allow(dead_code)]
#[path = "support/pdf_glyphs.rs"]
mod pdf_glyphs;

#[path = "support/pdf_operators.rs"]
mod pdf_operators;

#[path = "support/text_fixture.rs"]
mod text_fixture;

use std::ops::Range;

use pdf_glyphs::{glyphs, outline};
use rustybuzz::ttf_parser::Face;
use sdocx::fonts::{FontBook, svg_font_resolver};
use sdocx::{
    BoundingBox, Color, Document, DocumentMetadata, Page, PageElement, PdfOptions, RichTextBox,
    RichTextSpan, RichTextSpanType, SpanIntervalType,
};

fn span(kind: RichTextSpanType, range: Range<u32>, payload: Vec<u8>) -> RichTextSpan {
    RichTextSpan {
        kind,
        start_utf16: range.start,
        end_utf16: range.end,
        interval_type: SpanIntervalType::ClosedOpen,
        payload,
    }
}

fn font_name(range: Range<u32>, name: &str) -> RichTextSpan {
    span(
        RichTextSpanType::FontName,
        range,
        [
            vec![0; 8],
            ((name.len() + 1) as u16).to_le_bytes().to_vec(),
            name.as_bytes().to_vec(),
            vec![0],
        ]
        .concat(),
    )
}

fn document() -> Document {
    let bbox = BoundingBox {
        x_min: 10.0,
        y_min: 20.0,
        x_max: 310.0,
        y_max: 220.0,
    };
    let text = RichTextBox {
        color: Some(Color { r: 0, g: 0, b: 0 }),
        spans: vec![
            font_name(1..2, "Roboto-Bold"),
            span(RichTextSpanType::Bold, 0..2, vec![1, 0]),
        ],
        ..text_fixture::plain_text("WW", bbox, 20.0)
    };
    Document {
        metadata: DocumentMetadata {
            default_page_dimensions: Some((400, 400)),
            ..Default::default()
        },
        pages: vec![Page {
            uuid: "physical-faces".into(),
            width: 400,
            height: 400,
            content_bbox: bbox,
            background_color: None,
            template: None,
            background: Default::default(),
            objects: vec![PageElement::TextBox(text).into()],
        }],
    }
}

fn collect_glyph_fonts(group: &usvg::Group, result: &mut Vec<usvg::fontdb::ID>) {
    for node in group.children() {
        match node {
            usvg::Node::Group(group) => collect_glyph_fonts(group, result),
            usvg::Node::Text(text) => {
                for span in text.layouted() {
                    result.extend(span.positioned_glyphs.iter().map(|glyph| glyph.font));
                }
            }
            _ => {}
        }
    }
}

fn glyph_fonts(svg: &str, options: &usvg::Options<'_>) -> Vec<usvg::fontdb::ID> {
    let tree = usvg::Tree::from_str(svg, options).unwrap();
    let mut result = Vec::new();
    collect_glyph_fonts(tree.root(), &mut result);
    result
}

#[test]
fn mixed_physical_faces_keep_selected_outlines_under_synthetic_bold() {
    let fonts = FontBook::default();
    let regular = fonts.resolve("Roboto", false, false).unwrap();
    let bold = fonts.resolve("Roboto", true, false).unwrap();
    assert_ne!(regular.svg_family(), bold.svg_family());
    let document = document();
    let page =
        sdocx::render_document_svg_with_fonts(&document, &Default::default(), &fonts).remove(0);
    let xml = roxmltree::Document::parse(&page.svg).unwrap();
    let spans: Vec<_> = xml
        .descendants()
        .filter(|node| node.has_tag_name("tspan") && node.text() == Some("W"))
        .collect();
    assert_eq!(spans.len(), 2);
    for (span, face) in spans.iter().zip([&regular, &bold]) {
        let family = svgtypes::parse_font_families(span.attribute("font-family").unwrap()).unwrap();
        assert_eq!(
            family[0],
            svgtypes::FontFamily::Named(face.svg_family().to_string())
        );
        assert_eq!(span.attribute("font-weight"), Some("bold"));
    }
    assert!(
        !xml.descendants()
            .any(|node| node.has_tag_name("image") || node.has_tag_name("foreignObject"))
    );
    let database = fonts.database();
    let options = usvg::Options {
        font_resolver: svg_font_resolver(&database),
        fontdb: database,
        ..Default::default()
    };
    assert_eq!(glyph_fonts(&page.svg, &options), [regular.id, bold.id]);
    let unbridged = usvg::Options {
        fontdb: fonts.database(),
        ..Default::default()
    };
    assert_eq!(glyph_fonts(&page.svg, &unbridged), [bold.id, bold.id]);

    let options = PdfOptions::from_font_book(&fonts);
    let exports = [
        (
            "document PDF",
            sdocx::render_document_pdf(&document, &Default::default(), &options).unwrap(),
        ),
        (
            "SVG PDF",
            sdocx::render_svg_pages_pdf(&[page], &options).unwrap(),
        ),
    ];
    let expected = [&regular, &bold].map(|face| {
        let parsed = Face::parse(face.bytes(), face.index).unwrap();
        outline(&parsed, parsed.glyph_index('W').unwrap().0)
    });
    assert_ne!(expected[0], expected[1]);
    for (route, bytes) in exports {
        let actual: Vec<_> = glyphs(&bytes)
            .into_iter()
            .map(|glyph| glyph.outline)
            .collect();
        assert_eq!(actual, expected, "{route}");
    }
}
