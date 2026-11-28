//! Typed numeric core for the selected Montblanc calligraphy V1 path.
//!
//! Inputs distinguish saved history from drawable state retained by the
//! reused native object. Model admission is kept separate from numeric replay.

use super::path::{Cubic, P, Quad};

const MAX_MODEL_POINTS: usize = 65_536;
const MAX_MODEL_ADD_POINTS: usize = 100_000;
const MAX_MODEL_TRIANGLES: usize = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct NibState {
    pub(super) angle_degrees: f32,
    /// Retained drawable members +276/+280 in native order (sine, cosine).
    /// `drawPoint` writes these into Vector4 in reverse order.
    pub(super) direction: [f32; 2],
    pub(super) initial_pending: bool,
    pub(super) movement_armed: bool,
}

/// Saved-history state consumed by the historical RedrawPen loop. The final
/// MotionEvent and endPen path are intentionally supplied separately.
#[derive(Clone, Copy, Debug)]
pub(super) struct SavedHistoryState {
    pub(super) nib: NibState,
    pub(super) accepted: P,
    pub(super) start: P,
    pub(super) control: P,
    /// Retained drawable midpoint (+104/+108), updated by cubic endPen.
    pub(super) midpoint: P,
}

#[derive(Clone, Debug)]
pub(super) struct SavedHistoryOutput {
    /// Vector4(X, Y, cos(angle), sin(angle)) calls emitted by history redraw.
    pub(super) vectors: Vec<[f32; 4]>,
    /// Exclusive emitted-vector count after each supplied historical point.
    pub(super) sample_ends: Vec<usize>,
    pub(super) state: SavedHistoryState,
}

#[derive(Clone, Debug)]
pub(super) struct EndPenOutput {
    pub(super) vectors: Vec<[f32; 4]>,
    pub(super) state: SavedHistoryState,
}

/// Required saved ObjectStroke channels. Optional stylus arrays are kept as
/// supplied; Base MotionEvent pairs tilt and orientation, zeroing both unless
/// both arrays exist.
#[derive(Clone, Copy)]
pub(super) struct SavedObjectStrokeInput<'a> {
    pub(super) points: &'a [[f32; 2]],
    pub(super) pressures: &'a [f32],
    pub(super) timestamps: &'a [i32],
    pub(super) tilt: Option<&'a [f32]>,
    pub(super) orientation: Option<&'a [f32]>,
    pub(super) pen_size: f32,
    /// Enabled native fixed-width style value, before RTV1's minimum of 1.
    pub(super) fixed_width: Option<f32>,
}

/// Result of adapting one saved Model stroke through the MotionEvent history
/// and terminal event split used by the Calligraphy GLV1 wrapper.
pub(super) struct SavedObjectStrokeOutput {
    pub(super) history: Option<SavedHistoryOutput>,
    /// Combined actual AddPoint input records, with the common point extent.
    pub(super) vectors: Vec<[f32; 4]>,
    /// Common AddPoint extent for every history and terminal vector.
    pub(super) extent: f32,
    pub(super) final_state: SavedHistoryState,
}

/// Per-stroke AddPoint members retained by the RTV1 drawable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AddPointState {
    pub(super) center: [f32; 2],
    pub(super) initial_edge: bool,
    pub(super) previous_edges: [[[f32; 2]; 2]; 3],
}

impl AddPointState {
    pub(super) const fn fresh() -> Self {
        Self {
            center: [0.0; 2],
            initial_edge: true,
            previous_edges: [[[0.0; 2]; 2]; 3],
        }
    }
}

/// Complete explicit state needed to adapt a saved stroke into RTV1 meshes.
#[derive(Clone, Copy, Debug)]
pub(super) struct CalligraphyState {
    pub(super) saved: SavedHistoryState,
    pub(super) add_point: AddPointState,
}

impl CalligraphyState {
    pub(super) const fn fresh() -> Self {
        let zero = P { x: 0.0, y: 0.0 };
        Self {
            saved: SavedHistoryState {
                nib: NibState::fresh(),
                accepted: zero,
                start: zero,
                control: zero,
                midpoint: zero,
            },
            add_point: AddPointState::fresh(),
        }
    }
}

pub(super) struct SavedObjectStrokeMeshOutput {
    pub(super) buffers: MeshBuffers,
    pub(super) sample_ends: Vec<[usize; 3]>,
    pub(super) terminal_start: [usize; 3],
    pub(super) terminal_end: [usize; 3],
    pub(super) state: CalligraphyState,
}

/// Per-Drawing state for the cached Calligraphy V1 drawable. Keep one session
/// for each native Drawing and exact pen identity; the caller owns that key.
/// An unsupported Calligraphy stroke poisons the session because silently
/// restarting from constructor defaults would lose retained native state.
pub(crate) struct CalligraphySession {
    state: Option<CalligraphyState>,
}

impl CalligraphySession {
    pub(crate) const fn new() -> Self {
        Self {
            state: Some(CalligraphyState::fresh()),
        }
    }

    pub(crate) fn reset(&mut self) {
        self.state = Some(CalligraphyState::fresh());
    }

    #[cfg(test)]
    pub(crate) fn is_valid(&self) -> bool {
        self.state.is_some()
    }
}

