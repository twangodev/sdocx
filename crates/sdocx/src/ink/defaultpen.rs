//! Saved DefaultPen geometry reconstructed from native RT AddPoint calls.
use super::path::{Cubic, P, Quad};
use crate::Point;

pub(super) struct DefaultInk {
    pub points: Vec<[f32; 3]>,
    /// Modeled cumulative counts per redrawLine return, including empty first
    /// and last returns. The six-point native witness validates this schedule;
    /// broader native source attribution remains unproven.
    pub redraw_ends: Vec<usize>,
    pub terminal_start: usize,
}

const MAX_INPUT_POINTS: usize = 100_000;

fn repeat(length: f32, width: i32) -> usize {
    let scaled = if width <= 5 {
        length * 0.5
    } else if width <= 10 {
        length / 3.0
    } else if width <= 15 {
        length * 0.25
    } else if width <= 20 {
        length / 5.0
    } else if width <= 30 {
        length / 6.0
    } else if width <= 40 {
        length / 7.0
    } else if width <= 55 {
        length * 0.125
    } else {
        length / 10.0
    };
    (scaled.trunc().max(2.0) as usize) + 1
}

const MAX_SAMPLES_PER_PATH: usize = 1_000_000;

fn count(length: f32, size: f32) -> Option<usize> {
    if !length.is_finite() || length < 0.0 {
        return None;
    }
    let count = repeat(length, size.trunc() as i32);
    (count <= MAX_SAMPLES_PER_PATH).then_some(count)
}
fn emit_cubic(out: &mut Vec<[f32; 3]>, points: [P; 4], size: f32) -> Option<()> {
    let path = Cubic::new(points);
    if path.length == 0.0 {
        return Some(()); // Native getPosTan fails for an empty path.
    }
    let count = count(path.length, size)?;
    if out.len().checked_add(count)? > MAX_SAMPLES_PER_PATH {
        return None;
    }
    let step = path.length / count as f32;
    let radius = (size * 0.5).max(1.0);
    let mut distance = 0.0_f32;
    for _ in 0..count {
        let p = path.at(distance);
        out.push([p.x, p.y, radius + 0.5]);
        distance += step;
    }
    Some(())
}

fn emit_quad(out: &mut Vec<[f32; 3]>, start: P, control: P, end: P, size: f32) -> Option<()> {
    let path = Quad::new(start, control, end);
    if path.length == 0.0 {
        return Some(()); // Native getPosTan fails for an empty path.
    }
    let count = count(path.length, size)?;
    if out.len().checked_add(count)? > MAX_SAMPLES_PER_PATH {
        return None;
    }
    let step = path.length / count as f32;
    let radius = (size * 0.5).max(1.0);
    let mut distance = 0.0_f32;
    for _ in 0..count {
        let p = path.at(distance);
        // DefaultPen RT stores the AddPoint radius with its native +0.5 bias.
        out.push([p.x, p.y, radius + 0.5]);
        distance += step;
    }
    Some(())
}

