//! Bounded SimpleBrush saved-ObjectStroke geometry reconstruction.
//!
//! This is a numeric geometry oracle only. It does not model the shader,
//! color upload, blending, GPU pixels, or SVG/PDF rendering.

use super::path::{P, Quad};

#[derive(Clone, Copy)]
struct EdgePair([P; 2]);

fn midpoint(a: P, b: P) -> P {
    a.mid(b)
}

fn pressure_step(previous: f32, input: f32, tool_type: i32) -> f32 {
    let requested = if tool_type == 1 { 0.5 } else { input };
    requested.max(previous * 0.9).min(previous * 1.1).min(1.0)
}

fn half_width(size: f32, pressure: f32) -> f32 {
    size.mul_add(pressure, size) * 0.5
}

// Source CurveStyle::setValue (SimpleBrush DSO RVA 0x1c408) computes both
// endpoint offsets in float32. Preserve the fused multiply-add sites and the
// scalar multiply order from that source routine.
fn offset_edges(point: P, dx: f32, dy: f32, width: f32, determinant: f32) -> [P; 2] {
    let dx_squared = dx * dx;
    let length_squared = (-dy).mul_add(-dy, dx_squared);
    let length = length_squared.sqrt();
    let negative_dot = (-dy).mul_add(point.y, (-point.x) * dx);
    let half_width = width * 0.5;

    let edge = |offset: f32| {
        let scaled_offset = offset.mul_add(length, determinant);
        let x_term = scaled_offset * dy;
        let y_term = scaled_offset * (-dx);
        P {
            x: (-dx).mul_add(negative_dot, x_term) / length_squared,
            y: (-dy).mul_add(negative_dot, y_term) / length_squared,
        }
    };

    [edge(-half_width), edge(half_width)]
}

// setValue stores the midpoint of its previous/current endpoint edge pairs.
fn set_value_edges(previous: P, current: P, old_width: f32, new_width: f32) -> EdgePair {
    let dx = current.x - previous.x;
    let dy = current.y - previous.y;
    // setValue computes this line determinant once from the previous point
    // and reuses it for both endpoint offsets (RVA 0x1c460 and 0x1c534).
    let determinant = (-previous.y).mul_add(dx, previous.x * dy);
    let old_edges = offset_edges(previous, dx, dy, old_width, determinant);
    let new_edges = offset_edges(current, dx, dy, new_width, determinant);
    EdgePair([
        midpoint(old_edges[0], new_edges[0]),
        midpoint(old_edges[1], new_edges[1]),
    ])
}

// drawLine and endPen measure the stored cross-section as the next path's
// start width. The subtraction and FMA order matches the source helper.
fn edge_pair_width(pair: EdgePair) -> f32 {
    let dy = pair.0[0].y - pair.0[1].y;
    let dx = pair.0[0].x - pair.0[1].x;
    dx.mul_add(dx, dy * dy).sqrt()
}

fn get_repeat(length: f32, width: f32) -> Result<u32, &'static str> {
    let scaled = if width <= 5.0 {
        length * 0.5
    } else if width <= 10.0 {
        length / 3.0
    } else if width <= 15.0 {
        length * 0.25
    } else if width <= 20.0 {
        length / 5.0
    } else if width <= 30.0 {
        length / 6.0
    } else if width <= 40.0 {
        length / 7.0
    } else if width <= 55.0 {
        length * 0.125
    } else {
        length / 10.0
    };
    if !scaled.is_finite() || scaled < 0.0 || scaled >= u32::MAX as f32 {
        return Err("invalid SimpleBrush path length");
    }
    (scaled as u32)
        .max(2)
        .checked_add(1)
        .ok_or("SimpleBrush repeat overflow")
}

