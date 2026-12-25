use super::{
    StrokeDispatch, StrokeRequest, apply_context_stroke_theme, prepare_context_stroke_with_theme,
    render_prepared_stroke_with_fallback,
};
use crate::ink::{InkRenderContext, InkSupport};
use crate::render::vector::{
    Blend, Circle, ColorMatrix, ColorValue, Definition, Definitions, Filter, Gradient, Group,
    LinearGradient, Mask, Paint, RadialGradient, Rectangle, ReplayPart, Scene, Stop, Styled,
    SvgFilter, SvgMask, Transform,
};
use crate::render::{PageSlice, RenderOptions, RenderTheme};
use crate::{PreparedStroke, Stroke};
use std::collections::HashMap;

const FOUNTAIN_PEN: &str = "com.samsung.android.sdk.pen.pen.preload.FountainPen";

#[cfg(feature = "pdf")]
pub(super) fn standard_stamps(
    request: StrokeRequest<'_>,
    budget: &mut super::textured::WorkBudget<'_>,
) -> Option<(crate::Color, Vec<[f32; 6]>)> {
    use crate::ink::handwriting::{LineStyle, SavedStylus};

    let stroke = request.stroke;
    let rendering = stroke.rendering.as_ref()?;
    let options = request.page.options;
    if rendering.pen_name.as_deref() != Some(FOUNTAIN_PEN)
        || rendering.advanced_settings.as_deref() != Some("18;0;100;")
        || !request.is_full_page()
        || options.fountain_v14_output_scale_profile.is_some()
        || options.fountain_v16_output_scale_profile.is_some()
        || options.fountain_v17_output_scale_profile.is_some()
        || options.fountain_v17_rainbow_profile.is_some()
    {
        return None;
    }
    let saved = SavedStylus::from_stroke(stroke)?;
    if saved.line != LineStyle::Solid
        || saved.fixed_opacity
        || saved.fixed_width.is_some()
        || saved.color_argb >> 24 != 255
        || !(2..=16_384).contains(&stroke.points.len())
    {
        return None;
    }
    let length: f64 = stroke
        .points
        .windows(2)
        .map(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y))
        .sum();
    if !length.is_finite() || length > 8_192. {
        return None;
    }
    budget.charge_path_length(length)?;
    let paint = prepare_context_stroke_with_theme(stroke, request.page.theme);
    let source = V16Source::new(&paint)?;
    let records = source
        .stamps()
        .map(|stamp| {
            let stamp = stamp?;
            Some([
                stamp.x,
                stamp.y,
                stamp.extent_x,
                stamp.extent_y,
                f32::from_bits(stamp.gradient_key.inner),
                f32::from_bits(stamp.gradient_key.alpha),
            ])
        })
        .collect::<Option<_>>()?;
    Some((source.color, records))
}

pub(super) fn try_render_profile(svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
    let StrokeRequest {
        page,
        stroke,
        replay_index,
    } = request;
    let Some(paint) = prepare_flagged_stroke(stroke, page.theme, Some(page.options)) else {
        return StrokeDispatch::Fallback;
    };
    svg.with_replay_stroke(replay_index, |svg, replay| {
        render_prepared_stroke_with_fallback(svg, &paint, replay, page.slice, || {
            Some(prepare_context_stroke_with_theme(stroke, page.theme))
        });
    });
    StrokeDispatch::Handled
}

pub(super) fn prepare_replay<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    options: Option<&RenderOptions>,
) -> Option<PreparedStroke<'a>> {
    let rendering = stroke.rendering.as_ref()?;
    if rendering.properties.rainbow_effect {
        let mut paint = prepare_flagged_stroke(stroke, theme, options)?;
        if !V16Source::new(&paint)?
            .stamps()
            .all(|stamp| stamp.is_some())
        {
            return None;
        }
        if let Some(colors) = &mut paint.fountain_v17_rgb {
            colors.shrink_to_fit();
        }
        return Some(paint);
    }

    let options = options?;
    if rendering.pen_name.as_deref() != Some(FOUNTAIN_PEN)
        || (options.fountain_v14_output_scale_profile.is_none()
            && options.fountain_v16_output_scale().is_none())
    {
        return None;
    }
    let mut paint = super::paint::prepare_page_stroke(stroke, theme, options);
    apply_v14_scale(&mut paint, stroke, options);
    Some(paint)
}

