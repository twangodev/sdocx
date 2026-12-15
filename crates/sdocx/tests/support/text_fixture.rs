#![allow(dead_code, reason = "Integration targets use different text fixtures.")]

use sdocx::{BoundingBox, RichTextBox, RichTextSpan, RichTextSpanType, SpanIntervalType};

pub(crate) fn bounds_at_origin(width: f64, height: f64) -> BoundingBox {
    bounds_at(0.0, 0.0, width, height)
}

pub(crate) fn bounds_at(left: f64, top: f64, width: f64, height: f64) -> BoundingBox {
    BoundingBox {
        x_min: left,
        y_min: top,
        x_max: left + width,
        y_max: top + height,
    }
}

pub(crate) fn plain_text(
    source: impl Into<String>,
    bbox: BoundingBox,
    font_size: f32,
) -> RichTextBox {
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

pub(crate) fn closed_span(
    kind: RichTextSpanType,
    start_utf16: u32,
    end_utf16: u32,
    payload: &[u8],
) -> RichTextSpan {
    RichTextSpan {
        kind,
        start_utf16,
        end_utf16,
        interval_type: SpanIntervalType::ClosedClosed,
        payload: payload.into(),
    }
}

pub(crate) fn font_name(start: u32, end: u32, family: &str) -> RichTextSpan {
    let mut payload = vec![0; 8];
    payload.extend(u16::try_from(family.len() + 1).unwrap().to_le_bytes());
    payload.extend(family.as_bytes());
    payload.push(0);
    closed_span(RichTextSpanType::FontName, start, end, &payload)
}
