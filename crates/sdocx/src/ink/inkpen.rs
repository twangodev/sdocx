//! Saved InkPen V4 callback geometry. This is intentionally an internal
//! preparer: callers supply the saved curve flag and PenCommon screen
//! resolution explicitly, keeping serialized properties separate from host state.
use super::path::{Cubic, P, Quad};
use crate::{BoundingBox, Point, Stroke, StrokeRendering};

const PEN: &str = "com.samsung.android.sdk.pen.pen.preload.InkPen";
const MAX_SAVED_SAMPLES: usize = 100_000;
const MAX_GENERATED_DOTS: usize = 1_000_000;

/// Saved curve admission and host resolution, not inferred from page dimensions.
pub(super) struct RuntimeContext {
    pub curve_enabled: bool,
    pub screen_width: u32,
    pub screen_height: u32,
}

/// Geometry emitted by the V4 RTV1 callback. `radii` are the buffer radii
/// (drawPoint radius + 0.5); tests retain the distinct drawPoint values in
/// `pre_add_radii` to verify native bounds. `terminal` is the endPen suffix and is not
/// folded into saved-sample attribution.
pub(super) struct InkPenInk {
    pub points: Vec<Point>,
    #[cfg(test)]
    pub pre_add_radii: Vec<f32>,
    pub radii: Vec<f32>,
    pub sample_ends: Vec<usize>,
    pub terminal: std::ops::Range<usize>,
    pub bounds: BoundingBox,
}

struct Bounds(Option<[f32; 4]>);
impl Bounds {
    fn new() -> Self {
        Self(None)
    }
    fn dot(&mut self, p: P, r: f32) {
        let v = [p.x - r, p.y - r, p.x + r, p.y + r];
        if let Some(b) = &mut self.0 {
            b[0] = b[0].min(v[0]);
            b[1] = b[1].min(v[1]);
            b[2] = b[2].max(v[2]);
            b[3] = b[3].max(v[3]);
        } else {
            self.0 = Some(v);
        }
    }
    fn include(&mut self, p: P) {
        if let Some(b) = &mut self.0 {
            b[0] = b[0].min(p.x);
            b[1] = b[1].min(p.y);
            b[2] = b[2].max(p.x);
            b[3] = b[3].max(p.y);
        }
    }
    fn rect(&mut self, ps: &[P], inset: f32) {
        for p in ps {
            self.include(P {
                x: p.x - inset,
                y: p.y - inset,
            });
            self.include(P {
                x: p.x + inset,
                y: p.y + inset,
            });
        }
    }
    fn grow(&mut self, amount: f32) {
        if let Some(b) = &mut self.0 {
            b[0] -= amount;
            b[1] -= amount;
            b[2] += amount;
            b[3] += amount;
        }
    }
    fn finish(self) -> BoundingBox {
        let b = self.0.unwrap_or([0.; 4]);
        BoundingBox {
            x_min: b[0] as f64,
            y_min: b[1] as f64,
            x_max: b[2] as f64,
            y_max: b[3] as f64,
        }
    }
}

struct Pass {
    size: f32,
    tool: u16,
    screen_min: u32,
    last_tested: P,
    start: P,
    control: P,
    previous_time: i64,
    movement: f32,
    width: f32,
    fixed_width_radius: Option<f32>,
    alternate: bool,
    max_generated_dots: usize,
    points: Vec<Point>,
    #[cfg(test)]
    pre_add_radii: Vec<f32>,
    radii: Vec<f32>,
    bounds: Bounds,
}

impl Pass {
    fn from_saved_stroke(
        stroke: &Stroke,
        rendering: &StrokeRendering,
        context: &RuntimeContext,
        max_generated_dots: usize,
    ) -> Option<Self> {
        let fixed_width_radius = if rendering.properties.fixed_width {
            let width = rendering.style.fixed_width?;
            if !width.is_finite() || width < 0. {
                return None;
            }
            Some(width * 0.5)
        } else {
            None
        };
        // Model's missing size is zero; the native Pen setter supplies the clamp.
        let requested_size = rendering.style.pen_size.unwrap_or(0.);
        if rendering.pen_name.as_deref() != Some(PEN)
            || rendering.tool_type_raw > 4
            || rendering.properties.eraser
            || rendering.properties.straighten
            || rendering.properties.rainbow_effect
            || stroke.points.is_empty()
            || stroke.points.len() > MAX_SAVED_SAMPLES
            || stroke.points.len() != stroke.pressures.len()
            || stroke.points.len() != stroke.timestamps.len()
            || (!stroke.tilts.is_empty() && stroke.tilts.len() != stroke.points.len())
            || (!stroke.orientations.is_empty() && stroke.orientations.len() != stroke.points.len())
            || !requested_size.is_finite()
            || requested_size < 0.
            || stroke
                .points
                .iter()
                .any(|p| !(p.x as f32).is_finite() || !(p.y as f32).is_finite())
            || stroke.pressures.iter().any(|v| !(*v as f32).is_finite())
            || stroke.timestamps.iter().any(|v| i32::try_from(*v).is_err())
        {
            return None;
        }
        let first = stroke.points[0].into();
        Some(Self {
            size: requested_size.clamp(0.4, 800.),
            tool: rendering.tool_type_raw,
            screen_min: context.screen_width.min(context.screen_height),
            last_tested: first,
            start: first,
            control: first,
            previous_time: stroke.timestamps[0],
            movement: 0.,
            width: 0.,
            fixed_width_radius,
            alternate: false,
            max_generated_dots: max_generated_dots.min(MAX_GENERATED_DOTS),
            points: Vec::new(),
            #[cfg(test)]
            pre_add_radii: Vec::new(),
            radii: Vec::new(),
            bounds: Bounds::new(),
        })
    }

    fn finish(self, sample_ends: Vec<usize>, terminal: std::ops::Range<usize>) -> InkPenInk {
        InkPenInk {
            points: self.points,
            #[cfg(test)]
            pre_add_radii: self.pre_add_radii,
            radii: self.radii,
            sample_ends,
            terminal,
            bounds: self.bounds.finish(),
        }
    }

