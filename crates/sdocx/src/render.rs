//! Presentation-oriented Svg rendering for parsed Samsung Notes documents.

use crate::{Progress, ProgressStage};

use crate::{BoundingBox, Color, Document, LayoutDocument, Stroke, layout_document};

#[cfg(test)]
use vector::Svg;
use vector::{
    Circle, Data, Group, Line, LineCap, LineJoin, Paint, Rectangle, ReplayPart, ReplayPath, Scene,
    Styled, Transform, coordinate, decimal,
};

mod arrows;
mod code;
mod embedded;
pub mod fonts;
mod fountain;
mod geometry;
mod gradient;
mod image_crop;
mod images;
#[cfg(feature = "pdf")]
mod ink_canvas;
mod native_translation;
mod object_drawing;
pub use geometry::{GeometryDiagnostic, GeometryDiagnosticKind};
#[cfg(feature = "pdf")]
pub(crate) use ink_canvas::raster_scene as raster_canvas_scene;
pub use stroke::Pencil3PaperSampler;
pub use stroke::{
    prepare_stroke_for_page, prepare_stroke_for_page_with_theme,
    prepare_stroke_for_viewport_with_theme,
};
mod paint_diagnostic;
pub use paint_diagnostic::{PaintDiagnostic, PaintDiagnosticKind, PaintRole};
#[allow(clippy::all, dead_code, unused_imports, unexpected_cfgs)]
mod harfrust;
mod marker;
mod oblique;
pub use marker::PointMarkerTarget;
mod body;
pub use body::DocumentTextCache;
#[cfg(feature = "pdf")]
pub(crate) use body::{BodyQueryObservation, ContinuousBodyQuerySnapshot};
#[cfg(feature = "pdf")]
mod native_ink;
mod page;
mod pdf_slice;
mod placed;
mod shapes;
#[cfg(test)]
use shapes::{native_svg_path, shape_paint};
mod stroke;
use stroke::StrokeDispatch;
#[cfg(feature = "pdf")]
pub(crate) use stroke::marker::legacy_marker_vector;
mod table;
mod text;
#[cfg(feature = "pdf")]
pub(crate) use native_ink::{NativeInkPayload, NativeInkRegistry};
#[cfg(feature = "pdf")]
pub(crate) use text::native::{NativePdfPainter, NativeTextRegistry};
mod viewport;
#[cfg(test)]
use crate::ink::stroke_paint;
use crate::ink::stroke_source_color;
use crate::theme::argb_rgb;
pub(crate) use crate::theme::{RenderColorMode, RenderTheme};
use text::TextSettings;
#[cfg(test)]
use text::sanitize_hyperlink_target;
pub use text::{ObjectDiagnostic, ObjectDiagnosticKind, TextDiagnostic, TextDiagnosticKind};
#[cfg(test)]
use text::{StyledText, TextContext};
use viewport::Viewport;
mod vector;
pub(crate) use vector::embed_data_uri;

mod options;
pub use options::{
    AirBrushRenderProfile, ChineseBrushFwidthOutputProfile, ChineseBrushRenderProfile,
    Crayon2DocumentGridProfile, DefaultPenOutputScale, FountainV14OutputScaleProfile,
    FountainV16OutputScaleProfile, FountainV17OutputScaleProfile, FountainV17RainbowRenderProfile,
    InkPen2HalfGridViewport, InkPen2RenderProfile, InkPen2V1OutputScale, InkPenRenderProfile,
    LegacyMarkerCenterlineProfile, Marker3OutputScale, MontblancRenderProfile,
    Pencil3RenderProfile, RenderOptions, SimpleBrushRenderProfile,
};

