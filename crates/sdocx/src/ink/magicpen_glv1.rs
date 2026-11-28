//! Source model and bounded page preparation for MagicPen GLV1.
//!
//! Ordinary tool-2 curved and NoCurve sources reconstruct native stamps.
//! Vector paint remains an approximation; GLV2, SDK deserialization and
//! native per-view pixel coverage remain separate.

use super::path::{Cubic, P, Quad};
use std::ops::Range;

use crate::{BoundingBox, Point, Stroke};

const MAX_SOURCE_POINTS: usize = 100_000;
const MAX_OUTPUT_RECORDS: usize = 65_536;

pub(crate) struct PreparedMagicPenV1 {
    pub(crate) records: Vec<[u32; 3]>,
    pub(crate) points: Vec<Point>,
    pub(crate) radii: Vec<f32>,
    pub(crate) sample_ends: Vec<usize>,
    pub(crate) terminal_range: Range<usize>,
    pub(crate) bounds: BoundingBox,
    pub(crate) argb: u32,
}

pub(crate) fn prepare_source_v1(stroke: &Stroke) -> Option<PreparedMagicPenV1> {
    let rendering = stroke.rendering.as_ref()?;
    if rendering.pen_name.as_deref() != Some("com.samsung.android.sdk.pen.pen.preload.MagicPen")
        || !matches!(rendering.advanced_settings.as_deref(), None | Some("1;"))
        || rendering.tool_type_raw != 2
        // Model ApplyBinary restores omitted style fields 16/25 to zero;
        // its writer omits these fields when their native values are zero.
        || rendering.style.stroke_type_raw.unwrap_or(0) != 0
        || rendering.style.color_type_raw.unwrap_or(0) != 0
        || rendering.properties.replay_only
        || rendering.properties.eraser
        || rendering.properties.fixed_width
        || rendering.properties.top_layer_pen
        || rendering.properties.alpha_lock
        || rendering.properties.fixed_opacity
        || rendering.properties.rainbow_effect
        || rendering.properties.straighten
        || rendering.properties.reveal_mode
        || stroke.points.len() < 2
        || stroke.points.len() > MAX_SOURCE_POINTS
        || stroke.points.len() != stroke.pressures.len()
    {
        return None;
    }
    // Drawing selects GLV1 for null settings; ObjectStroke's omitted color
    // is opaque black. Keep those defaults local to native preparation.
    let argb = rendering.style.color_argb.unwrap_or(0xff00_0000);
    // ObjectStroke defaults an omitted saved size to zero; Pen::SetSize
    // applies the native 0.4 floor inside the source model.
    let size = rendering.style.pen_size.unwrap_or(0.0);
    if !size.is_finite()
        || stroke.points.iter().any(|point| {
            !point.x.is_finite()
                || !point.y.is_finite()
                || !(point.x as f32).is_finite()
                || !(point.y as f32).is_finite()
        })
        || stroke.pressures.iter().any(|pressure| {
            !pressure.is_finite()
                || !(*pressure as f32).is_finite()
                || !(0.0..=1.0).contains(&(*pressure as f32))
        })
    {
        return None;
    }

    // Bound worst-case source-derived sample growth before invoking the native
    // numeric model, which otherwise follows native repeat counts directly.
    let mut source_length = 0.0_f64;
    for pair in stroke.points.windows(2) {
        let dx = pair[1].x as f32 as f64 - pair[0].x as f32 as f64;
        let dy = pair[1].y as f32 as f64 - pair[0].y as f32 as f64;
        source_length += dx.hypot(dy);
    }
    let upper_records = source_length * 4.0 + stroke.points.len() as f64 * 8.0;
    if !upper_records.is_finite() || upper_records > MAX_OUTPUT_RECORDS as f64 {
        return None;
    }

    let points: Vec<[f32; 2]> = stroke
        .points
        .iter()
        .map(|point| [point.x as f32, point.y as f32])
        .collect();
    let pressure: Vec<f32> = stroke
        .pressures
        .iter()
        .map(|pressure| *pressure as f32)
        .collect();
    let emission = if rendering.properties.compressed {
        let emission = source_glv1_curve_trace(&points, &pressure, size);
        (
            emission.records,
            emission
                .source_event_ranges
                .into_iter()
                .map(|range| range.end)
                .collect(),
            emission.terminal_range,
        )
    } else {
        let emission = source_glv1_no_curve_trace(&points, &pressure, size);
        (
            emission.records,
            emission.sample_ends,
            emission.terminal_range,
        )
    };
    let (records, sample_ends, terminal_range) = emission;
    if records.is_empty()
        || records.len() > MAX_OUTPUT_RECORDS
        || sample_ends.len() != points.len()
        || sample_ends.first() != Some(&0)
        || sample_ends.windows(2).any(|pair| pair[0] > pair[1])
        || terminal_range.start > terminal_range.end
        || terminal_range.end != records.len()
        || sample_ends
            .last()
            .is_none_or(|&end| end > terminal_range.start && end != terminal_range.end)
    {
        return None;
    }
    let mut prepared_points = Vec::with_capacity(records.len());
    let mut radii = Vec::with_capacity(records.len());
    let mut bounds: Option<BoundingBox> = None;
    for [x, y, radius] in &records {
        let (x, y, radius) = (
            f32::from_bits(*x),
            f32::from_bits(*y),
            f32::from_bits(*radius),
        );
        if !x.is_finite() || !y.is_finite() || !radius.is_finite() || radius < 0.0 {
            return None;
        }
        prepared_points.push(Point {
            x: f64::from(x),
            y: f64::from(y),
        });
        radii.push(radius);
        let next = BoundingBox {
            x_min: f64::from(x - radius),
            y_min: f64::from(y - radius),
            x_max: f64::from(x + radius),
            y_max: f64::from(y + radius),
        };
        bounds = Some(bounds.map_or(next, |bounds| bounds.union(next)));
    }
    Some(PreparedMagicPenV1 {
        records,
        points: prepared_points,
        radii,
        sample_ends,
        terminal_range,
        bounds: bounds?,
        argb,
    })
}

