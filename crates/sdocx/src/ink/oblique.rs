//! Canonical-page Oblique admission and native coverage geometry.

use super::path::{Cubic, P, Quad};
use super::{CoverageMesh, CoverageTriangle, CoverageVertex, InkRenderContext, oblique_v1};
use crate::{BoundingBox, Point, Stroke};

pub(super) const DEFAULT_K: f32 = f32::from_bits(0x3f35_04f3);
// Defensive process budgets, not native admission thresholds.
const MAX_INPUT_POINTS: usize = 65_536;
const MAX_PATH_SAMPLES: usize = 1_000_000;
const MAX_OUTPUT_TRIANGLES: usize = 1_000_000;
const FRINGE_TRIANGLES_PER_SAMPLE: usize = 8;

pub(super) struct PreparedObliqueInk {
    pub(super) mesh: CoverageMesh,
    pub(super) opacity: f64,
    pub(super) color: String,
}

pub(super) fn prepare_oblique_stroke(
    stroke: &Stroke,
    context: InkRenderContext,
) -> Option<PreparedObliqueInk> {
    let rendering = stroke.rendering.as_ref()?;
    let name = rendering.pen_name.as_deref()?;
    if name.strip_prefix("com.samsung.android.sdk.pen.pen.preload.") != Some("ObliquePen") {
        return None;
    }
    let version = effective_oblique_version(rendering.advanced_settings.as_deref())?;
    if !matches!(version, 1 | 4)
        || effective_oblique_stroke_type(rendering.style.stroke_type_raw) != 0
        || !matches!(rendering.style.color_type_raw, None | Some(0))
        || rendering.properties.fixed_width
        || rendering.properties.replay_only
        || rendering.properties.eraser
        || rendering.properties.alpha_lock
        || rendering.properties.fixed_opacity
        || rendering.properties.rainbow_effect
        || rendering.properties.straighten
        || rendering.properties.reveal_mode
    {
        return None;
    }
    // ObjectStroke getters return size 0 and opaque black when these style
    // setters are omitted. Drawing passes size through Pen::SetSize, which
    // clamps it to 0.4; the color getter remains opaque black.
    let requested_size = rendering.style.pen_size.unwrap_or(0.0);
    if !requested_size.is_finite() || requested_size < 0.0 {
        return None;
    }
    let size = oblique_native_size(requested_size)?;
    let argb = rendering.style.color_argb.unwrap_or(0xff00_0000);
    let tool_type = u32::from(rendering.tool_type_raw);
    if version == 1
        && (tool_type > 3
            || rendering.properties.top_layer_pen
            || rendering.style.fixed_width.is_some())
    {
        return None;
    }
    let mesh = match (context, version) {
        // Standard ObjectPDFWriter mode 0 passes identity to DrawObjectList;
        // the SVG scene also keeps page coordinates in its unzoomed viewBox.
        (InkRenderContext::CanonicalPage, 4) => prepare_oblique_mesh(
            &stroke.points,
            size,
            rendering.properties.compressed,
            tool_type,
            rendering.style.initial_tolerance.unwrap_or(0.0),
            [1.0, 1.0],
        )?,
        (InkRenderContext::CanonicalPage, 1) => prepare_oblique_v1_mesh(
            &stroke.points,
            size,
            rendering.properties.compressed,
            tool_type,
        )?,
        _ => return None,
    };
    let opacity = f64::from((argb >> 24) as u8) / 255.0;
    Some(PreparedObliqueInk {
        mesh,
        opacity,
        color: format!(
            "#{:02x}{:02x}{:02x}",
            (argb >> 16) & 0xff,
            (argb >> 8) & 0xff,
            argb & 0xff,
        ),
    })
}

/// Reconstruct the typed Oblique V4 geometry for explicit saved and runtime inputs.
pub(crate) fn prepare_oblique_mesh(
    points: &[Point],
    size: f32,
    curve_enabled: bool,
    tool_type: u32,
    tolerance: f32,
    inverse_scale: [f32; 2],
) -> Option<CoverageMesh> {
    let mut triangles_left = MAX_OUTPUT_TRIANGLES;
    prepare_limited_mesh(
        points,
        size,
        curve_enabled,
        tool_type,
        tolerance,
        inverse_scale,
        &mut triangles_left,
    )
}

