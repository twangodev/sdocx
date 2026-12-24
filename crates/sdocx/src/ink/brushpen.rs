//! BrushPen GLV10 motion sampling and RTV1 instance packing.

mod page;
#[cfg(any(feature = "render", all(test, feature = "serde")))]
pub(crate) mod paint;
#[cfg(test)]
pub(crate) use page::tests::brush as test_page_stroke;
pub(crate) use page::{PagePlan, plan_page};

use super::path::{Cubic, P, Quad};

const GL_VERSION: u32 = 10;
const MAX_SAMPLES: usize = 1_000_000;
const TEXTURE_OPACITY_SCALE: f64 = 0.001;
const GLV10_PRESSURE_SCALE: f32 = 1.666_666_6;
const GLV10_PRESSURE_MIN: f32 = 0.01;
const GLV10_MOTION_DISTANCE_SCALE: f32 = 10_000.0;
const GLV10_MOTION_SCALAR_DELTA_MAX: f32 = 5.0;
const GLV10_FIRST_TIME_FALLBACK_SCALE: f32 = 1.23;
const GLV10_FIRST_TIME_FALLBACK_NUMERATOR: f32 = 50_000.0;
const GLV10_RADIUS_BIAS: f64 = 0.34;
const GLV10_RADIUS_SCALE: f64 = 0.769_999_980_926_513_7;
const GLV10_RADIUS_STATE_SMOOTHING: f32 = 0.6;
const GLV10_RADIUS_STATE_PRIOR_WEIGHT: f32 = f32::from_bits(0x3ecc_cccc);
const GLV10_OPACITY_TARGET_SMOOTHING: f32 = 0.6;
const GLV10_OPACITY_PRIOR_WEIGHT: f32 = f32::from_bits(0x3ecc_cccc);
const GLV10_RADIUS_STATE_FLOOR: f32 = 2.0;
const GLV10_END_PEN_ALPHA_DISTANCE_SCALE: f32 = 60.0;
const GLV10_PATH_PARAMETER_SCALE: f32 = f32::from_bits(0x3800_00fd);

/// Settings traced from this fixture's fresh BrushPen constructor. The saved
/// cases do not call the size setter, so these defaults are deliberately kept
/// as an explicit profile instead of treating GLV10 as sufficient admission.
#[derive(Clone, Copy, PartialEq)]
struct Glv10RuntimeProfile {
    runtime_size: f32,
    pressure_scale: f32,
    pressure_min: f32,
    radius_bias: f64,
    radius_scale: f64,
    radius_state_smoothing: f32,
    radius_state_prior_weight: f32,
    radius_state_floor: f32,
    initial_motion_width: f32,
    first_draw_width: f32,
    steady_draw_width: f32,
    fixed_width_enabled: bool,
    fixed_width: f32,
    constructor_pen_angle: f32,
    constructor_pen_tilt: f32,
    neutral_tilt_min: f32,
    constructor_opacity: f32,
    motion_distance_threshold: f32,
    motion_alternation_threshold: f32,
    allow_empty_curved_paths: bool,
    /// Native per-pen limits updated by the Drawing screen-resolution setter.
    /// GLV10 scales drawLine speed by 1440 / min(limit0, limit1).
    motion_settings_limits: [i32; 2],
}

const SAVED_GLV10_CONSTRUCTOR_PROFILE: Glv10RuntimeProfile = Glv10RuntimeProfile {
    runtime_size: 3.144,
    pressure_scale: GLV10_PRESSURE_SCALE,
    pressure_min: GLV10_PRESSURE_MIN,
    radius_bias: GLV10_RADIUS_BIAS,
    radius_scale: GLV10_RADIUS_SCALE,
    radius_state_smoothing: GLV10_RADIUS_STATE_SMOOTHING,
    radius_state_prior_weight: GLV10_RADIUS_STATE_PRIOR_WEIGHT,
    radius_state_floor: GLV10_RADIUS_STATE_FLOOR,
    initial_motion_width: 0.77,
    first_draw_width: 0.88,
    steady_draw_width: 1.0,
    fixed_width_enabled: false,
    fixed_width: 0.0,
    constructor_pen_angle: -0.05,
    constructor_pen_tilt: 0.68,
    neutral_tilt_min: 0.0001,
    constructor_opacity: 255.0,
    motion_distance_threshold: 2.6,
    motion_alternation_threshold: 10.4,
    allow_empty_curved_paths: false,
    motion_settings_limits: [1440, 2560],
};

#[derive(Clone, Copy)]
pub(super) enum EndPath<'a> {
    Line {
        from: P,
        to: P,
        native_normalize: bool,
    },
    Quad(&'a Quad),
    Cubic(&'a Cubic),
}

impl EndPath<'_> {
    fn length(&self) -> f32 {
        match self {
            Self::Line { from, to, .. } => to.sub(*from).len(),
            Self::Quad(path) => path.length,
            Self::Cubic(path) => path.length,
        }
    }

    fn at(&self, distance: f32) -> P {
        match self {
            Self::Line { from, to, .. } => {
                let length = to.sub(*from).len();
                if length == 0.0 {
                    *to
                } else {
                    // SmPath stores line endpoints as 15-bit path parameters.
                    // getPosTan obtains t through helper_distanceToSegment's
                    // separate f32 multiply/divide/add sequence, then uses a
                    // fused vector FMLA for the point itself.
                    let t1 = 32767.0_f32 * GLV10_PATH_PARAMETER_SCALE;
                    let scaled = distance * t1;
                    let divided = scaled / length;
                    let t = 0.0_f32 + divided;
                    P {
                        x: (to.x - from.x).mul_add(t, from.x),
                        y: (to.y - from.y).mul_add(t, from.y),
                    }
                }
            }
            Self::Quad(path) => path.at(distance),
            Self::Cubic(path) => path.at(distance),
        }
    }

    fn normalized_tangent(&self, distance: f32) -> P {
        match self {
            Self::Line {
                from,
                to,
                native_normalize,
            } => {
                let delta = to.sub(*from);
                let length = delta.len();
                if length == 0.0 {
                    P::default()
                } else {
                    if *native_normalize {
                        let inverse = 1.0_f32 / length;
                        P {
                            x: delta.x * inverse,
                            y: delta.y * inverse,
                        }
                    } else {
                        P {
                            x: delta.x / length,
                            y: delta.y / length,
                        }
                    }
                }
            }
            Self::Quad(path) => path.normalized_tangent(distance),
            Self::Cubic(path) => path.normalized_tangent(distance),
        }
    }
}

enum DrawLinePath {
    Line { from: P, to: P },
    Quad(Quad),
}

impl DrawLinePath {
    fn as_end_path(&self, native_normalize: bool) -> EndPath<'_> {
        match self {
            Self::Line { from, to } => EndPath::Line {
                from: *from,
                to: *to,
                native_normalize,
            },
            Self::Quad(path) => EndPath::Quad(path),
        }
    }

    fn length(&self) -> f32 {
        self.as_end_path(false).length()
    }
}

struct AdmittedMotionTransition {
    event_index: usize,
    accepted_current: P,
    speed: f32,
    smoothed_speed: f32,
    path: DrawLinePath,
}

struct AdmittedMotionReplay {
    transitions: Vec<AdmittedMotionTransition>,
    terminal_flag226: u8,
    fallback_time_counter: f32,
}

