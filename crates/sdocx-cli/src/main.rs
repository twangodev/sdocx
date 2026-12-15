mod render_warnings;

use clap::{Parser, ValueEnum};
use render_warnings::{PageWarnings, report_render_warnings};
use sdocx::{Document, LayoutDocument, PageTemplate, PageTemplateSource, RenderOptions};
use std::fs;
use std::path::PathBuf;

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
enum Format {
    Svg,
    Png,
    Pdf,
}

fn resolve_format(
    flag: Option<Format>,
    output: Option<&std::path::Path>,
) -> Result<Format, String> {
    if let Some(f) = flag {
        return Ok(f);
    }
    match output
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("svg") => Ok(Format::Svg),
        Some("png") => Ok(Format::Png),
        Some("pdf") => Ok(Format::Pdf),
        Some(other) => Err(format!(
            "unknown output extension '.{other}'; use -f/--format to set svg, png or pdf"
        )),
        None => Ok(Format::Svg),
    }
}

impl Format {
    fn ext(self) -> &'static str {
        match self {
            Format::Svg => "svg",
            Format::Png => "png",
            Format::Pdf => "pdf",
        }
    }
}

fn load_fonts(font_files: &[PathBuf]) -> Result<sdocx::fonts::FontBook, String> {
    let bundled = sdocx::fonts::FontBook::default();
    if font_files.is_empty() {
        return Ok(bundled);
    }
    let mut fontdb = resvg::usvg::fontdb::Database::new();
    for path in font_files {
        let before = fontdb.faces().count();
        fontdb
            .load_font_file(path)
            .map_err(|error| format!("cannot load font {}: {error}", path.display()))?;
        if fontdb.faces().count() == before {
            return Err(format!("no usable font faces in {}", path.display()));
        }
    }
    for face in bundled.database().faces() {
        fontdb.load_font_source(face.source.clone());
    }
    fontdb.set_sans_serif_family("Roboto");
    fontdb.set_monospace_family("Roboto Mono");
    Ok(sdocx::fonts::FontBook::new(std::sync::Arc::new(fontdb)))
}

fn png_raster_options(fonts: &sdocx::fonts::FontBook) -> resvg::usvg::Options<'static> {
    resvg::usvg::Options {
        font_resolver: sdocx::fonts::svg_font_resolver(&fonts.database()),
        fontdb: fonts.database(),
        ..Default::default()
    }
}

fn parse_pdf_dpi(value: &str) -> Result<f32, String> {
    let dpi = value.parse::<f32>().map_err(|error| error.to_string())?;
    if !dpi.is_finite() || dpi <= 0.0 {
        return Err("PDF DPI must be finite and greater than zero".into());
    }
    Ok(dpi)
}

fn parse_pdf_load_width(value: &str) -> Result<u32, String> {
    let width = value.parse::<u32>().map_err(|error| error.to_string())?;
    if !(32..=i32::MAX as u32).contains(&width) {
        return Err("PDF load width must be between 32 and 2147483647".into());
    }
    Ok(width)
}

fn validate_pdf_only_options(
    format: Format,
    has_pdf_dpi: bool,
    has_pdf_load_width: bool,
) -> Result<(), &'static str> {
    if format != Format::Pdf && has_pdf_dpi {
        return Err("--pdf-dpi applies to PDF output; use -f pdf or a .pdf output path");
    }
    if format != Format::Pdf && has_pdf_load_width {
        return Err("--pdf-load-width applies to PDF output; use -f pdf or a .pdf output path");
    }
    Ok(())
}

fn validate_marker2_option(format: Format, enabled: bool) -> Result<(), &'static str> {
    if enabled && format == Format::Png {
        return Err(
            "--marker2-at-2x requires SVG or PDF output; PNG renders at 1 pixel per page unit",
        );
    }
    Ok(())
}

