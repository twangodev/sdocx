use base64::Engine;
use pdf_writer::{Pdf, Rect, Ref};

use super::{document, page_with_uncolored_stroke};
use crate::{
    ArchiveResource, ArchiveResourceContent, BackgroundDiagnostic, Document, DocumentTextCache,
    MediaManifest, MediaManifestEntry, PdfPaperRecord, PdfPaperRectangle, RenderColorMode,
    RenderOptions, RenderedPage, fonts::FontBook, layout_document, render_document_svg,
};

fn solid_pdf(rgb: &str) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let [catalog, pages, page, stream] = [1, 2, 3, 4].map(Ref::new);
    pdf.catalog(catalog).pages(pages);
    pdf.pages(pages).kids([page]).count(1);
    pdf.page(page)
        .parent(pages)
        .media_box(Rect::new(0., 0., 80., 80.))
        .contents(stream)
        .resources();
    pdf.stream(stream, format!("{rgb} rg 0 0 80 80 re f").as_bytes());
    pdf.finish()
}

fn paper() -> PdfPaperRecord {
    PdfPaperRecord {
        media_id: 7,
        page_index: 0,
        rectangle: PdfPaperRectangle::Integer([0, 0, 100, 100]),
    }
}

fn note(records: Vec<PdfPaperRecord>) -> Document {
    let mut document = document(page_with_uncolored_stroke());
    document.pages[0].background.pdf_paper = Some(records);
    document.metadata.media_manifest = Some(MediaManifest {
        format_version: 4000,
        entries: vec![MediaManifestEntry {
            bind_id: 7,
            file_name: "2.pdf".into(),
            sha256: None,
            reference_count: 1,
            modified_time_raw: 0,
            is_attached: false,
            trailing_data: Vec::new(),
        }],
        trailing_data: Vec::new(),
    });
    document.metadata.archive_resources.push(ArchiveResource {
        name: "media/2.pdf".into(),
        archive_id: Some(2),
        content: ArchiveResourceContent::Opaque {
            data: solid_pdf("1 0 0"),
        },
    });
    document
}

fn paper_png(page: &RenderedPage) -> Vec<u8> {
    let xml = roxmltree::Document::parse(&page.svg).unwrap();
    let image = xml
        .descendants()
        .find(|node| node.has_tag_name("image"))
        .unwrap();
    let data = image
        .attribute("href")
        .unwrap()
        .strip_prefix("data:image/png;base64,")
        .unwrap();
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .unwrap()
}

