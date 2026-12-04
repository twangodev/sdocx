use crate::{Progress, ProgressStage};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use self::svg::{SurfaceExt, SvgError, SvgSettings};
use krilla::{
    Document as PdfDocument, SerializeSettings,
    geom::Size,
    page::PageSettings,
    tagging::{TagGroup, TagTree},
};

mod ink_field;
mod paper_scale;
mod paper_segments;
mod paper_selection;
mod paper_support;
mod svg;

#[cfg(test)]
#[path = "pdf/font_identity_tests.rs"]
mod font_identity_tests;
use crate::render::{DocumentTextCache, NativeInkRegistry, NativePdfPainter, NativeTextRegistry};
use crate::{
    Document, GeometryDiagnostic, LayoutDocument, ObjectDiagnostic, PaintDiagnostic, RenderOptions,
    RenderedPage, TextDiagnostic,
    fonts::{FontBook, NativeFontNameConfig, SvgFontFamilies},
};

pub use usvg::fontdb;

pub(crate) fn validate_radial_ink(
    records: &[[f32; 9]],
    bounds: crate::BoundingBox,
    saved_alpha: f32,
    enhanced_antialias: bool,
) -> Result<(), String> {
    ink_field::validate_radial(
        records,
        saved_alpha,
        if enhanced_antialias {
            ink_field::PdfRadialCoverage::EnhancedMax
        } else {
            ink_field::PdfRadialCoverage::DirectSourceOver
        },
        bounds,
    )
}

pub(crate) fn validate_radial_circles(
    records: &[ink_field::PdfRadialCircleRecord],
    bounds: crate::BoundingBox,
    saved_alpha: f32,
) -> Result<(), String> {
    ink_field::radial_circles::compile(
        records,
        [bounds.x_min, bounds.y_min, bounds.x_max, bounds.y_max],
        saved_alpha,
    )
    .map(|_| ())
}

const PDF_POINTS_PER_INCH: f32 = 72.0;
const MAX_PDF_PAGE_POINTS: f32 = 14_400.0;
const MAX_PNG_DECODED_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct PdfOptions {
    pub dpi: f32,
    pub font_database: Arc<fontdb::Database>,
    pub native_font_names: Option<NativeFontNameConfig>,
    /// Load retained PDF-paper notes at this native portrait fixed-axis size.
    /// `None` preserves the stored page-header coordinate system.
    pub pdf_paper_fixed_axis_size: Option<u32>,
    retained_fonts: Option<FontBook>,
}

impl PdfOptions {
    pub fn new(font_database: Arc<fontdb::Database>) -> Self {
        Self {
            dpi: 96.0,
            font_database,
            native_font_names: None,
            pdf_paper_fixed_axis_size: None,
            retained_fonts: None,
        }
    }

    pub fn from_font_book(fonts: &FontBook) -> Self {
        Self {
            dpi: 96.0,
            font_database: fonts.database(),
            native_font_names: fonts.native_name_config().cloned(),
            pdf_paper_fixed_axis_size: None,
            retained_fonts: Some(fonts.clone()),
        }
    }

    fn font_book(&self) -> FontBook {
        if let Some(fonts) = &self.retained_fonts
            && Arc::ptr_eq(&self.font_database, &fonts.database())
            && self.native_font_names.as_ref() == fonts.native_name_config()
        {
            return fonts.clone();
        }
        let fonts = FontBook::new(self.font_database.clone());
        match &self.native_font_names {
            Some(configuration) => fonts.with_native_name_config(configuration.clone()),
            None => fonts,
        }
    }
}