#[cfg(feature = "pdf")]
pub(crate) fn prepare_oblique_pdf_mesh(
    saved: &super::handwriting::SavedStylus<'_>,
    triangles_left: &mut usize,
) -> Option<CoverageMesh> {
    let rendering = saved.stroke.rendering.as_ref()?;
    prepare_limited_mesh(
        &saved.stroke.points,
        oblique_native_size(saved.size)?,
        rendering.properties.compressed,
        u32::from(rendering.tool_type_raw),
        saved.tolerance,
        [1.; 2],
        triangles_left,
    )
}

fn prepare_limited_mesh(
    points: &[Point],
    size: f32,
    curve_enabled: bool,
    tool_type: u32,
    tolerance: f32,
    inverse_scale: [f32; 2],
    triangles_left: &mut usize,
) -> Option<CoverageMesh> {
    if points.len() > MAX_INPUT_POINTS
        || !(FRINGE_TRIANGLES_PER_SAMPLE..=MAX_OUTPUT_TRIANGLES).contains(triangles_left)
    {
        return None;
    }
    let input_points = points.iter().copied().map(P::from).collect::<Vec<_>>();
    prepare_bounded(
        ObliqueInput {
            points: &input_points,
            size,
            curve_enabled,
            tool_type: if tool_type <= 4 { tool_type } else { 0 },
            tolerance,
            runtime: ObliqueRuntime {
                k: DEFAULT_K,
                inverse_scale,
            },
        },
        triangles_left,
    )
}

fn prepare_oblique_v1_mesh(
    points: &[Point],
    size: f32,
    curve_enabled: bool,
    tool_type: u32,
) -> Option<CoverageMesh> {
    if points.len() > MAX_INPUT_POINTS
        || points
            .iter()
            .any(|point| !point.x.is_finite() || !point.y.is_finite())
    {
        return None;
    }
    let input_points = points
        .iter()
        .map(|point| P::from(*point))
        .collect::<Vec<_>>();
    if input_points
        .iter()
        .any(|point| !point.x.is_finite() || !point.y.is_finite())
    {
        return None;
    }
    let callbacks =
        oblique_v1::prepare_selected_v1_stream(&input_points, size, curve_enabled, tool_type)?;
    let runtime = ObliqueRuntime {
        k: DEFAULT_K,
        inverse_scale: [1.0, 1.0],
    };
    let native = prepare_addpoint_stream_with_boundaries(
        &callbacks.pairs,
        size as u32,
        runtime,
        &callbacks.redraw_line_ends,
        callbacks.terminal_start,
    )?;
    if native.triangles.is_empty() {
        return None;
    }
    Some(native)
}

/// ObjectStroke defaults missing StrokeType to zero and maps stored values >=3
/// to zero in GetStrokeType. Type zero is the only Drawing GL path that assigns
/// the ISPPenCanvas consumed by Oblique V4's inverse-scale lookup.
fn effective_oblique_stroke_type(raw: Option<u16>) -> u16 {
    let raw = raw.unwrap_or(0);
    if raw >= 3 { 0 } else { raw }
}

/// Model `Pen::SetSize` before V4's `FCVTZU` conversion. The setter clamps
/// finite values to this range; mesh traversal has separate work budgets.
fn oblique_native_size(size: f32) -> Option<f32> {
    size.is_finite().then_some(size.clamp(0.4, 800.0))
}

fn effective_oblique_version(setting: Option<&str>) -> Option<i32> {
    // Drawing applies the saved setting to the ObliquePen instance before
    // selecting its drawable. The plugin starts at V4; the inherited setter
    // resets null to V1, leaves an empty token stream unchanged, and parses
    // only the first nonempty semicolon token with C atoi semantics.
    // ObliquePen::GetStrokeDrawableGL clamps the signed version to 1..=4;
    // Pen::getVersion itself only reads the stored member.
    let Some(setting) = setting else {
        return Some(1);
    };
    let Some(token) = setting.split(';').find(|token| !token.is_empty()) else {
        return Some(4);
    };
    let parsed = native_atoi(token)?;
    if parsed == -1 {
        return Some(4);
    }
    Some(if parsed == 0 { 1 } else { parsed }.clamp(1, 4))
}