/// Apply drawLine's movement gate to source history transitions. The native
/// first comparison at 0x5c374..380 rejects only a short move after the first
/// accepted path has established +225/+227 state. The second comparison at
/// 0x5c398..3e0 has its own +226 toggle. Accepted paths update the stored
/// endpoint. A gate rejection returns before the captured point/time/speed
/// state writes, so the next candidate is measured from the last admission.
fn admitted_motion_transitions(
    profile: Glv10RuntimeProfile,
    points: &[P],
    times: &[i64],
    tool_type: i32,
    curve_enabled: bool,
) -> Option<AdmittedMotionReplay> {
    if points.len() < 3 || times.len() != points.len() {
        return None;
    }
    let mut accepted_previous = *points.first()?;
    let mut accepted_current = accepted_previous;
    let mut accepted_index = 0;
    let mut prior_speed = 0.0_f32;
    let mut has_accepted_path = false;
    let (mut flag225, mut flag226, mut flag227) = (1_u8, 0_u8, 0_u8);
    let mut admitted = Vec::with_capacity(points.len() - 2);
    let threshold336 = if matches!(tool_type, 1 | 3) {
        50.0
    } else {
        profile.motion_alternation_threshold
    };
    let mut fallback_time_counter = 1.0_f32;
    for event_index in 1..points.len() - 1 {
        let current = points[event_index];
        let delta = current.sub(accepted_current);
        let distance = delta.len();
        let first_path = flag225 != 0;
        // AArch64 FCMP/CCMP chain: unordered does not trigger this rejection.
        let first_gate_reject =
            distance < profile.motion_distance_threshold && flag225 == 0 && flag227 != 0;
        if first_gate_reject {
            continue;
        }

        // The captured fresh constructor derives +336 from the same scaled
        // size profile as +44. Keep a distinct field because the native paths
        // compare these offsets independently.
        if distance < threshold336 {
            let old = flag226;
            flag226 ^= 1;
            if old != 0 {
                continue;
            }
        } else {
            flag226 = 1;
        }

        let path = if !curve_enabled {
            DrawLinePath::Line {
                from: accepted_current,
                to: current,
            }
        } else if has_accepted_path {
            DrawLinePath::Quad(Quad::new(
                accepted_previous.mid(accepted_current),
                accepted_current,
                accepted_current.mid(current),
            ))
        } else {
            DrawLinePath::Quad(Quad::new(
                accepted_current,
                accepted_current,
                accepted_current.mid(current),
            ))
        };
        let previous_time = times[accepted_index];
        let current_time = times[event_index];
        let elapsed_us = if previous_time != 0 && current_time > previous_time {
            current_time.checked_sub(previous_time)? as f32 * 1000.0_f32
        } else {
            fallback_time_counter *= GLV10_FIRST_TIME_FALLBACK_SCALE;
            (GLV10_FIRST_TIME_FALLBACK_NUMERATOR / fallback_time_counter).trunc()
        };
        let (speed, smoothed_speed) =
            motion_line_scalar_us(profile, accepted_current, current, prior_speed, elapsed_us)?;
        admitted.push(AdmittedMotionTransition {
            event_index,
            accepted_current,
            speed,
            smoothed_speed,
            path,
        });
        accepted_previous = accepted_current;
        accepted_current = current;
        accepted_index = event_index;
        prior_speed = speed;
        has_accepted_path = true;
        // The first admitted drawPattern clears the toggle field after its
        // initial seed; later accepted lines retain the gate's toggle result.
        flag225 = 0;
        if first_path {
            flag226 = 0;
        }
        if !profile.allow_empty_curved_paths || admitted.last()?.path.length() > 0.0 {
            flag227 = 1;
        }
    }
    Some(AdmittedMotionReplay {
        transitions: admitted,
        terminal_flag226: flag226,
        fallback_time_counter,
    })
}

/// RedrawPen's MotionEvent pressure choice before it calls GLV10::drawLine.
/// The native stylus/eraser tool types (1 and 3) keep the initialized 0.5
/// pressure; other tool types read the historical pressure and cap only its
/// upper bound at 1. NaN also retains 0.5 through the native unordered branch.
fn motion_pressure(tool_type: i32, historical_pressure: f32) -> f32 {
    if matches!(tool_type, 1 | 3) || historical_pressure.is_nan() {
        0.5
    } else if historical_pressure > 1.0 {
        1.0
    } else {
        historical_pressure
    }
}

/// Select and rotate the tilt state used by the captured GLV10 profiles. Tool
/// types 1 and 3 retain the drawable's initialized angle/magnitude; the other
/// profile uses its MotionEvent channels, with its observed neutral magnitude
/// of 1e-4. The signed x and positive y match the native `sincosf`/multiply
/// sequence before `drawPattern`; wider channel-transfer cases remain open.
fn motion_tilt(
    profile: Glv10RuntimeProfile,
    tool_type: i32,
    orientation: f32,
    tilt: f32,
) -> Option<[f32; 2]> {
    let (angle, magnitude) = if matches!(tool_type, 1 | 3) {
        (profile.constructor_pen_angle, profile.constructor_pen_tilt)
    } else {
        (orientation, tilt.max(profile.neutral_tilt_min))
    };
    if !angle.is_finite() || !magnitude.is_finite() {
        return None;
    }
    let (sin, cos) = angle.sin_cos();
    Some([-sin * magnitude, cos * magnitude])
}

fn motion_line_scalar_us(
    profile: Glv10RuntimeProfile,
    previous: P,
    current: P,
    previous_scalar: f32,
    delta_time_us: f32,
) -> Option<(f32, f32)> {
    if ![
        previous.x,
        previous.y,
        current.x,
        current.y,
        previous_scalar,
        delta_time_us,
    ]
    .into_iter()
    .all(f32::is_finite)
        || delta_time_us <= 0.0
    {
        return None;
    }
    let dx = current.x - previous.x;
    let dy = current.y - previous.y;
    let distance = dx.mul_add(dx, dy * dy).sqrt();
    // GLV10 drawLine order at ELF 0x5c434..0x5c468: distance * 10000,
    // divide by elapsed microseconds, multiply by 0.5, then multiply by
    // 1440 / min(the two native settings limits). The Drawing caller updates
    // these limits from screen resolution; a fresh constructor retains 1440,
    // 2560. Keep the division and final multiply separate for f32 parity.
    let rate = (distance * GLV10_MOTION_DISTANCE_SCALE) / delta_time_us;
    let half_rate = rate * 0.5;
    let minimum_limit = profile.motion_settings_limits[0].min(profile.motion_settings_limits[1]);
    let normalization = if minimum_limit == 0 {
        1.0
    } else {
        1440.0_f32 / minimum_limit as f32
    };
    let mut next = half_rate * normalization;
    let change = next - previous_scalar;
    if change > GLV10_MOTION_SCALAR_DELTA_MAX {
        next = previous_scalar + GLV10_MOTION_SCALAR_DELTA_MAX;
    } else if change < -GLV10_MOTION_SCALAR_DELTA_MAX {
        next = previous_scalar - GLV10_MOTION_SCALAR_DELTA_MAX;
    }
    Some((next, (previous_scalar + next) * 0.5))
}

/// Source-side endpoint state selected by RedrawPen's history loop and
/// endPen's current-event read. For these captured profiles, drawLine has
/// consumed events through `points[len - 2]`; endPen compares that stored
/// point with the current event at `points[len - 1]`.
#[derive(Clone, Copy)]
#[cfg_attr(not(test), allow(dead_code))]
struct MotionEndState {
    previous: P,
    current: P,
    elapsed_ms: f32,
    prior_speed: f32,
    terminal_scalar: f32,
}