impl Default for PdfOptions {
    fn default() -> Self {
        Self::from_font_book(&FontBook::default())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PdfOutput {
    pub bytes: Vec<u8>,
    /// Render diagnostics in exported page order, including repeated selections.
    pub pages: Vec<PdfPageDiagnostics>,
}

impl PdfOutput {
    /// Construct an export with diagnostics in output page order.
    pub fn new(bytes: Vec<u8>, pages: Vec<PdfPageDiagnostics>) -> Self {
        Self { bytes, pages }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[non_exhaustive]
pub struct PdfPageDiagnostics {
    /// The selected page's index in the supplied visible layout.
    pub page_index: usize,
    /// Index of the backing page in the parsed document.
    pub source_page_index: usize,
    pub text_diagnostics: Vec<TextDiagnostic>,
    pub object_diagnostics: Vec<ObjectDiagnostic>,
    pub geometry_diagnostics: Vec<GeometryDiagnostic>,
    pub paint_diagnostics: Vec<PaintDiagnostic>,
    pub background_diagnostics: Vec<crate::BackgroundDiagnostic>,
}

impl PdfPageDiagnostics {
    /// Construct an empty report for one selected page and its backing source.
    pub fn new(page_index: usize, source_page_index: usize) -> Self {
        Self {
            page_index,
            source_page_index,
            text_diagnostics: Vec::new(),
            object_diagnostics: Vec::new(),
            geometry_diagnostics: Vec::new(),
            paint_diagnostics: Vec::new(),
            background_diagnostics: Vec::new(),
        }
    }

    fn from_rendered_page(page_index: usize, page: RenderedPage) -> Self {
        Self {
            page_index,
            source_page_index: page.source_page_index,
            text_diagnostics: page.text_diagnostics,
            object_diagnostics: page.object_diagnostics,
            geometry_diagnostics: page.geometry_diagnostics,
            paint_diagnostics: page.paint_diagnostics,
            background_diagnostics: page.background_diagnostics,
        }
    }
}

/// Rendering error page indices are zero-based output ordinals, including repeated selections.
/// `InvalidPageIndex` instead reports the requested index in the supplied visible layout.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PdfError {
    #[error("cannot export a PDF with no visible pages")]
    EmptyDocument,
    #[error("PDF DPI must be finite and greater than zero")]
    InvalidDpi,
    #[error("PDF-paper fixed-axis size must be greater than 31 and fit the native signed range")]
    InvalidPdfPaperFixedAxisSize,
    #[error("invalid PDF dimensions for page {page_index}")]
    InvalidPageSize { page_index: usize },
    #[error("visible page index {page_index} is out of bounds")]
    InvalidPageIndex { page_index: usize },
    #[error(
        "cannot export output page {output_page_index} (source page {source_page_index}): {record_count} retained PDF paper record(s) are not supported by this export route"
    )]
    UnsupportedPdfPaper {
        output_page_index: usize,
        source_page_index: usize,
        record_count: usize,
    },
    #[error("unsupported retained text on page {page_index}: {message}")]
    UnsupportedText { page_index: usize, message: String },
    #[error("invalid SVG on page {page_index}: {message}")]
    InvalidSvg { page_index: usize, message: String },
    #[error("invalid image on page {page_index}: {message}")]
    InvalidImage { page_index: usize, message: String },
    #[error("PDF export failed: {0}")]
    Conversion(String),
}

pub fn render_document_pdf(
    document: &Document,
    render_options: &RenderOptions,
    pdf_options: &PdfOptions,
) -> Result<Vec<u8>, PdfError> {
    let fonts = pdf_options.font_book();
    let layout = crate::layout_document(document);
    let indices = (0..layout.pages.len()).collect::<Vec<_>>();
    render_layout_pages_pdf_with_fonts(
        document,
        &layout,
        &indices,
        render_options,
        pdf_options,
        &fonts,
    )
}

/// Export selected visible pages using the authoritative Rust text and font plans.
/// The supplied font book controls both measurement and SVG carrier parsing.
pub fn render_layout_pages_pdf_with_fonts(
    document: &Document,
    layout: &LayoutDocument,
    page_indices: &[usize],
    render_options: &RenderOptions,
    pdf_options: &PdfOptions,
    fonts: &crate::fonts::FontBook,
) -> Result<Vec<u8>, PdfError> {
    render_layout_pages_pdf_detailed_with_fonts(
        document,
        layout,
        page_indices,
        render_options,
        pdf_options,
        fonts,
    )
    .map(|output| output.bytes)
}

/// Export selected pages and retain nonfatal diagnostics from the same render plans.
pub fn render_layout_pages_pdf_detailed_with_fonts(
    document: &Document,
    layout: &LayoutDocument,
    page_indices: &[usize],
    render_options: &RenderOptions,
    pdf_options: &PdfOptions,
    fonts: &crate::fonts::FontBook,
) -> Result<PdfOutput, PdfError> {
    render_layout_pages_pdf_detailed_with_cache(
        document,
        layout,
        page_indices,
        render_options,
        pdf_options,
        fonts,
        &mut DocumentTextCache::default(),
    )
}

/// Reuse document text preparation across previews and selected-page PDF exports.
pub fn render_layout_pages_pdf_detailed_with_cache(
    document: &Document,
    layout: &LayoutDocument,
    page_indices: &[usize],
    render_options: &RenderOptions,
    pdf_options: &PdfOptions,
    fonts: &crate::fonts::FontBook,
    cache: &mut DocumentTextCache,
) -> Result<PdfOutput, PdfError> {
    render_layout_pages_pdf_detailed_with_cache_and_progress(
        document,
        layout,
        page_indices,
        render_options,
        pdf_options,
        fonts,
        cache,
        &mut |_| {},
    )
}

/// Export the same selected-page PDF while reporting vector composition and writing.
#[allow(clippy::too_many_arguments)]
pub fn render_layout_pages_pdf_detailed_with_cache_and_progress(
    document: &Document,
    layout: &LayoutDocument,
    page_indices: &[usize],
    render_options: &RenderOptions,
    pdf_options: &PdfOptions,
    fonts: &crate::fonts::FontBook,
    cache: &mut DocumentTextCache,
    observer: &mut dyn FnMut(Progress),
) -> Result<PdfOutput, PdfError> {
    let mut pdf_options = pdf_options.clone();
    pdf_options.font_database = fonts.database();
    let selected_pages = page_indices
        .iter()
        .map(|&page_index| {
            layout
                .pages
                .get(page_index)
                .ok_or(PdfError::InvalidPageIndex { page_index })
        })
        .collect::<Result<Vec<_>, PdfError>>()?;

    let requested_fixed_axis = pdf_options.pdf_paper_fixed_axis_size;
    if requested_fixed_axis.is_some_and(|axis| axis <= 31 || axis > i32::MAX as u32) {
        return Err(PdfError::InvalidPdfPaperFixedAxisSize);
    }
    let has_selected_pdf_paper = selected_pages.first().is_some_and(|page| {
        page.page
            .background
            .pdf_paper
            .as_ref()
            .is_some_and(|records| !records.is_empty())
    });
    let normalized = if has_selected_pdf_paper {
        requested_fixed_axis
            .map(|axis| paper_scale::normalize_for_fixed_axis(document, layout, page_indices, axis))
            .transpose()?
    } else {
        None
    };
    let mut svg_safe_options = render_options.clone();
    svg_safe_options.old_pencil_svg_profile = false;
    let render_options = &svg_safe_options;
    let (paper_document, paper_layout, paper_profile) = normalized
        .as_ref()
        .map(|normalized| {
            (
                normalized.document.as_ref(),
                normalized.layout.as_ref(),
                Some(normalized.profile),
            )
        })
        .unwrap_or((document, layout, None));
    let mut paper_cache = DocumentTextCache::for_paper_export();
    let body_query_snapshot = has_selected_pdf_paper
        .then(|| {
            paper_layout.pages.first().and_then(|page| {
                paper_cache.continuous_body_query_snapshot(
                    paper_document,
                    page,
                    render_options,
                    fonts,
                )
            })
        })
        .flatten();

    // A validated SingleX plan owns its expanded physical-page topology. The
    // normal scene path below remains unchanged for documents without retained
    // PDF paper, while unsupported retained-paper cases fail closed here.
    let paper_plan = paper_support::plan_singlex_pdf_paper(
        paper_document,
        paper_layout,
        page_indices,
        paper_profile,
        body_query_snapshot.as_ref(),
    )
    .map_err(|error| error.to_pdf_error())?;
    if let Some(plan) = paper_plan {
        return paper_support::render_singlex_pdf_paper_plan(
            paper_document,
            paper_layout,
            plan,
            render_options,
            &pdf_options,
            fonts,
            &mut paper_cache,
            observer,
        );
    }

    for (output_page_index, layout_page) in selected_pages.iter().enumerate() {
        let record_count = layout_page
            .page
            .background
            .pdf_paper
            .as_ref()
            .map_or(0, Vec::len);
        if record_count > 0 {
            return Err(PdfError::UnsupportedPdfPaper {
                output_page_index,
                source_page_index: layout_page.source_page_index,
                record_count,
            });
        }
    }
    let scenes =
        cache.render_layout_page_scenes(document, &selected_pages, render_options, fonts, observer);
    let bytes = render_scenes_pdf_with_progress(&scenes, &pdf_options, observer)?;
    let pages = page_indices
        .iter()
        .copied()
        .zip(scenes)
        .map(|(page_index, scene)| PdfPageDiagnostics::from_rendered_page(page_index, scene.page))
        .collect();
    Ok(PdfOutput::new(bytes, pages))
}

pub fn render_svg_pages_pdf(
    pages: &[RenderedPage],
    options: &PdfOptions,
) -> Result<Vec<u8>, PdfError> {
    for (output_page_index, page) in pages.iter().enumerate() {
        let record_count = page
            .background_diagnostics
            .iter()
            .map(|diagnostic| match diagnostic {
                crate::BackgroundDiagnostic::PdfPaperOmitted { record_count } => *record_count,
            })
            .fold(0_usize, usize::saturating_add);
        if record_count > 0 {
            return Err(PdfError::UnsupportedPdfPaper {
                output_page_index,
                source_page_index: page.source_page_index,
                record_count,
            });
        }
    }
    render_pages_pdf(
        pages.iter().map(|page| PdfPage {
            page,
            content: PdfPageContent::Svg,
            text_error: None,
        }),
        options,
    )
}

enum PdfPageContent<'a> {
    Svg,
    Retained {
        text: &'a NativeTextRegistry,
        ink: &'a NativeInkRegistry,
    },
}

struct PdfPage<'a> {
    page: &'a RenderedPage,
    content: PdfPageContent<'a>,
    text_error: Option<&'a str>,
}

#[cfg(test)]
pub(crate) fn render_native_scene_pdf_for_test(
    scene: &crate::render::RenderedScene,
    options: &PdfOptions,
) -> Result<Vec<u8>, PdfError> {
    render_pages_pdf(
        [PdfPage {
            page: &scene.page,
            content: PdfPageContent::Retained {
                text: &scene.text,
                ink: &scene.ink,
            },
            text_error: scene.text_error.as_deref(),
        }],
        options,
    )
}

fn render_pages_pdf<'a>(
    pages: impl IntoIterator<Item = PdfPage<'a>>,
    options: &PdfOptions,
) -> Result<Vec<u8>, PdfError> {
    Ok(render_pages_pdf_with_progress(pages, options, &mut |_| {})?.bytes)
}

pub(crate) fn render_scenes_pdf_with_progress(
    scenes: &[crate::render::RenderedScene],
    options: &PdfOptions,
    observer: &mut dyn FnMut(Progress),
) -> Result<Vec<u8>, PdfError> {
    Ok(GeneratedPdf::from_scenes(scenes, options, observer)?.bytes)
}

struct PreparedPdfPage<'a> {
    tree: usvg::Tree,
    size: Size,
    content: PdfPageContent<'a>,
    uses_airbrush: bool,
}

struct PdfPageParser<'a> {
    options: &'a PdfOptions,
    physical_families: SvgFontFamilies,
    font_resolver: usvg::FontResolver<'static>,
    data_resolver: usvg::ImageHrefDataResolverFn<'static>,
}

impl<'a> PdfPageParser<'a> {
    fn new(options: &'a PdfOptions) -> Self {
        let physical_families = SvgFontFamilies::new(&options.font_database);
        let font_resolver = physical_families.usvg_resolver();
        Self {
            options,
            physical_families,
            font_resolver,
            data_resolver: usvg::ImageHrefResolver::default_data_resolver(),
        }
    }