fn native_atoi(token: &str) -> Option<i32> {
    let bytes = token.as_bytes();
    let mut index = 0;
    while bytes
        .get(index)
        .is_some_and(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c))
    {
        index += 1;
    }
    let number_start = index;
    if bytes
        .get(index)
        .is_some_and(|byte| matches!(byte, b'+' | b'-'))
    {
        index += 1;
    }
    let digits_start = index;
    while bytes.get(index).is_some_and(u8::is_ascii_digit) {
        index += 1;
    }
    if index == digits_start {
        return Some(0);
    }
    token[number_start..index].parse().ok()
}

/// Explicit runtime values read by the native redraw and AddPoint paths.
#[derive(Clone, Copy, Debug)]
pub(super) struct ObliqueRuntime {
    pub(super) k: f32,
    pub(super) inverse_scale: [f32; 2],
}

/// Saved inputs consumed by the reconstructed V4 redraw path.
#[derive(Clone, Copy, Debug)]
struct ObliqueInput<'a> {
    points: &'a [P],
    size: f32,
    curve_enabled: bool,
    tool_type: u32,
    tolerance: f32,
    runtime: ObliqueRuntime,
}

pub(super) fn scaled_repeat_count(width: f32, length: f32) -> Option<f32> {
    if !width.is_finite() || !length.is_finite() || width < 0.0 || length < 0.0 {
        return None;
    }
    Some(if width <= 5.0 {
        length * 0.5
    } else if width <= 10.0 {
        length / 3.0
    } else if width <= 15.0 {
        length * 0.25
    } else if width <= 20.0 {
        length / 5.0
    } else if width <= 30.0 {
        length * 0.125
    } else if width <= 40.0 {
        length / 7.0
    } else if width <= 55.0 {
        length / 9.0
    } else {
        length / 10.0
    })
}

fn repeat_count(width: f32, length: f32) -> Option<usize> {
    let scaled = scaled_repeat_count(width, length)?;
    let count = (scaled.trunc().max(2.0) as i32).saturating_add(10);
    let count = usize::try_from(count).ok()?;
    (count <= MAX_PATH_SAMPLES).then_some(count)
}

fn reserve_samples(remaining: &mut usize, count: usize) -> Option<()> {
    *remaining = remaining.checked_sub(count)?;
    Some(())
}

fn quadratic_samples(
    start: P,
    control: P,
    end: P,
    width: f32,
    terminal: bool,
    remaining: &mut usize,
) -> Option<Vec<P>> {
    let path = Quad::new(start, control, end);
    // SmPath::getPosTan returns false for a zero-length path. The native
    // redrawLine caller still emits its saved endpoint once after exhausting
    // those failed samples; it does not evaluate a NaN parameter or emit the
    // requested repeat count.
    if path.length == 0.0 {
        reserve_samples(remaining, 1)?;
        return Some(vec![start]);
    }
    let count = repeat_count(width, path.length)?;
    let step = path.length / count as f32;
    let samples = if terminal { count + 1 } else { count };
    reserve_samples(remaining, samples + 1)?;
    let mut distance = 0.0_f32;
    let mut out = Vec::with_capacity(samples + 1);
    for _ in 0..samples {
        out.push(path.at(distance));
        distance += step;
    }
    out.push(end);
    Some(out)
}