pub(crate) use pdf_slice::{PageSceneRequest, PageSlice};
/// A page background retained in the document but omitted from SVG rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(tag = "kind", rename_all = "snake_case"))]
#[non_exhaustive]
pub enum BackgroundDiagnostic {
    /// Imported PDF paper is not yet painted by the SVG preview renderer.
    PdfPaperOmitted { record_count: usize },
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
    /// Retained page backgrounds that the SVG renderer cannot draw.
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
    Replay,
    #[cfg(feature = "pdf")]
    RetainedPdf,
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
                    PageRenderMode::RetainedPdf,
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

fn try_render_fountain_profile(
    svg: &mut Scene,
    stroke: &Stroke,
    theme: RenderTheme,
    replay_index: Option<usize>,
    slice: Option<PageSlice>,
    options: &RenderOptions,
) -> StrokeDispatch {
    let fountain_v17_rainbow_profile = options.fountain_v17_rainbow_profile.as_ref();
    let fountain_v17_output_scale_profile = options.fountain_v17_output_scale_profile;
    if stroke.rendering.as_ref().is_some_and(|rendering| {
        rendering.pen_name.as_deref() == Some("com.samsung.android.sdk.pen.pen.preload.FountainPen")
            && rendering.properties.rainbow_effect
    }) && let Some(profile) = fountain_v17_rainbow_profile
        && fountain_v17_output_scale_profile
            .is_none_or(|profile| valid_fountain_v17_output_scale(profile.pixels_per_page_unit))
    {
        let paint = crate::ink::prepare_stroke_for_context_with_fountain_v17_rainbow(
            stroke,
            crate::ink::InkRenderContext::CanonicalPage,
            &profile.palette_argb,
            profile.period,
            profile.initial_offset,
            fountain_v17_output_scale_profile.map(|profile| profile.pixels_per_page_unit),
        );
        if paint.fountain_v17_rgb.is_some() {
            render_fountain_profile_stroke(svg, stroke, &paint, theme, replay_index, slice);
            return StrokeDispatch::Handled;
        }
    }
    if fountain_v17_rainbow_profile.is_none()
        && stroke.rendering.as_ref().is_some_and(|rendering| {
            rendering.pen_name.as_deref()
                == Some("com.samsung.android.sdk.pen.pen.preload.FountainPen")
                && rendering.advanced_settings.as_deref() == Some("18;0;100;")
                && rendering.tool_type_raw == 2
                && !rendering.properties.fixed_width
                && rendering.properties.stylus_channels
                && rendering.properties.rainbow_effect
        })
    {
        let output_scale = options.fountain_v16_output_scale();
        let paint = prepare_fountain_v16_rainbow_ignored_with_theme(stroke, theme, output_scale);
        if paint.support == crate::ink::InkSupport::Reconstructed
            && paint.dot_radii.is_some()
            && paint.fountain_v17_rgb.is_none()
        {
            render_fountain_profile_stroke(svg, stroke, &paint, theme, replay_index, slice);
            return StrokeDispatch::Handled;
        }
    }
    StrokeDispatch::Fallback
}

fn render_fountain_profile_stroke(
    svg: &mut Scene,
    stroke: &Stroke,
    paint: &crate::PreparedStroke<'_>,
    theme: RenderTheme,
    replay_index: Option<usize>,
    slice: Option<PageSlice>,
) {
    svg.with_replay_stroke(replay_index, |svg, replay| {
        render_prepared_stroke_with_fallback(svg, paint, replay, slice, || {
            Some(prepare_context_stroke_with_theme(stroke, theme))
        });
    });
}

fn render_page_stroke_paint(
    svg: &mut Scene,
    paint: &crate::PreparedStroke<'_>,
    replay_index: Option<usize>,
    slice: Option<PageSlice>,
) {
    svg.with_replay_stroke(replay_index, |svg, replay| {
        render_prepared_stroke(svg, paint, replay, slice);
    });
}

fn prepare_context_stroke_with_theme<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
) -> crate::PreparedStroke<'a> {
    let mut paint = crate::ink::prepare_stroke_for_context(
        stroke,
        false,
        crate::ink::InkRenderContext::CanonicalPage,
    );
    apply_context_stroke_theme(stroke, theme, &mut paint);
    paint
}