fn append_path(
    curve: &Quad,
    start_width: f32,
    end_width: f32,
    out: &mut Vec<[f32; 3]>,
    max_samples: usize,
) -> Result<(), &'static str> {
    if !curve.length.is_finite()
        || curve.length <= 0.0
        || !start_width.is_finite()
        || !end_width.is_finite()
        || start_width <= 0.0
        || end_width <= 0.0
    {
        return Err("invalid SimpleBrush path geometry");
    }
    let repeat = get_repeat(curve.length, start_width.min(end_width))?;
    let count = usize::try_from(repeat)
        .map_err(|_| "SimpleBrush repeat overflow")?
        .checked_add(1)
        .ok_or("SimpleBrush repeat overflow")?;
    let total = out
        .len()
        .checked_add(count)
        .ok_or("SimpleBrush sample overflow")?;
    if total > max_samples {
        return Err("SimpleBrush sample budget exceeded");
    }
    out.try_reserve(count)
        .map_err(|_| "SimpleBrush sample allocation failed")?;
    let distance_step = curve.length / repeat as f32;
    let width_step = (end_width - start_width) / repeat as f32;
    // Native drawPath and endPen add 1 before accumulating the width step.
    let (mut distance, mut width_plus_one) = (0.0_f32, start_width + 1.0);

    for _ in 0..=repeat {
        let point = curve.at(distance);
        let radius = width_plus_one * 0.5;
        // RT AddPoint stores radius + 0.5 in its third float lane.
        let radius_plus_half = radius + 0.5;
        if !point.x.is_finite()
            || !point.y.is_finite()
            || !radius_plus_half.is_finite()
            || radius_plus_half <= 0.0
        {
            return Err("invalid SimpleBrush sample geometry");
        }
        out.push([point.x, point.y, radius_plus_half]);
        distance += distance_step;
        width_plus_one += width_step;
    }
    Ok(())
}

/// Inputs must already be in the native geometry space. This routine does not
/// derive coordinates, curve flags, or tool types from serialized metadata.
pub(crate) struct NativeInput<'a> {
    pub(crate) points: &'a [[f32; 2]],
    pub(crate) pressures: &'a [f32],
    pub(crate) size: f32,
    pub(crate) tool_type: i32,
    pub(crate) curve_enabled: bool,
    pub(crate) max_samples: usize,
}