fn line_samples(start: P, end: P, width: f32, remaining: &mut usize) -> Option<Vec<P>> {
    let delta = end.sub(start);
    let length = delta.len();
    // The native no-curve loop skips getPosTan samples when SmPath reports a
    // zero-length line, then unconditionally draws the original endpoint.
    if length == 0.0 {
        reserve_samples(remaining, 1)?;
        return Some(vec![end]);
    }
    let count = repeat_count(width, length)?;
    reserve_samples(remaining, count + 1)?;
    let step = length / count as f32;
    let scale = 32767.0_f32 * f32::from_bits(0x3800_00fd);
    let mut distance = 0.0_f32;
    let mut out = Vec::with_capacity(count + 1);
    for _ in 0..count {
        let t = distance * scale / length;
        out.push(start.lerp(end, t));
        distance += step;
    }
    out.push(end);
    Some(out)
}

fn cubic_samples(path: &Cubic, end: P, width: f32, remaining: &mut usize) -> Option<Vec<P>> {
    // endPen's zero-length terminal cubic takes its endpoint fallback instead
    // of calling getPosTan (which has no subdivision records to search).
    if path.is_empty() {
        reserve_samples(remaining, 1)?;
        return Some(vec![end]);
    }
    let count = repeat_count(width, path.length)?;
    reserve_samples(remaining, count.checked_add(2)?)?;
    let step = path.length / count as f32;
    let mut distance = 0.0_f32;
    let mut out = Vec::with_capacity(count + 2);
    for _ in 0..=count {
        out.push(path.at(distance));
        distance += step;
    }
    out.push(end);
    Some(out)
}

fn saved_redraw_paths(
    input: ObliqueInput<'_>,
    max_triangles: usize,
) -> Option<(Vec<Vec<P>>, Vec<P>)> {
    let source = input.points;
    let width = input.size;
    if source.len() < 2 || source.len() > MAX_INPUT_POINTS {
        return None;
    }
    let mut samples_left = (max_triangles / FRINGE_TRIANGLES_PER_SAMPLE).min(MAX_PATH_SAMPLES);
    if !input.curve_enabled {
        let saved = source
            .windows(2)
            .map(|pair| line_samples(pair[0], pair[1], width, &mut samples_left))
            .collect::<Option<Vec<_>>>()?;
        return Some((saved, vec![*source.last()?]));
    }

    if !input.tolerance.is_finite() || input.tolerance < 0.0 {
        return None;
    }
    let short_move_threshold = if input.tool_type == 1 { 50.0 } else { 5.0 };
    let mut saved = Vec::new();
    let mut start = source[0];
    let mut control = P::default();
    let mut previous = source[0];
    let mut needs_control = true;
    let mut alternate = true;
    for &current in source.iter().skip(1) {
        let delta = current.sub(previous);
        if delta.x.abs() < input.tolerance && delta.y.abs() < input.tolerance {
            saved.push(Vec::new());
            continue;
        }
        if delta.len() < short_move_threshold {
            let was_alternate = alternate;
            alternate = !alternate;
            if was_alternate {
                previous = current;
                saved.push(Vec::new());
                continue;
            }
        } else {
            alternate = true;
        }
        if needs_control {
            control = current;
            needs_control = false;
            previous = current;
            saved.push(Vec::new());
            continue;
        }
        let midpoint = control.mid(current);
        let points = quadratic_samples(start, control, midpoint, width, false, &mut samples_left)?;
        // Nondegenerate quadratics retain their last successful interior
        // sample as the next path's start. A zero-length native path has no
        // successful getPosTan sample, so its single fallback endpoint is the
        // only valid state to carry forward.
        start = if points.len() >= 2 {
            points[points.len() - 2]
        } else {
            points.last().copied().unwrap_or(start)
        };
        control = current;
        previous = current;
        saved.push(points);
    }

    let end = *source.last()?;
    if needs_control {
        Some((saved, vec![previous]))
    } else if alternate {
        let path = Cubic::new([start, control, control.mid(end), end]);
        if path.length == 0.0 {
            Some((saved, vec![end]))
        } else {
            Some((saved, cubic_samples(&path, end, width, &mut samples_left)?))
        }
    } else {
        Some((
            saved,
            quadratic_samples(start, control, end, width, true, &mut samples_left)?,
        ))
    }
}

#[derive(Clone, Debug)]
struct Mesh {
    corners: [[f32; 3]; 8],
}