    fn v1_factor(distance: f32) -> f32 {
        if distance < 4.2 {
            1.
        } else if distance < 9.5 {
            (((distance as f64 - 4.2_f64) / -5.3_f64).mul_add(0.4_f64, 0.4_f64) + 0.6_f64) as f32
        } else if distance < 35. {
            (((distance as f64 - 9.5_f64) / -25.5_f64).mul_add(0.5_f64, 0.5_f64) + 0.1_f64) as f32
        } else {
            0.1
        }
    }

    fn v1_candidate(&self, pressure: f32, distance: f32) -> f32 {
        let half = (Self::v1_factor(distance) + pressure) * 0.5;
        let candidate = half.mul_add(self.size, self.width) * 0.5;
        let change = (self.width - candidate).abs();
        if change > 1. {
            if candidate < self.width {
                self.width - 1.
            } else {
                self.width + 1.
            }
        } else if self.width < 1. && self.width > candidate {
            self.width - 0.5
        } else {
            candidate
        }
    }

    fn redraw_v1(
        &mut self,
        p: P,
        raw_pressure: f32,
        threshold: f32,
        initialize: &mut bool,
    ) -> Option<()> {
        if (p.x - self.last_tested.x).abs() < 1.5 && (p.y - self.last_tested.y).abs() < 1.5 {
            return Some(());
        }
        let distance = p.sub(self.last_tested).len();
        if !distance.is_finite() {
            return None;
        }
        if distance < threshold {
            let old = self.alternate;
            self.alternate = !self.alternate;
            if old {
                self.last_tested = p;
                return Some(());
            }
        } else {
            self.alternate = true;
        }

        let pressure = if self.tool == 1 || self.tool == 3 {
            0.5
        } else if raw_pressure > 1. {
            1.
        } else {
            raw_pressure
        };
        if *initialize {
            self.control = p;
            self.width = self.size * pressure;
            self.last_tested = p;
            *initialize = false;
            return Some(());
        }

        let target = self.v1_candidate(pressure, distance).max(self.size / 10.);
        let control = self.control;
        let mid = control.mid(p);
        let quad = Quad::new(self.start, control, mid);
        if !quad.length.is_finite() || !target.is_finite() {
            return None;
        }
        let n = Self::repeat(
            self.width.min(target).trunc(),
            quad.length,
            self.max_generated_dots.saturating_sub(self.points.len()),
        )?;
        if quad.length > 0. {
            let mut d = 0.;
            let step = quad.length / n as f32;
            let dw = (target - self.width) / n as f32;
            let mut width = self.width;
            for _ in 0..n {
                if d > quad.length {
                    break;
                }
                if !self.point(quad.at(d), width * 0.5) {
                    return None;
                }
                d += step;
                width += dw;
            }
        }
        self.width = target;
        self.start = mid;
        self.control = p;
        self.last_tested = p;
        Some(())
    }

    fn terminal_v1(&mut self, end: P, raw_pressure: f32, initialize: bool) -> Option<usize> {
        if initialize {
            let begin = self.points.len();
            if !self.point(end, self.size * 0.25) {
                return None;
            }
            self.width = self.size * 0.5;
            return Some(self.points.len() - begin);
        }
        let pressure = if self.tool == 1 || self.tool == 3 {
            0.5
        } else if raw_pressure > 1. {
            1.
        } else {
            raw_pressure
        };
        let distance = end.sub(self.last_tested).len();
        if !distance.is_finite() {
            return None;
        }
        let target = self.v1_candidate(pressure, distance).max(self.size / 10.);
        let control = self.control;
        let midpoint = control.mid(end);
        self.bounds.rect(&[self.start, control, midpoint, end], 1.);
        let begin = self.points.len();
        if self.alternate {
            let path = Cubic::new([self.start, control, midpoint, end]);
            path_emission(self, path.length, target, |d| path.at(d))?;
        } else {
            let path = Quad::new(self.start, control, end);
            path_emission(self, path.length, target, |d| path.at(d))?;
        }
        Some(self.points.len() - begin)
    }

    fn redraw_v1_no_curve(&mut self, p: P, raw_pressure: f32, initialize: &mut bool) -> Option<()> {
        let pressure = if self.tool == 1 {
            0.5
        } else if raw_pressure > 1. {
            1.
        } else {
            raw_pressure
        };
        let target = self.size * pressure;
        if *initialize {
            self.width = target;
            *initialize = false;
        }
        self.redraw_no_curve(p, target)
    }

    fn terminal_v1_no_curve(
        &mut self,
        end: P,
        raw_pressure: f32,
        initialize: bool,
    ) -> Option<usize> {
        let pressure = if self.tool == 1 {
            0.5
        } else if raw_pressure > 1. {
            1.
        } else {
            raw_pressure
        };
        let begin = self.points.len();
        if initialize {
            if !self.point(end, self.size * pressure * 0.5) {
                return None;
            }
        } else {
            self.terminal_no_curve(end, pressure)?;
        }
        Some(self.points.len() - begin)
    }
}

impl Pass {
    fn point(&mut self, p: P, radius: f32) -> bool {
        let radius = self.fixed_width_radius.unwrap_or(radius);
        let r = if radius < 1. { 1. } else { radius };
        if self.points.len() >= self.max_generated_dots
            || !p.x.is_finite()
            || !p.y.is_finite()
            || !r.is_finite()
            || !(r + 0.5).is_finite()
        {
            return false;
        }
        self.bounds.dot(p, r);
        self.points.push(Point {
            x: p.x as f64,
            y: p.y as f64,
        });
        #[cfg(test)]
        self.pre_add_radii.push(r);
        self.radii.push(r + 0.5);
        true
    }

    fn repeat(width: f32, length: f32, remaining_budget: usize) -> Option<usize> {
        let w = width as i32;
        let scaled = if w < 3 {
            length
        } else if w == 3 {
            length / 1.5
        } else if w <= 5 {
            length * 0.5
        } else if w <= 10 {
            length / 3.
        } else if w <= 15 {
            length * 0.25
        } else if w <= 20 {
            length / 5.
        } else if w <= 30 {
            length / 6.
        } else if w <= 40 {
            length / 7.
        } else if w <= 55 {
            length * 0.125
        } else if w <= 80 {
            length / 9.
        } else {
            length / 10.
        };
        let count = ((scaled.trunc().max(2.) + 1.) * 1.5).trunc();
        if !scaled.is_finite()
            || !count.is_finite()
            || count < 0.
            || count > remaining_budget as f32
        {
            return None;
        }
        Some((count as usize).max(1))
    }

