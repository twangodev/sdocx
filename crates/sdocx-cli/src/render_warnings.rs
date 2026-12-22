use sdocx::{
    BackgroundDiagnostic, GeometryDiagnostic, ObjectDiagnostic, PaintDiagnostic,
    PdfPageDiagnostics, RenderedPage, TextDiagnostic,
};
use std::{
    collections::HashSet,
    fmt,
    io::{self, Write},
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum WarningPage {
    Visible(usize),
    Pdf(usize),
}

impl fmt::Display for WarningPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Visible(index) => write!(f, "visible page {}", index + 1),
            Self::Pdf(index) => write!(f, "PDF page {}", index + 1),
        }
    }
}

pub(super) struct PageWarnings<'a> {
    location: WarningPage,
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
            location: match page.paper_page {
                Some(paper) => WarningPage::Pdf(paper.index),
                None => WarningPage::Visible(page.page_index),
            },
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
            location: WarningPage::Visible(page_index),
            source_page_index: page.source_page_index,
            text: &page.text_diagnostics,
            objects: &page.object_diagnostics,
            geometry: &page.geometry_diagnostics,
            paint: &page.paint_diagnostics,
            backgrounds: &page.background_diagnostics,
        }
    }

    fn write_to(self, out: &mut impl Write) -> io::Result<()> {
        let page = self.location;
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
            writeln!(
                out,
                "Warning [{:?}] {page}: font {:?}{affected}",
                diagnostic.kind, diagnostic.family,
            )?;
        }
        for diagnostic in self.objects {
            writeln!(
                out,
                "Warning [{:?}] {page}: object at UTF-16 offset {}",
                diagnostic.kind, diagnostic.anchor_utf16,
            )?;
        }
        for diagnostic in self.paint {
            let source = SourceOffset(diagnostic.source_offset);
            writeln!(
                out,
                "Warning [{:?}] {page} (source page {source_page_number}): {:?} paint object UUID {:?}, {source}",
                diagnostic.kind, diagnostic.role, diagnostic.object_uuid,
            )?;
        }
        for diagnostic in self.backgrounds {
            match diagnostic {
                BackgroundDiagnostic::PdfPaperOmitted { .. } => writeln!(
                    out,
                    "Warning [PdfPaperOmitted] {page} (source page {source_page_number}): imported PDF background is omitted from this output",
                )?,
                BackgroundDiagnostic::PdfPaperRasterized { .. } => writeln!(
                    out,
                    "Warning [PdfPaperRasterized] {page} (source page {source_page_number}): imported PDF background was saved as an image. Its text cannot be selected.",
                )?,
                _ => writeln!(
                    out,
                    "Warning [{diagnostic:?}] {page} (source page {source_page_number})",
                )?,
            }
        }
        for diagnostic in self.geometry {
            let source = SourceOffset(diagnostic.source_offset);
            writeln!(
                out,
                "Warning [{:?}] {page} (source page {source_page_number}): geometry object UUID {:?}, {source}",
                diagnostic.kind, diagnostic.object_uuid,
            )?;
        }
        Ok(())
    }
}

pub(super) fn report_render_warnings<'a>(pages: impl IntoIterator<Item = PageWarnings<'a>>) {
    write_render_warnings(pages, &mut io::stderr().lock()).expect("write render warnings");
}

fn write_render_warnings<'a>(
    pages: impl IntoIterator<Item = PageWarnings<'a>>,
    out: &mut impl Write,
) -> io::Result<()> {
    let mut reported_pages = HashSet::new();
    for page in pages {
        if reported_pages.insert(page.location) {
            page.write_to(out)?;
        }
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use sdocx::{ObjectDiagnosticKind, PdfPaperPage};

    #[test]
    fn rasterized_paper_warns_once_for_a_repeated_sheet() {
        let mut page = PdfPageDiagnostics::new(2, 4);
        page.background_diagnostics
            .push(BackgroundDiagnostic::PdfPaperRasterized { record_count: 2 });
        let mut warnings = Vec::new();
        write_render_warnings(
            [&page, &page].into_iter().map(PageWarnings::from_pdf),
            &mut warnings,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(warnings).unwrap(),
            "Warning [PdfPaperRasterized] visible page 3 (source page 5): imported PDF background was saved as an image. Its text cannot be selected.\n"
        );
    }

    #[test]
    fn warnings_on_a_continuation_identify_the_downloaded_pdf_page() {
        let mut pages = [0, 1].map(|index| {
            let mut page = PdfPageDiagnostics::new(0, 0);
            page.paper_page = Some(PdfPaperPage { index, count: 2 });
            page
        });
        pages[1].object_diagnostics.push(ObjectDiagnostic {
            kind: ObjectDiagnosticKind::InvalidBounds,
            anchor_utf16: 17,
        });
        let mut warnings = Vec::new();
        write_render_warnings(pages.iter().map(PageWarnings::from_pdf), &mut warnings).unwrap();
        assert_eq!(
            String::from_utf8(warnings).unwrap(),
            "Warning [InvalidBounds] PDF page 2: object at UTF-16 offset 17\n"
        );
    }
}
