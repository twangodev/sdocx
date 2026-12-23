//! Visible-page layout for parsed documents.

use std::ops::Range;
use std::sync::Arc;

use crate::{Document, Page, PageMode};

mod body_text;
mod page_selection;
mod source_identity;
mod text_slice;

use body_text::BodyTextInspection;
pub(crate) use body_text::rich_text_is_benign_blank;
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

    let inspection = BodyTextInspection::new(document, visible_count);
    let mut progress =
        crate::progress::WorkProgress::new(observer, crate::ProgressStage::Layout, visible_count);
    let pages = document
        .pages
        .iter()
        .take(visible_count)
        .cloned()
        .enumerate()
        .map(|(source_page_index, mut page)| {
            let body_text = inspection
                .as_ref()
                .and_then(|body| body.insert_into(&mut page, source_page_index));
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
    let metadata = &document.metadata;
    let [.., previous, last] = document.pages.as_slice() else {
        return false;
    };
    if metadata.page_mode() != Some(PageMode::PageList) || !is_blank_storage_page(last) {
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
    total_height == u64::from(flow_height)
        && flow_width == last.width
        && last.width == previous.width
        && last.background_color == previous.background_color
        && (same_paper(previous, last) || default_sheet_after_pdf(document, previous, last))
}

fn same_paper(previous: &Page, last: &Page) -> bool {
    last.height == previous.height
        && last.background == previous.background
        && last.template == previous.template
}

fn default_sheet_after_pdf(document: &Document, previous: &Page, last: &Page) -> bool {
    previous.full_page_pdf().is_some()
        && document.metadata.default_page_dimensions == Some((last.width, last.height))
        && last.objects.is_empty()
        && last.template.is_none()
        && last.background
            == crate::PageBackground {
                image_mode: Some(2),
                width: Some(last.width),
                color_argb: previous.background.color_argb,
                ..Default::default()
            }
        && document
            .metadata
            .note_text
            .as_ref()
            .is_none_or(|body| blank_body_before_pdf_tail(body, document.pages.len() - 1))
}

fn blank_body_before_pdf_tail(body: &crate::RichTextBox, visible_pages: usize) -> bool {
    // Empty PDF imports can store placeholder sections with negative offsets.
    if body.text.is_empty() {
        return body.object_spans.is_empty() && body.paragraphs.is_empty();
    }
    // Notes can also store blank lines on imported sheets. Only omit the
    // default sheet when the earlier sheets account for the entire body.
    if body.text_sections.len() != visible_pages || !rich_text_is_benign_blank(body) {
        return false;
    }
    let mut end = 0;
    for section in &body.text_sections {
        if section.start_utf16 != end {
            return false;
        }
        // The blank check bounds every section and permits only LF text.
        end += section.length_utf16;
    }
    usize::try_from(end) == Ok(body.text.len())
}

fn is_blank_storage_page(page: &Page) -> bool {
    page.strokes().next().is_none() && page.elements().next().is_none()
}

pub(crate) fn stacked_page_height(pages: &[Page]) -> f64 {
    pages.iter().map(|page| f64::from(page.height)).sum()
}

#[cfg(test)]
mod tests;