    fn movement(&self, p: P, time: i64) -> (f32, f32) {
        let delta = p.sub(self.last_tested);
        let distance = delta.len();
        let dt = time.wrapping_sub(self.previous_time).wrapping_mul(1000);
        let ms = dt as f32;
        let denominator = if dt < 1 || self.previous_time == 0 {
            50_000.
        } else {
            ms
        };
        let scale = if self.screen_min == 0 {
            1.
        } else {
            1440. / self.screen_min as f32
        };
        let movement = ((distance * 10_000.) / denominator) * scale;
        (distance, movement)
    }

    fn factor(v: f32) -> f32 {
        if v < 4.2 {
            1.
        } else if v < 9.5 {
            let a = v + -4.2;
            let b = a / -5.3;
            b.mul_add(0.4, 0.4) + 0.6
        } else if v < 35. {
            let a = v + -9.5;
            let b = a / -25.5;
            b.mul_add(0.5, 0.5) + 0.1
        } else {
            0.1
        }
    }

    fn candidate(&self, pressure: f32, old_movement: f32, movement: f32) -> f32 {
        let avg = (old_movement + movement) * 0.5;
        let factor = Self::factor(avg);
        let half = (factor + pressure) * 0.5;
        let candidate = half.mul_add(self.size, self.width) * 0.5;
        let change = (self.width - candidate).abs();
        if change > 1. {
            if candidate < self.width {
                self.width - 1.
            } else {
                self.width + 1.
            }
        } else if self.width < 1. && self.width > candidate {
            self.width - 0.5
        } else {
            candidate
        }
    }

    fn redraw(&mut self, p: P, pressure: f32, time: i64, threshold: f32) -> Option<()> {
        if (p.x - self.last_tested.x).abs() < 1.5 && (p.y - self.last_tested.y).abs() < 1.5 {
            return Some(());
        }
        let (distance, movement) = self.movement(p, time);
        if !distance.is_finite() || !movement.is_finite() {
            return None;
        }
        let old_movement = self.movement;
        self.previous_time = time;
        self.movement = movement;
        if distance < threshold {
            let old = self.alternate;
            self.alternate = !self.alternate;
            if old {
                self.last_tested = p;
                return Some(());
            }
        } else {
            self.alternate = true;
        }

        let target = self
            .candidate(pressure, old_movement, movement)
            .max(self.size / 10.);
        let control = self.control;
        let mid = control.mid(p);
        let quad = Quad::new(self.start, control, mid);
        if !quad.length.is_finite() || !target.is_finite() {
            return None;
        }
        let n = Self::repeat(
            self.width.min(target).trunc(),
            quad.length,
            self.max_generated_dots.saturating_sub(self.points.len()),
        )?;
        // Native reDrawLine emits no callback points for a zero-length
        // quadratic. Its bookkeeping still advances below, but sampling an
        // empty SmPath segment list would not be valid.
        if quad.length > 0. {
            let mut d = 0.;
            let step = quad.length / n as f32;
            let dw = (target - self.width) / n as f32;
            let mut w = self.width;
            for _ in 0..n {
                if d > quad.length {
                    break;
                }
                if !self.point(quad.at(d), w * 0.5) {
                    return None;
                }
                d += step;
                w += dw;
            }
        }
        self.width = target;
        self.start = mid;
        self.control = p;
        self.last_tested = p;
        Some(())
    }

    fn redraw_no_curve(&mut self, p: P, target: f32) -> Option<()> {
        if (p.x - self.last_tested.x).abs() < 1.5 && (p.y - self.last_tested.y).abs() < 1.5 {
            return Some(());
        }
        if !target.is_finite() {
            return None;
        }
        let delta = p.sub(self.last_tested);
        let length = delta.len();
        if !length.is_finite() {
            return None;
        }
        let n = Self::repeat(
            self.width.min(target).trunc(),
            length,
            self.max_generated_dots.saturating_sub(self.points.len()),
        )?;
        if length > 0. {
            let step = length / n as f32;
            let dw = (target - self.width) / n as f32;
            let mut d = 0.;
            let mut width = self.width;
            for _ in 0..n {
                if d > length {
                    break;
                }
                // SmPath stores the line endpoint's 15-bit parameter and
                // interpolates it with Base's packed-parameter scale.
                let t1 = 32767. * f32::from_bits(0x3800_00fd);
                let t = (d * t1) / length;
                if !self.point(self.last_tested.lerp(p, t), width * 0.5) {
                    return None;
                }
                d += step;
                width += dw;
            }
        }
        self.width = target;
        self.last_tested = p;
        Some(())
    }

    fn terminal_no_curve(&mut self, end: P, pressure: f32) -> Option<usize> {
        let target = pressure * self.size;
        let begin = self.points.len();
        let start = self.last_tested;
        self.bounds.rect(&[start, end], 1.);
        self.redraw_no_curve(end, target)?;
        Some(self.points.len() - begin)
    }

    fn terminal(&mut self, end: P, pressure: f32, event_time: i64) -> Option<usize> {
        let raw = pressure;
        let pressure = if self.tool == 1 || self.tool == 3 {
            0.5
        } else if raw > 1. {
            1.
        } else {
            raw
        };
        let (_, movement) = self.movement(end, event_time);
        if !movement.is_finite() {
            return None;
        }
        let target = self
            .candidate(pressure, self.movement, movement)
            .max(self.size / 10.);
        let rect_control = self.control;
        let midpoint = rect_control.mid(end);
        self.bounds
            .rect(&[self.start, rect_control, midpoint, end], 1.);
        let start = self.start;
        let curve = if self.alternate {
            let path = Cubic::new([start, rect_control, midpoint, end]);
            path_emission(self, path.length, target, |d| path.at(d))?
        } else {
            let path = Quad::new(start, rect_control, end);
            path_emission(self, path.length, target, |d| path.at(d))?
        };
        Some(curve)
    }
}