fn prepare_fountain_v16_rainbow_ignored_with_theme<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    output_scale: Option<f32>,
) -> crate::PreparedStroke<'a> {
    let mut paint = if let Some(output_scale) = output_scale {
        crate::ink::prepare_stroke_for_context_with_fountain_v16_rainbow_ignored_output_scale(
            stroke,
            crate::ink::InkRenderContext::CanonicalPage,
            output_scale,
        )
    } else {
        crate::ink::prepare_stroke_for_context_with_fountain_v16_rainbow_ignored(
            stroke,
            crate::ink::InkRenderContext::CanonicalPage,
        )
    };
    apply_context_stroke_theme(stroke, theme, &mut paint);
    paint
}

fn prepare_context_stroke_with_fountain_v16_scale<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    output_scale: f32,
) -> crate::PreparedStroke<'a> {
    let mut paint = crate::ink::prepare_stroke_for_context_with_fountain_v16_output_scale(
        stroke,
        crate::ink::InkRenderContext::CanonicalPage,
        output_scale,
    );
    apply_context_stroke_theme(stroke, theme, &mut paint);
    paint
}

fn apply_context_stroke_theme(
    stroke: &Stroke,
    theme: RenderTheme,
    paint: &mut crate::PreparedStroke<'_>,
) {
    if paint.coverage_mesh.is_none() {
        let native_fountain_default_color = paint.profile == Some("FountainPen")
            && paint.support == crate::ink::InkSupport::Reconstructed
            && stroke.color.is_none()
            && stroke
                .rendering
                .as_ref()
                .and_then(|rendering| rendering.style.color_argb)
                .is_none();
        let color = if native_fountain_default_color {
            Some(Color { r: 0, g: 0, b: 0 })
        } else {
            stroke_source_color(stroke)
        };
        paint.color = theme.foreground(color);
    }
}

fn valid_fountain_v17_output_scale(scale: f32) -> bool {
    if !scale.is_finite() || scale <= 0.0 {
        return false;
    }
    let inverse = 1.0_f32 / scale;
    inverse.is_finite() && inverse > 0.0
}

#[cfg(test)]
pub(crate) use stroke::inkpen::inkpen_v1_vector_candidate_svg;

fn render_prepared_stroke(
    svg: &mut Scene,
    paint: &crate::PreparedStroke<'_>,
    replay: bool,
    slice: Option<PageSlice>,
) {
    render_prepared_stroke_with_fallback(svg, paint, replay, slice, || None);
}

