use std::ops::Range;
use std::sync::Arc;

use crate::PageObjectContent;
use crate::text_index::TextIndex;
use crate::types::{
    Document, Page, PageElement, RichTextBox, RichTextObjectContent, RichTextParagraphType,
};

mod page_selection;
mod source_identity;
mod text_slice;

pub use page_selection::{PageSelectionError, parse_page_selection};
use source_identity::SourceSnapshot;
pub(crate) use source_identity::same_text_source;

/// A presentation-oriented view of a parsed document.
///
/// Physical `.page` records remain available on [`Document`]. This view omits
/// Samsung's trailing blank compatibility page and places document-level text
/// flow onto the remaining visible pages.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LayoutDocument {
    /// Pages intended for display or export.
    pub pages: Vec<LayoutPage>,
    /// Number of physical page records in the source document.
    pub stored_page_count: usize,
    /// Whether a trailing blank physical page was omitted from this view.
    pub omitted_trailing_blank_page: bool,
}

/// One visible page and the physical page record that backs it.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LayoutPage {
    /// Index into `Document::pages`.
    pub source_page_index: usize,
    /// Composite page with page-local content and its slice of flowing text.
    pub page: Page,
    /// The inspection slice inserted from document-level body text.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub body_text: Option<BodyTextSlice>,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BodyTextSlice {
    /// Character range in `DocumentMetadata::note_text`.
    pub source_range: Range<usize>,
    /// Position of the synthetic TextBox in `LayoutPage::page.objects`.
    pub object_index: usize,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub capture_window: Option<BodyTextCaptureWindow>,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub reflow: Option<BodyTextReflow>,
}

/// Full-source measurement context when usable saved page sections are absent.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BodyTextReflow {
    pub source_range: Range<usize>,
    pub first_page_index: usize,
    pub requested_page_index: usize,
    #[cfg_attr(feature = "serde", serde(skip))]
    source_snapshot: Option<Arc<SourceSnapshot>>,
}

/// Source context measured together for a native page capture.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BodyTextCaptureWindow {
    /// Saved section extent before native partial-text copying.
    pub saved_source_range: Range<usize>,
    /// Character range measured after native leading-LF removal.
    pub source_range: Range<usize>,
    /// Native output mapping offset, which may skip a leading LF after measurement.
    pub reported_source_start: usize,
    /// First physical page included in the measurement.
    pub first_page_index: usize,
    /// Physical page requested for painting.
    pub requested_page_index: usize,
}

