use crate::{Color, RichTextBox, RichTextParagraph, RichTextParagraphType};

pub(in crate::render::text) fn cell_text(text: &str, size: f32) -> RichTextBox {
    RichTextBox {
        color: Some(Color {
            r: 37,
            g: 37,
            b: 37,
        }),
        font_size: Some(size),
        paragraphs: vec![RichTextParagraph {
            kind: RichTextParagraphType::Alignment,
            start_paragraph: 0,
            end_paragraph: 1,
            payload: 2_u32.to_le_bytes().to_vec(),
        }],
        gravity: Some(0),
        ..crate::render::tests::plain_text(text)
    }
}