/// A saved rainbow flag selects V17 only with an explicit palette. The
/// supported V16 control ignores the flag and still emits plain stamps.
fn prepare_flagged_stroke<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    options: Option<&RenderOptions>,
) -> Option<PreparedStroke<'a>> {
    let rendering = stroke.rendering.as_ref()?;
    if !rendering.properties.rainbow_effect || rendering.pen_name.as_deref() != Some(FOUNTAIN_PEN) {
        return None;
    }
    if let Some(options) = options
        && let Some(profile) = &options.fountain_v17_rainbow_profile
    {
        let scale = options
            .fountain_v17_output_scale_profile
            .map(|profile| profile.pixels_per_page_unit);
        if scale.is_some_and(|scale| v17_inverse_scale(scale).is_none()) {
            return None;
        }
        let paint = crate::ink::prepare_stroke_for_context_with_fountain_v17_rainbow(
            stroke,
            InkRenderContext::CanonicalPage,
            &profile.palette_argb,
            profile.period,
            profile.initial_offset,
            scale,
        );
        return paint.fountain_v17_rgb.is_some().then_some(paint);
    }
    if rendering.advanced_settings.as_deref() != Some("18;0;100;")
        || rendering.tool_type_raw != 2
        || rendering.properties.fixed_width
        || !rendering.properties.stylus_channels
    {
        return None;
    }
    let scale = options.and_then(RenderOptions::fountain_v16_output_scale);
    let paint = prepare_v16_rainbow_ignored(stroke, theme, scale);
    (paint.support == InkSupport::Reconstructed
        && paint.dot_radii.is_some()
        && paint.fountain_v17_rgb.is_none())
    .then_some(paint)
}

fn prepare_v16_rainbow_ignored<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    output_scale: Option<f32>,
) -> PreparedStroke<'a> {
    let mut paint = if let Some(output_scale) = output_scale {
        crate::ink::prepare_stroke_for_context_with_fountain_v16_rainbow_ignored_output_scale(
            stroke,
            InkRenderContext::CanonicalPage,
            output_scale,
        )
    } else {
        crate::ink::prepare_stroke_for_context_with_fountain_v16_rainbow_ignored(
            stroke,
            InkRenderContext::CanonicalPage,
        )
    };
    apply_context_stroke_theme(stroke, theme, &mut paint);
    paint
}

pub(super) fn prepare_with_v16_scale<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    output_scale: f32,
) -> PreparedStroke<'a> {
    let mut paint = crate::ink::prepare_stroke_for_context_with_fountain_v16_output_scale(
        stroke,
        InkRenderContext::CanonicalPage,
        output_scale,
    );
    apply_context_stroke_theme(stroke, theme, &mut paint);
    paint
}

pub(super) fn apply_v14_scale(
    paint: &mut PreparedStroke<'_>,
    stroke: &Stroke,
    options: &RenderOptions,
) {
    if paint.profile == Some("FountainPen")
        && paint.dot_directions.is_some()
        && let Some(profile) = options.fountain_v14_output_scale_profile
        && valid_v14_scale(profile.pixels_per_page_unit)
    {
        crate::ink::apply_fountain_v14_output_scale(paint, stroke, profile.pixels_per_page_unit);
    }
}

// V17 uses a direct reciprocal. V16 measures the transformed basis first.
fn v17_inverse_scale(scale: f32) -> Option<f32> {
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let inverse = 1.0_f32 / scale;
    (inverse.is_finite() && inverse > 0.0).then_some(inverse)
}

pub(super) fn render(
    svg: &mut Scene,
    paint: &PreparedStroke<'_>,
    replay: bool,
    slice: Option<PageSlice>,
) -> bool {
    let culling_slice = slice.filter(|slice| slice.fountain_paint_culling_enabled());
    let Some(plan) = PaintPlan::prepare(paint, culling_slice.is_some()) else {
        return false;
    };
    if culling_slice.is_some_and(|slice| plan.outside(slice)) {
        return true;
    }
    plan.emit(svg, paint, replay);
    true
}

enum PaintPlan {
    V14(V14Plan),
    V16(V16Plan),
}

struct V14Plan {
    color: crate::Color,
    region: (f64, f64, f64, f64),
    stamps: Vec<V14Stamp>,
    y_bounds: Option<(f64, f64)>,
    output_scale: Option<f32>,
}

#[derive(Clone, Copy)]
struct V14Stamp {
    point: crate::Point,
    dx: f64,
    dy: f64,
    width_alpha: f32,
    radial_inner: Option<f32>,
}

struct V16Plan {
    color: crate::Color,
    stamps: Vec<V16Stamp>,
    y_bounds: Option<(f64, f64)>,
    inverse_scale: f32,
    native_quad_geometry: bool,
    #[cfg(feature = "pdf")]
    bounds: Option<crate::BoundingBox>,
}