#[test]
fn preview_and_replay_share_paper_below_the_vector_stroke() {
    let document = note(vec![paper()]);
    let layout = layout_document(&document);
    let mut cache = DocumentTextCache::default();
    let fonts = FontBook::default();
    let options = RenderOptions {
        color_mode: RenderColorMode::Dark,
        ..Default::default()
    };
    let preview = cache
        .render_layout_page_svg(&document, &layout, 0, &options, &fonts)
        .unwrap();
    let replay = cache
        .render_layout_page_replay_svg(&document, &layout, 0, &options, &fonts)
        .unwrap();
    assert!(preview.background_diagnostics.is_empty());
    assert!(
        preview.svg.find("<image").unwrap() < preview.svg.find(r##"stroke="#1a1a1a""##).unwrap()
    );
    assert!(replay.svg.find("<image").unwrap() < replay.svg.find("data-replay-stroke").unwrap());
    assert_eq!(paper_png(&preview), paper_png(&replay));
    let tree = resvg::usvg::Tree::from_str(&preview.svg, &Default::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(100, 100).unwrap();
    resvg::render(&tree, Default::default(), &mut pixmap.as_mut());
    assert_eq!(pixmap.pixel(75, 75).unwrap().red(), 255);
    assert_eq!(pixmap.pixel(75, 75).unwrap().green(), 0);
    let ink = pixmap.pixel(5, 5).unwrap();
    assert!(
        ink.red() < 128,
        "expected dark antialiased ink, got {ink:?}"
    );
}

#[test]
fn changing_output_width_or_source_bytes_invalidates_the_raster() {
    let mut document = note(vec![paper()]);
    let layout = layout_document(&document);
    let mut cache = DocumentTextCache::default();
    let fonts = FontBook::default();
    let mut png = |doc: &Document, width| {
        let options = RenderOptions {
            pdf_background_width: Some(width),
            ..Default::default()
        };
        let page = cache
            .render_layout_page_svg(doc, &layout, 0, &options, &fonts)
            .unwrap();
        assert_eq!((page.width, page.height), (100, 100));
        paper_png(&page)
    };
    let original = png(&document, 100);
    let bigger = png(&document, 200);
    assert_eq!(imagesize::blob_size(&bigger).unwrap().width, 200);
    assert_eq!(original, png(&document, 100));
    document.metadata.archive_resources[0].content = ArchiveResourceContent::Opaque {
        data: solid_pdf("0 0 1"),
    };
    assert_ne!(original, png(&document, 100));
}

#[test]
fn saved_rectangles_are_painted_in_order_and_only_failed_placements_are_reported() {
    let document = note(vec![
        PdfPaperRecord {
            rectangle: PdfPaperRectangle::Integer([0, 0, 100, 50]),
            ..paper()
        },
        PdfPaperRecord {
            media_id: -1000,
            ..paper()
        },
        PdfPaperRecord {
            media_id: 2,
            ..paper()
        },
        PdfPaperRecord {
            page_index: 10,
            ..paper()
        },
        PdfPaperRecord {
            page_index: -1,
            ..paper()
        },
        PdfPaperRecord {
            rectangle: PdfPaperRectangle::Integer([5, 5, 5, 90]),
            ..paper()
        },
        PdfPaperRecord {
            rectangle: PdfPaperRectangle::LegacyFloatBits([f32::NAN.to_bits(); 4]),
            ..paper()
        },
        PdfPaperRecord {
            rectangle: PdfPaperRectangle::LegacyFloatBits(
                [10.5, 50., 89.5, 100.].map(f32::to_bits),
            ),
            ..paper()
        },
    ]);
    let page = render_document_svg(&document, &RenderOptions::default()).remove(0);
    let xml = roxmltree::Document::parse(&page.svg).unwrap();
    let images = xml
        .descendants()
        .filter(|node| node.has_tag_name("image"))
        .map(|node| {
            ["x", "y", "width", "height"]
                .map(|name| node.attribute(name).unwrap().parse::<f64>().unwrap())
        })
        .collect::<Vec<_>>();
    assert_eq!(images, [[0., 0., 100., 50.], [10.5, 50., 79., 50.]]);
    assert_eq!(
        page.background_diagnostics,
        [BackgroundDiagnostic::PdfPaperOmitted { record_count: 6 }]
    );
}

#[test]
fn overlapping_paper_keeps_saved_order_across_source_changes() {
    let mut document = note(vec![
        paper(),
        PdfPaperRecord {
            media_id: 8,
            rectangle: PdfPaperRectangle::Integer([0, 30, 100, 100]),
            ..paper()
        },
        PdfPaperRecord {
            rectangle: PdfPaperRectangle::Integer([0, 60, 100, 100]),
            ..paper()
        },
    ]);
    let entries = &mut document.metadata.media_manifest.as_mut().unwrap().entries;
    entries.push(MediaManifestEntry {
        bind_id: 8,
        file_name: "blue.pdf".into(),
        ..entries[0].clone()
    });
    document.metadata.archive_resources.push(ArchiveResource {
        name: "media/blue.pdf".into(),
        archive_id: None,
        content: ArchiveResourceContent::Opaque {
            data: solid_pdf("0 0 1"),
        },
    });
    let page = render_document_svg(&document, &RenderOptions::default()).remove(0);
    assert!(page.background_diagnostics.is_empty());
    let tree = resvg::usvg::Tree::from_str(&page.svg, &Default::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(100, 100).unwrap();
    resvg::render(&tree, Default::default(), &mut pixmap.as_mut());
    let colors = [15, 45, 75].map(|y| {
        let pixel = pixmap.pixel(50, y).unwrap();
        [pixel.red(), pixel.green(), pixel.blue()]
    });
    assert_eq!(colors, [[255, 0, 0], [0, 0, 255], [255, 0, 0]]);

    let mut cache = DocumentTextCache::default();
    let mut preview = cache
        .prepare_pdf_preview(
            &document,
            &layout_document(&document),
            0,
            &RenderOptions::default(),
            &FontBook::default(),
            &mut |_| {},
        )
        .unwrap();
    let tiled = preview.render(
        &document,
        &mut cache,
        crate::PdfViewport::new(4000, [1750, 250, 2210, 3600]).unwrap(),
    );
    let tree = resvg::usvg::Tree::from_str(&tiled.svg, &Default::default()).unwrap();
    let mut refined = resvg::tiny_skia::Pixmap::new(100, 100).unwrap();
    resvg::render(&tree, Default::default(), &mut refined.as_mut());
    for y in [15, 45, 75] {
        assert_eq!(refined.pixel(50, y), pixmap.pixel(50, y));
    }
}

#[test]
fn invalid_pdf_keeps_ink_and_reports_the_missing_paper() {
    let mut document = note(vec![paper()]);
    document.metadata.archive_resources[0].content = ArchiveResourceContent::Opaque {
        data: b"not a PDF".to_vec(),
    };
    let page = render_document_svg(&document, &RenderOptions::default()).remove(0);
    assert!(page.svg.contains(r##"stroke="#1a1a1a""##));
    assert!(!page.svg.contains("<image"));
    assert_eq!(
        page.background_diagnostics,
        [BackgroundDiagnostic::PdfPaperOmitted { record_count: 1 }]
    );
}

#[test]
fn zoom_replaces_only_the_visible_tiles_between_paper_and_ink() {
    let note = note(vec![paper()]);
    let layout = layout_document(&note);
    let mut cache = DocumentTextCache::default();
    let mut preview = cache
        .prepare_pdf_preview(
            &note,
            &layout,
            0,
            &RenderOptions::default(),
            &FontBook::default(),
            &mut |_| {},
        )
        .unwrap();
    let mut draw = |edges| {
        preview.render(
            &note,
            &mut cache,
            crate::PdfViewport::new(8192, edges).unwrap(),
        )
    };
    let left = draw([0, 0, 1010, 490]);
    let right = draw([8000, 8000, 8192, 8192]);
    assert_eq!(left.svg.matches("<image").count(), 3);
    assert_eq!(right.svg.matches("<image").count(), 2);
    assert!(left.svg.find("<image").unwrap() < left.svg.find("data-pdf-detail").unwrap());
    assert!(left.svg.rfind("<image").unwrap() < left.svg.find(r##"stroke="#1a1a1a""##).unwrap());
    assert_eq!(
        left.svg.split_once("</g>").unwrap().1,
        right.svg.split_once("</g>").unwrap().1
    );
    assert_eq!(left.svg, draw([0, 0, 1010, 490]).svg);
    let export = render_document_svg(&note, &RenderOptions::default()).remove(0);
    assert_eq!(paper_png(&left), paper_png(&export));
    assert!(!export.svg.contains("data-pdf-detail"));
}

#[test]
fn inverted_preview_and_replay_share_contrasting_ink_and_invert_every_tile() {
    let mut document = note(vec![paper()]);
    document.metadata.dark_mode_compatibility = Some(false);
    let layout = layout_document(&document);
    let mut cache = DocumentTextCache::default();
    let mut options = RenderOptions::default();
    let fonts = FontBook::default();
    let original = cache
        .render_layout_page_svg(&document, &layout, 0, &options, &fonts)
        .unwrap();
    options.invert_pdf_paper = true;
    let preview = cache
        .render_layout_page_svg(&document, &layout, 0, &options, &fonts)
        .unwrap();
    let replay = cache
        .render_layout_page_replay_svg(&document, &layout, 0, &options, &fonts)
        .unwrap();
    let tiled = cache
        .prepare_pdf_preview(&document, &layout, 0, &options, &fonts, &mut |_| {})
        .unwrap()
        .render(
            &document,
            &mut cache,
            crate::PdfViewport::new(8192, [0, 0, 768, 768]).unwrap(),
        );
    assert_ne!(paper_png(&original), paper_png(&preview));
    for page in [preview, replay, tiled] {
        assert!(page.svg.contains(r##"stroke="#ffffff""##));
        let xml = roxmltree::Document::parse(&page.svg).unwrap();
        for image in xml.descendants().filter(|node| node.has_tag_name("image")) {
            let data = image
                .attribute("href")
                .unwrap()
                .strip_prefix("data:image/png;base64,")
                .unwrap();
            let png = base64::engine::general_purpose::STANDARD
                .decode(data)
                .unwrap();
            let pixel = resvg::tiny_skia::Pixmap::decode_png(&png)
                .unwrap()
                .pixel(10, 10)
                .unwrap();
            assert_eq!(
                [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()],
                [0, 255, 255, 255]
            );
        }
    }
    options.invert_pdf_paper = false;
    assert_eq!(
        original,
        cache
            .render_layout_page_svg(&document, &layout, 0, &options, &fonts)
            .unwrap()
    );
}

#[test]
fn inversion_leaves_pages_without_drawable_paper_unchanged() {
    for records in [
        vec![],
        vec![PdfPaperRecord {
            media_id: -1000,
            ..paper()
        }],
    ] {
        let doc = note(records);
        let mut options = RenderOptions::default();
        let expected = render_document_svg(&doc, &options);
        options.invert_pdf_paper = true;
        assert_eq!(render_document_svg(&doc, &options), expected);
    }
}
