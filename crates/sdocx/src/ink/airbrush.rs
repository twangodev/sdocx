//! Samsung Notes AirBrush saved-stroke sampling.
//!
//! Production access is restricted to the explicit saved GLV2 adapter below;
//! its sampler and paint contract remain opt-in at the renderer.
use super::path::{P, Quad};

const MAX_POINTS: usize = 65_536;
const MAX_STAMPS: usize = 1_000_000;

/// Apply the captured AirBrush drawable color conversion to a raw ARGB value.
/// Keep the two f32 operations separate: the native code multiplies the alpha
/// byte by 50.0f, divides by 255.0f, truncates toward zero, then clamps the
/// output alpha to [3, 50]. The source RGB bytes pass through unchanged.
pub(super) fn saved_get_color(argb: u32) -> u32 {
    let source_alpha = (argb >> 24) as u8;
    let scaled_alpha = (source_alpha as f32 * 50.0_f32) / 255.0_f32;
    let truncated_alpha = scaled_alpha as i32;
    let output_alpha = truncated_alpha.clamp(3, 50) as u32;
    (argb & 0x00ff_ffff) | (output_alpha << 24)
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Runtime {
    /// drawPoint's native counter seed, captured from drawable state.
    pub counter_seed: u32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Input<'a> {
    /// Explicit MotionEvent history, including index zero.
    pub history: &'a [P],
    pub endpoint: P,
    pub size: f32,
    pub tool_type: i32,
    pub source: i32,
    pub runtime: Runtime,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stamp {
    /// RTV1 AddPoint record: x, y, sin(angle), cos(angle).
    pub values: [f32; 4],
}

#[derive(Clone, Debug, Default)]
pub(super) struct Output {
    pub stamps: Vec<Stamp>,
    /// Exclusive stamp count after each historical event's drawLine call.
    pub history_ends: Vec<usize>,
    /// Terminal endPen stamp range.
    pub terminal: std::ops::Range<usize>,
}

fn midpoint(a: P, b: P) -> P {
    a.mid(b)
}

/// Reconstruct the captured V1 saved redraw using the shared movement and
/// sampling state. V1 and V2 differ in PenData writeback; this output models
/// only their observed AddPoint stream, not those side effects.
pub(super) fn saved_redraw(input: Input<'_>) -> Option<Output> {
    saved_redraw_v2(V2Input {
        history: input.history,
        endpoint: input.endpoint,
        initial_position: *input.history.first()?,
        size: input.size,
        tolerance: input.size / 20.0,
        tool_type: input.tool_type,
        source: input.source,
        counter_seed: input.runtime.counter_seed,
    })
}

/// Source and drawable inputs for saved GLV2 redraw.
#[derive(Clone, Copy, Debug)]
struct V2Input<'a> {
    history: &'a [P],
    endpoint: P,
    initial_position: P,
    size: f32,
    tolerance: f32,
    tool_type: i32,
    source: i32,
    counter_seed: u32,
}

#[derive(Clone, Copy, Debug, Default)]
struct V2State {
    previous: P,
    midpoint: P,
    counter: u32,
    short_moves: u32,
    tolerance: f32,
    first_point: bool,       // drawable +248
    after_first_short: bool, // drawable +249
    alternate: bool,         // drawable +250
    source_mode: bool,       // drawable +251
    jitter: bool,            // drawable +252
}

const V2_SOURCE_STYLUS: i32 = 0x1002;
const V2_SHORT_MOVE_LIMIT: u32 = 3;
const V2_ALTERNATE_DISTANCE: f32 = 50.0;

fn v2_spacing(size: f32) -> Option<f32> {
    if !size.is_finite() || size <= 0.0 {
        return None;
    }
    // Native code truncates size to int before doubling and dividing by 20.
    let truncated = size.trunc() as i32 as f32;
    let spacing = (truncated + truncated) / 20.0;
    (spacing.is_finite() && spacing > 0.0).then_some(spacing)
}

fn v2_distance(a: P, b: P) -> f32 {
    a.sub(b).len()
}

fn v2_offset(point: &mut P, counter: u32, tolerance: f32) {
    match counter & 7 {
        0 => point.y -= tolerance,
        1 => point.y += tolerance,
        2 => point.x += tolerance,
        3 => point.x -= tolerance,
        4 => {
            point.x -= tolerance;
            point.y -= tolerance;
        }
        5 => {
            point.x += tolerance;
            point.y -= tolerance;
        }
        6 => {
            point.x -= tolerance;
            point.y += tolerance;
        }
        7 => {
            point.x += tolerance;
            point.y += tolerance;
        }
        _ => unreachable!(),
    }
}

fn v2_push_stamp(output: &mut Output, state: &mut V2State, mut point: P) -> Option<()> {
    if output.stamps.len() >= MAX_STAMPS {
        return None;
    }
    if state.jitter && v2_distance(point, state.previous) < state.tolerance {
        v2_offset(&mut point, state.counter, state.tolerance);
    }
    let degrees = (state.counter as f32) * 137.0_f32;
    let radians = ((degrees as f64 * std::f64::consts::PI) / 180.0) as f32;
    // Native conformance captures route sincosf through a host binary64 libm
    // callback, then round the sine and cosine lanes to float32.
    let sin = libm::sin(radians as f64) as f32;
    let cos = libm::cos(radians as f64) as f32;
    output.stamps.push(Stamp {
        values: [point.x, point.y, sin, cos],
    });
    state.counter = state.counter.wrapping_add(1);
    Some(())
}

fn v2_emit_path(
    output: &mut Output,
    state: &mut V2State,
    start: P,
    control: P,
    end: P,
    spacing: f32,
) -> Option<()> {
    if output.stamps.len() >= MAX_STAMPS
        || !spacing.is_finite()
        || spacing <= 0.0
        || ![start.x, start.y, control.x, control.y, end.x, end.y]
            .into_iter()
            .all(f32::is_finite)
    {
        return None;
    }
    let path = Quad::new(start, control, end);
    if !path.length.is_finite() || path.length <= 0.0 {
        // SmPath::getPosTan fails on an empty path, although the caller still
        // completes the drawable state update after this helper returns.
        return Some(());
    }
    let raw_repeats = (path.length / spacing).floor();
    if !raw_repeats.is_finite() || raw_repeats > (MAX_STAMPS - output.stamps.len()) as f32 {
        return None;
    }
    let repeats = (raw_repeats as usize).max(1);
    let distance_step = path.length / repeats as f32;
    let mut distance = 0.0_f32;
    for _ in 0..repeats {
        v2_push_stamp(output, state, path.at(distance))?;
        distance += distance_step;
    }
    Some(())
}

/// Execute the source-derived GLV2 movement gates for one historical point.
/// A `false` return represents a native early return before SmPath/AddPoint.
fn v2_draw_line(
    output: &mut Output,
    state: &mut V2State,
    current: P,
    spacing: f32,
) -> Option<bool> {
    let movement = v2_distance(current, state.previous);
    if !state.source_mode && movement < V2_ALTERNATE_DISTANCE {
        let was_alternate = state.alternate;
        state.alternate = !state.alternate;
        if was_alternate {
            return Some(false);
        }
    } else if movement >= V2_ALTERNATE_DISTANCE {
        state.alternate = true;
    }

    if movement < state.tolerance {
        state.short_moves = state.short_moves.wrapping_add(1);
        if state.short_moves != V2_SHORT_MOVE_LIMIT {
            return Some(false);
        }
        state.short_moves = 0;
        state.after_first_short = true;
        state.jitter = true;
    } else {
        state.jitter = false;
        state.short_moves = 0;
        if state.source_mode && !state.after_first_short {
            state.previous = current;
            state.after_first_short = true;
            return Some(false);
        }
    }

    let start = state.midpoint;
    let next_midpoint = midpoint(state.previous, current);
    // Native drawLine moves to the prior midpoint, curves through the old
    // previous point, and ends at the midpoint between previous and current.
    // endPen alone uses the current event endpoint as its quadratic end.
    v2_emit_path(output, state, start, state.previous, next_midpoint, spacing)?;
    state.midpoint = next_midpoint;
    state.previous = current;
    state.first_point = false;
    state.after_first_short = false;
    Some(true)
}

fn v2_end_pen(output: &mut Output, state: &mut V2State, endpoint: P, spacing: f32) -> Option<()> {
    if state.first_point {
        return v2_push_stamp(output, state, state.previous);
    }
    v2_emit_path(
        output,
        state,
        state.midpoint,
        state.previous,
        endpoint,
        spacing,
    )
}

fn saved_redraw_v2(input: V2Input<'_>) -> Option<Output> {
    let V2Input {
        history,
        endpoint,
        initial_position,
        size,
        tolerance,
        tool_type,
        source,
        counter_seed: _counter_seed,
    } = input;
    let spacing = v2_spacing(size)?;
    if history.is_empty()
        || history.len() > MAX_POINTS
        || ![
            endpoint.x,
            endpoint.y,
            initial_position.x,
            initial_position.y,
        ]
        .into_iter()
        .all(f32::is_finite)
        || history
            .iter()
            .any(|point| !point.x.is_finite() || !point.y.is_finite())
    {
        return None;
    }

    if !tolerance.is_finite() || tolerance <= 0.0 {
        return None;
    }
    let source_mode =
        !(tool_type == 2 && source == V2_SOURCE_STYLUS) && tool_type != 1 && tool_type != 3;
    let mut state = V2State {
        // RedrawPen replaces the constructor/runtime position with history[0]
        // before its historical drawLine loop.
        previous: history[0],
        midpoint: history[0],
        counter: 0, // RedrawPen resets +232 regardless of the pre-call seed.
        short_moves: 0,
        // RedrawPen overwrites +244 with saved size / 20 before processing.
        tolerance: size / 20.0_f32,
        first_point: true,
        after_first_short: true,
        alternate: false,
        source_mode,
        jitter: false,
    };
    let mut output = Output::default();
    for &current in history.iter().skip(1) {
        v2_draw_line(&mut output, &mut state, current, spacing)?;
        output.history_ends.push(output.stamps.len());
    }
    output.terminal.start = output.stamps.len();
    v2_end_pen(&mut output, &mut state, endpoint, spacing)?;
    output.terminal.end = output.stamps.len();
    Some(output)
}

/// Captured saved redraw version, shared by source and paint admission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SavedVersion {
    V1,
    V2,
}