pub(crate) fn generate(input: NativeInput<'_>) -> Result<Vec<[f32; 3]>, &'static str> {
    let NativeInput {
        points,
        pressures,
        size,
        tool_type,
        curve_enabled,
        max_samples,
    } = input;
    if !curve_enabled || points.len() < 2 || points.len() != pressures.len() {
        return Err("unsupported SimpleBrush input shape");
    }
    // Each accepted input segment emits samples. Bound source work before
    // allocating or measuring curves, even if the caller supplies no budget.
    if points.len() > max_samples.saturating_add(1) {
        return Err("SimpleBrush sample budget exceeded");
    }
    if points.iter().flatten().any(|v| !v.is_finite())
        || pressures
            .iter()
            .any(|p| !p.is_finite() || !(0.0..=1.0).contains(p))
    {
        return Err("invalid SimpleBrush points or pressures");
    }
    if !size.is_finite() || size <= 0.0 {
        return Err("invalid pen size");
    }

    if points.len() > 2 && matches!(tool_type, 0..=3) {
        let mut accepted_points = Vec::with_capacity(points.len());
        let mut accepted_pressures = Vec::with_capacity(points.len());
        accepted_points.push(points[0]);
        accepted_pressures.push(pressures[0]);
        let mut skipped = false;
        for index in 1..points.len() {
            let previous = *accepted_points.last().unwrap();
            let current = points[index];
            if (current[0] - previous[0]).abs() < 1.5 && (current[1] - previous[1]).abs() < 1.5 {
                if index == points.len() - 1 {
                    if accepted_points.len() == 1 {
                        if max_samples == 0 {
                            return Err("SimpleBrush sample budget exceeded");
                        }
                        let pressure = if tool_type == 1 {
                            0.5
                        } else {
                            accepted_pressures[0]
                        };
                        let width = half_width(size, pressure).max(1.0);
                        return Ok(vec![[points[0][0], points[0][1], width * 0.5 + 0.5]]);
                    }
                    return generate_with_terminal(
                        &accepted_points,
                        &accepted_pressures,
                        size,
                        tool_type,
                        max_samples,
                        Some((current, pressures[index])),
                    );
                }
                skipped = true;
            } else {
                accepted_points.push(current);
                accepted_pressures.push(pressures[index]);
            }
        }
        if skipped {
            return generate(NativeInput {
                points: &accepted_points,
                pressures: &accepted_pressures,
                size,
                tool_type,
                curve_enabled,
                max_samples,
            });
        }
    }

    generate_with_terminal(points, pressures, size, tool_type, max_samples, None)
}

fn generate_with_terminal(
    points: &[[f32; 2]],
    pressures: &[f32],
    size: f32,
    tool_type: i32,
    max_samples: usize,
    short_terminal: Option<([f32; 2], f32)>,
) -> Result<Vec<[f32; 3]>, &'static str> {
    let mut previous_pressure = if tool_type == 1 {
        0.5
    } else {
        pressures[0].min(1.0)
    };
    let mut previous_width = half_width(size, previous_pressure).max(1.0);
    if points.len() == 2
        && matches!(tool_type, 0..=3)
        && (points[1][0] - points[0][0]).abs() < 1.5
        && (points[1][1] - points[0][1]).abs() < 1.5
    {
        if max_samples == 0 {
            return Err("SimpleBrush sample budget exceeded");
        }
        return Ok(vec![[
            points[0][0],
            points[0][1],
            previous_width * 0.5 + 0.5,
        ]]);
    }

    let mut edge_pair = None;
    let mut samples = Vec::new();

    for index in 1..points.len() {
        let previous = P {
            x: points[index - 1][0],
            y: points[index - 1][1],
        };
        let current = P {
            x: points[index][0],
            y: points[index][1],
        };
        if (current.x - previous.x).abs() < 1.5 && (current.y - previous.y).abs() < 1.5 {
            return Err("SimpleBrush drawLine movement is below the native gate");
        }

        let pressure = pressure_step(previous_pressure, pressures[index], tool_type);
        let next_width = half_width(size, pressure);
        let mean_width = (previous_width + next_width) * 0.5;
        let (start, control, end) = if index == 1 {
            (previous, previous, midpoint(previous, current))
        } else {
            let prior = P {
                x: points[index - 2][0],
                y: points[index - 2][1],
            };
            (
                midpoint(prior, previous),
                previous,
                midpoint(previous, current),
            )
        };
        let curve = Quad::new(start, control, end);
        let start_width = if index == 1 {
            mean_width
        } else {
            edge_pair
                .map(edge_pair_width)
                .ok_or("missing source-derived cross-section")?
        };
        append_path(&curve, start_width, mean_width, &mut samples, max_samples)?;

        edge_pair = Some(set_value_edges(
            previous,
            current,
            previous_width,
            next_width,
        ));
        previous_pressure = pressure;
        previous_width = next_width;
    }

    let last = points.len() - 1;
    let terminal_pressure = pressure_step(
        previous_pressure,
        short_terminal.map_or(pressures[last], |(_, pressure)| pressure),
        tool_type,
    );
    let terminal_width = half_width(size, terminal_pressure);
    let terminal_start_width = edge_pair
        .map(edge_pair_width)
        .ok_or("missing terminal source-derived cross-section")?;
    let a = P {
        x: points[last - 1][0],
        y: points[last - 1][1],
    };
    let b = P {
        x: points[last][0],
        y: points[last][1],
    };
    let end = short_terminal.map_or(b, |(point, _)| P {
        x: point[0],
        y: point[1],
    });
    let curve = Quad::new(midpoint(a, b), a, end);
    append_path(
        &curve,
        terminal_start_width,
        terminal_width,
        &mut samples,
        max_samples,
    )?;
    Ok(samples)
}