/// EndPen starts from the last admitted drawLine endpoint/time, computes its
/// terminal scalar without drawLine's five-unit clamp, averages with the
/// stored drawLine speed, and multiplies by three for pen tools. Fixture times
/// are milliseconds; native converts their difference to microseconds.
#[cfg(test)]
fn motion_end_state(
    profile: Glv10RuntimeProfile,
    points: &[P],
    times: &[i64],
    tool_type: i32,
    curve_enabled: bool,
) -> Option<MotionEndState> {
    if !matches!(tool_type, 1 | 3) || points.len() < 3 || times.len() != points.len() {
        return None;
    }
    let history = admitted_motion_transitions(profile, points, times, tool_type, curve_enabled)?;
    motion_end_state_from_replay(points, times, &history)
}

fn motion_end_state_from_replay(
    points: &[P],
    times: &[i64],
    history: &AdmittedMotionReplay,
) -> Option<MotionEndState> {
    let accepted = history.transitions.last()?;
    let prior = accepted.speed;
    let last = points.len() - 1;
    let previous = accepted.event_index;
    let elapsed = times[last].checked_sub(times[previous])? as f32;
    let delta_us = if times[previous] != 0 && times[last] > times[previous] {
        elapsed * 1000.0_f32
    } else {
        let counter = history.fallback_time_counter * GLV10_FIRST_TIME_FALLBACK_SCALE;
        (GLV10_FIRST_TIME_FALLBACK_NUMERATOR / counter).trunc()
    };
    if !delta_us.is_finite() || delta_us <= 0.0 {
        return None;
    }
    let delta = points[last].sub(points[previous]);
    let distance = delta.len();
    let raw_terminal_speed = (distance * GLV10_MOTION_DISTANCE_SCALE) / delta_us * 0.5_f32;
    let smoothed = (prior + raw_terminal_speed) * 0.5_f32;
    Some(MotionEndState {
        previous: points[previous],
        current: points[last],
        elapsed_ms: elapsed,
        prior_speed: prior,
        terminal_scalar: smoothed * 3.0,
    })
}

/// Recover the first GLV10 pattern spacing from a traced drawLine path and the
/// drawable's captured style constants. Native computes its style field as
/// `(2/(3*(1+expf((half_length-50)/30))) + .34) *
/// clamp(pressure*1.6666666, .01, 1) * .77`; makeDrawPoint seeds its spacing
/// radius with half that field.
fn motion_radius_seed(
    profile: Glv10RuntimeProfile,
    half_length_scalar: f32,
    pressure: f32,
) -> Option<f32> {
    if !pressure.is_finite()
        || !half_length_scalar.is_finite()
        || !profile.runtime_size.is_finite()
        || profile.runtime_size <= 0.0
    {
        return None;
    }
    let exponent = (half_length_scalar - 50.0) / 30.0;
    let exp = exponent.exp();
    let logistic = 2.0 / ((exp + 1.0) * 3.0);
    let pressure_scale = (pressure * profile.pressure_scale)
        .max(profile.pressure_min)
        .min(1.0);
    let style_field = (f64::from(logistic) + profile.radius_bias)
        * f64::from(pressure_scale)
        * profile.radius_scale;
    Some((style_field as f32) * 0.5)
}

/// GLV10::makeDrawPoint's persistent drawable+256 radius update. The native
/// code computes a logistic scalar in double, scales it by the per-event
/// interpolation `u` and drawable width factor, then blends 60% of that
/// size-scaled candidate with 40% of the previous radius and floors at 2.
fn update_motion_radius_state(
    profile: Glv10RuntimeProfile,
    prior_radius: f32,
    interpolation: f32,
    speed: f32,
    width_factor: f32,
) -> Option<f32> {
    if ![
        prior_radius,
        interpolation,
        speed,
        width_factor,
        profile.runtime_size,
        profile.radius_state_smoothing,
        profile.radius_state_prior_weight,
        profile.radius_state_floor,
    ]
    .into_iter()
    .all(f32::is_finite)
        || prior_radius < 0.0
        || interpolation < 0.0
        || width_factor < 0.0
        || profile.runtime_size <= 0.0
    {
        return None;
    }
    // Match the native instruction widths/order: expf and the logistic are
    // float32, then the bias/interpolation/width multiply is float64, and the
    // size scale, prior contribution and final FMA return to float32.
    let exponent = (speed - 50.0_f32) / 30.0_f32;
    let exp = exponent.exp();
    let denominator = (exp + 1.0_f32) * 3.0_f32;
    let logistic = 2.0_f32 / denominator;
    let q = ((f64::from(logistic) + profile.radius_bias)
        * f64::from(interpolation)
        * f64::from(width_factor)) as f32;
    let scaled = profile.runtime_size * q;
    let candidate = blend_motion_radius(prior_radius, scaled, profile);
    Some(if candidate < profile.radius_state_floor {
        profile.radius_state_floor
    } else {
        candidate
    })
}

/// Blend the input radius with the independent native `.4` prior weight.
fn blend_motion_radius(
    prior_radius: f32,
    scaled_candidate: f32,
    profile: Glv10RuntimeProfile,
) -> f32 {
    let prior_contribution = prior_radius * profile.radius_state_prior_weight;
    scaled_candidate.mul_add(profile.radius_state_smoothing, prior_contribution)
}

/// GLV10 makeDrawPoint's persistent integer opacity target. This follows the
/// native float32 exp/logistic, f32 quotient and clamp, then the exact
/// multiply-add and integer truncations observed in the pinned routine.
fn motion_opacity_target(
    speed: f32,
    interpolation: f32,
    width_factor: f32,
    prior_opacity: i32,
) -> Option<i32> {
    if ![speed, interpolation, width_factor]
        .into_iter()
        .all(f32::is_finite)
        || interpolation < 0.0
        || width_factor <= 0.0
    {
        return None;
    }
    let exp = ((speed - 50.0_f32) / 30.0_f32).exp();
    let logistic = 2.0_f32 / ((exp + 1.0_f32) * 3.0_f32);
    let q = ((f64::from(logistic) + GLV10_RADIUS_BIAS)
        * f64::from(interpolation)
        * f64::from(width_factor)) as f32;
    if !q.is_finite() || q <= 0.0 {
        return None;
    }
    let ratio = (speed / q).clamp(15.0, 80.0);
    let opacity_scale = 1.0_f32 - ((ratio - 15.0_f32) / 65.0_f32);
    let target = opacity_scale.mul_add(190.0_f32, 65.0_f32).trunc() as i32;
    let prior = prior_opacity as f32 * GLV10_OPACITY_PRIOR_WEIGHT;
    Some(
        (target as f32)
            .mul_add(GLV10_OPACITY_TARGET_SMOOTHING, prior)
            .trunc() as i32,
    )
}

fn motion_radius_states_from_replay(
    profile: Glv10RuntimeProfile,
    pressures: &[f32],
    tool_type: i32,
    history: &AdmittedMotionReplay,
) -> Option<Vec<f32>> {
    let first = history.transitions.first()?;
    let initial_pressure = motion_pressure(tool_type, pressures[first.event_index]);
    let mut radius = motion_radius_seed(profile, first.smoothed_speed, initial_pressure)? * 2.0;
    let mut previous_width = profile.initial_motion_width;
    let mut states = Vec::with_capacity(history.transitions.len());
    for transition in &history.transitions {
        let pressure = motion_pressure(tool_type, pressures[transition.event_index]);
        let interpolation = (pressure * profile.pressure_scale)
            .max(profile.pressure_min)
            .min(1.0);
        // drawLine stores .77 at 0x5c4e0, then compares the prior width to
        // that constructor constant and selects .88 or 1.0 at 0x5c63c.
        let width = if previous_width.to_bits() == profile.initial_motion_width.to_bits() {
            profile.first_draw_width
        } else {
            profile.steady_draw_width
        };
        radius = update_motion_radius_state(
            profile,
            radius,
            interpolation,
            transition.smoothed_speed,
            width,
        )?;
        previous_width = width;
        states.push(radius);
    }
    Some(states)
}

