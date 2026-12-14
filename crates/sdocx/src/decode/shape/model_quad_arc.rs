//! Model's native unit-arc builder and distinct rectangle mapping (0x211418).
//! Used after the saved-load outer helper computes ellipse-ray parameters.

const PI: f64 = f64::from_bits(0x4009_21fb_5444_2d18);

/// Match Model's scalar ABI, including its two stack-passed angle arguments.
pub(super) fn expand(
    rect: [f32; 4],
    start: [f32; 2],
    stop: [f32; 2],
    angle: f32,
    sweep: f32,
) -> Option<Vec<[f32; 2]>> {
    if rect
        .into_iter()
        .chain(start)
        .chain(stop)
        .chain([angle, sweep])
        .any(|v| !v.is_finite())
    {
        return None;
    }
    let x = start[0].mul_add(stop[0], start[1] * stop[1]);
    let cross = start[0].mul_add(stop[1], -(start[1] * stop[0]));
    let negative = sweep < 0.;
    // Model's small-cross collapse predicate differs from Drawing/Skia's.
    // Only the subsequent table/octant/root arithmetic is shared.
    let collapsed = x > 0.
        && cross.abs() <= f32::from_bits(0x3980_0000)
        && ((negative && cross >= 0.) || (!negative && cross <= 0.));
    let mut points = if collapsed {
        vec![[1., 0.]]
    } else {
        super::native_arc::unit_quad_points(x, if negative { -cross } else { cross })?
    };
    let rotation = angle + if sweep < 0. { sweep } else { -0. };
    let [left, top, right, bottom] = rect;
    let rx = (right - left) * 0.5;
    let ry = (bottom - top) * 0.5;
    let radians = (f64::from(rotation) / 180.) * PI;
    let (sin, cos) = libm::sincos(radians);
    for point in &mut points {
        // Base::PointF::GetRotatedPoint first rotates in f64 and narrows,
        // then Model maps (rotated + 1) with separate f32 add/mul/add.
        let rotated = if rotation == 0. {
            *point
        } else {
            let x = f64::from(point[0]);
            let y = f64::from(point[1]);
            [
                0. + x.mul_add(cos, -(sin * y)) as f32,
                0. + x.mul_add(sin, cos * y) as f32,
            ]
        };
        *point = [left + rx * (rotated[0] + 1.), top + ry * (rotated[1] + 1.)];
        if !point.iter().all(|v| v.is_finite()) {
            return None;
        }
    }
    if sweep < 0. {
        points.reverse();
    }
    Some(points)
}

#[cfg(test)]
mod tests {
    use super::expand;
    #[test]
    fn near_zero_crossings_preserve_native_quad_points_in_each_sweep_direction() {
        for (stop_y, sweep, expected) in [
            (-0.0001_f32, 359.9_f32, &[[0x43520000, 0x428c0000]][..]),
            (
                -0.0001_f32,
                -359.9_f32,
                &[
                    [0x4351fff5, 0x428c2f3e],
                    [0x4351fff5, 0x428c2df6],
                    [0x4351fff6, 0x428c2caf],
                ][..],
            ),
            (
                0.0001_f32,
                359.9_f32,
                &[
                    [0x43520000, 0x428c0000],
                    [0x43520000, 0x428c0148],
                    [0x43520000, 0x428c0290],
                ][..],
            ),
            (0.0001_f32, -359.9_f32, &[[0x4351fff6, 0x428c2caf]][..]),
        ] {
            let points = expand(
                [10.0, 20.0, 210.0, 120.0],
                [1., 0.],
                [1., stop_y],
                0.,
                sweep,
            )
            .unwrap();
            assert_eq!(
                points
                    .into_iter()
                    .map(|point| point.map(f32::to_bits))
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }
}