/// Geometry in explicitly supplied native coordinates, with the source color.
pub(crate) struct PreparedStroke {
    pub(crate) samples: Vec<[f32; 3]>,
    pub(crate) color: crate::Color,
}

#[derive(Clone, Copy)]
pub(crate) enum Profile {
    HostV25,
    TwoPixelsPerPageUnit,
}

/// Reconstruct saved-stroke geometry from points in native coordinates.
pub(crate) fn prepare_native_stroke(
    stroke: &crate::Stroke,
    profile: Profile,
    max_samples: usize,
) -> Result<PreparedStroke, &'static str> {
    let two_pixels_per_page_unit = matches!(profile, Profile::TwoPixelsPerPageUnit);
    let rendering = stroke.rendering.as_ref().ok_or("missing stroke metadata")?;
    let p = rendering.properties;
    if rendering.pen_name.as_deref() != Some("com.samsung.android.sdk.pen.pen.preload.Brush")
        || !matches!(
            rendering.advanced_settings.as_deref(),
            None | Some("") | Some("1;")
        )
        || !matches!(rendering.tool_type_raw, 0..=3)
        || (rendering.tool_type_raw == 1 && !two_pixels_per_page_unit)
        || !p.compressed
        || p.replay_only
        || p.stylus_channels
        || p.eraser
        || p.fixed_width
        || p.millisecond_timestamps
        || p.top_layer_pen
        || p.alpha_lock
        || p.generated
        || p.fixed_opacity
        || p.rainbow_effect
        || p.straighten
        || p.reveal_mode
        || !p.binary_added
        || !matches!(rendering.style.stroke_type_raw, None | Some(0))
        || !matches!(rendering.style.color_type_raw, None | Some(0))
    {
        return Err("unsupported SimpleBrush stroke metadata or channels");
    }
    let size = rendering.style.pen_size.ok_or("missing pen size")?;
    if !(3.0..=32.0).contains(&size) || stroke.pen_width.to_bits() != size.to_bits() {
        return Err("unsupported SimpleBrush size");
    }
    let max_points = if rendering.tool_type_raw == 2 {
        320
    } else {
        256
    };
    if !(2..=max_points).contains(&stroke.points.len())
        || stroke.pressures.len() != stroke.points.len()
    {
        return Err("unsupported SimpleBrush sample shape");
    }
    let count = stroke.points.len();
    if !(stroke.timestamps.is_empty() || stroke.timestamps.len() == count)
        || !stroke.tilts.is_empty()
        || !stroke.orientations.is_empty()
    {
        return Err("unsupported SimpleBrush channels");
    }
    let exact_float = |v: f64| -> Result<f32, &'static str> {
        let f = v as f32;
        if !v.is_finite() || f64::from(f) != v {
            return Err("sample is not a finite exact f32");
        }
        Ok(f)
    };
    let points = stroke
        .points
        .iter()
        .map(|p| Ok([exact_float(p.x)?, exact_float(p.y)?]))
        .collect::<Result<Vec<_>, &'static str>>()?;
    let pressures = stroke
        .pressures
        .iter()
        .map(|&p| exact_float(p))
        .collect::<Result<Vec<_>, _>>()?;
    // The 2x size-8..20 public profile has native short-terminal controls;
    // retain the earlier conservative terminal gate for 1x and size 3.
    if rendering.tool_type_raw == 0
        && (!((4.0..=32.0).contains(&size)
            || (two_pixels_per_page_unit
                && (points.len() == 3 || ((4..=128).contains(&points.len()) && size == 3.0))
                && (3.0..=32.0).contains(&size)))
            || !(2..=if two_pixels_per_page_unit { 256 } else { 128 }).contains(&points.len())
            || ((!two_pixels_per_page_unit || size < 4.0)
                && points.len() > 2
                && points.windows(2).last().is_some_and(|pair| {
                    (pair[1][0] - pair[0][0]).abs() < 1.5 && (pair[1][1] - pair[0][1]).abs() < 1.5
                })
                && (!(3..=4).contains(&points.len())
                    || ((points[1][0] - points[0][0]).abs() < 1.5
                        && (points[1][1] - points[0][1]).abs() < 1.5))))
    {
        return Err("unsupported SimpleBrush tool 0 input");
    }
    let stored_argb = rendering.style.color_argb;
    let color = stroke
        .color
        .or_else(|| {
            stored_argb.map(|argb| crate::Color {
                r: (argb >> 16) as u8,
                g: (argb >> 8) as u8,
                b: argb as u8,
            })
        })
        .ok_or("missing SimpleBrush color")?;
    let samples = generate(NativeInput {
        points: &points,
        pressures: &pressures,
        size,
        tool_type: i32::from(rendering.tool_type_raw),
        curve_enabled: true,
        max_samples,
    })?;
    Ok(PreparedStroke { samples, color })
}

