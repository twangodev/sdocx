//! Bounded saved-stroke mesh sampler for OilBrush3 RTV1.
//!
//! This models the cold Drawing `ObjectStroke` route through
//! `OilBrush3StrokeDrawableGLV1::RedrawPen(ObjectStroke const*)` and the
//! `OilBrush3StrokeDrawableRTV1::AddPoint` float-vector append. It stops at the
//! native 28-float quad record; the paint module reconstructs a separate
//! bounded host composition. RNG uses the captured glibc
//! profile; atan2f is an explicit captured input/output boundary, so this does
//! not reconstruct the platform math library or establish Android parity.

use super::{
    path::{P, Quad},
    type3_random::Type3Random,
};
use crate::Point;

const MAX_INPUT_POINTS: usize = 4096;
const OIL_SIZE_SCALE: f32 = f32::from_bits(0x3fa6_6666); // OilBrush3::SetSize rodata: 1.3.
const NEG_ONE_AND_HALF: f32 = -1.5;
const CONTINUITY_DOT_SCALE: f32 = f32::from_bits(0x3e99_999a); // 0.3.
const CONTINUITY_KEEP: f32 = f32::from_bits(0x3f73_3333); // 0.95.
const CONTINUITY_BLEND: f32 = f32::from_bits(0x3d4c_cccd); // 0.05.

/// Bounded input slice for the observed Model `ObjectStroke` route.
///
/// Pressure, timestamps, tilt, orientation, curve flag, and color are retained
/// to make the source-level unused channels explicit. The captured
/// MotionEvent-to-GL path reads only X/Y, tool type, and source for this mesh.
struct SavedStrokeInput<'a> {
    points: &'a [Point],
    pressures: &'a [f32],
    timestamps: &'a [i32],
    tilts: &'a [f32],
    orientations: &'a [f32],
    size: f32,
    screen_resolution: [u32; 2],
    tool_type: i32,
    source: i32,
    curve_enabled: bool,
    color_argb: u32,
}

/// Context that is external to a public `Stroke` but observed for this one
/// synthetic Drawing profile. The selected GL version and source are never
/// inferred from a missing stroke field.
#[derive(Clone, Copy)]
struct PublicStrokeContext {
    selected_gl_version: u32,
    source: i32,
    screen_resolution: [u32; 2],
    model_matrix: [f32; 9],
}

/// Compute the bounded host profile's angle without the platform's atan2f.
/// Host implementations differ by one ULP on retained native inputs. The
/// pinned libm f64 calculation rounds once to f32 and matches the captured
/// oracle and retained source controls; this does not establish general
/// native math-library or Android parity.
fn portable_angle(y: f32, x: f32) -> f32 {
    libm::atan2(f64::from(y), f64::from(x)) as f32
}

