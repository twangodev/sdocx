//! Inspection slices of the note body and their source for native layout.

use std::ops::Range;
use std::sync::Arc;

use super::source_identity::SourceSnapshot;
use super::text_slice::IndexedTextSlice;
use super::{
    BodyTextCaptureWindow, BodyTextReflow, BodyTextSlice, LayoutPage, omits_trailing_blank_page,
    same_text_source, stacked_page_height,
};
use crate::PageObjectContent;
use crate::model::text_index::TextIndex;
use crate::{
    Document, Page, PageElement, PageMode, RichTextBox, RichTextObjectContent,
    RichTextParagraphType,
};

pub(crate) fn rich_text_is_benign_blank(text: &RichTextBox) -> bool {
    // Native controls establish empty and LF-only text as not visible. Spaces,
    // tabs, CR, and other Unicode whitespace are deliberately not generalized
    // from that result: they may still affect native line measurement/cuts.
    // Widget HasVisibleText scans source UTF-16, independent of foreground,
    // font size or margins. Its paragraph fallback additionally admits bullets;
    // keep paragraph kinds restricted to Alignment and ParsingState below.
    let utf16_len = text.text.encode_utf16().count();
    text.text.chars().all(|character| character == '\n')
        && text.object_spans.is_empty()
        && text.runs.is_empty()
        && text.text_area_type.is_none()
        && text.bbox == crate::BoundingBox::default()
        && text.rotation_degrees.is_none()
        && text.highlight_color.is_none()
        && !text.underline
        && text
            .font_size
            .is_none_or(|size| size.is_finite() && size > 0.0)
        && text.text_sections.iter().all(|section| {
            section.start_utf16 >= 0
                && section.length_utf16 >= 0
                && section
                    .start_utf16
                    .checked_add(section.length_utf16)
                    .and_then(|end| usize::try_from(end).ok())
                    .is_some_and(|end| end <= utf16_len)
        })
        && text.margins.is_none_or(|margins| {
            margins
                .iter()
                .all(|value| value.is_finite() && *value >= 0.0)
        })
        && text.gravity.is_none_or(|gravity| gravity == 0)
        && text.spans.iter().all(|span| match span.kind {
            crate::RichTextSpanType::FontSize => {
                matches!(span.payload.len(), 4 | 8)
                    && span
                        .font_size_value()
                        .is_some_and(|size| size.is_finite() && size > 0.0)
            }
            crate::RichTextSpanType::ForegroundColor => matches!(span.payload.len(), 4 | 8),
            _ => false,
        })
        && text.spans.iter().all(|span| {
            span.start_utf16 <= span.end_utf16
                && usize::try_from(span.end_utf16).is_ok_and(|end| end <= utf16_len)
        })
        && text
            .paragraphs
            .iter()
            .all(|paragraph| match paragraph.kind {
                crate::RichTextParagraphType::Alignment => {
                    matches!(
                        paragraph.alignment(),
                        Some(
                            crate::ParagraphAlignment::Left
                                | crate::ParagraphAlignment::Right
                                | crate::ParagraphAlignment::Center
                                | crate::ParagraphAlignment::Both
                        )
                    )
                }
                crate::RichTextParagraphType::ParsingState => paragraph.is_parsed().is_some(),
                _ => false,
            })
}

pub(super) struct BodyTextInspection<'doc> {
    document: &'doc Document,
    body: &'doc RichTextBox,
    index: TextIndex<'doc>,
    ranges: Vec<Range<usize>>,
    reflow_source: Option<Arc<SourceSnapshot>>,
}

impl<'doc> BodyTextInspection<'doc> {
    pub(super) fn new(document: &'doc Document, visible_count: usize) -> Option<Self> {
        let body = document.metadata.note_text.as_ref()?;
        let index = TextIndex::new(&body.text);
        let (ranges, reflow_source) = match saved_inspection_ranges(body, &index, visible_count) {
            Some(ranges) => (ranges, None),
            None => (
                balanced_line_ranges(&body.text, visible_count),
                Some(Arc::new(SourceSnapshot::capture(body))),
            ),
        };
        Some(Self {
            document,
            body,
            index,
            ranges,
            reflow_source,
        })
    }

