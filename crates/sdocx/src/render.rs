//! SVG rendering of visible pages, with optional replay and retained PDF paint.

mod arrows;
mod body;
mod code;
mod embedded;
pub mod fonts;
mod geometry;
mod gradient;
#[allow(clippy::all, dead_code, unused_imports, unexpected_cfgs)]
mod harfrust;
mod image_crop;
mod images;
#[cfg(feature = "pdf")]
mod ink_canvas;
mod marker;
#[cfg(feature = "pdf")]
mod native_ink;
mod native_translation;
mod object_drawing;
mod options;
mod page;
mod paint_diagnostic;
mod pdf_background;
mod pdf_slice;
mod placed;
mod shapes;
mod stroke;
mod table;
mod text;
mod vector;
mod viewport;

#[cfg(test)]
mod ink_properties;
#[cfg(test)]
mod tests;

use crate::{
    BoundingBox, Color, Document, LayoutDocument, Progress, ProgressStage, layout_document,
};

pub(crate) use crate::theme::{RenderColorMode, RenderTheme};
pub use body::DocumentTextCache;
pub use geometry::{GeometryDiagnostic, GeometryDiagnosticKind};
pub use marker::PointMarkerTarget;
pub use options::{
    AirBrushRenderProfile, ChineseBrushFwidthOutputProfile, ChineseBrushRenderProfile,
    Crayon2DocumentGridProfile, DefaultPenOutputScale, FountainV14OutputScaleProfile,
    FountainV16OutputScaleProfile, FountainV17OutputScaleProfile, FountainV17RainbowRenderProfile,
    InkPen2HalfGridViewport, InkPen2RenderProfile, InkPen2V1OutputScale, InkPenRenderProfile,
    LegacyMarkerCenterlineProfile, Marker3OutputScale, MontblancRenderProfile,
    Pencil3RenderProfile, RenderOptions, SimpleBrushRenderProfile,
};
pub use paint_diagnostic::{PaintDiagnostic, PaintDiagnosticKind, PaintRole};
pub use pdf_background::{PdfPagePreview, PdfViewport};
pub use stroke::{
    Pencil3PaperSampler, ReplayStroke, prepare_stroke_for_page, prepare_stroke_for_page_with_theme,
    prepare_stroke_for_viewport_with_theme,
};
pub use text::{ObjectDiagnostic, ObjectDiagnosticKind, TextDiagnostic, TextDiagnosticKind};

#[cfg(feature = "pdf")]
pub(crate) use body::{BodyQueryObservation, ContinuousBodyQuerySnapshot};
#[cfg(feature = "pdf")]
pub(crate) use ink_canvas::raster_scene as raster_canvas_scene;
#[cfg(feature = "pdf")]
pub(crate) use native_ink::{NativeInkPayload, NativeInkRegistry};
pub(crate) use pdf_slice::{PageSceneRequest, PageSlice};
#[cfg(feature = "pdf")]
pub(crate) use stroke::marker::legacy_marker_vector;
#[cfg(feature = "pdf")]
pub(crate) use text::native::{NativePdfPainter, NativeTextRegistry};
pub(crate) use vector::embed_data_uri;

use text::TextSettings;
use vector::{Rectangle, decimal};
use viewport::Viewport;

use crate::theme::argb_rgb;
#[cfg(test)]
use shapes::shape_paint;
#[cfg(test)]
pub(crate) use stroke::inkpen::inkpen_v1_vector_candidate_svg;
#[cfg(test)]
use text::{StyledText, TextContext, sanitize_hyperlink_target};
#[cfg(test)]
use vector::{Scene, Svg};

/// A change in how a saved background appears in the output.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(tag = "kind", rename_all = "snake_case"))]
#[non_exhaustive]
pub enum BackgroundDiagnostic {
    /// Number of saved PDF placements that could not be painted.
    PdfPaperOmitted { record_count: usize },
    /// PDF export embedded these placements as images under the note objects.
    PdfPaperRasterized { record_count: usize },
}

impl BackgroundDiagnostic {
    pub(crate) fn omitted_pdf_records(issues: &[Self]) -> usize {
        issues
            .iter()
            .map(|issue| match issue {
                Self::PdfPaperOmitted { record_count } => *record_count,
                Self::PdfPaperRasterized { .. } => 0,
            })
            .fold(0_usize, usize::saturating_add)
    }
}

