use std::collections::{BTreeMap, HashMap, HashSet};

use crate::{
    ArchiveResourceResolver, DocumentMetadata, LayoutPage, Page, PageTemplateSource, PdfError,
    PdfOptions, PdfPaperRecord, render::PageSceneRequest,
};

use super::Selection;
use super::admission::{ImportedSourcePage, paper_records, prepare_pdf_paper_record};
use super::assembly::{
    assemble_validated_output_pages, can_preserve_source, catalog_is_page_tree_only,
    validate_assembly_inputs, validate_output_count,
};
use super::overlay::output_page;
use super::source_pdf::ParsedPdf;

pub(in crate::pdf) struct PageListPaper {
    sources: BTreeMap<String, ParsedPdf>,
    pages: Vec<OverlayPage>,
}

#[derive(Clone)]
struct OverlayPage {
    note_size: [u32; 2],
    plain_sheet_size: Option<[f64; 2]>,
    source: Option<ImportedSourcePage>,
}

impl OverlayPage {
    fn full_page(page: &Page) -> Self {
        Self {
            note_size: [page.width, page.height],
            plain_sheet_size: None,
            source: None,
        }
    }

    fn plain_sheet(page: &Page, page_index: usize, options: &PdfOptions) -> Result<Self, PdfError> {
        let mut sheet = Self::full_page(page);
        if options.samsung_page_size {
            let size = super::plan::samsung_sheet_size(sheet.note_size)
                .ok_or(PdfError::InvalidPageSize { page_index })?;
            sheet.plain_sheet_size = Some(size);
        }
        Ok(sheet)
    }

    fn display_size(&self, scene: &crate::render::RenderedScene) -> Option<[f64; 2]> {
        let Some(source) = &self.source else {
            return self.plain_sheet_size;
        };
        let size = source.geometry.display_size;
        ((scene.ink.has_bitmap_ink() || scene.text.uses_synthetic_bold())
            && size
                .iter()
                .all(|&v| v > 0. && v <= f64::from(crate::pdf::MAX_PDF_PAGE_POINTS)))
        .then_some(size)
    }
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
    options: &PdfOptions,
) -> Result<Selection<'a>, PdfError> {
    if selected.iter().all(|page| paper_records(page).is_empty()) {
        if !options.samsung_page_size {
            return Ok(Selection::Ordinary);
        }
        let pages = selected
            .iter()
            .enumerate()
            .map(|(index, sheet)| OverlayPage::plain_sheet(&sheet.page, index, options))
            .collect::<Result<_, _>>()?;
        return Ok(Selection::PageList(PageListPaper {
            sources: BTreeMap::new(),
            pages,
        }));
    }
    validate_output_count(selected.len()).map_err(PdfError::Conversion)?;

    let resolver = metadata.archive_resource_resolver();
    let mut sources = BTreeMap::new();
    let mut pages = Vec::<OverlayPage>::with_capacity(selected.len());
    let mut first_output = HashMap::new();
    for (index, &sheet) in selected.iter().enumerate() {
        let first = *first_output
            .entry(std::ptr::from_ref(sheet))
            .or_insert(index);
        if first != index {
            pages.push(pages[first].clone());
            continue;
        }
        pages.push(admit_sheet(sheet, index, options, &resolver, &mut sources)?);
    }
    retain_compatible_catalogs(&sources, &mut pages).map_err(PdfError::Conversion)?;
    let preserved: HashSet<_> = pages
        .iter()
        .filter_map(|page| page.source.as_ref().map(|source| &source.source_key))
        .collect();
    sources.retain(|key, _| preserved.contains(key));
    if sources.is_empty() && pages.iter().all(|page| page.plain_sheet_size.is_none()) {
        return Ok(Selection::Ordinary);
    }
    Ok(Selection::PageList(PageListPaper { sources, pages }))
}

