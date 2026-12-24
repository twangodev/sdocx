use super::{STAMP_SPACING, sample_curve, source};
use crate::ink::handwriting::{DashPattern, REFERENCE_SHORT_SIDE, SavedStylus};
use crate::{BoundingBox, Color, Stroke};

fn opacity_level(size: f32) -> f32 {
    const MAX_PX: f32 = f32::from_bits(0x4048_f5c3);
    let min = 0.228 * REFERENCE_SHORT_SIDE as f32 / 360.;
    let max = MAX_PX * REFERENCE_SHORT_SIDE as f32 / 360.;
    ((size - min) / (max - min) * 100.).round().clamp(1., 100.)
}

fn pressure_response(alpha: u8, size: f32, fixed: bool) -> impl Fn(f32) -> f32 {
    let level = if fixed { opacity_level(size) } else { 1. };
    let opacity = (f32::from(alpha).mul_add(99., -45.) / 252.).round();
    let adjusted = (opacity - 1.) * 90. / 99. + 10.;
    let index = adjusted.mul_add(2.474_747_4, 7.525_252_3).round().max(2.);
    let scale = index * 15. / (size * 80. * 6.);
    let curve = ((index - 1.) / 254.).mul_add(0.5, 0.05);
    let target = curve.mul_add(scale, level / 30_000.);
    let quarter = scale * 0.25;
    let high = target.max(quarter);
    let low = if target < quarter {
        quarter * 0.5
    } else {
        quarter
    };
    move |pressure| {
        if fixed {
            high
        } else {
            (high - low).mul_add(pressure * pressure, low)
        }
    }
}

pub(crate) struct PageInk {
    pub records: Vec<[f32; 14]>,
    pub sample_ends: Vec<usize>,
    pub color: Color,
    pub origin: [f32; 2],
}

pub(crate) struct PagePlan<'a> {
    pub stroke: &'a Stroke,
    argb: u32,
    dash: Option<DashPattern>,
    tolerance: f32,
    fixed: bool,
    pub bounds: BoundingBox,
    pub sampling_work: usize,
}

pub(crate) fn plan_page(saved: SavedStylus<'_>) -> Option<PagePlan<'_>> {
    let stroke = saved.stroke;
    let argb = saved.color_argb;
    let color = crate::theme::argb_rgb(argb);
    let size = saved.size;
    let fixed = saved.fixed_opacity;
    if stroke.color.is_some_and(|rgb| rgb != color) || !(0.4..=64.).contains(&size) {
        return None;
    }
    source::validate_channels(stroke, 15).ok()?;
    if stroke
        .points
        .iter()
        .any(|p| p.x.abs() > 1e6 || p.y.abs() > 1e6)
    {
        return None;
    }
    // Reject large excursions in linear time, before subdividing any curves.
    // The smoothed path uses midpoints of source segments and stays inside
    // their convex hull. Its length cannot exceed the source polyline.
    let first = stroke.points[0];
    let mut rect = BoundingBox {
        x_min: first.x,
        y_min: first.y,
        x_max: first.x,
        y_max: first.y,
    };
    let mut length = 0.;
    for pair in stroke.points.windows(2) {
        let [p, q] = [pair[0], pair[1]];
        length += (q.x - p.x).hypot(q.y - p.y);
        rect.x_min = rect.x_min.min(q.x);
        rect.y_min = rect.y_min.min(q.y);
        rect.x_max = rect.x_max.max(q.x);
        rect.y_max = rect.y_max.max(q.y);
    }
    let dash = saved.dash_pattern([0.5, 1.6]);
    let steps = (length / STAMP_SPACING).ceil() as usize;
    if steps >= super::MAX_PAGE_RECORDS {
        return None;
    }
    // Even at maximum tilt the stamp diameter is at most 2.25 times
    // the saved size. This bounds replay without running the sampler.
    let extent = (1.125 * f64::from(size)).max(0.5) + 0.5;
    let bounds = BoundingBox {
        x_min: (rect.x_min - extent).floor(),
        y_min: (rect.y_min - extent).floor(),
        x_max: (rect.x_max + extent).ceil(),
        y_max: (rect.y_max + extent).ceil(),
    };
    Some(PagePlan {
        stroke,
        argb,
        dash,
        tolerance: saved.tolerance,
        fixed,
        bounds,
        sampling_work: (stroke.points.len() + steps + 1) * 8,
    })
}

impl PagePlan<'_> {
    pub(crate) fn color(&self) -> Color {
        crate::theme::argb_rgb(self.argb)
    }

    pub(crate) fn sample(self) -> Option<PageInk> {
        let color = self.color();
        let stroke = self.stroke;
        let size = stroke.pen_width;
        let (input, alpha) = source::curve_input(stroke, 15, self.argb, size);
        let origin = [input.points[0].x, input.points[0].y];
        let mut sample_ends = vec![0; stroke.points.len()];
        let sampled = sample_curve(
            &input,
            pressure_response(alpha.alpha_byte, size, self.fixed),
            1.,
            self.tolerance,
            self.dash,
            |i, end| sample_ends[i] = end,
        )
        .ok()?;
        for i in 1..sample_ends.len() {
            sample_ends[i] = sample_ends[i].max(sample_ends[i - 1]);
        }
        Some(PageInk {
            records: sampled.into_iter().map(|r| r.lanes).collect(),
            sample_ends,
            color,
            origin,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_matches_glv15_fixed_and_variable_opacity() {
        let size = 2.693_280_2;
        assert_eq!(opacity_level(size), 23.);
        let variable = pressure_response(255, size, false);
        let fixed = pressure_response(255, size, true);
        for (pressure, expected) in [(0., 0x3f3d_5c34), (0.5, 0x3f76_2b9c), (1., 0x3fd0_4ceb)] {
            assert_eq!(variable(pressure).to_bits(), expected);
            assert_eq!(fixed(pressure).to_bits(), 0x3fd0_64f2);
        }
        assert_eq!(opacity_level(0.4), 1.);
        assert_eq!(opacity_level(9.42), 100.);
    }
}