/// Reconstructs the observed saved-redraw profile for supported source context.
/// `source` comes from the native ObjectStroke RedrawPen constructor path:
/// DefaultPen's ObjectStroke overload calls MotionEvent(int, int, ...), which
/// delegates to MotionEvent(), zeroing its source field before GetSource reads
/// it. The pinned Drawing and saved-redraw captures both returned zero.
pub(super) fn saved_with_boundaries(
    points: &[Point],
    size: f32,
    tool: u32,
    source: u32,
) -> Option<DefaultInk> {
    if points.is_empty()
        || points.len() > MAX_INPUT_POINTS
        || !size.is_finite()
        || size < 0.0
        || size >= i32::MAX as f32
    {
        return None;
    }
    if !matches!(tool, 0..=4) {
        return None;
    }
    // Coordinates are bounded so float32 squared-distance calculations cannot
    // overflow: 8 * bound^2 is at most f32::MAX for any point pair.
    let coordinate_bound = (f64::from(f32::MAX) / 8.0).sqrt();
    if points.iter().any(|p| {
        !p.x.is_finite()
            || !p.y.is_finite()
            || p.x.abs() > coordinate_bound
            || p.y.abs() > coordinate_bound
            || !(p.x as f32).is_finite()
            || !(p.y as f32).is_finite()
    }) {
        return None;
    }
    if points.len() == 1 {
        return None; // The shipped ObjectStroke wrapper returns error 7 without AddPoint.
    }
    let input: Vec<P> = points.iter().copied().map(P::from).collect();
    let radius = (size * 0.5).max(1.0) + 0.5;
    let redraw_count = points.len().saturating_sub(2);
    if points.len() == 2 {
        return Some(DefaultInk {
            points: vec![[input[0].x, input[0].y, radius]],
            redraw_ends: Vec::new(),
            terminal_start: 0,
        });
    }
    // The start gate compares each historical event with the original down
    // position, so small movements can accumulate before the first accepted
    // event seeds the control point.
    let first_move = input[1..input.len() - 1]
        .iter()
        .position(|point| {
            let delta = point.sub(input[0]);
            delta.x.abs() >= 1.5 || delta.y.abs() >= 1.5
        })
        .map(|index| index + 1);
    let Some(first_move) = first_move else {
        return Some(DefaultInk {
            points: vec![[input[0].x, input[0].y, radius]],
            redraw_ends: vec![0; redraw_count],
            terminal_start: 0,
        });
    };
    let threshold = if tool == 1 || (tool == 2 && source == 0x1002) {
        50.0_f32
    } else {
        5.0_f32
    };
    let mut output = Vec::new();
    let mut redraw_ends = Vec::with_capacity(redraw_count);
    let mut alternate = true;
    let mut start = input[0];
    let mut control = input[first_move];
    let mut retained = input[first_move];
    let mut endpoint = input[first_move];
    let mut cubic_end = true;
    // RedrawPen calls redrawLine once for the initial historical event. The
    // captured six-point caller emits no AddPoint at that first return.
    redraw_ends.resize(first_move, 0);

    // RedrawPen visits all but the terminal event as history. The first
    // historical event seeds the drawable; later accepted events emit a
    // midpoint quadratic and advance its retained start/control state.
    for &next in &input[first_move + 1..input.len() - 1] {
        let previous = endpoint;
        let delta = next.sub(previous);
        if delta.x.abs() < 1.5 && delta.y.abs() < 1.5 {
            redraw_ends.push(output.len());
            continue;
        }
        let distance = delta.len();
        let accepted = if distance >= threshold {
            alternate = true;
            true
        } else {
            let prior = alternate;
            alternate = !alternate;
            !prior
        };
        if accepted {
            let midpoint = retained.mid(next);
            emit_quad(&mut output, start, control, midpoint, size)?;
            start = midpoint;
            control = next;
            retained = next;
        }
        cubic_end = alternate;
        endpoint = next;
        redraw_ends.push(output.len());
    }
    let terminal_start = output.len();
    let terminal = *input.last()?;
    if cubic_end {
        let midpoint = control.mid(terminal);
        emit_cubic(&mut output, [start, control, midpoint, terminal], size)?;
    } else {
        emit_quad(&mut output, start, control, terminal, size)?;
    }
    Some(DefaultInk {
        points: output,
        redraw_ends,
        terminal_start,
    })
}

#[cfg(test)]
fn saved(points: &[Point], size: f32, tool: u32, source: u32) -> Option<Vec<[f32; 3]>> {
    saved_with_boundaries(points, size, tool, source).map(|ink| ink.points)
}

