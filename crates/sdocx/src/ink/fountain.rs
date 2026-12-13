//! Saved FountainPen V14/V16 geometry, traced from Samsung Notes 4.4.45.37.
//! Arithmetic stays float32 where the native implementation uses float32.
use super::path::{P, Quad};
use crate::{Point, Stroke};

// FountainPen V16 getInverseScale, canonical canvas inverse scale = 1.
const REPEAT: f32 = 0.82;

/// Native GLV16's uniform inverse canvas scale: length of the X basis, then
/// reciprocal. Keep the float32 multiply/add/sqrt/divide sequence explicit.
pub(super) fn inverse_scale(output_scale: f32) -> Option<f32> {
    if !output_scale.is_finite() || output_scale <= 0.0 {
        return None;
    }
    let x_squared = output_scale * output_scale;
    let squared_length = (x_squared + 0.0_f32) + 0.0_f32;
    let length = squared_length.sqrt();
    let inverse = 1.0_f32 / length;
    (inverse.is_finite() && inverse > 0.0).then_some(inverse)
}

struct Tolerance {
    large: f32,
    small: f32,
    last: P,
    previous: P,
    farthest: P,
    distance: f32,
}
impl Tolerance {
    fn new(p: P, t: f32) -> Self {
        Self {
            large: t,
            small: t / 5.,
            last: p,
            previous: p,
            farthest: p,
            distance: 0.,
        }
    }
    fn skip(&self, p: P) -> bool {
        let delta = p.sub(self.last);
        let d = delta.len();
        if d > self.large {
            return false;
        }
        if self.distance > 0. && d > self.small {
            let previous = self.last.sub(self.previous);
            if d * (previous.len() * 0.865) > delta.dot(previous) {
                return false;
            }
        }
        if self.distance > self.small {
            let delta = p.sub(self.farthest);
            if delta.len() > self.small {
                return delta.dot(self.farthest.sub(self.last)) >= 0.;
            }
        }
        true
    }
    fn drop(&mut self, p: P) {
        let d = self.last.sub(p).len();
        if d > self.distance {
            self.distance = d;
            self.farthest = p;
        }
    }
    fn accept(&mut self, p: P) {
        self.previous = self.last;
        self.last = p;
        self.distance = 0.;
    }
}
#[derive(Clone, Copy)]
struct Width {
    time: i64,
    raw: f32,
    value: f32,
}
#[derive(Default)]
struct History {
    widths: Vec<Width>,
    replay: bool,
}
impl History {
    fn width(&mut self, time: i64, raw: f32) -> f32 {
        if !self.replay {
            if self.widths.last().is_none_or(|w| w.time < time) {
                self.widths.push(Width {
                    time,
                    raw,
                    value: raw,
                });
            }
            return raw;
        }
        let Some(last) = self.widths.last() else {
            return raw;
        };
        if time > last.time {
            return raw;
        }
        let i = self.widths.partition_point(|w| w.time < time);
        if i == 0 || self.widths[i].time == time {
            return self.widths[i].value;
        }
        let a = self.widths[i - 1];
        let b = self.widths[i];
        a.value + (b.value - a.value) * (time - a.time) as f32 / (b.time - a.time) as f32
    }
    fn smooth(&mut self, stylus: bool) {
        let window = if stylus { 3 } else { 1 };
        let smoothing_start = if stylus { 9 } else { 3 };
        for i in 1..self.widths.len() {
            let end = (i + i.min(window)).min(self.widths.len());
            let mut sum = 0.;
            for w in &self.widths[i..end] {
                sum += w.raw;
            }
            let mut w = sum / (end - i) as f32;
            w = (w + w) * 0.5;
            if i > smoothing_start {
                let previous = self.widths[i - 1].value;
                w = (w - previous).mul_add(0.15, previous);
            }
            self.widths[i].value = w;
        }
        self.replay = true;
    }
}

#[cfg_attr(test, derive(Clone))]
pub(super) struct Dots {
    pub points: Vec<Point>,
    pub radii: Vec<f64>,
    pub sample_ends: Vec<usize>,
    pub directions: Option<Vec<Point>>,
    pub rgb: Option<Vec<[f32; 3]>>,
    pub rainbow_final_offset: Option<f32>,
    #[cfg(test)]
    pub rainbow_path_offsets: Vec<f32>,
}

#[derive(Clone, Copy)]
pub(super) enum Preparation<'a> {
    Saved,
    V14OutputScale(f32),
    /// Apply scale to V16 source sampling. Saved V14 keeps ordinary geometry.
    V16OutputScale(f32),
    V16IgnoreRainbow(Option<f32>),
    V17Rainbow(V17Rainbow<'a>),
}

#[derive(Clone, Copy)]
pub(super) struct V17Rainbow<'a> {
    pub palette_argb: &'a [u32],
    pub period: i32,
    pub offset: f32,
}

struct RainbowState<'a> {
    palette_argb: &'a [u32],
    period: f32,
    offset: f32,
    current_rgb: Option<[f32; 3]>,
    invalid: bool,
    #[cfg(test)]
    path_offsets: Vec<f32>,
}

