//! Saved Pencil2 V15 approximation calibrated against the two-sheet Samsung
//! Notes handwriting export. It does not extend the explicit V14 canvas API.

use super::{SAMPLER_SPACING, STAMP_SPACING, sample_curve, source};
use crate::ink::handwriting::{LineStyle, SavedTool};
use crate::{BoundingBox, Color, Stroke};

const SQUARED_PRESSURE_FLOOR: f32 = 0.45;

pub(crate) struct PageInk {
    pub records: Vec<[f32; 14]>,
    pub sample_ends: Vec<usize>,
    pub color: Color,
    pub origin: [f32; 2],
}

pub(crate) struct PagePlan<'a> {
    stroke: &'a Stroke,
    argb: u32,
    line: LineStyle,
    fixed: bool,
    pub bounds: BoundingBox,
    pub sampling_work: usize,
}

pub(crate) fn plan_page(stroke: &Stroke) -> Option<PagePlan<'_>> {
    let SavedTool::Pencil(saved) = SavedTool::from_stroke(stroke)? else {
        return None;
    };
    let argb = saved.color_argb?;
    let color = crate::theme::argb_rgb(argb);
    let size = saved.size;
    let line = saved.line;
    let fixed = saved.fixed_opacity;
    if saved.fixed_width
        || stroke.color.is_some_and(|rgb| rgb != color)
        || !(0.4..=64.).contains(&size)
        || (line != LineStyle::Solid && !fixed)
    {
        return None;
    }
    source::validate_channels(stroke).ok()?;
    if stroke
        .points
        .iter()
        .any(|p| p.x.abs() > 1e6 || p.y.abs() > 1e6)
        || stroke.pressures.iter().any(|&p| p > 1.)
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
    let records = (length / STAMP_SPACING).ceil() as usize;
    if records >= super::MAX_RECORDS || (length > 0. && length < STAMP_SPACING) {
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
        line,
        fixed,
        bounds,
        sampling_work: (stroke.points.len() + records + 1) * 8,
    })
}

impl PagePlan<'_> {
    pub(crate) fn color(&self) -> Color {
        crate::theme::argb_rgb(self.argb)
    }

    pub(crate) fn sample(self) -> Option<PageInk> {
        let color = self.color();
        let Self {
            stroke,
            argb,
            line,
            fixed,
            ..
        } = self;
        let size = stroke.pen_width;
        let (mut input, alpha) = source::curve_input(stroke, 15, argb, size);
        // The existing shader squares pressure. The worksheet's three variable
        // opacity strokes fit a 45% floor in that squared domain at size 2.69328.
        for pressure in &mut input.pressure {
            let p = *pressure;
            *pressure = if fixed {
                1.
            } else {
                (SQUARED_PRESSURE_FLOOR + (1. - SQUARED_PRESSURE_FLOOR) * p * p).sqrt()
            };
        }
        let origin = [input.points[0].x, input.points[0].y];
        let mut sample_ends = vec![0; stroke.points.len()];
        let sampled = sample_curve(&input, alpha, 1., |i, end| sample_ends[i] = end).ok()?;
        // The sampler advances 0.4 page units per stamp. Keep the continuous
        // atlas phase and original event cutoffs through gaps in broken lines.
        let mut records = Vec::with_capacity(sampled.len());
        let mut index = 0;
        for end in &mut sample_ends {
            while index < *end {
                if visible_stamp(index, line, size) {
                    records.push(sampled[index].lanes);
                }
                index += 1;
            }
            *end = records.len();
        }
        records.iter().any(|r| r[4] > 0.).then_some(PageInk {
            records,
            sample_ends,
            color,
            origin,
        })
    }
}

fn visible_stamp(index: usize, line: LineStyle, size: f32) -> bool {
    // The worksheet's dashes repeat at 5.2 diameters and the dots at
    // 2.1. Each style has a short lead-in before the rounded tip. Keep
    // fractional spacing so the phase doesn't drift over a long line.
    let (period, start, end) = match line {
        LineStyle::Solid => return true,
        LineStyle::Dashed => (5.2, 0.7, 3.3),
        LineStyle::Dotted => (2.1, 0.25, 0.825),
    };
    let phase = ((index as f32 + 0.5) * SAMPLER_SPACING / size) % period;
    (start..end).contains(&phase)
}