    fn prepare<'p>(
        &self,
        source: PdfPage<'p>,
        page_index: usize,
    ) -> Result<PreparedPdfPage<'p>, PdfError> {
        let options = self.options;
        let image_error = Mutex::new(None);
        let font_error = Mutex::new(false);
        let physical_families = &self.physical_families;
        let usvg::FontResolver {
            select_font,
            select_fallback,
        } = &self.font_resolver;
        let data_resolver = &self.data_resolver;
        let rendered = source.page;
        if let Some(message) = source.text_error {
            return Err(PdfError::UnsupportedText {
                page_index,
                message: message.into(),
            });
        }
        let width = rendered.width as f32 * (PDF_POINTS_PER_INCH / options.dpi);
        let height = rendered.height as f32 * (PDF_POINTS_PER_INCH / options.dpi);
        if width > MAX_PDF_PAGE_POINTS || height > MAX_PDF_PAGE_POINTS {
            return Err(PdfError::InvalidPageSize { page_index });
        }
        let size = Size::from_wh(width, height).ok_or(PdfError::InvalidPageSize { page_index })?;
        let strict_images = matches!(source.content, PdfPageContent::Retained { .. });
        let svg_options = usvg::Options {
            fontdb: options.font_database.clone(),
            font_resolver: usvg::FontResolver {
                select_font: Box::new(|font, database| {
                    if let Some(usvg::FontFamily::Named(family)) = font.families().first()
                        && physical_families.is_unavailable(family)
                    {
                        *font_error.lock().unwrap() = true;
                    }
                    select_font(font, database)
                }),
                select_fallback: Box::new(|character, used_fonts, database| {
                    select_fallback(character, used_fonts, database)
                }),
            },
            image_href_resolver: usvg::ImageHrefResolver {
                resolve_data: Box::new(|mime, data, options| {
                    let Some(image) = data_resolver(mime, data, options) else {
                        if strict_images {
                            image_error.lock().unwrap().get_or_insert_with(|| {
                                format!("cannot resolve embedded {mime} image")
                            });
                        }
                        return None;
                    };
                    if let usvg::ImageKind::PNG(bytes) = &image {
                        // Krilla uses the same PNG decoder and EXPAND transform.
                        // This bounded decode already validates dimensions and
                        // expands indexed colors. Build the PDF image at draw time.
                        if let Err(error) = validate_png(bytes) {
                            image_error.lock().unwrap().get_or_insert(error);
                            return None;
                        }
                    } else if strict_images {
                        let admission = svg::raster_image(&image).and_then(|image| {
                            if let Some(image) = image {
                                let (width, height) = image.size();
                                if width == 0 || height == 0 {
                                    return Err("embedded image has zero dimensions".into());
                                }
                            }
                            Ok(())
                        });
                        if let Err(error) = admission {
                            image_error.lock().unwrap().get_or_insert(error);
                            return None;
                        }
                    }
                    Some(image)
                }),
                resolve_string: Box::new(|_, _| None),
            },
            ..Default::default()
        };
        let tree = usvg::Tree::from_str(&rendered.svg, &svg_options).map_err(|error| {
            PdfError::InvalidSvg {
                page_index,
                message: error.to_string(),
            }
        })?;
        if matches!(source.content, PdfPageContent::Svg) && *font_error.lock().unwrap() {
            return Err(PdfError::UnsupportedText {
                page_index,
                message: "the SVG's selected physical font is absent from the supplied database"
                    .into(),
            });
        }
        if let Some(message) = image_error.lock().unwrap().take() {
            return Err(PdfError::InvalidImage {
                page_index,
                message,
            });
        }
        if tree.size().width() != rendered.width as f32
            || tree.size().height() != rendered.height as f32
        {
            return Err(PdfError::InvalidPageSize { page_index });
        }
        Ok(PreparedPdfPage {
            tree,
            size,
            content: source.content,
            uses_airbrush: rendered.svg.contains("sdocx-airbrush-v2-r8-"),
        })
    }
}

fn render_pages_pdf_with_progress<'a>(
    pages: impl IntoIterator<Item = PdfPage<'a>>,
    options: &PdfOptions,
    observer: &mut dyn FnMut(Progress),
) -> Result<GeneratedPdf, PdfError> {
    if !options.dpi.is_finite() || options.dpi <= 0.0 {
        return Err(PdfError::InvalidDpi);
    }
    let parser = PdfPageParser::new(options);
    let mut pdf = PdfDocument::new_with(SerializeSettings {
        render_svg_glyph_fn: svg::render_svg_glyph,
        ..Default::default()
    });
    let mut painter = NativePdfPainter::new(options.dpi);
    let mut tags = TagTree::default();
    let mut page_count = 0;
    let mut retained_text = false;
    let mut has_airbrush = false;
    let mut ink_fields = Vec::new();
    let pages = pages.into_iter();
    let (lower, upper) = pages.size_hint();
    let total = (upper == Some(lower)).then_some(lower);
    observer(Progress::new(ProgressStage::WritingPdf, 0, total));
    for (page_index, source) in pages.enumerate() {
        page_count += 1;
        let PreparedPdfPage {
            tree,
            size,
            content,
            uses_airbrush,
        } = parser.prepare(source, page_index)?;
        has_airbrush |= uses_airbrush;
        let mut page = pdf.start_page_with(PageSettings::new(size));
        let mut surface = page.surface();
        if let PdfPageContent::Retained {
            text: registry,
            ink,
        } = content
        {
            retained_text = true;
            let page_tags = draw_retained_page(
                &mut surface,
                &tree,
                size,
                registry,
                ink,
                page_index,
                &mut painter,
            )
            .map_err(|error| match error {
                SvgError::Text(message) => PdfError::UnsupportedText {
                    page_index,
                    message,
                },
                SvgError::Image(message) => PdfError::InvalidImage {
                    page_index,
                    message,
                },
                SvgError::Filter(message) => {
                    PdfError::Conversion(format!("page {page_index}: {message}"))
                }
                SvgError::Ink(message) => PdfError::Conversion(format!(
                    "page {page_index}: native ink lowering failed: {message}"
                )),
            })?;
            for tag in page_tags {
                tags.push(tag);
            }
            for (id, entry) in ink.iter() {
                let marker_id = id.marker_id(page_index).ok_or_else(|| {
                    PdfError::Conversion("native ink marker ID exceeds supported range".into())
                })?;
                ink_fields.push(ink_field::PdfInkField::from_native(
                    marker_id,
                    &entry.payload,
                    entry.bounds,
                ));
            }
        } else {
            surface
                .draw_svg(&tree, size, SvgSettings::default())
                .ok_or_else(|| PdfError::Conversion(format!("cannot draw page {page_index}")))?;
        }
        surface.finish();
        page.finish();
        observer(Progress::new(ProgressStage::WritingPdf, page_count, total));
    }
    if page_count == 0 {
        return Err(PdfError::EmptyDocument);
    }
    if retained_text {
        pdf.set_tag_tree(tags);
    }
    observer(Progress::pending(ProgressStage::Finalizing));
    let bytes = pdf
        .finish()
        .map_err(|error| PdfError::Conversion(error.to_string()))?;
    finalize_generated_pdf(bytes, retained_text, has_airbrush, &ink_fields)
}