/// One visible page rendered as a standalone Svg document.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct RenderedPage {
    /// Index of the backing page in the parsed document.
    pub source_page_index: usize,
    /// Page width in Samsung Notes coordinates.
    pub width: u32,
    /// Page height in Samsung Notes coordinates.
    pub height: u32,
    /// Standalone Svg markup.
    pub svg: String,
    /// Font resolution and glyph coverage limits encountered while rendering.
    #[cfg_attr(feature = "serde", serde(default))]
    pub text_diagnostics: Vec<TextDiagnostic>,
    /// Embedded-object anchors and composition that could not be laid out.
    #[cfg_attr(feature = "serde", serde(default))]
    pub object_diagnostics: Vec<ObjectDiagnostic>,
    /// Shape and line geometry not emitted during an admitted render attempt.
    #[cfg_attr(feature = "serde", serde(default))]
    pub geometry_diagnostics: Vec<GeometryDiagnostic>,
    /// Shape and line fill or outline components omitted during rendering.
    #[cfg_attr(feature = "serde", serde(default))]
    pub paint_diagnostics: Vec<PaintDiagnostic>,
    /// Saved backgrounds omitted or rasterized during rendering.
    #[cfg_attr(feature = "serde", serde(default))]
    pub background_diagnostics: Vec<BackgroundDiagnostic>,
}

impl RenderedPage {
    /// Construct a page with no render diagnostics.
    pub fn new(source_page_index: usize, width: u32, height: u32, svg: impl Into<String>) -> Self {
        Self {
            source_page_index,
            width,
            height,
            svg: svg.into(),
            text_diagnostics: Vec::new(),
            object_diagnostics: Vec::new(),
            geometry_diagnostics: Vec::new(),
            paint_diagnostics: Vec::new(),
            background_diagnostics: Vec::new(),
        }
    }
}

/// Render every visible page in presentation order.
pub fn render_document_svg(document: &Document, options: &RenderOptions) -> Vec<RenderedPage> {
    render_document_svg_with_fonts(document, options, &fonts::FontBook::default())
}

/// Render every visible page using a caller-controlled font database.
pub fn render_document_svg_with_fonts(
    document: &Document,
    options: &RenderOptions,
    fonts: &fonts::FontBook,
) -> Vec<RenderedPage> {
    let layout = layout_document(document);
    let mut cache = DocumentTextCache::default();
    cache.bind(document, options, fonts);
    layout
        .pages
        .iter()
        .map(|layout_page| {
            cache.render_bound_svg(
                document,
                PageSceneRequest::full_page(layout_page),
                options,
                fonts,
                PageRenderMode::Svg,
                &mut |_| {},
            )
        })
        .collect()
}

/// Render one visible page by presentation index.
pub fn render_page_svg(
    document: &Document,
    page_index: usize,
    options: &RenderOptions,
) -> Option<RenderedPage> {
    let layout = layout_document(document);
    render_layout_page_svg(document, &layout, page_index, options)
}

/// Render one visible page from a precomputed presentation layout.
pub fn render_layout_page_svg(
    document: &Document,
    layout: &LayoutDocument,
    page_index: usize,
    options: &RenderOptions,
) -> Option<RenderedPage> {
    render_layout_page_svg_with_fonts(
        document,
        layout,
        page_index,
        options,
        &fonts::FontBook::default(),
    )
}

/// Render one prepared visible page with the supplied fonts.
pub fn render_layout_page_svg_with_fonts(
    document: &Document,
    layout: &LayoutDocument,
    page_index: usize,
    options: &RenderOptions,
    fonts: &fonts::FontBook,
) -> Option<RenderedPage> {
    DocumentTextCache::default()
        .render_layout_page_svg(document, layout, page_index, options, fonts)
}

/// Render the same page with stroke and path boundaries for sample-addressable replay.
/// `data-replay-stroke` indexes the page's strokes; part numbers and path lengths
/// index prepared points. Use `PreparedStroke::sample_ends` to resolve saved samples.
pub fn render_layout_page_replay_svg(
    document: &Document,
    layout: &LayoutDocument,
    page_index: usize,
    options: &RenderOptions,
) -> Option<RenderedPage> {
    render_layout_page_replay_svg_with_fonts(
        document,
        layout,
        page_index,
        options,
        &fonts::FontBook::default(),
    )
}

/// Render sample-addressable replay with the same font resources as export.
pub fn render_layout_page_replay_svg_with_fonts(
    document: &Document,
    layout: &LayoutDocument,
    page_index: usize,
    options: &RenderOptions,
    fonts: &fonts::FontBook,
) -> Option<RenderedPage> {
    DocumentTextCache::default()
        .render_layout_page_replay_svg(document, layout, page_index, options, fonts)
}