fn svg_to_png(svg: &str, options: &resvg::usvg::Options<'_>) -> Result<Vec<u8>, String> {
    let tree =
        resvg::usvg::Tree::from_str(svg, options).map_err(|e| format!("invalid SVG: {e}"))?;
    let size = tree.size().to_int_size();
    let (w, h) = (size.width(), size.height());
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| "failed to allocate pixmap".to_string())?;
    let mut pm = pixmap.as_mut();
    resvg::render(&tree, resvg::tiny_skia::Transform::identity(), &mut pm);
    pixmap
        .encode_png()
        .map_err(|e| format!("PNG encode failed: {e}"))
}

#[derive(Parser)]
#[command(name = "sdocx", version, about = "Parse Samsung Notes .sdocx files")]
struct Cli {
    #[arg(help = "Path to an .sdocx file")]
    path: PathBuf,

    #[arg(
        long,
        help = "Report stored hash matches, mismatches and unavailable checks during conversion"
    )]
    verify_integrity: bool,

    #[arg(
        short,
        long,
        help = "Output path (format inferred from extension; defaults to input with the selected format extension)"
    )]
    output: Option<PathBuf>,

    #[arg(
        short,
        long,
        value_enum,
        help = "Output format (overrides extension inference)"
    )]
    format: Option<Format>,

    #[arg(
        long = "font",
        value_name = "PATH",
        help = "Additional font for SVG/PNG/PDF rendering; repeat for multiple files"
    )]
    font_files: Vec<PathBuf>,

    #[arg(long, value_parser = parse_pdf_dpi, help = "SVG units per inch for PDF physical page size (default: 96)")]
    pdf_dpi: Option<f32>,

    #[arg(
        long,
        value_name = "WIDTH",
        value_parser = parse_pdf_load_width,
        help = "Samsung Notes load width for PDF-backed notes; preserves stored width by default"
    )]
    pdf_load_width: Option<u32>,

    #[arg(
        long,
        help = "Experimental Marker2 fringe: assert final rasterization is axis-aligned at exactly 2 pixels per page unit (SVG/PDF only; zoom or transforms change coverage)"
    )]
    marker2_at_2x: bool,

    #[arg(
        long,
        value_name = "RANGE",
        help = "Visible pages to export, e.g. 1-3,5 (default: all pages)"
    )]
    pages: Option<String>,
}

fn print_info(doc: &Document, layout: &LayoutDocument) {
    if let Some(dims) = doc.metadata.page_dimensions {
        eprintln!("Page dimensions: {} x {}", dims.0, dims.1);
    }
    if let Some(bg) = doc.metadata.background_color {
        eprintln!("Document background: #{:02x}{:02x}{:02x}", bg.r, bg.g, bg.b);
    }
    if let (Some(dimensions), Some(padding)) =
        (doc.metadata.flow_dimensions, doc.metadata.flow_page_padding)
    {
        eprintln!(
            "Text flow: {} x {}, padding {} x {}",
            dimensions.0, dimensions.1, padding.0, padding.1
        );
    }
    if let Some(margins) = doc
        .metadata
        .note_text
        .as_ref()
        .and_then(|text| text.margins)
    {
        eprintln!(
            "Text margins: {:.0}, {:.0}, {:.0}, {:.0}",
            margins[0], margins[1], margins[2], margins[3]
        );
    }
    if let Some(enabled) = doc.metadata.dark_mode_compatibility {
        eprintln!("Dark mode compatibility: {enabled}");
    }
    eprintln!(
        "{} visible page(s), {} stored page record(s)",
        layout.pages.len(),
        layout.stored_page_count
    );
    for (i, layout_page) in layout.pages.iter().enumerate() {
        let page = &layout_page.page;
        let mut stroke_count = 0usize;
        let mut point_count = 0usize;
        let mut colors = std::collections::HashSet::new();
        let mut strokes_with_pressure = 0usize;
        for stroke in page.strokes() {
            stroke_count += 1;
            point_count += stroke.points.len();
            colors.insert(stroke.color);
            if !stroke.pressures.is_empty() {
                strokes_with_pressure += 1;
            }
        }
        eprintln!(
            "  Page {}: {} x {}, background {}, template {}, {} strokes, {} points, {} colors, {} with pressure",
            i,
            page.width,
            page.height,
            page.background_color
                .map(|color| format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b))
                .unwrap_or_else(|| "none".to_string()),
            page.template
                .map(|template| {
                    let source_index = page
                        .background
                        .pdf_paper
                        .as_ref()
                        .and_then(|records| records.first())
                        .map(|record| record.page_index);
                    format_template(template, source_index)
                })
                .unwrap_or_else(|| "none".to_string()),
            stroke_count,
            point_count,
            colors.len(),
            strokes_with_pressure,
        );
    }
}

