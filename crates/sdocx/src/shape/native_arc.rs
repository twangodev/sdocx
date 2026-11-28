use super::NativePathCommand;

const DEG_TO_RAD: f32 = f32::from_bits(0x3c8e_fa35);
const VECTOR_EPSILON: f32 = f32::from_bits(0x3980_0000);
const ARC_TAN_PI_OVER_8: f32 = f32::from_bits(0x3ed4_13cd);
const ARC_MID: f32 = f32::from_bits(0x3f35_04f7);
const NEAR_FULL_LOW: f32 = 359.0;
const NEAR_FULL_HIGH: f32 = 360.0;
const NEAR_FULL_STEP: f32 = 1.0 / 512.0;

const UNIT_ARC: [[f32; 2]; 17] = [
    [1.0, 0.0],
    [1.0, ARC_TAN_PI_OVER_8],
    [ARC_MID, ARC_MID],
    [ARC_TAN_PI_OVER_8, 1.0],
    [0.0, 1.0],
    [-ARC_TAN_PI_OVER_8, 1.0],
    [-ARC_MID, ARC_MID],
    [-1.0, ARC_TAN_PI_OVER_8],
    [-1.0, 0.0],
    [-1.0, -ARC_TAN_PI_OVER_8],
    [-ARC_MID, -ARC_MID],
    [-ARC_TAN_PI_OVER_8, -1.0],
    [0.0, -1.0],
    [ARC_TAN_PI_OVER_8, -1.0],
    [ARC_MID, -ARC_MID],
    [1.0, -ARC_TAN_PI_OVER_8],
    [1.0, 0.0],
];

/// Expand a direct Drawing Arc record into its native Move/Quadratic sequence.
/// Ordinary saved shapes first pass through the distinct Model normalizer;
/// this helper does not implement that upstream route.
///
/// The six stored f64s are narrowed to f32 before the native operations. This
/// follows Drawing's saved segment representation and Skia's quadratic arc
/// builder. Angles use the current platform's `f32::sin_cos`; Samsung's Android
/// `sincosf` may produce different last bits.
pub(crate) fn expand(values: [f64; 6]) -> Option<Vec<NativePathCommand>> {
    let [left, top, right, bottom, start, sweep] = values.map(|value| value as f32);
    if ![left, top, right, bottom, start, sweep]
        .into_iter()
        .all(f32::is_finite)
    {
        return None;
    }
    if right < left || bottom < top {
        return Some(Vec::new());
    }

    let rx = (right - left) * 0.5;
    let ry = (bottom - top) * 0.5;
    let cx = (right + left) * 0.5;
    let cy = (bottom + top) * 0.5;
    if ![rx, ry, cx, cy].into_iter().all(f32::is_finite) {
        return None;
    }
    if (sweep == 0.0 && (start == 0.0 || start == 360.0)) || (rx == 0.0 && ry == 0.0) {
        return Some(vec![NativePathCommand::Move([
            f64::from(right),
            f64::from(cy),
        ])]);
    }

    let start_radians = start * DEG_TO_RAD;
    let end_degrees = start + sweep;
    let mut end_radians = end_degrees * DEG_TO_RAD;
    let (start_sin, start_cos) = libm::sincosf(start_radians);
    let start_vector = [snap(start_cos), snap(start_sin)];
    let (end_sin, end_cos) = libm::sincosf(end_radians);
    let mut end_vector = [snap(end_cos), snap(end_sin)];

    if start_vector == end_vector && sweep.abs() > NEAR_FULL_LOW && sweep.abs() < NEAR_FULL_HIGH {
        let step = if sweep.is_sign_negative() {
            -NEAR_FULL_STEP
        } else {
            NEAR_FULL_STEP
        };
        for _ in 0..4096 {
            end_radians -= step;
            let (sin, cos) = libm::sincosf(end_radians);
            end_vector = [snap(cos), snap(sin)];
            if start_vector != end_vector {
                break;
            }
        }
        if start_vector == end_vector {
            return None;
        }
    }

    let direction_ccw = sweep <= 0.0;
    let unit_points = build_quad_arc(start_vector, end_vector, direction_ccw)?;
    let mut commands = Vec::with_capacity(unit_points.len().saturating_sub(1));
    let start_point = map_point(unit_points[0], start_vector, direction_ccw, rx, ry, cx, cy);
    commands.push(NativePathCommand::Move(start_point.map(f64::from)));
    for points in unit_points[1..].as_chunks::<2>().0 {
        let control = map_point(points[0], start_vector, direction_ccw, rx, ry, cx, cy);
        let endpoint = map_point(points[1], start_vector, direction_ccw, rx, ry, cx, cy);
        commands.push(NativePathCommand::Quadratic([
            control.map(f64::from),
            endpoint.map(f64::from),
        ]));
    }
    if commands.iter().all(command_finite) {
        Some(commands)
    } else {
        None
    }
}

