//! Source-derived Pencil2 GLV14 geometry and explicit host raster paint.
//!
//! The geometry sampler covers captured RTV4 records. The device-raster child
//! module adds a bounded shader/blend hypothesis used by the explicit pixel
//! canvas API. The saved V15 page approximation shares the curve sampler and
//! textures, with separate admission, grain placement and pressure response.
//!
//! Scope is intentionally narrow: tool 2, source 0, stroke type 0, curve path,
//! finite point channels, captured inverse-scale profiles, and native alpha state.
//! This samples RTV4 records; it does not render the shader or claim pixel parity.

use std::fmt;

use super::path::{P, Quad};
mod source;
mod v15;
#[allow(unused_imports)]
pub(crate) use source::plan_stroke;
pub(crate) use source::prepare_stroke;
pub(crate) use v15::{PagePlan, plan_page};

// Preserve the source-space step for admission and its rounded f32
// representation in the native sampler.
const STAMP_SPACING: f64 = 0.4;
const SAMPLER_SPACING: f32 = STAMP_SPACING as f32;
const MAX_SOURCE_POINTS: usize = 16_384;
const MAX_RECORDS: usize = 16_384;

#[derive(Clone, Copy, Debug)]
pub struct AlphaState {
    /// Byte at `*(data_manager)+7` in getPressureAlpha.
    pub alpha_byte: u8,
    /// Byte at `*(data_manager)+16`; zero selects pressure squared.
    pub square_pressure_flag: u8,
    /// f32 at `*(data_manager)+0`; also initializes current radius in startPen.
    pub base: f32,
    /// i32 at drawable +820.
    pub size_level: i32,
}

#[derive(Clone, Debug)]
pub struct SavedInput {
    pub advanced_version: u8,
    pub tool_type: u8,
    pub source: u32,
    pub stroke_type: u8,
    pub curve_enabled: bool,
    pub color_argb: u32,
    pub size: f32,
    pub effective_size: f32,
    pub points: Vec<P>,
    pub pressure: Vec<f32>,
    pub tilt: Vec<f32>,
    pub orientation: Vec<f32>,
    pub timestamps: Vec<i64>,
}

#[derive(Clone, Copy, Debug)]
pub struct SampledRecord {
    /// Complete source-derived RTV4 record in native 14-f32 lane order.
    pub lanes: [f32; 14],
}

#[derive(Debug)]
pub enum SamplerError {
    Unsupported(&'static str),
    Invalid(&'static str),
    WorkLimit,
}

impl fmt::Display for SamplerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(s) => write!(f, "unsupported Pencil2 V14 input: {s}"),
            Self::Invalid(s) => write!(f, "invalid Pencil2 V14 input: {s}"),
            Self::WorkLimit => write!(f, "Pencil2 V14 work limit exceeded"),
        }
    }
}
impl std::error::Error for SamplerError {}

#[inline]
fn f32add(a: f32, b: f32) -> f32 {
    a + b
}
#[inline]
fn f32sub(a: f32, b: f32) -> f32 {
    a - b
}

/// ARM64 getPressureAlpha at libSPenPencil2.so RVA 0x744c4, preserving the
/// instruction order and fused multiply-adds. FRINTA/FCVTAS are ties-away.
pub fn pressure_alpha(p: f32, s: AlphaState) -> f32 {
    let numerator = f32::from(s.alpha_byte).mul_add(99.0, -45.0);
    let q = (numerator / 252.0).round();
    let idx_float = q.mul_add(2.474_747_4, 7.525_252_3);
    let idx = (idx_float.round() as i32).max(2);
    let multiplier = if s.square_pressure_flag == 0 {
        p * p
    } else {
        1.0
    };
    let mut value = multiplier * (idx as f32 / 80.0);
    let curve = ((idx - 1) as f32 / 254.0).mul_add(0.5, 0.05);
    value *= curve;
    value *= 15.0;
    value /= s.base;
    let level = s.size_level as f32 / 5000.0;
    (value + level) / 6.0
}

