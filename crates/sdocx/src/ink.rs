//! Shared, sample-addressable ink geometry for exports and interactive replay.
use crate::{BoundingBox, Stroke, stroke_paint};
use std::borrow::Cow;
pub(crate) mod airbrush;
pub(crate) mod brushpen;
pub use brushpen::sample_brushpen_glv10_host;
pub(crate) mod calligraphy;
pub(crate) mod chinesebrush_glv123;
#[cfg(feature = "render")]
pub(crate) mod colored_pencil;
pub(crate) mod crayon2;
pub use crayon2::{
    Crayon2HostGrid, Crayon2HostMaterial, render_crayon2_host_grid_svg, render_crayon2_host_svg,
};
mod host_half;
mod host_raster;
mod host_rgba8;
pub(crate) mod montblanc;
#[cfg(any(feature = "render", all(test, feature = "serde")))]
pub(crate) mod oilbrush3;
pub(crate) mod pencil2;
pub(crate) mod simplebrush;
#[cfg(test)]
mod smudge;
pub(crate) mod watercolor;

#[cfg(test)]
pub(crate) fn calligraphy_saved_native_mesh_for_test() -> Option<[Vec<[f32; 4]>; 3]> {
    calligraphy::saved_native_mesh_bridge()
}

mod defaultpen;
mod fountain;
pub(crate) mod fountain_v14;
// Native numeric regression only until caller context and RTV1 paint transport
// are integrated; production InkPen rendering remains explicitly approximate.
mod inkpen;
pub(crate) mod inkpen2;
mod magicpen_glv1;
mod magicpen_glv1_vector;
pub(crate) use magicpen_glv1::{
    PreparedMagicPenV1, prepare_source_v1 as prepare_magicpen_v1_source,
};

pub(crate) fn magicpen_source_contour_path(records: &[[u32; 3]], scale: u32) -> Option<String> {
    magicpen_glv1_vector::source_contour_path(records, scale)
}
mod marker2;
pub(crate) mod marker3;
pub(crate) mod marker4;
// Oblique is admitted only for an explicit canonical page-vector context.
pub(crate) mod legacy_marker_mesh;
#[cfg(test)]
mod legacy_marker_paint;
#[cfg(test)]
mod legacy_marker_segment_count;
mod oblique;
mod oblique_v1;
pub(crate) mod old_pencil;
mod path;
mod pencil;
pub(crate) mod pencil_source;
#[cfg(test)]
mod tapepen;
#[cfg(test)]
mod tapepen_paint_v32;

/// A profile describes evidence, not just whether a pen name is recognized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[non_exhaustive]
pub struct PenProfile {
    pub name: &'static str,
    pub library: &'static str,
    pub bundled: bool,
}

/// Native registry from Samsung Notes 4.4.45.37, including missing libraries.
pub const PEN_PROFILES: &[PenProfile] = &[
    pen("DefaultPen", "DefaultPen", true),
    pen("AirBrushPen", "AirBrushPen", true),
    pen("Beautify", "Beautify", true),
    pen("Brush", "SimpleBrush", true),
    pen("BrushPen", "BrushPen", true),
    pen("ChineseBrush", "ChineseBrush", true),
    pen("Crayon", "Crayon", false),
    pen("Crayon2", "Crayon2", true),
    pen("Eraser", "Eraser", true),
    pen("FadedPen", "FadedPen", false),
    pen("FountainPen", "FountainPen", true),
    pen("InkPen", "InkPen", true),
    pen("InkPen2", "InkPen2", true),
    pen("MagicPen", "MagicPen", true),
    pen("Marker", "Marker", true),
    pen("Marker2", "Marker2", true),
    pen("Marker3", "Marker3", true),
    pen("Marker4", "Marker4", true),
    pen("MontblancCalligraphyPen", "MontblancCalligraphyPen", true),
    pen("MontblancFountainPen", "MontblancFountainPen", true),
    pen("MosaicPen", "MosaicPen", false),
    pen("ObliquePen", "ObliquePen", true),
    pen("OilBrush3", "OilBrush3", true),
    pen("Pencil", "Pencil", true),
    pen("Pencil2", "Pencil2", true),
    pen("Pencil3", "Pencil3", true),
    pen("SelectPen", "SelectPen", true),
    pen("SelectPen2", "SelectPen2", true),
    pen("Smudge", "Smudge", true),
    pen("ColoredPencil", "ColoredPencil", true),
    pen("WaterColorBrush", "WaterColorBrush", true),
    pen("StraightHighlighter", "Marker4", true),
    pen("StraightMarker", "Marker3", true),
    pen("LaserPen", "LaserPen", true),
    pen("GlowPen", "GlowPen", false),
    pen("PatternImagePen", "PatternImagePen", false),
    pen("StraightInkPen2", "InkPen2", true),
    pen("StraightGlowPen", "GlowPen", false),
    pen("BlurPen", "BlurPen", false),
    pen("StraightMosaicPen", "MosaicPen", false),
    pen("StraightBlurPen", "BlurPen", false),
    pen("MosaicPen2", "MosaicPen2", false),
    pen("StraightMosaicPen2", "MosaicPen2", false),
    pen("TapePen", "TapePen", true),
];

const fn pen(name: &'static str, library: &'static str, bundled: bool) -> PenProfile {
    PenProfile {
        name,
        library,
        bundled,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize),
    serde(rename_all = "snake_case")
)]
#[non_exhaustive]
pub enum InkSupport {
    /// Preserved legacy pressure approximation; no native parity claim.
    Approximate,
    /// Native geometry reconstructed and checked against the APK; backend
    /// antialiasing still differs from Samsung's GPU shader.
    Reconstructed,
}

/// Rounded rectangular stamp shared by SVG and Canvas. Angle is in radians.
#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct RectStamp {
    pub width: f64,
    pub height: f64,
    pub angle: f64,
}

/// One vertex in a native triangle coverage mesh. Coverage is a linear field
/// value in `[0, 1]`, retained separately from the source stroke samples.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct CoverageVertex {
    pub x: f32,
    pub y: f32,
    pub coverage: f32,
}

/// A triangle in the prepared vector coverage field.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct CoverageTriangle {
    pub vertices: [CoverageVertex; 3],
}

/// Prepared triangle coverage and its relationship to saved input samples.
/// `sample_ends` contains exclusive triangle counts after each saved redraw
/// call, corresponding to source samples 1..N. The terminal output remains a
/// distinct interval and render adapters attribute it to the final sample for
/// stepwise replay.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct CoverageMesh {
    pub triangles: Vec<CoverageTriangle>,
    pub sample_ends: Vec<usize>,
    pub terminal_start: usize,
    pub terminal_end: usize,
    pub bounds: Option<BoundingBox>,
}

/// Source-event boundaries for an ordered DefaultPen source-over disk stream.
/// Redraw boundaries cover input points 2..N-2; the terminal EndPen suffix is
/// rendered for the final input point. Empty ranges are retained.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct OrderedDiskReplay {
    pub redraw_ends: Vec<usize>,
    pub terminal_start: usize,
    pub terminal_part: usize,
}

/// Render preparation context whose coordinate contract is backed by the
/// Standard PDF ObjectPDFWriter mode-0 matrix witness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InkRenderContext {
    CanonicalPage,
}

pub(crate) fn fountain_v16_inverse_scale(output_scale: f32) -> Option<f32> {
    fountain::inverse_scale(output_scale)
}

/// Saved V1 geometry admitted only for the captured null-setting profile.
/// This internal canonical-page adapter keeps the public context-free
/// `prepare_stroke` behavior unchanged.
pub(crate) struct PreparedInkPenV1 {
    pub points: Vec<crate::Point>,
    pub radii: Vec<f32>,
    pub sample_ends: Vec<usize>,
    pub terminal: std::ops::Range<usize>,
    pub argb: u32,
    pub bounds: BoundingBox,
}

pub(crate) fn prepare_inkpen_v1_for_page(stroke: &Stroke) -> Option<PreparedInkPenV1> {
    prepare_inkpen_v1_for_page_with_fixed_width(stroke, false)
}

pub(crate) fn prepare_inkpen_v1_for_page_with_fixed_width(
    stroke: &Stroke,
    fixed_width_enabled: bool,
) -> Option<PreparedInkPenV1> {
    let rendering = stroke.rendering.as_ref()?;
    let properties = &rendering.properties;
    let argb = rendering.style.color_argb.unwrap_or(0xff00_0000);
    if rendering.pen_name.as_deref() != Some("com.samsung.android.sdk.pen.pen.preload.InkPen")
        || rendering.advanced_settings.is_some()
        || rendering.tool_type_raw > 4
        || properties.replay_only
        || properties.eraser
        || (properties.fixed_width && !fixed_width_enabled)
        || properties.top_layer_pen
        || properties.alpha_lock
        || properties.fixed_opacity
        || properties.rainbow_effect
        || properties.straighten
        || properties.reveal_mode
        || !matches!(rendering.style.stroke_type_raw, None | Some(0))
        || !matches!(rendering.style.color_type_raw, None | Some(0))
    {
        return None;
    }
    const MAX_EXPORT_DOTS: usize = 65_536;
    let ink = inkpen::prepare_v1_bounded(
        stroke,
        inkpen::RuntimeContext {
            curve_enabled: properties.compressed,
            // V1 saved redraw does not consume display resolution; these zero
            // values select the native helper's neutral scale path.
            screen_width: 0,
            screen_height: 0,
        },
        MAX_EXPORT_DOTS,
    )?;
    Some(PreparedInkPenV1 {
        points: ink.points,
        radii: ink.radii,
        sample_ends: ink.sample_ends,
        terminal: ink.terminal,
        argb,
        bounds: ink.bounds,
    })
}

/// Saved V4 geometry for a caller-supplied screen resolution.
pub(crate) fn prepare_inkpen_v4_for_page(
    stroke: &Stroke,
    screen_width: u32,
    screen_height: u32,
) -> Option<PreparedInkPenV1> {
    let rendering = stroke.rendering.as_ref()?;
    let properties = &rendering.properties;
    let argb = rendering.style.color_argb.or_else(|| {
        (rendering.advanced_settings.as_deref() == Some("18;0;100;")).then_some(0xff00_0000)
    })?;
    if screen_width == 0
        || screen_height == 0
        || screen_width > i32::MAX as u32
        || screen_height > i32::MAX as u32
        || stroke.points.len() < 2
        || rendering.pen_name.as_deref() != Some("com.samsung.android.sdk.pen.pen.preload.InkPen")
        || !matches!(
            rendering.advanced_settings.as_deref(),
            Some("") | Some("4;") | Some("18;0;100;")
        )
        || rendering.tool_type_raw > 4
        || properties.replay_only
        || properties.eraser
        || (properties.fixed_width
            && !rendering
                .style
                .fixed_width
                .is_some_and(|width| (0.0..=200.0).contains(&width)))
        || properties.top_layer_pen
        || properties.alpha_lock
        || properties.fixed_opacity
        || properties.rainbow_effect
        || properties.straighten
        || properties.reveal_mode
        || !matches!(rendering.style.stroke_type_raw, None | Some(0))
        || !matches!(rendering.style.color_type_raw, None | Some(0))
    {
        return None;
    }
    const MAX_EXPORT_DOTS: usize = 65_536;
    let ink = inkpen::prepare_bounded(
        stroke,
        inkpen::RuntimeContext {
            curve_enabled: properties.compressed,
            screen_width,
            screen_height,
        },
        MAX_EXPORT_DOTS,
    )?;
    Some(PreparedInkPenV1 {
        points: ink.points,
        radii: ink.radii,
        sample_ends: ink.sample_ends,
        terminal: ink.terminal,
        argb,
        bounds: ink.bounds,
    })
}

/// Prepare native Oblique V1/V4 geometry only for canonical page export. The
/// public context-free API remains approximate.
pub(crate) fn prepare_stroke_for_context<'a>(
    stroke: &'a Stroke,
    dark_mode: bool,
    context: InkRenderContext,
) -> PreparedStroke<'a> {
    prepare_stroke_inner(stroke, dark_mode, Some(context), FountainPreparation::Saved)
}

/// Prepare a saved Fountain V16 stroke with the caller's explicit uniform
/// output scale. The scale affects V16 source sampling and emitted geometry;
/// other pen profiles retain their existing preparation behavior.
pub(crate) fn prepare_stroke_for_context_with_fountain_v16_output_scale<'a>(
    stroke: &'a Stroke,
    context: InkRenderContext,
    output_scale: f32,
) -> PreparedStroke<'a> {
    let mut paint = prepare_stroke_inner(
        stroke,
        false,
        Some(context),
        FountainPreparation::V16OutputScale(output_scale),
    );
    if paint.support == InkSupport::Reconstructed
        && paint.profile == Some("FountainPen")
        && paint.dot_radii.is_some()
        && paint.dot_directions.is_none()
    {
        paint.fountain_output_scale = Some(output_scale);
    } else if paint.support != InkSupport::Reconstructed {
        return prepare_stroke_for_context(stroke, false, context);
    }
    paint
}

pub(crate) fn apply_fountain_v14_output_scale(
    paint: &mut PreparedStroke<'_>,
    stroke: &Stroke,
    output_scale: f32,
) -> bool {
    let Some(dots) = fountain::prepare_v14_with_output_scale(stroke, output_scale) else {
        return false;
    };
    let mut bounds: Option<BoundingBox> = None;
    for (point, radius) in dots.points.iter().zip(&dots.radii) {
        let b = bounds.get_or_insert(BoundingBox {
            x_min: point.x - radius,
            y_min: point.y - radius,
            x_max: point.x + radius,
            y_max: point.y + radius,
        });
        b.x_min = b.x_min.min(point.x - radius);
        b.y_min = b.y_min.min(point.y - radius);
        b.x_max = b.x_max.max(point.x + radius);
        b.y_max = b.y_max.max(point.y + radius);
    }
    paint.points = Cow::Owned(dots.points);
    paint.dot_radii = Some(dots.radii);
    paint.dot_directions = dots.directions;
    paint.sample_ends = Some(dots.sample_ends);
    paint.bounds = bounds;
    paint.fountain_output_scale = Some(output_scale);
    true
}

/// Prepare the native GLV16 Fountain geometry when Drawing has forwarded a
/// rainbow flag that GLV16 ignores. This narrow page-render path does not
/// enable per-stamp rainbow colors and leaves the context-free API unchanged.
pub(crate) fn prepare_stroke_for_context_with_fountain_v16_rainbow_ignored<'a>(
    stroke: &'a Stroke,
    context: InkRenderContext,
) -> PreparedStroke<'a> {
    prepare_stroke_inner(
        stroke,
        false,
        Some(context),
        FountainPreparation::V16IgnoreRainbow(None),
    )
}