#[cfg(test)]
mod tests {
    use super::{NativeInput, Profile::HostV25, generate, prepare_native_stroke};
    use crate::{BoundingBox, Point, Stroke, StrokeProperties, StrokeRendering, StrokeStyle};
    use sha2::{Digest, Sha256};

    fn geometry_digest(input: NativeInput<'_>) -> String {
        let mut digest = Sha256::new();
        for sample in generate(input).unwrap().into_iter().flatten() {
            digest.update(sample.to_le_bytes());
        }
        format!("{:x}", digest.finalize())
    }

    #[test]
    fn folded_long_strokes_match_complete_native_geometry() {
        let heights = [0, 2, 5, 7, 8, 7, 5, 2];
        for (count, size, reverse, expected) in [
            (
                129,
                20.0,
                false,
                "c7476bef7931a849a86812b61ea73505a15539e800c08c352a2b39642eb32ed4",
            ),
            (
                256,
                8.0,
                true,
                "3982e7ea072fec02f78999db3d4ef60388a4412006652f4493a767d446987848",
            ),
        ] {
            let mut points: Vec<_> = (0..count)
                .map(|i| {
                    [
                        25.0 + (i % 64) as f32,
                        35.0 + (i / 64) as f32 * 18.0 + heights[i % 8] as f32,
                    ]
                })
                .collect();
            let mut pressures: Vec<_> = (0..count).map(|i| [0.25, 0.5, 0.75, 1.0][i % 4]).collect();
            if reverse {
                points.reverse();
                pressures.reverse();
            }
            let actual = geometry_digest(NativeInput {
                points: &points,
                pressures: &pressures,
                size,
                tool_type: 2,
                curve_enabled: true,
                max_samples: 32_768,
            });
            assert_eq!(actual, expected, "{count}-point native geometry");
        }
    }