/// Native makeEndPenPoint's target before its 0.5 multiplier. The runtime
/// style size and pressure are explicit because the saved fixture does not
/// exercise BrushPen's size setter.
fn motion_end_radius_target(
    profile: Glv10RuntimeProfile,
    half_length_scalar: f32,
    pressure: f32,
) -> Option<f32> {
    if ![half_length_scalar, profile.runtime_size, pressure]
        .into_iter()
        .all(f32::is_finite)
        || profile.runtime_size <= 0.0
        || pressure < 0.0
    {
        return None;
    }
    let exponent = ((half_length_scalar - 50.0) / 30.0).exp();
    let logistic = 2.0 / ((exponent + 1.0) * 3.0);
    let sized =
        (f64::from(logistic) + profile.radius_bias) * f64::from(profile.runtime_size * pressure);
    Some((sized as f32) * 0.5)
}

/// One explicit GLV10 sample as passed to `BrushPenStrokeDrawableRTV1::AddPoint`.
///
/// `vector` is `(x, y, radius, pattern_index)`. The remaining fields correspond
/// to the scalar opacity, tilt, direction, and trailing three-float argument
/// observed at the call boundary.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AddPointInput {
    pub(super) vector: [f32; 4],
    pub(super) opacity: f32,
    pub(super) tilt: [f32; 2],
    pub(super) direction: [f32; 2],
    pub(super) auxiliary: [f32; 3],
}

/// RTV1 instance-buffer item: eleven float32 values, matching its 44-byte
/// per-instance vertex attribute stride.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Instance {
    pub(super) values: [f32; 11],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Output {
    pub(super) instances: Vec<Instance>,
}

/// Reconstruct GLV10 stamp records for a saved BrushPen stroke under the
/// modeled serialized host profile. Native stream controls cover selected sizes,
/// screen dimensions, channel changes and curve states, not every accepted
/// combination. Screen dimensions are the native display context, independent of the output frame. The returned eleven-float
/// records require the caller's own texture and paint context; they are not a
/// portable device raster or a complete rendering of the stroke.
///
/// Returns `None` when the source or context is outside the reconstructed path.
pub fn sample_brushpen_glv10_host(
    stroke: &crate::Stroke,
    screen_width: i32,
    screen_height: i32,
) -> Option<Vec<[f32; 11]>> {
    sample_host(stroke, screen_width, screen_height, MAX_SAMPLES, |_, _| {})
}

fn sample_host(
    stroke: &crate::Stroke,
    screen_width: i32,
    screen_height: i32,
    max_records: usize,
    end_sample: impl FnMut(usize, usize),
) -> Option<Vec<[f32; 11]>> {
    if !(1..=16384).contains(&screen_width) || !(1..=16384).contains(&screen_height) {
        return None;
    }
    let rendering = stroke.rendering.as_ref()?;
    let properties = rendering.properties;
    let style = &rendering.style;
    if rendering.pen_name.as_deref() != Some("com.samsung.android.sdk.pen.pen.preload.BrushPen")
        || !matches!(
            rendering.advanced_settings.as_deref(),
            Some("" | "10;" | "11;")
        )
        || rendering.tool_type_raw != 2
        || !properties.stylus_channels
        || properties.replay_only
        || properties.eraser
        || properties.fixed_width
        || properties.top_layer_pen
        || properties.alpha_lock
        || properties.generated
        || properties.fixed_opacity
        || properties.rainbow_effect
        || properties.straighten
        || properties.reveal_mode
        || !matches!(style.size_level, None | Some(30))
        || !matches!(style.stroke_type_raw, None | Some(0))
    {
        return None;
    }
    let size = style.pen_size?;
    if size.to_bits() != stroke.pen_width.to_bits() || !size.is_finite() || size <= 0.0 {
        return None;
    }
    let count = stroke.points.len();
    if !(2..=MAX_SAMPLES).contains(&count)
        || stroke.timestamps.len() != count
        || stroke.pressures.len() != count
        || stroke.orientations.len() != count
        || stroke.tilts.len() != count
    {
        return None;
    }
    let points: Vec<_> = stroke
        .points
        .iter()
        .map(|p| P {
            x: p.x as f32,
            y: p.y as f32,
        })
        .collect();
    let pressures: Vec<_> = stroke.pressures.iter().map(|&v| v as f32).collect();
    let orientations: Vec<_> = stroke.orientations.iter().map(|&v| v as f32).collect();
    let tilts: Vec<_> = stroke.tilts.iter().map(|&v| v as f32).collect();
    let mut profile = SAVED_GLV10_CONSTRUCTOR_PROFILE;
    profile.motion_distance_threshold = f32::from_bits(0x3fcb_7b12);
    profile.motion_alternation_threshold = 2.6 * (screen_width.min(screen_height) as f32 / 360.0);
    profile.motion_settings_limits = [screen_width, screen_height];
    profile.allow_empty_curved_paths = true;
    let samples = sample_object_stroke_wrapper(
        GL_VERSION,
        profile,
        size,
        0.0,
        false,
        properties.compressed,
        false,
        &points,
        &stroke.timestamps,
        &pressures,
        &orientations,
        &tilts,
        2,
        max_records,
        end_sample,
    )?;
    Some(
        sampled_instances(GL_VERSION, &samples)?
            .instances
            .into_iter()
            .map(|v| v.values)
            .collect(),
    )
}

/// Native `makeDrawPoint` state after `drawLine` has built an SmPath.
///
/// The path, radius, opacity, and fixed-width endpoints are explicit native
/// state inputs assembled from the selected source profile before sampling.
#[derive(Clone, Copy)]
pub(super) struct DrawPointInput<'a> {
    pub(super) path: EndPath<'a>,
    pub(super) half_length: f32,
    pub(super) radius_start: f32,
    pub(super) radius_target: f32,
    pub(super) fixed_radius: Option<f32>,
    pub(super) opacity_start: i32,
    pub(super) opacity_target: i32,
    pub(super) tilt: [f32; 2],
    /// GLV10 drawPattern's tilt vector, scaled by max(current radius, 1) and
    /// applied after SmPath sampling.
    pub(super) point_offset: [f32; 2],
    /// Native drawable counter at makeDrawPoint entry. It persists across
    /// adjacent drawLine calls rather than restarting for each path.
    pub(super) pattern_start: usize,
}

/// Pack the numeric result of one native AddPoint call.
///
/// The output order is position/radius, opacity-encoded pattern index, tilt,
/// direction, then the three auxiliary values. The native shader consumes the
/// first eight values; the final three are retained in the instance buffer.
fn instance(input: AddPointInput) -> Option<Instance> {
    let [x, y, radius, pattern] = input.vector;
    if ![x, y, radius, pattern, input.opacity]
        .into_iter()
        .chain(input.tilt)
        .chain(input.direction)
        .chain(input.auxiliary)
        .all(f32::is_finite)
        || radius < 0.0
        || input.opacity < 0.0
    {
        return None;
    }

    // AddPoint widens the opacity and pattern index to double for this
    // multiply-add, then converts the packed texture/opacity value back to f32.
    let texture = (f64::from(pattern) + f64::from(input.opacity) * TEXTURE_OPACITY_SCALE) as f32;
    Some(Instance {
        values: [
            x,
            y,
            radius,
            texture,
            input.tilt[0],
            input.tilt[1],
            input.direction[0],
            input.direction[1],
            input.auxiliary[0],
            input.auxiliary[1],
            input.auxiliary[2],
        ],
    })
}