pub(crate) fn prepare_stroke_for_context_with_fountain_v16_rainbow_ignored_output_scale<'a>(
    stroke: &'a Stroke,
    context: InkRenderContext,
    output_scale: f32,
) -> PreparedStroke<'a> {
    let mut paint = prepare_stroke_inner(
        stroke,
        false,
        Some(context),
        FountainPreparation::V16IgnoreRainbow(Some(output_scale)),
    );
    if paint.support == InkSupport::Reconstructed
        && paint.profile == Some("FountainPen")
        && paint.dot_radii.is_some()
        && paint.dot_directions.is_none()
        && paint.fountain_v17_rgb.is_none()
    {
        paint.fountain_output_scale = Some(output_scale);
        paint
    } else {
        // A valid profile can still exceed the bounded scaled sampler. Retain
        // the existing GLV16 flag-ignored route in that case.
        prepare_stroke_for_context_with_fountain_v16_rainbow_ignored(stroke, context)
    }
}

pub(crate) fn prepare_stroke_for_context_with_fountain_v17_rainbow<'a>(
    stroke: &'a Stroke,
    context: InkRenderContext,
    palette_argb: &[u32],
    period: i32,
    offset: f32,
    output_scale: Option<f32>,
) -> PreparedStroke<'a> {
    let mut prepared = prepare_stroke_inner(
        stroke,
        false,
        Some(context),
        FountainPreparation::V17Rainbow(fountain::V17Rainbow {
            palette_argb,
            period,
            offset,
        }),
    );
    if prepared.fountain_v17_rgb.is_some() {
        prepared.fountain_output_scale = output_scale;
    }
    prepared
}

/// Reconstruct the typed Oblique V4 geometry for an explicit saved/runtime
/// input. The context-free public `prepare_stroke` API does not call this.
pub(crate) fn prepare_oblique_mesh(
    points: &[crate::Point],
    size: f32,
    curve_enabled: bool,
    tool_type: u32,
    inverse_scale: [f32; 2],
) -> Option<CoverageMesh> {
    // Match the numeric core's defensive MAX_INPUT_POINTS allocation budget.
    if points.len() > 65_536 {
        return None;
    }
    let input_points = points
        .iter()
        .map(|p| path::P {
            x: p.x as f32,
            y: p.y as f32,
        })
        .collect::<Vec<_>>();
    let prepared = oblique::prepare(oblique::ObliqueInput::new(
        &input_points,
        size,
        curve_enabled,
        if tool_type <= 4 { tool_type } else { 0 },
        oblique::ObliqueRuntime {
            k: oblique::DEFAULT_K,
            inverse_scale,
        },
    ))?;
    let triangles = prepared
        .triangles
        .into_iter()
        .map(|triangle| CoverageTriangle {
            vertices: triangle.0.map(|vertex| CoverageVertex {
                x: vertex.position.x,
                y: vertex.position.y,
                coverage: vertex.coverage,
            }),
        })
        .collect::<Vec<_>>();
    let mut bounds: Option<BoundingBox> = None;
    for vertex in triangles.iter().flat_map(|triangle| triangle.vertices) {
        let next = BoundingBox {
            x_min: f64::from(vertex.x),
            y_min: f64::from(vertex.y),
            x_max: f64::from(vertex.x),
            y_max: f64::from(vertex.y),
        };
        if let Some(old) = &mut bounds {
            old.x_min = old.x_min.min(next.x_min);
            old.y_min = old.y_min.min(next.y_min);
            old.x_max = old.x_max.max(next.x_max);
            old.y_max = old.y_max.max(next.y_max);
        } else {
            bounds = Some(next);
        }
    }
    Some(CoverageMesh {
        triangles,
        sample_ends: prepared.sample_ends,
        terminal_start: prepared.terminal.start,
        terminal_end: prepared.terminal.end,
        bounds,
    })
}

/// Geometry and paint shared by SVG and Canvas adapters. The compatibility
/// profile references original samples; it never changes the stored channels.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[non_exhaustive]
pub struct PreparedStroke<'a> {
    /// Original positions. Replay already carries this array in `stroke.points`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "original_samples"))]
    pub points: Cow<'a, [crate::Point]>,
    /// Exclusive prepared-point counts at each original sample, when resampled.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub sample_ends: Option<Vec<usize>>,
    /// Native circular stamps; one radius per prepared point.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub dot_radii: Option<Vec<f64>>,
    /// Ordered native DefaultPen disk instances rendered with source-over.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub ordered_disk_replay: Option<OrderedDiskReplay>,
    /// Exact nine-lane native InkPen2 V9 records for profile-aware page rendering.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub inkpen2_v9: Option<PreparedInkPen2V9>,
    /// Per-stamp Fountain V17 RGB from an explicit output profile.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub(crate) fountain_v17_rgb: Option<Vec<[f32; 3]>>,
    /// Explicit output scale for an admitted Fountain V14/V16/V17 vector route.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) fountain_output_scale: Option<f32>,
    /// Native V14 stamp directions, including SmPath's small-vector behavior.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub dot_directions: Option<Vec<crate::Point>>,
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub rect_stamp: Option<RectStamp>,
    /// Native Oblique V1/V4 coverage mesh when prepared for canonical page
    /// export. Original source samples remain in `points`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub coverage_mesh: Option<CoverageMesh>,
    pub segment_widths: Option<Vec<f64>>,
    pub width: f64,
    pub bounds: Option<BoundingBox>,
    pub color: String,
    pub opacity: f64,
    /// Composite this stroke in the highlighter batch after ordinary ink.
    pub top_layer: bool,
    pub profile: Option<&'static str>,
    pub support: InkSupport,
}

/// Owned alternatives used when an admitted page profile replaces compatibility geometry.
/// Presentation fields remain the caller's responsibility.
pub(crate) enum PreparedGeometry {
    SampledDisks {
        points: Vec<crate::Point>,
        sample_ends: Vec<usize>,
        radii: Vec<f64>,
    },
    InkPen2V9(PreparedInkPen2V9),
    SampledPolyline {
        points: Vec<crate::Point>,
        sample_ends: Vec<usize>,
    },
    RectangularStamps {
        points: Vec<crate::Point>,
        sample_ends: Vec<usize>,
        stamp: RectStamp,
    },
    UnindexedPolyline {
        points: Vec<crate::Point>,
    },
}

/// A complete ordered disk stream whose batches can be sliced without truncation.
pub(crate) struct OrderedDiskStamps<'a> {
    points: &'a [crate::Point],
    radii: &'a [f64],
    replay: &'a OrderedDiskReplay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InvalidOrderedDiskReplay;

pub(crate) struct OrderedDiskBatch<'a> {
    pub(crate) source_sample: usize,
    pub(crate) points: &'a [crate::Point],
    pub(crate) radii: &'a [f64],
}

impl OrderedDiskStamps<'_> {
    /// Source-event number and equal-length point/radius slices, including empty events.
    pub(crate) fn batches(&self) -> impl Iterator<Item = OrderedDiskBatch<'_>> {
        let mut start = 0;
        self.replay
            .redraw_ends
            .iter()
            .enumerate()
            .map(move |(redraw, &end)| {
                let batch = OrderedDiskBatch {
                    source_sample: redraw + 2,
                    points: &self.points[start..end],
                    radii: &self.radii[start..end],
                };
                start = end;
                batch
            })
            .chain(std::iter::once(OrderedDiskBatch {
                source_sample: self.replay.terminal_part,
                points: &self.points[self.replay.terminal_start..],
                radii: &self.radii[self.replay.terminal_start..],
            }))
    }
}

impl PreparedStroke<'_> {
    /// Absence of either ordered metadata or radii retains ordinary geometry dispatch.
    /// Malformed complete metadata must instead suppress the circular-stamp fallback.
    pub(crate) fn ordered_disk_stamps(
        &self,
    ) -> Result<Option<OrderedDiskStamps<'_>>, InvalidOrderedDiskReplay> {
        let (Some(replay), Some(radii)) = (&self.ordered_disk_replay, &self.dot_radii) else {
            return Ok(None);
        };
        let sample_count = replay.terminal_part;
        let valid = sample_count >= 2
            && radii.len() == self.points.len()
            && replay.redraw_ends.len() == sample_count.saturating_sub(2)
            && replay.terminal_start <= self.points.len()
            && replay
                .redraw_ends
                .iter()
                .all(|&end| end <= replay.terminal_start)
            && replay.redraw_ends.windows(2).all(|pair| pair[0] <= pair[1])
            && replay.redraw_ends.last().copied().unwrap_or(0) == replay.terminal_start
            && self
                .points
                .iter()
                .all(|point| point.x.is_finite() && point.y.is_finite())
            && radii
                .iter()
                .all(|radius| radius.is_finite() && *radius >= 0.0);
        if !valid {
            return Err(InvalidOrderedDiskReplay);
        }
        Ok(Some(OrderedDiskStamps {
            points: &self.points,
            radii,
            replay,
        }))
    }

    fn apply_disk_ink(
        &mut self,
        points: Vec<crate::Point>,
        sample_ends: Option<Vec<usize>>,
        radii: Vec<f64>,
        opacity: f64,
    ) {
        self.points = Cow::Owned(points);
        self.sample_ends = sample_ends;
        self.dot_radii = Some(radii);
        self.segment_widths = None;
        self.opacity = opacity;
        self.support = InkSupport::Reconstructed;
    }

    /// Atomically replace geometry so no channels from the previous native profile survive.
    pub(crate) fn replace_geometry(&mut self, geometry: PreparedGeometry) {
        self.sample_ends = None;
        self.dot_radii = None;
        self.ordered_disk_replay = None;
        self.inkpen2_v9 = None;
        self.fountain_v17_rgb = None;
        self.fountain_output_scale = None;
        self.dot_directions = None;
        self.rect_stamp = None;
        self.coverage_mesh = None;
        self.segment_widths = None;
        match geometry {
            PreparedGeometry::SampledDisks {
                points,
                sample_ends,
                radii,
            } => {
                self.points = Cow::Owned(points);
                self.sample_ends = Some(sample_ends);
                self.dot_radii = Some(radii);
            }
            PreparedGeometry::InkPen2V9(ink) => {
                self.points = Cow::Owned(
                    ink.records
                        .iter()
                        .map(|[center_x, center_y, ..]| crate::Point {
                            x: f64::from(*center_x),
                            y: f64::from(*center_y),
                        })
                        .collect(),
                );
                self.sample_ends = Some(ink.sample_ends.clone());
                self.inkpen2_v9 = Some(ink);
            }
            PreparedGeometry::SampledPolyline {
                points,
                sample_ends,
            } => {
                self.points = Cow::Owned(points);
                self.sample_ends = Some(sample_ends);
            }
            PreparedGeometry::RectangularStamps {
                points,
                sample_ends,
                stamp,
            } => {
                self.points = Cow::Owned(points);
                self.sample_ends = Some(sample_ends);
                self.rect_stamp = Some(stamp);
            }
            PreparedGeometry::UnindexedPolyline { points } => {
                self.points = Cow::Owned(points);
            }
        }
    }
}

#[cfg(feature = "serde")]
#[allow(clippy::ptr_arg)] // Serde predicate must distinguish borrowed from generated storage.
fn original_samples(points: &Cow<'_, [crate::Point]>) -> bool {
    matches!(points, Cow::Borrowed(_))
}

/// Exact bounded InkPen2 V9 stamp records and source-event cutoffs.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct PreparedInkPen2V9 {
    /// Use the native RGB lanes per stamp instead of the resolved uniform color.
    /// Active-gradient public admission remains gated while transport is checked.
    pub per_stamp_rgb: bool,
    /// Native enhanced-AA policy: MAX coverage, otherwise ordered source-over.
    pub enhanced_antialias: bool,
    /// Ordered native records: center, ellipse radii, edge, coverage, RGB.
    pub records: Vec<[f32; 9]>,
    /// Exclusive record count after each source event; terminal suffix folded
    /// into the final source event for replay compatibility.
    pub sample_ends: Vec<usize>,
    pub color: crate::Color,
    pub opacity: f64,
    pub bounds: crate::BoundingBox,
}

/// Prepare a verified native geometry profile when its saved inputs match.
/// Other profiles retain the explicit pressure approximation.
pub fn prepare_stroke(stroke: &Stroke, dark_mode: bool) -> PreparedStroke<'_> {
    prepare_stroke_inner(stroke, dark_mode, None, FountainPreparation::Saved)
}

enum FountainPreparation<'a> {
    Saved,
    V16OutputScale(f32),
    V16IgnoreRainbow(Option<f32>),
    V17Rainbow(fountain::V17Rainbow<'a>),
}

impl FountainPreparation<'_> {
    fn prepare(self, stroke: &Stroke) -> Option<fountain::Dots> {
        match self {
            Self::Saved => fountain::prepare(stroke),
            Self::V16OutputScale(scale) => fountain::prepare_with_output_scale(stroke, scale),
            Self::V16IgnoreRainbow(Some(scale)) => {
                fountain::prepare_v16_rainbow_ignored_with_output_scale(stroke, Some(scale))
            }
            Self::V16IgnoreRainbow(None) => fountain::prepare_v16_rainbow_ignored(stroke),
            Self::V17Rainbow(profile) => fountain::prepare_v17_rainbow(stroke, profile),
        }
    }
}