    #[test]
    fn tool_and_segment_boundaries_match_native_geometry() {
        let cases = [
            (
                0,
                &[[10., 10.], [20., 10.], [30., 20.], [25., 35.], [40., 40.]][..],
                &[0.2, 0.5, 0.8, 0.4, 0.7][..],
                8.,
                "bdfb0079abdcbb4f95f80985a991742e5a7c3286c42c9882522f981f1663d8fd",
            ),
            (
                3,
                &[[0., 0.], [10., 0.], [20., 5.]],
                &[0.75, 0.25, 1.],
                8.,
                "d49b9e5cca72de8db2a3842d9550dda4ce378b281c9b1f3fe0a05e1535263578",
            ),
            (
                1,
                &[[32., 32.], [33.499996, 32.], [38., 36.], [38., 36.]],
                &[0.1, 0.9, 0.2, 0.8],
                8.,
                "2ba4a564845162159d76f94ab02758a4e190ece3b2a2ea94b438c625dc5ec216",
            ),
            (
                1,
                &[[32., 32.], [33.5, 32.], [38., 36.], [38., 36.]],
                &[0.1, 0.9, 0.2, 0.8],
                8.,
                "59673e97440e0a67e25c7fe4ea4dd9b983ce242f64a3937b69bfa193ab2db4f1",
            ),
            (
                1,
                &[[32., 32.], [33.500004, 32.], [38., 36.], [38., 36.]],
                &[0.1, 0.9, 0.2, 0.8],
                8.,
                "138536bbc828acc9129b796476c630da07f948e8a346887096e4df4c01ff7ad6",
            ),
            (
                1,
                &[[32., 32.], [32.25, 32.], [32.5, 32.]],
                &[0.1, 0.9, 0.2],
                8.,
                "994c0c9bac4f501ea066ae7633a2351b4fa6642de9d0f7aff8aaa089d764c22e",
            ),
            (
                1,
                &[[32., 32.], [32.25, 32.], [32.5, 32.]],
                &[0.1, 0.9, 0.2],
                12.,
                "901865934af46e3b4b11ab3a7699bce2fb58d71312a71c4f1c5e7a00cbde602c",
            ),
            (
                1,
                &[[32., 32.], [32.25, 32.]],
                &[0.1, 0.9],
                8.,
                "994c0c9bac4f501ea066ae7633a2351b4fa6642de9d0f7aff8aaa089d764c22e",
            ),
            (
                1,
                &[[32., 32.], [38., 36.], [38.5, 36.25]],
                &[0.1, 0.9, 0.2],
                8.,
                "589dbf917e203def27057628806e5d5e573890ed4a993cf22f5074376ad5f546",
            ),
            (
                2,
                &[[0., 0.], [10., 0.], [10., 0.], [29., 11.]],
                &[0.5, 0.25, 0.75, 0.4],
                8.,
                "f8a4aab126cf909142f963b3d31f9176e30b378678e3fcc651789ca2052f25ad",
            ),
            (
                2,
                &[[0., 0.], [10., 0.], [11., 1.], [29., 11.]],
                &[0.5, 0.25, 0.75, 0.4],
                8.,
                "f8a4aab126cf909142f963b3d31f9176e30b378678e3fcc651789ca2052f25ad",
            ),
            (
                2,
                &[[0., 0.], [1., 1.], [10., 0.], [29., 11.]],
                &[0.5, 0.25, 0.75, 0.4],
                8.,
                "3dec597513d772b9976bd14900ae741f8d3aec82d94ec4b25e5ddb8193038c6b",
            ),
        ];
        for (tool_type, points, pressures, size, expected) in cases {
            assert_eq!(
                geometry_digest(NativeInput {
                    points,
                    pressures,
                    size,
                    tool_type,
                    curve_enabled: true,
                    max_samples: 1000
                }),
                expected
            );
        }
    }

    #[test]
    fn two_point_short_pressure_and_budget_match_native() {
        for (points, pressures, size, expected) in [
            ([[4., 4.], [4., 4.]], [0., 0.], 8., [4., 4., 2.5]),
            ([[4., 4.], [4., 4.]], [1., 1.], 16., [4., 4., 8.5]),
            ([[4., 4.], [4., 4.01]], [1., 0.], 8., [4., 4., 4.5]),
        ] {
            let input = |max_samples| NativeInput {
                points: &points,
                pressures: &pressures,
                size,
                tool_type: 2,
                curve_enabled: true,
                max_samples,
            };
            assert_eq!(generate(input(1)).unwrap(), [expected]);
            assert!(generate(input(0)).is_err());
        }
    }