fn line_to_mesh(
    stored_size: u32,
    k: f32,
    inverse_scale: [f32; 2],
    previous: [f32; 2],
    current: [f32; 2],
) -> Mesh {
    let half = ((stored_size as f32) * 0.5).max(1.0) * k;
    let [px, py] = previous;
    let [cx, cy] = current;
    let q = [
        [px + half, py - half, 1.0],
        [px - half, py + half, 1.0],
        [cx + half, cy - half, 1.0],
        [cx - half, cy + half, 1.0],
    ];
    let [ix, iy] = inverse_scale;
    let dx = cx - px;
    let dy = cy - py;
    let epsilon = f32::from_bits(0x3586_37bd);
    let fringe = if dx.abs() < epsilon && dy.abs() < epsilon {
        [
            [q[0][0], q[0][1] - (iy + iy), 0.0],
            [q[1][0] - (ix + ix), q[1][1], 0.0],
            [q[2][0] + (ix + ix), q[2][1], 0.0],
            [q[3][0], q[3][1] + (iy + iy), 0.0],
        ]
    } else {
        let dxn = dx / ix;
        let dyn_ = dy / iy;
        let seg_len_sq = dxn.mul_add(dxn, dyn_ * dyn_);
        let seg_len = seg_len_sq.sqrt();
        let inv_seg_len = 1.0 / seg_len;
        let tangent = P {
            x: dxn * inv_seg_len,
            y: dyn_ * inv_seg_len,
        };
        let segment_normal = P {
            x: -tangent.y,
            y: tangent.x,
        };

        let ex = (q[0][0] - q[1][0]) / ix;
        let ey = (q[0][1] - q[1][1]) / iy;
        let edge_len_sq = ex.mul_add(ex, ey * ey);
        let edge_len = edge_len_sq.sqrt();
        let edge_reciprocal = 1.0 / edge_len;
        let edge_y = ey * edge_reciprocal;
        let edge_x = ex * edge_reciprocal;

        let fringe_offset = |x: f32, y: f32| {
            let length = P { x, y }.len();
            let direction = if length == 0.0 {
                segment_normal
            } else {
                let reciprocal = 1.0 / length;
                P {
                    x: x * reciprocal,
                    y: y * reciprocal,
                }
            };
            let offset_x = ix * direction.x;
            let offset_y = iy * direction.y;
            (offset_x + offset_x, offset_y + offset_y)
        };
        let (ox0, oy0) = fringe_offset(edge_x - tangent.x, edge_y - tangent.y);
        let (ox1, oy1) = fringe_offset(-tangent.x - edge_x, -tangent.y - edge_y);
        [
            [q[0][0] + ox0, q[0][1] + oy0, 0.0],
            [q[1][0] + ox1, q[1][1] + oy1, 0.0],
            [q[2][0] - ox1, q[2][1] - oy1, 0.0],
            [q[3][0] - ox0, q[3][1] - oy0, 0.0],
        ]
    };
    Mesh {
        corners: [
            q[0], q[1], q[2], q[3], fringe[0], fringe[1], fringe[2], fringe[3],
        ],
    }
}

fn make_triangles(c: &[[f32; 3]; 8]) -> Vec<[f32; 3]> {
    let [q0, q1, q2, q3, f0, f1, f2, f3] = *c;
    let mut out = Vec::with_capacity(30);
    let epsilon = f32::from_bits(0x3586_37bd);
    // The native gate compares the two endpoint corners q0 and q2; it omits
    // the core quad when the segment collapses within epsilon on every axis.
    let separated = (q0[0] - q2[0]).abs() >= epsilon
        || (q0[1] - q2[1]).abs() >= epsilon
        || (q0[2] - q2[2]).abs() >= epsilon;
    if separated {
        out.extend([q0, q1, q2, q2, q1, q3]);
    }
    out.extend([f0, f1, q0, q0, f1, q1]);
    out.extend([q2, q3, f2, f2, q3, f3]);
    out.extend([f0, q0, f2, f2, q0, q2]);
    out.extend([q1, f1, q3, q3, f1, f3]);
    out
}

