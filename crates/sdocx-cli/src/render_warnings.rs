use sdocx::{
    BackgroundDiagnostic, GeometryDiagnostic, ObjectDiagnostic, PaintDiagnostic,
    PdfPageDiagnostics, RenderedPage, TextDiagnostic,
};
use std::{collections::HashSet, fmt};

pub(super) struct PageWarnings<'a> {
    page_index: usize,
    source_page_index: usize,
    text: &'a [TextDiagnostic],
    objects: &'a [ObjectDiagnostic],
    geometry: &'a [GeometryDiagnostic],
    paint: &'a [PaintDiagnostic],
    backgrounds: &'a [BackgroundDiagnostic],
}

impl<'a> PageWarnings<'a> {
    pub(super) fn from_pdf(page: &'a PdfPageDiagnostics) -> Self {
        Self {
            page_index: page.page_index,
            source_page_index: page.source_page_index,
            text: &page.text_diagnostics,
            objects: &page.object_diagnostics,
            geometry: &page.geometry_diagnostics,
            paint: &page.paint_diagnostics,
            backgrounds: &page.background_diagnostics,
        }
    }

    pub(super) fn from_svg(page_index: usize, page: &'a RenderedPage) -> Self {
        Self {
            page_index,
            source_page_index: page.source_page_index,
            text: &page.text_diagnostics,
            objects: &page.object_diagnostics,
            geometry: &page.geometry_diagnostics,
            paint: &page.paint_diagnostics,
            backgrounds: &page.background_diagnostics,
        }
    }

    fn report(self) {
        let page_number = self.page_index + 1;
        let source_page_number = self.source_page_index + 1;
        for diagnostic in self.text {
            let codepoints = diagnostic
                .codepoints
                .iter()
                .map(|value| format!("U+{value:04X}"))
                .collect::<Vec<_>>()
                .join(", ");
            let affected = if codepoints.is_empty() {
                String::new()
            } else {
                format!("; codepoints {codepoints}")
            };
            eprintln!(
                "Warning [{:?}] visible page {page_number}: font {:?}{affected}",
                diagnostic.kind, diagnostic.family,
            );
        }
        for diagnostic in self.objects {
            eprintln!(
                "Warning [{:?}] visible page {page_number}: object at UTF-16 offset {}",
                diagnostic.kind, diagnostic.anchor_utf16,
            );
        }
        for diagnostic in self.paint {
            let source = SourceOffset(diagnostic.source_offset);
            eprintln!(
                "Warning [{:?}] visible page {page_number} (source page {source_page_number}): {:?} paint object UUID {:?}, {source}",
                diagnostic.kind, diagnostic.role, diagnostic.object_uuid,
            );
        }
        for diagnostic in self.backgrounds {
            match diagnostic {
                BackgroundDiagnostic::PdfPaperOmitted { .. } => eprintln!(
                    "Warning [PdfPaperOmitted] visible page {page_number} (source page {source_page_number}): imported PDF background is omitted from this output",
                ),
                _ => eprintln!(
                    "Warning [{diagnostic:?}] visible page {page_number} (source page {source_page_number})",
                ),
            }
        }
        for diagnostic in self.geometry {
            let source = SourceOffset(diagnostic.source_offset);
            eprintln!(
                "Warning [{:?}] visible page {page_number} (source page {source_page_number}): geometry object UUID {:?}, {source}",
                diagnostic.kind, diagnostic.object_uuid,
            );
        }
    }
}

pub(super) fn report_render_warnings<'a>(pages: impl IntoIterator<Item = PageWarnings<'a>>) {
    let mut reported_pages = HashSet::new();
    for page in pages {
        if reported_pages.insert(page.page_index) {
            page.report();
        }
    }
}

struct SourceOffset(Option<usize>);

impl fmt::Display for SourceOffset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(offset) => write!(f, "page payload byte offset {offset}"),
            None => f.write_str("no retained page payload byte offset"),
        }
    }
}