/// Convert explicit sampled GLV10 calls to native RTV1 instance records.
///
/// The GL version is an admission condition, not inferred from the tool label:
/// the fixture records the fresh BrushPen constructor selecting GLV10 and its
/// RTV1 drawable. Inputs beyond this captured GLV10 contract are rejected.
pub(super) fn sampled_instances(gl_version: u32, samples: &[AddPointInput]) -> Option<Output> {
    if gl_version != GL_VERSION || samples.len() > MAX_SAMPLES {
        return None;
    }
    let mut output = Output {
        instances: Vec::with_capacity(samples.len()),
    };
    for &sample in samples {
        output.instances.push(instance(sample)?);
    }
    Some(output)
}

fn sample_draw_point_bounded(
    gl_version: u32,
    input: DrawPointInput<'_>,
    capacity: usize,
) -> Option<Vec<AddPointInput>> {
    if gl_version != GL_VERSION
        || !input.half_length.is_finite()
        || input.half_length <= 0.0
        || !input.radius_start.is_finite()
        || input.radius_start <= 0.0
        || !input.radius_target.is_finite()
        || input.radius_target <= 0.0
        || input
            .fixed_radius
            .is_some_and(|radius| !radius.is_finite() || radius <= 0.0)
        || !input.tilt.into_iter().all(f32::is_finite)
        || !input.point_offset.into_iter().all(f32::is_finite)
    {
        return None;
    }

    let mut samples = Vec::new();
    let mut distance = 0.0_f32;
    let mut radius = input.radius_start;
    let mut opacity = input.opacity_start;
    let mut tangent = P::default();
    loop {
        if samples.len() >= capacity {
            return None;
        }
        let point = input.path.at(distance);
        if !matches!(input.path, EndPath::Line { from, to, native_normalize: true } if {
            let delta = to.sub(from);
            delta.dot(delta) <= 2.0_f32.powi(-24)
        }) {
            tangent = input.path.normalized_tangent(distance);
        }
        let offset_scale = radius.max(1.0);
        samples.push(AddPointInput {
            vector: [
                input.point_offset[0].mul_add(offset_scale, point.x),
                input.point_offset[1].mul_add(offset_scale, point.y),
                input.fixed_radius.unwrap_or(offset_scale),
                // drawPattern's multiply-high reduction wraps its counter at
                // seven before passing the texture index to AddPoint.
                ((input.pattern_start % 7 + samples.len() % 7) % 7) as f32,
            ],
            opacity: opacity as f32,
            tilt: input.tilt,
            direction: [tangent.x, tangent.y],
            auxiliary: [0.0; 3],
        });

        // AArch64 native evaluation: step = radius * .25; next = distance +
        // step; radius += ((target-radius)/(half_length-distance))*step.
        let step = radius * 0.25;
        let next_distance = distance + step;
        if next_distance + step >= input.half_length || next_distance <= distance {
            break;
        }
        let slope = (input.radius_target - radius) / (input.half_length - distance);
        radius = slope.mul_add(step, radius);
        let opacity_rate = (input.opacity_target - opacity) as f32 / (input.half_length - distance);
        opacity = opacity_rate.mul_add(step, opacity as f32).trunc() as i32;
        distance = next_distance;
    }
    Some(samples)
}

/// `makeEndPenPoint` has a distinct radius/alpha state machine from the
/// ordinary drawLine sampler. It uses a quarter-radius step, interpolates the
/// unscaled radius toward a style-derived target, then applies the native
/// distance alpha multiplier before the next drawPattern call.
#[allow(clippy::too_many_arguments)]
fn sample_end_pen_point_bounded(
    gl_version: u32,
    path: EndPath<'_>,
    radius_start: f32,
    radius_target: f32,
    tilt: [f32; 2],
    pattern_start: usize,
    capacity: usize,
) -> Option<Vec<AddPointInput>> {
    let length = path.length();
    if gl_version != GL_VERSION
        || !length.is_finite()
        || length <= 0.0
        || !radius_start.is_finite()
        || radius_start <= 0.0
        || !radius_target.is_finite()
        || radius_target <= 0.0
        || !tilt.into_iter().all(f32::is_finite)
    {
        return None;
    }

    let mut output = Vec::new();
    let mut distance = 0.0_f32;
    let mut radius = radius_start;
    let mut alpha = 1.0_f32;
    loop {
        if output.len() >= 200 || output.len() >= capacity {
            return None;
        }
        let point = path.at(distance);
        let tangent = path.normalized_tangent(distance);
        let effective_radius = radius * alpha;
        let stamp_radius = effective_radius.max(1.0);
        output.push(AddPointInput {
            vector: [
                tilt[0].mul_add(stamp_radius, point.x),
                tilt[1].mul_add(stamp_radius, point.y),
                stamp_radius,
                ((pattern_start % 7 + output.len() % 7) % 7) as f32,
            ],
            opacity: 255.0,
            tilt,
            direction: [tangent.x, tangent.y],
            auxiliary: [0.0; 3],
        });

        let step = radius * 0.25;
        let next_distance = distance + step;
        if next_distance <= distance {
            break;
        }
        let slope = (radius_target - radius) / (length - distance);
        let next_radius = slope.mul_add(step, radius);
        if next_distance + next_radius * 0.25 >= length {
            break;
        }

        // Native endPen scales each non-initial makeEnd stamp by this
        // quadratic distance alpha. The denominator is SmPath length * 60.
        let alpha_numerator = (next_distance - length) * next_distance;
        alpha = 1.0 - alpha_numerator / (length * GLV10_END_PEN_ALPHA_DISTANCE_SCALE);
        radius = next_radius;
        distance = next_distance;
    }
    Some(output)
}

#[allow(clippy::too_many_arguments)]
fn sample_motion_end_segment_bounded(
    gl_version: u32,
    points: &[P],
    last_draw_previous: P,
    last_draw_current: P,
    cubic: bool,
    tool_type: i32,
    radius_start: f32,
    radius_target: f32,
    tilt: [f32; 2],
    pattern_start: usize,
    capacity: usize,
) -> Option<Vec<AddPointInput>> {
    if points.len() < 3 {
        return None;
    }
    let n = points.len();
    let terminal = points[n - 1];
    if cubic {
        let start = last_draw_previous.mid(last_draw_current);
        let next_midpoint = last_draw_current.mid(terminal);
        let path = Cubic::new([start, last_draw_current, next_midpoint, terminal]);
        sample_end_pen_point_bounded(
            gl_version,
            EndPath::Cubic(&path),
            radius_start,
            radius_target,
            tilt,
            pattern_start,
            capacity,
        )
    } else if matches!(tool_type, 1 | 3) {
        let start = last_draw_previous.mid(last_draw_current);
        let path = Quad::new(start, last_draw_current, terminal);
        sample_end_pen_point_bounded(
            gl_version,
            EndPath::Quad(&path),
            radius_start,
            radius_target,
            tilt,
            pattern_start,
            capacity,
        )
    } else {
        None
    }
}

