use std::collections::BTreeMap;

use crate::{DocumentMetadata, LayoutPage, Page, PageTemplateSource, PdfError, PdfPaperRecord};

use super::Selection;
use super::admission::{ImportedSourcePage, admit_sources, paper_records};
use super::assembly::{assemble_validated_output_pages, validate_assembly_inputs};
use super::overlay::output_page;
use super::source_pdf::ParsedPdf;

pub(in crate::pdf) struct PageListPaper {
    sources: BTreeMap<String, ParsedPdf>,
    pages: Vec<OverlayPage>,
}

struct OverlayPage {
    note_size: [u32; 2],
    source: Option<ImportedSourcePage>,
}

fn full_page_source(page: &Page) -> Option<&PdfPaperRecord> {
    let record = page.full_page_pdf()?;
    let background = &page.background;
    if background.rotation.is_some_and(|degrees| degrees != 0)
        || background.image_id.is_some_and(|id| id != u32::MAX)
        || background
            .template_uri
            .as_ref()
            .is_some_and(|uri| !uri.is_empty())
    {
        return None;
    }
    match page.template.map(|template| template.source) {
        None => Some(record),
        Some(PageTemplateSource::CustomPdf { page_index })
            if u32::try_from(record.page_index).ok() == Some(page_index) =>
        {
            Some(record)
        }
        _ => None,
    }
}

pub(super) fn admit<'a>(
    metadata: &DocumentMetadata,
    selected: &[&'a LayoutPage],
    fixed_axis: Option<u32>,
) -> Result<Selection<'a>, PdfError> {
    let reject = |output_page_index: usize| {
        let page = selected[output_page_index];
        PdfError::UnsupportedPdfPaper {
            output_page_index,
            source_page_index: page.source_page_index,
            record_count: paper_records(page).len(),
        }
    };
    let mut records = Vec::new();
    let mut imported_indices = Vec::new();
    for (index, layout_page) in selected.iter().enumerate() {
        if paper_records(layout_page).is_empty() {
            continue;
        }
        let page = &layout_page.page;
        let record = full_page_source(page).ok_or_else(|| reject(index))?;
        if fixed_axis.is_some_and(|width| width != page.width) {
            return Err(reject(index));
        }
        records.push(*record);
        imported_indices.push(index);
    }
    if records.is_empty() {
        return Ok(Selection::Ordinary);
    }

    let admitted = admit_sources(metadata, &records)
        .map_err(|error| reject(imported_indices[error.index()]))?;
    let mut pages = selected
        .iter()
        .map(|page| OverlayPage {
            note_size: [page.page.width, page.page.height],
            source: None,
        })
        .collect::<Vec<_>>();
    for (index, record) in imported_indices.into_iter().zip(admitted.records) {
        let [width, height] = pages[index].note_size.map(f64::from);
        let [pdf_width, pdf_height] = record.source.geometry.display_size;
        let scaled_height = width * pdf_height / pdf_width;
        if !scaled_height.is_finite() || (scaled_height - height).abs() >= 1.0 {
            return Err(reject(index));
        }
        pages[index].source = Some(record.source);
    }
    Ok(Selection::PageList(PageListPaper {
        sources: admitted.parsed_sources,
        pages,
    }))
}

impl PageListPaper {
    pub(in crate::pdf) fn assemble(&self, overlays: &[u8], dpi: f32) -> Result<Vec<u8>, PdfError> {
        let overlay_units = 72.0 / f64::from(dpi);
        let outputs = self
            .pages
            .iter()
            .enumerate()
            .map(|(index, page)| {
                output_page(
                    index,
                    page.note_size,
                    page.source.as_ref(),
                    overlays,
                    overlay_units,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let inputs =
            validate_assembly_inputs(&self.sources, &outputs).map_err(PdfError::Conversion)?;
        assemble_validated_output_pages(inputs).map_err(PdfError::Conversion)
    }
}