fn adjusted_tilt(mean: f32) -> f32 {
    // Pencil2 uses the exact V14 rodata divisor at RVA 0x30140, not 0.08f.
    const TILT_FACTOR_DIVISOR: f32 = f32::from_bits(0x3da3_d710);
    if mean > 0.75 {
        (mean - 0.75) / TILT_FACTOR_DIVISOR
    } else {
        0.0
    }
}

fn finite_pressure(p: f32, tool: u8, source: u32) -> f32 {
    let p = if tool == 2 && source == 0x1002 {
        0.6
    } else {
        p
    };
    if p.is_finite() { p.min(1.0) } else { 0.0 }
}
fn finite_tilt(t: f32) -> f32 {
    if t.is_finite() { t.min(0.79) } else { 0.0 }
}
fn finite_orientation(t: f32) -> f32 {
    if t.is_finite() { t } else { 0.0 }
}

/// Portable Rust math candidate for the native host-glibc sincosf boundary.
fn host_sincosf(angle: f32) -> (f32, f32) {
    libm::sincosf(angle)
}

#[derive(Clone, Debug)]
struct ChannelRing<const N: usize> {
    values: [f32; N],
    cursor: usize,
    initialized: bool,
}
impl<const N: usize> ChannelRing<N> {
    fn new() -> Self {
        Self {
            values: [0.0; N],
            cursor: 0,
            initialized: false,
        }
    }
    fn initialize(&mut self, first: f32) {
        self.values.fill(first);
        self.cursor = 0;
        self.initialized = true;
    }
    fn push_and_mean(&mut self, value: f32) -> f32 {
        if !self.initialized {
            self.initialize(value);
        }
        self.values[self.cursor] = value;
        self.cursor = (self.cursor + 1) % N;
        let mut sum = 0.0f32;
        for v in self.values {
            sum = f32add(sum, v);
        }
        sum / N as f32
    }
}

fn finite_input(input: &SavedInput) -> Result<(), SamplerError> {
    if input.advanced_version != 14 {
        return Err(SamplerError::Unsupported("advanced setting is not 14"));
    }
    if input.tool_type != 2 {
        return Err(SamplerError::Unsupported("only stylus tool 2 is recovered"));
    }
    if input.source != 0 {
        return Err(SamplerError::Unsupported(
            "only MotionEvent source 0 is recovered",
        ));
    }
    if input.stroke_type != 0 {
        return Err(SamplerError::Unsupported("stroke type is not 0"));
    }
    if !input.curve_enabled {
        return Err(SamplerError::Unsupported(
            "noncurve branch is not implemented",
        ));
    }
    let n = input.points.len();
    if n > MAX_SOURCE_POINTS {
        return Err(SamplerError::WorkLimit);
    }
    if n < 2
        || input.pressure.len() != n
        || input.tilt.len() != n
        || input.orientation.len() != n
        || input.timestamps.len() != n
    {
        return Err(SamplerError::Invalid(
            "channel counts must match at least two points",
        ));
    }
    if !input.size.is_finite()
        || input.size <= 0.0
        || !input.effective_size.is_finite()
        || input.effective_size <= 0.0
        || input
            .points
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
    {
        return Err(SamplerError::Invalid("nonfinite or nonpositive geometry"));
    }
    Ok(())
}

// Shared saved-path traversal for both allocation-free planning and sampling.
struct GeometryPaths<F> {
    point: F,
    len: usize,
    index: usize,
    previous: P,
    midpoint: P,
    short_segment_toggle: bool,
}
impl<F: Fn(usize) -> P> GeometryPaths<F> {
    fn new(len: usize, point: F) -> Self {
        let previous = point(0);
        Self {
            point,
            len,
            index: 1,
            previous,
            midpoint: previous,
            short_segment_toggle: true,
        }
    }
    fn next(&mut self) -> Option<(usize, [P; 3])> {
        while self.index < self.len {
            let i = self.index;
            self.index += 1;
            let current = (self.point)(i);
            let dx = f32sub(current.x, self.previous.x);
            let dy = f32sub(current.y, self.previous.y);
            let chord = dx.mul_add(dx, dy * dy).sqrt();
            if chord < 5.0 {
                self.short_segment_toggle = !self.short_segment_toggle;
                if !self.short_segment_toggle {
                    continue;
                }
            } else {
                self.short_segment_toggle = true;
            }
            let end = P {
                x: f32add(self.previous.x, current.x) * 0.5,
                y: f32add(self.previous.y, current.y) * 0.5,
            };
            let path = [self.midpoint, self.previous, end];
            self.previous = current;
            self.midpoint = end;
            return Some((i, path));
        }
        None
    }
    fn terminal(&self) -> [P; 3] {
        [self.midpoint, self.previous, (self.point)(self.len - 1)]
    }
}

