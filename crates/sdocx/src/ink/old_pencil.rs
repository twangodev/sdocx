//! Source-derived saved-stroke sampler for the shipped legacy `Pencil` GLV1.
//!
//! Bounded source model for the shipped legacy `Pencil` GLV1 saved-stroke
//! route, reusing the shared production SmPath implementation.
//!
//! Samsung Notes 4.4.45.37 Pencil DSO SHA256:
//! 39eb599262676ca5ec67b86e702b43474a04e9ca9677072f247b131222189df9.
//! Native Drawing capture SHA256:
//! dd739e33eb3a0ad4bfd8237976cae6162982f79d3d0bab84f77af0679a05eb06.
//! Synthetic fresh/cached stylus controls; no texture or pixel parity claim.

use super::path::{P, Quad};

const MAX_SOURCE_POINTS: usize = 65_536;
const MAX_OUTPUT_RECORDS: usize = 1_000_000;
const ATLAS_ROW_COUNT: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SavedPoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct SavedStroke<'a> {
    pub pen_name: &'a str,
    pub tool_type: i32,
    pub stroke_type: i32,
    pub curve_enabled: bool,
    pub points: &'a [SavedPoint],
    pub pressures: &'a [f32],
    pub size: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PencilStyleProfile {
    /// PencilData size used by the native PencilStrokeStyle.
    pub size: f32,
    /// drawPoint can replace its interpolated width with `*(PencilData + 12)`
    /// when byte `(PencilData + 9)` is nonzero. The V9 profile observed byte
    /// zero and width zero, so its test passes `None`.
    pub point_width_override: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SampledStroke {
    /// Exact observed AddPoint lane order: x, y, drawPoint-width / 2, row.
    pub records: Vec<[f32; 4]>,
    /// Cumulative output endpoint after each source-derived quadratic leg.
    pub leg_ends: Vec<usize>,
}

fn clamped_pressure(value: f32) -> f32 {
    value.min(1.0)
}

fn half_width(size: f32, pressure: f32) -> f32 {
    size.mul_add(clamped_pressure(pressure), size) * 0.5
}

#[allow(clippy::too_many_arguments)]
fn emit_leg(
    path: &Quad,
    old_half_width: f32,
    target_half_width: f32,
    point_width_override: Option<f32>,
    row_counter: &mut usize,
    records: &mut Vec<[f32; 4]>,
    leg_ends: &mut Vec<usize>,
    max_records: usize,
) -> Result<f32, &'static str> {
    let length = path.length;
    if !length.is_finite() || length < 0.0 {
        return Err("SmPath length must be finite and nonnegative");
    }
    if length == 0.0 {
        leg_ends.push(records.len());
        return Ok(target_half_width);
    }
    if !old_half_width.is_finite()
        || !target_half_width.is_finite()
        || old_half_width <= 0.0
        || target_half_width <= 0.0
    {
        return Err("Pencil pressure-derived half-width must be finite and positive");
    }

    // PencilStrokeCurveStyle::drawLine uses FCVTPS, i.e. round toward +inf,
    // for length / ((old + target) * 0.25). A width jump larger than the path
    // is the source's separate one-sample branch.
    let width_delta = target_half_width - old_half_width;
    let count = if width_delta.abs() > length {
        1
    } else {
        let density_step = (old_half_width + target_half_width) * 0.25;
        let ratio = length / density_step;
        if !ratio.is_finite() || ratio > max_records as f32 {
            return Err("Pencil path sample count exceeds the bounded output budget");
        }
        ratio.ceil() as usize
    };
    if count == 0 || records.len().saturating_add(count) > max_records {
        return Err("Pencil path sample count exceeds the bounded output budget");
    }

    let distance_step = length / count as f32;
    let width_step = width_delta / count as f32;
    let mut distance = 0.0f32;
    let mut width = old_half_width;
    for _ in 0..count {
        let point = path.at(distance);
        let emitted_width = point_width_override.unwrap_or(width);
        if !point.x.is_finite() || !point.y.is_finite() || !emitted_width.is_finite() {
            return Err("Pencil emitted a non-finite point or width");
        }
        records.push([
            point.x,
            point.y,
            emitted_width * 0.5,
            (*row_counter % ATLAS_ROW_COUNT) as f32,
        ]);
        *row_counter = row_counter.wrapping_add(1);
        distance += distance_step;
        width += width_step;
    }
    leg_ends.push(records.len());
    Ok(target_half_width)
}

