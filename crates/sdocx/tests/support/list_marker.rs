#[path = "text_fixture.rs"]
mod text_fixture;

use sdocx::{
    BoundingBox, Document, DocumentMetadata, Page, PageElement, RichTextParagraph,
    RichTextParagraphType,
};

fn paragraph(
    kind: RichTextParagraphType,
    words: impl IntoIterator<Item = u32>,
) -> RichTextParagraph {
    RichTextParagraph {
        kind,
        start_paragraph: 0,
        end_paragraph: 1,
        payload: words.into_iter().flat_map(u32::to_le_bytes).collect(),
    }
}

pub(super) fn document(
    page_id: &str,
    default_width: u32,
    left_padding: u32,
    bullet_words: [u32; 4],
    indent_level: Option<u32>,
) -> Document {
    let mut item = text_fixture::plain_text("item", BoundingBox::default(), 15.0);
    item.paragraphs
        .push(paragraph(RichTextParagraphType::Bullet, bullet_words));
    if let Some(level) = indent_level {
        item.paragraphs
            .push(paragraph(RichTextParagraphType::IndentLevel, [level, 1]));
    }

    Document {
        pages: vec![Page {
            uuid: page_id.into(),
            width: 1080,
            height: 1527,
            content_bbox: BoundingBox::default(),
            background_color: None,
            template: None,
            background: Default::default(),
            objects: vec![PageElement::TextBox(item).into()],
        }],
        metadata: DocumentMetadata {
            default_page_dimensions: Some((default_width, 1527)),
            orientation: Some(0),
            flow_page_padding: Some((left_padding, 0)),
            ..Default::default()
        },
    }
}
