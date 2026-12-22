use std::collections::BTreeMap;

use crate::{
    DocumentMetadata, LayoutPage, Page, PageTemplateSource, PdfError, PdfPaperRecord,
    render::PageSceneRequest,
};

use super::Selection;
use super::admission::{ImportedSourcePage, paper_records, prepare_pdf_paper_records};
use super::assembly::{
    assemble_validated_output_pages, catalog_is_page_tree_only, validate_assembly_inputs,
    validate_output_count,
};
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

fn has_compatible_background(page: &Page, first: &PdfPaperRecord) -> bool {
    let background = &page.background;
    if background.rotation.is_some_and(|degrees| degrees != 0)
        || background.image_id.is_some_and(|id| id != u32::MAX)
        || background
            .template_uri
            .as_ref()
            .is_some_and(|uri| !uri.is_empty())
    {
        return false;
    }
    match page.template.map(|template| template.source) {
        None => true,
        Some(PageTemplateSource::CustomPdf { page_index }) => {
            u32::try_from(first.page_index).ok() == Some(page_index)
        }
        _ => false,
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
        let placements = paper_records(layout_page);
        let Some(first) = placements.first() else {
            continue;
        };
        let page = &layout_page.page;
        if !has_compatible_background(page, first)
            || fixed_axis.is_some_and(|width| width != page.width)
        {
            return Err(reject(index));
        }
        records.extend_from_slice(placements);
        imported_indices.extend(std::iter::repeat_n(index, placements.len()));
    }
    if records.is_empty() {
        return Ok(Selection::Ordinary);
    }
    validate_output_count(selected.len()).map_err(PdfError::Conversion)?;
    let prepared = prepare_pdf_paper_records(metadata, &records)
        .map_err(|error| reject(imported_indices[error.index()]))?;
    let mut pages = selected
        .iter()
        .map(|page| OverlayPage {
            note_size: [page.page.width, page.page.height],
            source: None,
        })
        .collect::<Vec<_>>();
    for (index, record) in imported_indices.into_iter().zip(prepared.records) {
        let source = record
            .into_source_page(&prepared.sources)
            .map_err(|_| reject(index))?;
        if selected[index].page.full_page_pdf().is_none() || source.geometry.user_unit != 1.0 {
            continue;
        }
        let [width, height] = pages[index].note_size.map(f64::from);
        let [pdf_width, pdf_height] = source.geometry.display_size;
        let scaled_height = width * pdf_height / pdf_width;
        if (scaled_height - height).abs() < 1.0 {
            pages[index].source = Some(source);
        }
    }
    retain_compatible_catalogs(&prepared.sources, &mut pages);
    if pages.iter().all(|page| page.source.is_none()) {
        return Ok(Selection::Ordinary);
    }
    Ok(Selection::PageList(PageListPaper {
        sources: prepared.sources,
        pages,
    }))
}

fn retain_compatible_catalogs(sources: &BTreeMap<String, ParsedPdf>, pages: &mut [OverlayPage]) {
    if sources.len() <= 1 {
        return;
    }
    // Page-only catalogs can be combined. A document with global context
    // needs its own catalog, so keep the group with the most selected pages.
    let groups = sources
        .iter()
        .map(|(key, pdf)| {
            let shared = catalog_is_page_tree_only(&pdf.doc).unwrap_or(false);
            (key, (!shared).then_some(key))
        })
        .collect::<BTreeMap<_, _>>();
    let mut counts = BTreeMap::new();
    for source in pages.iter().filter_map(|page| page.source.as_ref()) {
        *counts.entry(groups[&source.source_key]).or_insert(0_usize) += 1;
    }
    if let Some((keep, _)) = counts.into_iter().max_by_key(|(_, count)| *count) {
        for page in pages {
            page.source
                .take_if(|source| groups[&source.source_key] != keep);
        }
    }
}

impl PageListPaper {
    pub(in crate::pdf) fn scene_requests<'a>(
        &self,
        selected: &[&'a LayoutPage],
    ) -> Vec<PageSceneRequest<'a>> {
        self.pages
            .iter()
            .zip(selected)
            .map(|(page, layout)| {
                if page.source.is_some() {
                    PageSceneRequest::paper_overlay(layout)
                } else {
                    PageSceneRequest::full_page(layout)
                }
            })
            .collect()
    }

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