impl RainbowState<'_> {
    fn color_at(&self, distance: f32) -> Option<[f32; 3]> {
        let sum = distance + self.offset;
        if !sum.is_finite() || sum < 0. || !self.period.is_finite() || self.period <= 0. {
            return None;
        }
        let phase = (sum % self.period) / self.period;
        if !phase.is_finite() || phase < 0. {
            return None;
        }
        // Native computes the division in double precision, stores as float,
        // then uses FMA for the per-sector remainder.
        let step = (1.0_f64 / self.palette_argb.len() as f64) as f32;
        let scaled = phase / step;
        if !scaled.is_finite() || scaled < 0. {
            return None;
        }
        let index = (scaled as usize).min(self.palette_argb.len() - 1);
        let next = (index + 1) % self.palette_argb.len();
        let fraction = (-(index as f32)).mul_add(step, phase) / step;
        if !fraction.is_finite() {
            return None;
        }
        let channel = |shift: u32| {
            let a = ((self.palette_argb[index] >> shift) & 0xff_u32) as f32;
            let b = ((self.palette_argb[next] >> shift) & 0xff_u32) as f32;
            (b - a).mul_add(fraction, a) / 255.0
        };
        let rgb = [channel(16), channel(8), channel(0)];
        rgb.iter()
            .all(|value| value.is_finite() && (0.0..=1.0).contains(value))
            .then_some(rgb)
    }

    fn advance(&mut self, length: f32) {
        self.offset += length;
        if !self.offset.is_finite() {
            self.invalid = true;
        }
        #[cfg(test)]
        self.path_offsets.push(self.offset);
    }
}
struct Pass<'a> {
    size: f32,
    repeat: f32,
    max_stamps: Option<usize>,
    attempted_stamps: usize,
    stamp_budget_exceeded: bool,
    short_move_threshold: f32,
    previous: P,
    midpoint: P,
    width: f32,
    residual: f32,
    alternate: bool,
    first: bool,
    tolerance: Tolerance,
    ratios: &'a mut [f32; 3],
    ratio_count: &'a mut usize,
    history: &'a mut History,
    rainbow: Option<RainbowState<'a>>,
    rainbow_rgb: Vec<[f32; 3]>,
    rainbow_stamp_budget: usize,
    store_rainbow_rgb: bool,
    dots: Dots,
}
impl Pass<'_> {
    fn dot(&mut self, p: P, r: f32, local_distance: Option<f32>) {
        self.first = false;
        if let Some(limit) = self.max_stamps {
            if self.attempted_stamps >= limit {
                self.stamp_budget_exceeded = true;
                return;
            }
            self.attempted_stamps += 1;
        }
        if let Some(rainbow) = &mut self.rainbow {
            if let Some(distance) = local_distance {
                match rainbow.color_at(distance) {
                    Some(rgb) => rainbow.current_rgb = Some(rgb),
                    None => rainbow.invalid = true,
                }
            }
            if self.store_rainbow_rgb {
                if self.dots.points.len() >= self.rainbow_stamp_budget
                    || self.rainbow_rgb.len() >= self.rainbow_stamp_budget
                {
                    rainbow.invalid = true;
                    return;
                } else if let Some(rgb) = rainbow.current_rgb {
                    self.rainbow_rgb.push(rgb);
                } else {
                    rainbow.invalid = true;
                    self.rainbow_rgb.push([0.0; 3]);
                }
            }
        }
        if !self.history.replay {
            return;
        }
        self.dots.points.push(Point {
            x: p.x as f64,
            y: p.y as f64,
        });
        self.dots.radii.push(r.max(0.1) as f64);
    }
    fn line(&mut self, p: P, pressure: f32, tilt: f32, time: i64) {
        if self.stamp_budget_exceeded {
            return;
        }
        if self.tolerance.skip(p) {
            self.tolerance.drop(p);
            return;
        }
        let delta = p.sub(self.previous);
        let distance = delta.len();
        if distance < self.short_move_threshold {
            self.alternate = !self.alternate;
            if !self.alternate {
                self.tolerance.drop(p);
                return;
            }
        } else {
            self.alternate = true;
        }
        let mid = self.previous.mid(p);
        let q = Quad::new(self.midpoint, self.previous, mid);
        self.ratios[*self.ratio_count % 3] = delta.y / distance;
        if *self.ratio_count == 0 {
            self.ratios.fill(delta.y / distance);
        }
        *self.ratio_count += 1;
        let ratio = ((self.ratios[0] + self.ratios[1]) + self.ratios[2]) / 3.;
        let pressure = pressure.min(1.);
        let pressure_term = (pressure + pressure) * 0.5;
        let raw = self.size / 3. + (tilt.mul_add(0.5, pressure_term) * self.size) * 0.5;
        let target = (((ratio * raw) as f64).mul_add(0.8, raw as f64) * 0.5) as f32;
        let step = self.size / if ratio > 0. { 4. } else { 2. };
        let limited = if (self.width - target).abs() > step {
            if self.width > target {
                self.width - step
            } else {
                self.width + step
            }
        } else {
            target
        };
        let width = self.history.width(
            time,
            limited
                .max((pressure * 0.7) * self.size)
                .max(self.size / 3.),
        );
        if q.length == 0. || q.length < self.residual {
            self.tolerance.drop(p);
            return;
        }
        if self.max_stamps.is_some()
            && !self.sampling_budget_allows((q.length - self.residual) / self.repeat)
        {
            return;
        }
        let count = ((q.length - self.residual) / self.repeat) as usize + 1;
        let increment = (width - self.width) / count as f32;
        let mut w = self.width;
        let mut d = self.residual;
        while d <= q.length {
            w += increment;
            self.dot(q.at(d), w * 0.5, Some(d));
            if self.stamp_budget_exceeded {
                return;
            }
            d += self.repeat;
        }
        if let Some(rainbow) = &mut self.rainbow {
            rainbow.advance(q.length);
        }
        self.residual = d - q.length;
        self.previous = p;
        self.midpoint = mid;
        self.width = width;
        self.tolerance.accept(p);
    }
    fn end(&mut self, p: P, time: i64) {
        if self.stamp_budget_exceeded {
            return;
        }
        if self.first {
            let width = self.history.width(time, self.size * 0.5);
            // The native V17 single-point path still evaluates rainbow at
            // local distance zero before appending its one stamp. Ordinary
            // V14/V16 passes keep their original no-color path.
            self.dot(
                self.previous,
                width * 0.5,
                self.rainbow.as_ref().map(|_| 0.0),
            );
        } else {
            let q = Quad::new(self.midpoint, self.previous, p);
            let mut d = self.residual;
            if q.length > 0. {
                if self.max_stamps.is_some()
                    && d <= q.length
                    && !self.sampling_budget_allows((q.length - d) / self.repeat)
                {
                    return;
                }
                while d <= q.length {
                    self.dot(q.at(d), self.width * 0.5, Some(d));
                    if self.stamp_budget_exceeded {
                        return;
                    }
                    d += self.repeat;
                }
            }
            if let Some(rainbow) = &mut self.rainbow {
                rainbow.advance(q.length);
            }
            self.dot(p, self.width * 0.5, None);
        }
    }

    fn sampling_budget_allows(&mut self, quotient: f32) -> bool {
        let Some(limit) = self.max_stamps else {
            return true;
        };
        let remaining = limit.saturating_sub(self.attempted_stamps);
        if !quotient.is_finite() || quotient >= remaining as f32 {
            self.stamp_budget_exceeded = true;
            return false;
        }
        true
    }
}

