//! Shared float32 points and SmPath curve measurement.
//!
//! `SmPath::helper_compute_quad_segs` uses a 15-bit parameter and a 0.5-unit
//! midpoint deviation threshold. Length is the sum of subdivision chords.
//! `getPosTan` evaluates the original quadratic at the interpolated parameter.
//! Its parameter scale is the stored float `0x380000fd`, not `1.0 / 32767.0`.
use crate::Point;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct P {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

impl P {
    pub(super) fn mid(self, b: Self) -> Self {
        Self {
            x: (self.x + b.x) * 0.5,
            y: (self.y + b.y) * 0.5,
        }
    }

    pub(super) fn sub(self, b: Self) -> Self {
        Self {
            x: self.x - b.x,
            y: self.y - b.y,
        }
    }

    pub(super) fn dot(self, b: Self) -> f32 {
        self.x.mul_add(b.x, self.y * b.y)
    }

    pub(super) fn len(self) -> f32 {
        self.dot(self).sqrt()
    }

    pub(super) fn lerp(self, b: Self, t: f32) -> Self {
        Self {
            x: (b.x - self.x).mul_add(t, self.x),
            y: (b.y - self.y).mul_add(t, self.y),
        }
    }
}

impl From<Point> for P {
    fn from(p: Point) -> Self {
        Self {
            x: p.x as f32,
            y: p.y as f32,
        }
    }
}

pub(super) struct Quad {
    p: [P; 3],
    segments: Vec<(f32, u16)>,
    pub(super) length: f32,
}

fn visit_quad_chords(p: [P; 3], t0: u16, t1: u16, visit: &mut impl FnMut([P; 3], u16)) {
    let mid = p[0].mid(p[2]);
    let dx = p[1].x.mul_add(0.5, mid.x * -0.5).abs();
    let dy = p[1].y.mul_add(0.5, mid.y * -0.5).abs();
    if t1 - t0 >= 1024 && dx.max(dy) > 0.5 {
        let a = p[0].mid(p[1]);
        let b = p[1].mid(p[2]);
        let c = a.mid(b);
        let t = (t0 + t1) / 2;
        visit_quad_chords([p[0], a, c], t0, t, visit);
        visit_quad_chords([c, b, p[2]], t, t1, visit);
    } else {
        visit(p, t1);
    }
}

impl Quad {
    pub(super) fn new(a: P, b: P, c: P) -> Self {
        let mut q = Self {
            p: [a, b, c],
            segments: Vec::new(),
            length: 0.,
        };
        q.split([a, b, c], 0, 32767);
        q
    }

    fn split(&mut self, p: [P; 3], t0: u16, t1: u16) {
        visit_quad_chords(p, t0, t1, &mut |p, t1| {
            let next = self.length + p[0].sub(p[2]).len();
            if next > self.length {
                self.length = next;
                self.segments.push((next, t1));
            }
        });
    }

    /// Measure the same subdivision chords without retaining the lookup table.
    pub(super) fn length_only(a: P, b: P, c: P) -> f32 {
        let mut length = 0.0;
        visit_quad_chords([a, b, c], 0, 32767, &mut |p, _| {
            let next = length + p[0].sub(p[2]).len();
            if next > length {
                length = next;
            }
        });
        length
    }

    fn parameter(&self, d: f32) -> f32 {
        // SmPath::getPosTan clamps finite distance before looking up its segment.
        let d = if d < 0.0 {
            0.0
        } else if d > self.length {
            self.length
        } else {
            d
        };
        let i = self
            .segments
            .partition_point(|&(end, _)| end < d)
            .min(self.segments.len() - 1);
        let (start, t0) = if i == 0 {
            (0., 0)
        } else {
            self.segments[i - 1]
        };
        let (end, t1) = self.segments[i];
        let scale = f32::from_bits(0x3800_00fd);
        let t0 = t0 as f32 * scale;
        let t1 = t1 as f32 * scale;
        t0 + (d - start) * (t1 - t0) / (end - start)
    }

    pub(super) fn tangent(&self, d: f32) -> P {
        self.p[1]
            .sub(self.p[0])
            .lerp(self.p[2].sub(self.p[1]), self.parameter(d))
    }

    /// SmPath getPosTan's derivative and normalization, including its small
    /// vector threshold. Keep its float32 evaluation order for native parity.
    pub(super) fn normalized_tangent(&self, d: f32) -> P {
        let t = self.parameter(d);
        let component =
            |a: f32, b: f32, c: f32| 2. * ((-2.0_f32).mul_add(b, c) + a).mul_add(t, b - a);
        let mut v = P {
            x: component(self.p[0].x, self.p[1].x, self.p[2].x),
            y: component(self.p[0].y, self.p[1].y, self.p[2].y),
        };
        let squared = v.dot(v);
        if squared > 2.0_f32.powi(-24) {
            let inverse = 1. / squared.sqrt();
            v.x *= inverse;
            v.y *= inverse;
        }
        v
    }

    pub(super) fn at(&self, d: f32) -> P {
        let t = self.parameter(d);
        self.p[0]
            .lerp(self.p[1], t)
            .lerp(self.p[1].lerp(self.p[2], t), t)
    }
}

/// Measured SmPath cubic with cumulative chord lengths and 15-bit parameter
/// endpoints. Sampling evaluates the original control points.
pub(super) struct Cubic {
    points: [P; 4],
    segments: Vec<(f32, u16)>,
    pub(super) length: f32,
}

impl Cubic {
    pub(super) fn new(points: [P; 4]) -> Self {
        let mut path = Self {
            points,
            segments: Vec::new(),
            length: 0.0,
        };
        path.split(points, 0, 32767);
        path
    }

    fn split(&mut self, p: [P; 4], t0: u16, t1: u16) {
        let one_third = p[0].lerp(p[3], f32::from_bits(0x3eaa_aaab));
        let two_thirds = p[0].lerp(p[3], f32::from_bits(0x3f2a_aaab));
        let first_deviation = p[1].sub(one_third);
        let second_deviation = p[2].sub(two_thirds);
        let first_deviation = first_deviation.x.abs().max(first_deviation.y.abs());
        let second_deviation = second_deviation.x.abs().max(second_deviation.y.abs());
        if t1 - t0 >= 1024 && (first_deviation > 0.5 || second_deviation > 0.5) {
            let a = p[0].mid(p[1]);
            let b = p[1].mid(p[2]);
            let c = p[2].mid(p[3]);
            let d = a.mid(b);
            let e = b.mid(c);
            let f = d.mid(e);
            let t = (t0 + t1) / 2;
            self.split([p[0], a, d, f], t0, t);
            self.split([f, e, c, p[3]], t, t1);
        } else {
            let next = self.length + p[0].sub(p[3]).len();
            if next > self.length {
                self.length = next;
                self.segments.push((next, t1));
            }
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Interpolate a nonempty curve's parameter at the caller's distance.
    pub(super) fn parameter(&self, distance: f32) -> f32 {
        let index = self
            .segments
            .partition_point(|&(end, _)| end < distance)
            .min(self.segments.len() - 1);
        let (start, t0) = if index == 0 {
            (0.0, 0)
        } else {
            self.segments[index - 1]
        };
        let (end, t1) = self.segments[index];
        let scale = f32::from_bits(0x3800_00fd);
        let t0 = t0 as f32 * scale;
        let t1 = t1 as f32 * scale;
        t0 + (distance - start) * (t1 - t0) / (end - start)
    }

    pub(super) fn at(&self, distance: f32) -> P {
        let t = self.parameter(distance);
        if t == 0.0 {
            return self.points[0];
        }
        self.evaluate_at_parameter(t)
    }

    /// Evaluate the original control points, including at zero.
    pub(super) fn evaluate_at_parameter(&self, t: f32) -> P {
        let eval = |a: f32, b: f32, c: f32, d: f32| {
            let x = (b - a).mul_add(t, a);
            let y = (c - b).mul_add(t, b);
            let z = (d - c).mul_add(t, c);
            let q = (y - x).mul_add(t, x);
            let r = (z - y).mul_add(t, y);
            (r - q).mul_add(t, q)
        };
        let [start, first_control, second_control, end] = self.points;
        P {
            x: eval(start.x, first_control.x, second_control.x, end.x),
            y: eval(start.y, first_control.y, second_control.y, end.y),
        }
    }

    pub(super) fn normalized_tangent(&self, distance: f32) -> P {
        let t = self.parameter(distance);
        // Native cubic getPosTan uses its expanded derivative polynomial,
        // without the common factor three.
        let component = |a: f32, b: f32, c: f32, d: f32| {
            let first = b - a;
            let linear = ((-2.0_f32).mul_add(b, c) + a) * 2.0;
            let quadratic = 3.0_f32.mul_add(b - c, d) - a;
            let curvature = quadratic.mul_add(t, linear);
            curvature.mul_add(t, first)
        };
        let [start, first_control, second_control, end] = self.points;
        let mut tangent = P {
            x: component(start.x, first_control.x, second_control.x, end.x),
            y: component(start.y, first_control.y, second_control.y, end.y),
        };
        let squared = tangent.x.mul_add(tangent.x, tangent.y * tangent.y);
        if squared > 2.0_f32.powi(-24) {
            let inverse = 1.0_f32 / squared.sqrt();
            tangent.x *= inverse;
            tangent.y *= inverse;
        }
        tangent
    }
}

#[cfg(test)]
mod tests {
    use super::{Cubic, P, Quad};

    #[test]
    fn cubic_subdivision_uses_a_strict_half_unit_cutoff() {
        let half_unit_bits = 0.5_f32.to_bits();
        for (deviation, chords) in [
            (f32::from_bits(half_unit_bits - 1), 1),
            (0.5, 1),
            (f32::from_bits(half_unit_bits + 1), 2),
        ] {
            let curve = Cubic::new([
                P { x: -0.0, y: 0.0 },
                P {
                    x: 1.0,
                    y: deviation,
                },
                P { x: 2.0, y: 0.0 },
                P { x: 3.0, y: 0.0 },
            ]);
            assert_eq!(curve.segments.len(), chords);
            assert_eq!(curve.at(0.0).x.to_bits(), (-0.0_f32).to_bits());
        }
    }

    #[test]
    fn distance_is_clamped_for_position_and_tangent() {
        let curve = Quad::new(
            P { x: 1.0, y: 2.0 },
            P { x: 20.0, y: 40.0 },
            P { x: 45.0, y: 3.0 },
        );
        assert!(curve.segments.len() > 1);
        let next = f32::from_bits(curve.length.to_bits() + 1);
        for (distance, boundary) in [
            (-1.0, 0.0),
            (next, curve.length),
            (curve.length + 1.0, curve.length),
        ] {
            assert_eq!(
                curve.parameter(distance).to_bits(),
                curve.parameter(boundary).to_bits()
            );
            for (a, b) in [
                (curve.at(distance), curve.at(boundary)),
                (curve.tangent(distance), curve.tangent(boundary)),
                (
                    curve.normalized_tangent(distance),
                    curve.normalized_tangent(boundary),
                ),
            ] {
                assert_eq!(
                    (a.x.to_bits(), a.y.to_bits()),
                    (b.x.to_bits(), b.y.to_bits())
                );
            }
        }
        assert!(curve.parameter(curve.length * 0.5) > curve.parameter(0.0));
        assert!(curve.parameter(curve.length * 0.5) < curve.parameter(curve.length));
    }
}
