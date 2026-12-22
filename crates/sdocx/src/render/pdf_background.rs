use super::vector::Image;
use super::{BackgroundDiagnostic, DocumentTextCache, PageRenderMode, RenderOptions};
use crate::{DocumentMetadata, Page};

mod raster;

pub(super) use raster::PdfBackgroundCache;

#[derive(Default)]
pub(super) struct PdfBackground {
    pub images: Vec<Image>,
    pub diagnostics: Vec<BackgroundDiagnostic>,
    pub has_source: bool,
}

impl DocumentTextCache {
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
            PageRenderMode::Svg | PageRenderMode::Replay => false,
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