#[derive(Clone, Copy)]
enum SourceCurve {
    Quad([P; 3]),
    Cubic([P; 4]),
}

struct CurvePath {
    curve: SourceCurve,
    from_width: f32,
    to_width: f32,
    terminal: bool,
    source_event_index: Option<usize>,
}

impl SourceCurve {
    fn length(self) -> f32 {
        match self {
            Self::Quad([a, b, c]) => Quad::new(a, b, c).length,
            Self::Cubic(p) => Cubic::new(p).length,
        }
    }

    fn at(self, distance: f32) -> P {
        match self {
            Self::Quad([a, b, c]) => Quad::new(a, b, c).at(distance),
            Self::Cubic(p) => Cubic::new(p).at(distance),
        }
    }
}

fn speed_factor(distance: f32) -> f32 {
    if distance < 4.2 {
        1.0
    } else if distance < 9.5 {
        0.6
    } else if distance >= 35.0 {
        0.2
    } else {
        ((distance - 9.5) / -25.5).mul_add(0.4, 0.4) + 0.2
    }
}

fn width_target(old: f32, size: f32, pressure: f32, factor: f32) -> f32 {
    let adjustment = if factor < 0.35 {
        pressure
    } else if factor < 0.7 {
        factor.mul_add(0.5, pressure * 1.5) * 0.5
    } else {
        (factor + pressure) * 0.5
    };
    let candidate = size.mul_add(adjustment, old) * 0.5;
    let delta = candidate - old;
    let limited = if delta > 2.0 {
        old + 2.0
    } else if delta < -2.0 {
        old - 2.0
    } else if candidate < old && old < 2.0 {
        old - 0.5
    } else {
        candidate
    };
    limited.max(size / 10.0)
}

