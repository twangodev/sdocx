use super::{document, page_with_uncolored_stroke};
use crate::render::{self, RenderOptions, render_document_svg, render_layout_page_svg};
use crate::{Color, layout_document};

#[test]
fn renders_page_dimensions_background_and_source_index() {
    let mut page = page_with_uncolored_stroke();
    page.width = 1080;
    page.height = 1527;
    page.background_color = Some(Color {
        r: 0xcb,
        g: 0xda,
        b: 0xdd,
    });
    let pages = render_document_svg(&document(page), &RenderOptions::default());

    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].source_page_index, 0);
    assert_eq!((pages[0].width, pages[0].height), (1080, 1527));
    assert!(pages[0].svg.contains(r#"viewBox="0.0 0.0 1080.0 1527.0""#));
    assert!(pages[0].svg.contains(r##"fill="#cbdadd""##));
}

#[test]
fn renders_a_page_from_a_precomputed_layout() {
    let document = document(page_with_uncolored_stroke());
    let layout = layout_document(&document);
    let rendered =
        render_layout_page_svg(&document, &layout, 0, &RenderOptions::default()).unwrap();

    assert_eq!(rendered.source_page_index, 0);
    assert!(rendered.svg.contains(r#"viewBox="0.0 0.0 100.0 100.0""#));
    assert!(render_layout_page_svg(&document, &layout, 1, &RenderOptions::default()).is_none());
}

#[test]
fn svg_preview_reports_retained_pdf_paper_background_omission() {
    let mut page = page_with_uncolored_stroke();
    page.background.pdf_paper = Some(vec![crate::PdfPaperRecord {
        media_id: -1000,
        page_index: 0,
        rectangle: crate::PdfPaperRectangle::Unspecified([0; 16]),
    }]);
    let imported_document = document(page);
    let rendered = render_document_svg(&imported_document, &RenderOptions::default()).remove(0);
    assert_eq!(
        rendered.background_diagnostics,
        [render::BackgroundDiagnostic::PdfPaperOmitted { record_count: 1 }]
    );

    let mut page = page_with_uncolored_stroke();
    page.background.pdf_paper = Some(Vec::new());
    let document = document(page);
    assert!(
        render_document_svg(&document, &RenderOptions::default())[0]
            .background_diagnostics
            .is_empty()
    );
}

#[test]
fn native_paths_reject_unrepresentable_coordinates_without_drawing_a_prefix() {
    let mut bytes = 2_u32.to_le_bytes().to_vec();
    for (verb, x, y) in [(1_u8, 10_f64, 20_f64), (2, f64::MAX, 30.)] {
        bytes.push(verb);
        bytes.extend(x.to_le_bytes());
        bytes.extend(y.to_le_bytes());
    }
    assert!(matches!(
        render::native_svg_path(&bytes),
        Err(render::GeometryDiagnosticKind::UnrepresentablePath)
    ));
}
