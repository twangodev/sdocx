//! Visible-page layout for parsed documents.

use std::ops::Range;
use std::sync::Arc;

use crate::{Document, Page, PageMode};

mod body_text;
mod page_selection;
mod source_identity;
mod text_slice;

use body_text::BodyTextInspection;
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
    // Native list-mode export excludes its final compatibility record, even
    // when the body text is empty. Require a complete flow canvas and matching
    // background so incomplete/ambiguous documents retain their final page.
    has_list_compatibility_page(document)
        && document.pages.len() > 1
        && document.pages.last().is_some_and(is_blank_storage_page)
}

fn has_list_compatibility_page(document: &Document) -> bool {
    let metadata = &document.metadata;
    if metadata.page_mode() != Some(PageMode::PageList) || document.pages.len() < 2 {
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

pub(crate) fn stacked_page_height(pages: &[Page]) -> f64 {
    pages.iter().map(|page| f64::from(page.height)).sum()
}

#[cfg(test)]
mod tests;