/// A Calligraphy model stroke either does not belong to this renderer, cannot
/// be admitted without losing source or retained-state semantics, or produced
/// a native typed mesh.
pub(crate) enum CalligraphyAdmission {
    NotCalligraphy,
    // Keep failure classification for tests/future diagnostics; render fallback
    // currently has no diagnostic sink for exposing it.
    #[cfg_attr(not(test), allow(dead_code))]
    Unsupported(CalligraphyUnsupported),
    Mesh(CalligraphyModelMesh),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CalligraphyUnsupported {
    MissingIdentity,
    InvalidSession,
    UnsupportedStrokeType,
    MissingStyle,
    InvalidChannels,
    EmptyGeometry,
    InvalidCoordinates,
    BudgetExceeded,
}

/// Output needed by the rendering adapter and replay/export sample mapping.
pub(crate) struct CalligraphyModelMesh {
    pub(crate) buffers: MeshBuffers,
    /// Exclusive triangle counts in [core, fringe A, fringe B] after each
    /// source-history sample. Keep native lane ordering in each replay step.
    pub(crate) sample_ends: Vec<[usize; 3]>,
    /// Lane-local triangle interval emitted by terminal `endPen`.
    pub(crate) terminal_start: [usize; 3],
    pub(crate) terminal_end: [usize; 3],
    pub(crate) rgb: [u8; 3],
}

const CALLIGRAPHY_PEN_NAME: &str =
    "com.samsung.android.sdk.pen.pen.preload.MontblancCalligraphyPen";

/// Admit one parsed stroke into this Drawing's Calligraphy drawable. On
/// unsupported matching input the retained state is discarded and stays
/// invalid until the owner creates a new Drawing session.
pub(crate) fn prepare_model_stroke(
    session: &mut CalligraphySession,
    stroke: &crate::Stroke,
) -> CalligraphyAdmission {
    let Some(rendering) = stroke.rendering.as_ref() else {
        session.state = None;
        return CalligraphyAdmission::Unsupported(CalligraphyUnsupported::MissingIdentity);
    };
    match rendering.pen_name.as_deref() {
        Some(name) if name != CALLIGRAPHY_PEN_NAME => return CalligraphyAdmission::NotCalligraphy,
        Some(_) => {}
        None => {
            session.state = None;
            return CalligraphyAdmission::Unsupported(CalligraphyUnsupported::MissingIdentity);
        }
    }
    let Some(mut state) = session.state else {
        return CalligraphyAdmission::Unsupported(CalligraphyUnsupported::InvalidSession);
    };

    // Drawing applies advanced settings, but selected V1 uses the fixed table
    // version and the saved geometry path does not read the parsed base value.
    if !matches!(rendering.style.stroke_type_raw, None | Some(0))
        || !matches!(rendering.style.color_type_raw, None | Some(0))
    {
        session.state = None;
        return CalligraphyAdmission::Unsupported(CalligraphyUnsupported::UnsupportedStrokeType);
    }

    // Native ObjectStroke defaults from the empty flexible-property record:
    // Pen size reads 0.0 (then Pen::SetSize clamps it to 0.4), and ARGB reads
    // opaque black. Keep the explicit name requirement above because a null
    // pen name cannot select this plugin in Drawing.
    let pen_size = rendering.style.pen_size.unwrap_or(0.0);
    let argb = rendering.style.color_argb.unwrap_or(0xff00_0000);
    if !pen_size.is_finite() {
        session.state = None;
        return CalligraphyAdmission::Unsupported(CalligraphyUnsupported::MissingStyle);
    }
    let fixed_width = if rendering.properties.fixed_width {
        let Some(width) = rendering.style.fixed_width else {
            session.state = None;
            return CalligraphyAdmission::Unsupported(CalligraphyUnsupported::MissingStyle);
        };
        if !width.is_finite() {
            session.state = None;
            return CalligraphyAdmission::Unsupported(CalligraphyUnsupported::MissingStyle);
        }
        Some(width)
    } else {
        None
    };

    if stroke.points.is_empty() {
        session.state = None;
        return CalligraphyAdmission::Unsupported(CalligraphyUnsupported::EmptyGeometry);
    }
    let count = stroke.points.len();
    if count > MAX_MODEL_POINTS {
        session.state = None;
        return CalligraphyAdmission::Unsupported(CalligraphyUnsupported::BudgetExceeded);
    }
    if stroke.pressures.len() != count || stroke.timestamps.len() != count {
        session.state = None;
        return CalligraphyAdmission::Unsupported(CalligraphyUnsupported::InvalidChannels);
    }
    let points = stroke
        .points
        .iter()
        .map(|point| [point.x as f32, point.y as f32])
        .collect::<Vec<_>>();
    let pressures = stroke
        .pressures
        .iter()
        .map(|&value| value as f32)
        .collect::<Vec<_>>();
    let timestamps = stroke
        .timestamps
        .iter()
        .map(|&value| i32::try_from(value))
        .collect::<Result<Vec<_>, _>>();
    let tilt = (!stroke.tilts.is_empty()).then(|| {
        stroke
            .tilts
            .iter()
            .map(|&value| value as f32)
            .collect::<Vec<_>>()
    });
    let orientation = (!stroke.orientations.is_empty()).then(|| {
        stroke
            .orientations
            .iter()
            .map(|&value| value as f32)
            .collect::<Vec<_>>()
    });
    let Some(timestamps) = timestamps.ok() else {
        session.state = None;
        return CalligraphyAdmission::Unsupported(CalligraphyUnsupported::InvalidChannels);
    };
    if (tilt.as_ref().is_some_and(|values| values.len() != count)
        || orientation
            .as_ref()
            .is_some_and(|values| values.len() != count))
        || pressures.iter().any(|value| !value.is_finite())
        || tilt
            .iter()
            .flatten()
            .chain(orientation.iter().flatten())
            .any(|value| !value.is_finite())
    {
        session.state = None;
        return CalligraphyAdmission::Unsupported(CalligraphyUnsupported::InvalidChannels);
    }
    if points.iter().flatten().any(|value| !value.is_finite()) {
        session.state = None;
        return CalligraphyAdmission::Unsupported(CalligraphyUnsupported::InvalidCoordinates);
    }

    let input = SavedObjectStrokeInput {
        points: &points,
        pressures: &pressures,
        timestamps: &timestamps,
        tilt: tilt.as_deref(),
        orientation: orientation.as_deref(),
        // The inherited native Pen::SetSize clamps before RedrawPen reads it.
        pen_size: pen_size.clamp(0.4, 800.0),
        fixed_width,
    };
    let Some(output) = saved_object_stroke_mesh_bounded(input, state, MAX_MODEL_ADD_POINTS) else {
        session.state = None;
        return CalligraphyAdmission::Unsupported(CalligraphyUnsupported::BudgetExceeded);
    };
    state = output.state;
    session.state = Some(state);
    CalligraphyAdmission::Mesh(CalligraphyModelMesh {
        buffers: output.buffers,
        sample_ends: output.sample_ends,
        terminal_start: output.terminal_start,
        terminal_end: output.terminal_end,
        rgb: [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8],
    })
}

/// Adapt the saved object's source arrays to Base MotionEvent history plus its
/// separate terminal event. Callers must supply the drawable's retained state;
/// this function does not assume every saved record starts from a new drawable.
#[cfg(test)]
pub(super) fn saved_object_stroke_redraw(
    input: SavedObjectStrokeInput<'_>,
    retained: SavedHistoryState,
) -> Option<SavedObjectStrokeOutput> {
    let mut remaining_add_points = usize::MAX;
    saved_object_stroke_redraw_bounded(input, retained, &mut remaining_add_points)
}

fn saved_object_stroke_redraw_bounded(
    input: SavedObjectStrokeInput<'_>,
    retained: SavedHistoryState,
    remaining_add_points: &mut usize,
) -> Option<SavedObjectStrokeOutput> {
    let count = input.points.len();
    if count == 0
        || input.pressures.len() != count
        || input.timestamps.len() != count
        || input.tilt.is_some_and(|values| values.len() != count)
        || input
            .orientation
            .is_some_and(|values| values.len() != count)
        || !input.pen_size.is_finite()
        || input.pen_size < 0.0
        || input.fixed_width.is_some_and(|width| !width.is_finite())
    {
        return None;
    }
    let paired_stylus = input.tilt.is_some() && input.orientation.is_some();
    let history = if count > 1 {
        let history_rows: Vec<[f32; 3]> = input.points[..count - 1]
            .iter()
            .enumerate()
            .map(|(index, point)| {
                let orientation = if paired_stylus {
                    input.orientation.expect("paired optional channel")[index]
                } else {
                    0.0
                };
                [point[0], point[1], orientation]
            })
            .collect();
        let prepared = prepare_saved_history(&history_rows, retained)?;
        Some(saved_history_vectors_bounded(
            &history_rows,
            prepared,
            remaining_add_points,
        )?)
    } else {
        None
    };
    let terminal = if let Some(history) = &history {
        Some(terminal_end_pen_vectors_bounded(
            history.state,
            P {
                x: input.points[count - 1][0],
                y: input.points[count - 1][1],
            },
            input.pen_size,
            remaining_add_points,
        )?)
    } else {
        None
    };
    let mut vectors = Vec::new();
    if let Some(history) = &history {
        vectors.extend(history.vectors.iter().copied());
    }
    if let Some(terminal) = &terminal {
        vectors.extend(terminal.vectors.iter().copied());
    }
    let extent = input
        .fixed_width
        .map_or((input.pen_size * 0.5).max(1.0), |width| width.max(1.0));
    let final_state = terminal
        .as_ref()
        .map_or(retained, |terminal| terminal.state);
    Some(SavedObjectStrokeOutput {
        history,
        vectors,
        extent,
        final_state,
    })
}

/// Apply RedrawPen's per-invocation initialization before its historical
/// sample loop. The drawable retains nib controls/orientation across reuse,
/// while accepted/start coordinates and the two lifecycle flags are reset
/// from the first saved record.
pub(super) fn prepare_saved_history(
    history: &[[f32; 3]],
    mut state: SavedHistoryState,
) -> Option<SavedHistoryState> {
    let first = history.first()?;
    state.accepted = P {
        x: first[0],
        y: first[1],
    };
    state.start = state.accepted;
    state.nib.initial_pending = true;
    state.nib.movement_armed = true;
    Some(state)
}

/// Reconstruct the separate terminal endPen sampling loop from retained
/// drawable state and the final event endpoint. Its repeat scale uses full
/// pen size; each emitted drawPoint uses half size and retains nib direction.
#[cfg(test)]
pub(super) fn terminal_end_pen_vectors(
    state: SavedHistoryState,
    endpoint: P,
    pen_size: f32,
) -> Option<EndPenOutput> {
    let mut remaining_add_points = usize::MAX;
    terminal_end_pen_vectors_bounded(state, endpoint, pen_size, &mut remaining_add_points)
}

fn terminal_end_pen_vectors_bounded(
    mut state: SavedHistoryState,
    endpoint: P,
    pen_size: f32,
    remaining_add_points: &mut usize,
) -> Option<EndPenOutput> {
    if !pen_size.is_finite() || pen_size < 0.0 {
        return None;
    }
    if state.nib.initial_pending {
        if *remaining_add_points == 0 {
            return None;
        }
        *remaining_add_points -= 1;
        return Some(EndPenOutput {
            vectors: vec![[
                state.accepted.x,
                state.accepted.y,
                state.nib.direction[1],
                state.nib.direction[0],
            ]],
            state,
        });
    }
    let midpoint = if state.nib.movement_armed {
        // Native endPen replaces the retained midpoint with the terminal
        // control/end midpoint before cubic subdivision.
        let midpoint = state.control.mid(endpoint);
        state.midpoint = midpoint;
        Some(midpoint)
    } else {
        None
    };
    let path = if state.nib.movement_armed {
        let midpoint = midpoint?;
        TerminalPath::Cubic(Cubic::new([state.start, state.control, midpoint, endpoint]))
    } else {
        TerminalPath::Quadratic(Quad::new(state.start, state.control, endpoint))
    };
    let length = path.length();
    if !length.is_finite() || length < 0.0 {
        return None;
    }
    let count = repeat_count(length, pen_size)?;
    let emitted = if length > 0.0 { count as usize } else { 0 };
    if emitted > *remaining_add_points {
        return None;
    }
    *remaining_add_points -= emitted;
    let mut vectors = Vec::new();
    let mut distance = 0.0_f32;
    let step = length / count as f32;
    for _ in 0..count {
        // SmPath::getPosTan returns false for an empty subdivision list.
        if length == 0.0 {
            break;
        }
        let position = path.at(distance)?;
        vectors.push([
            position.x,
            position.y,
            state.nib.direction[1],
            state.nib.direction[0],
        ]);
        distance += step;
    }
    Some(EndPenOutput { vectors, state })
}

enum TerminalPath {
    Quadratic(Quad),
    Cubic(Cubic),
}

impl TerminalPath {
    fn length(&self) -> f32 {
        match self {
            Self::Quadratic(path) => path.length,
            Self::Cubic(path) => path.length,
        }
    }

