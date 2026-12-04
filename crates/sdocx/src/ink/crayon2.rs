//! Bounded Crayon2 V2 saved-ObjectStroke geometry reconstruction.
//!
//! This models the captured stylus/curve V2 path through Start, DrawLine,
//! DrawEndLine, Crayon2 drawPoint and six-f32 RTV1 AddPoint records. The RNG
//! profile is the captured host TYPE_3 adapter, not Android runtime execution.
//! The opt-in material experiment consumes explicit host inputs; it does not
//! participate in document renderer dispatch.
#[cfg(feature = "render")]
mod material;

#[cfg(feature = "render")]
mod grid_test;

use super::{
    path::{P, Quad},
    type3_random::Type3Random,
};
use std::fmt;

const MAX_SOURCE_POINTS: usize = 65_536;
const MAX_DRAWPOINT_INPUTS: usize = 65_536;
const MAX_RNG_CALLS: usize = MAX_DRAWPOINT_INPUTS * 4;
const MAX_RECORDS: usize = MAX_DRAWPOINT_INPUTS;
const NATIVE_SEED_MODULUS: i32 = 100_000;
const PHASE_MODULUS: f32 = 150.0;

/// Explicit inputs for the experimental captured-host Crayon2 V2 material.
///
/// The phase tables, textures, projection and color must come from the same
/// host context. The point atlas is 10×30 and the background texture 150×150,
/// each one byte per pixel. The matrix is column-major. This profile does not
/// establish Android or arbitrary saved-page fidelity.
pub struct Crayon2HostMaterial<'a> {
    pub phase_x: [u32; 50],
    pub phase_y: [u32; 50],
    pub point_atlas: &'a [u8],
    pub background_texture: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub matrix: [f32; 16],
    pub bg_scale: [f32; 2],
    pub rgba: [f32; 4],
    pub background: Option<[u8; 3]>,
    /// The captured control uses zero; other values are rejected.
    pub k4: f32,
}

/// Render one supported saved stroke to a standalone SVG using explicit host
/// inputs. Unsupported stroke metadata and invalid profiles return an error.
/// The result is experimental and does not alter normal document rendering.
pub fn render_crayon2_host_svg(
    stroke: &crate::Stroke,
    material: &Crayon2HostMaterial<'_>,
) -> Result<String, String> {
    let profile = NativeProfile {
        phase_x: material.phase_x,
        phase_y: material.phase_y,
        rng: RngProfile::CapturedHostType3,
    };
    let output = sample_stroke(stroke, &profile).map_err(|e| e.to_string())?;
    material::emit_svg(
        &output.records,
        material.point_atlas,
        material.background_texture,
        material::Projection {
            width: material.width,
            height: material.height,
            matrix: material.matrix,
            bg_scale: material.bg_scale,
        },
        material.rgba,
        material.background,
        material.k4,
    )
}

/// Explicit fixed-output-grid host context. Each sample becomes an SVG rectangle;
/// output is resolution-dependent and is bounded to 100,000 sample visits.
/// Width and height are output pixels, each in 1..=4096. The axis-aligned
/// projection maps source coordinates to GL clip space via `scale * coord +
/// translation`, with positive scale on both axes. GL bottom-up Y is flipped
/// into top-down SVG coordinates. The 10x30 point atlas, 150x150 background
/// texture and phase tables must come from the same captured host context;
/// this API does not extract them from a saved document. Records are emitted
/// in order as source-over rectangles; overlapping samples accumulate.
/// This candidate does not establish rescaling, Android, or saved-page fidelity.
pub struct Crayon2HostGrid<'a> {
    pub phase_x: [u32; 50],
    pub phase_y: [u32; 50],
    pub point_atlas: &'a [u8],
    pub background_texture: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub clip_scale: [f32; 2],
    pub clip_translation: [f32; 2],
    pub background_scale: [f32; 2],
    /// Caller-selected effective paint color; it is not derived from stroke metadata.
    pub rgba: [f32; 4],
    pub background: Option<[u8; 3]>,
    /// Maximum visited samples, also subject to the hard 100,000 limit.
    pub max_samples: u64,
}

/// Render a supported source stroke using the explicit, fixed-resolution host grid.
/// The optional opaque background is part of the output, not a sampled prior page.
/// This grid API rejects active unsupported paint/geometry flags; the separate
/// `render_crayon2_host_svg` material experiment has its own admission rules.
pub fn render_crayon2_host_grid_svg(
    stroke: &crate::Stroke,
    context: &Crayon2HostGrid<'_>,
) -> Result<String, String> {
    let (fragments, _) = sample_host_grid(stroke, context)?;
    let mut fragment_svg = String::new();
    use std::fmt::Write;
    for fragment in fragments {
        let grid_test::GridFragment {
            x,
            y,
            rgb: [r, g, b],
            alpha,
        } = fragment;
        writeln!(fragment_svg, "<rect x=\"{x}\" y=\"{y}\" width=\"1\" height=\"1\" fill=\"#{r:02x}{g:02x}{b:02x}\" fill-opacity=\"{alpha:.9}\"/>").unwrap();
    }
    let background = context
        .background
        .map(|c| {
            format!(
                "<rect width=\"{}\" height=\"{}\" fill=\"#{:02x}{:02x}{:02x}\"/>\n",
                context.width, context.height, c[0], c[1], c[2]
            )
        })
        .unwrap_or_default();
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\" shape-rendering=\"crispEdges\">{}{}</svg>",
        context.width, context.height, context.width, context.height, background, fragment_svg
    ))
}

