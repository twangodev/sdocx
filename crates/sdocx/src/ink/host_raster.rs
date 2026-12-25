use crate::InkRasterError;
use crate::ink::host_rgba8;

#[derive(Clone, Copy)]
pub(crate) enum RasterProfile {
    Mesa,
    SavedPage,
}

impl RasterProfile {
    pub(crate) fn vertex(self, value: f32) -> f32 {
        match self {
            Self::Mesa => value,
            Self::SavedPage => (value * 256.).round_ties_even() / 256.,
        }
    }

    pub(crate) fn blend(self, dst: [u8; 4], src: [u8; 4]) -> [u8; 4] {
        match self {
            Self::Mesa => host_rgba8::over(dst, host_rgba8::premultiply(src)),
            Self::SavedPage => host_rgba8::over_straight(dst, src),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LayerProjection {
    scale: [f32; 2],
    translation: [f32; 2],
    half: [f32; 2],
    shift: [f32; 2],
}

impl LayerProjection {
    pub(crate) fn new(layer: [i32; 4], crop: [i32; 4]) -> Option<Self> {
        let [left, top, right, bottom] = layer;
        let [x0, y0, x1, y1] = crop;
        if x0 < left || y0 < top || x1 > right || y1 > bottom {
            return None;
        }
        let width = right.checked_sub(left)?;
        let height = bottom.checked_sub(top)?;
        if width <= 0 || height <= 0 {
            return None;
        }
        let half = [width as f32 * 0.5, height as f32 * 0.5];
        let scale = [1. / half[0], -1. / half[1]];
        Some(Self {
            scale,
            translation: [-1. - scale[0] * left as f32, 1. - scale[1] * top as f32],
            half,
            shift: [left.checked_sub(x0)? as f32, y1.checked_sub(bottom)? as f32],
        })
    }

    pub(crate) fn project(&self, axis: usize, value: f32) -> f32 {
        let clip = self.scale[axis] * value + self.translation[axis];
        let half = self.half[axis];
        RasterProfile::SavedPage.vertex(clip.mul_add(half, half) + self.shift[axis])
    }
}

/// Preserve the captured setup order when a strip's output Y axis is reflected.
/// Equivalent triangle permutations can choose a different nearest texel in F32.
pub(crate) fn strip_triangles(y_up: bool) -> [[usize; 3]; 2] {
    if y_up {
        [[0, 1, 2], [2, 1, 3]]
    } else {
        [[1, 0, 2], [1, 2, 3]]
    }
}

pub(crate) struct PlaneSetup {
    pub(crate) signed_area: f32,
    /// Half-pixel origin followed by the x and y derivatives.
    pub(crate) coefficients: (f32, f32, f32),
}

pub(crate) fn linear_coeff(pos: [(f32, f32); 3], values: [f32; 3]) -> PlaneSetup {
    let [(x0, y0), (x1, y1), (x2, y2)] = pos;
    let [a0, a1, a2] = values;
    let x0_center = x0 - 0.5;
    let y0_center = y0 - 0.5;
    let dx01 = x0 - x1;
    let dy01 = y0 - y1;
    let dx20 = x2 - x0;
    let dy20 = y2 - y0;
    let area = dx01 * dy20 - dy01 * dx20;
    let ooa = 1.0 / area;
    let dy20_ooa = dy20 * ooa;
    let dy01_ooa = dy01 * ooa;
    let dx20_ooa = dx20 * ooa;
    let dx01_ooa = dx01 * ooa;
    let da01 = a0 - a1;
    let da20 = a2 - a0;
    let dadx = da01 * dy20_ooa - da20 * dy01_ooa;
    let dady = da20 * dx01_ooa - da01 * dx20_ooa;
    let origin_offset = dadx * x0_center + dady * y0_center;
    PlaneSetup {
        signed_area: area,
        coefficients: (a0 - origin_offset, dadx, dady),
    }
}

pub(crate) struct StripPlanes<const N: usize>([[(f32, f32, f32); N]; 2]);

impl<const N: usize> StripPlanes<N> {
    pub(crate) fn new(
        positions: [(f32, f32); 4],
        values: [[f32; 4]; N],
        y_up: bool,
    ) -> Option<Self> {
        let planes = strip_triangles(y_up).map(|triangle| {
            let corners = triangle.map(|i| positions[i]);
            values.map(|v| linear_coeff(corners, triangle.map(|i| v[i])).coefficients)
        });
        planes
            .iter()
            .flatten()
            .all(|&(a, dx, dy)| a.is_finite() && dx.is_finite() && dy.is_finite())
            .then_some(Self(planes))
    }

    pub(crate) fn sample(&self, triangle: usize, x: usize, y: usize) -> [f32; N] {
        self.0[triangle].map(|(a, dx, dy)| dy.mul_add(y as f32, dx.mul_add(x as f32, a)))
    }
}

/// Axis-aligned strip setup for the captured Pencil2/ColoredPencil host paths.
/// The caller supplies post-viewport coordinates and vertex-hoisted varyings.
pub(crate) struct AxisRect<const N: usize> {
    x: [f32; 2],
    y: [f32; 2],
    height: usize,
    bounds: [usize; 4],
    planes: StripPlanes<N>,
}

impl<const N: usize> AxisRect<N> {
    pub(crate) fn new(
        x: [f32; 2],
        y: [f32; 2],
        frame: [u32; 2],
        values: [[f32; 4]; N],
        y_up: bool,
    ) -> Option<Self> {
        let [width, height] = frame.map(|n| n as f32);
        if x.iter().chain(&y).any(|v| !v.is_finite()) || x[0] >= x[1] || y[0] == y[1] {
            return None;
        }
        let bound = |value: f32, extent: f32| (value - 0.5).ceil().clamp(0., extent) as usize;
        let bounds = [
            bound(x[0], width),
            bound(height - y[0].max(y[1]), height),
            bound(x[1], width),
            bound(height - y[0].min(y[1]), height),
        ];
        let positions = [(x[0], y[0]), (x[0], y[1]), (x[1], y[0]), (x[1], y[1])];
        let planes = StripPlanes::new(positions, values, y_up)?;
        Some(Self {
            x,
            y,
            height: frame[1] as usize,
            bounds,
            planes,
        })
    }

    pub(crate) fn bounds(&self) -> [usize; 4] {
        self.bounds
    }

    pub(crate) fn sample(&self, x: usize, y: usize) -> Option<[f32; N]> {
        let source_x = (x as f32 + 0.5 - self.x[0]) / (self.x[1] - self.x[0]);
        let source_y = (self.height as f32 - 0.5 - y as f32 - self.y[0]) / (self.y[1] - self.y[0]);
        if !(0. ..1.).contains(&source_x) || !(0. ..1.).contains(&source_y) {
            return None;
        }
        let triangle = usize::from(source_x + source_y > 1.);
        Some(self.planes.sample(triangle, x, self.height - 1 - y))
    }
}

/// Affine clip-space position and high-precision UV before viewport setup.
#[derive(Clone, Copy)]
pub(crate) struct ClipVertex {
    pub(crate) position: [f32; 2],
    pub(crate) uv: [f32; 2],
}

#[derive(Clone, Copy)]
pub(crate) struct ClippedTriangle {
    pub(crate) coverage: [(i64, i64); 3],
    pub(crate) uv: [(f32, f32, f32); 2],
}

/// Clip before viewport/varying-plane setup, preserving the captured F32
/// intersection and fan order. Affine W=1 profiles supply finite clip vertices.
pub(crate) fn clip_triangle(
    vertices: [ClipVertex; 3],
    [width, height]: [usize; 2],
) -> Result<smallvec::SmallVec<[ClippedTriangle; 6]>, InkRasterError> {
    let scale = [width as f32 * 0.5, height as f32 * 0.5];
    let mut polygon: smallvec::SmallVec<[ClipVertex; 8]> =
        smallvec::SmallVec::from_slice(&vertices);
    for (axis, sign) in [(0, -1.), (0, 1.), (1, -1.), (1, 1.)] {
        if polygon.is_empty() {
            break;
        }
        let mut output: smallvec::SmallVec<[ClipVertex; 8]> = smallvec::SmallVec::new();
        for (i, &current) in polygon.iter().enumerate() {
            let previous = polygon[(i + polygon.len() - 1) % polygon.len()];
            let a = 1. - sign * previous.position[axis];
            let b = 1. - sign * current.position[axis];
            if (a >= 0.) != (b >= 0.) {
                let t = a / (a - b);
                let interpolate = |a: f32, b: f32| a + t * (b - a);
                let mut vertex = ClipVertex {
                    position: std::array::from_fn(|c| {
                        interpolate(previous.position[c], current.position[c])
                    }),
                    uv: std::array::from_fn(|c| interpolate(previous.uv[c], current.uv[c])),
                };
                vertex.position[axis] = sign;
                if output.len() == 8 {
                    return Err(InkRasterError::WorkLimit);
                }
                output.push(vertex);
            }
            if b >= 0. {
                if output.len() == 8 {
                    return Err(InkRasterError::WorkLimit);
                }
                output.push(current);
            }
        }
        polygon = output;
    }
    let mut result = smallvec::SmallVec::new();
    for i in 1..polygon.len().saturating_sub(1) {
        let triangle = [polygon[0], polygon[i], polygon[i + 1]];
        let position = triangle.map(|v| {
            (
                v.position[0].mul_add(scale[0], scale[0]),
                v.position[1].mul_add(scale[1], scale[1]),
            )
        });
        if let Some(t) = projected_triangle(position, triangle.map(|v| v.uv))? {
            result.push(t);
        }
    }
    Ok(result)
}

pub(crate) fn projected_triangle(
    mut position: [(f32, f32); 3],
    mut values: [[f32; 2]; 3],
) -> Result<Option<ClippedTriangle>, InkRasterError> {
    let [a, b, c] = position;
    let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    if area == 0. {
        return Ok(None);
    }
    if area > 0. {
        values.swap(0, 1);
        position.swap(0, 1);
    }
    let uv = [0, 1].map(|axis| linear_coeff(position, values.map(|v| v[axis])).coefficients);
    if uv
        .iter()
        .any(|&(a, dx, dy)| !a.is_finite() || !dx.is_finite() || !dy.is_finite())
    {
        return Err(InkRasterError::InvalidStroke(
            "unrepresentable host varying plane",
        ));
    }
    let coverage = position.map(|(x, y)| {
        (
            (x * 256.).round_ties_even() as i64,
            (y * 256.).round_ties_even() as i64,
        )
    });
    Ok(Some(ClippedTriangle { coverage, uv }))
}

pub(crate) fn triangle_contains(v: [(i64, i64); 3], (x, y): (i64, i64)) -> bool {
    let [a, b, c] = v;
    if (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0) == 0 {
        return false;
    }
    let mut positive = false;
    let mut negative = false;
    for i in 0..3 {
        let (xa, ya) = v[i];
        let (xb, yb) = v[(i + 1) % 3];
        let edge = (x - xa) * (yb - ya) - (y - ya) * (xb - xa);
        positive |= edge > 0;
        negative |= edge < 0;
    }
    !(positive && negative)
}