fn finalize_generated_pdf(
    bytes: Vec<u8>,
    retained_text: bool,
    has_airbrush: bool,
    fields: &[ink_field::PdfInkField<'_>],
) -> Result<GeneratedPdf, PdfError> {
    let mut pdf = GeneratedPdf {
        bytes,
        document: None,
    };
    if retained_text {
        pdf.rewrite(
            "nested ActualText normalization",
            flatten_nested_actual_text,
        )?;
    }
    if has_airbrush {
        pdf.rewrite("PDF function deduplication", |document| {
            Ok(deduplicate_exponential_functions(document))
        })?;
    }
    if !fields.is_empty() {
        pdf.rewrite("native ink PDF replacement", |document| {
            ink_field::replace_markers_in_document(document, fields)?;
            Ok(true)
        })?;
    }
    Ok(pdf)
}

struct GeneratedPdf {
    bytes: Vec<u8>,
    document: Option<lopdf::Document>,
}

impl GeneratedPdf {
    fn from_scenes(
        scenes: &[crate::render::RenderedScene],
        options: &PdfOptions,
        observer: &mut dyn FnMut(Progress),
    ) -> Result<Self, PdfError> {
        render_pages_pdf_with_progress(
            scenes.iter().map(|scene| PdfPage {
                page: &scene.page,
                content: PdfPageContent::Retained {
                    text: &scene.text,
                    ink: &scene.ink,
                },
                text_error: scene.text_error.as_deref(),
            }),
            options,
            observer,
        )
    }

    fn take_document(&mut self) -> lopdf::Result<lopdf::Document> {
        match self.document.take() {
            Some(document) => Ok(document),
            None => lopdf::Document::load_mem(&self.bytes),
        }
    }

    fn serialize(&mut self, mut document: lopdf::Document) -> std::io::Result<()> {
        self.bytes.clear();
        document.save_to(&mut self.bytes)
    }

    fn rewrite(
        &mut self,
        stage: &str,
        rewrite: impl FnOnce(&mut lopdf::Document) -> Result<bool, String>,
    ) -> Result<(), PdfError> {
        let failure = |error| PdfError::Conversion(format!("{stage} failed: {error}"));
        let mut document = self
            .take_document()
            .map_err(|error| failure(error.to_string()))?;
        if rewrite(&mut document).map_err(failure)? {
            // Keep the serialized graph authoritative after edits. A reload can
            // change object allocation, even with classic xrefs when deduplication
            // removes the highest object. An unchanged pass can share its graph.
            self.serialize(document)
                .map_err(|error| failure(error.to_string()))?;
        } else {
            self.document = Some(document);
        }
        Ok(())
    }
}

// Krilla emits a separate, immutable exponential function for every gradient
// stop. AirBrush's many hard-edge masks repeat only a handful of these.
fn deduplicate_exponential_functions(doc: &mut lopdf::Document) -> bool {
    use lopdf::{Object, ObjectId};
    use std::collections::HashMap;

    fn number(value: &Object) -> bool {
        matches!(value, Object::Integer(_) | Object::Real(_))
    }
    fn candidate(value: &Object) -> bool {
        let Object::Dictionary(dict) = value else {
            return false;
        };
        if dict.len() != 6 || dict.get(b"FunctionType").ok() != Some(&Object::Integer(2)) {
            return false;
        }
        if !dict.get(b"N").is_ok_and(number) {
            return false;
        }
        [b"Domain".as_slice(), b"Range", b"C0", b"C1"].iter().all(
            |key| matches!(dict.get(key), Ok(Object::Array(values)) if values.iter().all(number)),
        )
    }
    fn replace(value: &mut Object, redirects: &HashMap<ObjectId, ObjectId>) {
        match value {
            Object::Reference(id) => {
                if let Some(replacement) = redirects.get(id) {
                    *id = *replacement;
                }
            }
            Object::Array(values) => {
                for value in values {
                    replace(value, redirects);
                }
            }
            Object::Dictionary(dict) => {
                for (_, value) in dict.iter_mut() {
                    replace(value, redirects);
                }
            }
            Object::Stream(stream) => {
                for (_, value) in stream.dict.iter_mut() {
                    replace(value, redirects);
                }
            }
            _ => {}
        }
    }
    let mut canonical: HashMap<String, (ObjectId, Object)> = HashMap::new();
    let mut redirects = HashMap::new();
    for (&id, value) in &doc.objects {
        if !candidate(value) {
            continue;
        }
        let key = format!("{value:?}");
        if let Some((first, original)) = canonical.get(&key) {
            if original == value {
                redirects.insert(id, *first);
            }
        } else {
            canonical.insert(key, (id, value.clone()));
        }
    }
    if redirects.is_empty() {
        return false;
    }
    for value in doc.objects.values_mut() {
        replace(value, &redirects);
    }
    for (_, value) in doc.trailer.iter_mut() {
        replace(value, &redirects);
    }
    for id in redirects.keys() {
        doc.objects.remove(id);
    }
    true
}

/// Keep the source text from an outer tagged text block authoritative. Krilla
/// may emit nested ActualText spans for glyph mapping conflicts; several PDF
/// extractors concatenate those replacements with the enclosing replacement.
/// This only visits generated page content from SDK exports that retained text.
fn flatten_nested_actual_text(document: &mut lopdf::Document) -> Result<bool, String> {
    use lopdf::content::Content;

    let pages = document.get_pages().values().copied().collect::<Vec<_>>();
    let mut changed = false;
    for page_id in pages {
        let raw_content = document
            .get_page_content(page_id)
            .map_err(|error| error.to_string())?;
        let mut content = Content::decode(&raw_content).map_err(|error| error.to_string())?;
        if flatten_nested_actual_text_content(document, page_id, &mut content)? > 0 {
            let encoded = content.encode().map_err(|error| error.to_string())?;
            document
                .change_page_content(page_id, encoded)
                .map_err(|error| error.to_string())?;
            changed = true;
        }
    }
    Ok(changed)
}

fn flatten_nested_actual_text_content(
    document: &lopdf::Document,
    page_id: lopdf::ObjectId,
    content: &mut lopdf::content::Content,
) -> Result<usize, String> {
    use lopdf::Object;

    let mut stack = Vec::new();
    let mut active_actual_text = 0usize;
    let mut replacements_removed = 0;
    for operation in &mut content.operations {
        match operation.operator.as_str() {
            "BDC" => {
                let resolved = operation
                    .operands
                    .get(1)
                    .and_then(|properties| content_properties(document, page_id, properties));
                let has_actual_text = resolved
                    .as_ref()
                    .is_some_and(|properties| properties.has(b"ActualText"));
                if has_actual_text && active_actual_text > 0 {
                    let mut dictionary = resolved.unwrap().clone();
                    let operand = operation
                        .operands
                        .get_mut(1)
                        .ok_or_else(|| "BDC has no property operand".to_owned())?;
                    dictionary.remove(b"ActualText");
                    *operand = Object::Dictionary(dictionary);
                    replacements_removed += 1;
                    stack.push(false);
                } else {
                    if has_actual_text {
                        active_actual_text += 1;
                    }
                    stack.push(has_actual_text);
                }
            }
            "BMC" => stack.push(false),
            "EMC" => {
                let Some(owns_actual_text) = stack.pop() else {
                    return Err("unbalanced EMC in page content".into());
                };
                if owns_actual_text {
                    active_actual_text -= 1;
                }
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err("unclosed marked-content sequence in page content".into());
    }
    Ok(replacements_removed)
}

fn content_properties<'a>(
    document: &'a lopdf::Document,
    page_id: lopdf::ObjectId,
    properties: &'a lopdf::Object,
) -> Option<&'a lopdf::Dictionary> {
    use lopdf::Object;

    fn dictionary<'a>(
        document: &'a lopdf::Document,
        object: &'a Object,
    ) -> Option<&'a lopdf::Dictionary> {
        match object {
            Object::Dictionary(dictionary) => Some(dictionary),
            Object::Reference(id) => document.get_dictionary(*id).ok(),
            _ => None,
        }
    }

    match properties {
        Object::Dictionary(dictionary) => Some(dictionary),
        Object::Name(name) => {
            let (direct, inherited) = document.get_page_resources(page_id).ok()?;
            let resources = direct.or_else(|| {
                inherited
                    .iter()
                    .find_map(|id| document.get_dictionary(*id).ok())
            })?;
            let properties = dictionary(document, resources.get(b"Properties").ok()?)?;
            dictionary(document, properties.get(name).ok()?)
        }
        _ => None,
    }
}