fn admit_sheet(
    sheet: &LayoutPage,
    output_page_index: usize,
    options: &PdfOptions,
    resolver: &ArchiveResourceResolver<'_>,
    sources: &mut BTreeMap<String, ParsedPdf>,
) -> Result<OverlayPage, PdfError> {
    let page = &sheet.page;
    let placements = paper_records(sheet);
    let Some(first) = placements.first() else {
        return OverlayPage::plain_sheet(page, output_page_index, options);
    };
    let mut overlay = OverlayPage::full_page(page);
    let reject = || PdfError::UnsupportedPdfPaper {
        output_page_index,
        source_page_index: sheet.source_page_index,
        record_count: placements.len(),
    };
    if !has_compatible_background(page, first)
        || options
            .pdf_paper_fixed_axis_size
            .is_some_and(|width| width != page.width)
    {
        return Err(reject());
    }
    let full_page = page.full_page_pdf().is_some();
    for (index, placement) in placements.iter().enumerate() {
        let source = prepare_pdf_paper_record(resolver, sources, index, placement)
            .map_err(|_| reject())?
            .into_source_page(sources)
            .map_err(|_| reject())?;
        if full_page && fits_sheet(&source, overlay.note_size) {
            overlay.source = Some(source);
        }
    }
    Ok(overlay)
}

fn fits_sheet(source: &ImportedSourcePage, note_size: [u32; 2]) -> bool {
    let [width, height] = note_size.map(f64::from);
    let [pdf_width, pdf_height] = source.geometry.display_size;
    let scaled_height = width * pdf_height / pdf_width;
    source.geometry.user_unit == 1.0 && (scaled_height - height).abs() < 1.0
}

fn retain_compatible_catalogs(
    sources: &BTreeMap<String, ParsedPdf>,
    pages: &mut [OverlayPage],
) -> Result<(), String> {
    let mut mapped = HashMap::new();
    for source in pages.iter().filter_map(|page| page.source.as_ref()) {
        mapped
            .entry(&source.source_key)
            .or_insert_with(HashSet::new)
            .insert(source.source_page_id);
    }

    // Page-only catalogs can be combined. A document with global context
    // needs its own catalog, so keep the group with the most selected pages.
    let mut groups = BTreeMap::new();
    for (key, pdf) in sources {
        if let Some(ids) = mapped.get(key)
            && can_preserve_source(pdf, ids)?
        {
            let shared = catalog_is_page_tree_only(&pdf.doc)?;
            groups.insert(key, (!shared).then_some(key));
        }
    }
    let mut counts = BTreeMap::new();
    for page in pages.iter_mut() {
        let Some(source) = &page.source else { continue };
        if let Some(&group) = groups.get(&source.source_key) {
            *counts.entry(group).or_insert(0_usize) += 1;
        } else {
            page.source = None;
        }
    }
    if let Some((keep, _)) = counts.into_iter().max_by_key(|(_, count)| *count) {
        for page in pages {
            page.source
                .take_if(|source| groups[&source.source_key] != keep);
        }
    }
    Ok(())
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

    pub(in crate::pdf) fn render(
        &self,
        scenes: &[crate::render::RenderedScene],
        options: &crate::PdfOptions,
        observer: &mut dyn FnMut(crate::Progress),
    ) -> Result<Vec<u8>, PdfError> {
        let selected = self.pages.iter().zip(scenes);
        let pages = selected
            .clone()
            .map(|(page, scene)| crate::pdf::PdfPage::retained(scene, page.display_size(scene)));
        let overlays = crate::pdf::render_pages_pdf_with_progress(pages, options, observer)?;
        if self.sources.is_empty() {
            return Ok(overlays.bytes);
        }
        let overlay_units = 72.0 / f64::from(options.dpi);
        let outputs = selected
            .enumerate()
            .map(|(index, (page, scene))| {
                let (size, units) = match page.display_size(scene) {
                    Some(size) => (size, 1.),
                    None => (page.note_size.map(f64::from), overlay_units),
                };
                output_page(index, size, page.source.as_ref(), &overlays.bytes, units)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let inputs =
            validate_assembly_inputs(&self.sources, &outputs).map_err(PdfError::Conversion)?;
        assemble_validated_output_pages(inputs).map_err(PdfError::Conversion)
    }
}