impl PaintPlan {
    fn prepare(paint: &PreparedStroke<'_>, collect_bounds: bool) -> Option<Self> {
        if paint.profile == Some("FountainPen")
            && paint.dot_radii.is_some()
            && paint.dot_directions.is_none()
        {
            Some(Self::V16(V16Plan::prepare(paint)?))
        } else {
            Some(Self::V14(V14Plan::prepare(paint, collect_bounds)?))
        }
    }

    fn outside(&self, slice: PageSlice) -> bool {
        let bounds = match self {
            Self::V14(plan) => plan.y_bounds,
            Self::V16(plan) => plan.y_bounds,
        };
        let Some((min_y, max_y)) = bounds else {
            return false;
        };
        let slice_min = f64::from(slice.y());
        let slice_max = slice_min + f64::from(slice.height());
        max_y < slice_min || min_y > slice_max
    }

    fn emit(self, svg: &mut Scene, paint: &PreparedStroke<'_>, replay: bool) {
        match self {
            Self::V14(plan) => plan.emit(svg, paint, replay),
            Self::V16(plan) => plan.emit(svg, paint, replay),
        }
    }
}

impl V14Plan {
    fn prepare(paint: &PreparedStroke<'_>, collect_bounds: bool) -> Option<Self> {
        if let Some(scale) = paint.fountain_output_scale
            && valid_v14_scale(scale)
            && let Some(plan) = Self::prepare_scaled(paint, collect_bounds, scale)
        {
            return Some(plan);
        }
        Self::prepare_canonical(paint, collect_bounds)
    }

    fn prepare_canonical(paint: &PreparedStroke<'_>, collect_bounds: bool) -> Option<Self> {
        let (Some(directions), Some(radii), Some(bounds)) =
            (&paint.dot_directions, &paint.dot_radii, paint.bounds)
        else {
            return None;
        };
        let color = parse_rgb(&paint.color)?;
        let region = (
            bounds.x_min - 1.,
            bounds.y_min - 1.,
            bounds.x_max - bounds.x_min + 2.,
            bounds.y_max - bounds.y_min + 2.,
        );
        let mut stamps =
            Vec::with_capacity(paint.points.len().min(radii.len()).min(directions.len()));
        let mut y_bounds: Option<(f64, f64)> = None;
        let mut bounds_known = region.0.is_finite()
            && region.1.is_finite()
            && region.2.is_finite()
            && region.3.is_finite()
            && region.2 > 0.0
            && region.3 > 0.0;
        for ((point, radius), direction) in paint.points.iter().zip(radii).zip(directions) {
            let dx = direction.x * radius;
            let dy = direction.y * radius;
            stamps.push(V14Stamp {
                point: *point,
                dx,
                dy,
                width_alpha: 1.0,
                radial_inner: None,
            });
            // Full-page output does not need serialized-transform culling bounds.
            if !collect_bounds {
                continue;
            }
            let (Some(_tx), Some(ty)) = (
                svg_number(point.x, 4).and_then(f32_number),
                svg_number(point.y, 4).and_then(f32_number),
            ) else {
                bounds_known = false;
                continue;
            };
            let (Some(a), Some(b), Some(c), Some(d)) = (
                svg_number(dx, 7).and_then(f32_number),
                svg_number(dy, 7).and_then(f32_number),
                svg_number(-dy, 7).and_then(f32_number),
                svg_number(dx, 7).and_then(f32_number),
            ) else {
                bounds_known = false;
                continue;
            };
            let extent = next_up(a.hypot(c).max(b.hypot(d)));
            let low = next_down(next_down(ty) - extent);
            let high = next_up(next_up(ty) + extent);
            y_bounds = Some(match y_bounds {
                Some((min_y, max_y)) => (min_y.min(f64::from(low)), max_y.max(f64::from(high))),
                None => (f64::from(low), f64::from(high)),
            });
        }
        if !bounds_known {
            y_bounds = None;
        }
        Some(Self {
            color,
            region,
            stamps,
            y_bounds,
            output_scale: None,
        })
    }