fn terminal_width_target(old: f32, size: f32, pressure: f32, factor: f32) -> f32 {
    let candidate = if factor < 0.35 {
        size.mul_add(pressure, old) * 0.5
    } else if factor < 0.7 {
        let adjustment = factor.mul_add(0.5, pressure * 1.5);
        size.mul_add(adjustment * 0.5, old) * 0.5
    } else {
        let adjustment = pressure + factor;
        size.mul_add(adjustment * 0.5, old) * 0.5
    };
    end_pen_width_target(old, candidate, size)
}

fn end_pen_width_target(old: f32, candidate: f32, size: f32) -> f32 {
    let delta = candidate - old;
    let target = if delta > 6.0 {
        old + 6.0
    } else if delta < -6.0 {
        old - 6.0
    } else if candidate < old && old < 6.0 {
        old - 0.5
    } else {
        candidate
    };
    target.max(size / 10.0)
}

fn repeat_index(length: f32, interval: f32) -> usize {
    let scaled = if interval <= 5.0 {
        length * 0.5
    } else if interval <= 10.0 {
        length / 3.0
    } else if interval <= 15.0 {
        length * 0.25
    } else if interval <= 20.0 {
        length / 5.0
    } else if interval <= 30.0 {
        length / 6.0
    } else if interval <= 40.0 {
        length / 7.0
    } else if interval <= 55.0 {
        length * 0.125
    } else {
        length / 10.0
    };
    (scaled as usize).max(2) + 1
}

fn admit_source_events(
    points: &[[f32; 2]],
    pressure: &[f32],
) -> (Vec<[f32; 2]>, Vec<f32>, Vec<usize>) {
    assert_eq!(points.len(), pressure.len());
    if points.is_empty() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let mut admitted_points = vec![points[0]];
    let mut admitted_pressure = vec![pressure[0]];
    let mut source_indices = vec![0];
    for (source_index, (point, &point_pressure)) in points.iter().zip(pressure).enumerate().skip(1)
    {
        let previous = *admitted_points.last().unwrap();
        // Native source admission skips an event only when both axes are below 1.5.
        if (point[0] - previous[0]).abs() < 1.5 && (point[1] - previous[1]).abs() < 1.5 {
            continue;
        }
        admitted_points.push(*point);
        admitted_pressure.push(point_pressure);
        source_indices.push(source_index);
    }
    (admitted_points, admitted_pressure, source_indices)
}

fn source_point(p: [f32; 2]) -> P {
    P { x: p[0], y: p[1] }
}

// Curved replay metadata retains rejected events and the separate terminal suffix.
pub struct CurveEmission {
    pub records: Vec<[u32; 3]>,
    pub source_event_ranges: Vec<Range<usize>>,
    pub terminal_range: Range<usize>,
}