fn append_segment(
    triangles: &mut Vec<CoverageTriangle>,
    triangles_left: &mut usize,
    size: u32,
    runtime: ObliqueRuntime,
    previous: P,
    current: P,
) -> Option<()> {
    let mesh = line_to_mesh(
        size,
        runtime.k,
        runtime.inverse_scale,
        [previous.x, previous.y],
        [current.x, current.y],
    );
    let vertices = make_triangles(&mesh.corners);
    if vertices.iter().flatten().any(|value| !value.is_finite()) {
        return None;
    }
    let added = vertices.len() / 3;
    *triangles_left = triangles_left.checked_sub(added)?;
    for chunk in vertices.as_chunks::<3>().0 {
        triangles.push(CoverageTriangle {
            vertices: chunk.map(|[x, y, coverage]| CoverageVertex { x, y, coverage }),
        });
    }
    Some(())
}

fn coverage_mesh(
    triangles: Vec<CoverageTriangle>,
    sample_ends: Vec<usize>,
    terminal_start: usize,
) -> CoverageMesh {
    let mut bounds: Option<BoundingBox> = None;
    for vertex in triangles.iter().flat_map(|triangle| &triangle.vertices) {
        let x = f64::from(vertex.x);
        let y = f64::from(vertex.y);
        let bounds = bounds.get_or_insert(BoundingBox {
            x_min: x,
            y_min: y,
            x_max: x,
            y_max: y,
        });
        bounds.x_min = bounds.x_min.min(x);
        bounds.y_min = bounds.y_min.min(y);
        bounds.x_max = bounds.x_max.max(x);
        bounds.y_max = bounds.y_max.max(y);
    }
    CoverageMesh {
        terminal_end: triangles.len(),
        triangles,
        sample_ends,
        terminal_start,
        bounds,
    }
}

/// Run native RTV1 AddPoint geometry over a bounded V1 source callback stream.
pub(super) fn prepare_addpoint_stream_with_boundaries(
    callbacks: &[(P, P)],
    size: u32,
    runtime: ObliqueRuntime,
    sample_end_callbacks: &[usize],
    terminal_start_callback: usize,
) -> Option<CoverageMesh> {
    if callbacks.len() > MAX_PATH_SAMPLES
        || sample_end_callbacks.windows(2).any(|w| w[0] > w[1])
        || sample_end_callbacks
            .iter()
            .any(|&end| end > callbacks.len())
        || terminal_start_callback > callbacks.len()
        || !runtime.k.is_finite()
        || runtime
            .inverse_scale
            .iter()
            .any(|value| !value.is_finite() || *value == 0.0)
    {
        return None;
    }
    let mut triangles = Vec::new();
    let mut triangles_left = MAX_OUTPUT_TRIANGLES;
    let mut sample_ends = Vec::with_capacity(sample_end_callbacks.len());
    let mut boundary_index = 0;
    let mut terminal_start = (terminal_start_callback == 0).then_some(0);
    while sample_end_callbacks.get(boundary_index) == Some(&0) {
        sample_ends.push(0);
        boundary_index += 1;
    }
    for (index, &(previous, current)) in callbacks.iter().enumerate() {
        if !previous.x.is_finite()
            || !previous.y.is_finite()
            || !current.x.is_finite()
            || !current.y.is_finite()
        {
            return None;
        }
        append_segment(
            &mut triangles,
            &mut triangles_left,
            size,
            runtime,
            previous,
            current,
        )?;
        let callback_end = index + 1;
        if callback_end == terminal_start_callback {
            terminal_start = Some(triangles.len());
        }
        while sample_end_callbacks.get(boundary_index) == Some(&callback_end) {
            sample_ends.push(triangles.len());
            boundary_index += 1;
        }
    }
    if boundary_index != sample_end_callbacks.len() {
        return None;
    }
    Some(coverage_mesh(triangles, sample_ends, terminal_start?))
}