/// Canonical-page admission for the native DefaultPen profile. The pinned
/// DefaultPen::SetAdvancedSetting is a no-op and GetStrokeDrawableGL always
/// constructs/reuses the same unsuffixed drawable. Saved geometry is observed
/// for tool types 0..=4; tools 1..=4 also have curve-on/off witnesses. Other
/// style/effect states fall back until their Drawing behavior is established.
pub(super) fn prepare(stroke: &crate::Stroke) -> Option<DefaultInk> {
    let rendering = stroke.rendering.as_ref()?;
    if rendering.pen_name.as_deref()? != "com.samsung.android.sdk.pen.pen.preload.DefaultPen"
        || !matches!(rendering.tool_type_raw, 0..=4)
        || rendering.properties.fixed_width
        || rendering.properties.replay_only
        || rendering.properties.eraser
        || rendering.properties.alpha_lock
        || rendering.properties.fixed_opacity
        || rendering.properties.rainbow_effect
        || rendering.properties.straighten
        || rendering.properties.reveal_mode
        || rendering.properties.top_layer_pen
        || rendering
            .style
            .stroke_type_raw
            .is_some_and(|value| value != 0)
        || rendering
            .style
            .color_type_raw
            .is_some_and(|value| value != 0)
        || rendering.style.fixed_width.is_some()
    {
        return None;
    }
    // The native Model defaults an omitted size to zero before Drawing clamps it.
    let size = rendering.style.pen_size.unwrap_or(0.0);
    if !size.is_finite() {
        return None;
    }
    // Native Drawing applies Pen::SetSize before selecting this drawable; its
    // recovered clamp is [0.4, 800].
    let size = size.clamp(0.4, 800.0);
    // The shipped ObjectStroke overload creates this event natively, and its
    // Base default constructor initializes source to zero. That differs from
    // tool-2's source-0x1002 threshold branch.
    let source = 0;
    let ink = saved_with_boundaries(
        &stroke.points,
        size,
        u32::from(rendering.tool_type_raw),
        source,
    )?;
    Some(ink)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn assert_native_disks(coordinates: &[(f64, f64)], width: f32, tool: u32, expected: &str) {
        let points: Vec<_> = coordinates.iter().map(|&(x, y)| Point { x, y }).collect();
        let disks = saved(&points, width, tool, 0).unwrap();
        assert_eq!(
            crate::ink::float_stream_sha256(disks.into_iter().flatten()),
            expected,
            "tool {tool}, width {width}, {coordinates:?}"
        );
    }

    #[test]
    fn saved_quadratic_samples_match_native_tool_and_width_variants() {
        assert_native_disks(
            &[(0., 0.), (10., 0.), (20., 0.), (30., 10.)],
            10.,
            1,
            "671037a8ed962d44401b86915e7a6361cd185db1491eff9e571c53a5c29e2475",
        );
        assert_native_disks(
            &[(0., 0.), (10., 0.), (20., 0.), (30., 10.)],
            10.,
            2,
            "a3196f40f93b27aa656049afd0b4f50297b5cd278ad3e38d31fd62224824cb92",
        );
        assert_native_disks(
            &[(0., 0.), (10., 0.), (20., 0.), (30., 10.)],
            10.,
            3,
            "a3196f40f93b27aa656049afd0b4f50297b5cd278ad3e38d31fd62224824cb92",
        );
        assert_native_disks(
            &[(0., 0.), (10., 0.), (20., 0.), (30., 10.)],
            20.,
            1,
            "1e46f5fce84e677ce98c778a4518e22135a73e683c418e30462c9ea1021f58b2",
        );
        assert_native_disks(
            &[
                (0., 0.),
                (10., 0.),
                (20., 0.),
                (80., 0.),
                (90., 10.),
                (100., 20.),
            ],
            10.,
            1,
            "8dd5e9379a25c441f9ac67a31acd6fadb9f01f46a5fa181060f4c0bd3fdf4248",
        );
        assert_native_disks(
            &[(0., 0.), (2., 0.), (4., 1.), (6., 0.)],
            10.,
            2,
            "c4585ff8d4f001022c8561cba51606c6c4306e7a6cd3a3b632e307144d43735c",
        );
        assert_native_disks(
            &[
                (0., 0.),
                (10., 0.),
                (25., 0.),
                (40., 10.),
                (70., 5.),
                (100., 20.),
            ],
            10.,
            2,
            "a1a500a11fabdd07275f74e28792ae06f8278651b0fe402995b0de0519aa1d21",
        );
        assert_native_disks(
            &[(0., 0.), (5., 0.), (16., 4.), (40., 12.)],
            11.5,
            3,
            "8a6e3e746d8a540a600235360695262c6ca16f940719ed7ca3cf1e54a03e55f8",
        );
        assert_native_disks(
            &[(0., 0.), (0., 0.), (0., 0.), (0., 0.)],
            10.,
            2,
            "b2654eddde7df9f4f5224eba751633de1f94b891ab2c0dced7ba163386b54675",
        );
        assert_native_disks(
            &[(0., 0.), (0., 0.), (0., 0.), (10., 0.)],
            10.,
            2,
            "b2654eddde7df9f4f5224eba751633de1f94b891ab2c0dced7ba163386b54675",
        );
        assert_native_disks(
            &[(0., 0.), (10., 0.)],
            10.,
            2,
            "b2654eddde7df9f4f5224eba751633de1f94b891ab2c0dced7ba163386b54675",
        );
        assert_native_disks(
            &[(0., 0.), (10., 0.), (20., 0.), (30., 10.)],
            10.,
            4,
            "a3196f40f93b27aa656049afd0b4f50297b5cd278ad3e38d31fd62224824cb92",
        );
        assert_native_disks(
            &[(0., 0.), (1., 0.), (2., 1.), (4., 2.)],
            4.,
            4,
            "ce1915640c5323d0694be3ae8eab6a0640f1268447f1e9a351e1accf55e7bad3",
        );
        assert!(saved(&[Point { x: 0., y: 0. }], 10., 2, 0).is_none());
    }

    #[test]
    fn gradual_movement_uses_native_initial_position_gate() {
        for (positions, expected) in [
            ([0., 1., 2., 3., 4.], &[0., 1.4699082, 2.7001355][..]),
            ([0., 0.5, 1., 1.4, 4.], &[0.][..]),
            ([0., 1., -1., 2., 3.], &[0., 1.2114228, 2.0221653][..]),
        ] {
            let points = positions.map(|x| Point { x, y: 0. });
            let disks = saved(&points, 10., 1, 0).unwrap();
            assert_eq!(disks.len(), expected.len());
            for ([x, y, radius], target) in disks.iter().zip(expected) {
                assert!((x - target).abs() < 1.0e-5);
                assert_eq!((*y, *radius), (0., 5.5));
            }
        }
    }

    #[test]
    fn movement_at_each_tool_threshold_starts_a_new_subdivision() {
        for (tool, boundary) in [(0, 15.), (1, 60.), (2, 15.), (3, 15.)] {
            for (delta, count) in [(-0.01, 39), (0., 40), (0.01, 40)] {
                let points = [
                    (0., 0.),
                    (10., 0.),
                    (boundary + delta, 0.),
                    (100., 25.),
                    (110., 30.),
                ]
                .map(|(x, y)| Point { x, y });
                assert_eq!(saved(&points, 10., tool, 0).unwrap().len(), count);
            }
        }
    }

    #[test]
    fn native_getrepeat_width_buckets_match_executed_helper() {
        for (width, count_at_twenty) in [
            (1, 11),
            (5, 11),
            (6, 7),
            (10, 7),
            (11, 6),
            (20, 5),
            (55, 3),
            (56, 3),
        ] {
            assert_eq!(
                [0., 0.1, 1., 4., 20.].map(|length| repeat(length, width)),
                [3, 3, 3, 3, count_at_twenty]
            );
        }
    }

    #[test]
    fn unsupported_context_is_not_mapped_to_an_approximation() {
        let points = [
            Point { x: 0.0, y: 0.0 },
            Point { x: 10.0, y: 0.0 },
            Point { x: 20.0, y: 0.0 },
            Point { x: 30.0, y: 10.0 },
        ];
        assert!(saved(&points, f32::NAN, 1, 0).is_none());
        assert!(saved(&points, -1.0, 1, 0).is_none());
        assert!(saved(&points, 10.0, 8, 0).is_none());
        assert!(saved(&points[..2], 10.0, 1, 0).is_some());
        let huge = [
            Point {
                x: f64::MAX,
                y: 0.0,
            },
            points[1],
            points[2],
        ];
        assert!(saved(&huge, 10.0, 1, 0).is_none());
        let nan = [
            Point {
                x: f64::NAN,
                y: 0.0,
            },
            points[1],
            points[2],
        ];
        assert!(saved(&nan, 10.0, 1, 0).is_none());
    }
}