    fn at(&self, distance: f32) -> Option<P> {
        match self {
            Self::Quadratic(path) if path.length > 0.0 => Some(path.at(distance)),
            Self::Cubic(path) if !path.is_empty() => Some(path.at(distance)),
            _ => None,
        }
    }
}

/// Reconstruct the finite history-to-AddPoint sampling stage. `history` starts
/// with the event's first historical record; the native loop skips that first
/// record and consumes the rest. The current event/endPen path is separate.
#[cfg(test)]
pub(super) fn saved_history_vectors(
    history: &[[f32; 3]],
    state: SavedHistoryState,
) -> Option<SavedHistoryOutput> {
    let mut remaining_add_points = usize::MAX;
    saved_history_vectors_bounded(history, state, &mut remaining_add_points)
}

fn saved_history_vectors_bounded(
    history: &[[f32; 3]],
    mut state: SavedHistoryState,
    remaining_add_points: &mut usize,
) -> Option<SavedHistoryOutput> {
    if history.is_empty() {
        return None;
    }
    let mut output = SavedHistoryOutput {
        vectors: Vec::new(),
        sample_ends: Vec::with_capacity(history.len().saturating_sub(1)),
        state,
    };
    let mut redrew_line = false;
    for &[x, y, orientation] in history.iter().skip(1) {
        let current = P { x, y };
        let dx = (x - state.accepted.x).abs();
        let dy = (y - state.accepted.y).abs();
        if dx < 1.5 && dy < 1.5 {
            output.sample_ends.push(output.vectors.len());
            continue;
        }
        redrew_line = true;
        if !state.nib.movement_armed {
            state.nib.movement_armed = true;
        } else if state.nib.initial_pending {
            state.control = current;
            state.nib.angle_degrees = orientation_target(orientation);
            state.nib.initial_pending = false;
            state.nib.movement_armed = false;
        } else {
            let midpoint = state.control.mid(current);
            let path = Quad::new(state.start, state.control, midpoint);
            if path.length.is_finite() && path.length >= 0.0 {
                let target = orientation_target(orientation);
                let (next_angle, repeat_angle) = advance_angle(state.nib.angle_degrees, target);
                let count = repeat_count(path.length, repeat_angle)?;
                let emitted = if path.length > 0.0 {
                    count as usize + 1
                } else {
                    1
                };
                if emitted > *remaining_add_points {
                    return None;
                }
                *remaining_add_points -= emitted;
                let distance_step = path.length / count as f32;
                let angle_step = (next_angle - state.nib.angle_degrees) / count as f32;
                let mut distance = 0.0_f32;
                let mut angle = state.nib.angle_degrees;
                let mut last_direction = state.nib.direction;
                if path.length == 0.0 {
                    // Inferred from RedrawLine control flow: sincos runs once,
                    // empty SmPath makes getPosTan fail, and midpoint
                    // drawPoint remains.
                    last_direction = direction_for_angle(angle);
                } else {
                    for _ in 0..count {
                        if distance > path.length {
                            break;
                        }
                        let position = path.at(distance);
                        last_direction = direction_for_angle(angle);
                        output.vectors.push([
                            position.x,
                            position.y,
                            last_direction[0],
                            last_direction[1],
                        ]);
                        state.nib.direction = [last_direction[1], last_direction[0]];
                        state.start = position;
                        distance += distance_step;
                        angle += angle_step;
                    }
                }
                output
                    .vectors
                    .push([midpoint.x, midpoint.y, last_direction[0], last_direction[1]]);
                state.nib.angle_degrees = next_angle;
                state.nib.direction = [last_direction[1], last_direction[0]];
            }
            state.control = current;
            state.nib.movement_armed = false;
        }
        state.accepted = current;
        output.sample_ends.push(output.vectors.len());
    }
    // A history record rejected by the 1.5-pixel gate returns before the
    // midpoint epilogue, so +104 stays retained. An admitted redrawLine
    // epilogue copies its accepted position into midpoint (+104) and path
    // start (+88).
    if redrew_line {
        state.midpoint = state.start;
    }
    output.state = state;
    Some(output)
}

fn direction_for_angle(angle_degrees: f32) -> [f32; 2] {
    let radians = angle_degrees as f64 * std::f64::consts::PI / 180.0;
    [radians.cos() as f32, radians.sin() as f32]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MeshRect {
    /// Four ordered corners from the native AddPoint call.
    pub(super) corners: [[f32; 2]; 4],
}

/// Numeric inputs read by one RTV1 `AddPoint` call. These include its separate
/// near-zero gate center, initial-edge flag, and three cached edge pairs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AddPointInput {
    pub(super) vector: [f32; 4],
    pub(super) extent: f32,
    pub(super) gate_center: [f32; 2],
    pub(super) initial_edge: bool,
    pub(super) previous_edges: [[[f32; 2]; 2]; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AddPointGeometry {
    pub(super) buffers: [MeshBuffer; 5],
    pub(super) rectangles: [MeshRect; 5],
    pub(super) next_edges: [[[f32; 2]; 2]; 3],
}

/// Reconstruct RTV1::AddPoint's gate and its core/fringe Rect arguments.
/// Previous centers and the cached fringe edges are explicit runtime inputs.
pub(super) fn add_point(input: AddPointInput) -> Option<AddPointGeometry> {
    let [x, y, signed_x, signed_y] = input.vector;
    let extent = input.extent.max(1.0);
    if !input.initial_edge {
        let dx = x - input.gate_center[0];
        let dy = y - input.gate_center[1];
        let distance_squared = dx.mul_add(dx, dy * dy);
        if distance_squared.sqrt() < f32::from_bits(0x3400_0000) {
            return None;
        }
    }
    let current = [
        [(-signed_x).mul_add(extent, x), signed_y.mul_add(extent, y)],
        [signed_x.mul_add(extent, x), (-signed_y).mul_add(extent, y)],
    ];
    let previous_core = if input.initial_edge {
        current
    } else {
        input.previous_edges[0]
    };
    let (normal, tangent) = if input.initial_edge {
        let diagonal = f32::from_bits(0x4010_d067);
        ([diagonal, diagonal], [diagonal, diagonal])
    } else {
        let dx = x - input.gate_center[0];
        let dy = y - input.gate_center[1];
        let normal_length = dy.mul_add(dy, dx * dx).sqrt();
        let tangent_length = dx.mul_add(dx, dy * dy).sqrt();
        let normal_inverse = 1.0_f32 / normal_length;
        let tangent_inverse = 1.0_f32 / tangent_length;
        let scale = 3.2_f32;
        (
            [
                (-dy * normal_inverse) * scale,
                (dx * normal_inverse) * scale,
            ],
            [
                (-dx * tangent_inverse) * scale,
                (-dy * tangent_inverse) * scale,
            ],
        )
    };
    let upper = current[0];
    let lower = current[1];
    let upper_plus = [upper[0] + normal[0], upper[1] + normal[1]];
    let upper_minus = [upper[0] - normal[0], upper[1] - normal[1]];
    let lower_minus = [lower[0] - normal[0], lower[1] - normal[1]];
    let lower_plus = [lower[0] + normal[0], lower[1] + normal[1]];
    let upper_tangent_minus = [upper[0] - tangent[0], upper[1] - tangent[1]];
    let upper_tangent_plus = [upper[0] + tangent[0], upper[1] + tangent[1]];
    let lower_tangent_minus = [lower[0] - tangent[0], lower[1] - tangent[1]];
    let lower_tangent_plus = [lower[0] + tangent[0], lower[1] + tangent[1]];
    let previous_lower = if input.initial_edge {
        [lower_minus, lower_plus]
    } else {
        input.previous_edges[1]
    };
    let previous_upper = if input.initial_edge {
        [upper_plus, upper_minus]
    } else {
        input.previous_edges[2]
    };
    Some(AddPointGeometry {
        buffers: [
            MeshBuffer::Core,
            MeshBuffer::FringeB,
            MeshBuffer::FringeB,
            MeshBuffer::FringeA,
            MeshBuffer::FringeA,
        ],
        rectangles: [
            MeshRect {
                corners: [previous_core[0], previous_core[1], current[0], current[1]],
            },
            MeshRect {
                corners: [
                    previous_upper[0],
                    previous_upper[1],
                    upper_plus,
                    upper_minus,
                ],
            },
            MeshRect {
                corners: [
                    previous_lower[0],
                    previous_lower[1],
                    lower_minus,
                    lower_plus,
                ],
            },
            MeshRect {
                corners: [upper_minus, upper_plus, lower_minus, lower_plus],
            },
            MeshRect {
                corners: [
                    upper_tangent_minus,
                    upper_tangent_plus,
                    lower_tangent_minus,
                    lower_tangent_plus,
                ],
            },
        ],
        next_edges: [
            current,
            [lower_minus, lower_plus],
            [upper_plus, upper_minus],
        ],
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MeshBuffer {
    Core,
    FringeA,
    FringeB,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MeshVertex {
    pub(crate) position: [f32; 2],
    pub(crate) coverage: [f32; 2],
}

/// Exact six-vertex sequence appended by one native RTV1::buildMesh call.
/// The constants are two-component shader coverage values, not alpha opacity.
pub(super) fn build_mesh(rect: MeshRect) -> [MeshVertex; 6] {
    let [a, b, c, d] = rect.corners;
    [
        MeshVertex {
            position: b,
            coverage: [0.0, 0.0],
        },
        MeshVertex {
            position: a,
            coverage: [0.0, 1.0],
        },
        MeshVertex {
            position: d,
            coverage: [1.0, 0.0],
        },
        MeshVertex {
            position: a,
            coverage: [0.0, 1.0],
        },
        MeshVertex {
            position: d,
            coverage: [1.0, 0.0],
        },
        MeshVertex {
            position: c,
            coverage: [1.0, 1.0],
        },
    ]
}

/// Three output buffers produced by the callback, in the order returned by
/// the native RTV1 object. Their different append counts are part of the
/// captured contract: core gets one Rect per AddPoint, each fringe gets two.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MeshBuffers {
    pub(crate) core: Vec<MeshVertex>,
    pub(crate) fringe_a: Vec<MeshVertex>,
    pub(crate) fringe_b: Vec<MeshVertex>,
}

impl MeshBuffers {
    pub(super) fn append(&mut self, buffer: MeshBuffer, rect: MeshRect) {
        let output = match buffer {
            MeshBuffer::Core => &mut self.core,
            MeshBuffer::FringeA => &mut self.fringe_a,
            MeshBuffer::FringeB => &mut self.fringe_b,
        };
        output.extend(build_mesh(rect));
    }
}

/// Adapt saved ObjectStroke channels and explicit retained drawable state to
/// the three Vector4 buffers produced by the native RTV1 AddPoint path.
#[cfg(test)]
pub(super) fn saved_object_stroke_mesh(
    input: SavedObjectStrokeInput<'_>,
    state: CalligraphyState,
) -> Option<SavedObjectStrokeMeshOutput> {
    saved_object_stroke_mesh_bounded(input, state, usize::MAX)
}

fn saved_object_stroke_mesh_bounded(
    input: SavedObjectStrokeInput<'_>,
    mut state: CalligraphyState,
    add_point_budget: usize,
) -> Option<SavedObjectStrokeMeshOutput> {
    if input.points.len() > MAX_MODEL_POINTS {
        return None;
    }
    let mut remaining_add_points = add_point_budget;
    if input.points.len() >= 2 {
        // RedrawPen starts each multi-record stroke at its first saved point,
        // rearms the initial edge, and retains RTV1's previous-edge cache.
        state.add_point.center = input.points[0];
        state.add_point.initial_edge = true;
    }
    let stroke = saved_object_stroke_redraw_bounded(input, state.saved, &mut remaining_add_points)?;
    let mut buffers = MeshBuffers::default();
    let mut triangle_count = 0usize;
    let mut lane_triangle_counts = [0usize; 3];
    let mut lane_prefixes = Vec::with_capacity(stroke.vectors.len() + 1);
    lane_prefixes.push(lane_triangle_counts);
    for vector in stroke.vectors.iter().copied() {
        let frame_input = AddPointInput {
            vector,
            extent: stroke.extent,
            gate_center: state.add_point.center,
            initial_edge: state.add_point.initial_edge,
            previous_edges: state.add_point.previous_edges,
        };
        let geometry = add_point(frame_input);
        if let Some(geometry) = geometry {
            for (buffer, rect) in geometry
                .buffers
                .iter()
                .copied()
                .zip(geometry.rectangles.iter().copied())
            {
                triangle_count = triangle_count.checked_add(2)?;
                if triangle_count > MAX_MODEL_TRIANGLES {
                    return None;
                }
                buffers.append(buffer, rect);
                let lane = match buffer {
                    MeshBuffer::Core => 0,
                    MeshBuffer::FringeA => 1,
                    MeshBuffer::FringeB => 2,
                };
                lane_triangle_counts[lane] += 2;
            }
            state.add_point.previous_edges = geometry.next_edges;
        }
        state.add_point.center = [vector[0], vector[1]];
        state.add_point.initial_edge = false;
        lane_prefixes.push(lane_triangle_counts);
    }
    state.saved = stroke.final_state;
    let terminal_start_vector = stroke
        .history
        .as_ref()
        .map_or(0, |history| history.vectors.len());
    let sample_ends = stroke.history.as_ref().map_or_else(Vec::new, |history| {
        history
            .sample_ends
            .iter()
            .map(|&vector_end| lane_prefixes[vector_end])
            .collect()
    });
    let terminal_start = lane_prefixes[terminal_start_vector];
    let terminal_end = lane_prefixes[stroke.vectors.len()];
    Some(SavedObjectStrokeMeshOutput {
        buffers,
        sample_ends,
        terminal_start,
        terminal_end,
        state,
    })
}

impl NibState {
    /// GLV1 constructor defaults, as captured before the first RedrawPen.
    /// A cached drawable retains this state between records; RedrawPen rearms
    /// both lifecycle flags from each new source stroke. The pinned native
    /// constructor stores zero at GLV1+80 (0x1d7b0) and +272 (0x1d7e0).
    pub(super) const fn fresh() -> Self {
        Self {
            angle_degrees: 0.0,
            direction: [1.0, 0.0],
            initial_pending: false,
            movement_armed: false,
        }
    }
}

/// Apply the finite orientation conversion and fold used by redrawLine.
/// Multiplication rounds as f32 before widening for the division by pi.
pub(super) fn orientation_target(orientation_radians: f32) -> f32 {
    let degrees = (orientation_radians * 180.0_f32) as f64 / std::f64::consts::PI;
    let angle = degrees as f32;
    if (0.0..=180.0).contains(&angle) {
        90.0 - angle
    } else if (-180.0..0.0).contains(&angle) {
        -90.0 - angle
    } else {
        0.0
    }
}

/// Advance the smoothed nib angle and return the separate angle value passed
/// to getRepeat. The native helper uses min(old, next) for that argument.
pub(super) fn advance_angle(old: f32, target: f32) -> (f32, f32) {
    let next = if (old - target).abs() > 1.0 {
        let step = if target > old { 1.0 } else { -1.0 };
        let lower = if old > 0.0 { 0.0 } else { -90.0 };
        (old + step).max(lower)
    } else if old < target {
        target
    } else {
        old
    };
    (next, old.min(next))
}

/// Native getRepeat's piecewise scale uses its second numeric argument. The
/// saved redrawLine caller passes min(old_angle, next_angle); drawPoint extent
/// is computed independently from half the pen size.
pub(super) fn repeat_count(path_length: f32, second_argument: f32) -> Option<u32> {
    if !path_length.is_finite() || !second_argument.is_finite() {
        return None;
    }
    let scaled = if second_argument <= 5.0 {
        path_length * 0.5
    } else if second_argument <= 10.0 {
        path_length / 3.0
    } else if second_argument <= 15.0 {
        path_length * 0.25
    } else if second_argument <= 20.0 {
        path_length / 5.0
    } else if second_argument <= 30.0 {
        path_length * 0.125
    } else if second_argument <= 40.0 {
        path_length / 7.0
    } else if second_argument <= 55.0 {
        path_length / 9.0
    } else {
        path_length / 10.0
    };
    if scaled < 0.0 || scaled >= i32::MAX as f32 {
        return None;
    }
    Some((scaled.trunc() as u32).max(2) + 10)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        BoundingBox, Color, Point, Stroke, StrokeProperties, StrokeRendering, StrokeStyle,
    };
    use sha2::{Digest, Sha256};

    fn native_stroke(pen_size: f32, channels: &[[f32; 5]], timestamps: &[i64]) -> Stroke {
        let argb: u32 = 0x8011_2233;
        let points = channels
            .iter()
            .map(|&[x, y, ..]| Point {
                x: x.into(),
                y: y.into(),
            })
            .collect();
        let pressures = channels.iter().map(|row| f64::from(row[2])).collect();
        let tilts = channels.iter().map(|row| f64::from(row[3])).collect();
        let orientations = channels.iter().map(|row| f64::from(row[4])).collect();
        let timestamps = timestamps.to_vec();
        Stroke {
            rendering: Some(StrokeRendering {
                metadata: None,
                pen_name: Some(CALLIGRAPHY_PEN_NAME.into()),
                advanced_settings: None,
                tool_type_raw: 2,
                properties: StrokeProperties {
                    compressed: true,
                    replay_only: false,
                    stylus_channels: true,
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
                style: StrokeStyle {
                    color_argb: Some(argb),
                    pen_size: Some(pen_size),
                    stroke_type_raw: Some(0),
                    color_type_raw: Some(0),
                    ..StrokeStyle::default()
                },
            }),
            bbox: BoundingBox::default(),
            points,
            pressures,
            timestamps,
            tilts,
            orientations,
            color: Some(Color {
                r: (argb >> 16) as u8,
                g: (argb >> 8) as u8,
                b: argb as u8,
            }),
            pen_width: pen_size,
        }
    }

    fn first_native_stroke() -> Stroke {
        native_stroke(
            6.,
            &[
                [0., 0., 0.3, 0.1, 0.],
                [4., 1., 0.6, 0.2, 0.35],
                [9., 5., 0.8, 0.3, 0.7],
            ],
            &[100, 115, 130],
        )
    }

    fn assert_native_buffers(buffers: &MeshBuffers, expected: [&str; 3]) {
        for (vertices, digest) in [&buffers.core, &buffers.fringe_a, &buffers.fringe_b]
            .into_iter()
            .zip(expected)
        {
            let mut hash = Sha256::new();
            for vertex in vertices {
                for value in vertex.position.into_iter().chain(vertex.coverage) {
                    hash.update(value.to_le_bytes());
                }
            }
            assert_eq!(format!("{:x}", hash.finalize()), digest);
        }
    }

    #[test]
    fn native_saved_history_witness_locks_orientation_rounding_and_fresh_state() {
        assert_eq!(orientation_target(0.35).to_bits(), 0x428b_e499);
        assert_eq!(orientation_target(0.0).to_bits(), 90.0_f32.to_bits());
        assert_eq!(NibState::fresh().angle_degrees.to_bits(), 0);
        assert_eq!(
            NibState::fresh().direction.map(f32::to_bits),
            [1.0_f32.to_bits(), 0]
        );
    }
    #[test]
    fn angle_step_and_repeat_use_the_native_second_argument() {
        let (next, repeat_angle) = advance_angle(69.94648, 49.892956);
        assert_eq!(next.to_bits(), 68.94648_f32.to_bits());
        assert_eq!(repeat_angle.to_bits(), next.to_bits());
        assert_eq!(repeat_count(12.0, 3.0), Some(16));
        assert_eq!(repeat_count(12.0, 6.0), Some(14));
        assert_eq!(repeat_count(12.0, 14.0), Some(13));
    }
    #[test]
    fn saved_object_adapter_requires_native_array_lengths_and_nonempty_time_zero() {
        let retained = SavedHistoryState {
            nib: NibState::fresh(),
            accepted: P { x: 0.0, y: 0.0 },
            start: P { x: 0.0, y: 0.0 },
            control: P { x: 0.0, y: 0.0 },
            midpoint: P { x: 0.0, y: 0.0 },
        };
        let point = [[1.0, 2.0]];
        let pressure = [0.5];
        let timestamp = [100];
        let mismatched_pressure = [];
        let mismatched_tilt = [0.1, 0.2];
        assert!(
            super::saved_object_stroke_redraw(
                super::SavedObjectStrokeInput {
                    points: &point,
                    pressures: &mismatched_pressure,
                    timestamps: &timestamp,
                    tilt: None,
                    orientation: None,
                    pen_size: 6.0,
                    fixed_width: None,
                },
                retained,
            )
            .is_none()
        );
        assert!(
            super::saved_object_stroke_redraw(
                super::SavedObjectStrokeInput {
                    points: &point,
                    pressures: &pressure,
                    timestamps: &[],
                    tilt: None,
                    orientation: None,
                    pen_size: 6.0,
                    fixed_width: None,
                },
                retained,
            )
            .is_none()
        );
        assert!(
            super::saved_object_stroke_redraw(
                super::SavedObjectStrokeInput {
                    points: &point,
                    pressures: &pressure,
                    timestamps: &timestamp,
                    tilt: Some(&mismatched_tilt),
                    orientation: None,
                    pen_size: 6.0,
                    fixed_width: None,
                },
                retained,
            )
            .is_none()
        );
        assert!(
            super::saved_object_stroke_redraw(
                super::SavedObjectStrokeInput {
                    points: &[],
                    pressures: &[],
                    timestamps: &[],
                    tilt: None,
                    orientation: None,
                    pen_size: 6.0,
                    fixed_width: None,
                },
                retained,
            )
            .is_none()
        );
    }

    #[test]
    fn direct_native_half_extent_is_clamped_by_addpoint() {
        let geometry = add_point(AddPointInput {
            vector: [0., 0., 0., 1.],
            extent: 0.5,
            gate_center: [0., 0.],
            initial_edge: true,
            previous_edges: [[[0.; 2]; 2]; 3],
        })
        .unwrap();
        assert_eq!(
            geometry.rectangles[0].corners,
            [[0., 1.], [0., -1.], [0., 1.], [0., -1.]]
        );
        assert_eq!(geometry.buffers[0], MeshBuffer::Core);
    }

    #[test]
    fn synthetic_zero_length_saved_step_matches_native_failed_query_fallback() {
        let mut state = CalligraphyState::fresh().saved;
        state.nib = NibState {
            angle_degrees: 90.,
            direction: [0., 1.],
            initial_pending: false,
            movement_armed: true,
        };
        state.accepted = P { x: -2., y: 0. };
        let history = saved_history_vectors(&[[1., 0., 0.], [0., 0., 0.]], state).unwrap();
        assert_eq!(
            history
                .vectors
                .iter()
                .map(|v| v.map(f32::to_bits))
                .collect::<Vec<_>>(),
            [[0, 0, 0x248d_3132, 1f32.to_bits()]]
        );
    }

    #[test]
    fn synthetic_zero_length_terminal_endpen_skips_failed_position_sample() {
        let mut state = CalligraphyState::fresh().saved;
        state.nib.initial_pending = false;
        state.nib.movement_armed = true;
        let terminal = terminal_end_pen_vectors(state, P { x: 0., y: 0. }, 6.).unwrap();
        assert!(terminal.vectors.is_empty());
    }

    #[test]
    fn model_adapter_chains_native_object_list_buffers_and_source_boundaries() {
        let mut session = super::CalligraphySession::new();
        let first_stroke = first_native_stroke();
        let first = match super::prepare_model_stroke(&mut session, &first_stroke) {
            super::CalligraphyAdmission::Mesh(mesh) => mesh,
            _ => panic!("captured Calligraphy source must be admitted"),
        };
        assert_eq!(first.rgb, [0x11, 0x22, 0x33]);
        assert!(
            first
                .terminal_start
                .iter()
                .zip(first.terminal_end)
                .all(|(start, end)| *start <= end)
        );
        assert_eq!(
            first.terminal_end,
            [
                first.buffers.core.len() / 3,
                first.buffers.fringe_a.len() / 3,
                first.buffers.fringe_b.len() / 3,
            ]
        );
        assert_eq!(first.sample_ends.len(), first_stroke.points.len() - 2);
        let mut previous = [0usize; 3];
        for end in &first.sample_ends {
            for lane in 0..3 {
                assert!(end[lane] >= previous[lane]);
                assert!(end[lane] <= first.terminal_start[lane]);
            }
            previous = *end;
        }
        assert_native_buffers(
            &first.buffers,
            [
                "68c7cfb31beaef0a70ea1ab5cd9d59347cc4fcc0c1a98d2a397737fdc8f9df39",
                "26d0b243306d7d4c9cd3580465273b6f4a703001a0aa36dc24455ba8e0741977",
                "39a07a40cb0b2dc9cc9827c8657254635669dd52e42711cd705e0e7f8923527e",
            ],
        );
        // Both a native one-point no-op and a different resolved pen leave
        // this Calligraphy drawable's retained state available to the next
        // stroke in the same Drawing session.
        let mut one_point = first_stroke.clone();
        one_point.points.truncate(1);
        one_point.pressures.truncate(1);
        one_point.timestamps.truncate(1);
        one_point.tilts.truncate(1);
        one_point.orientations.truncate(1);
        let no_op = match super::prepare_model_stroke(&mut session, &one_point) {
            super::CalligraphyAdmission::Mesh(mesh) => mesh,
            _ => panic!("captured one-point Calligraphy source must be a no-op"),
        };
        assert!(no_op.buffers.core.is_empty());
        assert!(no_op.buffers.fringe_a.is_empty());
        assert!(no_op.buffers.fringe_b.is_empty());
        assert!(no_op.sample_ends.is_empty());
        assert_eq!(no_op.terminal_start, [0; 3]);
        assert_eq!(no_op.terminal_end, [0; 3]);
        let mut other_pen = first_stroke.clone();
        other_pen.rendering.as_mut().unwrap().pen_name =
            Some("com.samsung.android.sdk.pen.pen.preload.Marker2".into());
        assert!(matches!(
            super::prepare_model_stroke(&mut session, &other_pen),
            super::CalligraphyAdmission::NotCalligraphy
        ));

        let second_stroke = native_stroke(
            4.25,
            &[[30., 2., 0.75, 0.05, 0.9], [31.25, 2.5, 0.4, 0.25, 1.1]],
            &[200, 215],
        );
        let second = match super::prepare_model_stroke(&mut session, &second_stroke) {
            super::CalligraphyAdmission::Mesh(mesh) => mesh,
            _ => panic!("captured reused Calligraphy source must be admitted"),
        };
        assert_native_buffers(
            &second.buffers,
            [
                "31ccb6501ff785b6b3441f708d4aef261c791290ff6432051ea2e4d1520abe9f",
                "e2527ed36720ec488ad0b7c1cb79e3fcb6e856cb26fd8c72dcd72fb958b33c1d",
                "e10ea5e1d408bff868db747aac5beaeff3e4d3a638e16fa64932e513373c4616",
            ],
        );
        let mut poisoned = super::CalligraphySession::new();
        let mut unsupported = first_stroke;
        unsupported.rendering.as_mut().unwrap().style.pen_size = Some(f32::NAN);
        assert!(matches!(
            super::prepare_model_stroke(&mut poisoned, &unsupported),
            super::CalligraphyAdmission::Unsupported(super::CalligraphyUnsupported::MissingStyle)
        ));
        assert!(!poisoned.is_valid());
        assert!(matches!(
            super::prepare_model_stroke(&mut poisoned, &second_stroke),
            super::CalligraphyAdmission::Unsupported(super::CalligraphyUnsupported::InvalidSession)
        ));
        poisoned.reset();
        assert!(poisoned.is_valid());
        assert!(matches!(
            super::prepare_model_stroke(&mut poisoned, &second_stroke),
            super::CalligraphyAdmission::Mesh(_)
        ));

        let mut oversized = super::CalligraphySession::new();
        let mut huge_source = first_native_stroke();
        huge_source.points[2].x = 100_000_000.0;
        assert!(matches!(
            super::prepare_model_stroke(&mut oversized, &huge_source),
            super::CalligraphyAdmission::Unsupported(super::CalligraphyUnsupported::BudgetExceeded)
        ));
        assert!(!oversized.is_valid());
    }

    #[test]
    fn model_adapter_uses_native_empty_flexible_property_defaults() {
        let mut stroke = first_native_stroke();
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.style.pen_size = None;
        rendering.style.color_argb = None;
        rendering.style.stroke_type_raw = None;
        rendering.style.color_type_raw = None;

        let mut session = super::CalligraphySession::new();
        let adapted = match super::prepare_model_stroke(&mut session, &stroke) {
            super::CalligraphyAdmission::Mesh(mesh) => mesh,
            _ => panic!("known Calligraphy stroke with native default style must be admitted"),
        };
        assert_eq!(adapted.rgb, [0, 0, 0]);

        // Native GetPenSize reports 0.0, then Pen::SetSize stores 0.4. Compare
        // the complete geometry against that effective size, including the
        // terminal sample extent.
        let points = stroke
            .points
            .iter()
            .map(|point| [point.x as f32, point.y as f32])
            .collect::<Vec<_>>();
        let pressures = stroke
            .pressures
            .iter()
            .map(|&value| value as f32)
            .collect::<Vec<_>>();
        let timestamps = stroke
            .timestamps
            .iter()
            .map(|&value| value as i32)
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
        let native_default_geometry = super::saved_object_stroke_mesh(
            super::SavedObjectStrokeInput {
                points: &points,
                pressures: &pressures,
                timestamps: &timestamps,
                tilt: Some(&tilts),
                orientation: Some(&orientations),
                pen_size: 0.4,
                fixed_width: None,
            },
            super::CalligraphyState::fresh(),
        )
        .unwrap();
        assert_eq!(adapted.buffers, native_default_geometry.buffers);
    }
}