fn path_emission(
    pass: &mut Pass,
    length: f32,
    target: f32,
    at: impl Fn(f32) -> P,
) -> Option<usize> {
    if length <= 0. {
        return Some(0);
    }
    if !length.is_finite() || !target.is_finite() {
        return None;
    }
    let n = Pass::repeat(
        pass.width.min(target).trunc(),
        length,
        pass.max_generated_dots.saturating_sub(pass.points.len()),
    )?;
    let begin = pass.points.len();
    let mut d = 0.;
    let step = length / n as f32;
    let dw = (target - pass.width) / n as f32;
    let mut w = pass.width;
    for _ in 0..n {
        if d > length {
            break;
        }
        if !pass.point(at(d), w * 0.5) {
            return None;
        }
        d += step;
        w += dw;
    }
    Some(pass.points.len() - begin)
}

/// Prepare one saved V4 stroke for explicit host context. This function does
/// not select the Drawing caller's StrokeType branch or infer runtime state.
#[cfg(test)]
pub(super) fn prepare(s: &Stroke, context: RuntimeContext) -> Option<InkPenInk> {
    prepare_bounded(s, context, MAX_GENERATED_DOTS)
}

pub(super) fn prepare_bounded(
    s: &Stroke,
    context: RuntimeContext,
    max_generated_dots: usize,
) -> Option<InkPenInk> {
    let r = s.rendering.as_ref()?;
    if context.screen_width > i32::MAX as u32
        || context.screen_height > i32::MAX as u32
        || !matches!(
            r.advanced_settings.as_deref(),
            Some("") | Some("4;") | Some("18;0;100;")
        )
    {
        return None;
    }
    let mut pass = Pass::from_saved_stroke(s, r, &context, max_generated_dots)?;
    let first = pass.start;
    let raw_pressure = s.pressures[0] as f32;
    let pressure = if r.tool_type_raw == 1 || (context.curve_enabled && r.tool_type_raw == 3) {
        0.5
    } else {
        raw_pressure
    };
    pass.width = pressure * pass.size;
    let mut sample_ends = vec![0; s.points.len()];
    let (terminal_start, terminal_end);
    if context.curve_enabled {
        if !pass.point(first, pass.width * 0.5) {
            return None;
        }
        sample_ends[0] = 1;
        for ((point, (raw, timestamp)), sample_end) in s
            .points
            .iter()
            .zip(s.pressures.iter().zip(&s.timestamps))
            .zip(sample_ends.iter_mut())
            .skip(1)
        {
            let raw = *raw as f32;
            let pressure = if r.tool_type_raw == 1 || r.tool_type_raw == 3 {
                0.5
            } else if raw > 1. {
                1.
            } else {
                raw
            };
            pass.redraw(
                (*point).into(),
                pressure,
                *timestamp,
                if r.tool_type_raw == 1 { 50. } else { 5. },
            )?;
            *sample_end = pass.points.len();
        }
        terminal_start = pass.points.len();
        if s.points.len() > 1 {
            let last = s.points.len() - 1;
            let event_time = s.timestamps[last].wrapping_sub(s.timestamps[0]);
            pass.terminal(s.points[last].into(), s.pressures[last] as f32, event_time)?;
            // The saved caller unions endPen's rectangle and applies RectF::grow(1).
            pass.bounds.grow(1.);
        }
        terminal_end = pass.points.len();
    } else {
        pass.bounds.dot(first, 0.);
        for ((point, raw), sample_end) in s
            .points
            .iter()
            .zip(&s.pressures)
            .zip(sample_ends.iter_mut())
            .skip(1)
        {
            let raw = *raw as f32;
            let pressure = if r.tool_type_raw == 1 {
                0.5
            } else if raw > 1. {
                1.
            } else {
                raw
            };
            pass.redraw_no_curve((*point).into(), pressure * pass.size)?;
            *sample_end = pass.points.len();
        }
        terminal_start = pass.points.len();
        if s.points.len() > 1 {
            let last = s.points.len() - 1;
            let raw = s.pressures[last] as f32;
            let pressure = if r.tool_type_raw == 1 {
                0.5
            } else if raw > 1. {
                1.
            } else {
                raw
            };
            pass.terminal_no_curve(s.points[last].into(), pressure)?;
            pass.bounds.grow(1.);
        } else {
            // endPen_NoCurve still unions a one-pixel-inset point rectangle;
            // RedrawPen then grows the resulting rectangle by one more pixel.
            pass.bounds.rect(&[first], 1.);
            pass.bounds.grow(1.);
        }
        terminal_end = pass.points.len();
    }
    Some(pass.finish(sample_ends, terminal_start..terminal_end))
}

/// Test-only reconstruction of the saved InkPen V1 drawable. This remains a
/// separate policy from V4 because V1 movement is distance/threshold based and
/// does not consume timestamps or display resolution.
#[cfg(test)]
pub(super) fn prepare_v1(s: &Stroke, context: RuntimeContext) -> Option<InkPenInk> {
    prepare_v1_bounded(s, context, MAX_GENERATED_DOTS)
}

