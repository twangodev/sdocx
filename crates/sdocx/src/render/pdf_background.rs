use super::vector::{Image, Scene};
use super::{
    BackgroundDiagnostic, DocumentTextCache, PageRenderMode, PageSceneRequest, RenderOptions,
    RenderedPage, fonts::FontBook,
};
use crate::{
    Document, DocumentMetadata, LayoutDocument, Page, PdfPaperRecord, Progress, ProgressStage,
};

mod raster;
mod tiles;

pub(super) use raster::PdfBackgroundCache;
pub use tiles::PdfViewport;

/// A prepared viewer page with a stable vector layer and replaceable PDF detail.
/// Rebuild it when the document, fonts or render options change.
pub struct PdfPagePreview {
    page: RenderedPage,
    scene: Scene,
    records: Vec<PdfPaperRecord>,
}

impl PdfPagePreview {
    /// Refine only the visible paper. Use the same source document used at preparation.
    pub fn render(
        &mut self,
        document: &Document,
        cache: &mut DocumentTextCache,
        viewport: PdfViewport,
    ) -> RenderedPage {
        let regions = viewport.tiles(self.page.width, self.page.height, &self.records);
        let images =
            cache
                .pdf_backgrounds
                .render_regions(&document.metadata, &self.records, &regions);
        let mut page = self.page.clone();
        page.svg = self.scene.render_with_paper_detail(images);
        page
    }
}

#[derive(Default)]
pub(super) struct PdfBackground {
    pub images: Vec<(usize, Image)>,
    pub diagnostics: Vec<BackgroundDiagnostic>,
    pub has_source: bool,
}

impl DocumentTextCache {
    /// Prepare the ordinary page once, including a whole-sheet background for panning.
    pub fn prepare_pdf_preview(
        &mut self,
        document: &Document,
        layout: &LayoutDocument,
        page_index: usize,
        options: &RenderOptions,
        fonts: &FontBook,
        observer: &mut dyn FnMut(Progress),
    ) -> Option<PdfPagePreview> {
        let layout_page = layout.pages.get(page_index)?;
        self.bind(document, options, fonts);
        let (page, scene) = self.prepare_page(
            document,
            PageSceneRequest::full_page(layout_page),
            options,
            fonts,
            PageRenderMode::Preview,
            observer,
        );
        observer(Progress::pending(ProgressStage::Finalizing));
        let records = layout_page
            .page
            .background
            .pdf_paper
            .clone()
            .unwrap_or_default();
        Some(PdfPagePreview {
            page,
            scene,
            records,
        })
    }

    pub(super) fn prepare_pdf_background(
        &mut self,
        page: &Page,
        metadata: &DocumentMetadata,
        options: &RenderOptions,
        mode: PageRenderMode,
    ) -> PdfBackground {
        let records = page.background.pdf_paper.as_deref().unwrap_or_default();
        if records.is_empty() {
            return PdfBackground::default();
        }
        let pdf_export = match mode {
            PageRenderMode::Svg | PageRenderMode::Replay | PageRenderMode::Preview => false,
            #[cfg(feature = "pdf")]
            PageRenderMode::RetainedPdf {
                preserve_paper: true,
            } => {
                return PdfBackground {
                    has_source: true,
                    ..Default::default()
                };
            }
            #[cfg(feature = "pdf")]
            PageRenderMode::RetainedPdf {
                preserve_paper: false,
            } => true,
        };

        let images = self
            .pdf_backgrounds
            .render(page, records, metadata, options);
        let missing = records.len() - images.len();
        let mut diagnostics = Vec::new();
        if missing > 0 {
            diagnostics.push(BackgroundDiagnostic::PdfPaperOmitted {
                record_count: missing,
            });
        } else if pdf_export {
            diagnostics.push(BackgroundDiagnostic::PdfPaperRasterized {
                record_count: records.len(),
            });
        }
        PdfBackground {
            has_source: !images.is_empty(),
            images,
            diagnostics,
        }
    }
}