    fn prepare_scaled(
        paint: &PreparedStroke<'_>,
        collect_bounds: bool,
        output_scale: f32,
    ) -> Option<Self> {
        const MAX_STAMPS: usize = 8_192;
        let (Some(directions), Some(radii), Some(bounds)) =
            (&paint.dot_directions, &paint.dot_radii, paint.bounds)
        else {
            return None;
        };
        let count = paint.points.len();
        if count == 0
            || count > MAX_STAMPS
            || radii.len() != count
            || directions.len() != count
            || !paint.opacity.is_finite()
            || !(0.0..=1.0).contains(&paint.opacity)
        {
            return None;
        }
        let color = parse_rgb(&paint.color)?;
        let inverse_scale = 1.0_f32 / output_scale;
        if !inverse_scale.is_finite() || inverse_scale <= 0.0 {
            return None;
        }
        let padding = 1.0_f64.max(f64::from(inverse_scale));
        let region = (
            bounds.x_min - padding,
            bounds.y_min - padding,
            bounds.x_max - bounds.x_min + padding * 2.0,
            bounds.y_max - bounds.y_min + padding * 2.0,
        );
        let mut stamps = Vec::with_capacity(count);
        let mut y_bounds: Option<(f64, f64)> = None;
        let mut bounds_known = region.0.is_finite()
            && region.1.is_finite()
            && region.2.is_finite()
            && region.3.is_finite()
            && region.2 > 0.0
            && region.3 > 0.0;
        for ((point, radius), direction) in paint.points.iter().zip(radii).zip(directions) {
            let [
                x,
                y,
                extent_x,
                extent_y,
                direction_x,
                direction_y,
                _transparency,
                radial_inner,
                width_alpha,
            ] = v14_native_addpoint_record(*point, *radius, *direction, output_scale)?;
            let dx = direction_x * extent_x;
            let dy = direction_y * extent_y;
            if !dx.is_finite() || !dy.is_finite() {
                return None;
            }
            let point = crate::Point {
                x: f64::from(x),
                y: f64::from(y),
            };
            stamps.push(V14Stamp {
                point,
                dx: f64::from(dx),
                dy: f64::from(dy),
                width_alpha,
                radial_inner: Some(radial_inner),
            });

            if !collect_bounds {
                continue;
            }
            let (Some(ty), Some(a), Some(b)) = (
                f32_number(f64::from(y)),
                f32_number(f64::from(dx)),
                f32_number(f64::from(dy)),
            ) else {
                bounds_known = false;
                continue;
            };
            let extent = next_up(a.hypot(b));
            let low = next_down(next_down(ty) - extent);
            let high = next_up(next_up(ty) + extent);
            y_bounds = Some(match y_bounds {
                Some((min_y, max_y)) => (min_y.min(f64::from(low)), max_y.max(f64::from(high))),
                None => (f64::from(low), f64::from(high)),
            });
        }
        if !bounds_known {
            y_bounds = None;
        }
        Some(Self {
            color,
            region,
            stamps,
            y_bounds,
            output_scale: Some(output_scale),
        })
    }

    fn emit(self, svg: &mut Scene, paint: &PreparedStroke<'_>, replay: bool) {
        let (x, y, width, height) = self.region;
        let gradient = svg.definition::<Gradient>();
        let filter = svg.definition::<Filter>();
        let ramp = LinearGradient::new(&gradient)
            .x1(-1)
            .x2(1)
            .y1(0)
            .y2(0)
            .add(Stop::new(0, ColorValue::gray(0.07)))
            .add(Stop::new(0.25, ColorValue::WHITE))
            .add(Stop::new(0.75, ColorValue::WHITE))
            .add(Stop::new(1, ColorValue::gray(0.07)));
        let matrix = ColorMatrix::color_with_red_as_alpha(self.color);
        let mut definitions = Definitions::new().add(ramp).add(
            SvgFilter::new(&filter)
                .region(x, y, width, height)
                .add(matrix),
        );
        let mut radial_masks = HashMap::<u32, Definition<Mask>>::new();
        if self.output_scale.is_some() {
            for stamp in &self.stamps {
                let Some(inner) = stamp.radial_inner else {
                    continue;
                };
                let key = inner.to_bits();
                if radial_masks.contains_key(&key) {
                    continue;
                }
                let radial = svg.definition::<Gradient>();
                let mask = svg.definition::<Mask>();
                let stop = (f64::from(inner) * 2.0).clamp(0.0, 1.0);
                let mut radial_gradient = RadialGradient::object_bounding_box(&radial)
                    .cx(0.5)
                    .cy(0.5)
                    .r(0.5)
                    .add(Stop::new(0.0, ColorValue::WHITE));
                if stop > 0.0 {
                    radial_gradient = radial_gradient.add(Stop::new(stop, ColorValue::WHITE));
                }
                radial_gradient = radial_gradient.add(Stop::new(1.0, ColorValue::BLACK));
                let mask_definition = SvgMask::luminance_object_bounding_box(&mask)
                    .x(-0.1)
                    .y(-0.1)
                    .width(1.2)
                    .height(1.2)
                    .add(
                        Rectangle::new()
                            .x(0.0)
                            .y(0.0)
                            .width(1.0)
                            .height(1.0)
                            .fill(Paint::Gradient(radial)),
                    );
                definitions = definitions.add(radial_gradient).add(mask_definition);
                radial_masks.insert(key, mask);
            }
        }
        svg.scope(definitions, |_| {});
        svg.scope(
            Group::new().filtered(&filter).opacity(paint.opacity),
            |svg| {
                svg.scope(Group::new().isolated(), |svg| {
                    svg.push(
                        Rectangle::new()
                            .x(x)
                            .y(y)
                            .width(width)
                            .height(height)
                            .fill(Paint::BLACK),
                    );
                    for (index, stamp) in self.stamps.iter().enumerate() {
                        let transform = Transform::matrix(
                            [
                                stamp.dx,
                                stamp.dy,
                                -stamp.dy,
                                stamp.dx,
                                stamp.point.x,
                                stamp.point.y,
                            ],
                            7,
                            4,
                        );
                        let mut circle = Circle::new().r(1).fill(Paint::Gradient(gradient));
                        if let Some(inner) = stamp.radial_inner {
                            let mask = radial_masks
                                .get(&inner.to_bits())
                                .expect("scaled V14 stamp has a radial mask");
                            circle = circle.masked(mask);
                        }
                        if self.output_scale.is_some() {
                            // Preserve GL_MAX after applying the per-stamp
                            // radial and width coverage. A transparent
                            // semitransparent source under SVG Lighten still
                            // source-over accumulates alpha at overlaps. Put
                            // each stamp on a bounded opaque-black local layer
                            // first, then lighten-composite that scalar field
                            // into the stroke's opaque-black accumulation.
                            let stamp_field = Group::new()
                                .isolated()
                                .transformed(transform)
                                .add(
                                    Rectangle::new()
                                        .x(-1.1)
                                        .y(-1.1)
                                        .width(2.2)
                                        .height(2.2)
                                        .fill(Paint::BLACK),
                                )
                                .add(
                                    Group::new()
                                        .opacity(f64::from(stamp.width_alpha))
                                        .add(circle),
                                );
                            svg.push(
                                Group::new()
                                    .blend(Blend::Lighten)
                                    .replay_part(replay.then_some(ReplayPart(index + 1)))
                                    .add(stamp_field),
                            );
                        } else {
                            svg.push(
                                Group::new()
                                    .blend(Blend::Lighten)
                                    .replay_part(replay.then_some(ReplayPart(index + 1)))
                                    .add(circle.transformed(transform)),
                            );
                        }
                    }
                });
            },
        );
    }
}