fn native_capture_window(
    document: &Document,
    index: &TextIndex<'_>,
    requested_page_index: usize,
) -> Option<BodyTextCaptureWindow> {
    if document.metadata.page_mode != Some(0) {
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
        if document.metadata.page_mode != Some(1)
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
        let slice = text_slice::IndexedTextSlice::new(&index, window.source_range.clone())?;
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

/// Build a visible-page view without changing the parsed storage model.
pub fn layout_document(document: &Document) -> LayoutDocument {
    layout_document_with_progress(document, &mut |_| {})
}

/// Build the same visible-page view while reporting completed pages.
pub fn layout_document_with_progress(
    document: &Document,
    observer: &mut dyn FnMut(crate::Progress),
) -> LayoutDocument {
    observer(crate::Progress::pending(crate::ProgressStage::Layout));
    let omitted_trailing_blank_page = omits_trailing_blank_page(document);
    let visible_count = document
        .pages
        .len()
        .saturating_sub(usize::from(omitted_trailing_blank_page));

    let text_index = document
        .metadata
        .note_text
        .as_ref()
        .map(|text| TextIndex::new(&text.text));
    let (text_ranges, reflow_body) = document
        .metadata
        .note_text
        .as_ref()
        .zip(text_index.as_ref())
        .map_or_else(
            || (Vec::new(), None),
            |(body, index)| match saved_inspection_ranges(body, index, visible_count) {
                Some(ranges) => (ranges, None),
                None => (balanced_line_ranges(&body.text, visible_count), Some(body)),
            },
        );
    let reflow_source = reflow_body.map(|body| Arc::new(SourceSnapshot::capture(body)));
    let mut progress =
        crate::progress::WorkProgress::new(observer, crate::ProgressStage::Layout, visible_count);
    let pages = document
        .pages
        .iter()
        .take(visible_count)
        .cloned()
        .enumerate()
        .map(|(source_page_index, mut page)| {
            let mut body_text = None;
            if let (Some(note_text), Some(index), Some(stored_range)) = (
                document.metadata.note_text.as_ref(),
                text_index.as_ref(),
                text_ranges.get(source_page_index),
            ) {
                let mut range = stored_range.clone();
                trim_inspection_lf(index, &mut range, source_page_index);
                if let Some(mut slice) = note_text.slice_indexed(index, range.clone())
                    && (!slice.text.is_empty()
                        || reflow_source.is_some()
                        || slice.has_supported_bullet(0))
                {
                    translate_continuing_objects(
                        &mut slice,
                        index,
                        &range,
                        source_page_index,
                        &text_ranges,
                        &document.pages,
                    );
                    page.objects.insert(0, PageElement::TextBox(slice).into());
                    body_text = Some(BodyTextSlice {
                        source_range: range,
                        object_index: 0,
                        capture_window: if reflow_source.is_none()
                            && document.metadata.page_mode == Some(0)
                        {
                            capture_window_from_ranges(
                                note_text,
                                index,
                                &text_ranges,
                                source_page_index,
                            )
                        } else {
                            None
                        },
                        reflow: reflow_source.as_ref().map(|source| BodyTextReflow {
                            source_range: 0..index.len(),
                            first_page_index: 0,
                            requested_page_index: source_page_index,
                            source_snapshot: Some(Arc::clone(source)),
                        }),
                    });
                }
            }
            progress.advance(1);
            LayoutPage {
                source_page_index,
                page,
                body_text,
            }
        })
        .collect();

    LayoutDocument {
        pages,
        stored_page_count: document.pages.len(),
        omitted_trailing_blank_page,
    }
}

fn omits_trailing_blank_page(document: &Document) -> bool {
    // Native list-mode export excludes its final compatibility record, even
    // when the body text is empty. Require a complete flow canvas and matching
    // background so incomplete/ambiguous documents retain their final page.
    has_list_compatibility_page(document)
        && document.pages.len() > 1
        && document.pages.last().is_some_and(is_blank_storage_page)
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

pub(crate) fn stacked_page_height(pages: &[Page]) -> f64 {
    pages.iter().map(|page| f64::from(page.height)).sum()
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

fn translate_bbox_y(bbox: &mut crate::types::BoundingBox, delta_y: f64) {
    bbox.y_min += delta_y;
    bbox.y_max += delta_y;
}

fn section_char_range(
    index: &TextIndex<'_>,
    section: crate::types::RichTextSection,
) -> Option<Range<usize>> {
    let start_utf16 = u32::try_from(section.start_utf16).ok()?;
    let length_utf16 = u32::try_from(section.length_utf16).ok()?;
    let end_utf16 = start_utf16.checked_add(length_utf16)?;
    Some(index.utf16_to_char(start_utf16)?..index.utf16_to_char(end_utf16)?)
}

fn has_list_compatibility_page(document: &Document) -> bool {
    let metadata = &document.metadata;
    if metadata.page_mode != Some(0) || document.pages.len() < 2 {
        return false;
    }
    let Some((flow_width, flow_height)) = metadata.flow_dimensions else {
        return false;
    };
    let Some((_, padding)) = metadata.flow_page_padding else {
        return false;
    };
    let total_height = document
        .pages
        .iter()
        .map(|page| u64::from(page.height))
        .sum::<u64>()
        + (document.pages.len() as u64 - 1) * u64::from(padding);
    let last = &document.pages[document.pages.len() - 1];
    let previous = &document.pages[document.pages.len() - 2];
    total_height == u64::from(flow_height)
        && flow_width == last.width
        && last.width == previous.width
        && last.height == previous.height
        && last.background == previous.background
        && last.template == previous.template
        && last.background_color == previous.background_color
}

fn is_blank_storage_page(page: &Page) -> bool {
    page.strokes().next().is_none() && page.elements().next().is_none()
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

#[cfg(test)]
mod tests;
