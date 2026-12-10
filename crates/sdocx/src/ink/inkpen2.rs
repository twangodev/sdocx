//! Bounded numeric reconstruction of explicitly selected InkPen2 V9 saved redraw.
use super::path::{P, Quad};

pub(crate) fn source_point(x: f32, y: f32) -> P {
    P { x, y }
}

const MAX_POINTS: usize = 65_536;
#[cfg(test)]
const DIAGNOSTIC_MAX_EMISSIONS: usize = 1_000_000;
const MIN_RADIUS: f32 = f32::from_bits(0x3dcccccd);

/// Counts stamps along a segment within the native signed 32-bit range.
fn stamp_count(length: f32, residual: f32, spacing: f32) -> Option<i32> {
    let quotient = ((length - residual) / spacing).trunc();
    if !quotient.is_finite() || quotient < i32::MIN as f32 || quotient > i32::MAX as f32 {
        return None;
    }
    (quotient as i32).checked_add(1)
}

/// Runtime values read by the saved redraw path, supplied explicitly so this
/// model does not guess saved settings or drawable state.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Runtime {
    pub inverse_scale: [f32; 2],
    pub spacing: f32,
    pub tolerance: f32,
    pub tool_threshold: f32,
    pub resolution_min: i32,
    pub initial_alternation: bool,
    pub initial_time: i32,
}

/// Saved channels. The numeric geometry path consumes XY, time and tool; the
/// arrays are required to have matching lengths because native terminal event
/// construction dereferences pressure even though it does not use its value.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Input<'a> {
    pub points: &'a [P],
    pub times: &'a [i32],
    pub tools: &'a [i32],
    pub pressures: &'a [f32],
    /// Source RGB from ObjectStroke::GetColor, without the packed alpha byte.
    pub rgb: [u8; 3],
    /// Explicit saved rainbow settings when native V9's rainbow mode is selected.
    /// Public dispatch currently leaves this unset until paint transport is ready.
    pub rainbow: Option<Rainbow<'a>>,
    pub size: f32,
    pub curve_enabled: bool,
    pub is_shape: bool,
    pub runtime: Runtime,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Rainbow<'a> {
    pub distance: i32,
    pub offset: f32,
    pub palette_argb: &'a [u32],
}