pub(crate) fn sample_saved_stroke_equal_threshold_bounded(
    stroke: &SavedStroke<'_>,
    style: PencilStyleProfile,
    max_records: usize,
) -> Result<SampledStroke, &'static str> {
    sample_saved_stroke_with_policy(
        stroke,
        style,
        true,
        false,
        max_records.min(MAX_OUTPUT_RECORDS),
    )
}
fn sample_saved_stroke_with_policy(
    stroke: &SavedStroke<'_>,
    style: PencilStyleProfile,
    equal_threshold: bool,
    tool1: bool,
    max_records: usize,
) -> Result<SampledStroke, &'static str> {
    if stroke.pen_name != "com.samsung.android.sdk.pen.pen.preload.Pencil"
        || stroke.tool_type != if tool1 { 1 } else { 2 }
        || stroke.stroke_type != 0
        || !stroke.curve_enabled
    {
        return Err("outside the legacy Pencil GLV1 saved-stroke route");
    }
    let n = stroke.points.len();
    if !(2..=MAX_SOURCE_POINTS).contains(&n)
        || stroke.pressures.len() != n
        || !style.size.is_finite()
        || style.size <= 0.0
        || stroke.size.to_bits() != style.size.to_bits()
        || stroke
            .points
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
        || stroke.pressures.iter().any(|p| !p.is_finite())
        || style
            .point_width_override
            .is_some_and(|width| !width.is_finite() || width <= 0.0)
    {
        return Err("invalid or unbounded Pencil saved-stroke/style channels");
    }

    let points: Vec<P> = stroke
        .points
        .iter()
        .map(|point| P {
            x: point.x,
            y: point.y,
        })
        .collect();
    let mut records = Vec::new();
    let mut leg_ends = Vec::with_capacity(n);
    let mut row_counter = 0usize;
    let mut previous_width = half_width(style.size, if tool1 { 0.5 } else { stroke.pressures[0] });

    if equal_threshold {
        if style.point_width_override.is_some() {
            return Err("unobserved Pencil distance-gate width override");
        }
        let mut last_point = points[0];
        let mut last_mid = points[0];
        let mut accepted = false;
        let threshold = style.size / 5.0;
        let mut flag = true;
        for (&point, &pressure) in points.iter().zip(stroke.pressures.iter()).skip(1) {
            let dx = last_point.x - point.x;
            let dy = last_point.y - point.y;
            let distance = dx.mul_add(dx, dy * dy).sqrt();
            if distance < threshold {
                leg_ends.push(records.len());
                continue;
            }
            if tool1 && distance < 50.0 {
                let old_flag = flag;
                flag = !flag;
                if old_flag {
                    leg_ends.push(records.len());
                    continue;
                }
            } else {
                flag = true;
            }
            let next_mid = last_point.mid(point);
            previous_width = emit_leg(
                &Quad::new(last_mid, last_point, next_mid),
                previous_width,
                half_width(style.size, if tool1 { 0.5 } else { pressure }),
                style.point_width_override,
                &mut row_counter,
                &mut records,
                &mut leg_ends,
                max_records,
            )?;
            last_mid = next_mid;
            last_point = point;
            accepted = true;
        }
        if !accepted {
            if tool1 || !previous_width.is_finite() || previous_width <= 0.0 || max_records == 0 {
                return Err("unsupported Pencil dot width, source context, or record budget");
            }
            // EndPen draws one initial point when all moves fell below size / 5.
            records.push([points[0].x, points[0].y, previous_width * 0.5, 0.0]);
            return Ok(SampledStroke { records, leg_ends });
        }
        let _ = emit_leg(
            &Quad::new(last_mid, last_point, points[n - 1]),
            previous_width,
            half_width(
                style.size,
                if tool1 { 0.5 } else { stroke.pressures[n - 1] },
            ),
            style.point_width_override,
            &mut row_counter,
            &mut records,
            &mut leg_ends,
            max_records,
        )?;
    } else {
        // First MotionEvent move: p0 -> midpoint(p0,p1), controlled by p0.
        let first_mid = points[0].mid(points[1]);
        previous_width = emit_leg(
            &Quad::new(points[0], points[0], first_mid),
            previous_width,
            half_width(style.size, stroke.pressures[1]),
            style.point_width_override,
            &mut row_counter,
            &mut records,
            &mut leg_ends,
            max_records,
        )?;

        // Each following saved event starts at the previous midpoint, uses the
        // prior saved point as its control, and ends at the next midpoint.
        let mut last_mid = first_mid;
        for i in 1..n - 1 {
            let next_mid = points[i].mid(points[i + 1]);
            previous_width = emit_leg(
                &Quad::new(last_mid, points[i], next_mid),
                previous_width,
                half_width(style.size, stroke.pressures[i + 1]),
                style.point_width_override,
                &mut row_counter,
                &mut records,
                &mut leg_ends,
                max_records,
            )?;
            last_mid = next_mid;
        }

        // The terminal saved event closes midpoint -> final point. Native EndPen
        // uses the terminal sample's pressure and shares the style row counter.
        let _ = emit_leg(
            &Quad::new(last_mid, points[n - 1], points[n - 1]),
            previous_width,
            half_width(style.size, stroke.pressures[n - 1]),
            style.point_width_override,
            &mut row_counter,
            &mut records,
            &mut leg_ends,
            max_records,
        )?;
    }

    Ok(SampledStroke { records, leg_ends })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn source<'a>(points: &'a [SavedPoint], pressures: &'a [f32], size: f32) -> SavedStroke<'a> {
        SavedStroke {
            pen_name: "com.samsung.android.sdk.pen.pen.preload.Pencil",
            tool_type: 2,
            stroke_type: 0,
            curve_enabled: true,
            points,
            pressures,
            size,
        }
    }

    #[test]
    fn saved_pressure_ramps_match_native_packed_records() {
        let points = [(0., 0.), (10., 0.), (20., 0.), (30., 10.)].map(|(x, y)| SavedPoint { x, y });
        for (size, pressures, count, expected) in [
            (
                2.,
                [0.5; 4],
                47,
                "64604038dcbf4e457a7bbe078e1467b802cffefa7f3309d19870c95628f4715d",
            ),
            (
                2.,
                [0.125, 0.375, 0.75, 1.25],
                42,
                "90250ad9a5c811d32917e7f5e3880317076c89ac3b8dabe21d03bd4ab28cd392",
            ),
            (
                4.,
                [0.25, 0.5, 0.875, 1.25],
                20,
                "3212b6fbf96b88ed2811dfeef534b70d52a4b315699a1fa6417504278d19e4f2",
            ),
        ] {
            let stroke = source(&points, &pressures, size);
            let style = PencilStyleProfile {
                size,
                point_width_override: None,
            };
            let sample =
                sample_saved_stroke_equal_threshold_bounded(&stroke, style, count).unwrap();
            assert_eq!(sample.records.len(), count);
            let bytes: Vec<_> = sample
                .records
                .iter()
                .flatten()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            assert_eq!(format!("{:x}", Sha256::digest(bytes)), expected);
            assert!(
                sample_saved_stroke_equal_threshold_bounded(&stroke, style, count - 1).is_err()
            );
        }
    }

    #[test]
    fn equal_threshold_profile_draws_initial_dot_and_rejects_override() {
        let points = [SavedPoint { x: 0., y: 0. }, SavedPoint { x: 0.1, y: 0. }];
        let stroke = source(&points, &[0.5; 2], 2.);
        let style = PencilStyleProfile {
            size: 2.,
            point_width_override: None,
        };
        let sample = sample_saved_stroke_equal_threshold_bounded(&stroke, style, 1).unwrap();
        assert_eq!(sample.records, [[0., 0., 0.75, 0.]]);
        assert!(sample_saved_stroke_equal_threshold_bounded(&stroke, style, 0).is_err());
        assert!(
            sample_saved_stroke_equal_threshold_bounded(
                &source(&points[..1], &[0.5], 2.),
                style,
                1
            )
            .is_err()
        );
        assert!(
            sample_saved_stroke_equal_threshold_bounded(&source(&points, &[-1.; 2], 2.), style, 1)
                .is_err()
        );
        assert!(
            sample_saved_stroke_equal_threshold_bounded(
                &stroke,
                PencilStyleProfile {
                    point_width_override: Some(1.),
                    ..style
                },
                1
            )
            .is_err()
        );
    }

    #[test]
    fn atlas_matches_native_rgba_upload() {
        let atlas = include_bytes!("../render/stroke/old_pencil/assets/old_pencil_atlas.bin");
        assert_eq!(atlas.len(), 144 * 144 * 4);
        assert_eq!(
            format!("{:x}", Sha256::digest(atlas)),
            "5149e5daea6e172fb1798904209904676bcb49da168993657868c0ef4858d440"
        );
    }
}