fn render_prepared_stroke_with_fallback<'a>(
    svg: &mut Scene,
    paint: &crate::PreparedStroke<'a>,
    replay: bool,
    slice: Option<PageSlice>,
    fallback: impl FnOnce() -> Option<crate::PreparedStroke<'a>>,
) {
    let color = &paint.color;
    if oblique::render(svg, paint, replay) {
        return;
    }
    if fountain::render(svg, paint, replay, slice) {
        return;
    }
    if let Some(fallback) = fallback() {
        render_prepared_stroke(svg, &fallback, replay, slice);
        return;
    }
    let invalid_ordered_replay = match paint.ordered_disk_stamps() {
        Ok(Some(stamps)) => {
            for batch in stamps.batches() {
                for (point, &radius) in batch.points.iter().zip(batch.radii) {
                    svg.push(
                        Circle::new()
                            .replay_part(replay.then_some(ReplayPart(batch.source_sample)))
                            .cx(point.x)
                            .cy(point.y)
                            .r(radius)
                            .fill(Paint::from_hex(color)),
                    );
                }
            }
            return;
        }
        Ok(None) => false,
        // Invalid metadata falls back to the original polyline below. It
        // never emits a partial prefix or a truncated radii zip.
        Err(_) => true,
    };
    if let Some(stamp) = paint.rect_stamp {
        let (sin, cos) = stamp.angle.sin_cos();
        let (w, h) = (stamp.width, stamp.height);
        let (rx, ry) = (w * 25. / 99., h * 25. / 99.);
        let mut path = ReplayPath::default();
        for p in paint.points.iter() {
            let x = p.x * cos + p.y * sin - w / 2.;
            let y = -p.x * sin + p.y * cos - h / 2.;
            let r = (coordinate(rx, 4), coordinate(ry, 4));
            path.push(
                Data::new()
                    .move_to((coordinate(x + rx, 4), coordinate(y, 4)))
                    .horizontal_line_by(coordinate(w - 2. * rx, 4))
                    .elliptical_arc_by((r.0, r.1, 0., false, true, r.0, r.1))
                    .vertical_line_by(coordinate(h - 2. * ry, 4))
                    .elliptical_arc_by((r.0, r.1, 0., false, true, -r.0, r.1))
                    .horizontal_line_by(coordinate(2. * rx - w, 4))
                    .elliptical_arc_by((r.0, r.1, 0., false, true, -r.0, -r.1))
                    .vertical_line_by(coordinate(2. * ry - h, 4))
                    .elliptical_arc_by((r.0, r.1, 0., false, true, r.0, -r.1))
                    .close(),
                replay,
            );
        }
        svg.push(
            path.finish()
                .fill(Paint::from_hex(color))
                .fill_opacity(decimal(paint.opacity, 6))
                .transformed(Transform::rotate_origin(stamp.angle.to_degrees())),
        );
        return;
    }
    if let Some(radii) = paint.dot_radii.as_ref().filter(|_| !invalid_ordered_replay) {
        let mut path = ReplayPath::default();
        for (p, r) in paint.points.iter().zip(radii) {
            let radius = coordinate(*r, 4);
            path.push(
                Data::new()
                    .move_to((coordinate(p.x - r, 4), coordinate(p.y, 4)))
                    .elliptical_arc_by((radius, radius, 0., true, false, coordinate(r * 2., 4), 0.))
                    .elliptical_arc_by((
                        radius,
                        radius,
                        0.,
                        true,
                        false,
                        coordinate(-r * 2., 4),
                        0.,
                    ))
                    .close(),
                replay,
            );
        }
        let mut node = path.finish().fill(Paint::from_hex(color));
        if (paint.opacity - 1.0).abs() > 1e-4 {
            node = node.fill_opacity(decimal(paint.opacity, 4));
        }
        svg.push(node);
        return;
    }
    // Composite approximate InkPen segments before applying source alpha;
    // per-segment opacity would accumulate at joins and self intersections.
    if paint.opacity != 1.0 {
        svg.scope(Group::new().opacity(paint.opacity), |svg| {
            render_generic_stroke(svg, paint, replay);
        });
    } else {
        render_generic_stroke(svg, paint, replay);
    }
}

fn render_generic_stroke(svg: &mut Scene, paint: &crate::PreparedStroke<'_>, replay: bool) {
    let color = &paint.color;
    let base_width = paint.width;
    if let [point] = paint.points.as_ref() {
        svg.push(
            Circle::new()
                .replay_part(replay.then_some(ReplayPart(1)))
                .cx(point.x)
                .cy(point.y)
                .r(base_width / 2.)
                .fill(Paint::from_hex(color)),
        );
        return;
    }
    if paint.points.is_empty() {
        return;
    }
    if let Some(widths) = &paint.segment_widths {
        for j in 1..paint.points.len() {
            let p1 = &paint.points[j - 1];
            let p2 = &paint.points[j];
            svg.push(
                Line::new()
                    .replay_part(replay.then_some(ReplayPart(j + 1)))
                    .x1(decimal(p1.x, 2))
                    .y1(decimal(p1.y, 2))
                    .x2(decimal(p2.x, 2))
                    .y2(decimal(p2.y, 2))
                    .stroke(Paint::from_hex(color.as_str()))
                    .stroke_width(decimal(widths[j - 1], 2))
                    .line_cap(LineCap::Round),
            );
        }
    } else {
        svg.push(
            vector::polyline(&paint.points, replay)
                .fill(Paint::None)
                .stroke(Paint::from_hex(color.as_str()))
                .stroke_width(decimal(base_width, 2))
                .line_cap(LineCap::Round)
                .line_join(LineJoin::Round),
        );
    }
}

fn parse_hex_rgb(text: &str) -> Option<Color> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(argb_rgb)
}

#[cfg(test)]
mod ink_properties;
#[cfg(test)]
mod tests;