pub(super) fn prepare_v1_bounded(
    s: &Stroke,
    context: RuntimeContext,
    max_generated_dots: usize,
) -> Option<InkPenInk> {
    let r = s.rendering.as_ref()?;
    if s.points.len() < 2
        || (r.properties.fixed_width && r.style.fixed_width.is_some_and(|width| width > 200.))
    {
        return None;
    }
    let mut pass = Pass::from_saved_stroke(s, r, &context, max_generated_dots)?;
    let mut sample_ends = vec![0];
    let mut initialize = true;
    let threshold = if r.tool_type_raw == 1 { 50. } else { 5. };

    for index in 1..s.points.len() {
        let p: P = s.points[index].into();
        let raw_pressure = s.pressures[index] as f32;
        if context.curve_enabled {
            pass.redraw_v1(p, raw_pressure, threshold, &mut initialize)?;
        } else {
            pass.redraw_v1_no_curve(p, raw_pressure, &mut initialize)?;
        }
        sample_ends.push(pass.points.len());
    }

    let terminal_start = pass.points.len();
    let final_point: P = (*s.points.last()?).into();
    let terminal_count = if context.curve_enabled {
        pass.terminal_v1(final_point, *s.pressures.last()? as f32, initialize)?
    } else {
        pass.terminal_v1_no_curve(final_point, *s.pressures.last()? as f32, initialize)?
    };
    let terminal_end = terminal_start + terminal_count;
    if terminal_end != pass.points.len() {
        return None;
    }
    pass.bounds.grow(1.);
    Some(pass.finish(sample_ends, terminal_start..terminal_end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ink::disk_stream_sha256;
    use crate::{StrokeProperties, StrokeStyle};

    fn sample_stroke(setting: Option<&str>) -> Stroke {
        Stroke {
            rendering: Some(StrokeRendering {
                metadata: None,
                pen_name: Some(PEN.into()),
                advanced_settings: setting.map(str::to_owned),
                tool_type_raw: 1,
                properties: StrokeProperties {
                    compressed: true,
                    replay_only: false,
                    stylus_channels: false,
                    eraser: false,
                    fixed_width: false,
                    millisecond_timestamps: false,
                    top_layer_pen: false,
                    alpha_lock: false,
                    binary_added: false,
                    generated: false,
                    fixed_opacity: false,
                    rainbow_effect: false,
                    straighten: false,
                    reveal_mode: false,
                },
                style: StrokeStyle {
                    pen_size: Some(10.0),
                    stroke_type_raw: Some(0),
                    ..Default::default()
                },
            }),
            points: [(0., 0.), (10., 0.), (20., 0.), (30., 10.)]
                .map(|(x, y)| Point { x, y })
                .to_vec(),
            bbox: BoundingBox::default(),
            pressures: vec![0.25, 0.5, 0.75, 1.],
            timestamps: vec![10, 20, 30, 40],
            tilts: vec![],
            orientations: vec![],
            color: None,
            pen_width: 10.,
        }
    }

    fn context(curve_enabled: bool) -> RuntimeContext {
        RuntimeContext {
            curve_enabled,
            screen_width: 1920,
            screen_height: 1080,
        }
    }

    #[test]
    fn v4_native_callback_stream_depends_on_display_size() {
        let stroke = sample_stroke(Some(""));
        for (width, height, hash) in [
            (
                1920,
                1080,
                "7b08daf7b07bd579c26d04009dfa4f13858858fc35508c24c66fb21ce4ed84e6",
            ),
            (
                1080,
                1920,
                "7b08daf7b07bd579c26d04009dfa4f13858858fc35508c24c66fb21ce4ed84e6",
            ),
            (
                1440,
                2560,
                "bb09ffd551982d699083f45c12309e3c18fbf4ccc3f177247b31e13bc7d2be2b",
            ),
            (
                2048,
                1536,
                "5888d43e314d7ab460770a96649c110fd35edd6f0abb29aa9a4417532afc205d",
            ),
            (
                0,
                1080,
                "bb09ffd551982d699083f45c12309e3c18fbf4ccc3f177247b31e13bc7d2be2b",
            ),
        ] {
            let ink = prepare(
                &stroke,
                RuntimeContext {
                    curve_enabled: true,
                    screen_width: width,
                    screen_height: height,
                },
            )
            .unwrap();
            assert_eq!(
                disk_stream_sha256(&ink.points, &ink.radii),
                hash,
                "{width}x{height}"
            );
        }
        assert!(prepare(&sample_stroke(None), context(true)).is_none());
    }

    #[test]
    fn single_v4_tap_bounds_use_draw_radius_before_the_buffer_inset() {
        let mut stroke = sample_stroke(Some("4;"));
        stroke.points = vec![Point { x: 20., y: 30. }];
        stroke.pressures = vec![0.5];
        stroke.timestamps = vec![0];
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.tool_type_raw = 2;
        rendering.style.pen_size = Some(8.);
        let ink = prepare(&stroke, context(true)).unwrap();
        assert_eq!(ink.pre_add_radii, [2.]);
        assert_eq!(ink.radii, [2.5]);
        assert_eq!(ink.sample_ends, [1]);
        assert_eq!(ink.terminal, 1..1);
        assert_eq!(
            [
                ink.bounds.x_min,
                ink.bounds.y_min,
                ink.bounds.x_max,
                ink.bounds.y_max
            ],
            [18., 28., 22., 32.]
        );
    }

    #[test]
    fn v4_uncompressed_line_attributes_all_native_stamps_to_the_saved_samples() {
        let mut stroke = sample_stroke(Some("4;"));
        stroke.points = [(5., 7.), (15., 11.), (21., 23.)]
            .map(|(x, y)| Point { x, y })
            .to_vec();
        stroke.pressures = vec![0.2, 0.65, 0.9];
        stroke.timestamps = vec![100, 112, 128];
        let r = stroke.rendering.as_mut().unwrap();
        r.style.pen_size = Some(8.);
        r.tool_type_raw = 2;
        r.properties.compressed = false;
        let ink = prepare(
            &stroke,
            RuntimeContext {
                curve_enabled: false,
                screen_width: 1440,
                screen_height: 2560,
            },
        )
        .unwrap();
        assert_eq!(ink.sample_ends, [0, 16, 26]);
        assert_eq!(ink.terminal, 26..26);
        assert_eq!(
            [ink.points[0].x, ink.points[0].y, f64::from(ink.radii[0])],
            [5., 7., 1.5]
        );
        let last = ink.points.last().unwrap();
        for (actual, expected) in [
            (last.x, 20.4),
            (last.y, 21.8),
            (f64::from(*ink.radii.last().unwrap()), 4.),
        ] {
            assert!((actual - expected).abs() < 2e-5);
        }
    }

    fn five_sample_stroke() -> Stroke {
        let mut stroke = sample_stroke(None);
        stroke.points = [(0., 0.), (10., 0.), (20., 10.), (28., 14.), (40., 0.)]
            .map(|(x, y)| Point { x, y })
            .to_vec();
        stroke.pressures = vec![0.2, 0.4, 0.6, 0.8, 1.];
        stroke.timestamps = vec![10, 20, 30, 40, 50];
        stroke
    }

    #[test]
    fn v1_page_admits_tools_three_and_four_with_native_geometry_and_saved_paint() {
        for (curved, tool, expected) in [
            (
                true,
                3,
                "bf3479cb83014fb6b8c79afbbf1c55a18bb60477004dc73fac5cd255fbf8e4aa",
            ),
            (
                true,
                4,
                "8b994792c489cd42921f9fbd4c50c93875961f8fa6d27c47ae39467efbfaac42",
            ),
            (
                false,
                3,
                "c3d3b401ee7e0b7a2e0ea99e527ae500c5aae93a422ac8b1ecc0b48b6585ad5e",
            ),
            (
                false,
                4,
                "c3d3b401ee7e0b7a2e0ea99e527ae500c5aae93a422ac8b1ecc0b48b6585ad5e",
            ),
        ] {
            let mut stroke = five_sample_stroke();
            let rendering = stroke.rendering.as_mut().unwrap();
            rendering.style.color_argb = Some(0xff336699);
            rendering.tool_type_raw = tool;
            rendering.properties.compressed = curved;
            if !curved {
                stroke.points = [
                    (7.25, 3.5),
                    (8.5, 10.),
                    (16.25, 12.75),
                    (24.5, 4.25),
                    (32.75, 18.5),
                ]
                .map(|(x, y)| Point { x, y })
                .to_vec();
                stroke.pressures = vec![0.2, 0.35, 0.5, 0.65, 0.8];
                stroke.timestamps = vec![100, 117, 134, 151, 168];
                rendering.style.pen_size = Some(4.);
                stroke.pen_width = 4.;
            }
            let ink = crate::ink::prepare_inkpen_v1_for_page(&stroke).unwrap();
            assert_eq!(disk_stream_sha256(&ink.points, &ink.radii), expected);
            assert_eq!(ink.argb, 0xff336699);
            if !curved {
                assert_eq!(ink.sample_ends, [0, 10, 23, 41, 66]);
                assert_eq!(ink.terminal, 66..66);
            }
            assert_eq!(
                crate::prepare_stroke_for_page(&stroke, false).support,
                crate::InkSupport::Reconstructed
            );
        }
        for (tool, setting) in [(5, None), (3, Some("4;"))] {
            let mut stroke = five_sample_stroke();
            let rendering = stroke.rendering.as_mut().unwrap();
            rendering.properties.compressed = false;
            rendering.tool_type_raw = tool;
            rendering.advanced_settings = setting.map(str::to_owned);
            rendering.style.color_argb = Some(0xff336699);
            assert!(crate::ink::prepare_inkpen_v1_for_page(&stroke).is_none());
            assert_eq!(
                crate::prepare_stroke_for_page(&stroke, false).support,
                crate::InkSupport::Approximate
            );
        }
    }

    #[test]
    fn v1_fixed_width_streams_preserve_native_replay_boundaries() {
        for (tool, curve, width, ends, terminal, hash) in [
            (
                1,
                true,
                0.5f32,
                &[0, 0, 0, 16, 16][..],
                16..35,
                "cb73a802571cf123b2fe1189a0960e8204a0b22e9a939c8bcbeb03bb189549a3",
            ),
            (
                1,
                true,
                6f32,
                &[0, 0, 0, 16, 16][..],
                16..35,
                "790c2b854406383eaa6930091eef1eff6b47ceb41911b80dba6d79bde1c66bdd",
            ),
            (
                3,
                true,
                30f32,
                &[0, 0, 13, 22, 31][..],
                31..38,
                "4894fdc9fc79f6a24447a50f960f2781393d09cf3693d703d4845f121f001017",
            ),
            (
                0,
                false,
                6f32,
                &[0, 9, 21, 25, 35][..],
                35..35,
                "3b15f50815a155038d68991ffb2b4e339a069b46b1782b680d5f495f259c7528",
            ),
            (
                4,
                false,
                12f32,
                &[0, 9, 21, 25, 35][..],
                35..35,
                "6e7890b6aca2bfeb3e65a0e36294c90b0f6ce8ac34a2ada3626c17082f11e7a7",
            ),
        ] {
            let mut stroke = five_sample_stroke();
            let r = stroke.rendering.as_mut().unwrap();
            r.tool_type_raw = tool;
            r.properties.compressed = curve;
            r.properties.fixed_width = true;
            r.style.fixed_width = Some(width);
            let ink = prepare_v1(&stroke, context(curve)).unwrap();
            assert_eq!(ink.sample_ends, ends);
            assert_eq!(ink.terminal, terminal);
            assert_eq!(disk_stream_sha256(&ink.points, &ink.radii), hash);
        }
    }

    #[test]
    fn v1_invalid_fixed_widths_are_excluded_from_page_and_native_geometry() {
        let mut stroke = sample_stroke(None);
        stroke.rendering.as_mut().unwrap().properties.fixed_width = true;
        for width in [
            None,
            Some(-1.),
            Some(f32::NAN),
            Some(f32::INFINITY),
            Some(f32::NEG_INFINITY),
            Some(200.0_f32.next_up()),
        ] {
            stroke.rendering.as_mut().unwrap().style.fixed_width = width;
            assert!(prepare_v1(&stroke, context(true)).is_none());
            assert!(
                crate::ink::prepare_inkpen_v1_for_page_with_fixed_width(&stroke, true).is_none()
            );
        }
    }

    #[test]
    fn cubic_sampler_matches_native_length_and_position() {
        let cubic = Cubic::new(
            [(1.25, -3.5), (18., 72.), (-42., 15.), (96., 41.)].map(|(x, y)| P { x, y }),
        );
        assert_eq!(cubic.length.to_bits(), 0x430851b8);
        let position = cubic.at(f32::from_bits(0x418851b8));
        assert_eq!(
            [position.x.to_bits(), position.y.to_bits()],
            [0x4082d78f, 0x415a0cae]
        );
    }
    #[test]
    fn v1_vector_candidate_is_one_alpha_path_with_stamp_prefix_boundaries() {
        let mut input = sample_stroke(None);
        input.rendering.as_mut().unwrap().style.color_argb = Some(0x8033_6699);
        let ink = prepare_v1(&input, context(true)).unwrap();
        assert_eq!(
            disk_stream_sha256(&ink.points, &ink.radii),
            "729db51fe3a6d6d8062a3e5cc99273f5023e971a517468133368d01ae124103c"
        );
        assert_eq!(ink.sample_ends.last().copied(), Some(ink.terminal.start));
        assert_eq!(ink.terminal.end, ink.points.len());

        let page_prepared = crate::prepare_stroke_for_page(&input, false);
        assert_eq!(
            page_prepared.sample_ends.as_deref(),
            Some(&[0, 0, 0, 25][..])
        );
        assert_eq!(page_prepared.points.len(), 25);
        assert_eq!(page_prepared.opacity, 128.0 / 255.0);
        assert_eq!(page_prepared.color, "#336699");
        assert_eq!(page_prepared.profile, Some("InkPen"));
        let context_free = crate::prepare_stroke(&input, false);
        assert!(context_free.sample_ends.is_none());
        assert!(context_free.dot_radii.is_none());

        let candidate = crate::render::inkpen_v1_vector_candidate_svg(
            &ink.points,
            &ink.radii,
            &ink.sample_ends,
            ink.terminal.clone(),
            "#336699",
            0.5,
            [128, 64],
            true,
        )
        .expect("bounded V1 vector candidate");
        let svg = &candidate.svg;
        assert_eq!(
            candidate.sample_ends.last().copied(),
            Some(ink.terminal.end)
        );
        assert_eq!(candidate.sample_ends.len(), ink.sample_ends.len());
        assert_eq!(
            candidate.source_event_path_ends.len(),
            candidate.sample_ends.len()
        );
        let xml = roxmltree::Document::parse(svg).unwrap();
        let path = xml
            .descendants()
            .find(|node| node.has_tag_name("path"))
            .expect("single union path");
        let paths = xml
            .descendants()
            .filter(|node| node.has_tag_name("path"))
            .collect::<Vec<_>>();
        assert_eq!(paths.len(), 1);
        assert_eq!(path.attribute("fill"), Some("#336699"));
        assert_eq!(path.attribute("fill-opacity"), None);
        assert_eq!(
            path.attribute("data-replay-lengths")
                .unwrap()
                .split(',')
                .count(),
            ink.points.len()
        );
        let data = path.attribute("d").unwrap();
        assert_eq!(data.matches('Z').count(), ink.points.len());
        assert_eq!(data.matches('L').count(), ink.points.len() * 95);
        let lengths = path
            .attribute("data-replay-lengths")
            .unwrap()
            .split(',')
            .map(|value| value.parse::<usize>().unwrap())
            .collect::<Vec<_>>();
        assert!(lengths.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(lengths.last().copied(), Some(data.len()));
        for (event_index, (&end, &path_end)) in candidate
            .sample_ends
            .iter()
            .zip(&candidate.source_event_path_ends)
            .enumerate()
        {
            let stamp_end = if end == 0 { 0 } else { lengths[end - 1] };
            assert_eq!(
                path_end, stamp_end,
                "source event {event_index} path cutoff"
            );
        }

        let opacity_groups = xml
            .descendants()
            .filter(|node| node.has_tag_name("g") && node.attribute("opacity").is_some())
            .collect::<Vec<_>>();
        assert_eq!(opacity_groups.len(), 1);
        assert_eq!(opacity_groups[0].attribute("opacity"), Some("0.5"));

        // ReplaySvg.show(count) cuts at the path's per-stamp byte offsets.
        // It can reveal empty prefixes and then the terminal suffix without
        // splitting any generated polygon.
        let show = |count: usize| {
            if count >= lengths.len() {
                data.to_string()
            } else if count == 0 {
                String::new()
            } else {
                data[..lengths[count - 1]].to_string()
            }
        };
        assert_eq!(show(0), "");
        for count in [
            candidate.sample_ends[0],
            candidate.sample_ends[1],
            ink.terminal.start,
        ] {
            let prefix = show(count);
            assert_eq!(prefix.matches('Z').count(), count);
        }
        assert_eq!(
            show(ink.terminal.end).matches('Z').count(),
            ink.points.len()
        );
        assert_eq!(show(ink.terminal.end), data);

        #[cfg(feature = "pdf")]
        {
            let page = crate::RenderedPage::new(0, 128, 64, svg.clone());
            let pdf = crate::render_svg_pages_pdf(&[page], &crate::PdfOptions::default())
                .expect("the vector-only V1 candidate must lower to PDF");
            let document = lopdf::Document::load_mem(&pdf).unwrap();
            assert!(document.objects.values().all(|object| {
                !matches!(
                    object,
                    lopdf::Object::Stream(stream)
                        if stream.dict.get(b"Subtype").ok()
                            == Some(&lopdf::Object::Name(b"Image".to_vec()))
                )
            }));
        }
    }

    #[test]
    fn v1_vector_candidate_rejects_unbounded_output() {
        let points = vec![
            Point {
                x: 1.0e30,
                y: 1.0e30,
            };
            2048
        ];
        let radii = vec![1.0e30_f32; points.len()];
        assert!(
            crate::render::inkpen_v1_vector_candidate_svg(
                &points,
                &radii,
                &[0],
                0..points.len(),
                "#000000",
                1.0,
                [128, 64],
                false,
            )
            .is_none()
        );
    }

    #[test]
    fn v1_vector_candidate_preserves_empty_event_cutoffs_and_folds_terminal_into_last() {
        let points = [
            Point { x: 1.0, y: 1.0 },
            Point { x: 2.0, y: 2.0 },
            Point { x: 3.0, y: 3.0 },
        ];
        let candidate = crate::render::inkpen_v1_vector_candidate_svg(
            &points,
            &[2.0; 3],
            &[0, 0, 1],
            1..3,
            "#000000",
            1.0,
            [16, 16],
            true,
        )
        .expect("bounded event sequence");
        assert_eq!(candidate.sample_ends, [0, 0, 3]);
        assert_eq!(candidate.source_event_path_ends[0], 0);
        assert_eq!(candidate.source_event_path_ends[1], 0);
        let document = roxmltree::Document::parse(&candidate.svg).unwrap();
        let path = document
            .descendants()
            .find(|node| node.has_tag_name("path"))
            .unwrap();
        let lengths = path
            .attribute("data-replay-lengths")
            .unwrap()
            .split(',')
            .map(|value| value.parse::<usize>().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(lengths.len(), 3);
        assert_eq!(
            candidate.source_event_path_ends[2],
            *lengths.last().unwrap()
        );
    }

    #[cfg(feature = "pdf")]
    #[test]
    fn v1_fixed_width_requires_opt_in_for_public_exports_and_replay() {
        let mut stroke = sample_stroke(None);
        let r = stroke.rendering.as_mut().unwrap();
        r.properties.fixed_width = true;
        r.style.fixed_width = Some(6.0);
        r.style.color_argb = Some(0xff000000);
        let make_document = |s: Stroke| crate::Document {
            pages: vec![crate::Page {
                uuid: "fixed-width".into(),
                width: 128,
                height: 64,
                content_bbox: BoundingBox::default(),
                background_color: None,
                template: None,
                background: Default::default(),
                objects: vec![s.into()],
            }],
            metadata: Default::default(),
        };
        let document = make_document(stroke.clone());
        let mut generic = stroke.clone();
        generic.rendering.as_mut().unwrap().advanced_settings = Some("unsupported".into());
        generic.color = Some(crate::Color { r: 0, g: 0, b: 0 });
        let fallback = make_document(generic);
        let defaults = crate::RenderOptions::default();
        let svg = crate::render_document_svg(&document, &defaults)
            .remove(0)
            .svg;
        let pdf = crate::render_document_pdf(&document, &defaults, &crate::PdfOptions::default())
            .unwrap();
        assert_eq!(
            svg,
            crate::render_document_svg(&fallback, &defaults)
                .remove(0)
                .svg
        );
        assert_eq!(
            pdf,
            crate::render_document_pdf(&fallback, &defaults, &crate::PdfOptions::default())
                .unwrap()
        );
        let default_replay = crate::prepare_stroke_for_page_with_theme(
            &stroke,
            crate::RenderTheme::resolve(
                &document.pages[0],
                &document.metadata,
                crate::RenderColorMode::Light,
            ),
            &defaults,
        );
        let legacy_replay = crate::prepare_stroke_for_page(&stroke, false);
        assert_eq!(format!("{default_replay:?}"), format!("{legacy_replay:?}"));
        for scale in [0, 9, u32::MAX] {
            let options = crate::RenderOptions {
                inkpen_v1_output_scale: Some(scale),
                ..Default::default()
            };
            assert_eq!(
                svg,
                crate::render_document_svg(&document, &options)
                    .remove(0)
                    .svg
            );
            assert_eq!(
                pdf,
                crate::render_document_pdf(&document, &options, &crate::PdfOptions::default())
                    .unwrap()
            );
            let replay = crate::prepare_stroke_for_page_with_theme(
                &stroke,
                crate::RenderTheme::resolve(
                    &document.pages[0],
                    &document.metadata,
                    crate::RenderColorMode::Light,
                ),
                &options,
            );
            assert_eq!(format!("{default_replay:?}"), format!("{replay:?}"));
        }
        let opted = crate::RenderOptions {
            inkpen_v1_output_scale: Some(1),
            ..Default::default()
        };
        assert_ne!(
            svg,
            crate::render_document_svg(&document, &opted).remove(0).svg
        );
        assert_ne!(
            pdf,
            crate::render_document_pdf(&document, &opted, &crate::PdfOptions::default()).unwrap()
        );
        let replay = crate::prepare_stroke_for_page_with_theme(
            &stroke,
            crate::RenderTheme::resolve(
                &document.pages[0],
                &document.metadata,
                crate::RenderColorMode::Light,
            ),
            &opted,
        );
        assert_eq!(replay.profile, Some("InkPen"));
        assert_ne!(replay.points, default_replay.points);
    }
    #[cfg(feature = "pdf")]
    mod fixed_width_export_tests {
        include!("inkpen/fixed_width_export_tests.rs");
    }
    #[test]
    fn v4_three_scale_improves_svg_against_native_color_frame() {
        use std::io::Read;
        let mut stroke = sample_stroke(Some("4;"));
        stroke.rendering.as_mut().unwrap().style.color_argb = Some(0x80402010);
        let mut native = Vec::new();
        flate2::read::ZlibDecoder::new(
            include_bytes!("../../tests/fixtures/native/ink_misc/inkpen-v4-color-3x.rgba.zlib")
                .as_slice(),
        )
        .read_to_end(&mut native)
        .unwrap();
        assert_eq!(native.len(), 384 * 192 * 4);
        let page = crate::Page {
            uuid: "v4-3x".into(),
            width: 128,
            height: 64,
            content_bbox: BoundingBox::default(),
            background_color: None,
            template: None,
            background: Default::default(),
            objects: vec![stroke.into()],
        };
        let document = crate::Document {
            pages: vec![page],
            metadata: Default::default(),
        };
        let render = |scale| {
            let options = crate::RenderOptions {
                inkpen_profile: Some(crate::InkPenRenderProfile {
                    screen_width: 1920,
                    screen_height: 1080,
                }),
                inkpen_v4_output_scale: Some(scale),
                ..crate::RenderOptions::default()
            };
            let svg = crate::render_document_svg(&document, &options)
                .remove(0)
                .svg;
            let start = svg.find('>').unwrap() + 1;
            let end = svg.rfind("</svg>").unwrap();
            let body = svg[start..end]
                .trim_start()
                .strip_prefix(
                    "<rect fill=\"#fcfcfc\" height=\"64\" width=\"128\" x=\"0\" y=\"0\"/>",
                )
                .unwrap();
            let svg = format!(
                "{}<g transform=\"translate(0 64) scale(1 -1)\">{body}</g></svg>",
                &svg[..start]
            );
            let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).unwrap();
            let mut pixmap = resvg::tiny_skia::Pixmap::new(384, 192).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(3.0, 3.0),
                &mut pixmap.as_mut(),
            );
            if scale == 3 {
                let (x, y) = (47, 182);
                let native_center = ((192 - 1 - y) * 384 + x) * 4;
                let rendered_center = (y * 384 + x) * 4;
                for channel in 0..4 {
                    let expected = native[native_center + channel];
                    let actual = pixmap.data()[rendered_center + channel];
                    assert!(
                        expected.abs_diff(actual) <= 1,
                        "center channel {channel}: {actual} vs {expected}"
                    );
                }
            }
            native
                .as_chunks::<{ 384 * 4 }>()
                .0
                .iter()
                .rev()
                .flat_map(|row| row.as_chunks::<4>().0)
                .zip(pixmap.data().as_chunks::<4>().0)
                .map(|(a, b)| u64::from(a[3].abs_diff(b[3])))
                .sum::<u64>()
        };
        let baseline = render(1);
        let candidate = render(3);
        assert!(
            candidate < baseline / 5 && candidate < 10_000,
            "{candidate} vs {baseline}"
        );
    }
}