/// Minimal saved GLV1/GLV2 output consumed by the production texture renderer.
#[derive(Clone, Debug)]
pub(crate) struct SavedOutput {
    pub(crate) rows: Vec<[f32; 4]>,
    pub(crate) sample_ends: Vec<usize>,
    pub(crate) terminal: std::ops::Range<usize>,
    pub(crate) rt_size: u32,
    pub(crate) native_argb: u32,
}

/// Reconstruct only the captured empty or `2;` saved ObjectStroke GLV2 paths.
/// Saved playback derives MotionEvent source zero in the native wrapper; each
/// redraw initializes fresh V2 state and resets its stamp counter.
#[cfg(test)]
pub(crate) fn saved_v2_from_stroke(stroke: &crate::Stroke) -> Option<SavedOutput> {
    saved_from_stroke(stroke, SavedVersion::V2)
}

pub(crate) fn saved_from_stroke(
    stroke: &crate::Stroke,
    version: SavedVersion,
) -> Option<SavedOutput> {
    let rendering = stroke.rendering.as_ref()?;
    let settings_supported = match version {
        SavedVersion::V1 => matches!(rendering.advanced_settings.as_deref(), None | Some("1;")),
        SavedVersion::V2 => matches!(
            rendering.advanced_settings.as_deref(),
            Some("") | Some("2;")
        ),
    };
    if !settings_supported
        || !rendering.properties.compressed
        || !(matches!(rendering.tool_type_raw, 0 | 2 | 3)
            || (version == SavedVersion::V2 && rendering.tool_type_raw == 1))
    {
        return None;
    }
    let source_argb = super::saved_airbrush_argb_with_extra_tools(stroke, true)?;
    let raw_size = rendering.style.pen_size?;
    if !raw_size.is_finite() {
        return None;
    }
    let size = raw_size.clamp(0.4, 800.0);
    let rt_size = size as u32;
    if rt_size == 0 {
        return None;
    }
    let count = stroke.points.len();
    if !(2..=MAX_POINTS).contains(&count)
        || stroke.pressures.len() != count
        || stroke.timestamps.len() != count
        || stroke.tilts.len() != count
        || stroke.orientations.len() != count
    {
        return None;
    }
    if stroke
        .pressures
        .iter()
        .chain(&stroke.tilts)
        .chain(&stroke.orientations)
        .any(|value| !(*value as f32).is_finite())
        || stroke
            .timestamps
            .iter()
            .any(|value| i32::try_from(*value).is_err())
    {
        return None;
    }
    let points: Vec<P> = stroke
        .points
        .iter()
        .map(|point| P {
            x: point.x as f32,
            y: point.y as f32,
        })
        .collect();
    if points
        .iter()
        .any(|point| !point.x.is_finite() || !point.y.is_finite())
    {
        return None;
    }
    let output = match version {
        SavedVersion::V1 => {
            saved_redraw(Input {
                history: &points[..count - 1],
                endpoint: *points.last()?,
                size,
                // V1 Drawing controls for tools 0, 2 and 3 share this stream.
                tool_type: 2,
                source: 0,
                runtime: Runtime { counter_seed: 0 },
            })?
        }
        SavedVersion::V2 => saved_redraw_v2(V2Input {
            history: &points[..count - 1],
            endpoint: *points.last()?,
            initial_position: points[0],
            size,
            tolerance: size / 20.0,
            tool_type: i32::from(rendering.tool_type_raw),
            source: 0,
            counter_seed: 0,
        })?,
    };
    if output.stamps.len() > MAX_STAMPS
        || output.history_ends.len() != count.saturating_sub(2)
        || output.history_ends.windows(2).any(|ends| ends[0] > ends[1])
        || output
            .history_ends
            .last()
            .is_some_and(|end| *end > output.stamps.len())
        || output.terminal.start > output.terminal.end
        || output.terminal.end != output.stamps.len()
    {
        return None;
    }
    let rows = output
        .stamps
        .into_iter()
        .map(|stamp| stamp.values)
        .collect();
    Some(SavedOutput {
        rows,
        sample_ends: output.history_ends,
        terminal: output.terminal,
        rt_size,
        native_argb: saved_get_color(source_argb),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ink::float_stream_sha256;
    use sha2::{Digest, Sha256};

    #[test]
    fn v1_replay_boundaries_match_native_calls() {
        // Native MotionEvent redraw captures, including empty drawLine calls:
        let curve = [(0., 0.), (8., 5.), (16., 0.), (24., -5.)].map(|(x, y)| P { x, y });
        let short = std::array::from_fn::<_, 8, _>(|i| P {
            x: i as f32 * 0.0625,
            y: 0.,
        });
        for (history, endpoint, size, source, ends, terminal) in [
            (
                &curve[..],
                P { x: 32., y: 0. },
                10.,
                0,
                vec![4, 4, 20],
                20..32,
            ),
            (
                &short[..],
                P { x: 0.5, y: 0. },
                14.,
                0,
                vec![0, 0, 1, 1, 1, 2, 2],
                2..3,
            ),
            (
                &short[..],
                P { x: 0.5, y: 0. },
                14.,
                4098,
                vec![0, 0, 0, 0, 1, 1, 1],
                1..2,
            ),
        ] {
            let output = saved_redraw(Input {
                history,
                endpoint,
                size,
                tool_type: 2,
                source,
                runtime: Runtime { counter_seed: 0 },
            })
            .unwrap();
            assert_eq!(output.history_ends, ends);
            assert_eq!(output.terminal, terminal);
        }
    }

    #[test]
    fn v1_two_point_stationary_drawing_matches_native_stamp() {
        let point = P {
            x: 128.453_13,
            y: 128.515_63,
        };
        let output = saved_redraw(Input {
            history: &[point],
            endpoint: point,
            size: 3.144,
            tool_type: 2,
            source: 0,
            runtime: Runtime { counter_seed: 0 },
        })
        .unwrap();
        let rows: Vec<_> = output.stamps.iter().map(|stamp| stamp.values).collect();
        assert_eq!(rows, [[point.x, point.y, 0.0, 1.0]]);
    }

    fn stamp_digest(stamps: &[Stamp]) -> String {
        float_stream_sha256(stamps.iter().flat_map(|stamp| stamp.values))
    }

    #[test]
    fn v1_saved_strokes_match_native_stamps() {
        for (tool_type, size, points, expected) in [
            (
                1,
                10.0,
                [[0.0, 0.0], [20.0, 0.0], [40.0, 0.0]],
                "80375fcd1614a9ebe5637fb23658d2badf37d79f822f1ade51bef4697620819a",
            ),
            (
                1,
                6.0,
                [[0.0, 0.0], [12.0, 9.0], [24.0, 18.0]],
                "88035ee8b7c7dab64cbccbf1b7db248311d8f6f2361ca7498afd8e05a7f6ceab",
            ),
            (
                2,
                14.0,
                [[-5.0, 4.0], [7.0, 4.0], [19.0, 4.0]],
                "7dc8c858af8818b40467e60500048d74f14dfdfe7e3d0596707445b7df7e8241",
            ),
        ] {
            let points = points.map(|[x, y]| P { x, y });
            let output = saved_redraw(Input {
                history: &points[..2],
                endpoint: points[2],
                size,
                tool_type,
                source: 0,
                runtime: Runtime { counter_seed: 0 },
            })
            .unwrap();
            assert_eq!(stamp_digest(&output.stamps), expected);
        }
    }

    #[test]
    #[expect(
        clippy::excessive_precision,
        reason = "use exact native sample coordinates"
    )]
    fn v2_tool_motion_streams_match_native_drawing() {
        let points = [
            (128.453125, 128.515625),
            (131.453125, 129.015625),
            (134.453125, 130.515625),
            (137.453125, 133.015625),
            (140.453125, 136.515625),
        ]
        .map(|(x, y)| P { x, y });
        for (tool_type, expected) in [
            (
                1,
                "3eb0ebce121bce0970f53914f36705b6361e43f3166a4ade442fbbcb21e01a2a",
            ),
            (
                2,
                "cdd3c234551c8798841253275b6f01ea42a8174c0a3cd87d61499f17064d2315",
            ),
        ] {
            let output = saved_redraw_v2(V2Input {
                history: &points[..4],
                endpoint: points[4],
                initial_position: points[0],
                size: 3.144,
                tolerance: 3.144 / 20.0,
                tool_type,
                source: 0,
                counter_seed: 0,
            })
            .unwrap();
            assert_eq!(stamp_digest(&output.stamps), expected);
        }
    }

    #[test]
    fn saved_color_matches_native_for_every_alpha() {
        let observed: Vec<_> = (0..=255u32)
            .flat_map(|alpha| saved_get_color((alpha << 24) | 0x6cdd8f).to_be_bytes())
            .collect();
        assert_eq!(
            format!("{:x}", Sha256::digest(observed)),
            "8ddc6036842dbe737cf54bee84eb29583c8c9dff4e5c0fe7dac8b3b099bbec40"
        );
    }

    #[test]
    fn stationary_v2_redraw_emits_a_single_terminal_stamp() {
        let point = P { x: 0., y: 0. };
        let output = saved_redraw_v2(V2Input {
            history: &[point],
            endpoint: point,
            initial_position: point,
            size: 14.,
            tolerance: 0.7,
            tool_type: 2,
            source: 0,
            counter_seed: 0,
        })
        .unwrap();
        assert!(output.history_ends.is_empty());
        assert_eq!(output.terminal, 0..1);
        assert_eq!(
            output.stamps,
            [Stamp {
                values: [0., 0., 0., 1.]
            }]
        );
    }
}