pub(super) fn prepare_v14_with_output_scale(s: &Stroke, output_scale: f32) -> Option<Dots> {
    prepare(s, Preparation::V14OutputScale(output_scale))
}

pub(super) fn prepare(s: &Stroke, mode: Preparation<'_>) -> Option<Dots> {
    let r = s.rendering.as_ref()?;
    let v14 = match r.advanced_settings.as_deref() {
        Some("14;") => true,
        Some("18;0;100;") => false,
        _ => return None,
    };
    // Both saved drawable versions consume ObjectStroke's saved style size.
    // A missing native size reads as zero, then Pen::SetSize clamps it to 0.4.
    let saved_size = r.style.pen_size.unwrap_or(0.);
    if !saved_size.is_finite() || saved_size < 0. {
        return None;
    }
    let size = saved_size.clamp(0.4, 800.);
    let input_supported = matches!(r.tool_type_raw, 1..=3);
    let fixed_width_supported = !r.properties.fixed_width
        || r.style
            .fixed_width
            .is_some_and(|w| (0. ..=1024.).contains(&w));
    // Legacy saved pressure quantization can produce small negative values.
    // Both profiles handle these through native width and stamp-radius floors.
    let minimum_pressure = -1.;
    let rainbow = match mode {
        Preparation::V14OutputScale(_) if !v14 => return None,
        Preparation::V16IgnoreRainbow(_)
            if v14
                || r.tool_type_raw != 2
                || r.properties.fixed_width
                || !r.properties.stylus_channels
                || !r.properties.rainbow_effect =>
        {
            return None;
        }
        Preparation::V17Rainbow(profile) => {
            if v14
                || r.tool_type_raw != 2
                || !r.properties.rainbow_effect
                || r.properties.fixed_width
                || r.properties.fixed_opacity
                || r.properties.alpha_lock
                || r.properties.replay_only
                || r.properties.reveal_mode
                || r.properties.top_layer_pen
                || r.properties.generated
                || !r.properties.binary_added
                || !r.properties.stylus_channels
                || r.style.stroke_type_raw.is_some_and(|value| value != 0)
                || r.style.line_type_raw.is_some_and(|value| value != 0)
                || profile.period <= 0
                || !profile.offset.is_finite()
                || profile.offset < 0.0
                || !(2..=256).contains(&profile.palette_argb.len())
            {
                return None;
            }
            Some(profile)
        }
        _ => None,
    };
    if r.pen_name.as_deref() != Some("com.samsung.android.sdk.pen.pen.preload.FountainPen")
        || !input_supported
        || !fixed_width_supported
        || r.properties.eraser
        || r.properties.straighten
        || (r.properties.rainbow_effect
            && rainbow.is_none()
            && !matches!(mode, Preparation::V16IgnoreRainbow(_)))
        || s.points.is_empty()
        || s.pressures.len() != s.points.len()
        || s.timestamps.len() != s.points.len()
        || s.timestamps
            .iter()
            .any(|&time| i32::try_from(time).is_err())
        || (!s.tilts.is_empty() && s.tilts.len() != s.points.len())
        || !size.is_finite()
        || size <= 0.
        || s.points
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite() || p.x.abs() > 1e7 || p.y.abs() > 1e7)
        || s.pressures
            .iter()
            .any(|&v| v < minimum_pressure || !(v as f32).is_finite())
        || s.tilts.iter().any(|&v| !(v as f32).is_finite())
    {
        return None;
    }
    // The native Model getter returns zero when this V14/V16 style value is
    // absent, and RedrawPen copies that value into drawable+44.
    let tolerance = r.style.initial_tolerance.unwrap_or(0.);
    if !(0. ..=1000.).contains(&tolerance) {
        return None;
    }
    // Bound expansion before allocating: native fixed-distance stamping can
    // otherwise turn a tiny hostile input into billions of prepared points.
    let distance: f64 = s
        .points
        .windows(2)
        .map(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y))
        .sum();
    if distance > 400_000. || s.points.len() > 100_000 {
        return None;
    }
    if rainbow.is_some() && (distance > f64::from(REPEAT) * 32_000.0 || s.points.len() > 32_768) {
        return None;
    }
    if v14 {
        if let Preparation::V14OutputScale(scale) = mode {
            let repeat = REPEAT * inverse_scale(scale)?;
            if !repeat.is_finite()
                || repeat <= 0.
                || s.points.len() > 8192
                || distance / f64::from(repeat) > 8190.
            {
                return None;
            }
            let dots = super::fountain_v14::prepare_with_repeat(s, size, tolerance, repeat);
            return (dots.points.len() <= 8192).then_some(dots);
        }
        return Some(super::fountain_v14::prepare(s, size, tolerance));
    }
    let output_scale = match mode {
        Preparation::V16OutputScale(scale) => Some(scale),
        Preparation::V16IgnoreRainbow(scale) => scale,
        _ => None,
    };
    let repeat = match output_scale {
        Some(scale) => {
            let inverse_scale = inverse_scale(scale)?;
            if scale == 1.0 {
                REPEAT
            } else {
                REPEAT * inverse_scale
            }
        }
        None => REPEAT,
    };
    if !repeat.is_finite() || repeat <= 0.0 {
        return None;
    }
    // Scaled sampling can increase the source-generated stamp count. Bound
    // this opt-in route before it can expand a modest stroke into unbounded
    // SVG work; the unscaled compatibility path keeps its historical budget.
    let max_stamps: Option<usize> = output_scale.map(|_| 32_000);
    let stylus = r.tool_type_raw == 2;
    let pressure_at = |i| if stylus { s.pressures[i] as f32 } else { 0.5 };
    let first = P::from(s.points[0]);
    let mut history = History::default();
    let mut ratios = [0.; 3];
    let mut ratio_count = 0;
    let mut output = None;
    let mut attempted_scaled_stamps = 0;
    for _ in 0..2 {
        let store_rainbow_rgb = history.replay;
        let width = history.width(s.timestamps[0], (size * 0.5) * pressure_at(0).min(1.));
        let mut pass = Pass {
            size,
            repeat,
            max_stamps: max_stamps.map(|limit| limit.saturating_sub(attempted_scaled_stamps)),
            attempted_stamps: 0,
            stamp_budget_exceeded: false,
            short_move_threshold: if r.tool_type_raw == 1 { 50. } else { 5. },
            previous: first,
            midpoint: first,
            width,
            residual: 0.,
            alternate: false,
            first: true,
            tolerance: Tolerance::new(first, tolerance),
            ratios: &mut ratios,
            ratio_count: &mut ratio_count,
            history: &mut history,
            rainbow: rainbow.map(|profile| RainbowState {
                palette_argb: profile.palette_argb,
                period: profile.period as f32,
                offset: profile.offset,
                current_rgb: None,
                invalid: false,
                #[cfg(test)]
                path_offsets: Vec::new(),
            }),
            rainbow_rgb: if store_rainbow_rgb {
                Vec::with_capacity(32_000)
            } else {
                Vec::new()
            },
            rainbow_stamp_budget: 32_000,
            store_rainbow_rgb,
            dots: Dots {
                directions: None,
                points: vec![],
                radii: vec![],
                sample_ends: vec![0; s.points.len()],
                rgb: None,
                rainbow_final_offset: None,
                #[cfg(test)]
                rainbow_path_offsets: Vec::new(),
            },
        };
        for i in 1..s.points.len().saturating_sub(1) {
            let tilt = if stylus {
                s.tilts.get(i).copied().unwrap_or(0.) as f32
            } else {
                0.8
            };
            let degrees = ((tilt * 180.) as f64 / std::f64::consts::PI) as f32;
            let tilt = (degrees.min(75.) - 15.).max(0.) / 60. * 3.;
            pass.line(s.points[i].into(), pressure_at(i), tilt, s.timestamps[i]);
            if pass.stamp_budget_exceeded {
                return None;
            }
            pass.dots.sample_ends[i] = pass.dots.points.len();
        }
        let last = s.points.len() - 1;
        // MotionEvent::GetEventTime returns the latest event time relative to
        // the MotionEvent constructor's base timestamp. ObjectStroke channel
        // timestamps remain absolute in the width-history entries.
        let terminal_event_time = s.timestamps[last] - s.timestamps[0];
        pass.end(s.points[last].into(), terminal_event_time);
        pass.dots.sample_ends[last] = pass.dots.points.len();
        if pass.stamp_budget_exceeded {
            return None;
        }
        attempted_scaled_stamps += pass.attempted_stamps;
        if let Some(rainbow) = pass.rainbow {
            if rainbow.invalid {
                return None;
            }
            if store_rainbow_rgb {
                pass.dots.rgb = Some(pass.rainbow_rgb);
                pass.dots.rainbow_final_offset = Some(rainbow.offset);
                #[cfg(test)]
                {
                    pass.dots.rainbow_path_offsets = rainbow.path_offsets;
                }
            }
        }
        if pass.history.replay {
            output = Some(pass.dots);
        } else {
            // Replay uses retained sampler state, not the first pass dots.
            // Release that geometry before allocating its replacement.
            history.smooth(stylus);
        }
    }
    let mut output = output?;
    if r.properties.fixed_width {
        let radius = (r.style.fixed_width.unwrap() * 0.5).max(0.1);
        output.radii.fill(radius as f64);
    }
    Some(output)
}