/// The nine-f32 RTV4::AddPoint record, in native field order. Keep arithmetic
/// in f32 and in the same sequence as the captured native constructor.
fn v14_native_addpoint_record(
    point: crate::Point,
    radius: f64,
    direction: crate::Point,
    output_scale: f32,
) -> Option<[f32; 9]> {
    crate::ink::fountain_v14::addpoint_record(point, radius, direction, output_scale)
}

fn valid_v14_scale(scale: f32) -> bool {
    if !scale.is_finite() || scale <= 0.0 || scale > 1_000_000.0 {
        return false;
    }
    let inverse = 1.0_f32 / scale;
    inverse.is_finite() && inverse > 0.0 && inverse <= 1_000_000.0
}

fn svg_number(value: f64, places: usize) -> Option<f64> {
    format!("{value:.places$}").parse().ok()
}

fn f32_number(value: f64) -> Option<f32> {
    let value = value as f32;
    value.is_finite().then_some(value)
}

fn next_up(value: f32) -> f32 {
    if value.is_nan() || value == f32::INFINITY {
        value
    } else if value == 0.0 {
        f32::from_bits(1)
    } else if value > 0.0 {
        f32::from_bits(value.to_bits() + 1)
    } else {
        f32::from_bits(value.to_bits() - 1)
    }
}

fn next_down(value: f32) -> f32 {
    -next_up(-value)
}

#[derive(Clone, Copy)]
struct V16Stamp {
    x: f32,
    y: f32,
    extent_x: f32,
    extent_y: f32,
    gradient_key: V16GradientKey,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct V16GradientKey {
    alpha: u32,
    inner: u32,
    rgb: Option<[u32; 3]>,
}

/// Validate the same stamp stream for replay and vector output. The debugger
/// needs only the sample cutoffs, so it can discard each stamp as it is checked.
struct V16Source<'a> {
    points: &'a [crate::Point],
    radii: &'a [f64],
    stamp_rgb: Option<&'a [[f32; 3]]>,
    color: crate::Color,
    inverse_scale: f32,
}