/// Adapt only the pinned OilBrush3 Model setter profile into the sampler.
/// The explicit host canvas uses this bounded adapter; the synthetic controls
/// do not establish general serialized-stroke admission.
fn sample_public_stroke<F>(
    stroke: &crate::Stroke,
    context: PublicStrokeContext,
    atan2f: F,
) -> Result<Vec<[f32; 28]>, &'static str>
where
    F: FnMut(f32, f32) -> Result<f32, &'static str>,
{
    const PEN_NAME: &str = "com.samsung.android.sdk.pen.pen.preload.OilBrush3";
    const ADVANCED_SETTING: &str = "";
    const SIZE_BITS: u32 = 0x4100_0000; // Model ObjectStroke SetPenSize(8.0).
    const ARGB: u32 = 0x8044_aaee;
    const IDENTITY: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    if context.selected_gl_version != 1
        || context.source != 0
        || context.screen_resolution != [1920, 1080]
        || context.model_matrix != IDENTITY
    {
        return Err("Drawing context is outside the captured OilBrush3 GLV1 profile");
    }
    let rendering = stroke
        .rendering
        .as_ref()
        .ok_or("resolved OilBrush3 stroke metadata is required")?;
    let style = &rendering.style;
    let properties = rendering.properties;
    if rendering.pen_name.as_deref() != Some(PEN_NAME)
        || rendering.advanced_settings.as_deref() != Some(ADVANCED_SETTING)
        || rendering.tool_type_raw != 2
        || !properties.compressed
        || !properties.stylus_channels
        || properties.replay_only
        || properties.eraser
        || properties.fixed_width
        || properties.millisecond_timestamps
        || properties.top_layer_pen
        || properties.alpha_lock
        || properties.binary_added
        || properties.generated
        || properties.fixed_opacity
        || properties.rainbow_effect
        || properties.straighten
        || properties.reveal_mode
        || style.size_level != Some(0)
        || style.stroke_type_raw != Some(0)
        || style.color_type_raw != Some(0)
    {
        return Err("stroke metadata is outside the captured OilBrush3 profile");
    }
    let size = style
        .pen_size
        .ok_or("explicit ObjectStroke pen size is required")?;
    let argb = style
        .color_argb
        .ok_or("explicit ObjectStroke ARGB is required")?;
    if size.to_bits() != SIZE_BITS || stroke.pen_width.to_bits() != SIZE_BITS || argb != ARGB {
        return Err("style values are outside the captured OilBrush3 profile");
    }
    let color = stroke
        .color
        .ok_or("RGB color derived from ARGB is required")?;
    if [color.r, color.g, color.b]
        != [
            ((ARGB >> 16) & 0xff) as u8,
            ((ARGB >> 8) & 0xff) as u8,
            (ARGB & 0xff) as u8,
        ]
    {
        return Err("Stroke RGB and retained ARGB disagree");
    }
    let count = stroke.points.len();
    if !(2..=MAX_INPUT_POINTS).contains(&count)
        || stroke.pressures.len() != count
        || stroke.timestamps.len() != count
        || stroke.tilts.len() != count
        || stroke.orientations.len() != count
        || stroke
            .points
            .iter()
            .any(|p| !(0.0..=1920.0).contains(&p.x) || !(0.0..=1080.0).contains(&p.y))
    {
        return Err("OilBrush3 input channels or coordinates are outside the bounded host profile");
    }
    let timestamps = stroke
        .timestamps
        .iter()
        .map(|&value| i32::try_from(value).map_err(|_| "timestamp is outside i32 range"))
        .collect::<Result<Vec<_>, _>>()?;
    let pressures = stroke
        .pressures
        .iter()
        .map(|&value| value as f32)
        .collect::<Vec<_>>();
    let tilts = stroke
        .tilts
        .iter()
        .map(|&value| value as f32)
        .collect::<Vec<_>>();
    let orientations = stroke
        .orientations
        .iter()
        .map(|&value| value as f32)
        .collect::<Vec<_>>();
    let input = SavedStrokeInput {
        points: &stroke.points,
        pressures: &pressures,
        timestamps: &timestamps,
        tilts: &tilts,
        orientations: &orientations,
        size,
        screen_resolution: context.screen_resolution,
        tool_type: i32::from(rendering.tool_type_raw),
        source: context.source,
        curve_enabled: properties.compressed,
        color_argb: argb,
    };
    sample_saved_stroke_bounded(&input, atan2f, 128)
}

#[derive(Default)]
struct AddPointState {
    previous_x: f32,
    previous_y: f32,
    previous_unit_x: f32,
    previous_unit_y: f32,
    coefficient: f32,
}

