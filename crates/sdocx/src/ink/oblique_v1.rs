//! Bounded model of the selected Oblique GLV1 saved sampler.
//!
//! This covers selected synthetic saved-caller and edge witnesses with the
//! native short-path threshold for each tool type, including curve-disabled,
//! duplicate, alternating, and stress paths. It does not establish arbitrary
//! stroke histories, input decoding, or renderer state.

use super::oblique::scaled_repeat_count;
use super::path::{P, Quad};

const MAX_SAMPLES: usize = 1_000_000;
const MAX_INPUT_POINTS: usize = 65_536;
const MIN_DELTA: f32 = 1.5;
const SHORT_PATH_DEFAULT: f32 = 5.0;
const TOOL1_SHORT_PATH: f32 = 50.0;

fn repeat_count(size: f32, length: f32) -> Option<usize> {
    let scaled = scaled_repeat_count(size, length)?;
    // Native converts the scaled value with FCVTZS into a signed W register.
    // Keep conversion overflow outside this bounded finite domain.
    if !scaled.is_finite() || scaled >= i32::MAX as f32 {
        return None;
    }
    let count = (scaled.trunc().max(2.0) as usize).checked_add(10)?;
    (count <= MAX_SAMPLES).then_some(count)
}

enum SamplePhase {
    Redraw,
    Terminal,
}

impl SamplePhase {
    fn distances(
        self,
        size: f32,
        length: f32,
        emission_budget: usize,
    ) -> Option<impl ExactSizeIterator<Item = f32>> {
        let repeats = repeat_count(size, length)?;
        let samples = match self {
            Self::Redraw => repeats,
            Self::Terminal => repeats.checked_add(1)?,
        };
        if samples > emission_budget {
            return None;
        }
        let step = length / repeats as f32;
        let mut distance = 0.0;
        Some((0..samples).map(move |_| {
            let current = distance;
            distance += step;
            current
        }))
    }
}

fn quadratic_samples(
    start: P,
    control: P,
    end: P,
    size: f32,
    phase: SamplePhase,
    emission_budget: usize,
) -> Option<Vec<P>> {
    let path = Quad::new(start, control, end);
    if path.length == 0.0 {
        return None;
    }
    let distances = phase.distances(size, path.length, emission_budget)?;
    Some(distances.map(|distance| path.at(distance)).collect())
}

fn line_path_samples(start: P, end: P, size: f32, emission_budget: usize) -> Option<Vec<P>> {
    let length = end.sub(start).len();
    if !length.is_finite() {
        return None;
    }
    // A zero-length native SmPath has no subdivision record and getPosTan
    // emits no sample. redrawLineNoCurve still makes its direct endpoint call.
    if length == 0.0 {
        return Some(Vec::new());
    }
    let distances = SamplePhase::Redraw.distances(size, length, emission_budget)?;
    let scale = 32767.0_f32 * f32::from_bits(0x3800_00fd);
    Some(
        distances
            .map(|distance| start.lerp(end, distance * scale / length))
            .collect(),
    )
}

struct Cubic {
    p: [P; 4],
    segments: Vec<(f32, u16)>,
    length: f32,
}

impl Cubic {
    fn new(p: [P; 4]) -> Self {
        let mut path = Self {
            p,
            segments: Vec::new(),
            length: 0.0,
        };
        path.split(p, 0, 32767);
        path
    }

    fn split(&mut self, p: [P; 4], t0: u16, t1: u16) {
        let along = |a: P, b: P, t: f32| P {
            x: (b.x - a.x).mul_add(t, a.x),
            y: (b.y - a.y).mul_add(t, a.y),
        };
        let one = along(p[0], p[3], f32::from_bits(0x3eaa_aaab));
        let two = along(p[0], p[3], f32::from_bits(0x3f2a_aaab));
        let flat = (p[1].x - one.x).abs().max((p[1].y - one.y).abs()) <= 0.5
            && (p[2].x - two.x).abs().max((p[2].y - two.y).abs()) <= 0.5;
        if t1 - t0 >= 1024 && !flat {
            let a = p[0].mid(p[1]);
            let b = p[1].mid(p[2]);
            let c = p[2].mid(p[3]);
            let d = a.mid(b);
            let e = b.mid(c);
            let f = d.mid(e);
            let mid = (t0 + t1) / 2;
            self.split([p[0], a, d, f], t0, mid);
            self.split([f, e, c, p[3]], mid, t1);
        } else {
            let next = self.length + p[0].sub(p[3]).len();
            if next > self.length {
                self.length = next;
                self.segments.push((next, t1));
            }
        }
    }

