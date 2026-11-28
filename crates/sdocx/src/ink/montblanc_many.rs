use super::*;
use crate::ink::path::Cubic;
enum Curve {
    Q(Quad),
    C(Cubic),
}
impl Curve {
    fn length(&self) -> f32 {
        match self {
            Self::Q(q) => q.length,
            Self::C(c) => c.length,
        }
    }
    fn at(&self, d: f32) -> P {
        match self {
            Self::Q(q) => q.at(d),
            Self::C(c) => c.at(d),
        }
    }
    fn normalized_tangent(&self, d: f32) -> P {
        match self {
            Self::Q(q) => q.normalized_tangent(d),
            Self::C(c) => c.normalized_tangent(d),
        }
    }
}

struct Segment {
    curve: Curve,
    count: usize,
    initial_width: f32,
    target_width: f32,
    alpha_start: i32,
    alpha_step: f32,
    // Redraw segments may replay and start alpha at the next sample; the
    // terminal segment instead supplies endPen's boundary and alpha state.
    redraw: bool,
}

pub(super) fn many_point(input: Input<'_>) -> Result<Vec<RtRecord>, Error> {
    let n = input.points.len();
    if !(6..=24).contains(&n) {
        return Err(Error::PointCount);
    }
    if input.pressure.len() != n {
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
    if input.pen_size > 2.5 {
        return Err(Error::UnsupportedWidthBranch);
    }
    // Bound intermediate coordinate arithmetic before constructing adaptive curves.
    if input.points.iter().flatten().any(|v| v.abs() > 1_000_000.0) {
        return Err(Error::InvalidInput);
    }
    let p = |i: usize| P {
        x: input.points[i][0],
        y: input.points[i][1],
    };
    let mut accepted = vec![0];
    for i in 1..n - 1 {
        let prev = p(*accepted.last().unwrap());
        let next = p(i);
        let dx = (next.x - prev.x).abs();
        let dy = (next.y - prev.y).abs();
        if !dx.is_finite() || !dy.is_finite() {
            return Err(Error::InvalidInput);
        }
        if dx >= 5.0 || dy >= 5.0 {
            accepted.push(i);
        }
    }
    if accepted.len() < 4 {
        return Err(Error::InvalidInput);
    }
    let mut alpha = (170 + ((input.pressure[accepted[1]] * 0.5) * 170.0).trunc() as i32) / 2;
    let selected_size = input.pen_size.max(0.4);
    let mut width = selected_size;
    let mut segments = Vec::new();
    let mut begin = p(0);
    let mut control = p(accepted[1]);
    for pair in (3..accepted.len()).step_by(2) {
        let prior = accepted[pair - 1];
        let next = accepted[pair];
        let distance = p(next).sub(p(prior)).len();
        if !distance.is_finite() || distance < 4.2 {
            return Err(Error::InvalidInput);
        }
        let finish = control.mid(p(next));
        let curve = Quad::new(begin, control, finish);
        let (_, _, target_width, repeat_width) = width_state(
            input.points[prior],
            input.points[next],
            selected_size,
            input.pressure[next],
            width,
        );
        if !curve.length.is_finite()
            || curve.length <= 0.0
            || !target_width.is_finite()
            || !repeat_width.is_finite()
        {
            return Err(Error::InvalidInput);
        }
        let count = repeat_count(curve.length, repeat_width)?;
        let (_, _, target_alpha) = redraw_alpha_candidate(alpha, input.pressure[next], distance);
        segments.push(Segment {
            curve: Curve::Q(curve),
            count,
            initial_width: width,
            target_width,
            alpha_start: alpha,
            alpha_step: (target_alpha - alpha) as f32 / count as f32,
            redraw: true,
        });
        begin = finish;
        control = p(next);
        width = target_width;
        alpha = target_alpha;
    }
    let last = *accepted.last().unwrap();
    let distance = p(last).sub(p(accepted[accepted.len() - 2])).len();
    if !distance.is_finite() {
        return Err(Error::InvalidInput);
    }
    let curve = if accepted.len() % 2 == 1 {
        Curve::C(Cubic::new([
            begin,
            control,
            control.mid(p(n - 1)),
            p(n - 1),
        ]))
    } else {
        Curve::Q(Quad::new(begin, control, p(n - 1)))
    };
    let (_, _, target_width, repeat_width) = width_state(
        input.points[last],
        input.points[n - 1],
        selected_size,
        input.pressure[n - 1],
        width,
    );
    if !curve.length().is_finite()
        || curve.length() <= 0.0
        || !target_width.is_finite()
        || !repeat_width.is_finite()
    {
        return Err(Error::InvalidInput);
    }
    let count = repeat_count(curve.length(), repeat_width)?;
    // endPen compares the two latest accepted move positions against 15.
    // At or above that boundary it interpolates alpha and skips replay.
    let use_end_fade = distance >= 15.0;
    let end_distance = p(n - 1).sub(control).len();
    let (factor, _, _) = redraw_alpha_candidate(alpha, input.pressure[n - 1], end_distance);
    let seed = (input.pressure[n - 1] * 0.5).mul_add(170.0, 170.0).trunc();
    let candidate = (-(1.0 - factor)).mul_add(0.5, 1.0) * seed;
    let candidate = candidate.trunc() as i32;
    let end_target = if (candidate - alpha).abs() >= 11 {
        alpha + if candidate > alpha { 10 } else { -10 }
    } else {
        candidate
    }
    .clamp(60, 255);
    let end = end_alpha(alpha, end_target, Some(distance), count as u32);
    segments.push(Segment {
        curve,
        count,
        initial_width: width,
        target_width,
        alpha_start: end.start,
        alpha_step: end.step,
        redraw: false,
    });
    let total = record_budget(
        segments
            .iter()
            .map(|segment| (segment.count, segment.redraw)),
    )?;
    let mut records = Vec::with_capacity(total);
    // This seven-point history window matches the captured redraw controls.
    for replay in [false, true] {
        for (seg_index, segment) in segments.iter().enumerate() {
            let Segment {
                curve: q,
                count,
                initial_width,
                target_width,
                alpha_start,
                alpha_step,
                redraw,
            } = segment;
            if replay && use_end_fade {
                break;
            }
            if replay && seg_index < accepted.len().saturating_sub(7) / 2 {
                continue;
            }
            if replay && !redraw {
                break;
            }
            if !q.length().is_finite() || q.length() <= 0.0 {
                return Err(Error::InvalidInput);
            }
            let width_step = (target_width - initial_width) / *count as f32;
            let mut width = *initial_width;
            let mut distance = 0.0_f32;
            for index in 0..*count {
                let position = q.at(distance);
                let mut tangent = q.normalized_tangent(distance);
                let call = if !replay && seg_index == 0 && index == 0 {
                    RtCall::Start
                } else if !replay && !redraw && index + 1 == *count {
                    if use_end_fade
                        && ((*count as f32)
                            .mul_add(*alpha_step, *alpha_start as f32)
                            .trunc() as i32
                            != alpha)
                    {
                        tangent.x = -tangent.x;
                        tangent.y = -tangent.y;
                        RtCall::Start
                    } else {
                        RtCall::End
                    }
                } else {
                    RtCall::Point
                };
                let opacity = if call == RtCall::Point {
                    ((index + usize::from(*redraw || use_end_fade)) as f32)
                        .mul_add(*alpha_step, *alpha_start as f32)
                        .trunc()
                        / 255.0
                } else {
                    1.0
                };
                let lanes = [
                    position.x,
                    position.y,
                    (width * 0.5).max(1.0),
                    tangent.x,
                    tangent.y,
                    opacity,
                ];
                if lanes.iter().any(|x| !x.is_finite()) {
                    return Err(Error::InvalidInput);
                }
                records.push(RtRecord { call, lanes });
                width += width_step;
                distance += q.length() / *count as f32;
            }
        }
    }
    Ok(records)
}

fn record_budget(mut counts: impl Iterator<Item = (usize, bool)>) -> Result<usize, Error> {
    counts
        .try_fold(0_usize, |total, (count, redraw)| {
            count
                .checked_mul(if redraw { 2 } else { 1 })
                .and_then(|n| total.checked_add(n))
        })
        .filter(|&total| total <= MAX_RECORDS)
        .ok_or(Error::RepeatCount)
}

#[test]
fn record_budget_rejects_aggregate_overflow() {
    assert!(record_budget([(120, false), (120, false)].into_iter()).is_ok());
    assert!(record_budget([(200, false), (60, false)].into_iter()).is_err());
    assert!(record_budget([(130, true)].into_iter()).is_err());
}

#[test]
fn many_point_matches_native_streams() {
    super::tests::assert_native_stream(
        &many_point(Input {
            points: &[
                [0.0, 0.0],
                [5.0, 8.0],
                [11.0, -1.0],
                [15.0, 6.0],
                [22.0, -3.0],
                [29.0, 4.0],
            ],
            pressure: &[0.3, 0.6, 1.0, 0.7, 0.5, 0.8],
            pen_size: 2.0,
        })
        .unwrap(),
        "94e077ef6e5adbcf25aa6d8ae68139bf6d9339036e08cc4c10b65349bd4c1586",
        "six_bent",
    );
    super::tests::assert_native_stream(
        &many_point(Input {
            points: &[
                [3.0, 5.0],
                [9.0, 5.0],
                [10.0, 6.0],
                [15.0, 9.0],
                [21.0, 4.0],
                [28.0, 8.0],
                [35.0, 2.0],
            ],
            pressure: &[0.4, 0.75, 0.1, 0.3, 0.8, 0.5, 0.9],
            pen_size: 2.0,
        })
        .unwrap(),
        "3176d1e7ab5885a8b30dc07065a1c07eb06f4830ce6d6c1561fd51159f756b51",
        "seven_skip",
    );
    super::tests::assert_native_stream(
        &many_point(Input {
            points: &[
                [1.0, 2.0],
                [7.0, 9.0],
                [13.0, 3.0],
                [20.0, 10.0],
                [27.0, 4.0],
                [34.0, 11.0],
                [41.0, 5.0],
                [48.0, 12.0],
            ],
            pressure: &[0.25, 0.4, 0.8, 0.35, 0.95, 0.6, 0.3, 0.7],
            pen_size: 1.5,
        })
        .unwrap(),
        "d65e19eecaa0c2243cb1985a064a7062cc197d9665e0e23ec9630986217e8070",
        "eight",
    );
    super::tests::assert_native_stream(
        &many_point(Input {
            points: &[
                [0.0, 0.0],
                [7.0, 3.0],
                [14.0, -2.0],
                [21.0, 4.0],
                [28.0, -1.0],
                [35.0, 3.0],
            ],
            pressure: &[0.0, 1.0, 0.1, 0.9, 0.2, 1.0],
            pen_size: 0.25,
        })
        .unwrap(),
        "3ff8fee9ae525f252ce4eba74be8e5dd882e1171e985ef02d8997733c2a214bc",
        "six_quarter",
    );
}

#[test]
fn many_point_rejects_nonfinite_and_extreme_coordinates() {
    let pressure = [0.5; 6];
    for bad in [f32::NAN, f32::INFINITY, f32::MAX, 1_000_001.0] {
        let points = [
            [0.0, 0.0],
            [6.0, 0.0],
            [12.0, 0.0],
            [18.0, 0.0],
            [24.0, 0.0],
            [bad, 0.0],
        ];
        assert!(
            many_point(Input {
                points: &points,
                pressure: &pressure,
                pen_size: 2.0
            })
            .is_err()
        );
    }
}

#[test]
fn many_point_rejects_excessive_records() {
    let points = [
        [0., 0.],
        [7., 3.],
        [14., -2.],
        [21., 4.],
        [28., -1.],
        [10000., 3.],
    ];
    assert!(
        many_point(Input {
            points: &points,
            pressure: &[0.5; 6],
            pen_size: 0.5
        })
        .is_err()
    );
}

#[test]
fn nine_point_investigative_native_stream() {
    super::tests::assert_native_stream(
        &many_point(Input {
            points: &[
                [40.0, 10.0],
                [34.0, 8.0],
                [28.0, 14.0],
                [22.0, 6.0],
                [16.0, 11.0],
                [10.0, 3.0],
                [4.0, 9.0],
                [-2.0, 2.0],
                [-8.0, 7.0],
            ],
            pressure: &[0.1, 0.9, 0.2, 0.8, 0.3, 0.7, 0.4, 0.6, 0.5],
            pen_size: 0.75,
        })
        .unwrap(),
        "5856dd66eae31e52ea4aae704d82e8df67a5126d8732ecfa96e5601f1d03d26a",
        "reverse",
    );
}

#[test]
fn long_independent_native_stream() {
    super::tests::assert_native_stream(
        &many_point(Input {
            points: &[
                [0.0, 0.0],
                [7.0, 3.0],
                [14.0, -2.0],
                [21.0, 4.0],
                [28.0, -1.0],
                [35.0, 3.0],
                [42.0, -4.0],
                [49.0, 2.0],
                [56.0, -3.0],
                [63.0, 4.0],
                [70.0, -2.0],
                [77.0, 3.0],
                [84.0, -4.0],
                [91.0, 2.0],
            ],
            pressure: &[
                0.1, 0.8, 0.3, 0.9, 0.2, 0.7, 0.4, 1.0, 0.0, 0.6, 0.9, 0.2, 0.7, 0.4,
            ],
            pen_size: 2.0,
        })
        .unwrap(),
        "7839f89ea216cb46e6a069ae55e61da1dacce629bef364fe8ac4651c7cfd4d9d",
        "fourteen_turns",
    );
}