fn prepare_stroke_inner<'a>(
    stroke: &'a Stroke,
    dark_mode: bool,
    context: Option<InkRenderContext>,
    fountain: FountainPreparation<'_>,
) -> PreparedStroke<'a> {
    let paint = stroke_paint(stroke, dark_mode);
    let rendering = stroke.rendering.as_ref();
    let profile = rendering
        .and_then(|r| r.pen_name.as_deref())
        .and_then(|name| {
            name.strip_prefix("com.samsung.android.sdk.pen.pen.preload.")
                .or_else(|| (name == "Eraser").then_some("Eraser"))
        })
        .and_then(|name| PEN_PROFILES.iter().find(|p| p.name == name));
    let mut prepared = PreparedStroke {
        points: Cow::Borrowed(&stroke.points),
        sample_ends: None,
        dot_radii: None,
        ordered_disk_replay: None,
        inkpen2_v9: None,
        fountain_v17_rgb: None,
        fountain_output_scale: None,
        dot_directions: None,
        rect_stamp: None,
        coverage_mesh: None,
        segment_widths: paint.segment_widths,
        width: paint.width,
        bounds: None,
        color: paint.color,
        opacity: 1.0,
        top_layer: rendering.is_some_and(|r| r.properties.top_layer_pen),
        profile: profile.map(|p| p.name),
        support: InkSupport::Approximate,
    };

    if let Some(ink) = context.and_then(|_| defaultpen::prepare(stroke)) {
        let (points, radii) = ink
            .points
            .into_iter()
            .map(|[x, y, radius]| {
                (
                    crate::Point {
                        x: f64::from(x),
                        y: f64::from(y),
                    },
                    f64::from(radius),
                )
            })
            .unzip();
        prepared.apply_disk_ink(points, None, radii, 1.0);
        prepared.ordered_disk_replay = Some(OrderedDiskReplay {
            redraw_ends: ink.redraw_ends,
            terminal_start: ink.terminal_start,
            terminal_part: stroke.points.len(),
        });
    } else if let Some(ink) = context.and_then(|context| prepare_oblique_stroke(stroke, context)) {
        prepared.coverage_mesh = Some(ink.mesh);
        prepared.segment_widths = None;
        prepared.color = ink.color;
        prepared.opacity = ink.opacity;
        prepared.support = InkSupport::Reconstructed;
    } else if let Some(ink) = fountain.prepare(stroke) {
        let argb = rendering.and_then(|r| r.style.color_argb);
        if stroke.color.is_none() && argb.is_none() {
            // Native Fountain ObjectStroke defaults an omitted ARGB color to
            // opaque black. Apply the existing canvas dark-mode adaptation.
            prepared.color = if dark_mode { "#ffffff" } else { "#000000" }.into();
        }
        let opacity = argb.map_or(1.0, |argb| f64::from((argb >> 24) as f32 / 255.0));
        prepared.apply_disk_ink(ink.points, Some(ink.sample_ends), ink.radii, opacity);
        prepared.dot_directions = ink.directions;
        prepared.fountain_v17_rgb = ink.rgb;
    } else if let Some(ink) = marker2::prepare(stroke) {
        prepared.apply_disk_ink(ink.points, Some(ink.sample_ends), ink.radii, ink.opacity);
    } else if let Some(ink) = context.and_then(|_| marker3::prepare_for_page(stroke)) {
        prepared.apply_disk_ink(ink.points, Some(ink.sample_ends), ink.radii, ink.opacity);
    } else if let Some(ink) = marker4::prepare(stroke) {
        prepared.points = Cow::Owned(ink.points);
        prepared.sample_ends = Some(ink.sample_ends);
        prepared.rect_stamp = Some(ink.stamp);
        prepared.segment_widths = None;
        prepared.opacity = ink.opacity;
    } else {
        let legacy_marker_argb = saved_legacy_marker_argb(stroke);
        if legacy_marker_argb.is_some()
            && let Some(size) = rendering.and_then(|r| r.style.pen_size)
            && size.is_finite()
        {
            let width = size.clamp(0.4, 800.0).trunc();
            if width >= 2.0 {
                prepared.width = f64::from(width);
                prepared.segment_widths = None;
            }
        }
        prepared.opacity = if pencil_source::saved_pencil3_v3_transparent(stroke) {
            0.0
        } else {
            saved_inkpen_argb(stroke)
                .or(legacy_marker_argb)
                .map_or(1.0, |argb| f64::from((argb >> 24) as u8) / 255.0)
        };
    }
    prepared.bounds = prepared
        .coverage_mesh
        .as_ref()
        .and_then(|mesh| mesh.bounds)
        .or_else(|| point_bounds(&prepared));
    prepared
}

fn point_bounds(prepared: &PreparedStroke<'_>) -> Option<BoundingBox> {
    let rect_extents = prepared.rect_stamp.map(|stamp| {
        let (sin, cos) = stamp.angle.sin_cos();
        (
            (cos.abs() * stamp.width + sin.abs() * stamp.height) / 2.0,
            (sin.abs() * stamp.width + cos.abs() * stamp.height) / 2.0,
        )
    });
    let mut bounds: Option<BoundingBox> = None;
    for (index, point) in prepared.points.iter().enumerate() {
        if !point.x.is_finite() || !point.y.is_finite() {
            continue;
        }
        let (rx, ry) = rect_extents.unwrap_or_else(|| {
            // A vertex belongs to its incoming and outgoing segment. Include both
            // widths so rapidly changing pressure cannot clip the larger cap.
            let radius = if let Some(radii) = &prepared.dot_radii {
                radii[index]
            } else if let Some(widths) = &prepared.segment_widths {
                let incoming = widths
                    .get(index.saturating_sub(1))
                    .copied()
                    .unwrap_or(prepared.width);
                let outgoing = widths.get(index).copied().unwrap_or(0.0);
                incoming.max(outgoing) / 2.0
            } else {
                prepared.width / 2.0
            };
            (radius, radius)
        });
        let next = BoundingBox {
            x_min: point.x - rx,
            y_min: point.y - ry,
            x_max: point.x + rx,
            y_max: point.y + ry,
        };
        if let Some(old) = &mut bounds {
            old.x_min = old.x_min.min(next.x_min);
            old.y_min = old.y_min.min(next.y_min);
            old.x_max = old.x_max.max(next.x_max);
            old.y_max = old.y_max.max(next.y_max);
        } else {
            bounds = Some(next);
        }
    }
    bounds
}

pub(crate) fn saved_airbrush_argb(stroke: &Stroke) -> Option<u32> {
    saved_airbrush_argb_with_extra_tools(stroke, false)
}

pub(crate) fn saved_airbrush_argb_with_extra_tools(
    stroke: &Stroke,
    allow_extra_tools: bool,
) -> Option<u32> {
    let rendering = stroke.rendering.as_ref()?;
    let properties = &rendering.properties;
    if rendering.metadata.is_none()
        || rendering.pen_name.as_deref()
            != Some("com.samsung.android.sdk.pen.pen.preload.AirBrushPen")
        || !matches!(
            rendering.advanced_settings.as_deref(),
            None | Some("1;") | Some("") | Some("2;")
        )
        || !(rendering.tool_type_raw == 2
            || (allow_extra_tools && matches!(rendering.tool_type_raw, 0 | 1 | 3)))
        || properties.replay_only
        || properties.eraser
        || properties.fixed_width
        || properties.top_layer_pen
        || properties.alpha_lock
        || properties.fixed_opacity
        || properties.rainbow_effect
        || properties.straighten
        || properties.reveal_mode
        || rendering
            .style
            .stroke_type_raw
            .is_some_and(|value| value != 0)
        || rendering
            .style
            .color_type_raw
            .is_some_and(|value| value != 0)
    {
        return None;
    }
    // Native V1 (null or `1;` setting) and V2 (empty or `2;` setting) both retain ObjectStroke's
    // opaque-black default. This recovers RGB only; native alpha is transformed
    // per stamp and cannot be applied as opacity to the generic whole-stroke path.
    Some(rendering.style.color_argb.unwrap_or(0xff00_0000))
}

// The captured Marker controls use saved ARGB alpha; absent color resolves to
// the native Model's opaque-black default. Geometry remains approximate.
pub(crate) fn saved_legacy_marker_argb(stroke: &Stroke) -> Option<u32> {
    legacy_marker_argb(stroke, false)
}

pub(crate) fn legacy_marker_profile_argb(stroke: &Stroke) -> Option<u32> {
    legacy_marker_argb(stroke, true)
}

fn legacy_marker_argb(stroke: &Stroke, allow_profile_settings: bool) -> Option<u32> {
    let rendering = stroke.rendering.as_ref()?;
    let properties = &rendering.properties;
    if rendering.pen_name.as_deref() != Some("com.samsung.android.sdk.pen.pen.preload.Marker")
        || !matches!(
            rendering.advanced_settings.as_deref(),
            None | Some("" | "1;")
        )
        || (rendering.advanced_settings.is_some() && !allow_profile_settings)
        || rendering.tool_type_raw != 2
        || !properties.compressed
        || properties.replay_only
        || properties.eraser
        || properties.fixed_width
        || properties.alpha_lock
        || properties.fixed_opacity
        || properties.rainbow_effect
        || properties.straighten
        || properties.reveal_mode
        || rendering
            .style
            .stroke_type_raw
            .is_some_and(|value| value != 0)
    {
        return None;
    }
    Some(rendering.style.color_argb.unwrap_or(0xff00_0000))
}

// V1 and V4 use RTV1's MAX coverage pass followed by one source-color
// composite. That paint contract does not depend on V4's display-dependent
// geometry; keep the geometry approximate while retaining saved source ARGB.
// Fixed-width V1 paint is bounded to tool types 0–2 observed in
// crates/sdocx/tests/fixtures/inkpen-v1-high-scale-color-native.json.
pub(crate) fn saved_inkpen_argb(stroke: &Stroke) -> Option<u32> {
    let rendering = stroke.rendering.as_ref()?;
    let properties = &rendering.properties;
    if rendering.pen_name.as_deref() != Some("com.samsung.android.sdk.pen.pen.preload.InkPen")
        || !matches!(
            rendering.advanced_settings.as_deref(),
            None | Some("") | Some("4;") | Some("18;0;100;")
        )
        || rendering.tool_type_raw > 4
        || properties.replay_only
        || properties.eraser
        || (properties.fixed_width
            && (rendering.advanced_settings.is_some() || rendering.tool_type_raw > 2))
        || properties.top_layer_pen
        || properties.alpha_lock
        || properties.fixed_opacity
        || properties.rainbow_effect
        || properties.straighten
        || properties.reveal_mode
        || rendering
            .style
            .stroke_type_raw
            .is_some_and(|value| value != 0)
        || rendering
            .style
            .color_type_raw
            .is_some_and(|value| value != 0)
    {
        return None;
    }
    rendering.style.color_argb.or_else(|| {
        matches!(
            rendering.advanced_settings.as_deref(),
            None | Some("18;0;100;")
        )
        .then_some(0xff00_0000)
    })
}

struct PreparedObliqueInk {
    mesh: CoverageMesh,
    opacity: f64,
    color: String,
}

fn prepare_oblique_stroke(
    stroke: &Stroke,
    context: InkRenderContext,
) -> Option<PreparedObliqueInk> {
    let rendering = stroke.rendering.as_ref()?;
    let name = rendering.pen_name.as_deref()?;
    if name.strip_prefix("com.samsung.android.sdk.pen.pen.preload.") != Some("ObliquePen") {
        return None;
    }
    let version = effective_oblique_version(rendering.advanced_settings.as_deref())?;
    if !matches!(version, 1 | 4)
        || effective_oblique_stroke_type(rendering.style.stroke_type_raw) != 0
        || !matches!(rendering.style.color_type_raw, None | Some(0))
        || rendering.properties.fixed_width
        || rendering.properties.replay_only
        || rendering.properties.eraser
        || rendering.properties.alpha_lock
        || rendering.properties.fixed_opacity
        || rendering.properties.rainbow_effect
        || rendering.properties.straighten
        || rendering.properties.reveal_mode
    {
        return None;
    }
    // ObjectStroke getters return size 0 and opaque black when these style
    // setters are omitted. Drawing passes size through Pen::SetSize, which
    // clamps it to 0.4; the color getter remains opaque black.
    let requested_size = rendering.style.pen_size.unwrap_or(0.0);
    if !requested_size.is_finite() || requested_size < 0.0 {
        return None;
    }
    let size = oblique_native_size(requested_size)?;
    let argb = rendering.style.color_argb.unwrap_or(0xff00_0000);
    let tool_type = u32::from(rendering.tool_type_raw);
    if version == 1
        && (tool_type > 3
            || rendering.properties.top_layer_pen
            || rendering.style.fixed_width.is_some())
    {
        return None;
    }
    let mesh = match (context, version) {
        // Standard ObjectPDFWriter mode 0 passes identity to DrawObjectList;
        // the SVG scene also keeps page coordinates in its unzoomed viewBox.
        (InkRenderContext::CanonicalPage, 4) => prepare_oblique_mesh(
            &stroke.points,
            size,
            rendering.properties.compressed,
            tool_type,
            [1.0, 1.0],
        )?,
        (InkRenderContext::CanonicalPage, 1) => prepare_oblique_v1_mesh(
            &stroke.points,
            size,
            rendering.properties.compressed,
            tool_type,
        )?,
        _ => return None,
    };
    let opacity = f64::from((argb >> 24) as u8) / 255.0;
    Some(PreparedObliqueInk {
        mesh,
        opacity,
        color: format!(
            "#{:02x}{:02x}{:02x}",
            (argb >> 16) & 0xff,
            (argb >> 8) & 0xff,
            argb & 0xff,
        ),
    })
}

fn prepare_oblique_v1_mesh(
    points: &[crate::Point],
    size: f32,
    curve_enabled: bool,
    tool_type: u32,
) -> Option<CoverageMesh> {
    if points.len() > 65_536
        || points
            .iter()
            .any(|point| !point.x.is_finite() || !point.y.is_finite())
    {
        return None;
    }
    let input_points = points
        .iter()
        .map(|point| path::P::from(*point))
        .collect::<Vec<_>>();
    if input_points
        .iter()
        .any(|point| !point.x.is_finite() || !point.y.is_finite())
    {
        return None;
    }
    let callbacks =
        oblique_v1::prepare_selected_v1_stream(&input_points, size, curve_enabled, tool_type)?;
    let runtime = oblique::ObliqueRuntime {
        k: oblique::DEFAULT_K,
        inverse_scale: [1.0, 1.0],
    };
    let native = oblique::prepare_addpoint_stream_with_boundaries(
        &callbacks.pairs,
        size as u32,
        runtime,
        &callbacks.redraw_line_ends,
        callbacks.terminal_start,
    )?;
    if native.triangles.is_empty() {
        return None;
    }
    let triangles = native
        .triangles
        .into_iter()
        .map(|triangle| CoverageTriangle {
            vertices: triangle.0.map(|vertex| CoverageVertex {
                x: vertex.position.x,
                y: vertex.position.y,
                coverage: vertex.coverage,
            }),
        })
        .collect::<Vec<_>>();
    let mut bounds: Option<BoundingBox> = None;
    for vertex in triangles.iter().flat_map(|triangle| triangle.vertices) {
        let next = BoundingBox {
            x_min: f64::from(vertex.x),
            y_min: f64::from(vertex.y),
            x_max: f64::from(vertex.x),
            y_max: f64::from(vertex.y),
        };
        if let Some(old) = &mut bounds {
            old.x_min = old.x_min.min(next.x_min);
            old.y_min = old.y_min.min(next.y_min);
            old.x_max = old.x_max.max(next.x_max);
            old.y_max = old.y_max.max(next.y_max);
        } else {
            bounds = Some(next);
        }
    }
    let terminal_end = triangles.len();
    Some(CoverageMesh {
        triangles,
        sample_ends: native.sample_ends,
        terminal_start: native.terminal_start,
        terminal_end,
        bounds,
    })
}