    fn at(&self, distance: f32) -> Option<P> {
        let i = self.segments.partition_point(|&(end, _)| end < distance);
        let i = i.min(self.segments.len().checked_sub(1)?);
        let (start, t0) = if i == 0 {
            (0.0, 0)
        } else {
            self.segments[i - 1]
        };
        let (end, t1) = self.segments[i];
        let scale = f32::from_bits(0x3800_00fd);
        let t0 = t0 as f32 * scale;
        let t1 = t1 as f32 * scale;
        let t = t0 + (distance - start) * (t1 - t0) / (end - start);
        let eval = |a: f32, b: f32, c: f32, d: f32| {
            if t == 0.0 {
                return a;
            }
            let x = (b - a).mul_add(t, a);
            let y = (c - b).mul_add(t, b);
            let z = (d - c).mul_add(t, c);
            let q = (y - x).mul_add(t, x);
            let r = (z - y).mul_add(t, y);
            (r - q).mul_add(t, q)
        };
        Some(P {
            x: eval(self.p[0].x, self.p[1].x, self.p[2].x, self.p[3].x),
            y: eval(self.p[0].y, self.p[1].y, self.p[2].y, self.p[3].y),
        })
    }
}

fn cubic_terminal_samples(
    start: P,
    control: P,
    end: P,
    size: f32,
    emission_budget: usize,
) -> Option<Vec<P>> {
    // endPen's curve branch uses cubicTo(start, control, midpoint(control,end), end).
    let path = Cubic::new([start, control, control.mid(end), end]);
    if path.length == 0.0 || !path.length.is_finite() || path.segments.is_empty() {
        return None;
    }
    let distances = SamplePhase::Terminal.distances(size, path.length, emission_budget)?;
    let mut samples = Vec::with_capacity(distances.len());
    for distance in distances {
        samples.push(path.at(distance)?);
    }
    Some(samples)
}

fn append_sampled_path(
    output: &mut Vec<(P, P)>,
    rt_previous: &mut P,
    samples: impl IntoIterator<Item = P>,
) -> Option<()> {
    for current in samples {
        if output.len() >= MAX_SAMPLES
            || !current.x.is_finite()
            || !current.y.is_finite()
            || !rt_previous.x.is_finite()
            || !rt_previous.y.is_finite()
        {
            return None;
        }
        output.push((*rt_previous, current));
        *rt_previous = current;
    }
    Some(())
}

fn append_direct_point(output: &mut Vec<(P, P)>, rt_previous: P, current: P) -> Option<()> {
    if output.len() >= MAX_SAMPLES
        || !rt_previous.x.is_finite()
        || !rt_previous.y.is_finite()
        || !current.x.is_finite()
        || !current.y.is_finite()
    {
        return None;
    }
    output.push((rt_previous, current));
    Some(())
}

pub(super) struct V1CallbackStream {
    pub(super) pairs: Vec<(P, P)>,
    /// Exclusive callback count at each native `redrawLine` return.
    pub(super) redraw_line_ends: Vec<usize>,
    #[cfg(test)]
    pub(super) redraw_line_rt: Vec<P>,
    pub(super) terminal_start: usize,
    #[cfg(test)]
    pub(super) terminal_end: usize,
    #[cfg(test)]
    pub(super) final_rt_previous: P,
}