    #[test]
    fn bounded_generator_rejects_exhausted_and_invalid_inputs() {
        let points = [[0., 0.], [10., 0.], [20., 5.]];
        let pressures = [0.5, 0.25, 0.75];
        let input = |budget| NativeInput {
            points: &points,
            pressures: &pressures,
            size: 8.,
            tool_type: 2,
            curve_enabled: true,
            max_samples: budget,
        };
        assert!(generate(input(13)).is_err());
        assert_eq!(generate(input(14)).unwrap().len(), 14);
        let mut invalid = input(14);
        invalid.size = f32::NAN;
        assert!(generate(invalid).is_err());
        let invalid_points = [[0., 0.], [f32::INFINITY, 0.], [20., 5.]];
        let mut invalid = input(14);
        invalid.points = &invalid_points;
        assert!(generate(invalid).is_err());
        let terminal_points = [[0., 0.], [10., 0.], [20., 5.], [21., 6.]];
        let terminal_pressures = [0.5, 0.25, 0.75, 0.4];
        let terminal = |budget| NativeInput {
            points: &terminal_points,
            pressures: &terminal_pressures,
            size: 4.,
            tool_type: 2,
            curve_enabled: true,
            max_samples: budget,
        };
        assert!(generate(terminal(17)).is_err());
        assert_eq!(generate(terminal(18)).unwrap().len(), 18);
        let huge_points = [[0., 0.], [f32::MAX, 0.], [20., 5.]];
        let mut invalid = input(14);
        invalid.points = &huge_points;
        assert!(generate(invalid).is_err());
    }

    fn saved_stroke() -> Stroke {
        let size = 8.0;
        Stroke {
            rendering: Some(StrokeRendering {
                metadata: None,
                pen_name: Some("com.samsung.android.sdk.pen.pen.preload.Brush".into()),
                advanced_settings: Some(String::new()),
                tool_type_raw: 2,
                properties: StrokeProperties {
                    // Synthetic saved property bit 0, also the native curve flag.
                    compressed: true,
                    replay_only: false,
                    stylus_channels: false,
                    eraser: false,
                    fixed_width: false,
                    millisecond_timestamps: false,
                    top_layer_pen: false,
                    alpha_lock: false,
                    binary_added: true,
                    generated: false,
                    fixed_opacity: false,
                    rainbow_effect: false,
                    straighten: false,
                    reveal_mode: false,
                },
                style: StrokeStyle {
                    pen_size: Some(size),
                    ..StrokeStyle::default()
                },
            }),
            bbox: BoundingBox::default(),
            points: [[0., 0.], [10., 0.], [20., 5.]]
                .map(|[x, y]| Point { x, y })
                .into(),
            pressures: vec![0.5, 0.25, 0.75],
            timestamps: vec![],
            tilts: vec![],
            orientations: vec![],
            color: None,
            pen_width: size,
        }
    }

