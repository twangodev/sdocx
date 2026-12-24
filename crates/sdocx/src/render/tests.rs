mod highlighter_composition;
mod images;
mod line_gradients;
#[cfg(feature = "serde")]
mod options;
mod pdf_background;
mod radial_line_gradients;
mod stroke_fixtures;
mod svg_pages;
mod text_markup;
mod themes;

use super::{RenderOptions, render_document_svg, render_layout_page_replay_svg};
pub(super) use crate::ink::test_strokes::inkpen2_color_stroke;
use crate::{
    BoundingBox, Color, Document, DocumentMetadata, Page, Point, RichTextBox, Stroke,
    layout_document,
};
#[cfg(feature = "serde")]
pub(super) use stroke_fixtures::fountain_color_stroke;
pub(super) use stroke_fixtures::{inkpen_v1_stroke, marker, oblique_saved_stroke};

pub(super) fn assert_empty_replay_stroke(svg: &str) {
    let tree = roxmltree::Document::parse(svg).unwrap();
    let mut groups = tree
        .descendants()
        .filter(|node| node.has_attribute("data-replay-stroke"));
    let group = groups
        .next()
        .expect("a skipped stroke keeps its timeline entry");
    assert_eq!(group.attribute("data-replay-stroke"), Some("0"));
    assert!(!group.has_children());
    assert!(groups.next().is_none());
}

pub(super) fn document(page: Page) -> Document {
    Document {
        pages: vec![page],
        metadata: DocumentMetadata {
            default_page_dimensions: Some((1080, 1527)),
            orientation: Some(0),
            ..DocumentMetadata::default()
        },
    }
}

pub(super) fn page_with_uncolored_stroke() -> Page {
    Page {
        uuid: "page".into(),
        width: 100,
        height: 100,
        content_bbox: BoundingBox::default(),
        background_color: None,
        template: None,
        background: Default::default(),
        objects: vec![
            Stroke {
                rendering: None,
                bbox: BoundingBox::default(),
                points: vec![Point { x: 1.0, y: 1.0 }, Point { x: 9.0, y: 9.0 }],
                pressures: Vec::new(),
                timestamps: Vec::new(),
                tilts: Vec::new(),
                orientations: Vec::new(),
                color: None,
                pen_width: 2.0,
            }
            .into(),
        ],
    }
}

pub(super) fn plain_text(source: &str) -> RichTextBox {
    RichTextBox {
        text_area_type: None,
        bbox: Default::default(),
        rotation_degrees: None,
        text: source.into(),
        color: None,
        highlight_color: None,
        underline: false,
        font_size: None,
        runs: Vec::new(),
        spans: Vec::new(),
        paragraphs: Vec::new(),
        object_spans: Vec::new(),
        text_sections: Vec::new(),
        margins: None,
        gravity: None,
    }
}

pub(super) fn theme_test_text() -> RichTextBox {
    RichTextBox {
        bbox: BoundingBox {
            x_min: 10.,
            y_min: 20.,
            x_max: 95.,
            y_max: 90.,
        },
        color: Some(Color { r: 0, g: 0, b: 0 }),
        font_size: Some(12.),
        ..plain_text("visible")
    }
}

pub(super) fn render_objects(objects: Vec<crate::PageObject>, replay: bool) -> String {
    let mut page = page_with_uncolored_stroke();
    page.objects = objects;
    let document = document(page);
    if replay {
        let layout = layout_document(&document);
        render_layout_page_replay_svg(&document, &layout, 0, &RenderOptions::default())
            .unwrap()
            .svg
    } else {
        render_document_svg(&document, &RenderOptions::default())[0]
            .svg
            .clone()
    }
}

pub(super) fn rasterize_svg(svg: &str) -> resvg::tiny_skia::Pixmap {
    let tree = resvg::usvg::Tree::from_str(svg, &Default::default()).unwrap();
    let size = tree.size().to_int_size();
    let mut pixels = resvg::tiny_skia::Pixmap::new(size.width(), size.height()).unwrap();
    resvg::render(&tree, Default::default(), &mut pixels.as_mut());
    pixels
}

#[cfg(feature = "pdf")]
pub(super) fn pdf_object_dictionary(object: &lopdf::Object) -> Option<&lopdf::Dictionary> {
    match object {
        lopdf::Object::Stream(stream) => Some(&stream.dict),
        lopdf::Object::Dictionary(dict) => Some(dict),
        _ => None,
    }
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}
