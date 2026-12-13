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
pub(crate) mod host_raster;
mod host_rgba8;
pub(crate) mod montblanc;
pub(crate) mod oilbrush3;
pub(crate) mod pencil2;
pub(crate) mod simplebrush;
mod type3_random;
pub(crate) mod watercolor;

#[cfg(test)]
use tests::{disk_stream_sha256, float_stream_sha256};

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

pub(crate) use magicpen_glv1_vector::write_source_contour_path as write_magicpen_source_contour_path;
mod marker2;
pub(crate) mod marker3;
pub(crate) mod marker4;
// Oblique is admitted only for an explicit canonical page-vector context.
pub(crate) mod legacy_marker_mesh;
mod oblique;
mod oblique_v1;
pub(crate) mod old_pencil;
mod path;
mod pencil;
pub(crate) mod pencil_source;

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
    prepare_stroke_inner(
        stroke,
        dark_mode,
        Some(context),
        fountain::Preparation::Saved,
    )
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
        fountain::Preparation::V16OutputScale(output_scale),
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
        fountain::Preparation::V16IgnoreRainbow(None),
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
        fountain::Preparation::V16IgnoreRainbow(Some(output_scale)),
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
        fountain::Preparation::V17Rainbow(fountain::V17Rainbow {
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
        .copied()
        .map(path::P::from)
        .collect::<Vec<_>>();
    oblique::prepare(oblique::ObliqueInput::new(
        &input_points,
        size,
        curve_enabled,
        if tool_type <= 4 { tool_type } else { 0 },
        oblique::ObliqueRuntime {
            k: oblique::DEFAULT_K,
            inverse_scale,
        },
    ))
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
    prepare_stroke_inner(stroke, dark_mode, None, fountain::Preparation::Saved)
}

fn prepare_stroke_inner<'a>(
    stroke: &'a Stroke,
    dark_mode: bool,
    context: Option<InkRenderContext>,
    fountain_mode: fountain::Preparation<'_>,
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
    } else if let Some(ink) = fountain::prepare(stroke, fountain_mode) {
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
        bounds = Some(bounds.map_or(next, |bounds| bounds.union(next)));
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
// the retained high-scale color controls.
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
    Some(native)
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
mod tests;

#[cfg(test)]
mod fountain_v14_composite_tests;