/// Reconstruct the captured V4 saved redraw for explicit saved/runtime state.
/// Inputs outside the measured finite numeric domain or the documented
/// allocation budget are rejected as `None` rather than producing partial
/// geometry.
#[cfg(test)]
fn prepare(input: ObliqueInput<'_>) -> Option<CoverageMesh> {
    let mut triangles_left = MAX_OUTPUT_TRIANGLES;
    prepare_bounded(input, &mut triangles_left)
}

fn prepare_bounded(input: ObliqueInput<'_>, triangles_left: &mut usize) -> Option<CoverageMesh> {
    if input.points.len() < 2
        || input.points.len() > MAX_INPUT_POINTS
        || input
            .points
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
        || !input.size.is_finite()
        || input.size < 0.0
        || input.size >= 4_294_967_296.0
        || !input.runtime.k.is_finite()
        || input
            .runtime
            .inverse_scale
            .iter()
            .any(|v| !v.is_finite() || *v == 0.0)
    {
        return None;
    }
    // Native RedrawPen executes FCVTZU W9,S0 at 0x409e4. For the accepted
    // finite nonnegative f32 range, Rust's saturating float-to-u32 cast has
    // the same truncation result. The same value is later stored as RT size.
    let stored_size = input.size as u32;
    let (saved_paths, terminal) = saved_redraw_paths(input, *triangles_left)?;
    let mut triangles = Vec::new();
    let mut sample_ends = Vec::with_capacity(saved_paths.len());
    let mut append_path = |triangles: &mut Vec<CoverageTriangle>, path: &[P]| {
        let Some(mut previous) = path.first().copied() else {
            return Some(());
        };
        for &current in path {
            append_segment(
                triangles,
                triangles_left,
                stored_size,
                input.runtime,
                previous,
                current,
            )?;
            previous = current;
        }
        Some(())
    };
    for path in &saved_paths {
        append_path(&mut triangles, path)?;
        sample_ends.push(triangles.len());
    }
    let terminal_start = triangles.len();
    if triangles.is_empty() && terminal.len() == 1 {
        // When the first redrawLine is rejected as a short move, RedrawPen
        // leaves RTV1's previous XY at the initial source point. endPen then
        // emits only the final point, so AddPoint connects those two points.
        append_segment(
            &mut triangles,
            triangles_left,
            stored_size,
            input.runtime,
            input.points[0],
            terminal[0],
        )?;
    } else {
        append_path(&mut triangles, &terminal)?;
    }
    Some(coverage_mesh(triangles, sample_ends, terminal_start))
}

#[cfg(test)]
pub(super) fn triangle_stream_digest(mesh: &CoverageMesh) -> String {
    super::float_stream_sha256(
        mesh.triangles
            .iter()
            .flat_map(|t| t.vertices)
            .flat_map(|v| [v.x, v.y, v.coverage]),
    )
}