    pub(super) fn insert_into(
        &self,
        page: &mut Page,
        source_page_index: usize,
    ) -> Option<BodyTextSlice> {
        let mut range = self.ranges.get(source_page_index)?.clone();
        trim_inspection_lf(&self.index, &mut range, source_page_index);
        let mut slice = self.body.slice_indexed(&self.index, range.clone())?;
        if slice.text.is_empty() && self.reflow_source.is_none() && !slice.has_supported_bullet(0) {
            return None;
        }
        translate_continuing_objects(
            &mut slice,
            &self.index,
            &range,
            source_page_index,
            &self.ranges,
            &self.document.pages,
        );
        page.objects.insert(0, PageElement::TextBox(slice).into());

        let capture_window = if self.reflow_source.is_none()
            && self.document.metadata.page_mode() == Some(PageMode::PageList)
        {
            capture_window_from_ranges(self.body, &self.index, &self.ranges, source_page_index)
        } else {
            None
        };
        Some(BodyTextSlice {
            source_range: range,
            object_index: 0,
            capture_window,
            reflow: self.reflow_source.as_ref().map(|source| BodyTextReflow {
                source_range: 0..self.index.len(),
                first_page_index: 0,
                requested_page_index: source_page_index,
                source_snapshot: Some(Arc::clone(source)),
            }),
        })
    }
}

impl LayoutPage {
    /// Body metadata is active only while its inspection TextBox remains present.
    /// Callers editing object positions must update `body_text.object_index`.
    pub fn body_text_slice(&self) -> Option<&BodyTextSlice> {
        let slice = self.body_text.as_ref()?;
        matches!(
            self.page.objects.get(slice.object_index)?.content.leaf(),
            PageObjectContent::Element(PageElement::TextBox(_))
        )
        .then_some(slice)
    }

    /// Retrieve the full source used by native mode-1 body layout for a
    /// source-owned single-page continuous note.
    ///
    /// This is deliberately narrower than inspection: native mode-1 display
    /// and Standard PDF paths measure the complete note body and clip it to
    /// their viewport, regardless of a shorter saved inspection section.
    /// Validate the synthetic inspection node first so stale or edited layout
    /// pages do not get replaced by the authoritative metadata source.
    #[cfg(feature = "render")]
    pub(crate) fn single_page_continuous_body<'doc>(
        &self,
        document: &'doc Document,
    ) -> Option<&'doc RichTextBox> {
        if document.metadata.page_mode() != Some(PageMode::ContinuousCanvas)
            || document.pages.len() != 1
            || self.source_page_index != 0
        {
            return None;
        }
        let body = document.metadata.note_text.as_ref()?;
        self.validated_inspection_ranges(document, &TextIndex::new(&body.text))?;
        Some(body)
    }

    /// Rebuild validated capture text from the authoritative document body.
    pub fn body_text_capture(&self, document: &Document) -> Option<RichTextBox> {
        let capture = self.validated_body_capture(document)?;
        Some(capture())
    }

    pub(crate) fn validated_body_capture<'a>(
        &'a self,
        document: &'a Document,
    ) -> Option<impl FnOnce() -> RichTextBox + 'a> {
        let metadata = self.body_text_slice()?;
        if metadata.reflow.is_some() {
            return None;
        }
        let window = metadata.capture_window.as_ref()?;
        if window.requested_page_index != self.source_page_index
            || window.first_page_index > window.requested_page_index
            || window.requested_page_index >= document.pages.len()
        {
            return None;
        }
        let body = document.metadata.note_text.as_ref()?;
        let index = TextIndex::new(&body.text);
        if native_capture_window(document, &index, self.source_page_index).as_ref() != Some(window)
        {
            return None;
        }
        let inspection_ranges = self.validated_inspection_ranges(document, &index)?;
        let slice = IndexedTextSlice::new(&index, window.source_range.clone())?;
        Some(move || {
            let mut capture = body.copy_indexed_slice(&index, slice);
            translate_continuing_objects(
                &mut capture,
                &index,
                &window.source_range,
                window.first_page_index,
                &inspection_ranges,
                &document.pages,
            );
            capture
        })
    }

    /// Retrieve the original body for measured pagination, never its inspection slice.
    pub fn body_text_reflow(&self, document: &Document) -> Option<RichTextBox> {
        self.body_text_reflow_source(document).cloned()
    }

    pub(crate) fn body_text_reflow_source<'doc>(
        &self,
        document: &'doc Document,
    ) -> Option<&'doc RichTextBox> {
        let metadata = self.body_text_slice()?;
        let reflow = metadata.reflow.as_ref()?;
        let body = document.metadata.note_text.as_ref()?;
        let index = TextIndex::new(&body.text);
        let visible_count = document.pages.len() - usize::from(omits_trailing_blank_page(document));
        if metadata.capture_window.is_some()
            || reflow.first_page_index != 0
            || reflow.requested_page_index != self.source_page_index
            || self.source_page_index >= visible_count
            || reflow.source_range != (0..index.len())
            || !reflow
                .source_snapshot
                .as_deref()
                .is_some_and(|snapshot| snapshot.matches(body))
            || saved_inspection_ranges(body, &index, visible_count).is_some()
        {
            return None;
        }
        self.validated_inspection_ranges(document, &index)?;
        Some(body)
    }

    fn validated_inspection_ranges(
        &self,
        document: &Document,
        index: &TextIndex<'_>,
    ) -> Option<Vec<Range<usize>>> {
        let metadata = self.body_text_slice()?;
        let object = self.page.objects.get(metadata.object_index)?;
        let PageObjectContent::Element(PageElement::TextBox(inspection)) = object.content.leaf()
        else {
            return None;
        };
        if object.render_layer != crate::ObjectRenderLayer::Base || object.source_offset.is_some() {
            return None;
        }
        let body = document.metadata.note_text.as_ref()?;
        let visible_count = document.pages.len() - usize::from(omits_trailing_blank_page(document));
        let ranges = inspection_text_ranges(body, index, visible_count);
        let mut expected_range = ranges.get(self.source_page_index)?.clone();
        trim_inspection_lf(index, &mut expected_range, self.source_page_index);
        if expected_range != metadata.source_range {
            return None;
        }
        let mut expected = body.slice_indexed(index, expected_range.clone())?;
        translate_continuing_objects(
            &mut expected,
            index,
            &expected_range,
            self.source_page_index,
            &ranges,
            &document.pages,
        );
        if !same_text_source(&expected, inspection) {
            return None;
        }
        Some(ranges)
    }
}