pub(crate) use grid_test::GridFragment;

pub(crate) fn sample_host_grid(
    stroke: &crate::Stroke,
    context: &Crayon2HostGrid<'_>,
) -> Result<(Vec<GridFragment>, u64), String> {
    let rendering = stroke
        .rendering
        .as_ref()
        .ok_or("missing rendering metadata")?;
    let p = &rendering.properties;
    let style = &rendering.style;
    if p.eraser
        || p.fixed_width
        || p.alpha_lock
        || p.fixed_opacity
        || p.rainbow_effect
        || p.straighten
        || p.reveal_mode
        || p.replay_only
        || style.line_type_raw.is_some_and(|v| v != 0)
        || style.color_type_raw.is_some_and(|v| v != 0)
        || style
            .gradient_colors_argb
            .as_ref()
            .is_some_and(|v| !v.is_empty())
    {
        return Err("unsupported Crayon2 paint or geometry flags".into());
    }
    let profile = NativeProfile {
        phase_x: context.phase_x,
        phase_y: context.phase_y,
        rng: RngProfile::CapturedHostType3,
    };
    let output = sample_stroke(stroke, &profile).map_err(|e| e.to_string())?;
    let grid = grid_test::Grid {
        width: context.width,
        height: context.height,
        clip_scale: context.clip_scale,
        clip_translation: context.clip_translation,
        background_scale: context.background_scale,
        rgba: context.rgba,
        point: context.point_atlas,
        background: context.background_texture,
        max_samples: context.max_samples,
    };
    grid_test::sample(&output.records, &grid).map_err(str::to_owned)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SourceInput<'a> {
    pub advanced_version: u8,
    pub tool_type: u8,
    pub stroke_type: u8,
    pub curve_enabled: bool,
    pub points: &'a [P],
    pub pressure: &'a [f32],
    pub size: f32,
}