#[cfg(test)]
mod preparation_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ink::fountain_v14::{SavedFountainStroke, test_stroke_v14};

    fn right_angle_v16() -> Stroke {
        let mut stroke = test_stroke_v14();
        stroke.rendering.as_mut().unwrap().advanced_settings = Some("18;0;100;".into());
        stroke
    }

    fn empty_v16() -> Stroke {
        let mut stroke = right_angle_v16();
        stroke.points.clear();
        stroke.pressures.clear();
        stroke.timestamps.clear();
        stroke.tilts.clear();
        stroke
    }

    #[test]
    fn right_angle_dots_match_native_width_and_direction() {
        for (stroke, radius, end_radius) in [
            (test_stroke_v14(), 1.6545301675796509, 2.0386178493499756),
            (right_angle_v16(), 1.6693029403686523, 1.6840755939483643),
        ] {
            let dots = prepare(&stroke, Preparation::Saved).unwrap();
            assert_eq!(dots.sample_ends, [0, 7, 19, 28, 48]);
            for (index, x, y, r) in [
                (0, 0., 0., 1.2047200202941895),
                (24, 19.167539596557617, 1.7521167993545532, radius),
                (47, 20., 20., end_radius),
            ] {
                let p = dots.points[index];
                assert!((p.x - x).abs() < 0.0001 && (p.y - y).abs() < 0.0001);
                assert!((dots.radii[index] - r).abs() < 0.0001);
            }
            if stroke.rendering.unwrap().advanced_settings.as_deref() == Some("14;") {
                let d = dots.directions.unwrap()[24];
                assert!((d.x - 0.5675275921821594).abs() < 0.0001);
                assert!((d.y - 0.8233544230461121).abs() < 0.0001);
            } else {
                assert!(dots.directions.is_none());
            }
        }
    }

    fn assert_native_centers_and_radii(dots: &Dots, expected: &str) {
        assert_eq!(dots.points.len(), dots.radii.len());
        let words = dots
            .points
            .iter()
            .zip(&dots.radii)
            .flat_map(|(p, r)| [p.x as f32, p.y as f32, *r as f32]);
        assert_eq!(crate::ink::float_stream_sha256(words), expected);
    }

    #[test]
    fn v16_scaled_centers_and_radii_match_native_redraw() {
        let document = crate::parse_bytes(include_bytes!(
            "../../tests/assets/legacy-marker/synthetic-serialized.sdocx"
        ))
        .unwrap();
        let mut stroke = document.pages[0].strokes().next().unwrap().clone();
        stroke.rendering = right_angle_v16().rendering;
        let style = &mut stroke.rendering.as_mut().unwrap().style;
        style.pen_size = Some(1.);
        style.initial_tolerance = Some(f32::from_bits(0x3fcb_7b12));
        stroke.pen_width = 1.;
        for (scale, count, native) in [
            (
                0.5,
                39,
                "fe543be5e0ccfc7556a2ddb6ee9b2a4ef61af1c2ae52fc539408e77cf637c166",
            ),
            (
                1.,
                76,
                "e1626a7ea0d6b05684c2307875c7e352d260270f0c591772bf9d8ae53195a9d8",
            ),
            (
                2.,
                151,
                "6fb05cfc7a16fcbbe8b464726d2d9717bb53fe999ed356b21cea56c845232a5b",
            ),
        ] {
            let dots = prepare(&stroke, Preparation::V16OutputScale(scale)).unwrap();
            assert_eq!(dots.points.len(), count);
            assert_native_centers_and_radii(&dots, native);
            assert_eq!(dots.sample_ends.len(), stroke.points.len());
            assert_eq!(dots.sample_ends.last().copied(), Some(count));
            assert!(dots.sample_ends.windows(2).all(|pair| pair[0] <= pair[1]));
            if scale == 1. {
                let canonical = prepare(&stroke, Preparation::Saved).unwrap();
                assert_eq!(dots.points, canonical.points);
                assert_eq!(dots.radii, canonical.radii);
                assert_eq!(dots.sample_ends, canonical.sample_ends);
            }
        }
    }

    #[test]
    fn v16_scaled_sampling_rejects_unrepresentable_or_over_budget_scales() {
        let stroke = right_angle_v16();
        assert!(prepare(&stroke, Preparation::V16OutputScale(1.0e30)).is_none());
        assert!(prepare(&stroke, Preparation::V16OutputScale(1.0e-30)).is_none());
        assert!(prepare(&stroke, Preparation::V16OutputScale(20_000.0)).is_none());
    }

    #[test]
    fn as18_glv16_ignores_forwarded_rainbow_flag_and_matches_native_addpoint_arguments() {
        let mut stroke = SavedFountainStroke::LongCurve.load();
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.advanced_settings = Some("18;0;100;".into());
        rendering.tool_type_raw = 2;
        rendering.properties.fixed_width = false;
        rendering.properties.stylus_channels = true;
        rendering.properties.rainbow_effect = false;
        rendering.style.color_type_raw = Some(1);
        rendering.style.rainbow_distance = Some(37);
        rendering.style.rainbow_offset = Some(2.75);
        rendering.style.gradient_colors_argb = Some(vec![0xffff_0000, 0xff00_ff00, 0xff00_00ff]);

        let plain = prepare(&stroke, Preparation::Saved).expect("AS18 GLV16 plain control");
        assert!(prepare_v14_with_output_scale(&stroke, 1.0).is_none());
        assert!(prepare(&stroke, Preparation::V16IgnoreRainbow(None)).is_none());
        stroke.rendering.as_mut().unwrap().properties.rainbow_effect = true;
        assert!(prepare(&stroke, Preparation::Saved).is_none());
        let ignored = prepare(&stroke, Preparation::V16IgnoreRainbow(None))
            .expect("bounded AS18 GLV16 rainbow-flag control");
        assert_eq!(ignored.points, plain.points);
        assert_eq!(ignored.radii, plain.radii);
        assert_eq!(ignored.sample_ends, plain.sample_ends);
        assert!(ignored.rgb.is_none());

        let unit = prepare(&stroke, Preparation::V16IgnoreRainbow(Some(1.0)))
            .expect("unit-scale rainbow-flag-ignored route");
        assert_eq!(unit.points, ignored.points);
        assert_eq!(unit.radii, ignored.radii);
        assert_eq!(unit.sample_ends, ignored.sample_ends);
        assert!(unit.rgb.is_none());
        let down = prepare(&stroke, Preparation::V16IgnoreRainbow(Some(0.5)))
            .expect("downscaled rainbow-flag-ignored route");
        let up = prepare(&stroke, Preparation::V16IgnoreRainbow(Some(2.0)))
            .expect("upscaled rainbow-flag-ignored route");
        assert!(down.points.len() < unit.points.len());
        assert!(up.points.len() > unit.points.len());
        for scaled in [&down, &unit, &up] {
            assert!(scaled.rgb.is_none());
            assert_eq!(
                scaled.sample_ends.last().copied(),
                Some(scaled.points.len())
            );
            assert!(scaled.sample_ends.windows(2).all(|pair| pair[0] <= pair[1]));
        }
        let oversized =
            crate::ink::prepare_stroke_for_context_with_fountain_v16_rainbow_ignored_output_scale(
                &stroke,
                crate::ink::InkRenderContext::CanonicalPage,
                20_000.0,
            );
        let canonical = crate::ink::prepare_stroke_for_context_with_fountain_v16_rainbow_ignored(
            &stroke,
            crate::ink::InkRenderContext::CanonicalPage,
        );
        let scaled =
            crate::ink::prepare_stroke_for_context_with_fountain_v16_rainbow_ignored_output_scale(
                &stroke,
                crate::ink::InkRenderContext::CanonicalPage,
                2.0,
            );
        assert_eq!(scaled.fountain_output_scale, Some(2.0));
        assert_eq!(oversized.points, canonical.points);
        assert_eq!(
            oversized.dot_radii.as_deref().unwrap(),
            ignored.radii.as_slice()
        );
        assert_eq!(oversized.sample_ends, canonical.sample_ends);
        assert_eq!(oversized.fountain_output_scale, None);

        assert_eq!(ignored.points.len(), 24);
        assert_native_centers_and_radii(
            &ignored,
            "f3d1f1096718aecad59df1436511d41014e70813eecf8c70493d72ac524f7f0f",
        );
    }

    fn short_pressure_ramp(mut stroke: Stroke) -> Stroke {
        stroke.pen_width = 99.;
        stroke.points = [0.0f32, 0.1, 0.2]
            .map(|x| Point {
                x: f64::from(x),
                y: 0.,
            })
            .to_vec();
        stroke.pressures = [0.3f32, 0.6, 1.].map(f64::from).to_vec();
        stroke.timestamps = vec![100, 110, 120];
        stroke.tilts = vec![0.; 3];
        stroke
    }

    #[test]
    fn saved_size_and_tolerance_control_dots_in_both_versions() {
        let size = f32::from_bits(0x40be0610);
        let tolerance = f32::from_bits(0x3e828b05);
        for (stroke, pen_size, tol, radius_bits, stamps) in [
            (test_stroke_v14(), None, None, 0x3dcccccd, 2),
            (test_stroke_v14(), Some(0.), None, 0x3dcccccd, 2),
            (test_stroke_v14(), Some(0.1), Some(tolerance), 0x3dcccccd, 1),
            (test_stroke_v14(), Some(900.), None, 0x43280000, 2),
            (test_stroke_v14(), Some(size), None, 0x3f9f9eb2, 2),
            (
                test_stroke_v14(),
                Some(size),
                Some(tolerance),
                0x3fbe0610,
                1,
            ),
            (right_angle_v16(), None, None, 0x3dcccccd, 2),
            (right_angle_v16(), Some(0.), Some(0.), 0x3dcccccd, 2),
            (right_angle_v16(), Some(0.1), Some(tolerance), 0x3dcccccd, 1),
            (right_angle_v16(), Some(size), None, 0x3f9f9eb2, 2),
            (right_angle_v16(), Some(10.), Some(2.75), 0x3f400000, 1),
        ] {
            let mut stroke = short_pressure_ramp(stroke);
            let style = &mut stroke.rendering.as_mut().unwrap().style;
            style.pen_size = pen_size;
            style.initial_tolerance = tol;
            let dots = prepare(&stroke, Preparation::Saved).unwrap();
            assert_eq!(dots.points.len(), stamps);
            for (index, (point, radius)) in dots.points.iter().zip(dots.radii).enumerate() {
                assert_eq!(
                    (point.x as f32).to_bits(),
                    if index == 0 { 0 } else { 0.2f32.to_bits() }
                );
                assert_eq!(point.y, 0.);
                assert_eq!((radius as f32).to_bits(), radius_bits);
            }
        }
    }

    #[test]
    fn v16_terminal_width_uses_the_captured_event_time() {
        let mut stroke = short_pressure_ramp(right_angle_v16());
        let style = &mut stroke.rendering.as_mut().unwrap().style;
        style.pen_size = Some(10.);
        style.initial_tolerance = Some(2.75);
        for (timestamps, radius) in [
            ([0, 10, 20], 2.5),
            ([-100, -90, -80], 2.5),
            ([100, 100, 120], 0.75),
            ([120, 110, 100], 0.75),
        ] {
            stroke.timestamps = timestamps.to_vec();
            let dots = prepare(&stroke, Preparation::Saved).unwrap();
            assert_eq!(dots.radii, [radius], "timestamps {timestamps:?}");
        }
        stroke.timestamps = vec![100, 110, 120];
        stroke.points = [0., 4., 8.].map(|x| Point { x, y: 0. }).to_vec();
        let dots = prepare(&stroke, Preparation::Saved).unwrap();
        assert_eq!(dots.points.len(), 11);
        assert_eq!(dots.points.last().unwrap().x, 8.);
        assert_eq!((*dots.radii.last().unwrap() as f32).to_bits(), 0x4006_6667);
    }

    #[test]
    fn v14_rejects_negative_or_nonfinite_style_size_before_clamp() {
        let mut stroke = empty_v16();
        stroke.rendering.as_mut().unwrap().advanced_settings = Some("14;".into());
        stroke.pen_width = 99.;
        stroke.points = vec![Point { x: 0., y: 0. }];
        stroke.pressures = vec![0.5];
        stroke.timestamps = vec![0];
        stroke.rendering.as_mut().unwrap().style.initial_tolerance = None;
        for size in [-0.1, f32::NAN, f32::INFINITY] {
            stroke.rendering.as_mut().unwrap().style.pen_size = Some(size);
            assert!(prepare(&stroke, Preparation::Saved).is_none(), "{size:?}");
        }
        stroke.rendering.as_mut().unwrap().style.pen_size = None;
        assert_eq!(
            prepare(&stroke, Preparation::Saved).unwrap().radii,
            vec![f64::from(0.1f32)]
        );
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(900.);
        assert_eq!(
            prepare(&stroke, Preparation::Saved).unwrap().radii,
            vec![200.]
        );
    }

    #[test]
    fn v16_rejects_negative_or_nonfinite_style_size_before_native_clamp() {
        let mut stroke = empty_v16();
        stroke.points = vec![Point { x: 0., y: 0. }];
        stroke.pressures = vec![0.5];
        stroke.timestamps = vec![0];
        stroke.pen_width = 99.;
        stroke.rendering.as_mut().unwrap().style.initial_tolerance = None;
        for size in [-0.1, f32::NAN, f32::INFINITY] {
            stroke.rendering.as_mut().unwrap().style.pen_size = Some(size);
            assert!(prepare(&stroke, Preparation::Saved).is_none(), "{size:?}");
        }
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(900.);
        assert_eq!(
            prepare(&stroke, Preparation::Saved).unwrap().radii,
            vec![100.]
        );
    }
    #[test]
    fn unsupported_settings_and_unbounded_inputs_use_the_fallback() {
        let mut s = empty_v16();
        s.points = vec![Point { x: 0., y: 0. }, Point { x: 10., y: 10. }];
        s.pressures = vec![0.5; 2];
        s.timestamps = vec![0, 8];
        assert!(prepare(&s, Preparation::Saved).is_some());
        let mut v14 = s.clone();
        v14.rendering.as_mut().unwrap().advanced_settings = Some("14;".into());
        let saved = prepare(&v14, Preparation::Saved).unwrap();
        let v16_scaled = prepare(&v14, Preparation::V16OutputScale(f32::NAN)).unwrap();
        assert_eq!(v16_scaled.points, saved.points);
        assert_eq!(v16_scaled.radii, saved.radii);
        assert_eq!(v16_scaled.directions, saved.directions);
        assert_eq!(v16_scaled.sample_ends, saved.sample_ends);
        for tool in [0, 4] {
            s.rendering.as_mut().unwrap().tool_type_raw = tool;
            assert!(prepare(&s, Preparation::Saved).is_none());
        }
        s.rendering.as_mut().unwrap().tool_type_raw = 2;
        s.rendering.as_mut().unwrap().advanced_settings = Some("17;0;100;".into());
        assert!(prepare(&s, Preparation::Saved).is_none());
        s.rendering.as_mut().unwrap().advanced_settings = Some("18;0;100;".into());
        s.points[1].x = 1_000_000.;
        assert!(prepare(&s, Preparation::Saved).is_none());
        s.points[1].x = f64::NAN;
        assert!(prepare(&s, Preparation::Saved).is_none());
        s.points[1].x = 10.;
        s.pressures[0] = -1.01;
        assert!(prepare(&s, Preparation::Saved).is_none());
        s.pressures[0] = 0.5;
        s.timestamps.clear();
        assert!(prepare(&s, Preparation::Saved).is_none());
    }

    #[test]
    fn fixed_width_requires_a_verified_profile_and_saved_width() {
        let mut s = empty_v16();
        s.points = vec![Point { x: 20., y: 30. }];
        s.pressures = vec![0.5];
        s.timestamps = vec![0];
        let r = s.rendering.as_mut().unwrap();
        r.properties.fixed_width = true;
        r.style.fixed_width = Some(3.);
        assert_eq!(prepare(&s, Preparation::Saved).unwrap().radii, vec![1.5]);
        s.rendering.as_mut().unwrap().advanced_settings = Some("14;".into());
        assert_eq!(prepare(&s, Preparation::Saved).unwrap().radii, vec![1.5]);
        for width in [
            None,
            Some(-1.),
            Some(f32::NAN),
            Some(f32::INFINITY),
            Some(1025.),
        ] {
            s.rendering.as_mut().unwrap().style.fixed_width = width;
            assert!(prepare(&s, Preparation::Saved).is_none(), "{width:?}");
        }
    }

    #[test]
    fn v17_rainbow_right_angle_matches_native_rgb_words_and_terminal_reuse() {
        // V6 receipt SHA-256 0bc7651bfc571eac372d061e728986e2416d39c8d1ce8397a795743bc7721198;
        // archive 05e3d22aa91fc3c1a975f46c84890622abd63719; Fountain DSO
        // SHA-256 1fed4e071caffcb88a4df4ca345b6df5e3374852c9ef18044793fc2e340ac6ec.
        const NATIVE_RGB: [[u32; 3]; 48] = [
            [0x3f46c6c7, 0x3e008081, 0x3e28a8a9],
            [0x3ddc6182, 0x3e008081, 0x3f5564c1],
            [0x3e53b4fb, 0x3f3fde95, 0x3e8244d8],
            [0x3f1e37d1, 0x3eed9169, 0x3d808081],
            [0x3f0c4edf, 0x3e008081, 0x3ec94424],
            [0x3dd73da1, 0x3e9e37ce, 0x3f31e51a],
            [0x3e8ef55b, 0x3f678b63, 0x3d808081],
            [0x3f4b319b, 0x3e714321, 0x3d808081],
            [0x3ea3ade0, 0x3e008081, 0x3f1f1a01],
            [0x3e21975b, 0x3f0993d3, 0x3eeeda5c],
            [0x3ee8e8e3, 0x3f2d137e, 0x3d808081],
            [0x3f42999e, 0x3e008081, 0x3e395d4c],
            [0x3dbaf858, 0x3e008081, 0x3f5991e6],
            [0x3e578fe0, 0x3f440bb8, 0x3e73d525],
            [0x3f216e40, 0x3ee53715, 0x3d808081],
            [0x3f0821ac, 0x3e008081, 0x3ed19e8b],
            [0x3ddef384, 0x3ea6922e, 0x3f2db7ea],
            [0x3e956239, 0x3f635e39, 0x3d808081],
            [0x3f4e6804, 0x3e608e97, 0x3d808081],
            [0x3e9b53aa, 0x3e008081, 0x3f23471c],
            [0x3e257239, 0x3f0dc0ee, 0x3ee68026],
            [0x3eef55ae, 0x3f28e660, 0x3d808081],
            [0x3f3e6c8f, 0x3e008081, 0x3e4a1189],
            [0x3d998f15, 0x3e008081, 0x3f5dbf0e],
            [0x3e5b6ac9, 0x3f4838df, 0x3e632087],
            [0x3f24a4a4, 0x3edcdcdf, 0x3d808081],
            [0x3f03f49d, 0x3e008081, 0x3ed9f8a9],
            [0x3de6a929, 0x3eaeec4c, 0x3f298adb],
            [0x3e9bceee, 0x3f5f312a, 0x3d808081],
            [0x3f519e5e, 0x3e4fda5a, 0x3d808081],
            [0x3e92f955, 0x3e008081, 0x3f277446],
            [0x3e294d25, 0x3f11ee18, 0x3ede25d2],
            [0x3ef5c289, 0x3f24b939, 0x3d808081],
            [0x3f3a3f65, 0x3e008081, 0x3e5ac62e],
            [0x3d826ddc, 0x3e04ad72, 0x3f5fd5a5],
            [0x3e5f45b5, 0x3f4c6609, 0x3e526bdf],
            [0x3f27db13, 0x3ed4828b, 0x3d808081],
            [0x3eff8ee8, 0x3e008081, 0x3ee252fa],
            [0x3dee5efe, 0x3eb7469e, 0x3f255db2],
            [0x3ea23bcc, 0x3f5b0400, 0x3d808081],
            [0x3f54d4cc, 0x3e3f25bc, 0x3d808081],
            [0x3e8a9f37, 0x3e008081, 0x3f2ba155],
            [0x3e2d27f8, 0x3f161b27, 0x3ed5cbb4],
            [0x3efc2f3d, 0x3f208c2a, 0x3d808081],
            [0x3f361256, 0x3e008081, 0x3e6b7a6a],
            [0x3d8a2382, 0x3e1561af, 0x3f5ba896],
            [0x3e63206e, 0x3f5092fd, 0x3e41b80e],
            [0x3e63206e, 0x3f5092fd, 0x3e41b80e],
        ];
        let stroke = right_angle_v16();
        let plain = prepare(&stroke, Preparation::Saved).expect("fixture's ordinary V16 sampler");
        let mut profile_stroke = stroke.clone();
        profile_stroke
            .rendering
            .as_mut()
            .unwrap()
            .properties
            .rainbow_effect = true;
        let colored = prepare(
            &profile_stroke,
            Preparation::V17Rainbow(V17Rainbow {
                palette_argb: &[0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
                period: 3,
                offset: 0.125,
            }),
        )
        .expect("explicit V17 host profile");
        assert_eq!(colored.sample_ends, [0, 7, 19, 28, 48]);
        assert_eq!(colored.points, plain.points);
        assert_eq!(colored.radii, plain.radii);
        let rgb = colored.rgb.expect("native per-stamp RGB");
        assert_eq!(rgb.len(), 48);
        assert_eq!(
            rgb.iter()
                .map(|channels| channels.map(f32::to_bits))
                .collect::<Vec<_>>(),
            NATIVE_RGB
        );
        assert_eq!(
            colored
                .rainbow_path_offsets
                .iter()
                .map(|offset| offset.to_bits())
                .collect::<Vec<_>>(),
            [0x40a4_0000, 0x4172_0000, 0x41b8_3edc, 0x4218_1f6e]
        );
        assert_eq!(
            colored.rainbow_final_offset.map(f32::to_bits),
            Some(0x4218_1f6e)
        );
        assert_eq!(
            rgb[46], rgb[47],
            "terminal endpoint retains previous selected RGB"
        );
    }

    #[test]
    fn v17_rainbow_single_tap_and_duplicate_zero_length_select_at_zero() {
        // Tiny native receipt SHA-256 72ce4cc1c35e335db4075c17ecff2eb72888da5c8410fa0a88db574a1a519d9e.
        let mut stroke = empty_v16();
        stroke.points = vec![Point { x: 20., y: 30. }];
        stroke.pressures = vec![0.5];
        stroke.tilts = vec![0.];
        stroke.timestamps = vec![0];
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.properties.rainbow_effect = true;
        let profile = V17Rainbow {
            palette_argb: &[0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
            period: 3,
            offset: 0.125,
        };

        let mut plain_stroke = stroke.clone();
        plain_stroke
            .rendering
            .as_mut()
            .unwrap()
            .properties
            .rainbow_effect = false;
        let plain = prepare(&plain_stroke, Preparation::Saved).expect("ordinary single-point pass");
        let colored =
            prepare(&stroke, Preparation::V17Rainbow(profile)).expect("native V17 tap control");
        assert_eq!(colored.sample_ends, [1]);
        assert_eq!(colored.points, plain.points);
        assert_eq!(colored.radii, plain.radii);
        assert_eq!(
            colored.rgb.unwrap()[0].map(f32::to_bits),
            [0x3f46_c6c7, 0x3e00_8081, 0x3e28_a8a9]
        );

        // Duplicate samples do not enter drawLine; the native tap path selects
        // at zero and keeps the one terminal stamp in both modes.
        let mut duplicate = stroke;
        duplicate.points.push(Point { x: 20., y: 30. });
        duplicate.pressures.push(0.5);
        duplicate.tilts.push(0.);
        duplicate.timestamps.push(1);
        let mut ordinary_duplicate = duplicate.clone();
        ordinary_duplicate
            .rendering
            .as_mut()
            .unwrap()
            .properties
            .rainbow_effect = false;
        let ordinary = prepare(&ordinary_duplicate, Preparation::Saved)
            .expect("default zero-length terminal stamp");
        assert_eq!(ordinary.points.len(), 1);
        let colored =
            prepare(&duplicate, Preparation::V17Rainbow(profile)).expect("native zero-length tap");
        assert_eq!(colored.points.len(), 1);
        assert_eq!(
            colored.rgb.unwrap()[0].map(f32::to_bits),
            [0x3f46_c6c7, 0x3e00_8081, 0x3e28_a8a9,]
        );
    }

    #[test]
    fn v17_rainbow_rejects_invalid_or_unbounded_profiles_before_sampling() {
        let mut stroke = empty_v16();
        stroke.points = vec![Point { x: 0., y: 0. }, Point { x: 8., y: 0. }];
        stroke.pressures = vec![0.5; 2];
        stroke.tilts = vec![0.; 2];
        stroke.timestamps = vec![0, 1];
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.properties.rainbow_effect = true;
        let palette = [0x40e0_2010, 0x8010_20e0, 0x7f40_f010];
        for (palette, period, offset) in [
            (&[][..], 3, 0.125),
            (&palette[..], 0, 0.125),
            (&palette[..], -3, 0.125),
            (&palette[..], 3, f32::NAN),
            (&palette[..], 3, -0.125),
        ] {
            assert!(
                prepare(
                    &stroke,
                    Preparation::V17Rainbow(V17Rainbow {
                        palette_argb: palette,
                        period,
                        offset,
                    }),
                )
                .is_none()
            );
        }
    }

    #[test]
    fn v17_rainbow_five_color_sector_uses_native_fma_remainder() {
        let palette = [0, 0, 0, 0, 0x00ff_0000];
        let state = RainbowState {
            palette_argb: &palette,
            period: 1.0,
            offset: f32::from_bits(0x3f37_9b1d),
            current_rgb: None,
            invalid: false,
            #[cfg(test)]
            path_offsets: Vec::new(),
        };

        // With native step=(1.0f64 / 5.0) as f32 and FMA remainder,
        // the selected red channel is 0x3f160790. The previous rounded
        // phase - index*step expression produced 0x3f16078f.
        assert_eq!(
            state.color_at(0.0).unwrap().map(f32::to_bits),
            [0x3f16_0790, 0, 0]
        );
    }

    #[test]
    fn v17_rainbow_skipped_samples_do_not_advance_or_reject_the_profile() {
        let mut stroke = right_angle_v16();
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.style.initial_tolerance = Some(1000.);
        rendering.properties.rainbow_effect = true;
        let prepared = prepare(
            &stroke,
            Preparation::V17Rainbow(V17Rainbow {
                palette_argb: &[0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
                period: 3,
                offset: 0.125,
            }),
        )
        .expect("native skipped-line path remains supported");
        assert_eq!(prepared.points.len(), 1);
        assert_eq!(prepared.rainbow_final_offset, Some(0.125));
        assert!(prepared.rgb.is_some());
    }
}