fn source_glv1_curve_trace(
    points: &[[f32; 2]],
    pressure: &[f32],
    source_size: f32,
) -> CurveEmission {
    assert!(points.len() >= 2 && points.len() == pressure.len());
    let raw_point_count = points.len();
    let raw_terminal = *points.last().unwrap();
    let raw_terminal_pressure = *pressure.last().unwrap();
    let (points, pressure, source_indices) = admit_source_events(points, pressure);
    if points.len() == 1 {
        // With no admitted move, native endPen emits a dot at the retained
        // initial point using the raw terminal pressure.
        let size = source_size.clamp(0.4, 800.0);
        let width = size * raw_terminal_pressure.mul_add(0.5, 0.5);
        return CurveEmission {
            records: vec![[
                points[0][0].to_bits(),
                points[0][1].to_bits(),
                (width * 0.5 + 0.5).to_bits(),
            ]],
            source_event_ranges: vec![0..0; raw_point_count],
            terminal_range: 0..1,
        };
    }
    if points.is_empty() {
        return CurveEmission {
            records: Vec::new(),
            source_event_ranges: vec![0..0; raw_point_count],
            terminal_range: 0..0,
        };
    }
    let raw_terminal_rejected = source_indices.last().copied() != Some(raw_point_count - 1);
    let size = source_size.clamp(0.4, 800.0);
    let p: Vec<_> = points.iter().copied().map(source_point).collect();
    let mut paths: Vec<CurvePath> = Vec::new();
    let mut width = size * pressure[1];
    let mut last_factor = 1.0_f32;
    if points.len() == 2 {
        if raw_terminal_rejected {
            // If the final raw event is rejected by redrawLine, native
            // endPen still closes the path at that raw endpoint and uses its
            // pressure while retaining the accepted point as control.
            let end = source_point(raw_terminal);
            let candidate = size.mul_add(raw_terminal_pressure.mul_add(0.25, 0.25), width * 0.5);
            let terminal = end_pen_width_target(width, candidate, size);
            paths.push(CurvePath {
                curve: SourceCurve::Quad([p[0], p[1], end]),
                from_width: width,
                to_width: terminal,
                terminal: true,
                source_event_index: None,
            });
        } else {
            // endPen adjusts the final width from its raw terminal pressure
            // even when the accepted source contains only two points.
            let terminal = terminal_width_target(width, size, raw_terminal_pressure, last_factor);
            paths.push(CurvePath {
                curve: SourceCurve::Quad([p[0], p[1], p[1]]),
                from_width: width,
                to_width: terminal,
                terminal: true,
                source_event_index: None,
            });
        }
    } else if points.len() == 3 {
        if raw_terminal_rejected {
            // redrawLine leaves the cached path start/control intact when the
            // raw final point fails admission; endPen closes that cubic at the
            // raw endpoint rather than the last admitted point.
            let terminal = terminal_width_target(width, size, raw_terminal_pressure, last_factor);
            paths.push(CurvePath {
                curve: SourceCurve::Cubic([
                    p[0],
                    p[1],
                    p[1].mid(source_point(raw_terminal)),
                    source_point(raw_terminal),
                ]),
                from_width: width,
                to_width: terminal,
                terminal: true,
                source_event_index: None,
            });
        } else {
            let distance = p[1].sub(p[2]).len();
            if distance < 1.5 {
                width = size * pressure[2];
                paths.push(CurvePath {
                    curve: SourceCurve::Quad([p[0], p[2], p[2]]),
                    from_width: width,
                    to_width: width,
                    terminal: true,
                    source_event_index: None,
                });
            } else {
                let c2 = p[1].mid(p[2]);
                let candidate = size.mul_add(pressure[2].mul_add(0.25, 0.25), width * 0.5);
                let terminal = end_pen_width_target(width, candidate, size);
                paths.push(CurvePath {
                    curve: SourceCurve::Cubic([p[0], p[1], c2, p[2]]),
                    from_width: width,
                    to_width: terminal,
                    terminal: true,
                    source_event_index: None,
                });
            }
        }
    } else {
        let mut previous_end = p[0];
        let mut control = p[1];
        let mut i = 3;
        while i < p.len() {
            let factor = speed_factor(p[i - 1].sub(p[i]).len());
            let target = width_target(width, size, pressure[i], factor);
            let end = control.mid(p[i]);
            paths.push(CurvePath {
                curve: SourceCurve::Quad([previous_end, control, end]),
                from_width: width,
                to_width: target,
                terminal: false,
                source_event_index: Some(source_indices[i]),
            });
            width = target;
            previous_end = end;
            control = p[i];
            last_factor = factor;
            i += 2;
        }
        let final_index = p.len() - 1;
        let terminal = terminal_width_target(width, size, raw_terminal_pressure, last_factor);
        let terminal_point = source_point(raw_terminal);
        if final_index % 2 == 0 {
            paths.push(CurvePath {
                curve: SourceCurve::Cubic([
                    previous_end,
                    control,
                    control.mid(terminal_point),
                    terminal_point,
                ]),
                from_width: width,
                to_width: terminal,
                terminal: true,
                source_event_index: None,
            });
        } else {
            paths.push(CurvePath {
                curve: SourceCurve::Quad([previous_end, control, terminal_point]),
                from_width: width,
                to_width: terminal,
                terminal: true,
                source_event_index: None,
            });
        }
    }

    let mut output = Vec::new();
    let mut source_event_ranges = vec![None; raw_point_count];
    let mut terminal_range = 0..0;
    for CurvePath {
        curve: path,
        from_width,
        to_width,
        terminal,
        source_event_index,
    } in paths
    {
        let path_start = output.len();
        let length = path.length();
        let repeat = repeat_index(length, from_width.min(to_width));
        let step = length / repeat as f32;
        let radius_step = (to_width * 0.5 - from_width * 0.5) / repeat as f32;
        let width_step = (to_width - from_width) / repeat as f32;
        let mut distance = 0.0_f32;
        let mut radius = from_width * 0.5;
        let mut current_width = from_width;
        for sample in 0..=repeat {
            let position = if sample == repeat
                && !raw_terminal_rejected
                && !matches!(path, SourceCurve::Cubic(_))
            {
                match path {
                    SourceCurve::Quad([_, _, end]) => end,
                    SourceCurve::Cubic([_, _, _, end]) => end,
                }
            } else if sample == repeat
                && terminal
                && (raw_terminal_rejected
                    || (points.len() > 3 && matches!(path, SourceCurve::Cubic(_))))
            {
                path.at(length)
            } else {
                path.at(distance)
            };
            // Native line callbacks are half-open and the end callback is
            // closed: each path owns its start, while only the final path
            // owns its endpoint. This also preserves the raw rejected final
            // endpoint supplied independently to endPen.
            if terminal || sample < repeat {
                let sample_width = if sample == repeat && !terminal {
                    to_width
                } else {
                    current_width
                };
                let stored = if points.len() == 3 {
                    radius + 0.5
                } else {
                    sample_width * 0.5 + 0.5
                };
                output.push([position.x.to_bits(), position.y.to_bits(), stored.to_bits()]);
            }
            distance += step;
            radius += radius_step;
            current_width += width_step;
        }
        let path_range = path_start..output.len();
        if terminal {
            terminal_range = path_range;
        } else if let Some(source_index) = source_event_index {
            source_event_ranges[source_index] = Some(path_range);
        }
    }
    let mut source_event_cursor = 0;
    let source_event_ranges = source_event_ranges
        .into_iter()
        .enumerate()
        .map(|(index, range)| {
            if index == 0 {
                return 0..0;
            }
            if let Some(range) = range {
                assert_eq!(range.start, source_event_cursor);
                source_event_cursor = range.end;
                range
            } else {
                source_event_cursor..source_event_cursor
            }
        })
        .collect();
    CurveEmission {
        records: output,
        source_event_ranges,
        terminal_range,
    }
}