/// Captured native phase tables and host RNG boundary. Table values come from
/// Crayon2 DSO SHA 4e9de0e6… at RVAs 0x3c278 and 0x3c340.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NativeProfile {
    pub phase_x: [u32; 50],
    pub phase_y: [u32; 50],
    pub rng: RngProfile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RngProfile {
    /// Captured host TYPE_3 test adapter; each drawPoint seeds from the current
    /// native uint32 state, then advances that state with signed int32 + 1
    /// and signed remainder by 100000. This does not promise glibc, Bionic, or
    /// Android RNG behavior.
    CapturedHostType3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Record {
    pub lanes: [f32; 6],
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Output {
    /// drawPoint arguments before Crayon2 jitter, retaining pressure and size.
    #[cfg(test)]
    pub drawpoint_inputs: Vec<[f32; 4]>,
    pub records: Vec<Record>,
    #[cfg(test)]
    pub rand_values: Vec<u32>,
    #[cfg(test)]
    pub phase_updates: u32,
}

/// Adapt retained stroke channels to the captured host sampler. The caller
/// supplies the host RNG and phase tables; this does not select a renderer.
fn sample_stroke(stroke: &crate::Stroke, profile: &NativeProfile) -> Result<Output, Error> {
    if stroke.points.len() > MAX_SOURCE_POINTS || stroke.pressures.len() > MAX_SOURCE_POINTS {
        return Err(Error::Limit("source point count"));
    }
    let rendering = stroke
        .rendering
        .as_ref()
        .ok_or(Error::Unsupported("missing rendering metadata"))?;
    if rendering.pen_name.as_deref() != Some("com.samsung.android.sdk.pen.pen.preload.Crayon2") {
        return Err(Error::Unsupported("pen is not Crayon2"));
    }
    if rendering.advanced_settings.as_deref() != Some("2;") {
        return Err(Error::Unsupported("advanced setting is not captured V2"));
    }
    if rendering.style.stroke_type_raw != Some(0) {
        return Err(Error::Unsupported("stroke type is missing or not zero"));
    }
    let size = rendering
        .style
        .pen_size
        .ok_or(Error::Unsupported("missing native pen size"))?;
    let points: Vec<P> = stroke
        .points
        .iter()
        .map(|p| P {
            x: p.x as f32,
            y: p.y as f32,
        })
        .collect();
    let pressure: Vec<f32> = stroke.pressures.iter().map(|p| *p as f32).collect();
    sample(
        &SourceInput {
            advanced_version: 2,
            tool_type: u8::try_from(rendering.tool_type_raw)
                .map_err(|_| Error::Unsupported("tool type out of range"))?,
            stroke_type: 0,
            curve_enabled: rendering.properties.compressed,
            points: &points,
            pressure: &pressure,
            size,
        },
        profile,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Error {
    Unsupported(&'static str),
    Invalid(&'static str),
    Limit(&'static str),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(s) => write!(f, "unsupported Crayon2 V2 input: {s}"),
            Self::Invalid(s) => write!(f, "invalid Crayon2 V2 input: {s}"),
            Self::Limit(s) => write!(f, "Crayon2 V2 sample limit: {s}"),
        }
    }
}
impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug)]
struct Point {
    x: f32,
    y: f32,
}
impl Point {
    fn midpoint(a: Self, b: Self) -> Self {
        Self {
            x: (a.x + b.x) * 0.5,
            y: (a.y + b.y) * 0.5,
        }
    }
    fn path(self) -> P {
        P {
            x: self.x,
            y: self.y,
        }
    }
}
impl From<P> for Point {
    fn from(p: P) -> Self {
        Self { x: p.x, y: p.y }
    }
}

/// Reconstruct saved V2 drawing from source channels with a named native
/// profile. Inputs and outputs are capped before allocation/emission.
pub(crate) fn sample<'a, 'source>(
    input: &'a SourceInput<'source>,
    profile: &'a NativeProfile,
) -> Result<Output, Error> {
    if input.advanced_version != 2 {
        return Err(Error::Unsupported("advanced setting is not V2"));
    }
    if input.tool_type != 2 {
        return Err(Error::Unsupported("only stylus tool type 2 is captured"));
    }
    if input.stroke_type != 0 {
        return Err(Error::Unsupported("only stroke type 0 is captured"));
    }
    if !input.curve_enabled {
        return Err(Error::Unsupported("noncurve V2 branch is not captured"));
    }
    if input.points.len() < 2 || input.points.len() != input.pressure.len() {
        return Err(Error::Invalid("point and pressure channel lengths"));
    }
    if input.points.len() > MAX_SOURCE_POINTS {
        return Err(Error::Limit("source point count"));
    }
    let extent = input.size + 1.5;
    if !input.size.is_finite()
        || input.size <= 0.0
        || !extent.is_finite()
        || extent < 1.0
        || extent >= i32::MAX as f32
    {
        return Err(Error::Invalid("native pen size"));
    }
    if input
        .points
        .iter()
        .any(|p| !p.x.is_finite() || !p.y.is_finite())
        || input.pressure.iter().any(|p| !p.is_finite() || *p < 0.0)
    {
        return Err(Error::Invalid("nonfinite or negative source channel"));
    }
    let first_x = input.points[0].x;
    if first_x < i32::MIN as f32 || first_x >= -(i32::MIN as f32) {
        return Err(Error::Invalid(
            "initial native seed coordinate is outside int32",
        ));
    }
    if profile.rng != RngProfile::CapturedHostType3 {
        return Err(Error::Unsupported("unobserved RNG profile"));
    }

    let mut core = Core {
        input,
        profile,
        output: Output {
            #[cfg(test)]
            drawpoint_inputs: Vec::new(),
            records: Vec::new(),
            #[cfg(test)]
            rand_values: Vec::new(),
            #[cfg(test)]
            phase_updates: 0,
        },
        drawpoint_count: 0,
        rng_call_count: 0,
        seed: Point::from(input.points[0]).x as i32 as u32,
        rng: Type3Random::from_unsigned_seed(Point::from(input.points[0]).x as i32 as u32),
        phase: Point::from(input.points[0]),
        phase_counter: 0,
        draw_line_counter: 0,
    };
    core.start(Point::from(input.points[0]))?;
    let mut midpoint = Point::from(input.points[0]);
    for i in 1..input.points.len() - 1 {
        core.draw_line(
            Point::from(input.points[i - 1]),
            Point::from(input.points[i]),
            input.pressure[i],
            midpoint,
        )?;
        midpoint = Point::midpoint(
            Point::from(input.points[i - 1]),
            Point::from(input.points[i]),
        );
    }
    let n = input.points.len();
    core.draw_end(
        Point::from(input.points[n - 2]),
        Point::from(input.points[n - 1]),
        input.pressure[n - 1],
        midpoint,
    )?;
    Ok(core.output)
}

struct Core<'a, 'source> {
    input: &'a SourceInput<'source>,
    profile: &'a NativeProfile,
    output: Output,
    drawpoint_count: usize,
    rng_call_count: usize,
    seed: u32,
    rng: Type3Random,
    phase: Point,
    phase_counter: u32,
    draw_line_counter: u32,
}
impl Core<'_, '_> {
    fn rand(&mut self) -> Result<u32, Error> {
        if self.rng_call_count >= MAX_RNG_CALLS {
            return Err(Error::Limit("RNG call count"));
        }
        let value = self.rng.next();
        self.rng_call_count += 1;
        #[cfg(test)]
        self.output.rand_values.push(value);
        Ok(value)
    }
    fn stamp(&mut self, p: Point) -> Result<(), Error> {
        if self.drawpoint_count >= MAX_DRAWPOINT_INPUTS {
            return Err(Error::Limit("drawPoint input count"));
        }
        self.rng = Type3Random::from_unsigned_seed(self.seed);
        self.seed = ((self.seed as i32).wrapping_add(1) % NATIVE_SEED_MODULUS) as u32;
        let extent = self.input.size + 1.5;
        let divisor = extent as i32;
        let half = extent * 0.5;
        let jx = (self.rand()? as i32 % divisor) as f32 - half;
        let jy = (self.rand()? as i32 % divisor) as f32 - half;
        let q = Point {
            x: p.x + jx,
            y: p.y + jy,
        };
        // A drawPoint is charged after both coordinate jitter samples succeed.
        self.drawpoint_count += 1;
        #[cfg(test)]
        self.output
            .drawpoint_inputs
            .push([p.x, p.y, self.input.size, self.input.size]);
        let dx = p.x - q.x;
        let dy = p.y - q.y;
        if (dx * dx + dy * dy).sqrt() > half {
            return Ok(());
        }
        let mut radius_extent = extent / 6.0 + 1.0;
        let radius_half = radius_extent * 0.5;
        radius_extent = radius_half + (self.rand()? as i32 % radius_extent as i32) as f32;
        let selector = (self.rand()? % 3) as f32;
        if self.output.records.len() >= MAX_RECORDS {
            return Err(Error::Limit("RTV1 record count"));
        }
        self.output.records.push(Record {
            lanes: [
                q.x,
                q.y,
                radius_extent * 0.5,
                selector,
                self.phase.x,
                self.phase.y,
            ],
        });
        Ok(())
    }
    fn start(&mut self, first: Point) -> Result<(), Error> {
        for _ in 0..7 {
            self.stamp(first)?;
        }
        Ok(())
    }
    fn emit_path(
        &mut self,
        start: Point,
        control: Point,
        end: Point,
        pressure: f32,
    ) -> Result<(), Error> {
        let path = Quad::new(start.path(), control.path(), end.path());
        let length = path.length;
        if !length.is_finite() {
            return Err(Error::Invalid("nonfinite quadratic length"));
        }
        if length < 1.0 {
            return Ok(());
        }
        let base_float = 20.0 / self.input.size;
        let max_factor = (i32::MAX / 40) as f32;
        if !base_float.is_finite() || base_float <= 0.0 || base_float > max_factor {
            return Err(Error::Limit("native spacing factor"));
        }
        let base = base_float as i32;
        let factor_float = if length < 2.0 {
            base as f32
        } else {
            base as f32 + length * 0.25
        };
        if !factor_float.is_finite() || factor_float < 0.0 || factor_float > max_factor {
            return Err(Error::Limit("native spacing factor"));
        }
        let factor = (factor_float as i32).max(1);
        let pressure_factor = (pressure.sqrt() as f64 + 0.2f64) as f32;
        let count = (pressure_factor * ((factor * 40) as f32)) as i32;
        if count <= 0 {
            return Ok(());
        }
        if count as usize > MAX_DRAWPOINT_INPUTS.saturating_sub(self.drawpoint_count) {
            return Err(Error::Limit("path drawPoint count"));
        }
        let step = length / count as f32;
        let mut distance = 0.0f32;
        for _ in 0..count {
            let p = Point::from(path.at(distance));
            self.stamp(p)?;
            distance += step;
        }
        Ok(())
    }
    fn advance_line_phase(&mut self) {
        self.draw_line_counter = self.draw_line_counter.wrapping_add(1);
        let hash = self
            .draw_line_counter
            .wrapping_mul(0x8af8_af8b)
            .rotate_right(1);
        if hash > 0x03a8_3a83 {
            return;
        }
        let i = (self.phase_counter % 50) as usize;
        self.phase.x = (self.phase.x + self.profile.phase_x[i] as f32) % PHASE_MODULUS;
        self.phase.y = (self.phase.y + self.profile.phase_y[i] as f32) % PHASE_MODULUS;
        self.phase_counter = self.phase_counter.wrapping_add(1);
        self.draw_line_counter = 0;
        #[cfg(test)]
        {
            self.output.phase_updates = self.phase_counter;
        }
    }
    fn draw_line(
        &mut self,
        previous: Point,
        current: Point,
        pressure: f32,
        midpoint: Point,
    ) -> Result<(), Error> {
        self.emit_path(
            midpoint,
            previous,
            Point::midpoint(previous, current),
            pressure,
        )?;
        self.advance_line_phase();
        Ok(())
    }
    fn draw_end(
        &mut self,
        previous: Point,
        end: Point,
        pressure: f32,
        midpoint: Point,
    ) -> Result<(), Error> {
        self.emit_path(midpoint, previous, end, pressure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    const NATIVE_RECORDS: &[u8; 16_236] =
        include_bytes!("../../tests/assets/crayon2-v2-native/records.bin");

    fn sha(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    fn native_profile() -> NativeProfile {
        let table = |offset| {
            std::array::from_fn(|i| {
                let start = offset + 4 * i;
                u32::from_le_bytes(NATIVE_RECORDS[start..start + 4].try_into().unwrap())
            })
        };
        NativeProfile {
            phase_x: table(15_836),
            phase_y: table(16_036),
            rng: RngProfile::CapturedHostType3,
        }
    }

    fn native_source() -> [P; 3] {
        [P { x: 0., y: 0. }, P { x: 10., y: 0. }, P { x: 20., y: 2. }]
    }

    fn output_bytes(output: &Output) -> Vec<u8> {
        output
            .records
            .iter()
            .flat_map(|r| r.lanes.iter().flat_map(|x| x.to_le_bytes()))
            .collect()
    }
    fn drawpoint_xy(output: &Output) -> Vec<u8> {
        output
            .drawpoint_inputs
            .iter()
            .flat_map(|p| p[..2].iter().flat_map(|x| x.to_le_bytes()))
            .collect()
    }
    fn drawpoint_pressure(output: &Output) -> Vec<u8> {
        output
            .drawpoint_inputs
            .iter()
            .flat_map(|p| p[2].to_le_bytes())
            .collect()
    }
    fn drawpoint_xy_size(output: &Output) -> Vec<u8> {
        output
            .drawpoint_inputs
            .iter()
            .flat_map(|p| p[..3].iter().flat_map(|x| x.to_le_bytes()))
            .collect()
    }
    fn rng_bytes(output: &Output) -> Vec<u8> {
        output
            .rand_values
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect()
    }

    #[test]
    fn partial_jitter_failure_charges_only_completed_rng_calls() {
        let points = [P { x: 0.0, y: 0.0 }; 2];
        let input = SourceInput {
            advanced_version: 2,
            tool_type: 2,
            stroke_type: 0,
            curve_enabled: true,
            points: &points,
            pressure: &[0.5, 0.5],
            size: 8.0,
        };
        let profile = NativeProfile {
            phase_x: [0; 50],
            phase_y: [0; 50],
            rng: RngProfile::CapturedHostType3,
        };
        let mut core = Core {
            input: &input,
            profile: &profile,
            output: Output {
                drawpoint_inputs: Vec::new(),
                records: Vec::new(),
                rand_values: Vec::new(),
                phase_updates: 0,
            },
            drawpoint_count: 0,
            rng_call_count: MAX_RNG_CALLS - 1,
            seed: 0,
            rng: Type3Random::from_unsigned_seed(0),
            phase: Point::from(points[0]),
            phase_counter: 0,
            draw_line_counter: 0,
        };
        assert!(matches!(
            core.stamp(Point::from(points[0])),
            Err(Error::Limit("RNG call count"))
        ));
        assert_eq!(core.rng_call_count, MAX_RNG_CALLS);
        assert_eq!(core.output.rand_values.len(), 1);
        assert_eq!(core.drawpoint_count, 0);
        assert!(core.output.drawpoint_inputs.is_empty());
        assert!(core.output.records.is_empty());

        core.drawpoint_count = MAX_DRAWPOINT_INPUTS;
        let seed = core.seed;
        assert!(matches!(
            core.stamp(Point::from(points[0])),
            Err(Error::Limit("drawPoint input count"))
        ));
        assert_eq!(core.seed, seed);
        assert_eq!(core.rng_call_count, MAX_RNG_CALLS);
        assert_eq!(core.output.rand_values.len(), 1);
    }

    #[test]
    fn native_v2_geometry_matches_source_channels_and_all_outputs() {
        let points = native_source();
        let input = SourceInput {
            advanced_version: 2,
            tool_type: 2,
            stroke_type: 0,
            curve_enabled: true,
            points: &points,
            pressure: &[0.3, 0.6, 1.0],
            size: 10.0,
        };
        let output = sample(&input, &native_profile()).unwrap();
        assert_eq!(drawpoint_xy(&output), NATIVE_RECORDS[..2904]);
        assert_eq!(drawpoint_pressure(&output), NATIVE_RECORDS[2904..4356]);
        assert_eq!(rng_bytes(&output), NATIVE_RECORDS[4356..9404]);
        assert_eq!(output_bytes(&output), NATIVE_RECORDS[9404..15_836]);
    }

    #[test]
    fn changed_path_paint_capture_matches_source_derived_records() {
        let points = [
            P { x: 0.0, y: 0.0 },
            P { x: 8.0, y: 6.0 },
            P { x: 18.0, y: -4.0 },
        ];
        let pressure = [0.3, 0.6, 1.0];
        let input = SourceInput {
            advanced_version: 2,
            tool_type: 2,
            stroke_type: 0,
            curve_enabled: true,
            points: &points,
            pressure: &pressure,
            size: 10.0,
        };
        let output = sample(&input, &native_profile()).unwrap();
        assert_eq!(output.records.len(), 303);
        assert_eq!(
            sha(&output_bytes(&output)),
            "4e7d8107c77d80a2d7fa9d16816c7fa994109cd692a2c38a51d807f4b1a15ec9"
        );
    }

    fn matched_stroke(points: &[P], pressure: &[f32]) -> crate::Stroke {
        let style = crate::StrokeStyle {
            pen_size: Some(10.0),
            stroke_type_raw: Some(0),
            ..Default::default()
        };
        let rendering = crate::StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.Crayon2".into()),
            advanced_settings: Some("2;".into()),
            tool_type_raw: 2,
            style,
            properties: crate::StrokeProperties {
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
        };
        crate::Stroke {
            rendering: Some(rendering),
            bbox: crate::BoundingBox::default(),
            points: points
                .iter()
                .map(|p| crate::Point {
                    x: p.x as f64,
                    y: p.y as f64,
                })
                .collect(),
            pressures: pressure.iter().map(|p| *p as f64).collect(),
            timestamps: vec![100, 110, 120],
            tilts: vec![0.0; 3],
            orientations: vec![0.0; 3],
            color: Some(crate::Color {
                r: 51,
                g: 102,
                b: 153,
            }),
            pen_width: 10.0,
        }
    }

    #[test]
    #[allow(clippy::excessive_precision)]
    fn public_host_material_accepts_source_and_rejects_invalid_inputs() {
        let points = [
            P { x: 64.0, y: 64.0 },
            P { x: 72.0, y: 70.0 },
            P { x: 82.0, y: 60.0 },
        ];
        let mut stroke = matched_stroke(&points, &[0.3, 0.6, 1.0]);
        let profile = native_profile();
        let point = [128; 300];
        let background = [128; 150 * 150];
        let mut material = Crayon2HostMaterial {
            phase_x: profile.phase_x,
            phase_y: profile.phase_y,
            point_atlas: &point,
            background_texture: &background,
            width: 256,
            height: 256,
            matrix: [
                0.0078125,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0078125,
                0.0,
                0.0,
                0.0,
                0.0,
                -0.000030518509,
                0.0,
                -1.0,
                -1.0,
                0.0,
                1.0,
            ],
            bg_scale: [2.2755556, 2.2755556],
            rgba: [0.2, 0.4, 0.6, 0.5],
            background: Some([64, 128, 192]),
            k4: 0.0,
        };
        let svg = render_crayon2_host_svg(&stroke, &material).unwrap();
        assert!(svg.starts_with("<?xml"));
        assert!(svg.contains("<svg "));
        material.k4 = 0.1;
        assert!(render_crayon2_host_svg(&stroke, &material).is_err());
        material.k4 = 0.0;
        material.point_atlas = &point[..299];
        assert!(render_crayon2_host_svg(&stroke, &material).is_err());
        material.point_atlas = &point;
        stroke.rendering.as_mut().unwrap().style.stroke_type_raw = None;
        assert!(render_crayon2_host_svg(&stroke, &material).is_err());
    }

    #[test]
    fn independent_source_matches_native_sampled_records() {
        let points = [
            P { x: 40.0, y: 45.0 },
            P { x: 53.0, y: 28.0 },
            P { x: 75.0, y: 49.0 },
        ];
        let stroke = matched_stroke(&points, &[0.3, 0.6, 1.0]);
        let output = sample_stroke(&stroke, &native_profile()).unwrap();
        assert_eq!(
            sha(&output_bytes(&output)),
            "4c6abae2cb7e163e959a42a21c8962b7adc8b9add770c279bfb27f1164b35b6a"
        );
    }

    #[cfg(feature = "pdf")]
    #[test]
    fn document_grid_composes_and_rejects_invalid_context() {
        let points = [
            P { x: 64., y: 64. },
            P { x: 72., y: 70. },
            P { x: 82., y: 60. },
        ];
        let mut stroke = matched_stroke(&points, &[0.3, 0.6, 1.]);
        stroke.bbox = crate::BoundingBox {
            x_min: 50.,
            y_min: 50.,
            x_max: 100.,
            y_max: 100.,
        };
        let native = native_profile();
        let document = crate::Document {
            metadata: Default::default(),
            pages: vec![crate::Page {
                uuid: "grid".into(),
                width: 256,
                height: 256,
                content_bbox: stroke.bbox,
                background_color: None,
                template: None,
                background: Default::default(),
                objects: vec![stroke.into()],
            }],
        };
        let profile = crate::Crayon2DocumentGridProfile {
            phase_x: native.phase_x.to_vec(),
            phase_y: native.phase_y.to_vec(),
            point_atlas: vec![128; 300],
            background_texture: vec![128; 22500],
            width: 256,
            height: 256,
            clip_scale: [0.0078125; 2],
            clip_translation: [-1.; 2],
            background_scale: [2.2755556; 2],
            rgba: [0.2, 0.4, 0.6, 0.5],
            max_samples: 100_000,
        };
        let mut options = crate::RenderOptions::default();
        let fallback = crate::render_document_svg(&document, &options)[0]
            .svg
            .clone();
        options.crayon2_grid_profile = Some(profile);
        let candidate = crate::render_document_svg(&document, &options)[0]
            .svg
            .clone();
        assert_ne!(candidate, fallback);
        assert_ne!(
            crate::render_document_pdf(&document, &options, &Default::default()).unwrap(),
            crate::render_document_pdf(&document, &Default::default(), &Default::default())
                .unwrap()
        );
        let configured = options.crayon2_grid_profile.as_ref().unwrap();
        let crate::PageObjectContent::Stroke(ref source) = document.pages[0].objects[0].content
        else {
            unreachable!()
        };
        let grid = Crayon2HostGrid {
            phase_x: native.phase_x,
            phase_y: native.phase_y,
            point_atlas: &configured.point_atlas,
            background_texture: &configured.background_texture,
            width: configured.width,
            height: configured.height,
            clip_scale: configured.clip_scale,
            clip_translation: configured.clip_translation,
            background_scale: configured.background_scale,
            rgba: configured.rgba,
            background: None,
            max_samples: 100_000,
        };
        let (fragments, visits) = sample_host_grid(source, &grid).unwrap();
        let first = fragments.first().unwrap();
        assert!(candidate.contains(&format!("fill-opacity=\"{}\"", f64::from(first.alpha))));
        let body = |svg: &str| {
            svg.lines()
                .skip(2)
                .take_while(|line| *line != "</svg>")
                .collect::<Vec<_>>()
                .join("\n")
        };
        let mut two = document.clone();
        let second = two.pages[0].objects[0].clone();
        two.pages[0].objects.push(second);
        let full = crate::render_document_svg(&two, &options)[0].svg.clone();
        options.crayon2_grid_profile.as_mut().unwrap().max_samples = visits;
        let limited = crate::render_document_svg(&two, &options)[0].svg.clone();
        assert_ne!(limited, full);
        assert_eq!(
            body(&limited),
            format!("{}\n{}", body(&candidate), body(&fallback)),
            "the first stroke must use grid paint and the second must fall back"
        );
        let mut two_pages = two.clone();
        two_pages.pages.push(two.pages[0].clone());
        let pages = crate::render_document_svg(&two_pages, &options);
        assert_eq!(pages[0].svg, pages[1].svg);
        options.crayon2_grid_profile.as_mut().unwrap().max_samples = 100_000;
        let mut different_color = document.clone();
        let crate::PageObjectContent::Stroke(ref mut different) =
            different_color.pages[0].objects[0].content
        else {
            unreachable!()
        };
        different.color = Some(crate::Color { r: 255, g: 0, b: 0 });
        assert_eq!(
            crate::render_document_svg(&different_color, &options)[0].svg,
            crate::render_document_svg(&different_color, &Default::default())[0].svg
        );
        let red = crate::render_document_svg(&different_color, &options)[0]
            .svg
            .clone();
        let mut mixed = document.clone();
        mixed.pages[0]
            .objects
            .insert(0, different_color.pages[0].objects[0].clone());
        let mixed_svg = crate::render_document_svg(&mixed, &options)[0].svg.clone();
        assert_eq!(
            body(&mixed_svg),
            format!("{}\n{}", body(&red), body(&candidate)),
            "fallback paint must precede grid paint in object order"
        );
        mixed.pages[0].objects.reverse();
        let reversed = crate::render_document_svg(&mixed, &options)[0].svg.clone();
        assert_eq!(
            body(&reversed),
            format!("{}\n{}", body(&candidate), body(&red)),
            "grid paint must precede fallback paint in object order"
        );
        let mut dark_doc = document.clone();
        dark_doc.pages[0].background_color = Some(crate::Color { r: 0, g: 0, b: 0 });
        let crate::PageObjectContent::Stroke(ref mut dark_stroke) =
            dark_doc.pages[0].objects[0].content
        else {
            unreachable!()
        };
        dark_stroke.color = Some(crate::Color { r: 0, g: 0, b: 0 });
        options.crayon2_grid_profile.as_mut().unwrap().rgba = [0., 0., 0., 0.5];
        assert_eq!(
            crate::render_document_svg(&dark_doc, &options)[0].svg,
            crate::render_document_svg(&dark_doc, &Default::default())[0].svg
        );
        options.crayon2_grid_profile.as_mut().unwrap().rgba = [0.2, 0.4, 0.6, 0.5];
        options.crayon2_grid_profile.as_mut().unwrap().max_samples = 0;
        assert_eq!(
            crate::render_document_svg(&document, &options)[0].svg,
            fallback
        );
    }

    #[test]
    #[allow(clippy::type_complexity)]
    fn grid_source_rejects_unsupported_flags() {
        let points = [
            P { x: 64.0, y: 64.0 },
            P { x: 72.0, y: 70.0 },
            P { x: 82.0, y: 60.0 },
        ];
        let stroke = matched_stroke(&points, &[0.3, 0.6, 1.0]);
        let profile = native_profile();
        let point = [128; 300];
        let background = [128; 22500];
        let grid = Crayon2HostGrid {
            phase_x: profile.phase_x,
            phase_y: profile.phase_y,
            point_atlas: &point,
            background_texture: &background,
            width: 256,
            height: 256,
            clip_scale: [0.0078125; 2],
            clip_translation: [-1.; 2],
            background_scale: [2.2755556; 2],
            rgba: [0.2, 0.4, 0.6, 0.5],
            background: None,
            max_samples: 100_000,
        };
        assert!(render_crayon2_host_grid_svg(&stroke, &grid).is_ok());
        let cases: &[(&str, fn(&mut crate::StrokeRendering))] = &[
            ("eraser", |r| r.properties.eraser = true),
            ("fixed width", |r| r.properties.fixed_width = true),
            ("alpha lock", |r| r.properties.alpha_lock = true),
            ("fixed opacity", |r| r.properties.fixed_opacity = true),
            ("rainbow", |r| r.properties.rainbow_effect = true),
            ("straighten", |r| r.properties.straighten = true),
            ("reveal", |r| r.properties.reveal_mode = true),
            ("replay only", |r| r.properties.replay_only = true),
            ("line type", |r| r.style.line_type_raw = Some(1)),
            ("color type", |r| r.style.color_type_raw = Some(1)),
            ("gradient", |r| {
                r.style.gradient_colors_argb = Some(vec![0xff123456])
            }),
        ];
        for (name, mutate) in cases {
            let mut candidate = stroke.clone();
            mutate(candidate.rendering.as_mut().unwrap());
            assert!(
                render_crayon2_host_grid_svg(&candidate, &grid).is_err(),
                "{name}"
            );
        }
        let mut neutral = stroke.clone();
        let style = &mut neutral.rendering.as_mut().unwrap().style;
        style.line_type_raw = Some(0);
        style.color_type_raw = Some(0);
        style.gradient_colors_argb = Some(vec![]);
        assert!(render_crayon2_host_grid_svg(&neutral, &grid).is_ok());
    }

    #[test]
    fn document_holdout_sources_match_native_record_hashes() {
        let profile = native_profile();
        for (points, expected) in [
            (
                [[33., 58.], [57., 39.], [82., 72.]],
                "15509eda1113e0bfd007455ba4767b1cba2a22391487f94c75e4121d98ac5f8f",
            ),
            (
                [[46., 37.], [69., 65.], [103., 48.]],
                "c968ef21be4168f9ee2c2ccbc332f6f2463e866661281075187c3c387dcf03f4",
            ),
        ] {
            let points = points.map(|[x, y]| P { x, y });
            let stroke = matched_stroke(&points, &[0.3, 0.6, 1.]);
            let output = sample_stroke(&stroke, &profile).unwrap();
            assert_eq!(sha(&output_bytes(&output)), expected);
        }
    }

    #[test]
    fn translated_source_paint_capture_matches_source_derived_records() {
        let points = [[64., 64.], [72., 70.], [82., 60.]].map(|[x, y]| P { x, y });
        let pressure = [0.3, 0.6, 1.];
        let mut stroke = matched_stroke(&points, &pressure);
        let profile = native_profile();
        assert_eq!(
            sha(&output_bytes(&sample_stroke(&stroke, &profile).unwrap())),
            "a70a03345714235011fd28a90162b325f39e9ce28739181bae7941c39b0ed483"
        );
        stroke.rendering.as_mut().unwrap().style.stroke_type_raw = None;
        assert!(matches!(
            sample_stroke(&stroke, &profile),
            Err(Error::Unsupported(_))
        ));
        stroke.rendering.as_mut().unwrap().style.stroke_type_raw = Some(0);
        stroke.rendering.as_mut().unwrap().properties.compressed = false;
        assert!(matches!(
            sample_stroke(&stroke, &profile),
            Err(Error::Unsupported(_))
        ));
        stroke.rendering.as_mut().unwrap().properties.compressed = true;
        stroke.rendering.as_mut().unwrap().pen_name = None;
        assert!(matches!(
            sample_stroke(&stroke, &profile),
            Err(Error::Unsupported(_))
        ));
        stroke.rendering.as_mut().unwrap().pen_name =
            Some("com.samsung.android.sdk.pen.pen.preload.Crayon2".into());
        stroke.rendering.as_mut().unwrap().advanced_settings = Some("1;".into());
        assert!(matches!(
            sample_stroke(&stroke, &profile),
            Err(Error::Unsupported(_))
        ));
        stroke.rendering.as_mut().unwrap().advanced_settings = Some("2;".into());
        stroke.rendering.as_mut().unwrap().tool_type_raw = 1;
        assert!(matches!(
            sample_stroke(&stroke, &profile),
            Err(Error::Unsupported(_))
        ));
        stroke.rendering.as_mut().unwrap().tool_type_raw = 2;
        stroke.rendering.as_mut().unwrap().style.pen_size = None;
        assert!(matches!(
            sample_stroke(&stroke, &profile),
            Err(Error::Unsupported(_))
        ));
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(10.0);
        stroke.pressures.pop();
        assert!(matches!(
            sample_stroke(&stroke, &profile),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn native_negative_and_phase_controls_match_source_derived_stream_hashes() {
        let negative = [[-4., 3.], [1., 9.], [8., -2.], [15., 6.]].map(|[x, y]| P { x, y });
        let zigzag: Vec<_> = (0..74)
            .map(|i| P {
                x: (-40 + 2 * i) as f32,
                y: if i % 2 == 0 { -3. } else { 4. },
            })
            .collect();
        let pressures: Vec<_> = [0.25, 0.5, 0.75, 1.]
            .into_iter()
            .cycle()
            .take(zigzag.len())
            .collect();
        for (points, pressure, size, phases, expected_points, expected_rng, expected_records) in [
            (
                &negative[..],
                &[0.25, 0.5, 0.75, 1.][..],
                5.0,
                0,
                "f7a35974359117dc6e4356e3d9b0624039916b08cf3b163f6eb1a86b75880e4c",
                "0b13c57baa418ec8df7987f638141bb243c162a7dc93e1ffbc865c0f363646a4",
                "983f3cdb78968e809e3d8fb90c3b0bf92868715a6902d6621ae6e30a4eb16258",
            ),
            (
                &zigzag[..],
                &pressures[..],
                16.0,
                1,
                "52e979013c85731e477d18432b86c857f6abfca72448dbbaeb305b54af50bbb9",
                "cdf0b091598352990f99dfd6ea7fdd27dd2e15c4b6b5907f91e603fd88c3c481",
                "40a9cd0528a2ee77dad802cd3db7eef992c4e189fb2496ef34abad7c488679c0",
            ),
        ] {
            let input = SourceInput {
                advanced_version: 2,
                tool_type: 2,
                stroke_type: 0,
                curve_enabled: true,
                points,
                pressure,
                size,
            };
            let output = sample(&input, &native_profile()).unwrap();
            assert_eq!(output.phase_updates, phases);
            assert_eq!(sha(&drawpoint_xy_size(&output)), expected_points);
            assert_eq!(sha(&rng_bytes(&output)), expected_rng);
            assert_eq!(sha(&output_bytes(&output)), expected_records);
        }
    }

    #[test]
    fn unsupported_crayon2_routes_are_rejected() {
        let points = native_source();
        let pressure = [0.3, 0.6, 1.];
        let mut input = SourceInput {
            advanced_version: 2,
            tool_type: 2,
            stroke_type: 0,
            curve_enabled: true,
            points: &points,
            pressure: &pressure,
            size: 10.0,
        };
        let profile = native_profile();
        input.advanced_version = 1;
        assert!(matches!(
            sample(&input, &profile),
            Err(Error::Unsupported(_))
        ));
        input.advanced_version = 2;
        input.curve_enabled = false;
        assert!(matches!(
            sample(&input, &profile),
            Err(Error::Unsupported(_))
        ));
        input.curve_enabled = true;
        input.size = f32::MAX;
        assert!(matches!(sample(&input, &profile), Err(Error::Invalid(_))));
        input.size = 10.0;
        let out_of_range_seed = [
            P {
                x: 2_147_483_648.0,
                y: 0.0,
            },
            P { x: 0.0, y: 0.0 },
        ];
        input.points = &out_of_range_seed;
        assert!(matches!(sample(&input, &profile), Err(Error::Invalid(_))));
        input.points = &points;
        let short_pressure = [1.0];
        input.pressure = &short_pressure;
        assert!(matches!(sample(&input, &profile), Err(Error::Invalid(_))));
    }
}