impl<'a> V16Source<'a> {
    fn new(paint: &'a PreparedStroke<'_>) -> Option<Self> {
        let radii = paint.dot_radii.as_deref()?;
        paint.bounds?;
        if radii.len() != paint.points.len()
            || radii.is_empty()
            || !paint.opacity.is_finite()
            || !(0.0..=1.0).contains(&paint.opacity)
        {
            return None;
        }
        let color = parse_rgb(&paint.color)?;
        let stamp_rgb = paint.fountain_v17_rgb.as_deref();
        let inverse_scale = match (paint.fountain_output_scale, stamp_rgb) {
            (None, _) => 1.0,
            (Some(scale), Some(_)) => v17_inverse_scale(scale)?,
            (Some(scale), None) => crate::ink::fountain_v16_inverse_scale(scale)?,
        };
        if stamp_rgb.is_some_and(|colors| {
            colors.len() != paint.points.len()
                || colors.iter().any(|rgb| {
                    rgb.iter()
                        .any(|value| !value.is_finite() || !(0.0..=1.0).contains(value))
                })
        }) {
            return None;
        }
        if stamp_rgb.is_some()
            && (radii.len() > 32_000
                || radii
                    .len()
                    .checked_mul(1024)
                    .and_then(|bytes| bytes.checked_add(4096))
                    .is_none_or(|bytes| bytes > 32 * 1024 * 1024))
        {
            return None;
        }

        Some(Self {
            points: &paint.points,
            radii,
            stamp_rgb,
            color,
            inverse_scale,
        })
    }

    fn stamps(&self) -> impl ExactSizeIterator<Item = Option<V16Stamp>> {
        self.points
            .iter()
            .zip(self.radii)
            .enumerate()
            .map(|(index, (point, radius))| {
                V16Stamp::prepare(
                    *point,
                    *radius as f32,
                    self.inverse_scale,
                    self.stamp_rgb.map(|colors| colors[index]),
                )
            })
    }
}

impl V16Stamp {
    fn prepare(
        point: crate::Point,
        radius: f32,
        inverse_scale: f32,
        rgb: Option<[f32; 3]>,
    ) -> Option<Self> {
        // RTV5::AddPoint float32 arithmetic at sx=sy=1, in native instruction
        // order: rx/ry, min and factor, width compensation, extents, then inner.
        // A gradient is shared only when both shader coverage parameters have
        // identical f32 bits.
        if !radius.is_finite() || radius <= 0. {
            return None;
        }
        let rx = radius / inverse_scale;
        let ry = radius / inverse_scale;
        let minimum = rx.min(ry);
        let factor = if minimum < 0.5 { 0.5 / minimum } else { 1.0 };
        let alpha = 1.0 / factor;
        let extent_device_x = rx * factor.max(1.0) + 0.5;
        let extent_device_y = ry * factor.max(1.0) + 0.5;
        let maximum = extent_device_x.max(extent_device_y);
        let inner = 0.5 * (maximum - 1.0) / maximum;
        let extent_x = extent_device_x * inverse_scale;
        let extent_y = extent_device_y * inverse_scale;
        let x = point.x as f32;
        let y = point.y as f32;
        if !x.is_finite()
            || !y.is_finite()
            || !extent_x.is_finite()
            || !extent_y.is_finite()
            || !inner.is_finite()
            || !alpha.is_finite()
            || !(0.0..=1.0).contains(&alpha)
            || extent_x <= 0.0
            || extent_y <= 0.0
            || !maximum.is_finite()
            || maximum < 1.0
        {
            return None;
        }
        let key = V16GradientKey {
            alpha: alpha.to_bits(),
            inner: inner.to_bits(),
            rgb: rgb.map(|color| color.map(f32::to_bits)),
        };
        Some(Self {
            x,
            y,
            extent_x,
            extent_y,
            gradient_key: key,
        })
    }
}

/// Prepare the V16 RTV5 source geometry used by both canonical SVG gradients
/// and the bounded retained-PDF full-coverage circle route.
impl V16Plan {
    fn prepare(paint: &PreparedStroke<'_>) -> Option<Self> {
        let source = V16Source::new(paint)?;
        let mut stamps = Vec::with_capacity(source.radii.len());
        let mut y_bounds: Option<(f64, f64)> = None;
        #[cfg(feature = "pdf")]
        let mut field_bounds: Option<crate::BoundingBox> = None;
        for stamp in source.stamps() {
            let stamp = stamp?;
            let V16Stamp { y, extent_y, .. } = stamp;
            y_bounds = Some(match y_bounds {
                Some((min_y, max_y)) => (
                    min_y.min(f64::from(next_down(y - extent_y))),
                    max_y.max(f64::from(next_up(y + extent_y))),
                ),
                None => (
                    f64::from(next_down(y - extent_y)),
                    f64::from(next_up(y + extent_y)),
                ),
            });
            #[cfg(feature = "pdf")]
            {
                let x_min = f64::from(stamp.x) - f64::from(stamp.extent_x);
                let x_max = f64::from(stamp.x) + f64::from(stamp.extent_x);
                let y_min = f64::from(y) - f64::from(extent_y);
                let y_max = f64::from(y) + f64::from(extent_y);
                let stamp_bounds = crate::BoundingBox {
                    x_min,
                    y_min,
                    x_max,
                    y_max,
                };
                field_bounds =
                    Some(field_bounds.map_or(stamp_bounds, |bounds| bounds.union(stamp_bounds)));
            }
            stamps.push(stamp);
        }

        Some(Self {
            color: source.color,
            stamps,
            y_bounds,
            inverse_scale: source.inverse_scale,
            native_quad_geometry: source.stamp_rgb.is_none(),
            #[cfg(feature = "pdf")]
            bounds: field_bounds,
        })
    }

