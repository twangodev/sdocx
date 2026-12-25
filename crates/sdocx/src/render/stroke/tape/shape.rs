use crate::ink::tapepen;
use crate::render::vector::{Data, ReplayPath};
use crate::{BoundingBox, Point, Stroke};

const MAX_POINTS: usize = 16_384;

pub(super) struct Strip<'a> {
    points: &'a [Point],
    radii: [f32; 2],
    tolerance: f32,
    pub(super) shadow_offset: [f64; 2],
    pub(super) bounds: BoundingBox,
}

impl<'a> Strip<'a> {
    pub(super) fn new(stroke: &'a Stroke, tolerance: f32) -> Option<Self> {
        if !tolerance.is_finite()
            || tolerance < 0.
            || !(2..=MAX_POINTS).contains(&stroke.points.len())
            || !(8.0..=800.0).contains(&stroke.pen_width)
        {
            return None;
        }
        let points = stroke.points.as_slice();
        if !points.iter().all(|p| p.x.abs() <= 1e6 && p.y.abs() <= 1e6) {
            return None;
        }
        let (&last, moves) = points.split_last()?;
        let mut rect = BoundingBox {
            x_min: last.x,
            y_min: last.y,
            x_max: last.x,
            y_max: last.y,
        };
        if !tapepen::only_terminal_stamp(points, tolerance) {
            for p in moves {
                rect.x_min = rect.x_min.min(p.x);
                rect.y_min = rect.y_min.min(p.y);
                rect.x_max = rect.x_max.max(p.x);
                rect.y_max = rect.y_max.max(p.y);
            }
        }

        let rx = stroke.pen_width / 8.;
        let ry = stroke.pen_width / 2.;
        let shadow_offset = [f64::from(rx * 0.18), f64::from(ry * 0.05)];
        let edge = (1. - tapepen::aa_width(stroke.pen_width) * 0.5).sqrt();
        Some(Self {
            points,
            radii: [rx * edge, ry * edge],
            tolerance,
            shadow_offset,
            bounds: BoundingBox {
                x_min: rect.x_min - f64::from(rx),
                y_min: rect.y_min - f64::from(ry),
                x_max: rect.x_max + f64::from(rx) + shadow_offset[0],
                y_max: rect.y_max + f64::from(ry) + shadow_offset[1],
            },
        })
    }

    pub(super) fn origin(&self) -> Point {
        self.points[0]
    }

    pub(super) fn path(&self, replay: bool, limit: usize) -> Option<(ReplayPath, usize)> {
        let stamps = tapepen::sample(self.points, self.tolerance, limit)?;
        let mut path = ReplayPath::default();
        let [rx, ry] = self.radii;
        let mut start = 0;
        for end in stamps.sample_ends {
            let mut part = Data::new();
            for &[x, y] in &stamps.centers[start..end] {
                part = part
                    .move_to((x - rx, y))
                    .elliptical_arc_by((rx, ry, 0., false, true, 2. * rx, 0.))
                    .elliptical_arc_by((rx, ry, 0., false, true, -2. * rx, 0.))
                    .close();
            }
            if replay || end != start {
                path.push(part, replay);
            }
            start = end;
        }
        Some((path, stamps.centers.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ink::test_strokes::saved_pen;
    use crate::render::vector::{Scene, Svg};

    #[test]
    fn vertical_nib_preserves_repeated_and_short_sample_cutoffs() {
        let mut stroke = saved_pen(0);
        stroke.pen_width = 54.;
        stroke.points = [(10., 20.), (10., 20.), (11., 20.), (50., 60.), (49., 60.)]
            .map(|(x, y)| Point { x, y })
            .into();
        let strip = Strip::new(&stroke, 2.).unwrap();
        assert_eq!(strip.bounds.x_min, 3.25);
        assert_eq!(strip.bounds.y_min, -7.);
        assert!((strip.bounds.x_max - 57.965).abs() < 1e-6);
        assert!((strip.bounds.y_max - 88.35).abs() < 1e-6);
        assert!(strip.path(false, 111).is_none());
        let (path, count) = strip.path(true, 112).unwrap();
        assert_eq!(count, 112);
        let mut scene = Scene::new(Svg::new());
        scene.push(path.finish());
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
        assert_eq!(data[..lengths[3]].matches('M').count(), 56);
        assert_eq!(data.matches('M').count(), 112);
        assert_eq!(lengths[4], data.len());
    }

    #[test]
    fn an_entirely_filtered_loop_and_a_tap_keep_the_terminal_nib() {
        let mut stroke = saved_pen(0);
        stroke.pen_width = 54.;
        let origin = stroke.points[0];
        for points in [
            vec![origin, origin],
            vec![origin, Point { x: 11., y: 20. }, origin],
        ] {
            stroke.points = points;
            let strip = Strip::new(&stroke, 2.).unwrap();
            assert_eq!(strip.path(false, 1).unwrap().1, 1);
        }
    }

    #[test]
    fn invalid_geometry_falls_back_before_paint() {
        let mut stroke = saved_pen(0);
        stroke.pen_width = 54.;
        assert!(Strip::new(&stroke, -1.).is_none());
        stroke.points[0].x = f64::NAN;
        assert!(Strip::new(&stroke, 0.).is_none());
        stroke.points[0].x = 10.;
        stroke.points[1].x = f64::NAN;
        assert!(Strip::new(&stroke, 0.).is_none());
        stroke.points.resize(MAX_POINTS + 1, Point { x: 0., y: 0. });
        assert!(Strip::new(&stroke, 0.).is_none());
    }
}
