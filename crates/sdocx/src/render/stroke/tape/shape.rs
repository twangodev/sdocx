//! Approximate the union of TapePen's upright nib stamps with one swept
//! ellipse per segment. Crossing segments keep the nib aligned to the page.

use crate::render::vector::{Data, ReplayPath};
use crate::{BoundingBox, Point, Stroke};

const MAX_POINTS: usize = 16_384;

fn radii(stroke: &Stroke) -> (f64, f64) {
    // The captured nib is four times taller than it is wide. Inset the
    // nominal axes by half a page pixel to approximate the coverage fringe.
    let size = f64::from(stroke.pen_width);
    (size / 8. - 0.5, size / 2. - 0.5)
}

/// Include the full endpoint ellipses and any samples removed by tolerance.
pub(super) fn bounds(stroke: &Stroke) -> Option<BoundingBox> {
    if !(2..=MAX_POINTS).contains(&stroke.points.len())
        || !(8.0..=800.0).contains(&stroke.pen_width)
    {
        return None;
    }
    let first = stroke.points[0];
    let mut rect = BoundingBox {
        x_min: first.x,
        y_min: first.y,
        x_max: first.x,
        y_max: first.y,
    };
    for p in &stroke.points {
        if !(p.x.abs() <= 1e6 && p.y.abs() <= 1e6) {
            return None;
        }
        rect.x_min = rect.x_min.min(p.x);
        rect.y_min = rect.y_min.min(p.y);
        rect.x_max = rect.x_max.max(p.x);
        rect.y_max = rect.y_max.max(p.y);
    }
    if rect.x_min == rect.x_max && rect.y_min == rect.y_max {
        return None;
    }
    let (rx, ry) = radii(stroke);
    Some(BoundingBox {
        x_min: rect.x_min - rx,
        y_min: rect.y_min - ry,
        x_max: rect.x_max + rx,
        y_max: rect.y_max + ry,
    })
}

fn segment(a: Point, b: Point, rx: f64, ry: f64) -> Data {
    // Find the tangent points in unit-circle coordinates and stretch them
    // back to the page. Consistent winding makes nonzero fill a union even
    // when the tape reverses or crosses its own path.
    let u = (b.x - a.x) / rx;
    let v = (b.y - a.y) / ry;
    let len = u.hypot(v);
    let nx = rx * v / len;
    let ny = -ry * u / len;
    let arc = |sign: f64| {
        (
            rx as f32,
            ry as f32,
            0.,
            false,
            true,
            (sign * nx) as f32,
            (sign * ny) as f32,
        )
    };
    Data::new()
        .move_to((a.x + nx, a.y + ny))
        .line_to((b.x + nx, b.y + ny))
        .elliptical_arc_by(arc(-2.))
        .line_to((a.x - nx, a.y - ny))
        .elliptical_arc_by(arc(2.))
        .close()
}

pub(super) fn path(stroke: &Stroke, replay: bool) -> Option<ReplayPath> {
    bounds(stroke)?;
    let (rx, ry) = radii(stroke);
    let tolerance = f64::from(
        stroke
            .rendering
            .as_ref()?
            .style
            .initial_tolerance
            .unwrap_or(0.),
    );
    if !tolerance.is_finite() || tolerance < 0. {
        return None;
    }
    let mut path = ReplayPath::default();
    let mut previous = stroke.points[0];
    for (index, &current) in stroke.points.iter().enumerate() {
        let distance = (current.x - previous.x).hypot(current.y - previous.y);
        if distance > f64::EPSILON && (distance >= tolerance || index + 1 == stroke.points.len()) {
            path.push(segment(previous, current, rx, ry), replay);
            previous = current;
        } else if replay {
            // Keep one reveal cutoff per stored sample, including repeats.
            path.push(Data::new(), true);
        }
    }
    (!path.is_empty()).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::vector::{Scene, Svg};

    #[test]
    fn vertical_nib_preserves_repeated_and_short_sample_cutoffs() {
        let mut stroke = crate::render::stroke::saved_pen(0);
        stroke.pen_width = 54.;
        stroke.rendering.as_mut().unwrap().style.initial_tolerance = Some(2.);
        stroke.points = [(10., 20.), (10., 20.), (11., 20.), (50., 60.), (49., 60.)]
            .map(|(x, y)| Point { x, y })
            .into();
        assert_eq!(
            bounds(&stroke).unwrap(),
            BoundingBox {
                x_min: 3.75,
                y_min: -6.5,
                x_max: 56.25,
                y_max: 86.5
            }
        );
        let mut scene = Scene::new(Svg::new());
        scene.push(path(&stroke, true).unwrap().finish());
        let svg = scene.finish();
        let tree = roxmltree::Document::parse(&svg).unwrap();
        let clip = tree.descendants().find(|n| n.has_tag_name("path")).unwrap();
        let data = clip.attribute("d").unwrap();
        let lengths: Vec<usize> = clip
            .attribute("data-replay-lengths")
            .unwrap()
            .split(',')
            .map(|n| n.parse().unwrap())
            .collect();
        assert_eq!(&lengths[..3], &[0, 0, 0]);
        assert_eq!(lengths.len(), 5);
        assert!(lengths[3] > 0 && lengths[3] < data.len());
        assert_eq!(lengths[4], data.len());
    }

    #[test]
    fn invalid_geometry_falls_back_before_paint() {
        let mut stroke = crate::render::stroke::saved_pen(0);
        stroke.pen_width = 54.;
        stroke.points[1] = stroke.points[0];
        assert!(path(&stroke, true).is_none());
        stroke.points[1].x = f64::NAN;
        assert!(bounds(&stroke).is_none());
        stroke.points.resize(MAX_POINTS + 1, Point { x: 0., y: 0. });
        assert!(bounds(&stroke).is_none());
    }
}
