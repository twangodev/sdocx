//! Saved BrushPen V10 stylus strokes under a canonical host display profile.
//! Output resolution is independent of the display used for motion sampling.

use super::{BrushInput, SamplingTarget};
use crate::ink::handwriting::{LineStyle, SavedStylus};
use crate::{BoundingBox, Color, Stroke};

const REFERENCE_DISPLAY: [i32; 2] = [1920, 1080];
const MAX_POINTS: usize = 16_384;
const MAX_RECORDS: usize = 16_384;
const MAX_DISTANCE: f64 = 8_192.;

pub(crate) struct PageInk {
    pub records: Vec<[f32; 11]>,
    pub sample_ends: Vec<usize>,
}

pub(crate) struct PagePlan<'a> {
    pub stroke: &'a Stroke,
    input: BrushInput<'a>,
    record_limit: usize,
    pub color: Color,
    pub bounds: BoundingBox,
    pub sampling_work: usize,
}

pub(crate) fn plan_page(saved: SavedStylus<'_>) -> Option<PagePlan<'_>> {
    let stroke = saved.stroke;
    let input = BrushInput::from_stroke(stroke)?;
    let n = stroke.points.len();
    if saved.line != LineStyle::Solid
        || saved.size_level.is_some()
        || !(0.4..=64.).contains(&saved.size)
        || !(3..=MAX_POINTS).contains(&n)
        || stroke.pressures.iter().any(|p| !(0.0..=1.).contains(p))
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
        // This stylus profile stops at the last accepted midpoint. A sparse
        // tail could leave a visible gap to the saved endpoint.
        let chord = (p.x - previous.x).hypot(p.y - previous.y);
        length += chord;
        if chord > f64::from(saved.size).max(4.) || length > MAX_DISTANCE {
            return None;
        }
        bounds.x_min = bounds.x_min.min(p.x);
        bounds.x_max = bounds.x_max.max(p.x);
        bounds.y_min = bounds.y_min.min(p.y);
        bounds.y_max = bounds.y_max.max(p.y);
        previous = *p;
    }
    if length == 0. {
        return None;
    }
    // Curves remain in the source hull. A stamp's center shifts by at most
    // the tilt magnitude times its radius, which is floored at one unit.
    let tilt = stroke.tilts.iter().copied().fold(0., f64::max);
    let extent = (1. + tilt) * (f64::from(saved.size) * 0.5).max(1.) + 1.;
    bounds.x_min = (bounds.x_min - extent).floor();
    bounds.y_min = (bounds.y_min - extent).floor();
    bounds.x_max = (bounds.x_max + extent).ceil();
    bounds.y_max = (bounds.y_max + extent).ceil();
    // Normal spacing is at least 0.25 units after the initial seed. Allow
    // extra capacity for the first ramp and enforce the estimate as a hard
    // limit inside the sampler, before allocating an oversized stamp stream.
    let record_limit = (n + (length * 8.).ceil() as usize + 128).min(MAX_RECORDS);
    let color = stroke
        .color
        .unwrap_or_else(|| crate::theme::argb_rgb(saved.color_argb.unwrap_or(0xff00_0000)));
    Some(PagePlan {
        stroke,
        input,
        record_limit,
        color,
        bounds,
        sampling_work: (n + record_limit) * 8,
    })
}

impl PagePlan<'_> {
    pub(crate) fn sample(self) -> Option<PageInk> {
        let mut sample_ends = vec![0; self.stroke.points.len()];
        // Use the display from the serialized GLV10 control. Sampling already
        // incorporates pressure, tilt, the saved diameter and millisecond times.
        let records = self.input.sample(
            REFERENCE_DISPLAY,
            SamplingTarget {
                record_limit: self.record_limit,
                sample_ends: Some(&mut sample_ends),
            },
        )?;
        if records.is_empty() {
            return None;
        }
        // Gate rejections and empty paths consume a source event but emit no
        // paint. Tool 2 emits no additional stamps during endPen.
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
pub(super) mod tests {
    use super::*;
    use crate::{Point, StrokeStyle};

    pub(crate) fn brush() -> Stroke {
        let mut stroke = super::super::tests::serialized_stroke(include_bytes!(
            "../../../tests/fixtures/native/ink_brush/brushpen-v10.bin"
        ));
        let saved = stroke.rendering.as_mut().unwrap();
        saved.properties.compressed = true;
        saved.style = StrokeStyle {
            pen_size: Some(20.066_402),
            fixed_width: Some(20.066_402),
            initial_tolerance: Some(0.647_529_66),
            particle_density: Some(1),
            ..StrokeStyle::default()
        };
        stroke.pen_width = saved.style.pen_size.unwrap();
        stroke.color = None;
        stroke.points = [10., 30., 30., 30.25, 50., 50.]
            .map(|x| Point { x, y: 12. })
            .into();
        stroke.timestamps = vec![0, 8, 14, 16, 23, 30];
        stroke.pressures = vec![0.15; 6];
        stroke.tilts = vec![0.6; 6];
        stroke.orientations = vec![-1.6; 6];
        stroke
    }

    #[test]
    fn page_preserves_host_records_and_skipped_source_events() {
        let stroke = brush();
        let plan = plan_page(SavedStylus::from_stroke(&stroke).unwrap()).unwrap();
        assert_eq!(plan.color, Color { r: 0, g: 0, b: 0 });
        let bounds = plan.bounds;
        let work = plan.sampling_work;
        let ink = plan.sample().unwrap();
        assert!(work >= (stroke.points.len() + ink.records.len()) * 8);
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
        let mut limited = plan_page(SavedStylus::from_stroke(&stroke).unwrap()).unwrap();
        limited.record_limit = count - 1;
        assert!(limited.sample().is_none());
    }

    #[test]
    fn rejects_invalid_channels_unknown_modes_and_excessive_work() {
        let changes: &[fn(&mut Stroke)] = &[
            |s| s.rendering.as_mut().unwrap().style.line_type_raw = Some(1),
            |s| s.rendering.as_mut().unwrap().properties.fixed_opacity = true,
            |s| s.tilts.clear(),
            |s| s.orientations[0] = f64::NAN,
            |s| s.pressures[0] = -1.,
            |s| s.points[1].x = MAX_DISTANCE + 20.,
            |s| s.points.last_mut().unwrap().x += 80.,
            |s| s.points.fill(Point { x: 4., y: 4. }),
            |s| s.points.resize(MAX_POINTS + 1, Point { x: 0., y: 0. }),
        ];
        for change in changes {
            let mut source = brush();
            change(&mut source);
            assert!(
                SavedStylus::from_stroke(&source)
                    .and_then(plan_page)
                    .is_none()
            );
        }
    }
}