impl AddPointState {
    fn append(&mut self, point: P, half_width: f32, angle: f32, output: &mut Vec<[f32; 28]>) {
        let mut record = [0.0; 28];
        let neg_width = -half_width;
        record[..24].copy_from_slice(&[
            neg_width, neg_width, 0.0, 1.0, neg_width, half_width, 0.0, 0.0, half_width, neg_width,
            1.0, 1.0, half_width, neg_width, 1.0, 1.0, neg_width, half_width, 0.0, 0.0, half_width,
            half_width, 1.0, 0.0,
        ]);

        let (coefficient, unit_x, unit_y) = if angle >= 5.0 {
            // AddPoint's angle>=5 sentinel branch zeros its direction state.
            (0.0, 0.0, 0.0)
        } else {
            let dy = point.y - self.previous_y;
            let dx = point.x - self.previous_x;
            let squared = dx.mul_add(dx, dy * dy);
            let inverse_length = 1.0 / squared.sqrt();
            let unit_y = dy * inverse_length;
            let unit_x = dx * inverse_length;
            let dot = self
                .previous_unit_x
                .mul_add(unit_x, self.previous_unit_y * unit_y)
                .abs();
            let target = dot * CONTINUITY_DOT_SCALE;
            let blended = target.mul_add(CONTINUITY_BLEND, self.coefficient * CONTINUITY_KEEP);
            let coefficient = if self.coefficient > target {
                target
            } else {
                blended
            };
            (coefficient, unit_x, unit_y)
        };

        // Native AddPoint appends source order x, y, continuity coefficient,
        // angle after the six local quad vertices.
        record[24] = point.x;
        record[25] = point.y;
        record[26] = coefficient;
        record[27] = angle;
        output.push(record);

        self.previous_x = point.x;
        self.previous_y = point.y;
        self.previous_unit_x = unit_x;
        self.previous_unit_y = unit_y;
        self.coefficient = coefficient;
    }
}