fn advance_spacing(distance: f32, terminal: bool) -> Result<f32, SamplerError> {
    let next = f32add(distance, SAMPLER_SPACING);
    if next <= distance {
        return Err(SamplerError::Invalid(if terminal {
            "terminal spacing failed to advance"
        } else {
            "spacing failed to advance"
        }));
    }
    Ok(next)
}

fn for_each_distance(
    mut distance: f32,
    length: f32,
    terminal: bool,
    mut visit: impl FnMut(f32) -> Result<(), SamplerError>,
) -> Result<f32, SamplerError> {
    while distance <= length {
        visit(distance)?;
        distance = advance_spacing(distance, terminal)?;
    }
    Ok(distance)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TerminalAction {
    Curve,
    Point,
    None,
}

fn terminal_action(length: f32, empty: bool) -> TerminalAction {
    if length > 0.0 && length.is_finite() {
        TerminalAction::Curve
    } else if empty {
        TerminalAction::Point
    } else {
        TerminalAction::None
    }
}

// The source points must already be validated and f32-representable.
fn plan_records<F: Fn(usize) -> P>(len: usize, point: F) -> Result<usize, SamplerError> {
    let mut paths = GeometryPaths::new(len, point);
    let mut residual = SAMPLER_SPACING;
    let mut records = 0usize;
    while let Some((_, [a, b, c])) = paths.next() {
        let length = Quad::length_only(a, b, c);
        if !length.is_finite() {
            return Err(SamplerError::Invalid("nonfinite SmPath length"));
        }
        let distance = for_each_distance(residual, length, false, |_| {
            if records == MAX_RECORDS {
                return Err(SamplerError::WorkLimit);
            }
            records += 1;
            Ok(())
        })?;
        residual = f32sub(distance, length);
    }
    let [a, b, c] = paths.terminal();
    let length = Quad::length_only(a, b, c);
    if terminal_action(length, records == 0) == TerminalAction::Curve {
        for_each_distance(residual, length, true, |_| {
            if records == MAX_RECORDS {
                return Err(SamplerError::WorkLimit);
            }
            records += 1;
            Ok(())
        })?;
        if records == MAX_RECORDS {
            return Err(SamplerError::WorkLimit);
        }
        records += 1;
    } else if terminal_action(length, records == 0) == TerminalAction::Point {
        records = 1;
    }
    Ok(records)
}

/// Reconstructs the captured curve-enabled saved redraw path and all 14 source-backed
/// RTV4 lanes. It accepts only the captured style/context profile.
pub fn sample(input: &SavedInput, alpha: AlphaState) -> Result<Vec<SampledRecord>, SamplerError> {
    sample_with_inverse_scale(input, alpha, 1.0)
}

/// Controlled isotropic inverse-scale profiles observed in the host native replay.
/// This does not establish the scale selected by Drawing or a device.
pub fn sample_with_inverse_scale(
    input: &SavedInput,
    alpha: AlphaState,
    inverse_scale: f32,
) -> Result<Vec<SampledRecord>, SamplerError> {
    if inverse_scale != 1.0 && inverse_scale != 0.5 {
        return Err(SamplerError::Unsupported("uncaptured inverse scale"));
    }
    finite_input(input)?;
    if alpha.alpha_byte != (input.color_argb >> 24) as u8 {
        return Err(SamplerError::Unsupported(
            "alpha state disagrees with source color",
        ));
    }
    let base_radius = alpha.base;
    if !base_radius.is_finite() || base_radius <= 0.0 {
        return Err(SamplerError::Invalid("finite positive base radius"));
    }
    if input.effective_size.to_bits() != base_radius.to_bits() {
        return Err(SamplerError::Unsupported(
            "native alpha base differs from the observed effective pen size",
        ));
    }
    sample_curve(input, alpha, inverse_scale, |_, _| {})
}

// Only called after the version-specific input checks. The optional record
// boundaries let page replay reveal paint at the corresponding source event.
fn sample_curve(
    input: &SavedInput,
    alpha: AlphaState,
    inverse_scale: f32,
    mut end_sample: impl FnMut(usize, usize),
) -> Result<Vec<SampledRecord>, SamplerError> {
    let base_radius = alpha.base;
    let mut out = Vec::new();
    let mut tilt_ring = ChannelRing::<70>::new();
    let mut orientation_ring = ChannelRing::<50>::new();
    tilt_ring.initialize(finite_tilt(input.tilt[0]));
    orientation_ring.initialize(finite_orientation(input.orientation[0]));

    let spacing = SAMPLER_SPACING;
    let mut residual = spacing; // startPen resets +92 to +88.
    let mut current_radius = base_radius; // startPen copies data_manager[0] to +248.
    let mut current_alpha = 0.0f32; // startPen clears +252.
    let mut paths = GeometryPaths::new(input.points.len(), |i| input.points[i]);
    let mut tile = 0u32;

    while let Some((i, [a, b, c])) = paths.next() {
        let path = Quad::new(a, b, c);
        let length = path.length;
        if !length.is_finite() {
            return Err(SamplerError::Invalid("nonfinite SmPath length"));
        }
        let pressure = finite_pressure(input.pressure[i], input.tool_type, input.source);
        let target_alpha = pressure_alpha(pressure, alpha);
        let mean_tilt = tilt_ring.push_and_mean(finite_tilt(input.tilt[i]));
        let mean_orientation =
            orientation_ring.push_and_mean(finite_orientation(input.orientation[i]));
        let tilt_factor = adjusted_tilt(mean_tilt);
        let size = base_radius;
        let inner = tilt_factor.mul_add(-2.0, 1.0);
        let target_radius = size.mul_add(inner, (size * 3.5) * tilt_factor);
        let count = (((length - residual) / spacing) as i32)
            .saturating_add(1)
            .max(1);
        let radius_step = (target_radius - current_radius) / count as f32;
        let alpha_step = (target_alpha - current_alpha) / count as f32;
        let mut radius = current_radius;
        let mut opacity = current_alpha;
        let distance = for_each_distance(residual, length, false, |distance| {
            let point = path.at(distance);
            emit_record(
                &mut out,
                point,
                radius,
                opacity,
                [mean_orientation, tilt_factor],
                [tile, input.color_argb],
                inverse_scale,
            )?;
            radius = f32add(radius, radius_step);
            opacity = f32add(opacity, alpha_step);
            tile = (tile + 1) % 3;
            Ok(())
        })?;
        residual = f32sub(distance, length);
        current_radius = target_radius;
        current_alpha = target_alpha;
        end_sample(i, out.len());
    }

    // endPen's final quadratic runs from the carried midpoint through the last
    // accepted point to the actual terminal point. Terminal alpha/radius state
    // follows the same channel normalization and interpolation contract.
    let terminal = P {
        x: input.points.last().unwrap().x,
        y: input.points.last().unwrap().y,
    };
    let [a, b, c] = paths.terminal();
    let path = Quad::new(a, b, c);
    let pressure = finite_pressure(
        *input.pressure.last().unwrap(),
        input.tool_type,
        input.source,
    );
    let target_alpha = pressure_alpha(pressure, alpha);
    let mean_tilt = tilt_ring.push_and_mean(finite_tilt(*input.tilt.last().unwrap()));
    let mean_orientation =
        orientation_ring.push_and_mean(finite_orientation(*input.orientation.last().unwrap()));
    let tilt_factor = adjusted_tilt(mean_tilt);
    let target_radius = base_radius.mul_add(
        tilt_factor.mul_add(-2.0, 1.0),
        (base_radius * 3.5) * tilt_factor,
    );
    if terminal_action(path.length, out.is_empty()) == TerminalAction::Curve {
        let count = (((path.length - residual) / spacing) as i32)
            .saturating_add(1)
            .max(1);
        let radius_step = (target_radius - current_radius) / count as f32;
        let alpha_step = (target_alpha - current_alpha) / count as f32;
        let mut radius = current_radius;
        let mut opacity = current_alpha;
        for_each_distance(residual, path.length, true, |distance| {
            emit_record(
                &mut out,
                path.at(distance),
                radius,
                opacity,
                [mean_orientation, tilt_factor],
                [tile, input.color_argb],
                inverse_scale,
            )?;
            radius = f32add(radius, radius_step);
            opacity = f32add(opacity, alpha_step);
            tile = (tile + 1) % 3;
            Ok(())
        })?;
        emit_record(
            &mut out,
            terminal,
            target_radius,
            opacity,
            [mean_orientation, tilt_factor],
            [tile, input.color_argb],
            inverse_scale,
        )?;
    } else if terminal_action(path.length, out.is_empty()) == TerminalAction::Point {
        emit_record(
            &mut out,
            terminal,
            target_radius,
            target_alpha,
            [mean_orientation, tilt_factor],
            [tile, input.color_argb],
            inverse_scale,
        )?;
    }
    end_sample(input.points.len() - 1, out.len());
    Ok(out)
}

fn emit_record(
    out: &mut Vec<SampledRecord>,
    point: P,
    radius: f32,
    alpha: f32,
    orientation_and_draw_factor: [f32; 2],
    tile_and_color: [u32; 2],
    inverse_scale: f32,
) -> Result<(), SamplerError> {
    if out.len() == MAX_RECORDS {
        return Err(SamplerError::WorkLimit);
    }
    let [tile, color] = tile_and_color;
    let [orientation, draw_factor] = orientation_and_draw_factor;
    // The source-confirmed AddPoint writer: x/y center unchanged, extents use
    // radius/inverse-scale with 0.5 padding, then transformed back to canvas space.
    let stamp_radius = radius * 0.5; // drawPoint passes half the pen-width state to RTV4.
    let a = stamp_radius / inverse_scale;
    let b = stamp_radius / inverse_scale;
    let t = a.min(b);
    let k = if t < 0.5 { 0.5 / t } else { 1.0 }.max(1.0);
    let extent_x = ((a * k) + 0.5) * inverse_scale;
    let extent_y = ((b * k) + 0.5) * inverse_scale;
    let alpha_by_width = 1.0 / k;
    let (sine, cosine) = host_sincosf(orientation);
    let rgb = [
        ((color >> 16) & 0xff) as f32 / 255.0,
        ((color >> 8) & 0xff) as f32 / 255.0,
        (color & 0xff) as f32 / 255.0,
    ];
    let mut lanes = [0.0; 14];
    lanes[0] = point.x;
    lanes[1] = point.y;
    lanes[2] = extent_x;
    lanes[3] = extent_y;
    lanes[4] = alpha;
    lanes[5] = draw_factor; // V14 drawPoint adjusted mean tilt, passed as AddPoint s2.
    lanes[6] = tile as f32;
    lanes[7] = -sine;
    lanes[8] = cosine;
    let min_extent = extent_x.min(extent_y) / inverse_scale;
    lanes[9] = ((min_extent - 1.0) / min_extent) * 0.5;
    lanes[10] = alpha_by_width;
    lanes[11..14].copy_from_slice(&rgb);
    out.push(SampledRecord { lanes });
    Ok(())
}

#[cfg(test)]
mod test_stroke;

#[cfg(test)]
mod tests {
    use super::test_stroke::{record_bytes, stroke};
    use super::*;
    use sha2::{Digest, Sha256};

    const BLACK: u32 = 0xff00_0000;

    fn assert_native_stream(stroke: &crate::Stroke, scale: f32, expected: &str) {
        let planned = plan_stroke(stroke, scale).unwrap();
        let records = prepare_stroke(stroke, scale).unwrap();
        assert_eq!(records.len(), planned);
        assert_eq!(
            format!("{:x}", Sha256::digest(record_bytes(&records))),
            expected
        );
    }

    #[test]
    fn pressure_alpha_matches_native_source_alpha_controls() {
        for (alpha_byte, base, pressure, expected) in [
            (0, 2., 0.5, 0x3b04_ce15),
            (64, 2., 0.5, 0x3d4b_1db7),
            (192, 2., 0.5, 0x3ea5_34f3),
            (255, 2., 0.5, 0x3f0c_4230),
            (255, 2., 0.75, 0x3f9d_c918),
            (255, 2., 1., 0x400c_408d),
            (255, 0.4, 0.5, 0x402f_508c),
            (255, 0.4, 0.75, 0x40c5_3a45),
            (255, 0.4, 1., 0x412f_5023),
            (255, 8., 0.5, 0x3e0c_48bd),
        ] {
            let alpha = AlphaState {
                alpha_byte,
                square_pressure_flag: 0,
                base,
                size_level: 1,
            };
            assert_eq!(pressure_alpha(pressure, alpha).to_bits(), expected);
        }
    }

    fn combined_channels() -> crate::Stroke {
        let mut stroke = stroke(f32::from_bits(0x3e69_78d5), BLACK);
        stroke.pressures = vec![0.25, 0.5, 0.75, 1.];
        stroke.tilts = vec![0., 0.25, 0.5, 0.75];
        stroke.orientations.clone_from(&stroke.tilts);
        stroke
    }

    #[test]
    fn native_v14_streams_match_all_fourteen_lanes() {
        let baseline = stroke(2., BLACK);
        let mut pressure = baseline.clone();
        pressure.pressures = vec![0.25, 0.5, 0.75, 1.];
        let mut tilt = baseline.clone();
        tilt.tilts.fill(0.79);
        let mut orientation = baseline.clone();
        orientation.orientations.fill(0.75);
        for (stroke, expected) in [
            (
                baseline,
                "33026ad32ab277696f01a2948ad62d06b9790cd1f7ef2de225bd7830ba998942",
            ),
            (
                pressure,
                "615a0db61e6654a58c63f2d0c9822c11096582557162b9ce889d137ecaa3e3f9",
            ),
            (
                combined_channels(),
                "770651fc1b27bfa8a73731f1a3e24cf1a37847e920581aa36855c5107835c2fe",
            ),
            (
                tilt,
                "6154125d396561f2706828627a4822d04a6ab830d84f896772fef49d039f1592",
            ),
            (
                orientation,
                "65c565fb94d2374bf3c0e34fb1822557fa8a5ccf0d45bf9b2a6a67c23668410e",
            ),
            (
                stroke(8., BLACK),
                "fa7ab3874d6a915c71353a9640537e3174946dcd1c7db2e489bf595b8962df2f",
            ),
        ] {
            assert_native_stream(&stroke, 1., expected);
        }
    }

    #[test]
    fn half_inverse_scale_matches_native_replay() {
        let stroke = combined_channels();
        assert_native_stream(
            &stroke,
            0.5,
            "90411693fc5886863b702db2407776f3dc7358685ae2047a2b1e40f476f4ab60",
        );
        assert!(matches!(
            prepare_stroke(&stroke, 0.75),
            Err(SamplerError::Unsupported("uncaptured inverse scale"))
        ));
    }

    #[test]
    fn empty_saved_setting_selects_the_native_v14_stream() {
        let mut stroke = combined_channels();
        stroke.rendering.as_mut().unwrap().advanced_settings = Some(String::new());
        assert_native_stream(
            &stroke,
            1.,
            "770651fc1b27bfa8a73731f1a3e24cf1a37847e920581aa36855c5107835c2fe",
        );
        stroke.rendering.as_mut().unwrap().advanced_settings = None;
        assert!(matches!(
            prepare_stroke(&stroke, 1.),
            Err(SamplerError::Unsupported(_))
        ));
    }

    #[test]
    fn translucent_color_matches_native_geometry() {
        for (argb, expected) in [
            (
                0x8033_6699,
                "e5d265076c55dc7b0a4fce981993f48e867cbd71a102bd1c21ea40d8480d6130",
            ),
            (
                0xffdd_4411,
                "5a1a5c3a88b3b20d67043d76be1410878cb2093f4029a67635be2be50df29483",
            ),
        ] {
            assert_native_stream(&stroke(2., argb), 1., expected);
        }
    }

    fn path_input(xs: &[f32]) -> SavedInput {
        SavedInput {
            advanced_version: 14,
            tool_type: 2,
            source: 0,
            stroke_type: 0,
            curve_enabled: true,
            color_argb: BLACK,
            size: 2.,
            effective_size: 2.,
            points: xs.iter().map(|&x| P { x, y: 0. }).collect(),
            pressure: vec![0.5; xs.len()],
            tilt: vec![0.; xs.len()],
            orientation: vec![0.; xs.len()],
            timestamps: vec![0; xs.len()],
        }
    }

    const OPAQUE: AlphaState = AlphaState {
        alpha_byte: 255,
        square_pressure_flag: 0,
        base: 2.,
        size_level: 1,
    };

    #[test]
    fn plan_matches_sampling_at_spacing_and_record_boundaries() {
        for xs in [
            &[0., 0.][..],
            &[0., 0.39999998],
            &[0., 0.4],
            &[0., 0.40000004],
            &[0., 4.9999995],
            &[0., 5.],
            &[0., 5.0000005],
            &[0., 6552.],
            &[0., 6553.],
            &[0., 6554.],
            &[0., 1000000.],
            &[0., 0., 0.],
            &[0., 0.4, 0.4],
            &[0., 4.9, 5., 5.4],
            &[0., 5., 5.4, 10., 10.4],
            &[0., 5., 10., 5., 0.],
            &[0., 3000., 6000., 6600.],
            &[0., 3000., 6000., 7000.],
        ] {
            let input = path_input(xs);
            let plan = plan_records(xs.len(), |i| input.points[i]);
            match (plan, sample(&input, OPAQUE)) {
                (Ok(n), Ok(records)) => assert_eq!(n, records.len(), "{xs:?}"),
                (Err(SamplerError::WorkLimit), Err(SamplerError::WorkLimit)) => {}
                (p, a) => panic!("{xs:?} plan={p:?} actual={a:?}"),
            }
        }
    }

    #[test]
    fn unsupported_saved_inputs_are_rejected() {
        let mut input = path_input(&[0., 10.]);
        input.advanced_version = 13;
        assert!(matches!(
            sample(&input, OPAQUE),
            Err(SamplerError::Unsupported(_))
        ));
        input.advanced_version = 14;
        input.color_argb = 0;
        assert!(matches!(
            sample(&input, OPAQUE),
            Err(SamplerError::Unsupported(_))
        ));
    }
}

#[cfg(test)]
mod frame_tests;

#[cfg(test)]
mod raster_edge_tests;

#[cfg(test)]
mod device_profile_tests;

pub(crate) mod device_raster;

#[cfg(test)]
mod tracked_profile_tests;

#[cfg(test)]
mod mixed_rgb_tests;

#[cfg(all(test, feature = "render"))]
mod drawing_controls;

#[cfg(all(test, feature = "render"))]
mod drawing_public_comparison;

#[cfg(all(test, feature = "render"))]
mod mixed_drawing_tests;

#[cfg(all(test, feature = "render"))]
mod independent_drawing_tests;

#[cfg(test)]
mod terminal_zero_tests;

#[cfg(any(feature = "render", test))]
pub(crate) mod offset_candidate;

#[cfg(test)]
mod isolated_record_tests;
