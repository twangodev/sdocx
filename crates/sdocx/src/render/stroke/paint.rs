//! Shared stroke presentation and fallback vector painting.

use super::{fountain, oblique};
use crate::ink::stroke_source_color;
use crate::render::vector::{
    self, Circle, Data, Group, Line, LineCap, LineJoin, Paint, ReplayPart, ReplayPath, Scene,
    Styled, Transform, coordinate, decimal,
};
use crate::render::{PageSlice, RenderOptions, RenderTheme};
use crate::{Color, Stroke};

pub(super) fn render_page_stroke_paint(
    svg: &mut Scene,
    paint: &crate::PreparedStroke<'_>,
    replay_index: Option<usize>,
    slice: Option<PageSlice>,
) {
    svg.with_replay_stroke(replay_index, |svg, replay| {
        render_prepared_stroke(svg, paint, replay, slice);
    });
}

pub(super) fn prepare_page_stroke<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    options: &RenderOptions,
) -> crate::PreparedStroke<'a> {
    match options.fountain_v16_output_scale() {
        Some(scale) => fountain::prepare_with_v16_scale(stroke, theme, scale),
        None => prepare_context_stroke_with_theme(stroke, theme),
    }
}

pub(super) fn prepare_context_stroke_with_theme<'a>(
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

pub(super) fn apply_context_stroke_theme(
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

fn render_prepared_stroke(
    svg: &mut Scene,
    paint: &crate::PreparedStroke<'_>,
    replay: bool,
    slice: Option<PageSlice>,
) {
    render_prepared_stroke_with_fallback(svg, paint, replay, slice, || None);
}

pub(super) fn render_prepared_stroke_with_fallback<'a>(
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
                    if !disk_visible(svg, point, radius) {
                        continue;
                    }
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
            if !disk_visible(svg, p, *r) {
                continue;
            }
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
        if path.is_empty() {
            return;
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

fn disk_visible(svg: &Scene, point: &crate::Point, radius: f64) -> bool {
    // SVG and replay expose the full stamp sequence, including off-page samples.
    !svg.retains_native_paint()
        || svg.intersects_page(crate::BoundingBox {
            x_min: point.x - radius,
            y_min: point.y - radius,
            x_max: point.x + radius,
            y_max: point.y + radius,
        })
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

#[cfg(test)]
mod tests;