pub(super) fn native_capture_window(
    document: &Document,
    index: &TextIndex<'_>,
    requested_page_index: usize,
) -> Option<BodyTextCaptureWindow> {
    if document.metadata.page_mode() != Some(PageMode::PageList) {
        return None;
    }
    let body = document.metadata.note_text.as_ref()?;
    let sections = body.text_sections.get(..=requested_page_index)?;
    let ranges = ordered_section_ranges(index, sections)?;
    capture_window_from_ranges(body, index, &ranges, requested_page_index)
}

fn capture_window_from_ranges(
    body: &RichTextBox,
    index: &TextIndex<'_>,
    ranges: &[Range<usize>],
    requested_page_index: usize,
) -> Option<BodyTextCaptureWindow> {
    let mut first_page_index = requested_page_index;
    let requested_start = ranges[requested_page_index].start;
    if requested_page_index > 0
        && requested_start > 0
        && index.slice(requested_start..requested_start.checked_add(1)?)? != "\n"
    {
        let paragraph_index = index.paragraph_index(requested_start)?;
        if body
            .paragraph_attributes(paragraph_index)
            .any(|attribute| attribute.kind == RichTextParagraphType::Bullet)
        {
            let paragraph_start = index
                .native_paragraphs()
                .nth(usize::try_from(paragraph_index).ok()?)?
                .physical
                .start;
            while first_page_index > 0 && ranges[first_page_index].start > paragraph_start {
                first_page_index -= 1;
            }
        }
    }
    while first_page_index > 0 && ranges[first_page_index - 1].end > ranges[first_page_index].start
    {
        first_page_index -= 1;
    }
    let first_nonempty =
        (first_page_index..=requested_page_index).find(|&page| !ranges[page].is_empty())?;
    let last_nonempty = (first_nonempty..=requested_page_index)
        .rev()
        .find(|&page| !ranges[page].is_empty())?;
    let saved_source_range = ranges[first_nonempty].start..ranges[last_nonempty].end;
    index.slice(saved_source_range.clone())?;
    let mut source_range = saved_source_range.clone();
    let keep_initial_lf =
        source_range.start == 0 && ranges[..first_nonempty].iter().all(Range::is_empty);
    if !keep_initial_lf
        && index.slice(source_range.start..source_range.start.checked_add(1)?) == Some("\n")
    {
        source_range.start += 1;
    }
    let mut reported_source_start = if requested_page_index == 0 {
        0
    } else {
        ranges[first_page_index].start
    };
    let reported_utf16 = index.char_to_utf16(reported_source_start)?;
    let full_utf16 = index.char_to_utf16(index.len())?;
    if reported_utf16 >= 1
        && reported_utf16.checked_add(1)? < full_utf16
        && index.slice(reported_source_start..reported_source_start.checked_add(1)?) == Some("\n")
    {
        reported_source_start += 1;
    }
    Some(BodyTextCaptureWindow {
        saved_source_range,
        source_range,
        reported_source_start,
        first_page_index,
        requested_page_index,
    })
}

fn inspection_text_ranges(
    body: &RichTextBox,
    index: &TextIndex<'_>,
    page_count: usize,
) -> Vec<Range<usize>> {
    saved_inspection_ranges(body, index, page_count)
        .unwrap_or_else(|| balanced_line_ranges(&body.text, page_count))
}

fn saved_inspection_ranges(
    body: &RichTextBox,
    index: &TextIndex<'_>,
    page_count: usize,
) -> Option<Vec<Range<usize>>> {
    let sections = body.text_sections.get(..page_count)?;
    let absent =
        |section: &crate::RichTextSection| section.start_utf16 == -1 && section.length_utf16 == 0;
    let exhausted = sections.iter().position(absent).unwrap_or(sections.len());
    if !sections[exhausted..].iter().all(absent) {
        return None;
    }
    let ranges = ordered_section_ranges(index, &sections[..exhausted])?;
    if !body.text.is_empty() && ranges.iter().all(Range::is_empty) {
        return None;
    }
    Some(ranges)
}