impl Rainbow<'_> {
    fn color_at(&self, distance: f32, fallback: [u8; 3], offset: f32) -> Option<[f32; 3]> {
        if self.palette_argb.is_empty() {
            return Some(fallback.map(|channel| f32::from(channel) / 255.0));
        }
        // Native uses this signed integer as a floating period. Zero produces
        // non-finite values; negative periods are retained when their actual
        // converted palette index remains within the source vector.
        if self.distance == 0 || !distance.is_finite() || !offset.is_finite() {
            return None;
        }
        let period = self.distance as f32;
        let sum = offset + distance;
        if !sum.is_finite() {
            return None;
        }
        let quotient = sum / period;
        if !quotient.is_finite() {
            return None;
        }
        // Native FCVTZS produces a signed 32-bit integer (saturating at the
        // finite extremes), then SCVTF converts that integer back to f32.
        let quotient = (quotient as i32) as f32;
        let wrapped = (-quotient).mul_add(period, sum);
        let phase = wrapped / period;
        if !phase.is_finite() {
            return None;
        }

        let count = self.palette_argb.len();
        let step = (1.0f64 / count as f64) as f32;
        let raw_index = phase / step;
        if !raw_index.is_finite() {
            return None;
        }
        // calculateRainbowColor uses FCVTZS followed by a signed `index < n`
        // conditional select. Positive overflow clamps to the last palette
        // entry; it does not wrap to zero.
        // This is another FCVTZS. Small negative phases can truncate to index
        // zero and extrapolate; reject only converted negative indices, which
        // would read before the palette.
        let index = raw_index as i32;
        if index < 0 {
            return None;
        }
        let index = if index as usize >= count {
            count - 1
        } else {
            index as usize
        };
        let next = if index + 1 == count { 0 } else { index + 1 };
        let fraction = (-(index as f32)).mul_add(step, phase) / step;
        let first = self.palette_argb[index];
        let second = self.palette_argb[next];
        let channel = |shift: u32| {
            let a = ((first >> shift) & 0xff) as f32;
            let b = ((second >> shift) & 0xff) as f32;
            (b - a).mul_add(fraction, a) / 255.0
        };
        let rgb = [channel(16), channel(8), channel(0)];
        rgb.iter().all(|value| value.is_finite()).then_some(rgb)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Output {
    /// RTV3's nine floats per successful callback AddPoint.
    pub vertices: Vec<[f32; 9]>,
    /// Exclusive output count after each input sample, for attribution.
    pub sample_ends: Vec<usize>,
    pub terminal: std::ops::Range<usize>,
    /// Native V9 drawable byte +100 after this redraw; callers may carry it
    /// into the next stroke on the same drawable.
    pub final_alternation: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RtvCallbackVersion {
    V1,
    V3,
}

struct Core<'a> {
    input: Input<'a>,
    output: Output,
    history: [f32; 5],
    history_index: usize,
    previous_time: i64,
    control: P,
    last: P,
    residual: f32,
    radius: f32,
    no_emission: bool,
    alternation: bool,
    max_emissions: usize,
    rainbow_offset: f32,
    current_rgb: [f32; 3],
    callback_version: RtvCallbackVersion,
}

impl<'a> Core<'a> {
    fn add_point(&mut self, p: P, radius: f32, rgb: [f32; 3]) -> Option<()> {
        // RTV1 clamps the drawable radius before AddPoint adds 0.75. This
        // branch is restricted to native geometry controls, not paint.
        if self.callback_version == RtvCallbackVersion::V1 {
            if self.output.vertices.len() >= self.max_emissions {
                return None;
            }
            self.output
                .vertices
                .push([p.x, p.y, radius.max(1.) + 0.75, 0., 0., 0., 0., 0., 0.]);
            self.no_emission = false;
            return Some(());
        }
        let [sx, sy] = self.input.runtime.inverse_scale;
        if !p.x.is_finite() || !p.y.is_finite() || !radius.is_finite() || sx <= 0. || sy <= 0. {
            return None;
        }
        let r = radius.max(MIN_RADIUS);
        let a = r / sx;
        let b = r / sy;
        let t = a.min(b);
        let k = if t < 0.5 { 0.5 / t } else { 1.0 };
        let coverage = 1.0 / k;
        let k = k.max(1.0);
        let ux = a.mul_add(k, 0.5);
        let uy = b.mul_add(k, 0.5);
        let m = ux.max(uy);
        let edge = ((m - 1.0) / m) * 0.5;
        let vertex = [
            p.x,
            p.y,
            sx * ux,
            sy * uy,
            edge,
            coverage,
            rgb[0],
            rgb[1],
            rgb[2],
        ];
        if vertex.iter().any(|v| !v.is_finite()) || self.output.vertices.len() >= self.max_emissions
        {
            return None;
        }
        self.output.vertices.push(vertex);
        self.no_emission = false;
        Some(())
    }

    fn movement(&mut self, path: &Path, time: i64) -> Option<()> {
        let length = path.length();
        let dt = time - self.previous_time;
        let candidate = if dt == 0 { 1000. } else { (dt as f32) * 1000. };
        let denominator = candidate.min(65535.);
        let factor = if self.input.runtime.resolution_min == 0 {
            1.
        } else {
            1440. / self.input.runtime.resolution_min as f32
        };
        let speed = ((length / denominator) * factor) * 1000.;
        if !speed.is_finite() {
            return None;
        }
        self.history[self.history_index] = speed;
        self.history_index = (self.history_index + 1) % self.history.len();
        let average = self.history.iter().copied().fold(0., |a, b| a + b) / 5.;
        let old = self.radius;
        let size = self.input.size;
        self.radius = if average > 5. {
            (size / 3.75).max(old * f32::from_bits(0x3f75c28f))
        } else if average > 3. {
            (size / 3.75).max(old * f32::from_bits(0x3f79999a))
        } else if average as f64 > 0.8 && average <= 3. {
            (size / 3.75).max(old * f32::from_bits(0x3f7d70a4))
        } else if (average as f64) < 0.2 {
            (size * 0.5).min(old * f32::from_bits(0x3f866666))
        } else if (average as f64) >= 0.2 && average < 0.5 {
            (size * 0.5).min(old * f32::from_bits(0x3f828f5c))
        } else {
            old
        };
        let spacing = self.input.runtime.spacing;
        let count = stamp_count(length, self.residual, spacing)?;
        // Native commits the speed/radius and time state even when residual
        // spacing leaves no stamp on this segment. Avoid rejecting that
        // zero-emission transition; its radius increment is unused.
        let increment = if count > 0 {
            (self.radius - old) / count as f32
        } else {
            0.0
        };
        let mut distance = self.residual;
        let mut radius = old;
        let mut n = 0;
        while distance <= length {
            if let Some(p) = path.at(distance) {
                let rgb = if let Some(rainbow) = self.input.rainbow {
                    rainbow.color_at(distance, self.input.rgb, self.rainbow_offset)?
                } else {
                    self.input.rgb.map(|channel| f32::from(channel) / 255.0)
                };
                self.current_rgb = rgb;
                self.add_point(p, radius, rgb)?;
            }
            distance += spacing;
            radius += increment;
            n += 1;
            if n > self.max_emissions {
                return None;
            }
        }
        if let Some(rainbow) = self.input.rainbow
            && !rainbow.palette_argb.is_empty()
        {
            self.rainbow_offset += length;
            if !self.rainbow_offset.is_finite() {
                return None;
            }
        }
        self.residual = distance - length;
        self.previous_time = time;
        Some(())
    }

    fn finish(mut self) -> Option<Output> {
        let n = self.input.points.len();
        let movement_end = if self.callback_version == RtvCallbackVersion::V1 {
            n.saturating_sub(1)
        } else {
            n
        };
        for i in 1..movement_end {
            let p = self.input.points[i];
            let dx = p.x - self.control.x;
            let dy = p.y - self.control.y;
            let distance = dx.mul_add(dx, dy * dy).sqrt();
            if distance < self.input.runtime.tolerance {
                self.output.sample_ends.push(self.output.vertices.len());
                continue;
            }
            let time = i64::from(self.input.times[i]);
            let tool = self.input.tools[i];
            if tool == 1 && distance < self.input.runtime.tool_threshold {
                if self.alternation {
                    self.alternation = false;
                    self.output.sample_ends.push(self.output.vertices.len());
                    continue;
                }
                self.alternation = true;
            } else {
                self.alternation = true;
            }
            let path = if self.input.curve_enabled {
                let mid = self.control.mid(p);
                Path::Quad(Quad::new(self.last, self.control, mid))
            } else {
                Path::Line(self.control, p)
            };
            self.movement(&path, time)?;
            self.last = if self.input.curve_enabled {
                self.control.mid(p)
            } else {
                p
            };
            self.control = p;
            self.output.sample_ends.push(self.output.vertices.len());
        }
        let start = self.output.vertices.len();
        // V1 endPen uses the last sample as the quadratic endpoint and
        // tapers to 0.6 times the last movement radius.
        if self.callback_version == RtvCallbackVersion::V1 {
            let endpoint = *self.input.points.last()?;
            let terminal = Quad::new(self.last, self.control, endpoint);
            let mut d = self.residual;
            let count = stamp_count(terminal.length, d, self.input.runtime.spacing)?;
            let target = ((self.radius as f64) * 0.6) as f32;
            let increment = (target - self.radius) / count as f32;
            let mut radius = self.radius;
            while d <= terminal.length {
                self.add_point(terminal.at(d), radius, self.current_rgb)?;
                radius += increment;
                d += self.input.runtime.spacing;
            }
            self.output.terminal = start..self.output.vertices.len();
            return Some(self.output);
        }
        if self.no_emission {
            let rgb = if let Some(rainbow) = self.input.rainbow {
                if rainbow.palette_argb.is_empty() {
                    rainbow.color_at(0.0, self.input.rgb, 0.0)?
                } else {
                    let period = rainbow.distance as f32;
                    if period == 0.0 || !period.is_finite() || !self.rainbow_offset.is_finite() {
                        return None;
                    }
                    let wrapped = self.rainbow_offset % period;
                    rainbow.color_at(wrapped, self.input.rgb, 0.0)?
                }
            } else {
                self.input.rgb.map(|channel| f32::from(channel) / 255.0)
            };
            self.current_rgb = rgb;
            self.add_point(self.control, self.radius * 0.5, rgb)?;
        } else {
            let endpoint = *self.input.points.last()?;
            let terminal = if self.input.curve_enabled {
                Path::Quad(Quad::new(self.last, self.control, endpoint))
            } else {
                Path::Line(self.control, endpoint)
            };
            let mut d = self.residual;
            let mut n = 0;
            while d <= terminal.length() {
                if let Some(p) = terminal.at(d) {
                    self.add_point(p, self.radius, self.current_rgb)?;
                }
                d += self.input.runtime.spacing;
                n += 1;
                if n > self.max_emissions {
                    return None;
                }
            }
            self.add_point(*self.input.points.last()?, self.radius, self.current_rgb)?;
        }
        let end = self.output.vertices.len();
        self.output.terminal = start..end;
        self.output.final_alternation = self.alternation;
        Some(self.output)
    }
}

enum Path {
    Line(P, P),
    Quad(Quad),
}
impl Path {
    fn length(&self) -> f32 {
        match self {
            Self::Line(a, b) => b.sub(*a).len(),
            Self::Quad(q) => q.length,
        }
    }
    fn at(&self, d: f32) -> Option<P> {
        match self {
            Self::Line(a, b) => {
                let len = b.sub(*a).len();
                // SmPath stores a 15-bit terminal parameter and scales it
                // before dividing the requested distance by segment length.
                let t1 = 32_767. * f32::from_bits(0x3800_00fd);
                (len > 0.).then(|| a.lerp(*b, d * t1 / len))
            }
            Self::Quad(q) => (q.length > 0.).then(|| q.at(d)),
        }
    }
}

/// Reconstructs the native plain line-type-0 saved path for a fresh drawable
/// state. Saved samples are borrowed and never rewritten.
#[cfg(test)]
pub(crate) fn redraw(input: Input<'_>) -> Option<Output> {
    redraw_bounded(input, DIAGNOSTIC_MAX_EMISSIONS)
}

/// Runs one producer invocation with a caller-selected allocation ceiling.
/// This is used by public dispatch to reject excessive vector expansion while
/// leaving the diagnostic fixture path at its broader historical bound.
pub(crate) fn redraw_bounded(input: Input<'_>, max_emissions: usize) -> Option<Output> {
    redraw_with_callback(input, max_emissions, RtvCallbackVersion::V3)
}

pub(crate) fn redraw_v1_bounded(input: Input<'_>, max_emissions: usize) -> Option<Output> {
    redraw_with_callback(input, max_emissions, RtvCallbackVersion::V1)
}

fn redraw_with_callback(
    input: Input<'_>,
    max_emissions: usize,
    callback_version: RtvCallbackVersion,
) -> Option<Output> {
    let n = input.points.len();
    let rt = input.runtime;
    if input.is_shape
        || n == 0
        || n > MAX_POINTS
        || max_emissions == 0
        || input.times.len() != n
        || input.tools.len() != n
        || input.pressures.len() != n
        || !input.size.is_finite()
        || input.size <= 0.
        || !rt.spacing.is_finite()
        || rt.spacing <= 0.
        || !rt.tolerance.is_finite()
        || rt.tolerance < 0.
        || rt.inverse_scale.iter().any(|v| !v.is_finite() || *v <= 0.)
        || rt.resolution_min < 0
        || input
            .points
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
    {
        return None;
    }
    let first = input.points[0];
    let radius = input.size / 2.2_f32;
    let mut core = Core {
        input,
        output: Output {
            vertices: Vec::new(),
            sample_ends: Vec::with_capacity(n),
            terminal: 0..0,
            final_alternation: input.runtime.initial_alternation,
        },
        history: [0.; 5],
        history_index: 0,
        previous_time: i64::from(input.runtime.initial_time),
        control: first,
        last: first,
        residual: input.runtime.spacing,
        radius,
        no_emission: true,
        alternation: input.runtime.initial_alternation,
        max_emissions,
        rainbow_offset: input.rainbow.map_or(0.0, |rainbow| rainbow.offset),
        current_rgb: input.rgb.map(|channel| f32::from(channel) / 255.0),
        callback_version,
    };
    core.output.sample_ends.push(0);
    if callback_version == RtvCallbackVersion::V1 {
        core.add_point(first, input.size / 3., [0.; 3])?;
    }
    core.finish()
}

#[cfg(test)]
mod tests {
    use super::{Input, Output, P, Rainbow, Runtime, redraw};
    use sha2::{Digest, Sha256};

    const BEND: [P; 4] = [
        P { x: 0., y: 0. },
        P { x: 8., y: 0. },
        P { x: 16., y: 3. },
        P { x: 24., y: 3. },
    ];
    const BEND_TIMES: [i32; 4] = [0, 10, 20, 30];
    const BEND_PRESSURES: [f32; 4] = [0.2, 0.4, 0.6, 0.8];

    fn vertex_hash(output: &Output, lanes: usize) -> String {
        let mut hash = Sha256::new();
        for vertex in &output.vertices {
            for value in &vertex[..lanes] {
                hash.update(value.to_le_bytes());
            }
        }
        format!("{:x}", hash.finalize())
    }

    #[test]
    fn v1_screen_resolution_matches_native_xyz_streams() {
        let mut input = saved_input(&BEND, &BEND_TIMES, &[2; 4], &BEND_PRESSURES, [0; 3], None);
        input.runtime.tolerance = 2.;
        for (resolution, digest) in [
            (
                600,
                "4414ac1b20a2570c6eb61579a59b841853218776ee5cb94a1717d7357c6ddc8c",
            ),
            (
                1080,
                "4c44864e52c01d3134712d1975692b2f6d29ce2a8e06ce141f492ea0d2ecd6fb",
            ),
            (
                1440,
                "4c44864e52c01d3134712d1975692b2f6d29ce2a8e06ce141f492ea0d2ecd6fb",
            ),
            (
                2160,
                "090223b2b1ae693e19fb23b1842cb6e502e54ba374fb27332c8b4e90f8a1432e",
            ),
        ] {
            input.runtime.resolution_min = resolution;
            let output = super::redraw_v1_bounded(input, 25).unwrap();
            assert_eq!(
                vertex_hash(&output, 3),
                digest,
                "minimum screen dimension {resolution}"
            );
            assert!(super::redraw_v1_bounded(input, 24).is_none());
        }
    }

    #[test]
    fn v1_narrow_and_wide_stamps_preserve_native_radii() {
        let mut input = saved_input(&BEND, &BEND_TIMES, &[2; 4], &BEND_PRESSURES, [0; 3], None);
        input.runtime.tolerance = 2.;
        for (size, expected) in [
            (
                0.2,
                "7bef4ee9c5587ebabe8519003ec1da3f70008bf5afd4095afb212785a5addc39",
            ),
            (
                12.,
                "df13c57023d8a58232792f5c1c71b148b86bcfb22c54a32c76c39956417e9f9d",
            ),
        ] {
            input.size = size;
            let output = super::redraw_v1_bounded(input, 25).unwrap();
            assert_eq!(vertex_hash(&output, 3), expected);
        }
    }

    #[test]
    fn v1_terminal_and_movement_boundaries_follow_the_native_callbacks() {
        for (points, movement, terminal_start, count, digest) in [
            (
                BEND,
                5,
                13,
                25,
                "4c44864e52c01d3134712d1975692b2f6d29ce2a8e06ce141f492ea0d2ecd6fb",
            ),
            (
                [P { x: 3., y: 5. }; 4],
                1,
                1,
                1,
                "abc6fc66ed502521f7bb855dbb2e60fe1cd40ac40dbd387f324cae7e093d192a",
            ),
            (
                [BEND[0], BEND[1], P { x: 8., y: 8. }, P { x: 0., y: 8. }],
                5,
                11,
                21,
                "dba295426f2bcdf542866796c6924d8dc754dba5844adb52cacf0a7bd4271963",
            ),
            (
                [BEND[0], BEND[1], BEND[0], P { x: -8., y: 0. }],
                5,
                9,
                21,
                "a6eaaf639aded2e00c76e45699c69f028b7cc6c1b80fb2a47ca459a4e7645700",
            ),
        ] {
            let mut input =
                saved_input(&points, &BEND_TIMES, &[2; 4], &BEND_PRESSURES, [0; 3], None);
            input.runtime.tolerance = 2.;
            let output = super::redraw_v1_bounded(input, count).unwrap();
            assert_eq!(output.sample_ends[..3], [0, movement, terminal_start]);
            assert_eq!(output.terminal, terminal_start..count);
            assert_eq!(vertex_hash(&output, 3), digest);
        }
    }

    #[test]
    fn v1_rejects_terminal_stamp_count_outside_native_range() {
        let points = [P { x: 0., y: 0. }, P { x: 1., y: 0. }];
        let mut input = saved_input(&points, &[0, 1], &[2; 2], &[0.5; 2], [0; 3], None);
        input.runtime.spacing = 1e-10;
        assert!(super::redraw_v1_bounded(input, 2).is_none());
    }

    #[test]
    fn saved_native_fixture_matches_every_rtv3_float_bit() {
        let slow_line = [
            P { x: 2., y: 4. },
            P { x: 2.5, y: 4. },
            P { x: 3., y: 4. },
            P { x: 3.5, y: 4. },
        ];
        let curve = saved_input(&BEND, &BEND_TIMES, &[2; 4], &BEND_PRESSURES, [0; 3], None);
        let mut slow = saved_input(
            &slow_line,
            &[0, 100, 200, 300],
            &[2; 4],
            &[0.5; 4],
            [0; 3],
            None,
        );
        slow.curve_enabled = false;
        let mut alternate = curve;
        alternate.curve_enabled = false;
        alternate.tools = &[1; 4];

        for (mut input, count, digest) in [
            (
                curve,
                25,
                "54606591d39df7267c8b17ffbf4952c5bdf668f02430cad3d5f3a2f58193d43c",
            ),
            (
                slow,
                1,
                "637fb52252929fe91c89ad86718a13d7f7a5888b0934bbeb872c8d731744581c",
            ),
            (
                alternate,
                25,
                "45b34202708c53a149aaf40ad2f111df4d02e2d06ac5969b62623f738e328773",
            ),
        ] {
            input.runtime.resolution_min = 1440;
            input.runtime.tolerance = 2.;
            let output = super::redraw_bounded(input, count).unwrap();
            assert_eq!(output.vertices.len(), count);
            assert_eq!(vertex_hash(&output, 9), digest);
            assert!(super::redraw_bounded(input, count - 1).is_none());
        }
    }

    #[test]
    fn saved_caller_supplies_color_to_the_native_v9_stream() {
        let mut input = saved_input(
            &BEND,
            &BEND_TIMES,
            &[2; 4],
            &BEND_PRESSURES,
            [51, 102, 153],
            None,
        );
        input.runtime.resolution_min = 1440;
        let output = redraw(input).unwrap();
        assert_eq!(
            vertex_hash(&output, 9),
            "80ead21b09828b444750eda94ed3bbf2fb7c5628fcce575afc4cb9bfd543e436"
        );
    }

    #[test]
    fn saved_caller_reuse_carries_native_alternation_between_strokes() {
        let short = [P { x: 0., y: 0. }, P { x: 2., y: 0. }];
        let first = redraw(saved_input(
            &short,
            &[0, 10],
            &[1; 2],
            &[0.2, 0.4],
            [0; 3],
            None,
        ))
        .unwrap();
        assert!(first.final_alternation);
        assert_eq!(
            vertex_hash(&first, 9),
            "9b7a2f80e1f653c3d439d99c71206111d2543796ead4f3f25d153127762eb1fc"
        );

        let mut next = saved_input(&BEND, &BEND_TIMES, &[1; 4], &BEND_PRESSURES, [0; 3], None);
        let fresh = redraw(next).unwrap();
        assert!(fresh.final_alternation);
        assert_eq!(
            vertex_hash(&fresh, 9),
            "7e9a48a270c52c1dbb6920c339d066941033489591299e3e8a8dc1d5f8aeef11"
        );

        next.runtime.initial_alternation = first.final_alternation;
        let reused = redraw(next).unwrap();
        assert!(!reused.final_alternation);
        assert_eq!(
            vertex_hash(&reused, 9),
            "11721c7913ce552618765132754133dc1e1c959aed02e341bde63e859bb15a94"
        );
        next.tools = &[2; 4];
        next.runtime.initial_alternation = reused.final_alternation;
        let third = redraw(next).unwrap();
        assert!(third.final_alternation);
        assert_eq!(
            vertex_hash(&third, 9),
            "6176deb45580a51fb22c1b0c483d15592d85cabee0aa34ef6a19787c112d3285"
        );
    }

    #[test]
    fn rejects_unmodeled_shape_mode() {
        let point = [P { x: 0., y: 0. }];
        let time = [0];
        let tool = [2];
        let pressure = [0.5];
        assert!(
            redraw(Input {
                points: &point,
                times: &time,
                tools: &tool,
                pressures: &pressure,
                rgb: [0; 3],
                rainbow: None,
                size: 4.,
                curve_enabled: false,
                is_shape: true,
                runtime: Runtime {
                    inverse_scale: [1., 1.],
                    spacing: 1.,
                    tolerance: 2.,
                    tool_threshold: 20.,
                    resolution_min: 1440,
                    initial_alternation: false,
                    initial_time: 0,
                },
            })
            .is_none()
        );
    }

    #[test]
    fn repeated_coincident_sample_commits_state_and_matches_native_solid_stream() {
        // Captured from the pinned InkPen2 V9 saved Drawing caller with a fresh
        // drawable: points (0,0),(0,0),(8,0), times 0,1,2, size 4, curve on,
        // tool 2, inverse scale 1, spacing 1, DrawLine tolerance 0, 1920x1080.
        // Native capture SHA-256: 30bf493d257960f1f898d887ff81e107050179f1f2539b9254dcd4d3bea742cb.
        // InkPen2 DSO SHA-256: 61806b1a7b11c89d0b9c8fa620ac7407d21eda9ac7555c280dbeb38076501c7c.
        // A zero-length first segment emits no stamp but still updates the
        // smoothing state used to size the following segment.
        let points = [
            P { x: 0.0, y: 0.0 },
            P { x: 0.0, y: 0.0 },
            P { x: 8.0, y: 0.0 },
        ];
        let times = [0, 1, 2];
        let tools = [2, 2, 2];
        let pressures = [0.5, 0.5, 0.5];
        let actual = redraw(Input {
            points: &points,
            times: &times,
            tools: &tools,
            pressures: &pressures,
            rgb: [0, 0, 0],
            rainbow: None,
            size: 4.0,
            curve_enabled: true,
            is_shape: false,
            runtime: Runtime {
                inverse_scale: [1.0, 1.0],
                spacing: 1.0,
                tolerance: 0.0,
                tool_threshold: 20.0,
                resolution_min: 1080,
                initial_alternation: false,
                initial_time: 0,
            },
        })
        .expect("native zero-length transition is supported");
        let expected: [[u32; 9]; 9] = [
            [
                0x3f7ffbf4, 0x00000000, 0x401a2e8b, 0x401a2e8b, 0x3e95bc60, 0x3f800000, 0, 0, 0,
            ],
            [
                0x3fe38c67, 0x00000000, 0x4019e059, 0x4019e059, 0x3e958660, 0x3f800000, 0, 0, 0,
            ],
            [
                0x4031c686, 0x00000000, 0x40199227, 0x40199227, 0x3e955029, 0x3f800000, 0, 0, 0,
            ],
            [
                0x407ffff4, 0x00000000, 0x401943f5, 0x401943f5, 0x3e9519bb, 0x3f800000, 0, 0, 0,
            ],
            [
                0x40a71c2a, 0x00000000, 0x4018f5c2, 0x4018f5c2, 0x3e94e314, 0x3f800000, 0, 0, 0,
            ],
            [
                0x40c71bfe, 0x00000000, 0x4018f5c2, 0x4018f5c2, 0x3e94e314, 0x3f800000, 0, 0, 0,
            ],
            [
                0x40dfff7f, 0x00000000, 0x4018f5c2, 0x4018f5c2, 0x3e94e314, 0x3f800000, 0, 0, 0,
            ],
            [
                0x41000000, 0x00000000, 0x4018f5c2, 0x4018f5c2, 0x3e94e314, 0x3f800000, 0, 0, 0,
            ],
            [
                0x41000000, 0x00000000, 0x4018f5c2, 0x4018f5c2, 0x3e94e314, 0x3f800000, 0, 0, 0,
            ],
        ];
        assert_eq!(actual.vertices.len(), expected.len());
        for (record, bits) in actual.vertices.iter().zip(expected) {
            assert_eq!(record.map(f32::to_bits), bits);
        }
    }

    fn saved_input<'a>(
        points: &'a [P],
        times: &'a [i32],
        tools: &'a [i32],
        pressures: &'a [f32],
        rgb: [u8; 3],
        rainbow: Option<Rainbow<'a>>,
    ) -> Input<'a> {
        Input {
            points,
            times,
            tools,
            pressures,
            rgb,
            rainbow,
            size: 4.0,
            curve_enabled: true,
            is_shape: false,
            runtime: Runtime {
                inverse_scale: [1.0, 1.0],
                spacing: 1.0,
                tolerance: 0.0,
                tool_threshold: 20.0,
                resolution_min: 1080,
                initial_alternation: false,
                initial_time: times[0],
            },
        }
    }

    #[test]
    fn rainbow_two_color_saved_stream_matches_native_bits() {
        // Native InkPen2 V9 saved Drawing caller, exact pins inherited from
        // the rainbow probe: InkPen2 61806b1a..., Model 4fbcf6d4...,
        // Drawing 788bf413..., Base e10da011.... Input is the captured
        // line0_curve_short_history case, D=5, offset=2.5, red/blue palette.
        // Native JSON capture SHA-256:
        // 64876f8246cda28cab6d6eb3592db3e9df02ff1477366b069b437f126c5f3a00.
        // Its plain-color companion geometry is independently checked by the
        // durable native saved-caller numeric fixture test above.
        let points = [
            P { x: 0.0, y: 0.0 },
            P { x: 8.0, y: 0.0 },
            P { x: 16.0, y: 3.0 },
            P { x: 24.0, y: 3.0 },
        ];
        let times = [0, 10, 20, 30];
        let tools = [2; 4];
        let pressures = [0.2, 0.4, 0.6, 0.8];
        let palette = [0xffff_0000, 0xff00_00ff];
        let plain = redraw(saved_input(
            &points, &times, &tools, &pressures, [0; 3], None,
        ))
        .unwrap();
        let actual = redraw(saved_input(
            &points,
            &times,
            &tools,
            &pressures,
            [0; 3],
            Some(Rainbow {
                distance: 5,
                offset: 2.5,
                palette_argb: &palette,
            }),
        ))
        .unwrap();
        assert_eq!(actual.vertices.len(), 25);
        let cycle = [
            [0x3ecc_cccc, 0x0000_0000, 0x3f19_999a],
            [0x3f4c_cccc, 0x0000_0000, 0x3e4c_ccd0],
            [0x3f4c_cccd, 0x0000_0000, 0x3e4c_cccd],
            [0x3ecc_cccc, 0x0000_0000, 0x3f19_999a],
            [0x0000_0000, 0x0000_0000, 0x3f80_0000],
        ];
        for (index, ((actual, plain), expected)) in actual
            .vertices
            .iter()
            .zip(&plain.vertices)
            .zip((0..25).map(|i| if i < 20 { cycle[i % 5] } else { cycle[4] }))
            .enumerate()
        {
            assert_eq!(
                actual[..6]
                    .iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<_>>(),
                plain[..6]
                    .iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<_>>(),
                "rainbow must preserve native geometry at record {index}"
            );
            assert_eq!(
                [
                    actual[6].to_bits(),
                    actual[7].to_bits(),
                    actual[8].to_bits(),
                ],
                expected,
                "record {index}"
            );
        }
    }

    #[test]
    fn rainbow_no_emission_terminal_uses_native_endpen_phase() {
        // Native V9 short-stroke branch (+376=1): (0,0)->(.5,0), size 4,
        // times 0/1, curve on, period 5, initial offset 2.5. The zero-stamp
        // movement advances Data+72 to 2.75; endPen computes fmodf(2.75,5)/5
        // = .55 before CalculateRainbowColor. Capture: InkPen2
        // 61806b1a7b11c89d0b9c8fa620ac7407d21eda9ac7555c280dbeb38076501c7c.
        let points = [P { x: 0.0, y: 0.0 }, P { x: 0.5, y: 0.0 }];
        let times = [0, 1];
        let tools = [2; 2];
        let pressures = [0.5; 2];
        let palette = [0xffff_0000, 0xff00_00ff];
        let actual = redraw(saved_input(
            &points,
            &times,
            &tools,
            &pressures,
            [0; 3],
            Some(Rainbow {
                distance: 5,
                offset: 2.5,
                palette_argb: &palette,
            }),
        ))
        .unwrap();
        assert_eq!(actual.vertices.len(), 1);
        assert_eq!(
            actual.vertices[0].map(f32::to_bits),
            [
                0x3f00_0000,
                0x0000_0000,
                0x3fba_2e8b,
                0x3fba_2e8b,
                0x3e1f_ffff,
                0x3f80_0000,
                0x3dcc_ccd0,
                0x0000_0000,
                0x3f66_6666,
            ]
        );
        assert_eq!(actual.terminal, 0..1);
    }

    #[test]
    fn rainbow_no_emission_negative_period_matches_native_fmod_phase() {
        // Native short-stroke saved caller: (0,0)->(.5,0), D=-5, offset=-1.
        // At endPen, offset is -.75; fmodf(-.75,-5)/-5=.15. The converted
        // palette index is zero, so this is in-bounds negative-period behavior.
        // Capture SHA-256 93ecb480d2d62e30b6575fccb6379322a4f0b6fbcb5fbcccc28bc18c8ef679a8.
        let points = [P { x: 0.0, y: 0.0 }, P { x: 0.5, y: 0.0 }];
        let times = [0, 1];
        let tools = [2; 2];
        let pressures = [0.5; 2];
        let palette = [0xffff_0000, 0xff00_00ff];
        let actual = redraw(saved_input(
            &points,
            &times,
            &tools,
            &pressures,
            [0; 3],
            Some(Rainbow {
                distance: -5,
                offset: -1.0,
                palette_argb: &palette,
            }),
        ))
        .unwrap();
        assert_eq!(
            actual.vertices[0].map(f32::to_bits),
            [
                0x3f00_0000,
                0,
                0x3fba_2e8b,
                0x3fba_2e8b,
                0x3e1f_ffff,
                0x3f80_0000,
                0x3f33_3333,
                0,
                0x3e99_999a,
            ]
        );
    }

    #[test]
    fn rainbow_native_palette_cardinality_and_empty_fallback() {
        let two = [0xffff_0000, 0xff00_00ff];
        let two_alpha = [0x00ff_0000, 0x7f00_00ff];
        let one = [0xff00_ff00];
        let three = [0xffff_0000, 0xff00_ff00, 0xff00_00ff];
        let one_color = Rainbow {
            distance: 5,
            offset: 2.5,
            palette_argb: &one,
        };
        let rgb = one_color.color_at(1.0, [0; 3], 0.0).unwrap();
        assert_eq!(rgb.map(f32::to_bits), [0, 0x3f80_0000, 0]);
        let three_color = Rainbow {
            distance: 5,
            offset: 4.0,
            palette_argb: &three,
        };
        let actual = three_color
            .color_at(1.0, [0; 3], three_color.offset)
            .unwrap();
        assert_eq!(actual.map(f32::to_bits), [0x3f80_0000, 0, 0]);
        let positive_phase = three_color
            .color_at(2.0, [0; 3], three_color.offset)
            .unwrap();
        assert_eq!(
            positive_phase.map(f32::to_bits),
            [0x3ecc_ccce, 0x3f19_9999, 0]
        );
        let regular = Rainbow {
            distance: 5,
            offset: 2.5,
            palette_argb: &two,
        }
        .color_at(1.0, [0; 3], 2.5)
        .unwrap();
        let alpha_changed = Rainbow {
            distance: 5,
            offset: 2.5,
            palette_argb: &two_alpha,
        }
        .color_at(1.0, [0; 3], 2.5)
        .unwrap();
        assert_eq!(regular.map(f32::to_bits), alpha_changed.map(f32::to_bits));
        let empty = Rainbow {
            distance: 0,
            offset: f32::NAN,
            palette_argb: &[],
        }
        .color_at(0.0, [51, 102, 153], f32::NAN)
        .unwrap();
        assert_eq!(
            empty.map(f32::to_bits),
            [
                (51.0f32 / 255.0).to_bits(),
                (102.0f32 / 255.0).to_bits(),
                (153.0f32 / 255.0).to_bits(),
            ]
        );
        let negative_period = Rainbow {
            distance: -5,
            offset: -1.0,
            palette_argb: &two,
        }
        .color_at(0.0, [0; 3], -1.0)
        .unwrap();
        assert_eq!(
            negative_period.map(f32::to_bits),
            [0x3f19_999a, 0, 0x3ecc_cccd]
        );
        // Native FCVTZS saturates before converting its index and upper
        // clamping; this real-caller capture used offset 1e20, D=5.
        let saturated = Rainbow {
            distance: 5,
            offset: 1.0e20,
            palette_argb: &two,
        }
        .color_at(1.0, [0; 3], 1.0e20)
        .unwrap();
        assert_eq!(saturated.map(f32::to_bits), [0x600a_c723, 0, 0xe00a_c723]);
        let negative_phase = Rainbow {
            distance: 5,
            offset: -0.25,
            palette_argb: &two,
        }
        .color_at(0.0, [0; 3], -0.25)
        .unwrap();
        assert_eq!(
            negative_phase.map(f32::to_bits),
            [0x3f8c_cccd, 0, 0xbdcc_cccd]
        );
        assert!(
            Rainbow {
                distance: 5,
                offset: -3.0,
                palette_argb: &two,
            }
            .color_at(0.0, [0; 3], -3.0)
            .is_none()
        );
    }

    #[test]
    fn rainbow_native_saved_caller_matrix_matches_full_vbo_hashes() {
        // Native matrix capture SHA-256: 8366510f0ca3e73c1fcd9970cfa79061b926b9eec8d05b9852be619d1ef68cf3.
        // Digests cover complete native Vector9<f32> little-endian buffers.
        // Runtime/getter values are captured per case; the 1920x1080 profile
        // is an explicit synthetic host context.
        struct Case {
            name: &'static str,
            points: &'static [[u32; 2]],
            times: &'static [i32],
            size: u32,
            curve: bool,
            distance: i32,
            offset: u32,
            palette: &'static [u32],
            records: usize,
            sha256: &'static str,
        }
        const RB: &[u32] = &[0xffff_0000, 0xff00_00ff];
        const RGB: &[u32] = &[0xffff_0000, 0xff00_ff00, 0xff00_00ff];
        const SEVEN: &[u32] = &[
            0xffff_0000,
            0xff00_ff00,
            0xff00_00ff,
            0xffff_ff00,
            0xffff_00ff,
            0xff00_ffff,
            0xffff_ffff,
        ];
        const CASES: &[Case] = &[
            Case {
                name: "short_negative_period",
                points: &[[0, 0], [0x3f00_0000, 0]],
                times: &[0, 1],
                size: 0x4080_0000,
                curve: true,
                distance: -5,
                offset: 0xbf80_0000,
                palette: RB,
                records: 1,
                sha256: "cf6beeeb5db11fd4cd1bc6fddef4c0bbac71b219cc117a0c8f4cd2691e4a9ab9",
            },
            Case {
                name: "repeat_zero_bend",
                points: &[[0, 0], [0, 0], [0x4040_0000, 0]],
                times: &[0, 1, 2],
                size: 0x4080_0000,
                curve: true,
                distance: 5,
                offset: 0x4020_0000,
                palette: RB,
                records: 4,
                sha256: "0daaed87ea54b096d0b9db520bebf789d78073e195dfad87a89ba1a129be5ef8",
            },
            Case {
                name: "subspacing_point1_n1",
                points: &[[0, 0], [0x3dcccccd, 0], [0x3f00_0000, 0]],
                times: &[0, 1, 2],
                size: 0x3ecccccd,
                curve: true,
                distance: 4,
                offset: 0x3e80_0000,
                palette: &[0xff00_ff00],
                records: 1,
                sha256: "bc3339b2df5afe8cf1212227c060f4682efafddf76da4ac3ad0ee43396612ed9",
            },
            Case {
                name: "subspacing_point5_n3_line",
                points: &[[0, 0], [0x3f00_0000, 0], [0x3f80_0000, 0x3f80_0000]],
                times: &[0, 0, 1],
                size: 0x3f00_0000,
                curve: false,
                distance: 1,
                offset: 0,
                palette: RGB,
                records: 2,
                sha256: "211d4175cd5c52f510fb97bb2df11b4d87d16863bded5dea400536fc0d9eaf22",
            },
            Case {
                name: "sharp_curve_n7",
                points: &[
                    [0, 0],
                    [0x3f00_0000, 0],
                    [0x3f00_0000, 0x3f00_0000],
                    [0, 0x3f00_0000],
                    [0x3e80_0000, 0x3e80_0000],
                    [0x3f80_0000, 0x3f80_0000],
                ],
                times: &[0, 0, 1, 1, 2, 1000],
                size: 0x4080_0000,
                curve: true,
                distance: 5,
                offset: 0x409f_f7cf,
                palette: SEVEN,
                records: 3,
                sha256: "dcabcc277fdf4130ded08eef5d49316ac885ebca1b2105309d0651b9e6182540",
            },
            Case {
                name: "sharp_line_n3",
                points: &[
                    [0, 0],
                    [0x3f00_0000, 0],
                    [0x3f00_0000, 0x3f00_0000],
                    [0, 0x3f00_0000],
                    [0x3e80_0000, 0x3e80_0000],
                    [0x3f80_0000, 0x3f80_0000],
                ],
                times: &[0, 1, 2, 3, 4, 5],
                size: 0x4080_0000,
                curve: false,
                distance: 4,
                offset: 0x3e80_0000,
                palette: RGB,
                records: 3,
                sha256: "7115c93058c5fafc6e501b99670b743151ad0e3b884da03c2c63727821862b5a",
            },
            Case {
                name: "zero_time_curve",
                points: &[[0, 0], [0x3f80_0000, 0], [0x3f80_0000, 0x3f80_0000]],
                times: &[0, 0, 0],
                size: 0x4080_0000,
                curve: true,
                distance: 5,
                offset: 0x3e80_0000,
                palette: RB,
                records: 2,
                sha256: "033c7c94f54f37f6325ffc21b654fc4acbf7022e99c09d0b329d5af1ea3bd346",
            },
            Case {
                name: "large_time_n7",
                points: &[
                    [0, 0],
                    [0x4100_0000, 0],
                    [0x4180_0000, 0x4040_0000],
                    [0x41c0_0000, 0x4040_0000],
                ],
                times: &[0, 1_000_000, 2_000_000, 3_000_000],
                size: 0x4080_0000,
                curve: false,
                distance: 5,
                offset: 0x4020_0000,
                palette: SEVEN,
                records: 25,
                sha256: "558017abf6afb0d8d41dd2362188656564e06c984543c60036ae4ef444eb025c",
            },
            Case {
                name: "repeated_bend_d1",
                points: &[
                    [0, 0],
                    [0x3f00_0000, 0],
                    [0x3f00_0000, 0],
                    [0x3f00_0000, 0x3f00_0000],
                    [0, 0x3f00_0000],
                    [0x3f80_0000, 0x3f80_0000],
                ],
                times: &[0, 1, 2, 3, 4, 5],
                size: 0x4080_0000,
                curve: true,
                distance: 1,
                offset: 0x3dcccccd,
                palette: RB,
                records: 3,
                sha256: "0e4089b295954014608d0ea528ec6bfe9acd0f4e39049c98823f94ce97f2e533",
            },
            Case {
                name: "period_boundary_n3",
                points: &[
                    [0, 0],
                    [0x4100_0000, 0],
                    [0x4180_0000, 0x4040_0000],
                    [0x41c0_0000, 0x4040_0000],
                ],
                times: &[0, 10, 20, 30],
                size: 0x4080_0000,
                curve: true,
                distance: 5,
                offset: 0x40a0_0000,
                palette: RGB,
                records: 25,
                sha256: "ade65740ce645e5368de44cf982d03329d759bcaffe3272457dfc3a4c9aac47c",
            },
            Case {
                name: "small_negative_phase",
                points: &[[0, 0], [0x3f00_0000, 0]],
                times: &[0, 1],
                size: 0x4080_0000,
                curve: true,
                distance: 5,
                offset: 0xbe80_0000,
                palette: RB,
                records: 1,
                sha256: "f7c01ed96ce0eaeb15d8ea8378c85d477c262a3c88b808e8456664929145023f",
            },
            Case {
                name: "empty_palette_d0",
                points: &[[0, 0], [0x4100_0000, 0], [0x4180_0000, 0x4040_0000]],
                times: &[0, 1, 2],
                size: 0x4080_0000,
                curve: false,
                distance: 0,
                offset: 0x3e80_0000,
                palette: &[],
                records: 17,
                sha256: "bc25e1a3170d73f1d17c07674f4af721a56de1b083c2ea852179b515c033c06e",
            },
        ];
        fn digest(bytes: &[u8]) -> String {
            use sha2::{Digest, Sha256};
            Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect()
        }
        let mut total = 0;
        for case in CASES {
            assert_eq!(
                case.points.len(),
                case.times.len(),
                "{} source lengths",
                case.name
            );
            let points: Vec<P> = case
                .points
                .iter()
                .map(|[x, y]| P {
                    x: f32::from_bits(*x),
                    y: f32::from_bits(*y),
                })
                .collect();
            let tools = vec![2; points.len()];
            let pressures = vec![0.5; points.len()];
            let output = redraw(Input {
                points: &points,
                times: case.times,
                tools: &tools,
                pressures: &pressures,
                rgb: [0; 3],
                rainbow: Some(Rainbow {
                    distance: case.distance,
                    offset: f32::from_bits(case.offset),
                    palette_argb: case.palette,
                }),
                size: f32::from_bits(case.size),
                curve_enabled: case.curve,
                is_shape: false,
                runtime: Runtime {
                    inverse_scale: [1.0, 1.0],
                    spacing: 1.0,
                    tolerance: 0.0,
                    tool_threshold: 20.0,
                    resolution_min: 1080,
                    initial_alternation: false,
                    initial_time: case.times[0],
                },
            })
            .unwrap_or_else(|| panic!("{} native input rejected", case.name));
            assert_eq!(
                output.vertices.len(),
                case.records,
                "{} record count",
                case.name
            );
            let bytes: Vec<u8> = output
                .vertices
                .iter()
                .flat_map(|record| record.iter().flat_map(|value| value.to_le_bytes()))
                .collect();
            assert_eq!(
                digest(&bytes),
                case.sha256,
                "{} full Vector9<f32> stream",
                case.name
            );
            total += output.vertices.len();
        }
        assert_eq!(CASES.len(), 12);
        assert_eq!(total, 87);
    }
}