/// Reconstruct every GLV10 drawPattern stamp generated by one MotionEvent
/// sequence for the captured fresh-constructor profile. Source event arrays
/// drive the history loop, persistent radius, and optional terminal endPen;
/// the native constructor profile supplies the captured default style state.
// This mirrors the native redraw inputs rather than hiding source channels in
// an aggregate whose field order would be less obvious at this boundary.
#[allow(clippy::too_many_arguments)]
fn sample_motion_events(
    gl_version: u32,
    profile: Glv10RuntimeProfile,
    points: &[P],
    times: &[i64],
    pressures: &[f32],
    orientations: &[f32],
    tilts: &[f32],
    tool_type: i32,
    curve_enabled: bool,
    // The pinned BrushPen morphable vtable resolves slots 8/9 to native
    // no-op implementations (setter returns 1, getter returns 0). The saved
    // wrapper oracle checks those virtual targets and compares a true
    // ObjectStroke flag against its false baseline byte-for-byte; keep the
    // source input explicit without inventing an opacity transition here.
    _fixed_opacity_enabled: bool,
    max_records: usize,
    mut end_sample: impl FnMut(usize, usize),
) -> Option<Vec<AddPointInput>> {
    if gl_version != GL_VERSION
        || points.len() != times.len()
        || points.len() != pressures.len()
        || points.len() != orientations.len()
        || points.len() != tilts.len()
    {
        return None;
    }
    let replay = admitted_motion_transitions(profile, points, times, tool_type, curve_enabled)?;
    let history = &replay.transitions;
    let radius_states = motion_radius_states_from_replay(profile, pressures, tool_type, &replay)?;
    if history.len() != radius_states.len() {
        return None;
    }

    let mut samples = Vec::new();
    let mut prior_opacity = profile.constructor_opacity as i32;
    let mut previous_width = profile.initial_motion_width;
    for (index, transition) in history.iter().enumerate() {
        let pressure = motion_pressure(tool_type, pressures[transition.event_index]);
        let interpolation = (pressure * profile.pressure_scale)
            .max(profile.pressure_min)
            .min(1.0);
        let width = if previous_width.to_bits() == profile.initial_motion_width.to_bits() {
            profile.first_draw_width
        } else {
            profile.steady_draw_width
        };
        let opacity_target = if profile.fixed_width_enabled {
            255
        } else {
            motion_opacity_target(
                transition.smoothed_speed,
                interpolation,
                width,
                prior_opacity,
            )?
        };
        let radius_start = if index == 0 {
            motion_radius_seed(profile, transition.smoothed_speed, pressure)?
        } else {
            radius_states[index - 1] * 0.5
        };
        let radius_target = radius_states[index] * 0.5;
        let tilt = motion_tilt(
            profile,
            tool_type,
            orientations[transition.event_index],
            tilts[transition.event_index],
        )?;
        if transition.path.length() == 0.0 {
            if !profile.allow_empty_curved_paths {
                return None;
            }
            prior_opacity = opacity_target;
            previous_width = width;
            continue;
        }
        let segment = sample_draw_point_bounded(
            gl_version,
            DrawPointInput {
                path: transition
                    .path
                    .as_end_path(profile.allow_empty_curved_paths),
                half_length: transition.path.length(),
                radius_start,
                radius_target,
                fixed_radius: profile
                    .fixed_width_enabled
                    .then_some(profile.fixed_width * 0.5),
                opacity_start: prior_opacity,
                opacity_target,
                tilt,
                point_offset: if profile.fixed_width_enabled {
                    [0.0; 2]
                } else {
                    tilt
                },
                pattern_start: samples.len(),
            },
            max_records.checked_sub(samples.len())?,
        )?;
        samples.extend(segment);
        end_sample(transition.event_index, samples.len());
        prior_opacity = opacity_target;
        previous_width = width;
    }

    if curve_enabled && matches!(tool_type, 1 | 3) {
        let end = motion_end_state_from_replay(points, times, &replay)?;
        let terminal_pressure = motion_pressure(tool_type, pressures[pressures.len() - 1]);
        let target = motion_end_radius_target(profile, end.terminal_scalar, terminal_pressure)?;
        let radius_start = radius_states.last().copied()? * 0.5;
        let tilt = motion_tilt(
            profile,
            tool_type,
            orientations[orientations.len() - 1],
            tilts[tilts.len() - 1],
        )?;
        let terminal = sample_motion_end_segment_bounded(
            gl_version,
            points,
            history.last()?.accepted_current,
            points[history.last()?.event_index],
            replay.terminal_flag226 != 0,
            tool_type,
            radius_start,
            target,
            tilt,
            samples.len(),
            max_records.checked_sub(samples.len())?,
        )?;
        samples.extend(terminal);
    }
    Some(samples)
}

