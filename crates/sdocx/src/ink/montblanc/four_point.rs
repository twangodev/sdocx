use super::{Error, Input, RtCall, RtRecord, end_alpha, repeat_count, width_state};
use crate::ink::path::{Cubic, P};

pub(super) fn four_point(input: Input<'_>) -> Result<Vec<RtRecord>, Error> {
    if input.points.len() != 4 {
        return Err(Error::PointCount);
    }
    if input.pressure.len() != 4 {
        return Err(Error::PressureCount);
    }
    if input
        .points
        .iter()
        .flatten()
        .chain(input.pressure.iter())
        .chain([&input.pen_size])
        .any(|v| !v.is_finite())
        || input.pressure.iter().any(|v| !(0.0..=1.0).contains(v))
        || input.pen_size <= 0.0
    {
        return Err(Error::InvalidInput);
    }
    if input.pen_size > 2.0 {
        return Err(Error::UnsupportedWidthBranch);
    }
    let p = |i: usize| P {
        x: input.points[i][0],
        y: input.points[i][1],
    };
    let last_move_distance = p(2).sub(p(1)).len();
    if last_move_distance >= 15.0 {
        return Err(Error::InvalidInput);
    }
    let curve = Cubic::new([p(0), p(1), p(1).mid(p(3)), p(3)]);
    if !curve.length.is_finite() || curve.length <= 0.0 {
        return Err(Error::InvalidInput);
    }
    let (_, _, target_width, repeat_width) = width_state(
        input.points[1],
        input.points[3],
        input.pen_size,
        input.pressure[3],
        input.pen_size,
    );
    let count = repeat_count(curve.length, repeat_width)?;
    let prior = (170 + ((input.pressure[1] * 0.5) * 170.0).trunc() as i32) / 2;
    let alpha = end_alpha(prior, prior, Some(last_move_distance), count as u32);
    let width_step = (target_width - input.pen_size) / count as f32;
    let mut width = input.pen_size;
    let mut distance = 0.0_f32;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let position = curve.at(distance);
        let tangent = curve.normalized_tangent(distance);
        let call = if i == 0 {
            RtCall::Start
        } else if i + 1 == count {
            RtCall::End
        } else {
            RtCall::Point
        };
        let opacity = if call == RtCall::Point {
            (i as f32).mul_add(alpha.step, alpha.start as f32).trunc() / 255.0
        } else {
            1.0
        };
        out.push(RtRecord {
            call,
            lanes: [
                position.x,
                position.y,
                (width * 0.5).max(1.0),
                tangent.x,
                tangent.y,
                opacity,
            ],
        });
        width += width_step;
        distance += curve.length / count as f32;
    }
    Ok(out)
}