    #[cfg(feature = "pdf")]
    fn radial_circle_records(&self) -> Option<Vec<[f32; 9]>> {
        if self.stamps.is_empty() || self.stamps.len() > 4096 {
            return None;
        }
        self.stamps
            .iter()
            .map(|stamp| {
                if stamp.extent_x.to_bits() != stamp.extent_y.to_bits() {
                    return None;
                }
                let coverage = f32::from_bits(stamp.gradient_key.alpha);
                if coverage != 1.0 || stamp.extent_x < self.inverse_scale {
                    return None;
                }
                let [red, green, blue] = match stamp.gradient_key.rgb {
                    Some(rgb) => rgb.map(f32::from_bits),
                    None => [
                        f32::from(self.color.r) / 255.0,
                        f32::from(self.color.g) / 255.0,
                        f32::from(self.color.b) / 255.0,
                    ],
                };
                let radius = stamp.extent_x - 0.5 * self.inverse_scale;
                if !radius.is_finite() || radius < 0.0 {
                    return None;
                }
                Some([stamp.x, stamp.y, radius, radius, 0.0, 1.0, red, green, blue])
            })
            .collect()
    }

    fn native_quad_geometry(&self, paint: &PreparedStroke<'_>, retained_pdf_scene: bool) -> bool {
        self.native_quad_geometry
            && paint.fountain_v17_rgb.is_none()
            && paint.opacity.is_finite()
            && (0.0..=1.0).contains(&paint.opacity)
            && (!retained_pdf_scene
                || (self.inverse_scale == 1.0
                    && self
                        .stamps
                        .iter()
                        .all(|stamp| f32::from_bits(stamp.gradient_key.alpha) == 1.0)))
    }

    fn emit(self, svg: &mut Scene, paint: &PreparedStroke<'_>, replay: bool) {
        // RTV5's static quad spans [-1, 1] and supplies radial coordinates
        // [0, 1]. The existing SVG gradient uses the same unit radial domain.
        // Keep partial-width circles in retained PDF scenes because PDF
        // gradient conversion preserves their legacy circle boundary better.
        let native_quad_geometry = self.native_quad_geometry(paint, svg.retains_native_paint());
        #[cfg(feature = "pdf")]
        let native_ink_id = if svg.retains_native_paint() {
            (paint.fountain_v17_rgb.is_some()
                || paint.opacity == 1.0
                || (self.inverse_scale == 1.0
                    && paint.opacity.is_finite()
                    && (0.0..=1.0).contains(&paint.opacity)))
            .then(|| self.radial_circle_records())
            .flatten()
            .zip(self.bounds)
            .and_then(|(records, bounds)| {
                svg.native_ink()
                    .register_radial_circles(&records, bounds, paint.opacity as f32)
                    .ok()
            })
        } else {
            None
        };
        let mut unique = Vec::<(V16GradientKey, Definition<Gradient>)>::new();
        let mut indices = HashMap::<V16GradientKey, usize>::new();
        for stamp in &self.stamps {
            let key = stamp.gradient_key;
            indices.entry(key).or_insert_with(|| {
                let index = unique.len();
                unique.push((key, svg.definition::<Gradient>()));
                index
            });
        }
        let mut definitions = Definitions::new();
        for (key, id) in &unique {
            let alpha = f32::from_bits(key.alpha);
            let inner = f32::from_bits(key.inner);
            let source_alpha = alpha * paint.opacity as f32;
            let color = if let Some(rgb) = key.rgb {
                ColorValue::rgb_components(
                    f64::from(f32::from_bits(rgb[0])),
                    f64::from(f32::from_bits(rgb[1])),
                    f64::from(f32::from_bits(rgb[2])),
                )
                .expect("prepared Fountain rainbow RGB is finite and normalized")
            } else {
                ColorValue::Rgb(self.color)
            };
            let mut gradient = RadialGradient::new(id)
                .cx(0)
                .cy(0)
                .r(1)
                .add(Stop::new(0, color).opacity(source_alpha));
            if inner > 0. {
                gradient = gradient.add(Stop::new(inner + inner, color).opacity(source_alpha));
            }
            definitions = definitions.add(gradient.add(Stop::new(1, color).opacity(0)));
        }
        svg.scope(definitions, |_| {});
        let outer = Group::new();
        #[cfg(feature = "pdf")]
        let outer = match native_ink_id {
            Some(id) => outer.native_ink_id(id),
            None => outer,
        };
        svg.scope(outer, |svg| {
            for (index, stamp) in self.stamps.iter().enumerate() {
                let Some(&gradient_index) = indices.get(&stamp.gradient_key) else {
                    continue;
                };
                let Some((_, gradient)) = unique.get(gradient_index) else {
                    continue;
                };
                let transform = Transform::matrix_unrounded([
                    stamp.extent_x as f64,
                    0.,
                    0.,
                    stamp.extent_y as f64,
                    stamp.x as f64,
                    stamp.y as f64,
                ]);
                let stamp = Group::new()
                    .replay_part(replay.then_some(ReplayPart(index + 1)))
                    .transformed(transform);
                if native_quad_geometry {
                    let quad = Rectangle::new()
                        .x(-1)
                        .y(-1)
                        .width(2)
                        .height(2)
                        .fill(Paint::Gradient(*gradient));
                    // RTV5's single-sampled quad supplies no edge coverage:
                    // its fragment shader owns the radial antialiasing field.
                    // SVG shape antialiasing would multiply that field again
                    // near a small quad's boundary. Keep retained PDF paint on
                    // its existing representation and sampling path.
                    let quad = if svg.retains_native_paint() {
                        quad
                    } else {
                        quad.crisp_edges()
                    };
                    svg.push(stamp.add(quad));
                } else {
                    svg.push(stamp.add(Circle::new().r(1).fill(Paint::Gradient(*gradient))));
                }
            }
        });
    }
}

