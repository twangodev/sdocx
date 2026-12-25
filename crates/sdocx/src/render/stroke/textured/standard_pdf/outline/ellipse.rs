use tiny_skia::{Path, PathBuilder, PathSegment, Point};

const MAX_SUBDIVISIONS: u8 = 5;
const MIN_ARC_COSINE: f32 = f32::from_bits(0x3f4e_9e8d);
const MIN_SMOOTH_JOIN_COSINE: f32 = 1. - 1. / 4096.;
const CUSP_COSINE: f32 = f32::from_bits(0xbf7f_fe00);
const MAX_CLOSING_CHORD_RATIO: f32 = 0.001;
const MIN_LENGTH_SQUARED: f32 = 1. / (4096. * 4096.);

pub(super) fn stroke(path: &Path, width: f32) -> Option<Path> {
    let bounds = path.bounds();
    if width >= bounds.width().min(bounds.height()) {
        return None;
    }
    let mut segments = path.segments();
    let PathSegment::MoveTo(first) = segments.next()? else {
        return None;
    };
    let mut outline = OffsetContours::new(width * 0.5);
    let mut start = first;
    let mut first_normal = None;
    let mut previous_normal = None;
    for segment in segments {
        match segment {
            PathSegment::QuadTo(control, end) => {
                let normal = unit_normal(control - start)?;
                if previous_normal.is_some_and(|prev| !smooth_join(prev, normal)) {
                    return None;
                }
                first_normal.get_or_insert(normal);
                let curve = Quadratic {
                    start,
                    control,
                    end,
                };
                previous_normal = Some(outline.append(curve, normal)?);
                start = end;
            }
            PathSegment::Close => {
                let max_gap = bounds.width().max(bounds.height()) * MAX_CLOSING_CHORD_RATIO;
                let gap = first - start;
                let (incoming, outgoing) = (previous_normal?, first_normal?);
                if gap.length() > max_gap || !smooth_join(incoming, outgoing) {
                    return None;
                }
                let closing_normal = unit_normal(gap);
                if let Some(seam) = closing_normal
                    && (!smooth_join(incoming, seam) || !smooth_join(seam, outgoing))
                {
                    return None;
                }
                return outline.finish(first, closing_normal);
            }
            _ => return None,
        }
    }
    None
}

fn smooth_join(incoming: Point, outgoing: Point) -> bool {
    dot(incoming, outgoing) >= MIN_SMOOTH_JOIN_COSINE
}

#[derive(Clone, Copy)]
struct Quadratic {
    start: Point,
    control: Point,
    end: Point,
}

impl Quadratic {
    fn parameter_at_maximum_curvature(self) -> Option<f32> {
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

    fn append(&mut self, curve: Quadratic, start_normal: Point) -> Option<Point> {
        if let Some(t) = curve.parameter_at_maximum_curvature() {
            if dot(start_normal, unit_normal(curve.end - curve.control)?) <= CUSP_COSINE {
                return None;
            }
            let [a, b] = curve.split(|p, q| {
                Point::from_xy((q.x - p.x).mul_add(t, p.x), (q.y - p.y).mul_add(t, p.y))
            });
            let middle_normal = self.offset(a, start_normal, MAX_SUBDIVISIONS)?;
            self.offset(b, middle_normal, MAX_SUBDIVISIONS)
        } else {
            self.offset(curve, start_normal, MAX_SUBDIVISIONS)
        }
    }

    fn offset(&mut self, curve: Quadratic, start_normal: Point, remaining: u8) -> Option<Point> {
        let end_normal = unit_normal(curve.end - curve.control)?;
        let cosine = dot(start_normal, end_normal);
        if remaining > 0 && cosine <= MIN_ARC_COSINE {
            let [a, b] = curve.split(|p, q| scaled(p + q, 0.5));
            let middle_normal = self.offset(a, start_normal, remaining - 1)?;
            return self.offset(b, middle_normal, remaining - 1);
        }

        let chord = curve.end - curve.start;
        let perpendicular = Point::from_xy(chord.y, -chord.x);
        let length_squared = dot(perpendicular, perpendicular);
        if length_squared <= MIN_LENGTH_SQUARED || cosine <= -1. {
            return None;
        }
        let control_distance = self.radius / ((1. + cosine) * 0.5).sqrt();
        let control_offset = scaled(perpendicular, control_distance / length_squared.sqrt());
        let end_offset = scaled(end_normal, self.radius);
        let inner_start = match self.inner.last() {
            Some(previous) => previous.end,
            None => {
                let start_offset = scaled(start_normal, self.radius);
                let start = curve.start + start_offset;
                self.outer.move_to(start.x, start.y);
                curve.start - start_offset
            }
        };
        let control = curve.control + control_offset;
        let end = curve.end + end_offset;
        self.outer.quad_to(control.x, control.y, end.x, end.y);
        self.inner.push(Quadratic {
            start: inner_start,
            control: curve.control - control_offset,
            end: curve.end - end_offset,
        });
        Some(end_normal)
    }

    fn finish(mut self, first: Point, closing_normal: Option<Point>) -> Option<Path> {
        let inner_end = self.inner.last()?.end;
        if let Some(normal) = closing_normal {
            let offset = scaled(normal, self.radius);
            let outside = first + offset;
            let inside = first - offset;
            self.outer.line_to(outside.x, outside.y);
            self.outer.close();
            self.outer.move_to(inside.x, inside.y);
            self.outer.line_to(inner_end.x, inner_end.y);
        } else {
            self.outer.close();
            self.outer.move_to(inner_end.x, inner_end.y);
        }
        for quad in self.inner.into_iter().rev() {
            self.outer
                .quad_to(quad.control.x, quad.control.y, quad.start.x, quad.start.y);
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
