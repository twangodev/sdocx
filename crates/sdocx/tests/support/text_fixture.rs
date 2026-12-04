use sdocx::{BoundingBox, RichTextBox};

pub(crate) fn plain_text(source: &str, bbox: BoundingBox, font_size: f32) -> RichTextBox {
    RichTextBox {
        text_area_type: None,
        bbox,
        rotation_degrees: None,
        text: source.into(),
        color: None,
        highlight_color: None,
        underline: false,
        font_size: Some(font_size),
        runs: Vec::new(),
        spans: Vec::new(),
        paragraphs: Vec::new(),
        object_spans: Vec::new(),
        text_sections: Vec::new(),
        margins: None,
        gravity: None,
    }
}