struct NoCurveEmission {
    /// Complete XYZ float-bit records appended to RTV1.
    records: Vec<[u32; 3]>,
    /// Cumulative record counts after each raw source event; starts at zero.
    /// Rejected events repeat the previous count.
    sample_ends: Vec<usize>,
    /// Record range emitted by redrawEndPen_NoCurve.
    terminal_range: Range<usize>,
}

fn emit_no_curve_segment(
    output: &mut Vec<[u32; 3]>,
    start: [f32; 2],
    end: [f32; 2],
    from_width: f32,
    to_width: f32,
) {
    let a = source_point(start);
    let b = source_point(end);
    let delta = b.sub(a);
    let length = delta.len();
    let repeat = repeat_index(length, from_width.min(to_width));
    let distance_step = length / repeat as f32;
    let radius_step = (to_width * 0.5 - from_width * 0.5) / repeat as f32;
    let mut distance = 0.0_f32;
    let mut radius = from_width * 0.5;
    for _ in 0..repeat {
        let t_max = 32767.0_f32 * f32::from_bits(0x3800_00fd);
        let t = (distance * t_max) / length;
        let position = P {
            x: delta.x.mul_add(t, a.x),
            y: delta.y.mul_add(t, a.y),
        };
        output.push([
            position.x.to_bits(),
            position.y.to_bits(),
            (radius + 0.5).to_bits(),
        ]);
        distance += distance_step;
        radius += radius_step;
    }
}