/// ObjectStroke defaults missing StrokeType to zero and maps stored values >=3
/// to zero in GetStrokeType. Type zero is the only Drawing GL path that assigns
/// the ISPPenCanvas consumed by Oblique V4's inverse-scale lookup.
fn effective_oblique_stroke_type(raw: Option<u16>) -> u16 {
    let raw = raw.unwrap_or(0);
    if raw >= 3 { 0 } else { raw }
}

/// Model `Pen::SetSize` before V4's `FCVTZU` conversion. The setter clamps
/// finite values to this range; mesh traversal has separate work budgets.
fn oblique_native_size(size: f32) -> Option<f32> {
    size.is_finite().then_some(size.clamp(0.4, 800.0))
}

fn effective_oblique_version(setting: Option<&str>) -> Option<i32> {
    // Drawing applies the saved setting to the ObliquePen instance before
    // selecting its drawable. The plugin starts at V4; the inherited setter
    // resets null to V1, leaves an empty token stream unchanged, and parses
    // only the first nonempty semicolon token with C atoi semantics.
    // ObliquePen::GetStrokeDrawableGL clamps the signed version to 1..=4;
    // Pen::getVersion itself only reads the stored member.
    let Some(setting) = setting else {
        return Some(1);
    };
    let Some(token) = setting.split(';').find(|token| !token.is_empty()) else {
        return Some(4);
    };
    let parsed = native_atoi(token)?;
    if parsed == -1 {
        return Some(4);
    }
    Some(if parsed == 0 { 1 } else { parsed }.clamp(1, 4))
}