fn parse_rgb(value: &str) -> Option<crate::Color> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    Some(crate::Color {
        r: u8::from_str_radix(&hex[0..2], 16).ok()?,
        g: u8::from_str_radix(&hex[2..4], 16).ok()?,
        b: u8::from_str_radix(&hex[4..6], 16).ok()?,
    })
}

#[cfg(all(test, feature = "serde"))]
pub(in crate::render) fn test_stroke() -> Stroke {
    const WIDTH: f32 = 9.1168;
    crate::Stroke {
        bbox: crate::BoundingBox::default(),
        rendering: Some(crate::StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.FountainPen".into()),
            advanced_settings: Some("14;".into()),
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
                advanced_pen_setting_id: Some(1),
                pen_name_id: Some(0),
                pen_size: Some(WIDTH),
                fixed_width: Some(WIDTH),
                particle_density: Some(1),
                initial_tolerance: Some(1.5896933),
                ..Default::default()
            },
        }),
        points: Vec::new(),
        pressures: Vec::new(),
        timestamps: Vec::new(),
        tilts: Vec::new(),
        orientations: Vec::new(),
        color: None,
        pen_width: WIDTH,
    }
}

#[cfg(all(test, feature = "serde"))]
mod tests;

#[cfg(all(test, feature = "serde", feature = "pdf"))]
mod v17_tests;

#[cfg(all(test, feature = "serde", feature = "pdf"))]
fn inspect_retained_pdf(retained: &crate::render::RenderedScene) -> (Vec<u8>, usize, usize) {
    let bytes =
        crate::pdf::render_native_scene_pdf_for_test(retained, &crate::PdfOptions::default())
            .expect("retained Fountain scene exports to PDF");
    let pdf = lopdf::Document::load_mem(&bytes).expect("exported Fountain PDF parses");
    assert_eq!(pdf.get_pages().len(), 1);
    let mut images = 0;
    let mut shadings = 0;

    for object in pdf.objects.values() {
        match object {
            lopdf::Object::Stream(stream) => {
                images += usize::from(
                    stream
                        .dict
                        .get(b"Subtype")
                        .and_then(lopdf::Object::as_name)
                        .ok()
                        == Some(b"Image".as_slice()),
                );
            }
            lopdf::Object::Dictionary(dict) => {
                shadings += usize::from(
                    dict.get(b"ShadingType")
                        .and_then(lopdf::Object::as_i64)
                        .ok()
                        == Some(3),
                );
            }
            _ => {}
        }
    }
    (bytes, images, shadings)
}

#[cfg(all(test, feature = "serde"))]
mod export_tests;