fn draw_retained_page(
    surface: &mut krilla::surface::Surface<'_>,
    tree: &usvg::Tree,
    size: Size,
    registry: &NativeTextRegistry,
    ink_registry: &NativeInkRegistry,
    page_index: usize,
    painter: &mut NativePdfPainter,
) -> Result<Vec<TagGroup>, SvgError> {
    let node_index = match (registry.len(), ink_registry.len()) {
        (0, 0) => SvgNodeIndex::default(),
        _ => SvgNodeIndex::new(tree.root()),
    };
    let mut nodes = HashMap::with_capacity(registry.len());
    for (id, block) in registry.iter() {
        let svg_id = id.svg_id();
        let Some(usvg::Node::Text(text)) = node_index.first(&svg_id) else {
            return Err(SvgError::Text(format!(
                "retained text {} was lost during SVG parsing",
                svg_id
            )));
        };
        nodes.insert(
            text.as_ref() as *const usvg::Text,
            (id, block, registry.visual_transform(id)),
        );
    }
    let mut ink_entries = HashMap::with_capacity(ink_registry.len());
    for (id, entry) in ink_registry.iter() {
        let svg_id = id.svg_id();
        let count = node_index.count(&svg_id);
        if count != 1 {
            return Err(SvgError::Ink(if count == 0 {
                format!("retained native ink {svg_id} was pruned from SVG")
            } else {
                format!("retained native ink {svg_id} has duplicate SVG IDs")
            }));
        }
        let Some(usvg::Node::Group(group)) = node_index.first(&svg_id) else {
            return Err(SvgError::Ink(format!(
                "retained native ink {} was lost during SVG parsing",
                svg_id
            )));
        };
        ink_entries.insert(group.id().to_owned(), (id, entry));
    }
    let ink_ids = ink_entries
        .keys()
        .cloned()
        .collect::<std::collections::HashSet<_>>();
    let mut painted_ink = std::collections::HashSet::with_capacity(ink_entries.len());
    let mut tags = HashMap::with_capacity(registry.len());
    let mut ink_hook = |group: &usvg::Group, surface: &mut krilla::surface::Surface<'_>| {
        let Some((id, entry)) = ink_entries.get(group.id()) else {
            return Err("native ink group identity disappeared during traversal".into());
        };
        if group.opacity().get().to_bits() != (entry.opacity as f32).to_bits() {
            return Err("native ink SVG opacity no longer matches its typed record".into());
        }
        if !painted_ink.insert(id.svg_id()) {
            return Err("native ink group was encountered more than once".into());
        }
        let marker_id = id
            .marker_id(page_index)
            .ok_or("native ink marker ID exceeds the supported page or entry range")?;
        ink_field::emit_marker(surface, marker_id, entry.bounds)
    };
    surface.draw_svg_with_text_and_ink(
        tree,
        size,
        SvgSettings {
            reject_images: true,
            reject_rasterized_filters: true,
            ..Default::default()
        },
        &mut |text, surface| {
            let Some(&(id, block, visual_transform)) = nodes.get(&(text as *const usvg::Text))
            else {
                return Ok(false);
            };
            if tags.contains_key(&id) {
                return Err("retained text was painted more than once".into());
            }
            if registry.omitted(id) {
                tags.insert(id, None);
                return Ok(true);
            }
            if let Some(transform) = visual_transform {
                let [a, b, c, d, e, f] = transform.inverse();
                surface.push_transform(&krilla::geom::Transform::from_row(
                    a as f32, b as f32, c as f32, d as f32, e as f32, f as f32,
                ));
            }
            let result = if registry.visual_only(id) {
                painter.paint_visual_or_text(block, surface)
            } else {
                painter.paint(block, surface).map(Some)
            };
            if visual_transform.is_some() {
                surface.pop();
            }
            tags.insert(id, result.map_err(|error| error.to_string())?);
            Ok(true)
        },
        &ink_ids,
        &mut ink_hook,
    )?;
    if painted_ink.len() != ink_registry.len() {
        return Err(SvgError::Ink(
            "a registered native ink group was skipped by SVG traversal".into(),
        ));
    }
    registry
        .ordered_ids()
        .into_iter()
        .map(|id| {
            tags.remove(&id).ok_or_else(|| {
                SvgError::Text("retained text was skipped by an unsupported SVG effect".into())
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|tags| tags.into_iter().flatten().collect())
}

/// Counts include the named root; lookup follows usvg and only returns children.
#[derive(Default)]
struct SvgNodeIndex<'a> {
    occurrences: HashMap<&'a str, SvgNodeOccurrences<'a>>,
}

#[derive(Default)]
struct SvgNodeOccurrences<'a> {
    count: usize,
    first: Option<&'a usvg::Node>,
}

impl<'a> SvgNodeIndex<'a> {
    fn new(root: &'a usvg::Group) -> Self {
        fn visit<'a>(group: &'a usvg::Group, index: &mut SvgNodeIndex<'a>) {
            for child in group.children() {
                if !child.id().is_empty() {
                    let occurrence = index.occurrences.entry(child.id()).or_default();
                    occurrence.count += 1;
                    occurrence.first.get_or_insert(child);
                }
                if let usvg::Node::Group(group) = child {
                    visit(group, index);
                }
            }
        }
        let mut index = Self::default();
        if !root.id().is_empty() {
            index.occurrences.entry(root.id()).or_default().count = 1;
        }
        visit(root, &mut index);
        index
    }

    fn count(&self, id: &str) -> usize {
        self.occurrences.get(id).map_or(0, |entry| entry.count)
    }

    fn first(&self, id: &str) -> Option<&'a usvg::Node> {
        // usvg deliberately rejects empty IDs even when anonymous nodes exist.
        if id.is_empty() {
            return None;
        }
        self.occurrences.get(id).and_then(|entry| entry.first)
    }
}