/// Replay the ObjectStroke wrapper's source iteration. Its redraw loop calls
/// drawLine for every point after the initial row, then passes the last row to
/// endPen; in the captured tool-2 cases that call emits no stamps. A duplicate final
/// row therefore closes the history window without adding a synthetic line.
// Preserve the source wrapper's full constructor and MotionEvent contract.
#[allow(clippy::too_many_arguments)]
fn sample_object_stroke_wrapper(
    gl_version: u32,
    constructor_profile: Glv10RuntimeProfile,
    saved_size: f32,
    fixed_width: f32,
    fixed_width_enabled: bool,
    curve_enabled: bool,
    fixed_opacity_enabled: bool,
    points: &[P],
    times: &[i64],
    pressures: &[f32],
    orientations: &[f32],
    tilts: &[f32],
    tool_type: i32,
    max_records: usize,
    end_sample: impl FnMut(usize, usize),
) -> Option<Vec<AddPointInput>> {
    if points.len() < 2
        || points.len() != times.len()
        || points.len() != pressures.len()
        || points.len() != orientations.len()
        || points.len() != tilts.len()
        || !saved_size.is_finite()
        || saved_size <= 0.0
        || !fixed_width.is_finite()
        || fixed_width < 0.0
    {
        return None;
    }
    let mut profile = constructor_profile;
    profile.runtime_size = saved_size;
    profile.fixed_width_enabled = fixed_width_enabled;
    profile.fixed_width = fixed_width;
    let mut points = points.to_vec();
    let mut times = times.to_vec();
    let mut pressures = pressures.to_vec();
    let mut orientations = orientations.to_vec();
    let mut tilts = tilts.to_vec();
    points.push(*points.last()?);
    times.push(*times.last()?);
    pressures.push(*pressures.last()?);
    orientations.push(*orientations.last()?);
    tilts.push(*tilts.last()?);
    sample_motion_events(
        gl_version,
        profile,
        &points,
        &times,
        &pressures,
        &orientations,
        &tilts,
        tool_type,
        curve_enabled,
        fixed_opacity_enabled,
        max_records,
        end_sample,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ink::float_stream_sha256;

    fn native_geometry(stroke: &crate::Stroke, width: i32, height: i32) -> String {
        let records = sample_brushpen_glv10_host(stroke, width, height).unwrap();
        float_stream_sha256(records.into_iter().flatten())
    }

    pub(super) fn serialized_stroke(payload: &[u8]) -> crate::Stroke {
        let mut stroke =
            crate::decode::decode_stroke(payload, &crate::ParseLimits::default()).unwrap();
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.BrushPen".into());
        rendering.advanced_settings = Some("10;".into());
        stroke
    }

    const NATIVE_PAYLOAD: &[u8] =
        include_bytes!("../../tests/fixtures/native/ink_brush/brushpen-v10.bin");

    #[test]
    fn make_draw_point_uses_literal_prior_weight_in_fused_blend() {
        let profile = SAVED_GLV10_CONSTRUCTOR_PROFILE;
        let prior = 2.04_f32;
        let scaled = profile.runtime_size * 0.75_f32;
        let actual = blend_motion_radius(prior, scaled, profile);
        assert_eq!(prior.to_bits(), 0x4002_8f5c);
        assert_eq!(scaled.to_bits(), 0x4016_e979);
        assert_eq!(actual.to_bits(), 0x400e_c56d);

        let literal_decimal_weight = 0.4_f32;
        let wrong_prior = prior * literal_decimal_weight;
        let wrong = scaled.mul_add(profile.radius_state_smoothing, wrong_prior);
        assert_eq!(profile.radius_state_prior_weight.to_bits(), 0x3ecc_cccc);
        assert_eq!(literal_decimal_weight.to_bits(), 0x3ecc_cccd);
        assert_eq!(wrong.to_bits(), 0x400e_c56e);
        assert_ne!(actual.to_bits(), wrong.to_bits());
    }

    #[test]
    fn redraw_selects_tool_pressure_before_draw_line() {
        assert_eq!(motion_pressure(1, 0.45), 0.5);
        assert_eq!(motion_pressure(3, 0.65), 0.5);
        assert_eq!(motion_pressure(2, 0.5), 0.5);
        assert_eq!(motion_pressure(2, 1.5), 1.0);
        assert_eq!(motion_pressure(2, f32::NAN), 0.5);
        assert_eq!(motion_pressure(2, -0.25), -0.25);
    }

    #[test]
    fn redraw_selects_orientated_tilt_or_pen_defaults() {
        let profile = SAVED_GLV10_CONSTRUCTOR_PROFILE;
        let default_pen = motion_tilt(profile, 1, 0.15, 0.25).unwrap();
        let default_eraser = motion_tilt(profile, 3, -0.1, 0.35).unwrap();
        assert_eq!(
            default_pen.map(f32::to_bits),
            default_eraser.map(f32::to_bits)
        );
        let event_tilt = motion_tilt(profile, 2, 0.0, 0.0).unwrap();
        assert_eq!(
            event_tilt.map(f32::to_bits),
            [-0.0_f32, 0.0001_f32].map(f32::to_bits)
        );
        assert_eq!(
            default_pen.map(f32::to_bits),
            [0.033_985_835_f32, 0.679_150_16_f32].map(f32::to_bits)
        );
    }

    #[test]
    fn sampling_respects_explicit_remaining_budget() {
        let path = Quad::new(
            P { x: 0.0, y: 0.0 },
            P { x: 10.0, y: 0.0 },
            P { x: 20.0, y: 0.0 },
        );
        let make_input = |phase| DrawPointInput {
            path: EndPath::Quad(&path),
            half_length: path.length,
            radius_start: 2.0,
            radius_target: 2.0,
            fixed_radius: None,
            opacity_start: 255,
            opacity_target: 255,
            tilt: [0.0; 2],
            point_offset: [0.0; 2],
            pattern_start: phase,
        };
        let full =
            sample_draw_point_bounded(GL_VERSION, make_input(usize::MAX), MAX_SAMPLES).unwrap();
        assert!(sample_draw_point_bounded(GL_VERSION, make_input(usize::MAX), 0).is_none());
        assert!(
            sample_draw_point_bounded(GL_VERSION, make_input(usize::MAX), full.len() - 1).is_none()
        );
        assert_eq!(
            sample_draw_point_bounded(GL_VERSION, make_input(usize::MAX), full.len())
                .unwrap()
                .len(),
            full.len()
        );
        let end = || EndPath::Quad(&path);
        let full_end = sample_end_pen_point_bounded(
            GL_VERSION,
            end(),
            2.0,
            2.0,
            [0.0; 2],
            usize::MAX,
            MAX_SAMPLES,
        )
        .unwrap();
        assert!(
            sample_end_pen_point_bounded(GL_VERSION, end(), 2.0, 2.0, [0.0; 2], usize::MAX, 0)
                .is_none()
        );
        assert!(
            sample_end_pen_point_bounded(
                GL_VERSION,
                end(),
                2.0,
                2.0,
                [0.0; 2],
                usize::MAX,
                full_end.len() - 1
            )
            .is_none()
        );
        assert_eq!(
            sample_end_pen_point_bounded(
                GL_VERSION,
                end(),
                2.0,
                2.0,
                [0.0; 2],
                usize::MAX,
                full_end.len()
            )
            .unwrap()
            .len(),
            full_end.len()
        );
    }
    #[test]
    fn terminal_motion_uses_last_admitted_point_and_native_speed() {
        let points = [[2.0, 1.0], [5.0, 4.0], [8.0, 7.0], [13.0, 8.0]].map(|[x, y]| P { x, y });
        let state = motion_end_state(
            SAVED_GLV10_CONSTRUCTOR_PROFILE,
            &points,
            &[100, 112, 129, 150],
            1,
            true,
        )
        .unwrap();
        assert_eq!([state.previous.x, state.previous.y], [8.0, 7.0]);
        assert_eq!([state.current.x, state.current.y], [13.0, 8.0]);
        assert_eq!(state.elapsed_ms, 21.0);
        assert_eq!(state.prior_speed.to_bits(), 1.247_835_5_f32.to_bits());
        assert_eq!(state.terminal_scalar.to_bits(), 3.692_831_8_f32.to_bits());
    }

    #[test]
    fn native_instance_pack_preserves_all_words() {
        let small = f32::from_bits(0x38d1_b717);
        let call = AddPointInput {
            vector: [0., small, 1., 0.],
            opacity: 255.,
            tilt: [-0., small],
            direction: [0.; 2],
            auxiliary: [0.; 3],
        };
        let instance = sampled_instances(GL_VERSION, &[call]).unwrap().instances[0];
        assert_eq!(
            instance.values.map(f32::to_bits),
            [
                0,
                0x38d1_b717,
                0x3f80_0000,
                0x3e82_8f5c,
                0x8000_0000,
                0x38d1_b717,
                0,
                0,
                0,
                0,
                0
            ]
        );
        assert!(sampled_instances(9, &[call]).is_none());
        let mut bad = call;
        bad.vector[0] = f32::NAN;
        assert!(sampled_instances(GL_VERSION, &[bad]).is_none());
    }

    #[test]
    fn serialized_glv10_geometry_uses_native_screen_limits() {
        let stroke = serialized_stroke(NATIVE_PAYLOAD);
        for (width, height, expected) in [
            (
                1080,
                1920,
                "becc134bf38d9c9c3488d7d9163eee94d56a6ef94456e66c61248d0fce65888a",
            ),
            (
                1921,
                1081,
                "6369e9fe2985d548d7c361c7bfcff6ff24f4a085bb422d6efdd2599e09c317e1",
            ),
            (
                2560,
                1440,
                "1253886a4ece2fdabec06db5d49225657e0b5a822b2afc17c08d0b4faf42c2fa",
            ),
            (
                960,
                540,
                "ccc35a52fe1c912d461ad4f810bd78743e03ef612680c6c0e1184f89847c4798",
            ),
            (
                1001,
                777,
                "177ce3143c7779fbc91265eefebedf847109da5b417ef4029868ed71a9c82446",
            ),
            (
                777,
                1001,
                "177ce3143c7779fbc91265eefebedf847109da5b417ef4029868ed71a9c82446",
            ),
            (
                333,
                777,
                "1a3160435793db82598841428e90efbd26e75d4305a0c2fbb3f555156de509f5",
            ),
            (
                3840,
                2160,
                "eabc0028424da990c97e8a9ce24e0504d125ca6e332e6cf87c06e53882486c3d",
            ),
        ] {
            assert_eq!(
                native_geometry(&stroke, width, height),
                expected,
                "{width} × {height}"
            );
        }
    }

    #[test]
    fn serialized_glv10_geometry_observes_curve_state_and_size() {
        let mut stroke = serialized_stroke(NATIVE_PAYLOAD);
        stroke.rendering.as_mut().unwrap().properties.compressed = false;
        assert_eq!(
            native_geometry(&stroke, 1920, 1080),
            "c80a173e3db54c0bfc2a5f504dd6141f9ecbae9b18b41e2b77de7ecd0db0acd3"
        );
        stroke.rendering.as_mut().unwrap().properties.compressed = true;
        for (size, expected) in [
            (
                1.0,
                "6d0aebb3a2888f8c27255f261436af4afee4e653473ecaf846c9d2403aab86ba",
            ),
            (
                4.0,
                "8708b71e8cd410ab62ffff074cd5262042fae155a4f90af7409a1baafa8111e2",
            ),
            (
                16.0,
                "1cef980f83410519b116743105651c990e0d4645b1d796978a52be46b98f75b7",
            ),
        ] {
            stroke.pen_width = size;
            stroke.rendering.as_mut().unwrap().style.pen_size = Some(size);
            assert_eq!(
                native_geometry(&stroke, 1920, 1080),
                expected,
                "size {size}"
            );
        }
    }

    #[test]
    fn serialized_channel_changes_match_native_geometry() {
        let source = serialized_stroke(NATIVE_PAYLOAD);
        let mut stroke = source.clone();
        stroke.pressures[1] = 0.4;
        stroke.pressures[2] = 0.8;
        assert_eq!(
            native_geometry(&stroke, 1920, 1080),
            "8e6b568b58fb495c5e7c4a32430055cc62559bb334498b4676c74f718dd96e05"
        );
        let mut stroke = source.clone();
        stroke.tilts[1] = 0.2;
        stroke.tilts[2] = 0.8;
        assert_eq!(
            native_geometry(&stroke, 1920, 1080),
            "85b64f3c9c9a194fd5c62eb4007ad41e46ff921ecbe48b83773d2c364b951a57"
        );
        let mut stroke = source.clone();
        stroke.points[2] = stroke.points[0];
        assert_eq!(
            native_geometry(&stroke, 1920, 1080),
            "1a05581676c59ccd426767bb2f27b68a18fb9fab19748a3a00053d75b3404398"
        );
        let mut stroke = source.clone();
        let repeated = stroke.points[49];
        stroke.points[50..62].fill(repeated);
        assert_eq!(
            native_geometry(&stroke, 1920, 1080),
            "4fa6e1a14223e75034b2bdb1b47aa49504a2a4d0cef4d4c29b60d9c3b0e8a7f5"
        );
    }

    #[test]
    fn uncurved_strokes_preserve_native_direction_at_the_movement_threshold() {
        let mut stroke = serialized_stroke(NATIVE_PAYLOAD);
        stroke.rendering.as_mut().unwrap().properties.compressed = false;
        let threshold = 1.0_f32 / 4096.0;
        for (x, expected) in [
            (
                0.,
                "46b651f2f4c6b50e786e394551de8cf61944cb98a18c4b04804f668a32e23677",
            ),
            (
                f32::from_bits(1),
                "8e579dbc249ecd86fc2f8259420edb4c6cb6acc1a255bc9ffb81f184b2eb14e6",
            ),
            (
                threshold.next_down(),
                "e5cbdf25efa94b96121d7b3d63114a4e060a70a424def14401694f55af19dc49",
            ),
            (
                threshold,
                "e5cbdf25efa94b96121d7b3d63114a4e060a70a424def14401694f55af19dc49",
            ),
            (
                threshold.next_up(),
                "98a67d614d3730fb524c126dba8c0ddb8f596852d131bae175cb570b7a71d04c",
            ),
        ] {
            stroke.points[0] = crate::Point { x: 0., y: 0. };
            stroke.points[1] = crate::Point { x: x.into(), y: 0. };
            stroke.points[2] = crate::Point { x: 10., y: 10. };
            assert_eq!(native_geometry(&stroke, 1920, 1080), expected);
        }
    }

    #[test]
    fn public_sampler_checks_screen_limits_and_source_channels() {
        let mut public_stroke = serialized_stroke(NATIVE_PAYLOAD);
        let records = sample_brushpen_glv10_host(&public_stroke, 1920, 1080).unwrap();
        for (w, h) in [(0, 1080), (1920, -1), (16385, 1080), (1920, 16385)] {
            assert!(crate::sample_brushpen_glv10_host(&public_stroke, w, h).is_none());
        }
        let original = public_stroke.rendering.as_ref().unwrap();
        assert!(original.properties.millisecond_timestamps);
        assert!(original.properties.binary_added);
        assert!(!original.properties.fixed_width);
        assert_eq!(original.style.fixed_width, Some(public_stroke.pen_width));
        assert_eq!(original.style.size_level, None);
        assert_eq!(original.style.stroke_type_raw, None);
        for (size_level, stroke_type) in [(Some(31), None), (None, Some(1))] {
            let mut unsupported = public_stroke.clone();
            let style = &mut unsupported.rendering.as_mut().unwrap().style;
            style.size_level = size_level;
            style.stroke_type_raw = stroke_type;
            assert!(crate::sample_brushpen_glv10_host(&unsupported, 1920, 1080).is_none());
        }
        let mut metadata_variant = public_stroke.clone();
        let rendering = metadata_variant.rendering.as_mut().unwrap();
        rendering.properties.millisecond_timestamps = false;
        rendering.properties.binary_added = false;
        rendering.style.fixed_width = Some(123.0);
        assert_eq!(metadata_variant.timestamps, public_stroke.timestamps);
        assert_eq!(
            crate::sample_brushpen_glv10_host(&metadata_variant, 1920, 1080).unwrap(),
            records
        );

        let mut invalid = public_stroke.clone();
        invalid.pressures.pop();
        assert!(crate::sample_brushpen_glv10_host(&invalid, 1920, 1080).is_none());
        invalid = public_stroke.clone();
        invalid
            .points
            .resize(MAX_SAMPLES + 1, crate::Point { x: 0.0, y: 0.0 });
        invalid.timestamps.resize(MAX_SAMPLES + 1, 0);
        invalid.pressures.resize(MAX_SAMPLES + 1, 0.0);
        invalid.orientations.resize(MAX_SAMPLES + 1, 0.0);
        invalid.tilts.resize(MAX_SAMPLES + 1, 0.0);
        assert!(crate::sample_brushpen_glv10_host(&invalid, 1920, 1080).is_none());
        invalid = public_stroke.clone();
        invalid.timestamps[0] = i64::MIN;
        invalid.timestamps[1] = i64::MAX;
        assert!(crate::sample_brushpen_glv10_host(&invalid, 1920, 1080).is_none());
        public_stroke
            .rendering
            .as_mut()
            .unwrap()
            .properties
            .fixed_width = true;
        assert!(crate::sample_brushpen_glv10_host(&public_stroke, 1920, 1080).is_none());
    }
}

#[cfg(test)]
mod serialized_native_tests;