#[cfg(test)]
mod admission_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asymmetric_segment_reproduces_native_triangle_stream() {
        let segment = (
            P { x: 3.25, y: -8.5 },
            P {
                x: -7.75,
                y: -1.125,
            },
        );
        let runtime = ObliqueRuntime {
            k: 0.37,
            inverse_scale: [0.75, 1.3],
        };
        let mesh =
            prepare_addpoint_stream_with_boundaries(&[segment], 13, runtime, &[1], 1).unwrap();
        assert_eq!(
            triangle_stream_digest(&mesh),
            "168bf95b23e4f7981126033e84b859153a224743f1c48c72f99449043df4c662"
        );
    }

    #[test]
    fn native_redraw_boundaries_and_vertices_depend_on_curve_and_scale() {
        let points = [(10.0, 20.0), (18.0, 25.0), (26.0, 20.0)].map(|(x, y)| P { x, y });
        for (curve, size, inverse_scale, sample_ends, terminal, digest) in [
            (
                true,
                4.0,
                [1.0, 1.0],
                [0, 168],
                168..304,
                "104b086716ec2031e40e3d679d450b705a73fd369c71ef44d658b8d794c4da2d",
            ),
            (
                false,
                0.75,
                [2.0, 0.5],
                [148, 296],
                296..304,
                "463cb869b45c55f56836730ae4850a7970464efdbbbda3d6525816bae2c8f959",
            ),
        ] {
            let runtime = ObliqueRuntime {
                k: DEFAULT_K,
                inverse_scale,
            };
            let mesh = prepare(ObliqueInput {
                points: &points,
                size,
                curve_enabled: curve,
                tool_type: 0,
                tolerance: 0.0,
                runtime,
            })
            .unwrap();
            assert_eq!(mesh.sample_ends, sample_ends);
            assert_eq!(mesh.terminal_start..mesh.terminal_end, terminal);
            assert_eq!(triangle_stream_digest(&mesh), digest);
        }
    }

    #[test]
    fn repeated_points_before_a_long_move_preserve_native_replay_boundaries() {
        let mut points = [P { x: 5.0, y: 9.0 }; 6];
        points[5].x = 100.0;
        let runtime = ObliqueRuntime {
            k: DEFAULT_K,
            inverse_scale: [1.0, 1.0],
        };
        let mesh = prepare(ObliqueInput {
            points: &points,
            size: 4.0,
            curve_enabled: true,
            tool_type: 1,
            tolerance: 0.0,
            runtime,
        })
        .unwrap();
        assert_eq!(mesh.sample_ends, [0, 0, 0, 8, 346]);
        assert_eq!(mesh.terminal_start..mesh.terminal_end, 346..702);
        assert_eq!(
            triangle_stream_digest(&mesh),
            "787cf049da66d61f8ca6c716213131c84eeca0112a2554a95c99b11f21e57174"
        );
    }

    #[test]
    fn rejects_malformed_contexts_and_geometry_without_partial_output() {
        let points = [P { x: 0.0, y: 0.0 }, P { x: 8.0, y: 2.0 }];
        let base = ObliqueInput {
            points: &points,
            size: 4.0,
            curve_enabled: true,
            tool_type: 0,
            tolerance: 0.0,
            runtime: ObliqueRuntime {
                k: DEFAULT_K,
                inverse_scale: [1.0, 1.0],
            },
        };
        for tolerance in [-1.0, f32::INFINITY, f32::NAN] {
            assert!(prepare(ObliqueInput { tolerance, ..base }).is_none());
        }
        assert!(
            prepare(ObliqueInput {
                size: f32::NAN,
                ..base
            })
            .is_none()
        );
        assert!(prepare(ObliqueInput { size: -1.0, ..base }).is_none());
        assert!(
            prepare(ObliqueInput {
                size: 4_294_967_296.0,
                ..base
            })
            .is_none()
        );
        assert!(
            prepare(ObliqueInput {
                runtime: ObliqueRuntime {
                    k: f32::INFINITY,
                    inverse_scale: [1.0, 1.0]
                },
                ..base
            })
            .is_none()
        );
        assert!(
            prepare(ObliqueInput {
                runtime: ObliqueRuntime {
                    k: DEFAULT_K,
                    inverse_scale: [1.0, 0.0]
                },
                ..base
            })
            .is_none()
        );
        let nonfinite = [
            P { x: 0.0, y: 0.0 },
            P {
                x: f32::INFINITY,
                y: 1.0,
            },
        ];
        assert!(
            prepare(ObliqueInput {
                points: &nonfinite,
                ..base
            })
            .is_none()
        );
        let huge = [
            P { x: 0.0, y: 0.0 },
            P {
                x: f32::MAX,
                y: -f32::MAX,
            },
        ];
        assert!(
            prepare(ObliqueInput {
                points: &huge,
                ..base
            })
            .is_none()
        );
    }

    #[test]
    fn zero_length_cubic_uses_native_terminal_endpoint_fallback() {
        let point = P { x: 17.0, y: 23.0 };
        let mut remaining = 1;
        let path = Cubic::new([point; 4]);
        let samples = cubic_samples(&path, point, 4.0, &mut remaining).unwrap();
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].x.to_bits(), point.x.to_bits());
        assert_eq!(samples[0].y.to_bits(), point.y.to_bits());
        assert_eq!(remaining, 0);
    }
}
