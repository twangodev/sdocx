//! Preserve imported PDF pages under note overlays.

mod admission;
mod assembly;
mod overlay;
mod page_list;
mod plan;
mod scale;
mod segments;
mod selection;
mod source_pdf;

#[cfg(test)]
mod tests;

use crate::fonts::FontBook;
use crate::render::DocumentTextCache;
use crate::{
    BackgroundDiagnostic, Document, LayoutDocument, LayoutPage, PageMode, Progress, RenderOptions,
    RenderedPage,
};

use super::{GeneratedPdf, PdfError, PdfOptions, PdfOutput, PdfPageDiagnostics};

pub(super) enum Selection<'a> {
    Ordinary,
    PageList(page_list::PageListPaper),
    Continuous(&'a LayoutPage),
}

pub(super) fn select<'a>(
    document: &Document,
    layout: &LayoutDocument,
    selected_pages: &[&'a LayoutPage],
    pdf_options: &PdfOptions,
) -> Result<Selection<'a>, PdfError> {
    let fixed_axis = pdf_options.pdf_paper_fixed_axis_size;
    if let Some(axis) = fixed_axis {
        scale::validate_fixed_axis_size(axis)?;
    }
    if document.metadata.page_mode() == Some(PageMode::PageList) {
        return page_list::admit(&document.metadata, selected_pages, fixed_axis);
    }
    Ok(admission::select_singlex(document, layout, selected_pages)?
        .map_or(Selection::Ordinary, Selection::Continuous))
}

pub(super) fn render_continuous(
    document: &Document,
    selected: &LayoutPage,
    render_options: &RenderOptions,
    pdf_options: &PdfOptions,
    fonts: &FontBook,
    observer: &mut dyn FnMut(Progress),
) -> Result<PdfOutput, PdfError> {
    let normalized = pdf_options
        .pdf_paper_fixed_axis_size
        .map(|axis| scale::normalize_for_fixed_axis(document, selected, axis))
        .transpose()?;
    let (document, selected, profile) =
        normalized
            .as_ref()
            .map_or((document, selected, None), |inputs| {
                (
                    inputs.document.as_ref(),
                    inputs.layout_page.as_ref(),
                    Some(inputs.profile),
                )
            });
    let mut cache = DocumentTextCache::for_paper_export();
    let snapshot = cache.continuous_body_query_snapshot(document, selected, render_options, fonts);
    let admitted =
        admission::admit_singlex_pdf_paper(document, selected, profile, snapshot.as_ref())?;
    let plan = plan::plan_admitted_singlex_pdf_paper(admitted)?;
    overlay::render_singlex_pdf_paper_plan(
        document,
        selected,
        plan,
        render_options,
        pdf_options,
        fonts,
        &mut cache,
        observer,
    )
}

pub(super) fn reject_omitted<'a>(
    pages: impl IntoIterator<Item = &'a RenderedPage>,
) -> Result<(), PdfError> {
    for (output_page_index, page) in pages.into_iter().enumerate() {
        let record_count = page
            .background_diagnostics
            .iter()
            .map(|diagnostic| match diagnostic {
                BackgroundDiagnostic::PdfPaperOmitted { record_count } => *record_count,
                BackgroundDiagnostic::PdfPaperRasterized { .. } => 0,
            })
            .fold(0_usize, usize::saturating_add);
        if record_count > 0 {
            return Err(PdfError::UnsupportedPdfPaper {
                output_page_index,
                source_page_index: page.source_page_index,
                record_count,
            });
        }
    }
    Ok(())
}