fn ordered_section_ranges(
    index: &TextIndex<'_>,
    sections: &[crate::RichTextSection],
) -> Option<Vec<Range<usize>>> {
    let ranges = sections
        .iter()
        .map(|section| section_char_range(index, *section))
        .collect::<Option<Vec<_>>>()?;
    ranges
        .is_sorted_by(|previous, next| previous.start <= next.start)
        .then_some(ranges)
}

fn trim_inspection_lf(index: &TextIndex<'_>, range: &mut Range<usize>, page: usize) {
    if page > 0 && index.slice(range.start..range.start.saturating_add(1)) == Some("\n") {
        range.start = range.start.saturating_add(1).min(range.end);
    }
}

pub(super) fn section_char_range(
    index: &TextIndex<'_>,
    section: crate::RichTextSection,
) -> Option<Range<usize>> {
    let start_utf16 = u32::try_from(section.start_utf16).ok()?;
    let length_utf16 = u32::try_from(section.length_utf16).ok()?;
    let end_utf16 = start_utf16.checked_add(length_utf16)?;
    Some(index.utf16_to_char(start_utf16)?..index.utf16_to_char(end_utf16)?)
}

fn balanced_line_ranges(text: &str, page_count: usize) -> Vec<Range<usize>> {
    if page_count == 0 {
        return Vec::new();
    }

    let character_count = text.chars().count();
    let mut line_ends = text
        .char_indices()
        .scan(0_usize, |character_index, (_, character)| {
            *character_index += 1;
            Some((character == '\n').then_some(*character_index))
        })
        .flatten()
        .collect::<Vec<_>>();
    if line_ends.last().copied() != Some(character_count) {
        line_ends.push(character_count);
    }

    let mut ranges = Vec::with_capacity(page_count);
    let mut start = 0_usize;
    for page_index in 0..page_count {
        let end = if page_index + 1 == page_count {
            character_count
        } else {
            let target = character_count.saturating_mul(page_index + 1) / page_count;
            let remaining_pages = page_count - page_index - 1;
            let max_line_index = line_ends.len().saturating_sub(remaining_pages + 1);
            let candidate = line_ends.partition_point(|line_end| *line_end < target);
            line_ends[candidate.min(max_line_index)]
        };
        ranges.push(start..end);
        start = end;
    }
    ranges
}

fn translate_continuing_objects(
    slice: &mut RichTextBox,
    source: &TextIndex<'_>,
    source_range: &Range<usize>,
    page_index: usize,
    page_ranges: &[Range<usize>],
    pages: &[Page],
) {
    let Some(section_start_utf16) = source.char_to_utf16(source_range.start) else {
        return;
    };
    for object_span in &mut slice.object_spans {
        let Ok(local_index) = u32::try_from(object_span.text_index_utf16) else {
            continue;
        };
        let Some(absolute_utf16) = section_start_utf16.checked_add(local_index) else {
            continue;
        };
        let Some(absolute_character) = source.utf16_to_char(absolute_utf16) else {
            continue;
        };
        let Some(anchor_page) = page_ranges
            .iter()
            .position(|range| range.contains(&absolute_character))
        else {
            continue;
        };
        if anchor_page >= page_index {
            continue;
        }
        let delta_y = -stacked_page_height(&pages[anchor_page..page_index]);
        translate_object_content_y(object_span.content.as_mut(), delta_y);
    }
}

fn translate_object_content_y(content: Option<&mut RichTextObjectContent>, delta_y: f64) {
    match content {
        Some(RichTextObjectContent::Image(image)) => {
            translate_bbox_y(&mut image.bbox, delta_y);
            if let Some(original) = &mut image.original_bbox {
                translate_bbox_y(original, delta_y);
            }
        }
        Some(RichTextObjectContent::Table(table)) => {
            translate_bbox_y(&mut table.bbox, delta_y);
            for row in &mut table.rows {
                for cell in &mut row.cells {
                    translate_bbox_y(&mut cell.bbox, delta_y);
                    translate_bbox_y(&mut cell.content.bbox, delta_y);
                }
            }
        }
        Some(RichTextObjectContent::CodeBlock(code)) => {
            translate_bbox_y(&mut code.bbox, delta_y);
            // Code title/body boxes are local to the object. Only the outer
            // document-flow box advances between pages.
        }
        None => {}
    }
}

fn translate_bbox_y(bbox: &mut crate::BoundingBox, delta_y: f64) {
    bbox.y_min += delta_y;
    bbox.y_max += delta_y;
}
