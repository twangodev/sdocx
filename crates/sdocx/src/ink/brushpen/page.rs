//! Saved BrushPen V10 stylus strokes under a canonical host display profile.
//! Output resolution is independent of the display used for motion sampling.

use super::{BrushInput, SamplingTarget};
use crate::ink::handwriting::{LineStyle, REFERENCE_SHORT_SIDE, SavedStylus};
use crate::{BoundingBox, Color, Stroke};

const REFERENCE_DISPLAY: [i32; 2] = [1920, REFERENCE_SHORT_SIDE];
const MAX_POINTS: usize = 16_384;
const MAX_DISTANCE: f64 = 8_192.;
const MIN_SAVED_PRESSURE: f32 = -0.0001;

pub(crate) struct PageInk {
    pub records: Vec<[f32; 11]>,
    pub sample_ends: Vec<usize>,
}

pub(crate) struct PagePlan<'a> {
    pub stroke: &'a Stroke,
    input: BrushInput<'a>,
    pub color: Color,
    pub bounds: BoundingBox,
}

pub(crate) fn plan_page(saved: SavedStylus<'_>) -> Option<PagePlan<'_>> {
    let stroke = saved.stroke;
    let input = BrushInput::with_tolerance(stroke, saved.tolerance)?;
    let n = stroke.points.len();
    if saved.line != LineStyle::Solid
        || saved.color_argb >> 24 != 255
        || !(0.4..=64.).contains(&saved.size)
        || saved.fixed_width.is_some_and(|w| !(0.4..=64.).contains(&w))
        || !(2..=MAX_POINTS).contains(&n)
        || stroke
            .pressures
            .iter()
            .any(|&p| !(MIN_SAVED_PRESSURE..=f32::MAX).contains(&(p as f32)))
        || stroke.tilts.iter().any(|t| !(0.0..=1.58).contains(t))
        || stroke.orientations.iter().any(|v| !(*v as f32).is_finite())
        || stroke.timestamps.iter().any(|&t| i32::try_from(t).is_err())
    {
        return None;
    }

    // Reject excessive travel before building any motion paths or channel copies.
    let mut length = 0.;
    let mut previous = stroke.points[0];
    let mut bounds = BoundingBox {
        x_min: previous.x,
        y_min: previous.y,
        x_max: previous.x,
        y_max: previous.y,
    };
    for p in &stroke.points {
        if !p.x.is_finite() || !p.y.is_finite() || p.x.abs() > 1e6 || p.y.abs() > 1e6 {
            return None;
        }
        length += (p.x - previous.x).hypot(p.y - previous.y);
        if length > MAX_DISTANCE {
            return None;
        }
        bounds.x_min = bounds.x_min.min(p.x);
        bounds.x_max = bounds.x_max.max(p.x);
        bounds.y_min = bounds.y_min.min(p.y);
        bounds.y_max = bounds.y_max.max(p.y);
        previous = *p;
    }
    let extent = if let Some(radius) = input.fixed_radius {
        f64::from(radius)
    } else {
        let tilt = stroke.tilts.iter().copied().fold(0., f64::max);
        (1. + tilt) * (f64::from(saved.size) * 0.5).max(1.)
    } + 1.;
    bounds.x_min = (bounds.x_min - extent).floor();
    bounds.y_min = (bounds.y_min - extent).floor();
    bounds.x_max = (bounds.x_max + extent).ceil();
    bounds.y_max = (bounds.y_max + extent).ceil();
    let color = stroke
        .color
        .unwrap_or_else(|| crate::theme::argb_rgb(saved.color_argb));
    Some(PagePlan {
        stroke,
        input,
        color,
        bounds,
    })
}

impl PagePlan<'_> {
    pub(crate) const MAX_RECORDS: usize = 16_384;

    pub(crate) fn sample(self, record_limit: usize) -> Option<PageInk> {
        let mut sample_ends = vec![0; self.stroke.points.len()];
        // Use the display from the serialized GLV10 control. Sampling already
        // incorporates pressure, tilt, the saved diameter and millisecond times.
        let records = self.input.sample(
            REFERENCE_DISPLAY,
            SamplingTarget {
                record_limit: record_limit.min(Self::MAX_RECORDS),
                sample_ends: Some(&mut sample_ends),
            },
        )?;
        let mut previous = 0;
        for end in &mut sample_ends {
            *end = (*end).max(previous);
            previous = *end;
        }
        debug_assert_eq!(previous, records.len());
        Some(PageInk {
            records,
            sample_ends,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Point;
    use crate::ink::test_strokes::saved_brush;

    fn brush_at(points: &[(f64, f64)], size: f32) -> Stroke {
        let mut stroke = saved_brush();
        let style = &mut stroke.rendering.as_mut().unwrap().style;
        style.pen_size = Some(size);
        style.fixed_width = Some(size);
        style.initial_tolerance = Some(0.33);
        stroke.pen_width = size;
        stroke.points = points.iter().map(|&(x, y)| Point { x, y }).collect();
        stroke.timestamps = (0..points.len() as i64).map(|i| 4 * i).collect();
        stroke.pressures = vec![0.25; points.len()];
        stroke.tilts = vec![0.5; points.len()];
        stroke.orientations = vec![0.; points.len()];
        stroke
    }

    fn sample(stroke: &Stroke) -> PageInk {
        plan_page(SavedStylus::from_stroke(stroke).unwrap())
            .unwrap()
            .sample(PagePlan::MAX_RECORDS)
            .unwrap()
    }

    #[test]
    fn movement_gate_uses_saved_tolerance_before_alternating_short_moves() {
        let mut stroke = brush_at(
            &[
                (10., 20.),
                (13., 21.),
                (14., 21.),
                (16., 20.),
                (17., 22.),
                (20., 19.),
                (21., 18.),
                (23., 17.),
                (26., 20.),
                (27., 20.),
            ],
            8.,
        );
        stroke.pressures = vec![0., 0.1, 0.5, 0.25, 1., 0.9, 0.8, 0.6, 0.4, 0.2];
        stroke.tilts = vec![0.74, 0.76, 0.79, 0.79, 0.79, 0.78, 0.7, 0.6, 0.8, 0.9];
        for (tolerance, ends) in [
            (0.45, [0, 20, 25, 25, 28, 28, 33, 33, 39, 39]),
            (1.589_693_3, [0, 20, 20, 30, 30, 38, 38, 38, 45, 45]),
            (2.6, [0, 20, 20, 30, 30, 30, 39, 39, 39, 48]),
        ] {
            stroke.rendering.as_mut().unwrap().style.initial_tolerance = Some(tolerance);
            assert_eq!(sample(&stroke).sample_ends, ends);
        }
    }

    #[test]
    fn stationary_brush_stamps_twice_at_contact_with_the_final_tilt() {
        let mut stroke = brush_at(&[(12., 6.); 5], 4.);
        stroke.tilts[..4].fill(0.);
        let ink = sample(&stroke);
        assert_eq!(ink.sample_ends, [0, 0, 0, 0, 2]);
        assert_eq!(
            ink.records[0],
            [12., 6.5, 1., 0.255, 0., 0.5, 0., 0.5, 0., 0., 0.]
        );
        assert_eq!(ink.records[1][3], 1.255);
    }

    #[cfg(feature = "pdf")]
    #[test]
    fn standard_pdf_uses_one_edge_slope_per_two_by_two_quad() {
        use crate::ink::{brushpen::paint::paint_page, host_raster::LayerProjection};

        let ink = sample(&brush_at(&[(12., 6.); 5], 4.));
        let crop = [10, 4, 14, 8];
        let alpha = |layer| {
            paint_page(&ink.records, [12., 6.], crop, [0.; 3], layer)
                .unwrap()
                .into_iter()
                .map(|p| p[3])
                .collect::<Vec<_>>()
        };
        assert_eq!(
            alpha(LayerProjection::new(crop, crop)),
            [0, 0, 0, 0, 0, 0, 0, 0, 0, 134, 86, 0, 0, 0, 0, 0]
        );
        assert_eq!(alpha(None)[9], 112);
    }

    #[test]
    fn repeated_timestamps_do_not_drop_a_moving_brush() {
        let points: Vec<_> = (0..53).map(|i| (f64::from(i * 8), 15.)).collect();
        let mut stroke = brush_at(&points, 8.);
        stroke.timestamps.fill(4);
        stroke.pressures[52] = 0.2;
        stroke.rendering.as_mut().unwrap().style.size_level = Some(30);
        assert_eq!(sample(&stroke).records.len(), 1_474);
    }

    #[test]
    fn fast_brush_stops_at_a_zero_length_or_exhausted_tail() {
        for (dx, tolerance, count) in [
            (0., None, 2981),
            (0.005, Some(0.01), 3005),
            (0.03, Some(0.01), 2983),
        ] {
            let mut points: Vec<_> = (0..34).map(|i| (f64::from(i * 24), 15.)).collect();
            points.extend([(792. + dx, 15.); 2]);
            let mut stroke = brush_at(&points, 8.);
            stroke.timestamps = (1..=36).collect();
            stroke.pressures[35] = 0.2;
            stroke.rendering.as_mut().unwrap().style.initial_tolerance = tolerance;
            let ink = sample(&stroke);
            assert_eq!(ink.records.len(), count);
            if dx == 0.005 {
                assert_eq!(ink.records[2956][0].to_bits(), 0x4444_3c9b);
            }
        }
    }

    #[test]
    fn light_short_motion_can_emit_the_full_native_stamp_limit() {
        let mut stroke = brush_at(&[(12., 6.), (112., 6.)], 8.);
        stroke.pressures[1] = 0.001;
        let ink = sample(&stroke);
        assert_eq!(ink.sample_ends, [0, 1_001]);
        assert_eq!(ink.records.len(), 1_001);
    }

    #[test]
    fn two_point_brush_observes_native_end_pen_threshold_and_stamp_caps() {
        for (dx, count, last_x) in [
            (199., 630, 0x42dd_b92f),
            (200., 834, 0x4335_332a),
            (320., 1202, 0x4370_5bd5),
        ] {
            let mut stroke = brush_at(&[(12., 6.), (12. + dx, 6.)], 8.);
            stroke.pressures[1] = 0.4;
            let ink = sample(&stroke);
            assert_eq!(ink.sample_ends, [0, count]);
            assert_eq!(ink.records.last().unwrap()[0].to_bits(), last_x);
        }
    }

    #[test]
    fn page_preserves_host_records_and_skipped_source_events() {
        let stroke = saved_brush();
        let plan = plan_page(SavedStylus::from_stroke(&stroke).unwrap()).unwrap();
        assert_eq!(plan.color, Color { r: 0, g: 0, b: 0 });
        let bounds = plan.bounds;
        let ink = plan.sample(PagePlan::MAX_RECORDS).unwrap();
        for &[x, y, r, ..] in &ink.records {
            assert!(f64::from(x - r) >= bounds.x_min && f64::from(x + r) <= bounds.x_max);
            assert!(f64::from(y - r) >= bounds.y_min && f64::from(y + r) <= bounds.y_max);
        }
        assert_eq!(
            ink.records,
            crate::sample_brushpen_glv10_host(&stroke, 1920, 1080).unwrap()
        );
        let count = ink.records.len();
        let first = ink.sample_ends[1];
        assert!(first > 0 && first < count);
        assert_eq!(ink.sample_ends, [0, first, first, first, count, count]);
        let limited = plan_page(SavedStylus::from_stroke(&stroke).unwrap()).unwrap();
        assert!(limited.sample(count - 1).is_none());
    }

    #[test]
    fn pressure_roundoff_preserves_motion_lift_and_stationary_stamps() {
        for (mut stroke, event) in [
            (saved_brush(), 1),
            (saved_brush(), 5),
            (brush_at(&[(12., 6.); 5], 4.), 4),
        ] {
            stroke.pressures[event] = 0.;
            let expected = sample(&stroke);
            stroke.pressures[event] = -0.0001;
            let actual = sample(&stroke);
            assert_eq!(actual.records, expected.records);
            assert_eq!(actual.sample_ends, expected.sample_ends);
            assert_eq!(
                crate::sample_brushpen_glv10_host(&stroke, 1920, 1080).unwrap(),
                expected.records
            );
        }
    }

    #[test]
    fn missing_angles_and_pressure_overshoot_keep_the_saved_brush() {
        let mut stroke = saved_brush();
        stroke.pressures.fill(1.);
        stroke.tilts.fill(0.);
        stroke.orientations.fill(0.);
        let expected = sample(&stroke);
        stroke.pressures.fill(1.2);
        for (omit_tilt, omit_orientation) in [(true, false), (false, true), (true, true)] {
            let mut source = stroke.clone();
            if omit_tilt {
                source.tilts.clear();
            }
            if omit_orientation {
                source.orientations.clear();
            }
            let actual = sample(&source);
            assert_eq!(actual.records, expected.records);
            assert_eq!(actual.sample_ends, expected.sample_ends);
            assert!(crate::sample_brushpen_glv10_host(&source, 1920, 1080).is_none());
        }
    }

    #[test]
    fn fixed_opacity_is_inert_and_fixed_width_centers_the_same_brush_steps() {
        for (points, count) in [
            (&[(12., 6.), (12., 6.)][..], 2),
            (&[(12., 6.), (32., 6.)], 70),
            (&[(12., 6.), (32., 6.), (36., 18.), (39., 33.)], 160),
        ] {
            let mut stroke = brush_at(points, 4.);
            stroke.pressures.fill(0.5);
            stroke.timestamps = (0..points.len() as i64).map(|i| 17 * i).collect();
            let variable = sample(&stroke);
            stroke.rendering.as_mut().unwrap().properties.fixed_opacity = true;
            let same = sample(&stroke);
            assert_eq!(same.records, variable.records);
            assert_eq!(same.sample_ends, variable.sample_ends);
            assert!(crate::sample_brushpen_glv10_host(&stroke, 1920, 1080).is_none());
            for width in [0.8, 9.] {
                let rendering = stroke.rendering.as_mut().unwrap();
                rendering.properties.fixed_width = true;
                rendering.style.fixed_width = Some(width);
                let fixed = sample(&stroke);
                assert_eq!(fixed.sample_ends, variable.sample_ends);
                assert_eq!(fixed.records.len(), count);
                assert_eq!(&fixed.records[0][..2], &[12., 6.]);
                for (i, record) in fixed.records.iter().enumerate() {
                    assert_eq!(record[2], width * 0.5);
                    assert_eq!(record[3], ((i % 7) as f64 + 0.255) as f32);
                    assert_eq!(record[4..], variable.records[i][4..]);
                }
            }
        }
    }

    #[test]
    fn long_fixed_width_tail_keeps_its_step_within_the_page_budget() {
        let mut stroke = brush_at(&[(12., 6.), (252., 6.)], 1.);
        stroke.pressures[1] = 0.02;
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.properties.fixed_width = true;
        rendering.style.fixed_width = Some(0.8);
        let ink = sample(&stroke);
        assert_eq!(ink.sample_ends, [0, 2651]);
        assert_eq!(ink.records[2650][0].to_bits(), 0x437b_dddd);
        assert_eq!(&ink.records[2650][1..4], &[6., 0.4, 4.255]);
        let plan = plan_page(SavedStylus::from_stroke(&stroke).unwrap()).unwrap();
        assert!(plan.sample(2650).is_none());
    }

    #[test]
    fn rejects_invalid_channels_unknown_modes_and_excessive_work() {
        let changes: &[fn(&mut Stroke)] = &[
            |s| s.rendering.as_mut().unwrap().style.line_type_raw = Some(1),
            |s| {
                let rendering = s.rendering.as_mut().unwrap();
                rendering.properties.fixed_width = true;
                rendering.style.fixed_width = Some(0.);
            },
            |s| s.tilts.truncate(1),
            |s| s.orientations.truncate(1),
            |s| s.orientations[0] = f64::NAN,
            |s| s.pressures[0] = f64::from((-0.0001_f32).next_down()),
            |s| s.pressures[0] = -1.,
            |s| s.pressures[0] = f64::NAN,
            |s| s.pressures[0] = f64::MAX,
            |s| s.points[1].x = MAX_DISTANCE + 20.,
            |s| s.points.last_mut().unwrap().x += MAX_DISTANCE,
            |s| s.points.resize(MAX_POINTS + 1, Point { x: 0., y: 0. }),
        ];
        for change in changes {
            let mut source = saved_brush();
            change(&mut source);
            assert!(
                SavedStylus::from_stroke(&source)
                    .and_then(plan_page)
                    .is_none()
            );
        }
    }
}