fn validate_png(bytes: &[u8]) -> Result<(), String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
    let buffer_size = reader
        .output_buffer_size()
        .ok_or("PNG dimensions overflow")?;
    if buffer_size > MAX_PNG_DECODED_BYTES {
        return Err("decoded PNG exceeds the 64 MiB buffer limit".into());
    }
    let mut buffer = vec![0; buffer_size];
    reader
        .next_frame(&mut buffer)
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn repeated_exponential_functions_share_only_identical_dictionaries() {
        use lopdf::{Document, Object, dictionary};
        let mut doc = Document::with_version("1.7");
        let f = dictionary! {
            "FunctionType" => 2, "Domain" => vec![0.into(), 1.into()],
            "Range" => vec![0.into(), 1.into()], "C0" => vec![0.into()],
            "C1" => vec![1.into()], "N" => 1,
        };
        let a = doc.add_object(f.clone());
        let b = doc.add_object(f.clone());
        let mut different = f.clone();
        different.set("N", 2);
        let c = doc.add_object(different);
        let mut context = f;
        context.set("Extra", 1);
        let d = doc.add_object(context.clone());
        let e = doc.add_object(context);
        let stream = doc.add_object(lopdf::Stream::new(
            dictionary! { "Function" => Object::Reference(b) },
            b"unmodified stream content".to_vec(),
        ));
        let holder = doc.add_object(dictionary! { "Functions" => vec![Object::Reference(a), Object::Reference(b), Object::Reference(c), Object::Reference(d), Object::Reference(e)] });
        doc.trailer.set("Root", holder);
        doc.trailer.set("TestFunction", Object::Reference(b));
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        let out = super::finalize_generated_pdf(bytes, false, true, &[])
            .unwrap()
            .bytes;
        let result = Document::load_mem(&out).unwrap();
        let values = result
            .get_object(holder)
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"Functions")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(values[0], values[1]);
        assert_ne!(values[0], values[2]);
        assert_ne!(values[3], values[4]);
        assert!(!result.objects.contains_key(&b));
        assert!(result.objects.contains_key(&c));
        assert_eq!(
            result.trailer.get(b"TestFunction").unwrap(),
            &Object::Reference(a)
        );
        let stream = result.get_object(stream).unwrap().as_stream().unwrap();
        assert_eq!(stream.dict.get(b"Function").unwrap(), &Object::Reference(a));
        assert_eq!(stream.content, b"unmodified stream content");
    }

    use super::*;
    use crate::{BoundingBox, CoverageMesh};

    fn actual_text_properties(text: &str, mcid: i64) -> lopdf::Object {
        let mut properties = lopdf::Dictionary::new();
        properties.set(
            "ActualText",
            lopdf::Object::string_literal(text.as_bytes().to_vec()),
        );
        properties.set("MCID", lopdf::Object::Integer(mcid));
        lopdf::Object::Dictionary(properties)
    }

    fn bdc(properties: lopdf::Object) -> lopdf::content::Operation {
        lopdf::content::Operation::new(
            "BDC",
            vec![lopdf::Object::Name(b"Span".to_vec()), properties],
        )
    }

    fn marked_content(actual_texts: &[Option<&str>]) -> lopdf::content::Content {
        let mut operations = Vec::new();
        for (index, text) in actual_texts.iter().enumerate() {
            operations.push(bdc(match text {
                Some(text) => actual_text_properties(text, index as i64),
                None => lopdf::Object::Dictionary(lopdf::Dictionary::new()),
            }));
        }
        for _ in actual_texts {
            operations.push(lopdf::content::Operation::new("EMC", Vec::new()));
        }
        lopdf::content::Content { operations }
    }

    #[test]
    fn generated_pdf_mixed_rewrites_preserve_serialized_graph_boundaries() {
        use lopdf::{Document, Object, content::Content, dictionary, xref::XrefType};

        fn save(document: &mut Document) -> Vec<u8> {
            let mut bytes = Vec::new();
            document.save_to(&mut bytes).unwrap();
            bytes
        }

        let bounds = crate::BoundingBox {
            x_min: 1.0,
            y_min: 1.0,
            x_max: 5.0,
            y_max: 5.0,
        };
        let marker_id = 17;
        let records = [[3.0, 3.0, 1.0, 1.0, 0.0, 1.0, 0.2, 0.4, 0.7]];
        let fields = [ink_field::PdfInkField::radial_circles(
            marker_id, &records, 0.5, bounds,
        )];
        let mut source = PdfDocument::new();
        let mut page =
            source.start_page_with(PageSettings::new(Size::from_wh(20.0, 20.0).unwrap()));
        let mut surface = page.surface();
        ink_field::emit_marker(&mut surface, marker_id, bounds).unwrap();
        surface.finish();
        page.finish();
        let source = source.finish().unwrap();

        for xref_type in [
            XrefType::CrossReferenceTable,
            XrefType::CrossReferenceStream,
        ] {
            let mut document = Document::load_mem(&source).unwrap();
            document.reference_table.cross_reference_type = xref_type;
            let page_id = document.get_pages()[&1];
            let mut content = document.get_page_content(page_id).unwrap();
            content.push(b'\n');
            content.extend(
                marked_content(&[Some("outer"), Some("inner")])
                    .encode()
                    .unwrap(),
            );
            document.change_page_content(page_id, content).unwrap();
            let function = dictionary! {
                "FunctionType" => 2, "Domain" => vec![0.into(), 1.into()],
                "Range" => vec![0.into(), 1.into()], "C0" => vec![0.into()],
                "C1" => vec![1.into()], "N" => 1,
            };
            let canonical = document.add_object(function.clone());
            let duplicate = document.add_object(function);
            document.trailer.set("TestFunction", duplicate);
            let bytes = save(&mut document);

            // Model the previous per-pass serialization on the same generated input.
            let mut text = Document::load_mem(&bytes).unwrap();
            assert!(flatten_nested_actual_text(&mut text).unwrap());
            let mut airbrush = Document::load_mem(&save(&mut text)).unwrap();
            assert!(deduplicate_exponential_functions(&mut airbrush));
            let expected = ink_field::replace_markers(&save(&mut airbrush), &fields).unwrap();
            let actual = finalize_generated_pdf(bytes, true, true, &fields)
                .unwrap()
                .bytes;
            assert!(actual == expected, "different PDF bytes for {xref_type:?}");

            let result = Document::load_mem(&actual).unwrap();
            assert_eq!(
                result.trailer.get(b"TestFunction").unwrap(),
                &Object::Reference(canonical)
            );
            if matches!(xref_type, XrefType::CrossReferenceTable) {
                // The removed last ID becomes available again when the classic xref is read.
                assert!(result.get_dictionary(duplicate).unwrap().has(b"ca"));
            }
            let content = Content::decode(&result.get_page_content(page_id).unwrap()).unwrap();
            let actual_texts = content
                .operations
                .iter()
                .filter_map(|operation| {
                    operation
                        .operands
                        .get(1)?
                        .as_dict()
                        .ok()?
                        .get(b"ActualText")
                        .ok()?
                        .as_str()
                        .ok()
                })
                .collect::<Vec<_>>();
            assert_eq!(actual_texts, [b"outer"]);
        }
    }

    #[test]
    fn nested_actual_text_is_removed_but_outer_siblings_and_mcids_remain() {
        use lopdf::{Document, Object, content::Operation};

        let document = Document::new();
        let mut content = lopdf::content::Content {
            operations: vec![
                bdc(actual_text_properties("whole source", 0)),
                Operation::new("BMC", vec![Object::Name(b"Artifact".to_vec())]),
                bdc(actual_text_properties("glyph replacement", 1)),
                Operation::new("EMC", Vec::new()),
                Operation::new("EMC", Vec::new()),
                Operation::new("EMC", Vec::new()),
                bdc(actual_text_properties("neighbor", 2)),
                Operation::new("EMC", Vec::new()),
            ],
        };

        assert_eq!(
            flatten_nested_actual_text_content(&document, (0, 0), &mut content).unwrap(),
            1
        );
        let outer = content.operations[0].operands[1].as_dict().unwrap();
        assert_eq!(
            outer.get(b"ActualText").unwrap().as_str().unwrap(),
            b"whole source"
        );
        let nested = content.operations[2].operands[1].as_dict().unwrap();
        assert!(!nested.has(b"ActualText"));
        assert_eq!(nested.get(b"MCID").unwrap().as_i64().unwrap(), 1);
        let sibling = content.operations[6].operands[1].as_dict().unwrap();
        assert_eq!(
            sibling.get(b"ActualText").unwrap().as_str().unwrap(),
            b"neighbor"
        );

        let mut malformed = marked_content(&[Some("unclosed")]);
        malformed.operations.pop();
        assert!(flatten_nested_actual_text_content(&document, (0, 0), &mut malformed).is_err());
    }

    #[test]
    fn nested_named_property_is_inlined_without_mutating_shared_resources() {
        use lopdf::{Dictionary, Document, Object, content::Operation};

        let mut document = Document::new();
        let page_id = (7, 0);
        let parent_id = (8, 0);
        let resource_id = (9, 0);
        let mut named = Dictionary::new();
        named.set(
            "ActualText",
            Object::string_literal(b"shared replacement".to_vec()),
        );
        named.set("MCID", Object::Integer(9));
        let mut properties = Dictionary::new();
        properties.set("P", Object::Dictionary(named));
        let mut resources = Dictionary::new();
        resources.set("Properties", Object::Dictionary(properties));
        document
            .objects
            .insert(resource_id, Object::Dictionary(resources));
        let mut parent = Dictionary::new();
        parent.set("Resources", Object::Reference(resource_id));
        document
            .objects
            .insert(parent_id, Object::Dictionary(parent));
        let mut page = Dictionary::new();
        page.set("Parent", Object::Reference(parent_id));
        document.objects.insert(page_id, Object::Dictionary(page));

        let mut content = lopdf::content::Content {
            operations: vec![
                bdc(actual_text_properties("whole source", 0)),
                Operation::new(
                    "BDC",
                    vec![Object::Name(b"Span".to_vec()), Object::Name(b"P".to_vec())],
                ),
                Operation::new("EMC", Vec::new()),
                Operation::new("EMC", Vec::new()),
            ],
        };
        assert_eq!(
            flatten_nested_actual_text_content(&document, page_id, &mut content).unwrap(),
            1
        );

        let nested = content.operations[1].operands[1].as_dict().unwrap();
        assert!(!nested.has(b"ActualText"));
        assert_eq!(nested.get(b"MCID").unwrap().as_i64().unwrap(), 9);
        let shared = document
            .get_dictionary(resource_id)
            .unwrap()
            .get(b"Properties")
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"P")
            .unwrap()
            .as_dict()
            .unwrap();
        assert_eq!(
            shared.get(b"ActualText").unwrap().as_str().unwrap(),
            b"shared replacement"
        );

        // A page's own Resources dictionary shadows the inherited one as a
        // whole. Do not fall back to a parent Properties entry when absent.
        let mut shadowed = document.clone();
        shadowed
            .get_object_mut(page_id)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("Resources", Object::Dictionary(Dictionary::new()));
        let mut unresolved = lopdf::content::Content {
            operations: vec![
                bdc(actual_text_properties("whole source", 0)),
                Operation::new(
                    "BDC",
                    vec![Object::Name(b"Span".to_vec()), Object::Name(b"P".to_vec())],
                ),
                Operation::new("EMC", Vec::new()),
                Operation::new("EMC", Vec::new()),
            ],
        };
        assert_eq!(
            flatten_nested_actual_text_content(&shadowed, page_id, &mut unresolved).unwrap(),
            0
        );
        assert_eq!(
            unresolved.operations[1].operands[1].as_name().unwrap(),
            b"P"
        );
    }

    #[test]
    fn nested_actual_text_pass_handles_content_arrays_and_preserves_noop_bytes() {
        use krilla::{geom::Size, page::PageSettings};
        use lopdf::{Document, Object, Stream, content::Content};

        let mut source = PdfDocument::new();
        let mut page =
            source.start_page_with(PageSettings::new(Size::from_wh(20.0, 20.0).unwrap()));
        page.surface().finish();
        page.finish();
        let bytes = source.finish().unwrap();
        let allocated = bytes.clone();
        let address = allocated.as_ptr();
        let unchanged = finalize_generated_pdf(allocated, true, true, &[])
            .unwrap()
            .bytes;
        assert_eq!(unchanged, bytes);
        assert_eq!(unchanged.as_ptr(), address);

        let mut document = Document::load_mem(&bytes).unwrap();
        let page_id = document.get_pages()[&1];
        let first = Content {
            operations: vec![
                bdc(actual_text_properties("whole source", 0)),
                lopdf::content::Operation::new("BMC", vec![Object::Name(b"Artifact".to_vec())]),
            ],
        }
        .encode()
        .unwrap();
        let second = Content {
            operations: vec![
                bdc(actual_text_properties("glyph replacement", 1)),
                lopdf::content::Operation::new("EMC", Vec::new()),
                lopdf::content::Operation::new("EMC", Vec::new()),
                lopdf::content::Operation::new("EMC", Vec::new()),
                bdc(actual_text_properties("sibling", 2)),
                lopdf::content::Operation::new("EMC", Vec::new()),
            ],
        }
        .encode()
        .unwrap();
        let first_id = document.add_object(Stream::new(Default::default(), first));
        let second_id = document.add_object(Stream::new(Default::default(), second));
        document
            .get_object_mut(page_id)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set(
                "Contents",
                Object::Array(vec![
                    Object::Reference(first_id),
                    Object::Reference(second_id),
                ]),
            );
        let mut split_streams = Vec::new();
        document.save_to(&mut split_streams).unwrap();

        let flattened = finalize_generated_pdf(split_streams, true, false, &[])
            .unwrap()
            .bytes;
        let flattened = Document::load_mem(&flattened).unwrap();
        let page_id = flattened.get_pages()[&1];
        let content = Content::decode(&flattened.get_page_content(page_id).unwrap()).unwrap();
        assert_eq!(flattened.get_page_contents(page_id).len(), 1);
        assert_eq!(
            content.operations[0].operands[1]
                .as_dict()
                .unwrap()
                .get(b"ActualText")
                .unwrap()
                .as_str()
                .unwrap(),
            b"whole source"
        );
        assert!(
            !content.operations[2].operands[1]
                .as_dict()
                .unwrap()
                .has(b"ActualText")
        );
        assert_eq!(
            content.operations[6].operands[1]
                .as_dict()
                .unwrap()
                .get(b"ActualText")
                .unwrap()
                .as_str()
                .unwrap(),
            b"sibling"
        );
    }

    fn native_ink_registry() -> NativeInkRegistry {
        let mesh = CoverageMesh {
            triangles: vec![crate::CoverageTriangle {
                vertices: [
                    crate::CoverageVertex {
                        x: 10.0,
                        y: 10.0,
                        coverage: 0.0,
                    },
                    crate::CoverageVertex {
                        x: 30.0,
                        y: 10.0,
                        coverage: 0.5,
                    },
                    crate::CoverageVertex {
                        x: 10.0,
                        y: 30.0,
                        coverage: 1.0,
                    },
                ],
            }],
            sample_ends: vec![1],
            terminal_start: 1,
            terminal_end: 1,
            bounds: Some(BoundingBox {
                x_min: 10.0,
                y_min: 10.0,
                x_max: 30.0,
                y_max: 30.0,
            }),
        };
        let mut registry = NativeInkRegistry::default();
        registry.register(&mesh, [0x33, 0x66, 0x99], 0.5).unwrap();
        registry
    }

    #[test]
    fn retained_pdf_rejects_a_registered_but_pruned_native_ink_id() {
        let tree = usvg::Tree::from_str(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><g id="other"/></svg>"#,
            &usvg::Options::default(),
        )
        .unwrap();
        let mut document = PdfDocument::new();
        let mut page =
            document.start_page_with(PageSettings::new(Size::from_wh(100.0, 100.0).unwrap()));
        let mut surface = page.surface();
        let result = draw_retained_page(
            &mut surface,
            &tree,
            Size::from_wh(100.0, 100.0).unwrap(),
            &NativeTextRegistry::default(),
            &native_ink_registry(),
            0,
            &mut NativePdfPainter::new(72.0),
        );
        assert!(
            matches!(result, Err(SvgError::Ink(message)) if message.contains("pruned from SVG"))
        );
        surface.finish();
        page.finish();
        document.finish().unwrap();
    }

    #[test]
    fn node_index_counts_root_collisions_without_returning_the_root() {
        let tree = usvg::Tree::from_str(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><g id="same"><g id="same"/></g></svg>"#,
            &usvg::Options::default(),
        ).unwrap();
        let usvg::Node::Group(root) = tree.node_by_id("same").unwrap() else {
            panic!("expected named group");
        };
        let index = SvgNodeIndex::new(root);
        assert_eq!(index.count("same"), 2);
        assert!(std::ptr::eq(
            index.first("same").unwrap(),
            &root.children()[0]
        ));
        let usvg::Node::Group(child) = &root.children()[0] else {
            panic!("expected nested group");
        };
        let child_index = SvgNodeIndex::new(child);
        assert_eq!(child_index.count("same"), 1);
        assert!(child_index.first("same").is_none());
    }

    #[test]
    fn node_index_keeps_first_depth_first_duplicate_and_ignores_empty_lookup() {
        let tree = usvg::Tree::from_str(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><g id="parent"><g id="same"/></g><g id="same"/></svg>"#,
            &usvg::Options::default(),
        ).unwrap();
        let index = SvgNodeIndex::new(tree.root());
        assert_eq!(index.count("same"), 2);
        assert!(std::ptr::eq(
            index.first("same").unwrap(),
            tree.node_by_id("same").unwrap()
        ));
        assert!(index.first("").is_none());
        assert_eq!(index.count(""), 0);
        assert!(index.first("missing").is_none());
        assert_eq!(index.count("missing"), 0);
    }

    #[test]
    fn retained_pdf_rejects_duplicate_native_ink_svg_ids() {
        let id = "sdocx-native-ink-0";
        let tree = usvg::Tree::from_str(
            &format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><g id="{id}"/><g id="{id}"/></svg>"#
            ),
            &usvg::Options::default(),
        )
        .unwrap();
        assert_eq!(SvgNodeIndex::new(tree.root()).count(id), 2);
        let mut document = PdfDocument::new();
        let mut page =
            document.start_page_with(PageSettings::new(Size::from_wh(100.0, 100.0).unwrap()));
        let mut surface = page.surface();
        let result = draw_retained_page(
            &mut surface,
            &tree,
            Size::from_wh(100.0, 100.0).unwrap(),
            &NativeTextRegistry::default(),
            &native_ink_registry(),
            0,
            &mut NativePdfPainter::new(72.0),
        );
        assert!(
            matches!(result, Err(SvgError::Ink(message)) if message.contains("duplicate SVG IDs"))
        );
        surface.finish();
        page.finish();
        document.finish().unwrap();
    }

    #[test]
    fn retained_pdf_replaces_only_typed_ink_marker_and_keeps_real_images() {
        // The typed field is wholly outside the 100x100 SVG viewport. usvg
        // retains it, and the root clip must continue to hide the replacement
        // Form at the same invocation site.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><defs><filter id="fx"><feGaussianBlur stdDeviation="1"/></filter></defs><image x="1" y="1" width="4" height="3" href="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAADCAYAAAC09K7GAAAAGElEQVR4nGP4z8DwH4SRIJoAlA8EDGAMAGPrGef+nm3iAAAAAElFTkSuQmCC"/><g id="sdocx-native-ink-0" transform="translate(200 0)" opacity="0.5" filter="url(#fx)"><path d="M10 10L30 10L10 30Z" fill="#808080"/></g></svg>"##;
        let page = RenderedPage {
            source_page_index: 0,
            width: 100,
            height: 100,
            svg: svg.into(),
            text_diagnostics: Vec::new(),
            object_diagnostics: Vec::new(),
            geometry_diagnostics: Vec::new(),
            paint_diagnostics: Vec::new(),
            background_diagnostics: Vec::new(),
        };
        let ink = native_ink_registry();
        let bytes = render_pages_pdf(
            [PdfPage {
                page: &page,
                content: PdfPageContent::Retained {
                    text: &NativeTextRegistry::default(),
                    ink: &ink,
                },
                text_error: None,
            }],
            &PdfOptions::default(),
        )
        .unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let (images, forms) = pdf
            .objects
            .values()
            .fold((0, 0), |(images, forms), object| {
                let Ok(stream) = object.as_stream() else {
                    return (images, forms);
                };
                match stream.dict.get(b"Subtype").and_then(lopdf::Object::as_name) {
                    Ok(b"Image") => (images + 1, forms),
                    Ok(b"Form") => (images, forms + 1),
                    _ => (images, forms),
                }
            });
        assert_eq!(images, 1, "only the original source image remains");
        assert!(
            forms >= 1,
            "the typed ink marker was replaced by a PDF Form"
        );
    }

    #[test]
    fn retained_pdf_qualifies_local_ink_ids_across_pages() {
        let svg = |color: &str| {
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><defs><filter id="fx"><feGaussianBlur stdDeviation="1"/></filter></defs><g id="sdocx-native-ink-0" opacity="0.5" filter="url(#fx)"><path d="M10 10L30 10L10 30Z" fill="{color}"/></g></svg>"##
            )
        };
        let page = |svg: String| RenderedPage {
            source_page_index: 0,
            width: 100,
            height: 100,
            svg,
            text_diagnostics: Vec::new(),
            object_diagnostics: Vec::new(),
            geometry_diagnostics: Vec::new(),
            paint_diagnostics: Vec::new(),
            background_diagnostics: Vec::new(),
        };
        let red_page = page(svg("#ff0000"));
        let blue_page = page(svg("#0000ff"));
        // Both pages deliberately register local ID 0 with the same geometry,
        // but their distinct colors must survive marker replacement separately.
        let source_ink = native_ink_registry();
        let crate::render::NativeInkPayload::Mesh { mesh, .. } =
            &source_ink.iter().next().unwrap().1.payload
        else {
            panic!("expected source mesh");
        };
        let mut red_ink = NativeInkRegistry::default();
        red_ink.register(mesh, [255, 0, 0], 0.5).unwrap();
        let mut blue_ink = NativeInkRegistry::default();
        blue_ink.register(mesh, [0, 0, 255], 0.5).unwrap();
        assert_eq!(
            red_ink.iter().next().unwrap().0.svg_id(),
            "sdocx-native-ink-0"
        );
        assert_eq!(
            blue_ink.iter().next().unwrap().0.svg_id(),
            "sdocx-native-ink-0"
        );
        assert_ne!(
            red_ink.iter().next().unwrap().0.marker_id(0),
            blue_ink.iter().next().unwrap().0.marker_id(1)
        );

        let text = NativeTextRegistry::default();
        let bytes = render_pages_pdf(
            [
                PdfPage {
                    page: &red_page,
                    content: PdfPageContent::Retained {
                        text: &text,
                        ink: &red_ink,
                    },
                    text_error: None,
                },
                PdfPage {
                    page: &blue_page,
                    content: PdfPageContent::Retained {
                        text: &text,
                        ink: &blue_ink,
                    },
                    text_error: None,
                },
            ],
            &PdfOptions::default(),
        )
        .unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let pages = pdf.get_pages();
        assert_eq!(pages.len(), 2);

        fn collect_form_colors(
            pdf: &lopdf::Document,
            xobjects: &lopdf::Dictionary,
            visited: &mut std::collections::HashSet<lopdf::ObjectId>,
            colors: &mut Vec<String>,
        ) {
            for object in xobjects.iter().map(|(_, object)| object) {
                let (id, object) = pdf.dereference(object).unwrap();
                if let Some(id) = id
                    && !visited.insert(id)
                {
                    continue;
                }
                let Ok(stream) = object.as_stream() else {
                    continue;
                };
                if stream.dict.get(b"Subtype").unwrap().as_name().unwrap() != b"Form" {
                    continue;
                }
                let content = String::from_utf8(stream.decompressed_content().unwrap()).unwrap();
                if content.contains(" rg ") {
                    colors.push(content);
                }
                if let Ok(resources) = stream.dict.get(b"Resources") {
                    let (_, resources) = pdf.dereference(resources).unwrap();
                    if let Ok(xobjects) = resources.as_dict().and_then(|r| r.get(b"XObject")) {
                        let (_, xobjects) = pdf.dereference(xobjects).unwrap();
                        collect_form_colors(pdf, xobjects.as_dict().unwrap(), visited, colors);
                    }
                }
            }
        }
        let page_form_color = |page_number: u32| {
            let page_dict = pdf.get_dictionary(pages[&page_number]).unwrap();
            let (_, resources) = pdf
                .dereference(page_dict.get(b"Resources").unwrap())
                .unwrap();
            let resources = resources.as_dict().unwrap();
            let (_, xobjects) = pdf.dereference(resources.get(b"XObject").unwrap()).unwrap();
            let mut colors = Vec::new();
            collect_form_colors(
                &pdf,
                xobjects.as_dict().unwrap(),
                &mut std::collections::HashSet::new(),
                &mut colors,
            );
            assert_eq!(colors.len(), 1, "each page must reference one field Form");
            colors.pop().unwrap()
        };
        let red = page_form_color(1);
        let blue = page_form_color(2);
        assert!(
            red.contains("1 0 0 rg"),
            "first page has its red field form: {red}"
        );
        assert!(
            blue.contains("0 0 1 rg"),
            "second page has its blue field form: {blue}"
        );
        assert_ne!(
            red, blue,
            "page resource targets must not alias by local ID"
        );
        assert!(
            pdf.objects.values().all(|object| object
                .as_stream()
                .ok()
                .and_then(|stream| stream.dict.get(b"Subtype").ok())
                .and_then(|subtype| subtype.as_name().ok())
                != Some(b"Image")),
            "all per-page markers must be removed after replacement"
        );
    }

    #[test]
    fn default_options_preserve_native_font_configuration() {
        let fonts = FontBook::default();
        let options = PdfOptions::default();
        assert!(options.native_font_names.is_some());
        assert_eq!(
            options.native_font_names.as_ref(),
            fonts.native_name_config()
        );
        assert_eq!(
            options.font_book().native_name_config(),
            fonts.native_name_config()
        );
        let face = fonts.resolve("Roboto", false, false).unwrap();
        assert_eq!(
            options.font_book().registered_source(&face),
            fonts.registered_source(&face)
        );
    }

    #[test]
    fn database_constructor_keeps_native_font_configuration_explicit() {
        let database = FontBook::default().database();
        let options = PdfOptions::new(database.clone());
        assert!(Arc::ptr_eq(&options.font_database, &database));
        assert!(options.native_font_names.is_none());
        assert!(options.font_book().native_name_config().is_none());
        let fonts = options.font_book();
        let face = fonts.resolve("Roboto", false, false).unwrap();
        assert!(fonts.registered_source(&face).is_none());
    }

    #[test]
    fn font_book_constructor_preserves_caller_configuration() {
        let configuration = NativeFontNameConfig::new("custom-family")
            .unwrap()
            .with_family_alias("custom-family", "Roboto")
            .unwrap()
            .with_font_file("Custom-Regular.ttf", "custom-family")
            .unwrap();
        let database = FontBook::default().database();
        let fonts = FontBook::new(database.clone()).with_native_name_config(configuration.clone());
        let options = PdfOptions::from_font_book(&fonts);
        assert!(Arc::ptr_eq(&options.font_database, &database));
        assert_eq!(options.native_font_names.as_ref(), Some(&configuration));
        let restored = options.font_book();
        assert!(Arc::ptr_eq(&restored.database(), &database));
        assert_eq!(restored.native_name_config(), Some(&configuration));
    }

    #[test]
    fn font_book_constructor_and_option_clones_retain_registered_sources() {
        let fonts = FontBook::default();
        let face = fonts.resolve("Roboto", false, false).unwrap();
        let source = fonts.registered_source(&face).unwrap();
        let options = PdfOptions::from_font_book(&fonts);
        for options in [options.clone(), options] {
            assert_eq!(
                options.font_book().registered_source(&face),
                Some(source.clone())
            );
        }
    }

    #[test]
    fn changed_database_invalidates_retained_registered_sources() {
        let mut options = PdfOptions::default();
        options.font_database = Arc::new(options.font_database.as_ref().clone());
        let fonts = options.font_book();
        assert!(Arc::ptr_eq(&fonts.database(), &options.font_database));
        assert_eq!(
            fonts.native_name_config(),
            options.native_font_names.as_ref()
        );
        let face = fonts.resolve("Roboto", false, false).unwrap();
        assert!(fonts.registered_source(&face).is_none());
    }

    #[test]
    fn changed_native_configuration_invalidates_retained_registered_sources() {
        let options = PdfOptions {
            native_font_names: Some(
                NativeFontNameConfig::new("custom-family")
                    .unwrap()
                    .with_family_alias("custom-family", "Roboto")
                    .unwrap(),
            ),
            ..Default::default()
        };
        let fonts = options.font_book();
        assert_eq!(
            fonts.native_name_config(),
            options.native_font_names.as_ref()
        );
        let face = fonts.resolve("Roboto", false, false).unwrap();
        assert!(fonts.registered_source(&face).is_none());
    }
}