fn sample_saved_stroke_bounded<F>(
    input: &SavedStrokeInput<'_>,
    mut atan2f: F,
    max_output_dabs: usize,
) -> Result<Vec<[f32; 28]>, &'static str>
where
    F: FnMut(f32, f32) -> Result<f32, &'static str>,
{
    let count = input.points.len();
    if !(2..=MAX_INPUT_POINTS).contains(&count)
        || input.pressures.len() != count
        || input.timestamps.len() != count
        || input.tilts.len() != count
        || input.orientations.len() != count
        || !input.size.is_finite()
        || input.size <= 0.0
        || input
            .screen_resolution
            .iter()
            .any(|dimension| *dimension == 0 || *dimension > i32::MAX as u32)
        || input.tool_type != 2
        || input.source != 0
        || input
            .points
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
        || input
            .pressures
            .iter()
            .chain(input.tilts)
            .chain(input.orientations)
            .any(|v| !v.is_finite())
    {
        return Err("input is outside the captured OilBrush3 saved-stroke profile");
    }

    // These arrays are present in the actual MotionEvent constructor, but
    // RedrawPen/movePen consume only GetX/GetY, GetToolType, and GetSource.
    let _unused_saved_channels = (
        input.pressures,
        input.timestamps,
        input.tilts,
        input.orientations,
        input.curve_enabled,
        input.color_argb,
    );

    let points: Vec<P> = input
        .points
        .iter()
        .map(|p| P {
            x: p.x as f32,
            y: p.y as f32,
        })
        .collect();
    if points.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
        return Err("point is outside finite f32 input range");
    }
    let min_dimension = input.screen_resolution[0].min(input.screen_resolution[1]) as f32;
    let min_move = min_dimension / 1440.0;
    // setScreenResolution stores 3*(min/1440) at drawable+88. For the
    // observed source=0 saved route, the long-segment/tool-type branch is
    // false; the +100 threshold does not change this sampling loop.
    let spacing = min_move * 3.0;
    if !spacing.is_finite() || spacing <= 0.0 {
        return Err("invalid screen-resolution-derived OilBrush3 dab spacing");
    }

    let half_width = (input.size / OIL_SIZE_SCALE) * 0.5;
    let mut output = Vec::with_capacity(32);
    if !half_width.is_finite() || half_width <= 0.0 {
        return Err("invalid OilBrush3 half-width");
    }

    let mut state = AddPointState::default();
    let first = points[0];
    state.append(first, half_width, 5.0, &mut output);

    // startPen seeds three fixed-radius dabs after srand(0). Reuse the
    // source-level glibc TYPE_3 implementation shared with Colored Pencil;
    // Android/bionic RNG parity remains unverified.
    let mut rng = Type3Random::from_glibc_seed(0);
    for _ in 0..3 {
        let x = first.x + ((rng.next() & 3) as f32 + NEG_ONE_AND_HALF);
        let y = first.y + ((rng.next() & 3) as f32 + NEG_ONE_AND_HALF);
        state.append(P { x, y }, half_width, 5.0, &mut output);
    }

    let mut previous = first;
    let mut previous_midpoint = first;
    // RedrawPen initializes the next path distance to one spacing interval.
    let mut next_distance = spacing;

    for &target in &points[1..] {
        let dy = target.y - previous.y;
        let dx = target.x - previous.x;
        let movement_squared = dx.mul_add(dx, dy * dy);
        let movement = movement_squared.sqrt();
        if movement < min_move {
            // drawLine returns before changing the stored previous point,
            // midpoint, or distance remainder on this short-move branch.
            continue;
        }

        let midpoint = P {
            x: (previous.x + target.x) * 0.5,
            y: (previous.y + target.y) * 0.5,
        };
        // Native drawLine: moveTo(previous midpoint), quadTo(previous raw
        // point, midpoint(previous raw,current raw)), then reset/getLength.
        let path = Quad::new(previous_midpoint, previous, midpoint);
        if !path.length.is_finite() {
            return Err("non-finite OilBrush3 SmPath length");
        }

        while next_distance <= path.length {
            if output.len() == max_output_dabs {
                return Err("OilBrush3 AddPoint output limit exceeded");
            }
            let position = path.at(next_distance);
            let tangent = path.normalized_tangent(next_distance);
            // drawLine calls host atan2f(tangent_y, tangent_x) at RVA 0x41518.
            let angle = atan2f(tangent.y, tangent.x)?;
            state.append(position, half_width, angle, &mut output);
            next_distance += spacing;
        }

        next_distance -= path.length;
        previous = target;
        previous_midpoint = midpoint;
    }

    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    const NATIVE_ANGLES: &[(u32, u32, u32)] = &[
        (0x00000000, 0x3f7fffff, 0x00000000),
        (0x00000000, 0x3f800000, 0x00000000),
        (0x3db124f1, 0x3f7f0a62, 0x3db15dae),
        (0x3e475342, 0x3f7b1a6e, 0x3e489b1e),
        (0x3e961fff, 0x3f74bf82, 0x3e985d27),
        (0x3ec30d72, 0x3f6cb1fa, 0x3ec81bb8),
        (0x3ede8ae3, 0x3f668d95, 0x3ee638f6),
        (0x3eb4bcfa, 0x3f6f84e6, 0x3eb8b82e),
        (0x3e865cfe, 0x3f77070f, 0x3e87f491),
        (0x3e2365a8, 0x3f7cb849, 0x3e24193c),
        (0x3d4c8f82, 0x3f7fae38, 0x3d4ca54d),
    ];

    pub(super) fn saved_stroke() -> crate::Stroke {
        crate::Stroke {
            rendering: Some(crate::StrokeRendering {
                metadata: None,
                pen_name: Some("com.samsung.android.sdk.pen.pen.preload.OilBrush3".into()),
                advanced_settings: Some(String::new()),
                tool_type_raw: 2,
                properties: crate::StrokeProperties {
                    compressed: true,
                    replay_only: false,
                    stylus_channels: true,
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
                style: crate::StrokeStyle {
                    color_argb: Some(0x8044aaee),
                    pen_size: Some(8.0),
                    size_level: Some(0),
                    stroke_type_raw: Some(0),
                    color_type_raw: Some(0),
                    ..Default::default()
                },
            }),
            bbox: crate::BoundingBox::default(),
            points: [(0., 0.), (10., 0.), (20., 5.), (30., 5.)]
                .map(|(x, y)| Point { x, y })
                .to_vec(),
            pressures: vec![0.1, 0.35, 0.7, 1.0],
            timestamps: vec![0, 8, 19, 37],
            tilts: vec![0., 0.2, 0.4, 0.6],
            orientations: vec![0., 0.25, 0.5, 0.75],
            color: Some(crate::Color {
                r: 0x44,
                g: 0xaa,
                b: 0xee,
            }),
            pen_width: 8.,
        }
    }

    #[test]
    fn portable_angles_match_captured_host_math_bits() {
        for &(y, x, angle) in NATIVE_ANGLES {
            assert_eq!(
                portable_angle(f32::from_bits(y), f32::from_bits(x)).to_bits(),
                angle
            );
        }
    }

    fn mesh_digest(records: &[[f32; 28]]) -> String {
        let bytes: Vec<_> = records
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        format!("{:x}", Sha256::digest(bytes))
    }

    const BASE_STREAM: &str = "8862a946e50f1df2a4a74e940f58d3e03f839875e104d9cdeeba6efdd486870c";

    #[test]
    fn saved_stroke_mesh_matches_native_size_and_channel_controls() {
        let stroke = saved_stroke();
        for (size, pressure_scale, orientation_offset, expected) in [
            (8., 1., 0., BASE_STREAM),
            (
                12.,
                1.,
                0.,
                "bf69d40c3bba10ec3b5ae17392b39847997438e2308e0e1c7282521858adce93",
            ),
            (8., 0.5, 0., BASE_STREAM),
            (8., 1., 0.125, BASE_STREAM),
        ] {
            let pressures = [0.1, 0.35, 0.7, 1.0].map(|p| p * pressure_scale);
            let orientations = [0., 0.25, 0.5, 0.75].map(|o| o + orientation_offset);
            let input = SavedStrokeInput {
                points: &stroke.points,
                pressures: &pressures,
                timestamps: &[0, 8, 19, 37],
                tilts: &[0., 0.2, 0.4, 0.6],
                orientations: &orientations,
                size,
                screen_resolution: [1920, 1080],
                tool_type: 2,
                source: 0,
                curve_enabled: true,
                color_argb: 0x8044aaee,
            };
            let records =
                sample_saved_stroke_bounded(&input, |y, x| Ok(portable_angle(y, x)), 15).unwrap();
            assert_eq!(records.len(), 15);
            assert_eq!(mesh_digest(&records), expected);
        }
    }

    #[test]
    fn public_stroke_adapter_reconstructs_v10_drawing_call_stream() {
        let stroke = saved_stroke();
        let context = PublicStrokeContext {
            selected_gl_version: 1,
            source: 0,
            screen_resolution: [1920, 1080],
            model_matrix: [1., 0., 0., 0., 1., 0., 0., 0., 1.],
        };
        let records =
            sample_public_stroke(&stroke, context, |y, x| Ok(portable_angle(y, x))).unwrap();
        assert_eq!(mesh_digest(&records), BASE_STREAM);

        let mut wrong_context = context;
        wrong_context.selected_gl_version = 2;
        assert!(sample_public_stroke(&stroke, wrong_context, |_, _| Ok(0.0)).is_err());
        let mut unresolved = stroke.clone();
        unresolved.rendering.as_mut().unwrap().pen_name = None;
        assert!(sample_public_stroke(&unresolved, context, |_, _| Ok(0.0)).is_err());

        let mut inconsistent = stroke.clone();
        inconsistent.pen_width = f32::from_bits(inconsistent.pen_width.to_bits() + 1);
        assert!(sample_public_stroke(&inconsistent, context, |_, _| Ok(0.0)).is_err());
        inconsistent = stroke.clone();
        inconsistent.color.as_mut().unwrap().r ^= 1;
        assert!(sample_public_stroke(&inconsistent, context, |_, _| Ok(0.0)).is_err());

        let mut incomplete = stroke.clone();
        incomplete.tilts.pop();
        assert!(sample_public_stroke(&incomplete, context, |_, _| Ok(0.0)).is_err());
        let mut out_of_range = stroke.clone();
        out_of_range.timestamps[0] = i64::from(i32::MAX) + 1;
        assert!(sample_public_stroke(&out_of_range, context, |_, _| Ok(0.0)).is_err());
        let mut unsupported = stroke.clone();
        unsupported
            .rendering
            .as_mut()
            .unwrap()
            .properties
            .rainbow_effect = true;
        assert!(sample_public_stroke(&unsupported, context, |_, _| Ok(0.0)).is_err());
    }
}

#[cfg(all(test, feature = "render"))]
#[path = "oilbrush3/paint_tests.rs"]
mod paint_tests;

#[cfg(feature = "render")]
pub(crate) mod paint;