fn command_finite(command: &NativePathCommand) -> bool {
    match command {
        NativePathCommand::Move(point) | NativePathCommand::Line(point) => {
            point.iter().all(|value| (*value as f32).is_finite())
        }
        NativePathCommand::Quadratic(points) => points
            .iter()
            .flatten()
            .all(|value| (*value as f32).is_finite()),
        _ => false,
    }
}

fn snap(value: f32) -> f32 {
    if value.abs() <= VECTOR_EPSILON {
        0.0
    } else {
        value
    }
}

fn build_quad_arc(start: [f32; 2], stop: [f32; 2], ccw: bool) -> Option<Vec<[f32; 2]>> {
    // Match native FP fused multiply-add ordering for its dot/cross tests.
    let x = start[0].mul_add(stop[0], start[1] * stop[1]);
    let mut y = start[0].mul_add(stop[1], -(start[1] * stop[0]));
    let abs_y = y.abs();
    if abs_y <= VECTOR_EPSILON && x > 0.0 && ((y >= 0.0 && !ccw) || (y <= 0.0 && ccw)) {
        return Some(vec![[1.0, 0.0]]);
    }
    if ccw {
        y = -y;
    }
    unit_quad_points(x, y)
}

/// Shared table/octant/root construction, after each native caller's distinct
/// small-cross and direction tests. Model 0x21152c and Skia 0x1bb338 share
/// these point constants and clipping arithmetic.
pub(super) fn unit_quad_points(x: f32, y: f32) -> Option<Vec<[f32; 2]>> {
    let abs_x = x.abs();
    let abs_y = y.abs();

    let octant = if y == 0.0 {
        4
    } else if x == 0.0 {
        if y > 0.0 { 2 } else { 6 }
    } else {
        let mut octant = 0;
        if y < 0.0 {
            octant += 4;
        }
        let same_sign = (x < 0.0) == (y < 0.0);
        if !same_sign {
            octant += 2;
        }
        if (abs_x < abs_y) == same_sign {
            octant += 1;
        }
        octant
    };

    let whole = octant * 2;
    let mut points = UNIT_ARC[..=whole].to_vec();
    let curve_start = UNIT_ARC[whole];
    let curve_control = UNIT_ARC[whole + 1];
    let curve_end = UNIT_ARC[whole + 2];
    if let Some(control) = truncate_last_curve(curve_start, curve_control, curve_end, [x, y]) {
        points.push(control);
        points.push([x, y]);
    }
    Some(points)
}

fn truncate_last_curve(
    start: [f32; 2],
    control: [f32; 2],
    end: [f32; 2],
    target: [f32; 2],
) -> Option<[f32; 2]> {
    let axis = if target[0].abs() < target[1].abs() {
        0
    } else {
        1
    };
    let a = start[axis];
    let b = control[axis];
    let c = end[axis];
    let target_axis = target[axis];
    let qa = b.mul_add(-2.0, a) + c;
    let qb = 2.0 * (b - a);
    let qc = a - target_axis;
    let mut roots = [0.0; 2];
    let count = unit_quad_roots(qa, qb, qc, &mut roots);
    let t = if count == 1 { roots[0] } else { 0.0 };
    if t > 0.0 {
        return Some([
            (control[0] - start[0]).mul_add(t, start[0]),
            (control[1] - start[1]).mul_add(t, start[1]),
        ]);
    }
    if (start[axis] < end[axis] && target_axis > control[axis])
        || (start[axis] > end[axis] && target_axis < control[axis])
    {
        return Some(control);
    }
    None
}