fn format_template(template: PageTemplate, source_index: Option<i32>) -> String {
    match template.source {
        PageTemplateSource::BuiltIn => format!("built-in {}", template.id),
        PageTemplateSource::CustomPdf { page_index } => {
            match source_index.filter(|index| *index < 0 && *index as u32 == page_index) {
                Some(index) => format!("custom PDF page index {index}"),
                None => format!("custom PDF page {}", u64::from(page_index) + 1),
            }
        }
        _ => format!("template {}", template.id),
    }
}

fn write_page_bytes(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes)
        .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
    eprintln!("Wrote {} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

enum PageWriter<'a> {
    Svg,
    Png(&'a resvg::usvg::Options<'static>),
}

impl PageWriter<'_> {
    fn write(&self, path: &std::path::Path, svg: &str) -> Result<(), String> {
        match self {
            Self::Svg => write_page_bytes(path, svg.as_bytes()),
            Self::Png(options) => write_page_bytes(path, &svg_to_png(svg, options)?),
        }
    }
}

fn main() {
    if let Err(error) = convert(Cli::parse()) {
        eprintln!("Error: {error}");
        std::process::exit(1);
    }
}

fn convert(cli: Cli) -> Result<(), String> {
    let options = sdocx::ParseOptions {
        verify_integrity: cli.verify_integrity,
        ..Default::default()
    };
    let parsed = sdocx::parse_detailed_with_options(&cli.path, &options)
        .map_err(|error| error.to_string())?;
    for diagnostic in &parsed.report.diagnostics {
        if let Some(entry) = &diagnostic.archive_entry {
            eprintln!(
                "Warning [{:?}] {entry}: {}",
                diagnostic.code, diagnostic.message
            );
        } else {
            eprintln!("Warning [{:?}]: {}", diagnostic.code, diagnostic.message);
        }
    }
    if let Some(integrity) = &parsed.integrity {
        for (name, counts) in [
            ("note", integrity.note),
            ("objects", integrity.objects),
            ("layers", integrity.layers),
            ("pages", integrity.pages),
            ("manifest", integrity.manifest),
        ] {
            eprintln!(
                "Integrity {name}: {} matched, {} mismatched, {} unavailable",
                counts.matched, counts.mismatched, counts.unavailable
            );
        }
    }
    let doc = parsed.into_document();
    let layout = sdocx::layout_document(&doc);

    print_info(&doc, &layout);

    let format = resolve_format(cli.format, cli.output.as_deref())?;
    validate_pdf_only_options(format, cli.pdf_dpi.is_some(), cli.pdf_load_width.is_some())?;
    validate_marker2_option(format, cli.marker2_at_2x)?;
    let mut render_options = RenderOptions::default();
    render_options.marker2_output_scale = cli.marker2_at_2x.then_some(2);
    let fonts = load_fonts(&cli.font_files)?;

    let output_base = cli
        .output
        .unwrap_or_else(|| cli.path.with_extension(format.ext()));
    let page_indices = match cli.pages.as_deref() {
        Some(selection) => sdocx::parse_page_selection(selection, layout.pages.len())
            .map_err(|error| error.to_string())?,
        None => (0..layout.pages.len()).collect(),
    };

    let png_options;
    let writer = match format {
        Format::Pdf => {
            let mut options = sdocx::PdfOptions::from_font_book(&fonts);
            if let Some(dpi) = cli.pdf_dpi {
                options.dpi = dpi;
            }
            options.pdf_paper_fixed_axis_size = cli.pdf_load_width;
            let output = sdocx::render_layout_pages_pdf_detailed_with_fonts(
                &doc,
                &layout,
                &page_indices,
                &render_options,
                &options,
                &fonts,
            )
            .map_err(|error| error.to_string())?;
            report_render_warnings(output.pages.iter().map(PageWarnings::from_pdf));
            let page_count = output.pages.len();
            let pdf = output.bytes;
            fs::write(&output_base, &pdf)
                .map_err(|error| format!("failed to write {}: {error}", output_base.display()))?;
            eprintln!(
                "Wrote {} ({} bytes, {} pages)",
                output_base.display(),
                pdf.len(),
                page_count
            );
            return Ok(());
        }
        Format::Svg => PageWriter::Svg,
        Format::Png => {
            png_options = png_raster_options(&fonts);
            PageWriter::Png(&png_options)
        }
    };

    let mut text_cache = sdocx::DocumentTextCache::default();
    let rendered_pages: Vec<_> = page_indices
        .iter()
        .map(|&index| {
            text_cache
                .render_layout_page_svg(&doc, &layout, index, &render_options, &fonts)
                .expect("validated visible page index")
        })
        .collect();
    report_render_warnings(
        page_indices
            .iter()
            .copied()
            .zip(&rendered_pages)
            .map(|(page_index, page)| PageWarnings::from_svg(page_index, page)),
    );

    if rendered_pages.len() == 1 {
        writer.write(&output_base, &rendered_pages[0].svg)?;
    } else {
        let stem = output_base
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        let ext = output_base
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or(format.ext());
        for (index, rendered_page) in page_indices.iter().zip(rendered_pages) {
            let path = output_base.with_file_name(format!("{stem}_page{index}.{ext}"));
            writer.write(&path, &rendered_page.svg)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Cli, Format, resolve_format};
    use clap::Parser;
    use std::path::Path;

    #[test]
    fn output_format_uses_the_flag_or_the_last_extension() {
        assert_eq!(resolve_format(None, None), Ok(Format::Svg));
        assert!(resolve_format(None, Some(Path::new("out.gif"))).is_err());
        for (extensions, inferred) in [
            (["svg", "SVG", "sVg"], Format::Svg),
            (["png", "PNG", "pNg"], Format::Png),
            (["pdf", "PDF", "PdF"], Format::Pdf),
        ] {
            for extension in extensions {
                let output = format!("first draft.2.{extension}");
                let path = Some(Path::new(&output));
                assert_eq!(resolve_format(None, path), Ok(inferred));
                for flag in [Format::Svg, Format::Png, Format::Pdf] {
                    assert_eq!(resolve_format(Some(flag), path), Ok(flag));
                }
            }
        }
    }

    #[test]
    fn custom_pdf_template_display_preserves_negative_source_indices() {
        for index in [-1, i32::MIN] {
            let template = sdocx::PageTemplate {
                id: 0,
                source: sdocx::PageTemplateSource::CustomPdf {
                    page_index: index as u32,
                },
            };
            assert_eq!(
                super::format_template(template, Some(index)),
                format!("custom PDF page index {index}")
            );
        }
        for (index, expected) in [
            (0, "custom PDF page 1"),
            (i32::MAX as u32, "custom PDF page 2147483648"),
            (u32::MAX, "custom PDF page 4294967296"),
        ] {
            let template = sdocx::PageTemplate {
                id: 0,
                source: sdocx::PageTemplateSource::CustomPdf { page_index: index },
            };
            assert_eq!(super::format_template(template, None), expected);
        }
    }

    #[test]
    fn default_font_resources_keep_native_names_and_one_database() {
        let fonts = super::load_fonts(&[]).unwrap();
        assert!(fonts.native_name_config().is_some());
        let options = super::png_raster_options(&fonts);
        assert!(std::sync::Arc::ptr_eq(&options.fontdb, &fonts.database()));
    }

    fn rasterized(svg: &str) -> resvg::tiny_skia::Pixmap {
        let options = super::png_raster_options(&super::load_fonts(&[]).unwrap());
        let png = super::svg_to_png(svg, &options).unwrap();
        resvg::tiny_skia::Pixmap::decode_png(&png).unwrap()
    }

    #[test]
    fn explicit_fonts_win_over_the_same_bundled_faces() {
        use resvg::usvg::fontdb::{Family, Query, Source};
        let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../sdocx/assets/fonts");
        let regular = fonts.join("Roboto-Regular.ttf");
        let mono = fonts.join("RobotoMono-Regular.ttf");
        let cli = Cli::try_parse_from([
            Path::new("sdocx"),
            Path::new("note.sdocx"),
            Path::new("--font"),
            &regular,
            Path::new("--font"),
            &mono,
        ])
        .unwrap();
        let explicit = super::load_fonts(&cli.font_files).unwrap();
        assert!(explicit.native_name_config().is_none());
        let options = super::png_raster_options(&explicit);
        for (family, file) in [("Roboto", regular), ("Roboto Mono", mono)] {
            let selected = options
                .fontdb
                .query(&Query {
                    families: &[Family::Name(family)],
                    ..Default::default()
                })
                .unwrap();
            match options.fontdb.face_source(selected).unwrap().0 {
                Source::File(path) | Source::SharedFile(path, _) => assert_eq!(path, file),
                _ => panic!("expected the explicitly supplied {family} file"),
            }
        }
    }

    fn pdf_option(flag: &str, value: &str) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(["sdocx", "note.sdocx", "-f", "pdf", flag, value])
    }

    #[test]
    fn pdf_scale_must_be_finite_and_positive() {
        for value in ["0", "NaN", "inf", "-96", "words"] {
            assert!(pdf_option("--pdf-dpi", value).is_err(), "dpi {value}");
        }
        assert_eq!(
            pdf_option("--pdf-dpi", "129.6").unwrap().pdf_dpi,
            Some(129.6)
        );
    }

    #[test]
    fn pdf_load_width_accepts_only_the_native_signed_range() {
        for value in ["0", "31", "2147483648", "4294967295", "-1080", "words"] {
            assert!(
                pdf_option("--pdf-load-width", value).is_err(),
                "width {value}"
            );
        }
        for width in [32, 1080, i32::MAX as u32] {
            let cli = pdf_option("--pdf-load-width", &width.to_string()).unwrap();
            assert_eq!(cli.pdf_load_width, Some(width));
        }
    }

    #[test]
    fn svg_to_png_rasterizes_bundled_text() {
        for (family, text, background, ink) in [
            ("Arial, sans-serif", "visible", "#252525", 255),
            ("Roboto Mono, monospace", "fn main()", "#fcfcfc", 37),
        ] {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="60">
                <rect width="200" height="60" fill="{background}"/>
                <text x="5" y="40" fill="rgb({ink},{ink},{ink})" font-family="{family}" font-size="32">{text}</text>
            </svg>"#
            );
            let image = rasterized(&svg);
            assert!(
                image
                    .data()
                    .as_chunks::<4>()
                    .0
                    .contains(&[ink, ink, ink, 255]),
                "missing {family} text"
            );
        }
    }

    #[test]
    fn rendered_grid_preserves_page_size_and_fractional_tile_pitch() {
        let document = sdocx::Document {
            pages: vec![sdocx::Page {
                uuid: "page".into(),
                width: 1080,
                height: 1527,
                content_bbox: Default::default(),
                background_color: None,
                template: Some(sdocx::PageTemplate {
                    id: 7,
                    source: sdocx::PageTemplateSource::BuiltIn,
                }),
                background: Default::default(),
                objects: vec![],
            }],
            metadata: sdocx::DocumentMetadata {
                default_page_dimensions: Some((1080, 1527)),
                orientation: Some(0),
                ..Default::default()
            },
        };
        let svg = &sdocx::render_document_svg(&document, &Default::default())[0].svg;
        let pixels = rasterized(svg);
        assert_eq!((pixels.width(), pixels.height()), (1080, 1527));
        // Far-away intersections catch cumulative rounding of fractional tile
        // pitches (53.5 x 48.6), which a first-dot assertion would miss.
        for (x, y) in [(963, 859), (107, 1491)] {
            let offset = (y * 1080 + x) * 4;
            assert!(
                pixels.data()[offset] < 225,
                "missing grid intersection at {x},{y}"
            );
        }
        assert_eq!(&pixels.data()[(20 * 1080 + 963) * 4..][..3], &[252; 3]);
    }
}