/// Model the traced redrawLine/endPen state transitions for the selected V1
/// profile. Tool 1 uses the separately captured 50-unit short-path threshold;
/// the remaining native tool types use 5 units.
pub(super) fn prepare_selected_v1_stream(
    points: &[P],
    size: f32,
    curve_enabled: bool,
    tool_type: u32,
) -> Option<V1CallbackStream> {
    if points.len() < 2
        || points.len() > MAX_INPUT_POINTS
        || points.iter().any(|p| !p.x.is_finite() || !p.y.is_finite())
        || !size.is_finite()
        || size <= 0.0
    {
        return None;
    }
    // The native path arithmetic is f32. Reject source differences or lengths
    // that overflow before sampling or allocating the callback stream.
    if points.windows(2).any(|pair| {
        let dx = pair[1].x - pair[0].x;
        let dy = pair[1].y - pair[0].y;
        !dx.is_finite() || !dy.is_finite() || !dx.hypot(dy).is_finite()
    }) {
        return None;
    }
    let mut output = Vec::new();
    let mut redraw_line_ends = Vec::with_capacity(points.len() - 1);
    #[cfg(test)]
    let mut redraw_line_rt = Vec::with_capacity(points.len() - 1);
    let mut record_redraw_end = |callback_count, _rt_previous: P| {
        redraw_line_ends.push(callback_count);
        #[cfg(test)]
        redraw_line_rt.push(_rt_previous);
    };
    let mut rt_previous = *points.first()?;
    if !curve_enabled {
        for pair in points.windows(2) {
            let path_budget = MAX_SAMPLES.checked_sub(output.len())?.checked_sub(1)?;
            let samples = line_path_samples(pair[0], pair[1], size, path_budget)?;
            append_sampled_path(&mut output, &mut rt_previous, samples)?;
            // redrawLineNoCurve's direct endpoint draw is followed by an
            // explicit RT +344 update at 0x38f38–0x38f44.
            append_direct_point(&mut output, rt_previous, pair[1])?;
            rt_previous = pair[1];
            record_redraw_end(output.len(), rt_previous);
        }
        let terminal_start = output.len();
        // The no-curve endPen line is zero length at the final source point;
        // getPosTan fails, then the direct endpoint draw updates RT +344.
        append_direct_point(&mut output, rt_previous, *points.last()?)?;
        #[cfg(test)]
        let terminal_end = output.len();
        return (output.len() <= MAX_SAMPLES).then_some(V1CallbackStream {
            pairs: output,
            redraw_line_ends,
            #[cfg(test)]
            redraw_line_rt,
            terminal_start,
            #[cfg(test)]
            terminal_end,
            #[cfg(test)]
            final_rt_previous: rt_previous,
        });
    }
    let mut previous = points[0];
    let mut start = points[0];
    let mut control = points[0];
    let mut needs_control = true;
    let mut alternate = true;
    let mut last_accepted = points[0];
    let short_path = if tool_type == 1 {
        TOOL1_SHORT_PATH
    } else {
        SHORT_PATH_DEFAULT
    };

    for &current in points.iter().skip(1) {
        let delta = P {
            x: (current.x - previous.x).abs(),
            y: (current.y - previous.y).abs(),
        };
        if delta.x < MIN_DELTA && delta.y < MIN_DELTA {
            // Native returns before updating +124 for this coordinate gate.
            record_redraw_end(output.len(), rt_previous);
            continue;
        }
        let distance = current.sub(previous).len();
        if distance < short_path {
            let was_alternate = alternate;
            alternate = !alternate;
            if was_alternate {
                // Native still updates +124 at the common return tail.
                last_accepted = current;
                previous = current;
                record_redraw_end(output.len(), rt_previous);
                continue;
            }
        } else {
            alternate = true;
        }

        if needs_control {
            control = current;
            needs_control = false;
            previous = current;
            last_accepted = current;
            record_redraw_end(output.len(), rt_previous);
            continue;
        }

        let endpoint = control.mid(current);
        let path_budget = MAX_SAMPLES.checked_sub(output.len())?.checked_sub(1)?;
        let path_samples = quadratic_samples(
            start,
            control,
            endpoint,
            size,
            SamplePhase::Redraw,
            path_budget,
        )?;
        append_sampled_path(&mut output, &mut rt_previous, path_samples.iter().copied())?;
        // The saved V1 redraw loop passes the endpoint flag to each
        // redrawLine call. This direct endpoint AddPoint does not update RT
        // +344, which remains the last successful getPosTan sample.
        append_direct_point(&mut output, rt_previous, endpoint)?;
        // The next path starts at the last successful getPosTan position,
        // while the stored control advances to the raw current source point.
        if let Some(last) = path_samples.last() {
            start = *last;
        }
        control = current;
        previous = current;
        last_accepted = current;
        record_redraw_end(output.len(), rt_previous);
    }

    let terminal_start = output.len();
    if needs_control {
        // endPen's one-point fallback calls drawPoint directly and leaves
        // RT +344 unchanged.
        append_direct_point(&mut output, rt_previous, last_accepted)?;
    } else if alternate {
        let terminal_budget = MAX_SAMPLES.checked_sub(output.len())?;
        append_sampled_path(
            &mut output,
            &mut rt_previous,
            cubic_terminal_samples(start, control, *points.last()?, size, terminal_budget)?,
        )?;
    } else {
        let terminal_budget = MAX_SAMPLES.checked_sub(output.len())?;
        append_sampled_path(
            &mut output,
            &mut rt_previous,
            quadratic_samples(
                start,
                control,
                *points.last()?,
                size,
                SamplePhase::Terminal,
                terminal_budget,
            )?,
        )?;
    }
    (output.len() <= MAX_SAMPLES).then_some(V1CallbackStream {
        #[cfg(test)]
        terminal_end: output.len(),
        pairs: output,
        redraw_line_ends,
        #[cfg(test)]
        redraw_line_rt,
        terminal_start,
        #[cfg(test)]
        final_rt_previous: rt_previous,
    })
}