fn unit_quad_roots(a: f32, b: f32, c: f32, roots: &mut [f32; 2]) -> usize {
    fn valid_divide(numerator: f32, denominator: f32) -> Option<f32> {
        let (numerator, denominator) = if numerator < 0.0 {
            (-numerator, -denominator)
        } else {
            (numerator, denominator)
        };
        if denominator == 0.0 || numerator == 0.0 || numerator >= denominator {
            return None;
        }
        let ratio = numerator / denominator;
        (ratio.is_finite() && ratio > 0.0 && ratio < 1.0).then_some(ratio)
    }
    if a == 0.0 {
        if let Some(root) = valid_divide(-c, b) {
            roots[0] = root;
            return 1;
        }
        return 0;
    }
    // Native Skia rounds (-4 * A) before multiplying by C, then evaluates
    // B*B + product with a fused multiply-add (Skia ARM64 0x1b9c6c).
    let rounded_product = (-4.0 * a) * c;
    let mut discriminant = b.mul_add(b, rounded_product);
    if discriminant < 0.0 || discriminant.is_nan() {
        return 0;
    }
    discriminant = discriminant.sqrt();
    let q = if b < 0.0 {
        -((b - discriminant) / 2.0)
    } else {
        -((b + discriminant) / 2.0)
    };
    let mut count = 0;
    if let Some(root) = valid_divide(q, a) {
        roots[count] = root;
        count += 1;
    }
    if let Some(root) = valid_divide(c, q) {
        roots[count] = root;
        count += 1;
    }
    if count == 2 {
        if roots[0] > roots[1] {
            roots.swap(0, 1);
        } else if roots[0] == roots[1] {
            count -= 1;
        }
    }
    count
}

fn map_point(
    point: [f32; 2],
    start: [f32; 2],
    ccw: bool,
    rx: f32,
    ry: f32,
    cx: f32,
    cy: f32,
) -> [f32; 2] {
    let y = if ccw { -point[1] } else { point[1] };
    let x = start[0].mul_add(point[0], -(start[1] * y));
    let y = start[1].mul_add(point[0], start[0] * y);
    [x.mul_add(rx, cx), y.mul_add(ry, cy)]
}

#[cfg(test)]
mod tests {
    use super::{expand, unit_quad_roots};
    use crate::shape::NativePathCommand;
    #[test]
    fn native_drawing_arcs_preserve_segmentation_across_sweep_boundaries() {
        for (input, count) in [
            ([10.0, 20.0, 210.0, 120.0, 0.0, 90.0], 3),
            ([10.0, 20.0, 210.0, 120.0, 0.0, -90.0], 3),
            ([10.0, 20.0, 210.0, 120.0, 37.0, 123.0], 4),
            ([10.0, 20.0, 210.0, 120.0, -37.0, -123.0], 4),
            ([10.0, 20.0, 210.0, 120.0, -450.0, 30.0], 2),
            ([10.0, 20.0, 210.0, 120.0, 720.0, -30.0], 2),
            ([10.0, 20.0, 210.0, 120.0, 17.25, 0.1], 2),
            ([10.0, 20.0, 210.0, 120.0, 17.0, 0.02], 2),
            ([10.0, 20.0, 210.0, 120.0, 17.0, 0.01], 1),
            ([10.0, 20.0, 210.0, 120.0, 0.0, 0.01398], 1),
            ([10.0, 20.0, 210.0, 120.0, 0.0, 0.01399], 2),
            ([10.0, 20.0, 210.0, 120.0, 0.0, 44.999996185302734], 2),
            ([10.0, 20.0, 210.0, 120.0, 0.0, 45.0], 2),
            ([10.0, 20.0, 210.0, 120.0, 0.0, 45.000003814697266], 3),
            ([10.0, 20.0, 210.0, 120.0, 0.0, 359.0], 9),
            ([10.0, 20.0, 210.0, 120.0, 0.0, 359.5], 9),
            ([10.0, 20.0, 210.0, 120.0, 0.0, 359.99], 9),
            ([10.0, 20.0, 210.0, 120.0, 0.0, 359.999], 9),
            ([10.0, 20.0, 210.0, 120.0, 0.0, 360.0], 1),
            ([10.0, 20.0, 210.0, 120.0, 37.0, 360.0], 9),
            ([10.0, 20.0, 210.0, 120.0, 37.0, 720.0], 9),
            ([10.0, 20.0, 210.0, 120.0, 11.0, 450.0], 4),
            ([10.0, 20.0, 210.0, 120.0, 11.0, -450.0], 3),
            ([10.0, 20.0, 210.0, 120.0, 0.0, 0.0], 1),
            ([10.0, 20.0, 210.0, 120.0, 37.0, 0.0], 1),
            ([10.0, 20.0, 10.0, 120.0, 37.0, 123.0], 4),
            ([10.0, 20.0, 210.0, 20.0, 37.0, 123.0], 4),
            ([10.0, 20.0, 10.0, 20.0, 37.0, 123.0], 1),
            ([-10.125, 20.375, 210.0625, 120.5, 37.0, 123.0], 4),
            ([10.0, 20.0, 210.0, 120.0, 1.401298464324817e-45, 1.0], 2),
            ([-1e+38, -1e+38, 1e+38, 1e+38, 37.0, 123.0], 4),
        ] {
            let commands = expand(input).unwrap();
            assert_eq!(commands.len(), count, "{input:?}");
            assert!(matches!(commands[0], NativePathCommand::Move(_)));
            assert!(
                commands[1..]
                    .iter()
                    .all(|c| matches!(c, NativePathCommand::Quadratic(_)))
            );
        }
    }
    #[test]
    fn clockwise_and_counterclockwise_arcs_match_native_quadratic_controls() {
        for (start, sweep, expected_segments) in [
            (
                37.0,
                123.0,
                [
                    [0x4324ef81, 0x42e94317, 0x42f7d5aa, 0x42ef06df],
                    [0x42a5cc53, 0x42f4caa3, 0x42474625, 0x42dbdd12],
                    [0x41cb82c7, 0x42c97dff, 0x41803ef2, 0x42ae33b8],
                ],
            ),
            (
                -37.0,
                -123.0,
                [
                    [0x4324ef81, 0x41baf3a5, 0x42f7d5aa, 0x41a3e485],
                    [0x42a5cc53, 0x418cd574, 0x42474625, 0x41f08bb8],
                    [0x41cb82c7, 0x421d0401, 0x41803ef2, 0x42539890],
                ],
            ),
        ] {
            let commands = expand([10.0, 20.0, 210.0, 120.0, start, sweep]).unwrap();
            let segments = &commands[1..];
            assert_eq!(segments.len(), expected_segments.len());
            for (command, expected) in segments.iter().zip(expected_segments) {
                let NativePathCommand::Quadratic([control, end]) = command else {
                    panic!("expected a quadratic segment");
                };
                for (actual, native) in control.iter().chain(end).zip(expected.map(f32::from_bits))
                {
                    assert!((*actual as f32 - native).abs() <= 2.0e-6 * native.abs().max(1.0));
                }
            }
        }
    }