fn native_atoi(token: &str) -> Option<i32> {
    let bytes = token.as_bytes();
    let mut index = 0;
    while bytes
        .get(index)
        .is_some_and(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c))
    {
        index += 1;
    }
    let number_start = index;
    if bytes
        .get(index)
        .is_some_and(|byte| matches!(byte, b'+' | b'-'))
    {
        index += 1;
    }
    let digits_start = index;
    while bytes.get(index).is_some_and(u8::is_ascii_digit) {
        index += 1;
    }
    if index == digits_start {
        return Some(0);
    }
    token[number_start..index].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Point;
    fn stroke(points: &[(f64, f64)]) -> Stroke {
        Stroke {
            rendering: None,
            bbox: BoundingBox::default(),
            points: points.iter().map(|&(x, y)| Point { x, y }).collect(),
            pressures: vec![],
            timestamps: vec![],
            tilts: vec![],
            orientations: vec![],
            color: None,
            pen_width: 2.5,
        }
    }
    #[test]
    fn ordered_disk_batches_preserve_empty_events_and_terminal_suffix() {
        let source = stroke(&[(0., 1.), (2., 3.), (4., 5.)]);
        let mut paint = prepare_stroke(&source, false);
        paint.dot_radii = Some(vec![0., 1., 2.]);
        paint.ordered_disk_replay = Some(OrderedDiskReplay {
            redraw_ends: vec![0, 2],
            terminal_start: 2,
            terminal_part: 4,
        });
        let stamps = paint.ordered_disk_stamps().unwrap().unwrap();
        let batches = stamps.batches().collect::<Vec<_>>();
        assert_eq!(
            batches
                .iter()
                .map(|batch| (batch.source_sample, batch.points.len()))
                .collect::<Vec<_>>(),
            vec![(2, 0), (3, 2), (4, 1)]
        );
        assert!(
            batches
                .iter()
                .all(|batch| batch.points.len() == batch.radii.len())
        );
        assert_eq!(batches[2].radii, &[2.]);

        paint.ordered_disk_replay = Some(OrderedDiskReplay {
            redraw_ends: vec![],
            terminal_start: 0,
            terminal_part: 2,
        });
        assert_eq!(
            paint
                .ordered_disk_stamps()
                .unwrap()
                .unwrap()
                .batches()
                .next()
                .unwrap()
                .points
                .len(),
            3
        );
    }

    #[test]
    fn ordered_disk_validation_rejects_incomplete_or_nonfinite_streams_atomically() {
        let source = stroke(&[(0., 1.), (2., 3.), (4., 5.)]);
        let mut paint = prepare_stroke(&source, false);
        paint.dot_radii = Some(vec![0., 1., 2.]);
        let valid = OrderedDiskReplay {
            redraw_ends: vec![1, 2],
            terminal_start: 2,
            terminal_part: 4,
        };
        for invalid in [
            OrderedDiskReplay {
                terminal_part: 1,
                ..valid.clone()
            },
            OrderedDiskReplay {
                redraw_ends: vec![2],
                ..valid.clone()
            },
            OrderedDiskReplay {
                redraw_ends: vec![2, 1],
                ..valid.clone()
            },
            OrderedDiskReplay {
                redraw_ends: vec![1, 3],
                ..valid.clone()
            },
            OrderedDiskReplay {
                terminal_start: 4,
                ..valid.clone()
            },
            OrderedDiskReplay {
                terminal_start: 3,
                ..valid.clone()
            },
        ] {
            paint.ordered_disk_replay = Some(invalid);
            assert!(paint.ordered_disk_stamps().is_err());
        }
        paint.ordered_disk_replay = Some(valid);
        for radii in [
            vec![1.],
            vec![0., -1., 2.],
            vec![0., f64::NAN, 2.],
            vec![0., f64::INFINITY, 2.],
        ] {
            paint.dot_radii = Some(radii);
            assert!(paint.ordered_disk_stamps().is_err());
        }
        paint.dot_radii = None;
        assert!(paint.ordered_disk_stamps().unwrap().is_none());
        paint.dot_radii = Some(vec![0., 1., 2.]);
        paint.points.to_mut()[0].x = f64::INFINITY;
        assert!(paint.ordered_disk_stamps().is_err());
    }

    #[test]
    fn replacing_geometry_clears_old_profile_channels_and_keeps_presentation() {
        let source = stroke(&[(0., 1.), (2., 3.)]);
        let mut paint = prepare_stroke(&source, false);
        paint.dot_radii = Some(vec![1., 2.]);
        paint.dot_directions = Some(vec![Point { x: 1., y: 0. }; 2]);
        paint.fountain_v17_rgb = Some(vec![[1., 0., 0.]; 2]);
        paint.fountain_output_scale = Some(2.);
        paint.ordered_disk_replay = Some(OrderedDiskReplay {
            redraw_ends: vec![],
            terminal_start: 0,
            terminal_part: 2,
        });
        let original_color = paint.color.clone();
        let original_width = paint.width;
        let original_bounds = paint.bounds;
        paint.replace_geometry(PreparedGeometry::SampledPolyline {
            points: vec![Point { x: 7., y: 8. }],
            sample_ends: vec![0, 1],
        });
        assert_eq!(paint.points.len(), 1);
        assert_eq!(paint.sample_ends, Some(vec![0, 1]));
        assert!(paint.dot_radii.is_none());
        assert!(paint.dot_directions.is_none());
        assert!(paint.fountain_v17_rgb.is_none());
        assert!(paint.fountain_output_scale.is_none());
        assert!(paint.ordered_disk_replay.is_none());
        assert!(paint.segment_widths.is_none());
        assert_eq!(paint.color, original_color);
        assert_eq!(paint.width, original_width);
        assert_eq!(paint.bounds, original_bounds);
    }

    fn oblique_stroke() -> Stroke {
        let mut input = stroke(&[(10., 12.), (22., 15.), (38., 9.)]);
        input.pen_width = 5.0;
        input.rendering = Some(crate::StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.ObliquePen".into()),
            advanced_settings: Some("4;".into()),
            tool_type_raw: 8,
            properties: crate::StrokeProperties {
                compressed: false,
                replay_only: false,
                stylus_channels: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: true,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: crate::StrokeStyle {
                color_argb: Some(0x8033_6699),
                color_type_raw: Some(0),
                pen_size: Some(5.0),
                stroke_type_raw: Some(0),
                ..crate::StrokeStyle::default()
            },
        });
        input
    }
    #[test]
    fn legacy_marker_fallback_uses_captured_argb_alpha_only_for_bounded_metadata() {
        let mut input = oblique_stroke();
        let rendering = input.rendering.as_mut().unwrap();
        rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Marker".into());
        rendering.tool_type_raw = 2;
        rendering.advanced_settings = None;
        rendering.properties.compressed = true;
        for alpha in [0_u32, 1, 64, 96, 128, 200, 255] {
            input.rendering.as_mut().unwrap().style.color_argb = Some((alpha << 24) | 0x00ff_cb30);
            assert_eq!(
                prepare_stroke(&input, false).opacity,
                f64::from(alpha) / 255.0
            );
        }
        input.rendering.as_mut().unwrap().style.color_argb = Some(0x80ff_cb30);
        input.rendering.as_mut().unwrap().advanced_settings = Some("unknown".into());
        assert_eq!(prepare_stroke(&input, false).opacity, 1.0);
        input.rendering.as_mut().unwrap().advanced_settings = None;
        input.rendering.as_mut().unwrap().tool_type_raw = 99;
        assert_eq!(prepare_stroke(&input, false).opacity, 1.0);
        input.rendering.as_mut().unwrap().tool_type_raw = 2;
        input.rendering.as_mut().unwrap().properties.eraser = true;
        assert_eq!(prepare_stroke(&input, false).opacity, 1.0);
        input.rendering = None;
        assert_eq!(prepare_stroke(&input, false).opacity, 1.0);
    }

    #[test]
    fn legacy_marker_fallback_uses_quantized_size_and_ignores_pressure() {
        let mut input = oblique_stroke();
        let rendering = input.rendering.as_mut().unwrap();
        rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Marker".into());
        rendering.tool_type_raw = 2;
        rendering.advanced_settings = None;
        rendering.properties.compressed = true;
        input.pressures = vec![0.1, 0.5, 0.9];
        for (size, expected) in [(2.0, 2.0), (2.5, 2.0), (12.75, 12.0), (900.0, 800.0)] {
            input.rendering.as_mut().unwrap().style.pen_size = Some(size);
            let prepared = prepare_stroke(&input, false);
            assert_eq!(prepared.width, expected);
            assert!(prepared.segment_widths.is_none());
        }
        for size in [1.75, f32::NAN] {
            input.rendering.as_mut().unwrap().style.pen_size = Some(size);
            assert!(prepare_stroke(&input, false).segment_widths.is_some());
        }
        input.rendering.as_mut().unwrap().style.pen_size = Some(12.75);
        input.rendering.as_mut().unwrap().style.color_argb = None;
        let defaulted = prepare_stroke(&input, false);
        assert_eq!(defaulted.opacity, 1.0);
        assert_eq!(defaulted.width, 12.0);
        assert!(defaulted.segment_widths.is_none());
        assert_eq!(defaulted.color, "#000000");
        input.color = Some(crate::Color {
            r: 12,
            g: 34,
            b: 56,
        });
        assert_eq!(prepare_stroke(&input, false).color, "#0c2238");
        input.color = None;
        input.rendering.as_mut().unwrap().advanced_settings = Some("unknown".into());
        assert!(prepare_stroke(&input, false).segment_widths.is_some());
        input.rendering.as_mut().unwrap().advanced_settings = None;
        input.rendering.as_mut().unwrap().pen_name = Some("unrecognized".into());
        assert!(prepare_stroke(&input, false).segment_widths.is_some());
    }

    fn defaultpen_stroke() -> Stroke {
        let mut input = stroke(&[(0., 0.), (10., 0.), (20., 0.), (30., 10.)]);
        input.pen_width = 10.0;
        input.color = Some(crate::Color {
            r: 0x33,
            g: 0x66,
            b: 0x99,
        });
        input.rendering = Some(crate::StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.DefaultPen".into()),
            advanced_settings: None,
            tool_type_raw: 1,
            properties: crate::StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: true,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: crate::StrokeStyle {
                color_argb: Some(0x0033_6699),
                color_type_raw: Some(0),
                pen_size: Some(10.0),
                stroke_type_raw: Some(0),
                ..crate::StrokeStyle::default()
            },
        });
        input
    }

    #[test]
    fn inkpen_source_alpha_preserves_approximate_geometry() {
        for setting in [None, Some(""), Some("4;")] {
            for alpha in [0_u32, 128, 255] {
                let mut input = defaultpen_stroke();
                input.color = None;
                let rendering = input.rendering.as_mut().unwrap();
                rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into());
                rendering.advanced_settings = setting.map(str::to_owned);
                rendering.style.color_argb = Some((alpha << 24) | 0x0033_6699);
                let mut opaque = input.clone();
                opaque.rendering.as_mut().unwrap().style.color_argb = Some(0xff33_6699);
                let actual = prepare_stroke(&input, false);
                let geometry = prepare_stroke(&opaque, false);
                assert_eq!(actual.opacity, f64::from(alpha) / 255.0);
                assert_eq!(actual.color, "#336699");
                assert_eq!(actual.support, InkSupport::Approximate);
                assert_eq!(actual.points, geometry.points);
                assert_eq!(actual.segment_widths, geometry.segment_widths);
                assert_eq!(actual.bounds, geometry.bounds);
                assert!(actual.dot_radii.is_none());
            }
        }
    }

    #[test]
    fn inkpen_v1_fixed_width_fallback_retains_saved_paint() {
        for alpha in [0_u32, 128, 255] {
            let mut input = defaultpen_stroke();
            input.color = None;
            let rendering = input.rendering.as_mut().unwrap();
            rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into());
            rendering.advanced_settings = None;
            rendering.properties.fixed_width = true;
            rendering.style.color_argb = Some((alpha << 24) | 0x0033_6699);
            let prepared = prepare_stroke(&input, false);
            assert_eq!(prepared.color, "#336699");
            assert_eq!(prepared.opacity, f64::from(alpha) / 255.0);
            assert_eq!(prepared.support, InkSupport::Approximate);
            input.color = Some(crate::Color {
                r: 0x11,
                g: 0x22,
                b: 0x33,
            });
            for dark in [false, true] {
                let mut expected = input.clone();
                expected.rendering = None;
                assert_eq!(
                    prepare_stroke(&input, dark).color,
                    stroke_paint(&expected, dark).color
                );
            }
        }
    }

    #[test]
    fn inkpen_alpha_does_not_change_unverified_profiles_or_effects() {
        for unsupported in 0..14 {
            let mut input = defaultpen_stroke();
            let rendering = input.rendering.as_mut().unwrap();
            rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into());
            rendering.style.color_argb = Some(0x0033_6699);
            match unsupported {
                0 => rendering.advanced_settings = Some("9;".into()),
                1 => {
                    rendering.pen_name =
                        Some("com.samsung.android.sdk.pen.pen.preload.InkPen2".into())
                }
                2 => rendering.tool_type_raw = 5,
                3 => rendering.style.stroke_type_raw = Some(1),
                4 => rendering.style.color_type_raw = Some(1),
                5 => rendering.properties.replay_only = true,
                6 => rendering.properties.eraser = true,
                7 => {
                    rendering.properties.fixed_width = true;
                    rendering.advanced_settings = Some("4;".into());
                }
                8 => rendering.properties.top_layer_pen = true,
                9 => rendering.properties.alpha_lock = true,
                10 => rendering.properties.fixed_opacity = true,
                11 => rendering.properties.rainbow_effect = true,
                12 => rendering.properties.straighten = true,
                13 => rendering.properties.reveal_mode = true,
                _ => unreachable!(),
            }
            assert_eq!(
                prepare_stroke(&input, false).opacity,
                1.0,
                "case {unsupported}"
            );
            input.color = None;
            assert_eq!(
                prepare_stroke(&input, false).color,
                "#1a1a1a",
                "case {unsupported}"
            );
        }
    }

    #[test]
    fn inkpen_saved_rgb_preserves_explicit_color_and_theme_mapping() {
        let saved_rgb = crate::Color {
            r: 0x33,
            g: 0x66,
            b: 0x99,
        };
        let override_rgb = crate::Color {
            r: 0x11,
            g: 0x22,
            b: 0x33,
        };
        for setting in [None, Some(""), Some("4;")] {
            let mut input = defaultpen_stroke();
            let rendering = input.rendering.as_mut().unwrap();
            rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into());
            rendering.advanced_settings = setting.map(str::to_owned);
            rendering.style.color_argb = Some(0x8033_6699);
            for explicit in [None, Some(override_rgb)] {
                input.color = explicit;
                let mut expected = input.clone();
                expected.rendering = None;
                expected.color = explicit.or(Some(saved_rgb));
                for dark in [false, true] {
                    assert_eq!(
                        prepare_stroke(&input, dark).color,
                        stroke_paint(&expected, dark).color
                    );
                }
            }
        }
    }

    fn fountain_stroke(advanced_settings: &str) -> Stroke {
        let mut input = stroke(&[(0., 0.), (10., 0.), (20., 0.)]);
        input.pressures = vec![0.5; input.points.len()];
        input.timestamps = vec![0, 10, 20];
        input.pen_width = 2.5;
        input.rendering = Some(crate::StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.FountainPen".into()),
            advanced_settings: Some(advanced_settings.into()),
            tool_type_raw: 2,
            properties: crate::StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: true,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: crate::StrokeStyle {
                pen_size: (advanced_settings != "14;").then_some(2.5),
                initial_tolerance: (advanced_settings == "14;").then_some(0.),
                ..crate::StrokeStyle::default()
            },
        });
        input
    }

    #[test]
    fn defaultpen_redraw_returns_and_full_native_vectors_match_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../conformance/defaultpen-redraw-boundaries-native.json"
        ))
        .unwrap();
        let case = &fixture["cases"]["six_point_tool1_nonstationary"];
        let input = &case["input"];
        let f32_from_le_hex = |value: &str| {
            let bytes = (0..4)
                .map(|index| u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).unwrap())
                .collect::<Vec<_>>();
            f32::from_bits(u32::from_le_bytes(bytes.try_into().unwrap()))
        };
        let points = input["points_f32_bits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|point| crate::Point {
                x: f32_from_le_hex(point[0].as_str().unwrap()) as f64,
                y: f32_from_le_hex(point[1].as_str().unwrap()) as f64,
            })
            .collect::<Vec<_>>();
        let size = f32_from_le_hex(input["pen_size_f32_bits"].as_str().unwrap());
        let tool = input["tool_type"].as_u64().unwrap() as u32;
        let ink = super::defaultpen::saved_with_boundaries(&points, size, tool, 0).unwrap();

        let phase_rows = |phase: &str| {
            case["native_redraw_callback_boundaries"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|row| row["phase"] == phase)
                .collect::<Vec<_>>()
        };
        let draw_rows = phase_rows("draw_object_stroke");
        let line_deltas = draw_rows
            .iter()
            .filter(|row| row["method"].as_str().unwrap().ends_with("redrawLine"))
            .map(|row| row["callbacks_emitted"].as_u64().unwrap() as usize)
            .collect::<Vec<_>>();
        let expected_ends = line_deltas
            .iter()
            .scan(0usize, |total, count| {
                *total += count;
                Some(*total)
            })
            .collect::<Vec<_>>();
        assert_eq!(line_deltas, [0, 0, 7, 0]);
        assert_eq!(ink.redraw_ends, expected_ends);
        assert_eq!(ink.terminal_start, *expected_ends.last().unwrap());
        let terminal = draw_rows
            .iter()
            .find(|row| row["method"].as_str().unwrap().ends_with("endPen"))
            .unwrap();
        assert_eq!(
            ink.points.len() - ink.terminal_start,
            terminal["callbacks_emitted"].as_u64().unwrap() as usize
        );

        for phase in ["draw_object_stroke", "saved_redraw"] {
            let native = &case["phase_final_vectors"][phase];
            let expected = native["triples_f32_bits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|triple| {
                    std::array::from_fn(|component| {
                        f32_from_le_hex(triple[component].as_str().unwrap()).to_bits()
                    })
                })
                .collect::<Vec<[u32; 3]>>();
            let actual = ink
                .points
                .iter()
                .map(|triple| triple.map(f32::to_bits))
                .collect::<Vec<_>>();
            assert_eq!(actual, expected, "full native {phase} triplets");
        }
        assert_eq!(ink.points.len(), 22);
    }

    #[test]
    fn defaultpen_missing_public_color_keeps_native_geometry_and_theme_paint() {
        let mut stroke = defaultpen_stroke();
        let colored_stroke = stroke.clone();
        let colored =
            prepare_stroke_for_context(&colored_stroke, false, InkRenderContext::CanonicalPage);
        stroke.color = None;
        stroke.rendering.as_mut().unwrap().style.color_argb = None;
        for dark_mode in [false, true] {
            let ordinary_paint = stroke_paint(&stroke, dark_mode);
            let prepared =
                prepare_stroke_for_context(&stroke, dark_mode, InkRenderContext::CanonicalPage);
            assert_eq!(prepared.support, InkSupport::Reconstructed);
            assert_eq!(prepared.points, colored.points);
            assert_eq!(prepared.dot_radii, colored.dot_radii);
            assert_eq!(prepared.ordered_disk_replay, colored.ordered_disk_replay);
            assert_eq!(prepared.color, ordinary_paint.color);
            assert_eq!(prepared.opacity, 1.0);
        }
    }

    #[test]
    fn admitted_fountain_missing_color_uses_native_default_and_theme_adaptation() {
        for version in ["14;", "18;0;100;"] {
            let mut input = fountain_stroke(version);
            assert!(input.color.is_none());
            assert!(input.rendering.as_ref().unwrap().style.color_argb.is_none());
            for (dark_mode, expected) in [(false, "#000000"), (true, "#ffffff")] {
                let prepared = prepare_stroke(&input, dark_mode);
                assert_eq!(prepared.support, InkSupport::Reconstructed, "{version}");
                assert_eq!(prepared.color, expected, "{version}, dark={dark_mode}");
                assert_eq!(prepared.opacity, 1.0, "{version}");
            }

            input.color = Some(crate::Color {
                r: 0x33,
                g: 0x66,
                b: 0x99,
            });
            assert_eq!(prepare_stroke(&input, false).color, "#336699", "{version}");
        }
    }

    #[test]
    fn fountain_color_fallback_does_not_change_style_argb_or_unsupported_fallback() {
        let mut explicit = fountain_stroke("18;0;100;");
        explicit.color = Some(crate::Color { r: 3, g: 3, b: 3 });
        explicit.rendering.as_mut().unwrap().style.color_argb = Some(0xff03_0303);
        let prepared = prepare_stroke(&explicit, false);
        assert_eq!(prepared.color, "#030303");
        assert_eq!(prepared.opacity, 1.0);

        let mut unsupported = fountain_stroke("17;0;100;");
        let expected = stroke_paint(&unsupported, false).color;
        let prepared = prepare_stroke(&unsupported, false);
        assert_eq!(prepared.support, InkSupport::Approximate);
        assert_eq!(prepared.color, expected);
        assert_eq!(prepared.color, "#1a1a1a");

        unsupported.rendering = None;
        assert_eq!(prepare_stroke(&unsupported, false).color, "#1a1a1a");
    }

    #[test]
    fn defaultpen_admission_matches_native_default_size_tools_and_clamps() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../conformance/defaultpen-admission-native.json"
        ))
        .unwrap();
        let float = |value: &serde_json::Value| {
            let hex = value.as_str().unwrap();
            f32::from_le_bytes(std::array::from_fn(|index| {
                u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).unwrap()
            }))
        };
        for (name, case) in fixture["cases"].as_object().unwrap() {
            let input = &case["input"];
            let mut stroke = defaultpen_stroke();
            stroke.points = input["points_f32_bits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|point| crate::Point {
                    x: f64::from(float(&point[0])),
                    y: f64::from(float(&point[1])),
                })
                .collect();
            let rendering = stroke.rendering.as_mut().unwrap();
            rendering.tool_type_raw = input["tool_type"].as_u64().unwrap() as u16;
            rendering.style.pen_size = input["size_setter_called"]
                .as_bool()
                .unwrap()
                .then(|| float(&input["pen_size_f32_bits"]));
            let prepared =
                prepare_stroke_for_context(&stroke, false, InkRenderContext::CanonicalPage);
            assert!(prepared.ordered_disk_replay.is_some(), "{name}");
            let radii = prepared.dot_radii.as_ref().unwrap();
            let expected = case["streams"]["draw_object_stroke"]["values_f32_bits"]
                .as_array()
                .unwrap();
            assert_eq!(prepared.points.len() * 3, expected.len(), "{name}");
            for (index, ((point, radius), expected)) in prepared
                .points
                .iter()
                .zip(radii)
                .zip(expected.as_chunks::<3>().0)
                .enumerate()
            {
                for (actual, expected) in [point.x as f32, point.y as f32, *radius as f32]
                    .into_iter()
                    .zip(expected)
                {
                    assert_eq!(
                        actual.to_bits(),
                        float(expected).to_bits(),
                        "{name}: {index}"
                    );
                }
            }
        }
        let mut unsupported = defaultpen_stroke();
        unsupported.rendering.as_mut().unwrap().tool_type_raw = 5;
        assert!(
            prepare_stroke_for_context(&unsupported, false, InkRenderContext::CanonicalPage)
                .ordered_disk_replay
                .is_none()
        );
    }

    #[test]
    fn defaultpen_canonical_profile_keeps_ordered_native_disks_and_ignores_alpha() {
        let input = defaultpen_stroke();
        assert!(prepare_stroke(&input, false).ordered_disk_replay.is_none());
        let prepared = prepare_stroke_for_context(&input, false, InkRenderContext::CanonicalPage);
        assert_eq!(prepared.color, "#336699");
        assert_eq!(prepared.opacity, 1.0);
        assert_eq!(
            prepared.ordered_disk_replay.as_ref().unwrap().redraw_ends,
            vec![0, 0]
        );
        assert_eq!(
            prepared
                .ordered_disk_replay
                .as_ref()
                .unwrap()
                .terminal_start,
            0
        );
        assert_eq!(
            prepared.ordered_disk_replay.as_ref().unwrap().terminal_part,
            4
        );
        assert_eq!(prepared.dot_radii.as_ref().unwrap().len(), 11);
        assert!(
            prepared
                .dot_radii
                .as_ref()
                .unwrap()
                .iter()
                .all(|radius| *radius == 5.5)
        );
        assert_eq!(prepared.support, InkSupport::Reconstructed);

        let mut unsupported = input.clone();
        unsupported
            .rendering
            .as_mut()
            .unwrap()
            .properties
            .top_layer_pen = true;
        assert!(
            prepare_stroke_for_context(&unsupported, false, InkRenderContext::CanonicalPage)
                .ordered_disk_replay
                .is_none()
        );
        let mut unsupported = input.clone();
        unsupported
            .rendering
            .as_mut()
            .unwrap()
            .properties
            .compressed = false;
        assert!(
            prepare_stroke_for_context(&unsupported, false, InkRenderContext::CanonicalPage)
                .ordered_disk_replay
                .is_some()
        );
        for setting in [None, Some(""), Some("4;"), Some("nonsense")] {
            for tool in 1..=3 {
                for curve in [false, true] {
                    let mut accepted = input.clone();
                    let rendering = accepted.rendering.as_mut().unwrap();
                    rendering.advanced_settings = setting.map(str::to_owned);
                    rendering.tool_type_raw = tool;
                    rendering.properties.compressed = curve;
                    assert!(
                        prepare_stroke_for_context(
                            &accepted,
                            false,
                            InkRenderContext::CanonicalPage
                        )
                        .ordered_disk_replay
                        .is_some(),
                        "DefaultPen source profile: setting={setting:?}, tool={tool}, curve={curve}"
                    );
                }
            }
        }
        for (source_size, expected_radius) in [(0.0, 1.5), (0.1, 1.5), (10.0, 5.5), (1000.0, 400.5)]
        {
            let mut source_sized = input.clone();
            source_sized.rendering.as_mut().unwrap().style.pen_size = Some(source_size);
            let prepared =
                prepare_stroke_for_context(&source_sized, false, InkRenderContext::CanonicalPage);
            assert!(prepared.ordered_disk_replay.is_some());
            assert!(
                prepared
                    .dot_radii
                    .as_ref()
                    .unwrap()
                    .iter()
                    .all(|radius| *radius == expected_radius)
            );
        }
    }
    #[test]
    fn shared_geometry_borrows_samples_and_bounds_both_sides_of_width_changes() {
        let mut input = stroke(&[(0., 0.), (5., 0.), (5., 4.)]);
        input.pressures = vec![0.2, 0.8, 1.0];
        let ink = prepare_stroke(&input, false);
        assert!(std::ptr::eq(ink.points.as_ptr(), input.points.as_ptr()));
        let widths = ink.segment_widths.as_ref().unwrap();
        let bounds = ink.bounds.unwrap();
        assert_eq!(bounds.x_min, -widths[0] / 2.0);
        assert_eq!(bounds.x_max, 5.0 + widths[1] / 2.0);
        assert_eq!(bounds.y_max, 4.0 + widths[1] / 2.0);
    }
    #[test]
    fn empty_and_single_sample_strokes_have_explicit_bounds() {
        assert!(prepare_stroke(&stroke(&[]), false).bounds.is_none());
        assert_eq!(
            prepare_stroke(&stroke(&[(2., 3.)]), false)
                .bounds
                .unwrap()
                .x_min,
            1.5
        );
    }
    #[test]
    fn nonfinite_source_points_do_not_expand_fallback_bounds() {
        let input = stroke(&[(f64::NAN, 1.0), (2.0, 3.0), (4.0, f64::INFINITY)]);
        assert_eq!(
            prepare_stroke(&input, false).bounds,
            Some(BoundingBox {
                x_min: 1.5,
                y_min: 2.5,
                x_max: 2.5,
                y_max: 3.5,
            })
        );
    }
    #[test]
    fn oblique_canonical_admission_checks_supported_settings_and_context() {
        let input = oblique_stroke();
        let context_free = prepare_stroke(&input, false);
        assert!(context_free.coverage_mesh.is_none());
        assert_eq!(context_free.support, InkSupport::Approximate);
        let ink = prepare_stroke_for_context(&input, false, InkRenderContext::CanonicalPage);
        assert_eq!(ink.profile, Some("ObliquePen"));
        assert!(std::ptr::eq(ink.points.as_ptr(), input.points.as_ptr()));
        assert_eq!(ink.opacity, 128.0 / 255.0);
        assert_eq!(ink.color, "#336699");
        let mesh = ink.coverage_mesh.as_ref().expect("native Oblique mesh");
        assert_eq!(ink.bounds, mesh.bounds);
        assert!(!mesh.triangles.is_empty());
        assert_eq!(mesh.terminal_end, mesh.triangles.len());
        assert!(ink.dot_radii.is_none());
        let same_tool_context = prepare_oblique_mesh(&input.points, 5.0, false, 0, [1.0, 1.0])
            .expect("normalized tool context");
        assert_eq!(mesh, &same_tool_context);
        let mut fixed_width = input.clone();
        let style = &mut fixed_width.rendering.as_mut().unwrap().style;
        style.fixed_width = Some(24.0);
        fixed_width
            .rendering
            .as_mut()
            .unwrap()
            .properties
            .fixed_width = true;
        fixed_width.pressures = vec![0.25, 0.8];
        let rejected =
            prepare_stroke_for_context(&fixed_width, false, InkRenderContext::CanonicalPage);
        let fallback = prepare_stroke(&fixed_width, false);
        assert!(rejected.coverage_mesh.is_none());
        assert_eq!(rejected.support, InkSupport::Approximate);
        assert!(std::ptr::eq(
            rejected.points.as_ptr(),
            fixed_width.points.as_ptr()
        ));
        assert_eq!(rejected.bounds, fallback.bounds);
        assert!(rejected.segment_widths.is_some());
        assert_eq!(rejected.segment_widths, fallback.segment_widths);
        assert_eq!(rejected.color, fallback.color);
        assert_eq!(rejected.opacity, fallback.opacity);
        assert_eq!(
            ink.coverage_mesh,
            prepare_oblique_mesh(&input.points, 5.0, false, 0, [1.0, 1.0])
        );
        let mut missing_size = input.clone();
        missing_size.rendering.as_mut().unwrap().style.pen_size = None;
        let missing_size_ink =
            prepare_stroke_for_context(&missing_size, false, InkRenderContext::CanonicalPage);
        assert_eq!(
            missing_size_ink.coverage_mesh,
            prepare_oblique_mesh(&missing_size.points, 0.4, false, 0, [1.0, 1.0])
        );
        let mut missing_color = input.clone();
        missing_color.rendering.as_mut().unwrap().style.color_argb = None;
        let missing_color_ink =
            prepare_stroke_for_context(&missing_color, false, InkRenderContext::CanonicalPage);
        assert!(missing_color_ink.coverage_mesh.is_some());
        assert_eq!(missing_color_ink.color, "#000000");
        assert_eq!(missing_color_ink.opacity, 1.0);
        let mut absent_color_type = input.clone();
        absent_color_type
            .rendering
            .as_mut()
            .unwrap()
            .style
            .color_type_raw = None;
        assert!(
            prepare_stroke_for_context(&absent_color_type, false, InkRenderContext::CanonicalPage,)
                .coverage_mesh
                .is_some()
        );
        let mut negative_size = input.clone();
        negative_size.rendering.as_mut().unwrap().style.pen_size = Some(-0.1);
        assert!(
            prepare_stroke_for_context(&negative_size, false, InkRenderContext::CanonicalPage,)
                .coverage_mesh
                .is_none()
        );
        let mut nonstandard_color_type = input.clone();
        nonstandard_color_type
            .rendering
            .as_mut()
            .unwrap()
            .style
            .color_type_raw = Some(1);
        assert!(
            prepare_stroke_for_context(
                &nonstandard_color_type,
                false,
                InkRenderContext::CanonicalPage,
            )
            .coverage_mesh
            .is_none()
        );
        let mut absent_stroke_type = input.clone();
        absent_stroke_type
            .rendering
            .as_mut()
            .unwrap()
            .style
            .stroke_type_raw = None;
        assert!(
            prepare_stroke_for_context(
                &absent_stroke_type,
                false,
                InkRenderContext::CanonicalPage,
            )
                .coverage_mesh
                .is_some()
        );
        let mut high_size = input.clone();
        high_size.rendering.as_mut().unwrap().style.pen_size = Some(1_000.0);
        assert_eq!(
            prepare_stroke_for_context(&high_size, false, InkRenderContext::CanonicalPage,)
                .coverage_mesh,
            prepare_oblique_mesh(&high_size.points, 800.0, false, 0, [1.0, 1.0])
        );

        let mut other_version = input.clone();
        other_version.rendering.as_mut().unwrap().advanced_settings = Some("3;".into());
        assert!(
            prepare_stroke_for_context(&other_version, false, InkRenderContext::CanonicalPage,)
                .coverage_mesh
                .is_none()
        );
        let mut missing_version = input.clone();
        missing_version
            .rendering
            .as_mut()
            .unwrap()
            .advanced_settings = None;
        assert!(
            prepare_stroke_for_context(&missing_version, false, InkRenderContext::CanonicalPage,)
                .coverage_mesh
                .is_none()
        );
        let mut empty_version = input.clone();
        empty_version.rendering.as_mut().unwrap().advanced_settings = Some(String::new());
        assert!(
            prepare_stroke_for_context(&empty_version, false, InkRenderContext::CanonicalPage,)
                .coverage_mesh
                .is_some()
        );
        let mut clamped_version = input.clone();
        clamped_version
            .rendering
            .as_mut()
            .unwrap()
            .advanced_settings = Some("9;".into());
        assert!(
            prepare_stroke_for_context(&clamped_version, false, InkRenderContext::CanonicalPage,)
                .coverage_mesh
                .is_some()
        );
        let mut other_route = input.clone();
        other_route
            .rendering
            .as_mut()
            .unwrap()
            .style
            .stroke_type_raw = Some(1);
        assert!(
            prepare_stroke_for_context(&other_route, false, InkRenderContext::CanonicalPage,)
                .coverage_mesh
                .is_none()
        );
        let mut unassigned_gl_canvas = other_route.clone();
        unassigned_gl_canvas
            .rendering
            .as_mut()
            .unwrap()
            .style
            .stroke_type_raw = Some(2);
        assert!(
            prepare_stroke_for_context(
                &unassigned_gl_canvas,
                false,
                InkRenderContext::CanonicalPage,
            )
            .coverage_mesh
            .is_none()
        );
        let mut getter_normalized_type = other_route;
        getter_normalized_type
            .rendering
            .as_mut()
            .unwrap()
            .style
            .stroke_type_raw = Some(3);
        assert!(
            prepare_stroke_for_context(
                &getter_normalized_type,
                false,
                InkRenderContext::CanonicalPage,
            )
            .coverage_mesh
            .is_some()
        );

        let mut v1_tool = input.clone();
        {
            let rendering = v1_tool.rendering.as_mut().unwrap();
            rendering.advanced_settings = None;
            rendering.tool_type_raw = 1;
        }
        assert!(
            prepare_stroke_for_context(&v1_tool, false, InkRenderContext::CanonicalPage,)
                .coverage_mesh
                .is_some(),
            "V1 tool 1 uses the captured 50-unit short-path threshold"
        );
        {
            let rendering = v1_tool.rendering.as_mut().unwrap();
            rendering.tool_type_raw = 2;
            rendering.properties.compressed = false;
        }
        v1_tool.points = vec![
            crate::Point { x: 0.0, y: 0.0 },
            crate::Point { x: 0.5, y: 0.0 },
        ];
        assert!(
            prepare_stroke_for_context(&v1_tool, false, InkRenderContext::CanonicalPage,)
                .coverage_mesh
                .is_some(),
            "short V1 no-curve transitions have captured native support"
        );

        for effect in 0..6 {
            let mut unsupported_effect = input.clone();
            let properties = &mut unsupported_effect.rendering.as_mut().unwrap().properties;
            match effect {
                0 => properties.eraser = true,
                1 => properties.alpha_lock = true,
                2 => properties.fixed_opacity = true,
                3 => properties.rainbow_effect = true,
                4 => properties.straighten = true,
                _ => properties.reveal_mode = true,
            }
            assert!(
                prepare_stroke_for_context(
                    &unsupported_effect,
                    false,
                    InkRenderContext::CanonicalPage,
                )
                .coverage_mesh
                .is_none()
            );
        }
    }

    #[test]
    fn canonical_v1_adapter_matches_selected_native_full_vector() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../conformance/oblique-saved-caller-selected-native.json"
        ))
        .unwrap();
        let case = &fixture["cases"]["three_points_curve"];
        let input = &case["input"];
        let bits = |value: &serde_json::Value| {
            let hex = value.as_str().unwrap().trim_start_matches("0x");
            u32::from_le_bytes(std::array::from_fn(|index| {
                u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).unwrap()
            }))
        };
        let points = input["points_f32_bits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| {
                let pair = pair.as_array().unwrap();
                crate::Point {
                    x: f64::from(f32::from_bits(bits(&pair[0]))),
                    y: f64::from(f32::from_bits(bits(&pair[1]))),
                }
            })
            .collect::<Vec<_>>();
        let size = f32::from_bits(bits(&input["pen_size_f32_bits"]));
        let stroke = Stroke {
            rendering: Some(crate::StrokeRendering {
                metadata: None,
                pen_name: input["pen_name"].as_str().map(str::to_owned),
                advanced_settings: None,
                tool_type_raw: input["tool_type"].as_u64().unwrap() as u16,
                properties: crate::StrokeProperties {
                    compressed: input["curve_enabled"].as_bool().unwrap(),
                    replay_only: false,
                    stylus_channels: false,
                    eraser: false,
                    fixed_width: false,
                    millisecond_timestamps: false,
                    top_layer_pen: false,
                    alpha_lock: false,
                    binary_added: true,
                    generated: false,
                    fixed_opacity: false,
                    rainbow_effect: false,
                    straighten: false,
                    reveal_mode: false,
                },
                style: crate::StrokeStyle {
                    color_argb: Some(0xff33_6699),
                    color_type_raw: Some(0),
                    pen_size: Some(size),
                    stroke_type_raw: Some(0),
                    ..crate::StrokeStyle::default()
                },
            }),
            bbox: BoundingBox::default(),
            points,
            pressures: Vec::new(),
            timestamps: Vec::new(),
            tilts: Vec::new(),
            orientations: Vec::new(),
            color: None,
            pen_width: size,
        };
        let prepared = prepare_stroke_for_context(&stroke, false, InkRenderContext::CanonicalPage);
        let mesh = prepared.coverage_mesh.expect("selected V1 canonical mesh");
        assert_eq!(mesh.sample_ends.len(), stroke.points.len() - 1);
        assert_eq!(mesh.terminal_end, mesh.triangles.len());
        let actual = mesh
            .triangles
            .iter()
            .flat_map(|triangle| triangle.vertices)
            .flat_map(|vertex| [vertex.x, vertex.y, vertex.coverage])
            .flat_map(f32::to_le_bytes)
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let expected = case["phase_final_vectors"]["draw_object_stroke"]["vector_bytes"]
            .as_str()
            .unwrap();
        assert_eq!(actual, expected, "full V1 native AddPoint vector");
    }

    #[test]
    fn canonical_v1_tool_adapters_match_native_mesh_and_keep_gates() {
        use sha2::Digest;

        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../conformance/oblique-v1-tool1-native.json"
        ))
        .unwrap();
        for case_name in [
            "tool1_curve_alternating_short_long",
            "tool3_curve_short_long",
            "tool3_linear_same_mesh",
        ] {
            let case = &fixture["cases"][case_name];
            let input = &case["input"];
            let bits = |value: &serde_json::Value| {
                let hex = value.as_str().unwrap().trim_start_matches("0x");
                u32::from_le_bytes(std::array::from_fn(|index| {
                    u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).unwrap()
                }))
            };
            let points = input["points_f32_bits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|pair| {
                    let pair = pair.as_array().unwrap();
                    crate::Point {
                        x: f64::from(f32::from_bits(bits(&pair[0]))),
                        y: f64::from(f32::from_bits(bits(&pair[1]))),
                    }
                })
                .collect::<Vec<_>>();
            let size = f32::from_bits(bits(&input["pen_size_f32_bits"]));
            let mut stroke = oblique_stroke();
            stroke.points = points;
            stroke.pen_width = size;
            let rendering = stroke.rendering.as_mut().unwrap();
            rendering.advanced_settings = None;
            rendering.tool_type_raw = input["tool_type"].as_u64().unwrap() as u16;
            rendering.properties.compressed = input["curve_enabled"].as_bool().unwrap();
            rendering.style.pen_size = Some(size);

            let prepared =
                prepare_stroke_for_context(&stroke, false, InkRenderContext::CanonicalPage);
            assert!(prepare_stroke(&stroke, false).coverage_mesh.is_none());
            let mesh = prepared.coverage_mesh.expect("captured V1 tool mesh");
            assert_eq!(mesh.sample_ends.len(), stroke.points.len() - 1);
            assert_eq!(mesh.terminal_end, mesh.triangles.len());
            let actual: Vec<u8> = mesh
                .triangles
                .iter()
                .flat_map(|triangle| triangle.vertices)
                .flat_map(|vertex| [vertex.x, vertex.y, vertex.coverage])
                .flat_map(f32::to_le_bytes)
                .collect();
            let expected = &case["phase_final_vectors"]["draw_object_stroke"];
            assert_eq!(
                actual.len(),
                expected["raw_byte_count"].as_u64().unwrap() as usize
            );
            assert_eq!(
                format!("{:x}", sha2::Sha256::digest(&actual)),
                expected["sha256"].as_str().unwrap(),
                "complete native mesh: {case_name}"
            );

            let mut unsupported_tool = stroke.clone();
            unsupported_tool.rendering.as_mut().unwrap().tool_type_raw = 4;
            assert!(
                prepare_stroke_for_context(
                    &unsupported_tool,
                    false,
                    InkRenderContext::CanonicalPage
                )
                .coverage_mesh
                .is_none()
            );
            for gate in 0..3 {
                let mut unsupported = stroke.clone();
                let rendering = unsupported.rendering.as_mut().unwrap();
                match gate {
                    0 => rendering.properties.top_layer_pen = true,
                    1 => {
                        rendering.properties.fixed_width = true;
                        rendering.style.fixed_width = Some(size);
                    }
                    _ => rendering.properties.eraser = true,
                }
                assert!(
                    prepare_stroke_for_context(
                        &unsupported,
                        false,
                        InkRenderContext::CanonicalPage
                    )
                    .coverage_mesh
                    .is_none(),
                    "unsupported drawing gate {gate}: {case_name}"
                );
            }
        }
    }

    #[test]
    fn canonical_v1_duplicate_short_linear_input_matches_native_mesh() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../conformance/oblique-v1-edge-native.json"
        ))
        .unwrap();
        let case = &fixture["cases"]["edge_linear_duplicates_sub5"];
        let input = &case["input"];
        let bits = |value: &serde_json::Value| {
            let hex = value.as_str().unwrap().trim_start_matches("0x");
            u32::from_le_bytes(std::array::from_fn(|index| {
                u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).unwrap()
            }))
        };
        let points = input["points_f32_bits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| {
                let pair = pair.as_array().unwrap();
                crate::Point {
                    x: f64::from(f32::from_bits(bits(&pair[0]))),
                    y: f64::from(f32::from_bits(bits(&pair[1]))),
                }
            })
            .collect::<Vec<_>>();
        let size = f32::from_bits(bits(&input["pen_size_f32_bits"]));
        let stroke = Stroke {
            rendering: Some(crate::StrokeRendering {
                metadata: None,
                pen_name: input["pen_name"].as_str().map(str::to_owned),
                advanced_settings: None,
                tool_type_raw: input["tool_type"].as_u64().unwrap() as u16,
                properties: crate::StrokeProperties {
                    compressed: false,
                    replay_only: false,
                    stylus_channels: false,
                    eraser: false,
                    fixed_width: false,
                    millisecond_timestamps: false,
                    top_layer_pen: false,
                    alpha_lock: false,
                    binary_added: true,
                    generated: false,
                    fixed_opacity: false,
                    rainbow_effect: false,
                    straighten: false,
                    reveal_mode: false,
                },
                style: crate::StrokeStyle {
                    color_argb: Some(0xff33_6699),
                    color_type_raw: Some(0),
                    pen_size: Some(size),
                    stroke_type_raw: Some(0),
                    ..crate::StrokeStyle::default()
                },
            }),
            bbox: BoundingBox::default(),
            points,
            pressures: Vec::new(),
            timestamps: Vec::new(),
            tilts: Vec::new(),
            orientations: Vec::new(),
            color: None,
            pen_width: size,
        };
        let prepared = prepare_stroke_for_context(&stroke, false, InkRenderContext::CanonicalPage);
        assert!(prepare_stroke(&stroke, false).coverage_mesh.is_none());
        let mesh = prepared
            .coverage_mesh
            .expect("captured short/duplicate V1 mesh");
        assert_eq!(mesh.sample_ends.len(), stroke.points.len() - 1);
        let native_lines: Vec<_> = case["transitions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| {
                event["phase"] == "draw_object_stroke" && event["method"] == "redrawLineNoCurve"
            })
            .collect();
        assert_eq!(native_lines.len(), mesh.sample_ends.len());
        for (end, event) in mesh.sample_ends.iter().zip(native_lines) {
            assert_eq!(
                *end,
                event["vector_count_after_bytes"].as_u64().unwrap() as usize / 36
            );
        }
        let terminal = case["transitions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["phase"] == "draw_object_stroke" && event["method"] == "endPen")
            .unwrap();
        assert_eq!(
            mesh.terminal_start,
            terminal["vector_count_before_bytes"].as_u64().unwrap() as usize / 36
        );
        assert_eq!(mesh.terminal_end, mesh.triangles.len());
        let actual: Vec<u8> = mesh
            .triangles
            .iter()
            .flat_map(|triangle| triangle.vertices)
            .flat_map(|vertex| [vertex.x, vertex.y, vertex.coverage])
            .flat_map(f32::to_le_bytes)
            .collect();
        use sha2::{Digest, Sha256};
        assert_eq!(
            format!("{:x}", Sha256::digest(&actual)),
            case["phase_final_vectors"]["draw_object_stroke"]["sha256"]
                .as_str()
                .unwrap()
        );
    }

    #[test]
    fn canonical_oblique_native_missing_style_defaults_match_full_vectors() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../conformance/oblique_defaults_native.json"
        ))
        .unwrap();
        let bits = |value: &serde_json::Value| {
            let hex = value.as_str().unwrap().trim_start_matches("0x");
            u32::from_le_bytes(std::array::from_fn(|index| {
                u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).unwrap()
            }))
        };
        for (case_id, case) in fixture["cases"].as_object().unwrap() {
            let input = &case["input"];
            let points = input["points_f32_bits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|pair| {
                    let pair = pair.as_array().unwrap();
                    crate::Point {
                        x: f64::from(f32::from_bits(bits(&pair[0]))),
                        y: f64::from(f32::from_bits(bits(&pair[1]))),
                    }
                })
                .collect::<Vec<_>>();
            let omitted = &input["style_setters_omitted"];
            let raw_size = f32::from_bits(bits(&input["pen_size_f32_bits"]));
            let raw_argb = u32::from_str_radix(
                input["color_argb_u32"]
                    .as_str()
                    .unwrap()
                    .trim_start_matches("0x"),
                16,
            )
            .unwrap();
            let size = (!omitted["pen_size"].as_bool().unwrap()).then_some(raw_size);
            let argb = (!omitted["color_argb"].as_bool().unwrap()).then_some(raw_argb);
            let stroke = Stroke {
                rendering: Some(crate::StrokeRendering {
                    metadata: None,
                    pen_name: input["pen_name"].as_str().map(str::to_owned),
                    advanced_settings: case["native_calls"]["route"]["advanced_setting"]
                        .as_str()
                        .map(str::to_owned),
                    tool_type_raw: input["tool_type"].as_u64().unwrap() as u16,
                    properties: crate::StrokeProperties {
                        compressed: input["curve_enabled"].as_bool().unwrap(),
                        replay_only: false,
                        stylus_channels: false,
                        eraser: false,
                        fixed_width: false,
                        millisecond_timestamps: false,
                        top_layer_pen: false,
                        alpha_lock: false,
                        binary_added: true,
                        generated: false,
                        fixed_opacity: false,
                        rainbow_effect: false,
                        straighten: false,
                        reveal_mode: false,
                    },
                    style: crate::StrokeStyle {
                        color_argb: argb,
                        color_type_raw: None,
                        pen_size: size,
                        stroke_type_raw: Some(input["stroke_type"].as_u64().unwrap() as u16),
                        ..crate::StrokeStyle::default()
                    },
                }),
                bbox: BoundingBox::default(),
                points,
                pressures: Vec::new(),
                timestamps: Vec::new(),
                tilts: Vec::new(),
                orientations: Vec::new(),
                color: None,
                pen_width: raw_size,
            };
            let prepared =
                prepare_stroke_for_context(&stroke, false, InkRenderContext::CanonicalPage);
            assert!(
                prepare_stroke(&stroke, false).coverage_mesh.is_none(),
                "{case_id}: context-free API remains approximate"
            );
            let mesh = prepared
                .coverage_mesh
                .unwrap_or_else(|| panic!("{case_id}: canonical native defaults rejected"));
            let actual: Vec<u8> = mesh
                .triangles
                .iter()
                .flat_map(|triangle| triangle.vertices)
                .flat_map(|vertex| [vertex.x, vertex.y, vertex.coverage])
                .flat_map(f32::to_le_bytes)
                .collect();
            let expected = case["phase_final_vectors"]["draw_object_stroke"]["vector_bytes"]
                .as_str()
                .unwrap();
            assert_eq!(actual.len(), expected.len() / 2, "{case_id} bytes");
            for (index, byte) in actual.iter().enumerate() {
                assert_eq!(
                    *byte,
                    u8::from_str_radix(&expected[index * 2..index * 2 + 2], 16).unwrap(),
                    "{case_id} byte {index}"
                );
            }
            let probe = &case["native_calls"]["missing_style_defaults_probe"];
            assert_eq!(
                prepared.color,
                format!("#{:06x}", raw_argb & 0x00ff_ffff),
                "{case_id} native ARGB default"
            );
            let final_size = f32::from_bits(bits(&probe["Pen_GetSize_after_Drawing_f32_bits"]));
            assert_eq!(
                final_size,
                if omitted["pen_size"].as_bool().unwrap() {
                    0.4
                } else {
                    raw_size
                },
                "{case_id} native size default/clamp"
            );
            assert_eq!(prepared.opacity, f64::from((raw_argb >> 24) as u8) / 255.0);
        }
    }

    #[test]
    fn canonical_context_adapter_matches_native_advanced4_vectors() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../conformance/oblique-saved-caller-advanced4-native.json"
        ))
        .unwrap();
        let cases = fixture["cases"].as_object().unwrap();
        for (id, case) in cases {
            let source = &case["input"];
            let bits = |value: &serde_json::Value| {
                let hex = value.as_str().unwrap().trim_start_matches("0x");
                u32::from_le_bytes(std::array::from_fn(|index| {
                    u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).unwrap()
                }))
            };
            let points = source["points_f32_bits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|pair| {
                    let pair = pair.as_array().unwrap();
                    crate::Point {
                        x: f64::from(f32::from_bits(bits(&pair[0]))),
                        y: f64::from(f32::from_bits(bits(&pair[1]))),
                    }
                })
                .collect::<Vec<_>>();
            let size = f32::from_bits(bits(&source["pen_size_f32_bits"]));
            // The saved-caller fixture captures V4 geometry state, not color
            // style. Supply ordinary type-0 ARGB style data only to exercise
            // this adapter's explicit native-style admission requirement.
            let stroke = Stroke {
                rendering: Some(crate::StrokeRendering {
                    metadata: None,
                    pen_name: source["pen_name"].as_str().map(str::to_owned),
                    advanced_settings: source["advanced_setting"].as_str().map(str::to_owned),
                    tool_type_raw: source["tool_type"].as_u64().unwrap() as u16,
                    properties: crate::StrokeProperties {
                        compressed: source["curve_enabled"].as_bool().unwrap(),
                        replay_only: false,
                        stylus_channels: false,
                        eraser: false,
                        fixed_width: false,
                        millisecond_timestamps: false,
                        top_layer_pen: false,
                        alpha_lock: false,
                        binary_added: true,
                        generated: false,
                        fixed_opacity: false,
                        rainbow_effect: false,
                        straighten: false,
                        reveal_mode: false,
                    },
                    style: crate::StrokeStyle {
                        color_argb: Some(0xff33_6699),
                        color_type_raw: Some(0),
                        pen_size: Some(size),
                        stroke_type_raw: source["stroke_type"].as_u64().map(|v| v as u16),
                        ..crate::StrokeStyle::default()
                    },
                }),
                bbox: BoundingBox::default(),
                points,
                pressures: Vec::new(),
                timestamps: Vec::new(),
                tilts: Vec::new(),
                orientations: Vec::new(),
                color: None,
                pen_width: size,
            };
            let prepared =
                prepare_stroke_for_context(&stroke, false, InkRenderContext::CanonicalPage);
            let mesh = prepared
                .coverage_mesh
                .as_ref()
                .unwrap_or_else(|| panic!("{id}: canonical context rejected native V4 case"));
            let actual = mesh
                .triangles
                .iter()
                .flat_map(|triangle| triangle.vertices)
                .flat_map(|vertex| [vertex.x, vertex.y, vertex.coverage])
                .flat_map(f32::to_le_bytes)
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            let expected = case["phase_final_vectors"]["draw_object_stroke"]["vector_bytes"]
                .as_str()
                .unwrap();
            assert_eq!(
                actual, expected,
                "{id}: context adapter vs native callbacks"
            );
        }
    }

    #[test]
    fn oblique_size_applies_native_set_size_clamp_before_conversion() {
        assert_eq!(oblique_native_size(0.1), Some(0.4_f32));
        assert_eq!(oblique_native_size(0.4), Some(0.4_f32));
        assert_eq!(oblique_native_size(1_000.0), Some(800.0_f32));
        assert_eq!(oblique_native_size(800.0), Some(800.0_f32));
        assert_eq!(oblique_native_size(-0.1), Some(0.4_f32));
        assert_eq!(oblique_native_size(f32::NAN), None);
        assert_eq!(oblique_native_size(f32::INFINITY), None);
    }

    #[test]
    fn oblique_advanced_setting_matches_native_drawable_version_selection() {
        // Executed through Drawing with a synthetic ObjectStroke: absent,
        // empty, signed, malformed, and boundary-token cases all report the
        // selected GL drawable vtable before saved redraw.
        for (setting, expected) in [
            (None, 1),
            (Some(""), 4),
            (Some(";;;"), 4),
            (Some(";4;"), 4),
            (Some("0;"), 1),
            (Some("1;"), 1),
            (Some("2;"), 2),
            (Some("3;"), 3),
            (Some("4;"), 4),
            (Some("9;"), 4),
            (Some("-1;"), 4),
            (Some("-2;"), 1),
            (Some(" 4;"), 4),
            (Some("4 ;"), 4),
            (Some("+4;"), 4),
            (Some("   "), 1),
            (Some("oops"), 1),
            (Some("4;tail"), 4),
        ] {
            assert_eq!(
                effective_oblique_version(setting),
                Some(expected),
                "{setting:?}"
            );
        }
        assert_eq!(effective_oblique_version(Some("2147483648;")), None);
    }
    #[cfg(feature = "serde")]
    #[test]
    fn wire_geometry_omits_borrowed_samples_but_retains_generated_points_and_mapping() {
        let input = stroke(&[(0., 0.), (1., 1.)]);
        let mut ink = prepare_stroke(&input, false);
        let original = serde_json::to_value(&ink).unwrap();
        assert!(original.get("points").is_none());
        assert!(original.get("sample_ends").is_none());
        ink.points = Cow::Owned(vec![
            Point { x: 0., y: 0. },
            Point { x: 0.5, y: 0.25 },
            Point { x: 1., y: 1. },
        ]);
        ink.sample_ends = Some(vec![1, 3]);
        let generated = serde_json::to_value(&ink).unwrap();
        assert_eq!(generated["points"].as_array().unwrap().len(), 3);
        assert_eq!(generated["sample_ends"], serde_json::json!([1, 3]));
        assert_eq!(input.points.len(), 2);
    }

    fn inkpen_v1_stroke_for_default_color_test(setting: Option<&str>, argb: Option<u32>) -> Stroke {
        let mut input = stroke(&[(0., 0.), (10., 3.), (22., 8.), (35., 10.)]);
        input.rendering = Some(crate::StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into()),
            advanced_settings: setting.map(str::to_owned),
            tool_type_raw: 1,
            properties: crate::StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: false,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: crate::StrokeStyle {
                color_argb: argb,
                color_type_raw: Some(0),
                pen_size: Some(10.0),
                stroke_type_raw: Some(0),
                ..crate::StrokeStyle::default()
            },
        });
        input
    }

    #[test]
    fn v4_page_preparation_requires_supported_context_and_effects() {
        for setting in [Some(""), Some("4;")] {
            let mut input = inkpen_v1_stroke_for_default_color_test(setting, Some(0x8033_6699));
            input.pressures = vec![0.5; input.points.len()];
            input.timestamps = vec![0, 10, 20, 30];
            let prepared = prepare_inkpen_v4_for_page(&input, 1920, 1080).unwrap();
            assert_eq!(prepared.argb, 0x8033_6699);
            assert!(!prepared.points.is_empty());
            for (width, height) in [(0, 1080), (1920, 0), (u32::MAX, 1080), (1920, u32::MAX)] {
                assert!(prepare_inkpen_v4_for_page(&input, width, height).is_none());
            }
            let mut missing_color = input.clone();
            missing_color.rendering.as_mut().unwrap().style.color_argb = None;
            assert!(prepare_inkpen_v4_for_page(&missing_color, 1920, 1080).is_none());
            let mut effect = input.clone();
            effect.rendering.as_mut().unwrap().properties.fixed_width = true;
            assert!(prepare_inkpen_v4_for_page(&effect, 1920, 1080).is_none());
            let mut single = input.clone();
            single.points.truncate(1);
            assert!(prepare_inkpen_v4_for_page(&single, 1920, 1080).is_none());
        }
        for setting in [
            None,
            Some("1;"),
            Some("4;extra"),
            Some("18;0;101;"),
            Some("18;0;100;extra"),
        ] {
            let input = inkpen_v1_stroke_for_default_color_test(setting, Some(0xff00_0000));
            assert!(prepare_inkpen_v4_for_page(&input, 1920, 1080).is_none());
        }
    }

    #[test]
    fn v4_bounded_preparation_rejects_before_exceeding_budget() {
        let mut input = inkpen_v1_stroke_for_default_color_test(Some("4;"), Some(0xff00_0000));
        input.pressures = vec![0.5; input.points.len()];
        input.timestamps = vec![0, 10, 20, 30];
        let context = || inkpen::RuntimeContext {
            curve_enabled: true,
            screen_width: 1920,
            screen_height: 1080,
        };
        let full = inkpen::prepare_bounded(&input, context(), 65_536).unwrap();
        let count = full.points.len();
        assert!(count > 0);
        assert!(inkpen::prepare_bounded(&input, context(), count - 1).is_none());
        assert!(inkpen::prepare_bounded(&input, context(), 0).is_none());
    }

    #[test]
    fn serialized_v4_setting_retains_saved_fallback_color() {
        let colored = inkpen_v1_stroke_for_default_color_test(Some("18;0;100;"), Some(0x8033_6699));
        assert_eq!(saved_inkpen_argb(&colored), Some(0x8033_6699));
        let missing = inkpen_v1_stroke_for_default_color_test(Some("18;0;100;"), None);
        assert_eq!(saved_inkpen_argb(&missing), Some(0xff00_0000));
    }

    #[test]
    fn missing_argb_defaults_only_for_null_advanced_inkpen_v1() {
        let v1 = inkpen_v1_stroke_for_default_color_test(None, None);
        assert_eq!(saved_inkpen_argb(&v1), Some(0xff00_0000));

        for setting in [Some(""), Some("4;")] {
            let other = inkpen_v1_stroke_for_default_color_test(setting, None);
            assert_eq!(saved_inkpen_argb(&other), None, "setting {setting:?}");
            assert!(
                prepare_inkpen_v1_for_page(&other).is_none(),
                "setting {setting:?}"
            );
        }

        let explicit = inkpen_v1_stroke_for_default_color_test(None, Some(0x8033_6699));
        assert_eq!(saved_inkpen_argb(&explicit), Some(0x8033_6699));

        let mutations: [fn(&mut Stroke); 6] = [
            |stroke: &mut Stroke| stroke.rendering.as_mut().unwrap().properties.replay_only = true,
            |stroke: &mut Stroke| stroke.rendering.as_mut().unwrap().properties.eraser = true,
            |stroke: &mut Stroke| {
                stroke.rendering.as_mut().unwrap().properties.top_layer_pen = true
            },
            |stroke: &mut Stroke| stroke.rendering.as_mut().unwrap().tool_type_raw = 5,
            |stroke: &mut Stroke| {
                stroke.rendering.as_mut().unwrap().style.stroke_type_raw = Some(1)
            },
            |stroke: &mut Stroke| stroke.rendering.as_mut().unwrap().style.color_type_raw = Some(1),
        ];
        for mutate in mutations {
            let mut unsupported = v1.clone();
            mutate(&mut unsupported);
            assert_eq!(saved_inkpen_argb(&unsupported), None);
        }
    }

    #[test]
    fn serialized_inkpen_missing_argb_preparers_match_native_drawing() {
        use base64::Engine as _;
        fn decode_hex(value: &str) -> Vec<u8> {
            (0..value.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&value[i..i + 2], 16).unwrap())
                .collect()
        }
        fn lanes_f32(value: &serde_json::Value) -> Vec<f64> {
            decode_hex(value["bytes"].as_str().unwrap())
                .as_chunks::<4>()
                .0
                .iter()
                .map(|bytes| f32::from_le_bytes(*bytes) as f64)
                .collect()
        }
        let fixture: serde_json::Value = serde_json::from_str::<serde_json::Value>(include_str!(
            "../../../conformance/inkpen-admission-native.json"
        ))
        .unwrap()["retained_controls"]["serialized_drawing"]
            .clone();
        let capture = &fixture["cases"]["synthetic_full_name_null_setting_v1"]["native_capture"];
        let arrays = &capture["native_source_arrays"];
        let frame = base64::engine::general_purpose::STANDARD
            .decode(
                fixture["input"]["cases"]["synthetic_full_name_null_setting_v1"]["frame"]["bytes"]
                    .as_str()
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(
            u16::from_le_bytes(frame[11..13].try_into().unwrap()) & 1,
            1,
            "source frame curve/compressed bit"
        );
        assert_eq!(
            u16::from_le_bytes(frame[2488..2490].try_into().unwrap()),
            2,
            "source frame tool type"
        );
        let pen_size = f32::from_le_bytes(frame[2490..2494].try_into().unwrap());
        assert_eq!(pen_size.to_bits(), 0x4111_de6a, "source frame pen size");
        let point_bytes = decode_hex(arrays["points"]["bytes"].as_str().unwrap());
        let points = point_bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|bytes| crate::Point {
                x: f32::from_le_bytes(bytes[..4].try_into().unwrap()) as f64,
                y: f32::from_le_bytes(bytes[4..].try_into().unwrap()) as f64,
            })
            .collect();
        let timestamp_bytes = decode_hex(arrays["timestamps"]["bytes"].as_str().unwrap());
        let input = Stroke {
            rendering: Some(crate::StrokeRendering {
                metadata: None,
                pen_name: Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into()),
                advanced_settings: None,
                tool_type_raw: 2,
                properties: crate::StrokeProperties {
                    compressed: true,
                    replay_only: false,
                    stylus_channels: true,
                    eraser: false,
                    fixed_width: false,
                    millisecond_timestamps: true,
                    top_layer_pen: false,
                    alpha_lock: false,
                    binary_added: true,
                    generated: false,
                    fixed_opacity: false,
                    rainbow_effect: false,
                    straighten: false,
                    reveal_mode: false,
                },
                style: crate::StrokeStyle {
                    color_argb: None,
                    color_type_raw: Some(0),
                    pen_size: Some(pen_size),
                    stroke_type_raw: Some(0),
                    ..crate::StrokeStyle::default()
                },
            }),
            bbox: BoundingBox::default(),
            points,
            pressures: lanes_f32(&arrays["pressure"]),
            timestamps: timestamp_bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|bytes| i32::from_le_bytes(*bytes) as i64)
                .collect(),
            tilts: lanes_f32(&arrays["tilt"]),
            orientations: lanes_f32(&arrays["orientation"]),
            color: None,
            pen_width: pen_size,
        };
        assert_eq!(arrays["points"]["count"], input.points.len());
        assert_eq!(input.rendering.as_ref().unwrap().style.color_argb, None);
        let prepared = prepare_inkpen_v1_for_page(&input).expect("native missing-color V1 default");
        assert_eq!(prepared.argb, 0xff00_0000);
        let mut bytes = Vec::new();
        for (point, radius) in prepared.points.iter().zip(&prepared.radii) {
            bytes.extend_from_slice(&(point.x as f32).to_bits().to_le_bytes());
            bytes.extend_from_slice(&(point.y as f32).to_bits().to_le_bytes());
            bytes.extend_from_slice(&radius.to_bits().to_le_bytes());
        }
        assert_eq!(
            capture["serialized_drawing"]["native_getcolor_argb"],
            "0xff000000"
        );
        assert!(
            capture["serialized_drawing"]["color_forwarding_calls"]
                .as_array()
                .unwrap()
                .iter()
                .all(|call| call["argb_u32"] == "0xff000000")
        );
        let expected_hex = capture["serialized_drawing"]["callback_delta_bytes"]
            .as_str()
            .unwrap();
        let expected = decode_hex(expected_hex);
        assert_eq!(
            bytes, expected,
            "all prepared XYZ/radius words versus native Drawing"
        );
        let native_boundaries = capture["serialized_drawing"]["boundaries"]
            .as_array()
            .unwrap();
        let redraw = native_boundaries
            .iter()
            .filter(|row| row["method"] == "reDrawLine")
            .collect::<Vec<_>>();
        assert_eq!(prepared.sample_ends.len(), 204);
        assert_eq!(redraw.len(), prepared.sample_ends.len() - 1);
        for (i, (end, row)) in prepared.sample_ends.iter().skip(1).zip(redraw).enumerate() {
            assert_eq!(
                *end,
                row["after_record_count"].as_u64().unwrap() as usize,
                "native reDrawLine return after sample {}",
                i + 1
            );
        }
        assert_eq!(prepared.terminal.start, 64);
        assert_eq!(prepared.terminal.end, 68);

        // The controlled V4 derivative uses the same native source arrays,
        // with a different saved setting and absent ARGB. Its compact receipt
        // pins the native 75-record callback and default black.
        let v4: serde_json::Value = serde_json::from_str(include_str!(
            "../../../conformance/inkpen-v4-serialized-native.json"
        ))
        .unwrap();
        assert_eq!(v4["saved_advanced_setting"], "18;0;100;");
        assert_eq!(v4["source_arrays_match_v1_case"], true);
        assert_eq!(v4["native_color_argb"], "0xff000000");
        assert_eq!(input.rendering.as_ref().unwrap().style.color_argb, None);
        let mut v4_input = input.clone();
        v4_input.rendering.as_mut().unwrap().advanced_settings = Some("18;0;100;".into());
        let actual = prepare_inkpen_v4_for_page(&v4_input, 1920, 1080)
            .expect("the captured V4 setting and black default must be admitted");
        assert_eq!(actual.argb, 0xff00_0000);
        assert_eq!(v4["callback_count"], 75);
        assert_eq!(actual.points.len(), 75);
        let mut actual_bytes = Vec::new();
        for (point, radius) in actual.points.iter().zip(&actual.radii) {
            actual_bytes.extend_from_slice(&(point.x as f32).to_bits().to_le_bytes());
            actual_bytes.extend_from_slice(&(point.y as f32).to_bits().to_le_bytes());
            actual_bytes.extend_from_slice(&radius.to_bits().to_le_bytes());
        }
        assert_eq!(
            actual_bytes.as_slice(),
            include_bytes!("../../../conformance/inkpen-v4-serialized-native.bin"),
            "all V4 numeric callback bytes against retained synthetic native case"
        );
        use sha2::Digest as _;
        assert_eq!(
            format!("{:x}", sha2::Sha256::digest(&actual_bytes)),
            v4["callback_sha256"].as_str().unwrap()
        );
        let options = crate::RenderOptions {
            inkpen_profile: Some(crate::InkPenRenderProfile {
                screen_width: 1920,
                screen_height: 1080,
            }),
            ..crate::RenderOptions::default()
        };
        let page = crate::Page {
            uuid: "inkpen-v4-native-control".into(),
            width: 1920,
            height: 1080,
            content_bbox: BoundingBox::default(),
            background_color: None,
            template: None,
            background: Default::default(),
            objects: vec![v4_input.clone().into()],
        };
        let theme = crate::RenderTheme::resolve(
            &page,
            &crate::DocumentMetadata::default(),
            crate::RenderColorMode::Light,
        );
        let rendered = crate::prepare_stroke_for_page_with_theme(&v4_input, theme, &options);
        assert_eq!(rendered.points.as_ref(), actual.points.as_slice());
        assert_eq!(rendered.color, "#000000");
        assert_eq!(rendered.opacity, 1.0);
        let document = crate::Document {
            pages: vec![page],
            metadata: Default::default(),
        };
        let svg = crate::render_document_svg(&document, &options)
            .remove(0)
            .svg;
        assert!(svg.contains("<path ") && svg.contains("fill=\"#000000\""));
    }

    #[test]
    fn registry_distinguishes_aliases_and_missing_plugins() {
        assert_eq!(PEN_PROFILES.len(), 44);
        let libraries: std::collections::BTreeSet<_> = PEN_PROFILES
            .iter()
            .filter(|p| p.bundled)
            .map(|p| p.library)
            .collect();
        assert_eq!(libraries.len(), 30);
        assert!(
            PEN_PROFILES
                .iter()
                .any(|p| p.name == "StraightHighlighter" && p.library == "Marker4")
        );
        assert!(
            PEN_PROFILES
                .iter()
                .any(|p| p.name == "Crayon" && !p.bundled)
        );
    }
}

#[cfg(test)]
mod fountain_v14_composite_tests;
