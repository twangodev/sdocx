use krilla::geom::PathBuilder;
use krilla::surface::Surface;
use tiny_skia::{PathSegment, Point};
use usvg::{Fill, PaintOrder, Stroke};

use super::ProcessContext;
use super::util::{convert_fill, convert_stroke};

/// Render a path into a surface.
pub(super) fn render(
    path: &usvg::Path,
    surface: &mut Surface,
    process_context: &mut ProcessContext,
) {
    if !path.is_visible() {
        return;
    }

    match path.paint_order() {
        PaintOrder::FillAndStroke => {
            draw_path(path, path.fill(), path.stroke(), surface, process_context);
        }
        PaintOrder::StrokeAndFill => {
            draw_path(path, None, path.stroke(), surface, process_context);
            draw_path(path, path.fill(), None, surface, process_context);
        }
    }
}

/// Render a filled and/or stroked path into a surface.
pub(super) fn draw_path(
    path: &usvg::Path,
    fill: Option<&Fill>,
    stroke: Option<&Stroke>,
    surface: &mut Surface,
    process_context: &mut ProcessContext,
) {
    if process_context.error.is_some() {
        return;
    }
    let fill = fill.map(|f| {
        convert_fill(
            f,
            surface.stream_builder(),
            process_context,
            usvg::Transform::identity(),
        )
    });

    let stroke = stroke.map(|s| {
        convert_stroke(
            s,
            surface.stream_builder(),
            process_context,
            usvg::Transform::identity(),
        )
    });

    // Otherwise krilla will fill with black by default.
    if process_context.error.is_none() && (fill.is_some() || stroke.is_some()) {
        surface.set_fill(fill);
        surface.set_stroke(stroke);

        let mut builder = PathBuilder::new();
        append_path(&mut builder, path, std::convert::identity);
        surface.draw_path(&builder.finish().unwrap());
    }
}

/// Append each SVG contour to a PDF path in the caller's coordinate space.
pub(super) fn append_path(
    builder: &mut PathBuilder,
    path: &usvg::Path,
    map_point: impl Fn(Point) -> Point,
) {
    for segment in path.data().segments() {
        match segment {
            PathSegment::MoveTo(p) => {
                let p = map_point(p);
                builder.move_to(p.x, p.y);
            }
            PathSegment::LineTo(p) => {
                let p = map_point(p);
                builder.line_to(p.x, p.y);
            }
            PathSegment::QuadTo(control, end) => {
                let [control, end] = [control, end].map(&map_point);
                builder.quad_to(control.x, control.y, end.x, end.y);
            }
            PathSegment::CubicTo(first, second, end) => {
                let [first, second, end] = [first, second, end].map(&map_point);
                builder.cubic_to(first.x, first.y, second.x, second.y, end.x, end.y);
            }
            PathSegment::Close => builder.close(),
        }
    }
}