fn source_glv1_no_curve_trace(
    points: &[[f32; 2]],
    pressure: &[f32],
    source_size: f32,
) -> NoCurveEmission {
    assert!(points.len() >= 2 && points.len() == pressure.len());
    let size = source_size.clamp(0.4, 800.0);
    let mut output = Vec::new();
    let mut sample_ends = vec![0];
    let mut accepted = points[0];
    // The first visible width is determined by the first moved point.
    let mut width = 0.0_f32;
    let mut started = false;
    for edge in 1..points.len() {
        let candidate = points[edge];
        let dx = (candidate[0] - accepted[0]).abs();
        let dy = (candidate[1] - accepted[1]).abs();
        if dx >= 1.5 || dy >= 1.5 {
            let target = size * pressure[edge].min(1.0);
            if !started {
                width = target;
                started = true;
            }
            emit_no_curve_segment(&mut output, accepted, candidate, width, target);
            accepted = candidate;
            width = target;
        }
        sample_ends.push(output.len());
    }

    let terminal_start = output.len();
    let terminal = *points.last().unwrap();
    if !started {
        // Native endPen's pending-init branch emits one point at the original
        // start coordinate, using terminal pressure for size * pressure * 0.5.
        let radius = (size * pressure.last().unwrap().min(1.0)) * 0.5;
        output.push([
            points[0][0].to_bits(),
            points[0][1].to_bits(),
            (radius + 0.5).to_bits(),
        ]);
    } else if terminal != accepted {
        let target = size * pressure.last().unwrap().min(1.0);
        emit_no_curve_segment(&mut output, accepted, terminal, width, target);
    }
    let terminal_end = output.len();
    NoCurveEmission {
        records: output,
        sample_ends,
        terminal_range: terminal_start..terminal_end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn record_digest(records: &[[u32; 3]]) -> String {
        let mut digest = Sha256::new();
        for word in records.iter().flatten() {
            digest.update(word.to_le_bytes());
        }
        format!("{:x}", digest.finalize())
    }

    #[test]
    fn terminal_pressure_and_rejected_raw_tail_match_native_words_and_ranges() {
        let two_point = source_glv1_curve_trace(&[[0.0, 0.0], [1.5, 0.0]], &[1.0, 0.0], 4.0);
        assert_eq!(
            two_point.records,
            vec![
                [0x0000_0000, 0x0000_0000, 0x3f00_0000],
                [0x3f55_5552, 0x0000_0000, 0x3f2a_aaab],
                [0x3faa_aaa9, 0x0000_0000, 0x3f55_5556],
                [0x3fc0_0000, 0x0000_0000, 0x3f80_0000],
            ],
            "captured native two-point reversed-pressure stream"
        );
        assert_eq!(two_point.source_event_ranges, vec![0..0, 0..0]);
        assert_eq!(two_point.terminal_range, 0..4);

        let rejected_tail = source_glv1_curve_trace(
            &[[0.0, 0.0], [3.0, 0.0], [6.0, 0.0], [6.5, 0.75]],
            &[0.1, 0.8, 0.2, 1.0],
            4.0,
        );
        assert_eq!(
            rejected_tail.records,
            vec![
                [0x0000_0000, 0x0000_0000, 0x4006_6666],
                [0x3fe7_cd1b, 0x3d4e_7711, 0x4009_999a],
                [0x4055_b249, 0x3e3e_22a4, 0x400c_cccc],
                [0x409e_5cff, 0x3edd_d125, 0x4010_0000],
                [0x40cf_fffd, 0x3f3f_fffa, 0x4013_3332],
            ],
            "captured native rejected-terminal cubic stream"
        );
        assert_eq!(rejected_tail.source_event_ranges, vec![0..0; 4]);
        assert_eq!(rejected_tail.terminal_range, 0..5);
    }

    #[test]
    fn curved_strokes_retain_native_event_boundaries_and_terminal_records() {
        for (points, pressure, size, sample_ends, terminal, digest) in [
            (
                &[[0.0, 0.0], [1.499, 0.0]][..],
                &[0.0, 1.0][..],
                10.0,
                &[0, 0][..],
                0..1,
                "b2654eddde7df9f4f5224eba751633de1f94b891ab2c0dced7ba163386b54675",
            ),
            (
                &[[0.0, 0.0], [1.5, 0.0]][..],
                &[0.0, 1.0][..],
                10.0,
                &[0, 0][..],
                0..4,
                "9e65d403e1cadd0f1dffcb4b47cf2611b4fdfa3e0fd88c0cac538364b5f53f2d",
            ),
            (
                &[
                    [0.0, 0.0],
                    [2.0, 1.0],
                    [4.0, 0.0],
                    [4.0, 0.0],
                    [4.4, 0.3],
                    [9.0, 2.0],
                    [14.0, 4.0],
                    [18.0, 2.0],
                    [18.7, 2.8],
                ][..],
                &[0.1, 0.2, 0.35, 0.5, 0.7, 0.85, 0.65, 0.55, 0.96][..],
                10.0,
                &[0, 0, 0, 0, 0, 3, 3, 8, 8][..],
                8..12,
                "94e0eedbe20a5638d518dcb98e4f4a903fbf113d32bbd6de2b6e3272c46e36ba",
            ),
            (
                &[[0.0, 0.0], [2.0, 0.0], [4.0, 0.0], [40.0, 0.0], [42.0, 0.0]][..],
                &[0.2, 0.3, 0.4, 0.5, 1.0][..],
                10.0,
                &[0, 0, 0, 11, 11][..],
                11..23,
                "222cf4a46d2d4e2508909a00d16a557737781601dc2acaaf8489d68ca8583048",
            ),
        ] {
            let emission = source_glv1_curve_trace(points, pressure, size);
            let ranges =
                std::iter::once(0..0).chain(sample_ends.windows(2).map(|pair| pair[0]..pair[1]));
            assert!(emission.source_event_ranges.into_iter().eq(ranges));
            assert_eq!(emission.terminal_range, terminal);
            assert_eq!(record_digest(&emission.records), digest);
        }
    }
    #[test]
    fn linear_strokes_retain_native_pressure_and_admission_boundaries() {
        for (points, pressure, size, sample_ends, terminal, digest) in [
            (
                &[[0.0, 0.0], [2.0, 0.0], [3.4999998, 0.0]][..],
                &[0.1, 0.4, 0.6][..],
                10.0,
                &[0, 3, 3][..],
                3..6,
                "03a54a549f5f2d690323ea8ce43c0c6f5662bb70c3268d2a8dd66d8196399f05",
            ),
            (
                &[[0.0, 0.0], [2.0, 0.0], [3.5, 0.0]][..],
                &[0.2, 0.4, 0.6][..],
                10.0,
                &[0, 3, 6][..],
                6..6,
                "9c979ed4edac2cd2536bab2955dd884c2e545b9a5d2bbaf6d01c34bf9075806b",
            ),
            (
                &[[0.0, 0.0], [2.0, 0.0], [2.0, 0.0]][..],
                &[0.2, 0.4, 0.6][..],
                10.0,
                &[0, 3, 3][..],
                3..3,
                "f386cc52b9951bbeb46308a52d12df6ddc52378c412ec99f03782f50afb54d30",
            ),
            (
                &[[0.0, 0.0], [0.5, 0.0], [2.0, 0.0]][..],
                &[0.1, 0.2, 0.7][..],
                10.0,
                &[0, 0, 3][..],
                3..3,
                "f1aa3daa88071773794a99c32fc703fbce0ec8d38838dcb5f7c6176dfbba0b48",
            ),
            (
                &[[0.0, 0.0], [24.26, 0.0], [48.52, 0.0]][..],
                &[0.1, 0.1, 0.1][..],
                800.0,
                &[0, 3, 6][..],
                6..6,
                "facc3a4477ce593e1dc9d96c889914359d1f2958bde794094f45d395e0a21dce",
            ),
        ] {
            let emission = source_glv1_no_curve_trace(points, pressure, size);
            assert_eq!(emission.sample_ends, sample_ends);
            assert_eq!(emission.terminal_range, terminal);
            assert_eq!(record_digest(&emission.records), digest);
        }
    }
}
