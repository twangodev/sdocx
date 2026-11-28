//! Text slicing only: character ranges select content, UTF-16 offsets select
//! native style and object records, and native paragraph ordinals select styles.
//! Page capture and object placement remain the layout owner's responsibility.

use std::ops::Range;

use crate::RichTextBox;
use crate::text_index::TextIndex;

pub(super) struct IndexedTextSlice<'a> {
    text: &'a str,
    characters: Range<usize>,
    utf16: Range<u32>,
    paragraphs: Range<u32>,
    length_utf16: i32,
}

impl<'a> IndexedTextSlice<'a> {
    pub(super) fn new(index: &TextIndex<'a>, characters: Range<usize>) -> Option<Self> {
        let text = index.slice(characters.clone())?;
        let utf16 = index.char_to_utf16(characters.start)?..index.char_to_utf16(characters.end)?;
        let length_utf16 = i32::try_from(utf16.end.checked_sub(utf16.start)?).ok()?;
        let first_paragraph = index.paragraph_index(characters.start)?;
        let past_last_paragraph = index.paragraph_index(characters.end)?.checked_add(1)?;
        Some(Self {
            text,
            characters,
            utf16,
            paragraphs: first_paragraph..past_last_paragraph,
            length_utf16,
        })
    }
}

impl RichTextBox {
    /// Return a logical character-indexed slice with intersecting style records rebased.
    /// Font carets at either boundary retain their original interval policy.
    pub fn slice_chars(&self, range: Range<usize>) -> Option<Self> {
        self.slice_indexed(&TextIndex::new(&self.text), range)
    }

    pub(super) fn slice_indexed(&self, index: &TextIndex<'_>, range: Range<usize>) -> Option<Self> {
        Some(self.copy_indexed_slice(index, IndexedTextSlice::new(index, range)?))
    }

    pub(super) fn copy_indexed_slice(
        &self,
        index: &TextIndex<'_>,
        slice: IndexedTextSlice<'_>,
    ) -> Self {
        let runs = self
            .runs
            .iter()
            .filter_map(|run| {
                if run.start >= run.end || run.end > index.len() {
                    return None;
                }
                let start = run.start.max(slice.characters.start);
                let end = run.end.min(slice.characters.end);
                (start < end).then(|| crate::types::RichTextRun {
                    start: start - slice.characters.start,
                    end: end - slice.characters.start,
                    bold: run.bold,
                    italic: run.italic,
                })
            })
            .collect();
        let spans = self
            .spans
            .iter()
            .filter_map(|span| slice_span(span, index, slice.utf16.clone()))
            .collect();
        let paragraphs = self
            .paragraphs
            .iter()
            .filter_map(|paragraph| {
                let start = paragraph.start_paragraph.max(slice.paragraphs.start);
                let end = paragraph.end_paragraph.min(slice.paragraphs.end);
                (start < end).then(|| {
                    let mut paragraph = paragraph.clone();
                    paragraph.start_paragraph = start - slice.paragraphs.start;
                    paragraph.end_paragraph = end - slice.paragraphs.start;
                    paragraph
                })
            })
            .collect();
        let object_spans = self
            .object_spans
            .iter()
            .filter_map(|object_span| {
                let index = u32::try_from(object_span.text_index_utf16).ok()?;
                slice.utf16.contains(&index).then(|| {
                    let mut object_span = object_span.clone();
                    object_span.text_index_utf16 =
                        i32::try_from(index - slice.utf16.start).unwrap_or(i32::MAX);
                    object_span
                })
            })
            .collect();

        let text = slice.text.to_owned();
        let text_sections = vec![crate::types::RichTextSection {
            start_utf16: 0,
            length_utf16: slice.length_utf16,
        }];
        Self {
            text_area_type: self.text_area_type,
            bbox: self.bbox,
            rotation_degrees: self.rotation_degrees,
            text,
            color: self.color,
            highlight_color: self.highlight_color,
            underline: self.underline,
            font_size: self.font_size,
            runs,
            spans,
            paragraphs,
            object_spans,
            text_sections,
            margins: self.margins,
            gravity: self.gravity,
        }
    }
}

fn slice_span(
    span: &crate::RichTextSpan,
    index: &TextIndex<'_>,
    range: Range<u32>,
) -> Option<crate::RichTextSpan> {
    if span.start_utf16 > span.end_utf16
        || index.utf16_to_char(span.start_utf16).is_none()
        || index.utf16_to_char(span.end_utf16).is_none()
    {
        return None;
    }
    let start = span.start_utf16.max(range.start);
    let end = span.end_utf16.min(range.end);
    let font_caret = span.start_utf16 == span.end_utf16
        && span.kind == crate::RichTextSpanType::FontSize
        && range.start <= span.start_utf16
        && span.start_utf16 <= range.end;
    (start < end || font_caret).then(|| {
        let mut span = span.clone();
        span.start_utf16 = start - range.start;
        span.end_utf16 = end - range.start;
        span
    })
}