    #[test]
    fn single_point_native_controls_remain_outside_profile() {
        let mut stroke = saved_stroke();
        stroke.rendering.as_mut().unwrap().style.color_argb = Some(0x80402010);
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_ok());
        stroke.points.truncate(1);
        stroke.pressures.truncate(1);
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_err());
    }
    #[test]
    fn production_adapter_enforces_profile_and_color() {
        let mut stroke = saved_stroke();
        stroke.rendering.as_mut().unwrap().advanced_settings = None;
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_err());
        stroke.rendering.as_mut().unwrap().style.color_argb = Some(0x80402010);
        let prepared = prepare_native_stroke(&stroke, HostV25, 1000).unwrap();
        assert_eq!(
            prepared.color,
            crate::Color {
                r: 0x40,
                g: 0x20,
                b: 0x10
            }
        );
        assert_eq!(prepared.samples.len(), 14);
        assert!(prepare_native_stroke(&stroke, HostV25, 1).is_err());
        stroke.color = Some(crate::Color { r: 1, g: 2, b: 3 });
        stroke.rendering.as_mut().unwrap().style.color_argb = None;
        assert_eq!(
            prepare_native_stroke(&stroke, HostV25, 1000).unwrap().color,
            stroke.color.unwrap()
        );
        stroke.rendering.as_mut().unwrap().advanced_settings = Some(String::new());
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_ok());
        stroke.rendering.as_mut().unwrap().advanced_settings = Some("1;".into());
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_ok());
        stroke.rendering.as_mut().unwrap().advanced_settings = Some("2;".into());
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_err());
        stroke.rendering.as_mut().unwrap().advanced_settings = None;
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(4.0);
        stroke.pen_width = 4.0;
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_ok());
        stroke.points.push(crate::Point { x: 29.0, y: 11.0 });
        stroke.pressures.push(f64::from(0.4_f32));
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_ok());
    }

    #[test]
    fn tool0_admission_bounds_remain_conservative() {
        let mut stroke = saved_stroke();
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.advanced_settings = None;
        rendering.tool_type_raw = 0;
        rendering.style.color_argb = Some(0x80402010);
        stroke.points = (0..16)
            .map(|i| crate::Point {
                x: f64::from(i * 8),
                y: 0.,
            })
            .collect();
        stroke.pressures = vec![0.5; 16];
        stroke.timestamps.clear();
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_ok());
        stroke.points.push(crate::Point { x: 128., y: 0. });
        stroke.pressures.push(0.5);
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_ok());
        stroke.points.truncate(3);
        stroke.pressures.truncate(3);
        stroke.points[1].x = 0.5;
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_ok());
        stroke.points[2].x = 1.0;
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_err());
        stroke.points.push(crate::Point { x: 1.25, y: 0. });
        stroke.pressures.push(0.5);
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_err());
        stroke.points[1].x = f64::from(f32::from_bits(1.5_f32.to_bits() - 1));
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_err());
        stroke.points[1].x = 1.5;
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_ok());
        stroke.points.truncate(3);
        stroke.pressures.truncate(3);
        stroke.points[2].x = 16.0;
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(20.0);
        stroke.pen_width = 20.0;
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_ok());
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(32.0);
        stroke.pen_width = 32.0;
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_ok());
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(33.0);
        stroke.pen_width = 33.0;
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_err());
        stroke.points.truncate(2);
        stroke.pressures.truncate(2);
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(32.0);
        stroke.pen_width = 32.0;
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_ok());
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(13.0);
        stroke.pen_width = 13.0;
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_ok());
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(33.0);
        stroke.pen_width = 33.0;
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_err());
    }

    #[test]
    fn production_size_range_is_bounded_and_finite() {
        let mut stroke = saved_stroke();
        stroke.rendering.as_mut().unwrap().advanced_settings = None;
        stroke.rendering.as_mut().unwrap().style.color_argb = Some(0x80402010);
        for (size, accepted) in [
            (2.99, false),
            (3.0, true),
            (4.0, true),
            (5.5, true),
            (20.0, true),
            (24.0, true),
            (28.0, true),
            (32.0, true),
            (32.01, false),
            (f32::NAN, false),
            (f32::INFINITY, false),
        ] {
            stroke.rendering.as_mut().unwrap().style.pen_size = Some(size);
            stroke.pen_width = size;
            assert_eq!(
                prepare_native_stroke(&stroke, HostV25, 1000).is_ok(),
                accepted,
                "size {size}"
            );
        }
    }

    #[test]
    fn public_stroke_adapter_rejects_unsupported_inputs() {
        let mut stroke = saved_stroke();
        stroke.color = Some(crate::Color { r: 1, g: 2, b: 3 });
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_ok());

        let mut malformed = stroke.clone();
        malformed.pressures.pop();
        assert!(prepare_native_stroke(&malformed, HostV25, 1000).is_err());
        let mut malformed = stroke.clone();
        malformed.points[0].x = f64::NAN;
        assert!(prepare_native_stroke(&malformed, HostV25, 1000).is_err());
        let mut malformed = stroke.clone();
        malformed.tilts.push(0.);
        assert!(prepare_native_stroke(&malformed, HostV25, 1000).is_err());
        let mut malformed = stroke.clone();
        malformed.rendering.as_mut().unwrap().properties.compressed = false;
        assert!(prepare_native_stroke(&malformed, HostV25, 1000).is_err());
        stroke.rendering.as_mut().unwrap().tool_type_raw = 1;
        assert!(prepare_native_stroke(&stroke, HostV25, 1000).is_err());
        assert!(prepare_native_stroke(&stroke, super::Profile::TwoPixelsPerPageUnit, 1000).is_ok());
    }
}