#[cfg(test)]
mod tests {
    use super::super::oblique::{
        DEFAULT_K, ObliqueRuntime, prepare_addpoint_stream_with_boundaries, triangle_stream_digest,
    };
    use super::*;

    #[test]
    fn curve_and_linear_redraw_preserve_native_duplicate_point_transitions() {
        let points = [
            (10.0, 20.0),
            (10.0, 20.0),
            (11.25, 21.25),
            (12.5, 22.5),
            (14.0, 22.5),
            (18.0, 22.5),
        ]
        .map(|(x, y)| P { x, y });
        for (curve, line_ends, terminal, final_x_bits, digest) in [
            (
                true,
                [0, 0, 0, 0, 0],
                0..15,
                0x418f_fffe,
                "4b44d5d4aaa70621c28178cd609309801e5b9fbb44d292fed71041c62afe8c3c",
            ),
            (
                false,
                [1, 14, 27, 40, 53],
                53..54,
                0x4190_0000,
                "d9ffa5bc3a952371cfb62c4fc5e4d3dbe1720dc89548a0c70e5e4a6ae1a7b490",
            ),
        ] {
            let stream = prepare_selected_v1_stream(&points, 4.0, curve, 0).unwrap();
            assert_eq!(stream.redraw_line_ends, line_ends);
            assert_eq!(stream.terminal_start..stream.terminal_end, terminal);
            assert_eq!(stream.final_rt_previous.x.to_bits(), final_x_bits);
            assert_eq!(stream.final_rt_previous.y, 22.5);
            let line_positions: Vec<_> = stream.redraw_line_rt.iter().map(|p| (p.x, p.y)).collect();
            if curve {
                assert_eq!(line_positions, [(10.0, 20.0); 5]);
            } else {
                assert_eq!(
                    line_positions,
                    points[1..].iter().map(|p| (p.x, p.y)).collect::<Vec<_>>()
                );
            }
            let runtime = ObliqueRuntime {
                k: DEFAULT_K,
                inverse_scale: [1.0, 1.0],
            };
            let mesh = prepare_addpoint_stream_with_boundaries(
                &stream.pairs,
                4,
                runtime,
                &stream.redraw_line_ends,
                stream.terminal_start,
            )
            .unwrap();
            assert_eq!(triangle_stream_digest(&mesh), digest);
        }
    }

    #[test]
    fn native_tool1_threshold_accepts_exact_fifty() {
        for (distance, expected_count) in [(49.999, 1), (50.0, 36), (50.001, 36)] {
            let points = [
                P::default(),
                P {
                    x: distance,
                    y: 0.0,
                },
            ];
            let modeled = prepare_selected_v1_stream(&points, 4.0, true, 1).unwrap();
            assert_eq!(modeled.pairs.len(), expected_count, "distance {distance}");
        }
    }

    #[test]
    fn repeat_count_follows_v1_native_width_bands() {
        // Branch thresholds and divisors come from V1 getRepeat at 0x39ebc.
        // The lengths here make each side of every width band observable.
        for (size, expected) in [
            (5.0, 70),
            (5.001, 50),
            (10.0, 50),
            (10.001, 40),
            (15.0, 40),
            (15.001, 34),
            (20.0, 34),
            (20.001, 25),
            (30.0, 25),
            (30.001, 27),
            (40.0, 27),
            (40.001, 23),
            (55.0, 23),
            (55.001, 22),
        ] {
            assert_eq!(repeat_count(size, 120.0).unwrap(), expected, "size {size}");
        }
        assert_eq!(repeat_count(4.0, 12.704_784).unwrap(), 16);
        assert_eq!(repeat_count(1.0, 20.0).unwrap(), 20);
        assert_eq!(repeat_count(56.0, 100.0).unwrap(), 20);
        assert_eq!(repeat_count(f32::NAN, 1.0), None);
    }

    #[test]
    fn asymmetric_terminal_cubic_preserves_native_length_and_positions() {
        let points =
            [(1.25, -3.5), (18.0, 72.0), (-42.0, 15.0), (96.0, 41.0)].map(|(x, y)| P { x, y });
        let path = Cubic::new(points);
        assert_eq!(path.length.to_bits(), 0x4308_51b8);
        for (distance_bits, x_bits, y_bits) in [
            (0x4188_51b8, 0x4082_d78f, 0x415a_0cae),
            (0x4288_51b8, 0x41e1_fc46, 0x4206_79e7),
            (0x4308_51b8, 0x42bf_fff0, 0x4223_fffa),
        ] {
            let point = path.at(f32::from_bits(distance_bits)).unwrap();
            assert_eq!([point.x.to_bits(), point.y.to_bits()], [x_bits, y_bits]);
        }
    }
}