#[cfg(feature = "pdf")]
pub(crate) struct RenderedScene {
    pub page: RenderedPage,
    pub text: text::native::NativeTextRegistry,
    pub ink: native_ink::NativeInkRegistry,
    pub text_error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PageRenderMode {
    Svg,
    Preview,
    Replay,
    #[cfg(feature = "pdf")]
    RetainedPdf {
        preserve_paper: bool,
    },
}

impl DocumentTextCache {
    /// Render a visible page, sharing compatible body measurements with prior calls.
    pub fn render_layout_page_svg(
        &mut self,
        document: &Document,
        layout: &LayoutDocument,
        page_index: usize,
        options: &RenderOptions,
        fonts: &fonts::FontBook,
    ) -> Option<RenderedPage> {
        self.render_layout_page_svg_with_progress(
            document,
            layout,
            page_index,
            options,
            fonts,
            &mut |_| {},
        )
    }

    /// Render the same vector scene while observing preparation and object composition.
    #[allow(clippy::too_many_arguments)]
    pub fn render_layout_page_svg_with_progress(
        &mut self,
        document: &Document,
        layout: &LayoutDocument,
        page_index: usize,
        options: &RenderOptions,
        fonts: &fonts::FontBook,
        observer: &mut dyn FnMut(Progress),
    ) -> Option<RenderedPage> {
        let page = layout.pages.get(page_index)?;
        observer(Progress::pending(ProgressStage::Preparing));
        self.bind(document, options, fonts);
        Some(self.render_bound_svg(
            document,
            PageSceneRequest::full_page(page),
            options,
            fonts,
            PageRenderMode::Svg,
            observer,
        ))
    }

    /// Render sample-addressable replay using the same retained body measurements.
    pub fn render_layout_page_replay_svg(
        &mut self,
        document: &Document,
        layout: &LayoutDocument,
        page_index: usize,
        options: &RenderOptions,
        fonts: &fonts::FontBook,
    ) -> Option<RenderedPage> {
        let page = layout.pages.get(page_index)?;
        self.bind(document, options, fonts);
        Some(self.render_bound_svg(
            document,
            PageSceneRequest::full_page(page),
            options,
            fonts,
            PageRenderMode::Replay,
            &mut |_| {},
        ))
    }

    fn render_bound_svg(
        &mut self,
        document: &Document,
        request: PageSceneRequest<'_>,
        options: &RenderOptions,
        fonts: &fonts::FontBook,
        mode: PageRenderMode,
        observer: &mut dyn FnMut(Progress),
    ) -> RenderedPage {
        let (mut page, scene) =
            self.prepare_page(document, request, options, fonts, mode, observer);
        observer(Progress::pending(ProgressStage::Finalizing));
        page.svg = scene.finish();
        page
    }

    #[cfg(feature = "pdf")]
    pub(crate) fn render_layout_page_scenes(
        &mut self,
        document: &Document,
        pages: &[&crate::LayoutPage],
        options: &RenderOptions,
        fonts: &fonts::FontBook,
        observer: &mut dyn FnMut(Progress),
    ) -> Vec<RenderedScene> {
        let requests = pages
            .iter()
            .map(|layout_page| PageSceneRequest::full_page(layout_page))
            .collect::<Vec<_>>();
        self.render_layout_page_scene_requests(document, &requests, options, fonts, observer)
    }

    #[cfg(feature = "pdf")]
    pub(crate) fn render_layout_page_scene_requests(
        &mut self,
        document: &Document,
        requests: &[PageSceneRequest<'_>],
        options: &RenderOptions,
        fonts: &fonts::FontBook,
        observer: &mut dyn FnMut(Progress),
    ) -> Vec<RenderedScene> {
        observer(Progress::pending(ProgressStage::Preparing));
        self.bind(document, options, fonts);
        requests
            .iter()
            .enumerate()
            .map(|(index, request)| {
                observer(Progress::pending(ProgressStage::Preparing));
                let (mut page, scene) = self.prepare_page(
                    document,
                    *request,
                    options,
                    fonts,
                    PageRenderMode::RetainedPdf {
                        preserve_paper: request.preserve_pdf_paper,
                    },
                    observer,
                );
                observer(Progress::pending(ProgressStage::Finalizing));
                let vector::FinishedRetainedScene {
                    svg,
                    text,
                    ink,
                    text_error,
                } = scene.finish_retained();
                page.svg = svg;
                observer(Progress::new(
                    ProgressStage::Pages,
                    index + 1,
                    Some(requests.len()),
                ));
                RenderedScene {
                    page,
                    text,
                    ink,
                    text_error,
                }
            })
            .collect()
    }
}

fn rectangle(bbox: BoundingBox, offset_y: f64, precision: usize) -> Rectangle {
    Rectangle::new()
        .x(decimal(bbox.x_min, precision))
        .y(decimal(bbox.y_min + offset_y, precision))
        .width(decimal(bbox.x_max - bbox.x_min, precision))
        .height(decimal(bbox.y_max - bbox.y_min, precision))
}

fn parse_hex_rgb(text: &str) -> Option<Color> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(argb_rgb)
}
