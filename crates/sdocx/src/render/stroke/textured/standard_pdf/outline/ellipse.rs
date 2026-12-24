use tiny_skia::{Path, PathBuilder, Point};

const MAX_SUBDIVISIONS: u8 = 5;
const MIN_ARC_COSINE: f32 = f32::from_bits(0x3f4e_9e8d);
const MIN_SMOOTH_JOIN_COSINE: f32 = 1. - 1. / 4096.;
const MIN_LENGTH_SQUARED: f32 = 1. / (4096. * 4096.);

pub(super) fn stroke(path: &Path, width: f32) -> Option<Path> {
    let bounds = path.bounds();
    if width >= bounds.width().min(bounds.height()) {
        return None;
    }
    let (&first, points) = path.points().split_first()?;
    let mut outline = OffsetContours::new(width * 0.5);
    let mut start = first;
    let mut previous_normal = None;
    for &[control, end] in points.as_chunks::<2>().0 {
        let normal = unit_normal(control - start)?;
        if previous_normal.is_some_and(|previous| dot(previous, normal) < MIN_SMOOTH_JOIN_COSINE) {
            return None;
        }
        let curve = Quadratic {
            start,
            control,
            end,
        };
        previous_normal = Some(outline.append(curve, normal)?);
        start = end;
    }
    let max_gap = bounds.width().max(bounds.height()) * 0.001;
    if start.distance(first) > max_gap
        || dot(previous_normal?, unit_normal(points[0] - first)?) < MIN_SMOOTH_JOIN_COSINE
    {
        return None;
    }
    outline.finish()
}

#[derive(Clone, Copy)]
struct Quadratic {
    start: Point,
    control: Point,
    end: Point,
}

impl Quadratic {
    fn maximum_curvature(self) -> Option<f32> {
        let initial = self.control - self.start;
        let change = self.start - self.control - self.control + self.end;
        let t = -dot(initial, change) / dot(change, change);
        (t > 0. && t < 1.).then_some(t)
    }

    fn split(self, between: impl Fn(Point, Point) -> Point) -> [Self; 2] {
        let a = between(self.start, self.control);
        let b = between(self.control, self.end);
        let middle = between(a, b);
        [
            Self {
                start: self.start,
                control: a,
                end: middle,
            },
            Self {
                start: middle,
                control: b,
                end: self.end,
            },
        ]
    }
}

struct OffsetContours {
    radius: f32,
    outer: PathBuilder,
    inner: Vec<Quadratic>,
}

impl OffsetContours {
    fn new(radius: f32) -> Self {
        Self {
            radius,
            outer: PathBuilder::new(),
            inner: Vec::new(),
        }
    }

    fn append(&mut self, curve: Quadratic, normal: Point) -> Option<Point> {
        if let Some(t) = curve.maximum_curvature() {
            let [a, b] = curve.split(|p, q| {
                Point::from_xy((q.x - p.x).mul_add(t, p.x), (q.y - p.y).mul_add(t, p.y))
            });
            let middle = self.offset(a, normal, MAX_SUBDIVISIONS)?;
            self.offset(b, middle, MAX_SUBDIVISIONS)
        } else {
            self.offset(curve, normal, MAX_SUBDIVISIONS)
        }
    }

    fn offset(&mut self, curve: Quadratic, normal: Point, remaining: u8) -> Option<Point> {
        let end_normal = unit_normal(curve.end - curve.control)?;
        let cosine = dot(normal, end_normal);
        if remaining > 0 && cosine <= MIN_ARC_COSINE {
            let [a, b] = curve.split(|p, q| scaled(p + q, 0.5));
            let middle = self.offset(a, normal, remaining - 1)?;
            return self.offset(b, middle, remaining - 1);
        }

        let chord = curve.end - curve.start;
        let perpendicular = Point::from_xy(chord.y, -chord.x);
        let length_squared = dot(perpendicular, perpendicular);
        if length_squared <= MIN_LENGTH_SQUARED || cosine <= -1. {
            return None;
        }
        let control_distance = self.radius / ((1. + cosine) * 0.5).sqrt();
        let control_offset = scaled(perpendicular, control_distance / length_squared.sqrt());
        let start_offset = scaled(normal, self.radius);
        let end_offset = scaled(end_normal, self.radius);
        if self.outer.is_empty() {
            let start = curve.start + start_offset;
            self.outer.move_to(start.x, start.y);
        }
        let control = curve.control + control_offset;
        let end = curve.end + end_offset;
        self.outer.quad_to(control.x, control.y, end.x, end.y);
        self.inner.push(Quadratic {
            start: curve.end - end_offset,
            control: curve.control - control_offset,
            end: curve.start - start_offset,
        });
        Some(end_normal)
    }

    fn finish(mut self) -> Option<Path> {
        self.outer.close();
        let start = self.inner.last()?.start;
        self.outer.move_to(start.x, start.y);
        for quad in self.inner.into_iter().rev() {
            self.outer
                .quad_to(quad.control.x, quad.control.y, quad.end.x, quad.end.y);
        }
        self.outer.close();
        self.outer.finish()
    }
}

fn dot(a: Point, b: Point) -> f32 {
    a.x.mul_add(b.x, a.y * b.y)
}

fn scaled(mut vector: Point, factor: f32) -> Point {
    vector.scale(factor);
    vector
}

fn unit_normal(vector: Point) -> Option<Point> {
    let length_squared = dot(vector, vector);
    (length_squared > MIN_LENGTH_SQUARED).then(|| {
        scaled(
            Point::from_xy(vector.y, -vector.x),
            length_squared.sqrt().recip(),
        )
    })
}