    #[test]
    fn drawing_arc_endpoints_match_native_coordinates() {
        for (input, bits) in [
            (
                [10.0, 20.0, 210.0, 120.0, 0.0, 90.0],
                [0x42dc0000, 0x42f00000],
            ),
            (
                [10.0, 20.0, 210.0, 120.0, -37.0, -123.0],
                [0x41803ef2, 0x42539890],
            ),
            (
                [10.0, 20.0, 210.0, 120.0, 0.0, 0.01399],
                [0x43520000, 0x428c0640],
            ),
            (
                [-10.125, 20.375, 210.0625, 120.5, 37.0, 123.0],
                [0xc05f1307, 0x42af1eaa],
            ),
            (
                [-1e+38, -1e+38, 1e+38, 1e+38, 37.0, 123.0],
                [0xfe8d63a4, 0x7dcdd88d],
            ),
        ] {
            let commands = expand(input).unwrap();
            let Some(NativePathCommand::Quadratic([_, end])) = commands.last() else {
                panic!("missing final quadratic for {input:?}")
            };
            for (actual, expected) in end.iter().zip(bits.map(f32::from_bits)) {
                assert!(
                    (*actual - f64::from(expected)).abs()
                        <= 2e-6 * f64::from(expected.abs().max(1.0)),
                    "{input:?}"
                );
            }
        }
    }
    #[test]
    fn unit_quad_roots_match_native_skia_helper_bits() {
        for (input, expected) in [
            ([0x3ede923c, 0xbf3b3c44, 0x3e8b952c], &[0x3f0eb40a][..]),
            ([0x3f800000, 0xbf800000, 0x3e800000], &[0x3f000000][..]),
            ([0x3f800000, 0x00000000, 0x3f800000], &[][..]),
            ([0x00000000, 0x3f800000, 0xbe800000], &[0x3e800000][..]),
            ([0x00000000, 0x3f800000, 0xbf7fffff], &[0x3f7fffff][..]),
            ([0x00000000, 0x3f800000, 0xbf800000], &[][..]),
        ] {
            let [a, b, c] = input.map(f32::from_bits);
            let mut roots = [0.; 2];
            let count = unit_quad_roots(a, b, c, &mut roots);
            assert_eq!(&roots.map(f32::to_bits)[..count], expected);
        }
    }
    #[test]
    fn rejects_unrepresentable_values_and_preserves_inverted_rectangle_noop() {
        assert!(expand([0., 0., 1., 1., f64::MAX, 30.]).is_none());
        assert!(expand([0., 0., 1., 1., 0., f64::MAX]).is_none());
        assert!(expand([2., 0., 1., 1., 0., 90.]).unwrap().is_empty());
        let large = f64::from(f32::MAX);
        assert!(expand([large, large, large, large, 0., 0.]).is_none());
    }
}
