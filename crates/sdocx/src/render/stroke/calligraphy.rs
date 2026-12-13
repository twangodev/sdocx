//! Vector transport for the captured Calligraphy mesh drawn through RTV1.
//!
//! This consumes the renderer's already-generated triangles. It does not implement
//! Calligraphy's saved-point geometry or decide when that geometry is admitted.

use crate::render::vector::{
    ColorValue, Data, Definitions, Gradient, Group, LinearGradient, Paint, Path, Scene, Stop,
    Styled,
};

use super::{StrokeDispatch, StrokeRequest};
use crate::ink::calligraphy::{CalligraphyAdmission, CalligraphySession, prepare_model_stroke};

pub(super) fn try_render(
    svg: &mut Scene,
    request: StrokeRequest<'_>,
    session: &mut CalligraphySession,
) -> StrokeDispatch {
    let CalligraphyAdmission::Mesh(mesh) = prepare_model_stroke(session, request.stroke) else {
        return StrokeDispatch::Fallback;
    };
    let result = svg.with_replay_stroke(request.replay_index, |svg, replay| {
        render_model(svg, &mesh, replay)
    });
    if result.is_ok() {
        StrokeDispatch::Handled
    } else {
        StrokeDispatch::Fallback
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct NativeVertex {
    pub position: [f32; 2],
    /// Native core-shader interpolation value (the fourth uploaded component).
    pub w: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct NativeTriangle(pub [NativeVertex; 3]);

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct NativeMeshBatch {
    /// Renderer slot 232, drawn first with the core shader.
    pub core_232: Vec<NativeTriangle>,
    /// Renderer slot 240, drawn second with the core shader.
    pub core_240: Vec<NativeTriangle>,
    /// Renderer slot 224, drawn last with the opaque fringe shader.
    pub fringe_224: Vec<NativeTriangle>,
    /// SetPenData RGB. Saved alpha is absent because neither captured fragment
    /// shader uses the uniform alpha component.
    pub rgb: [u8; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Viewport {
    pub width: u32,
    pub height: u32,
    pub origin: [f32; 2],
    pub scale: [f32; 2],
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            width: 64,
            height: 64,
            origin: [32.0, 32.0],
            scale: [3.0, 3.0],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AdapterError {
    InvalidViewport,
    NonFiniteVertex,
    UnrepresentableGradient,
    InvalidSampleBoundaries,
}

/// Preserve each native mesh triangle as one SVG path. Ordinary sequential paint
/// implements source-over in the actual renderer order: 232, 240, then 224.
#[cfg(test)]
pub(super) fn render(
    scene: &mut Scene,
    mesh: &NativeMeshBatch,
    viewport: Viewport,
) -> Result<(), AdapterError> {
    render_with_parts(scene, mesh, viewport, None, false)
}

pub(super) fn render_model(
    scene: &mut Scene,
    mesh: &crate::ink::calligraphy::CalligraphyModelMesh,
    replay: bool,
) -> Result<(), AdapterError> {
    let triangles = |vertices: &[crate::ink::calligraphy::MeshVertex]| {
        if !vertices.len().is_multiple_of(3) {
            return Err(AdapterError::InvalidSampleBoundaries);
        }
        Ok(vertices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|vertices| {
                NativeTriangle(std::array::from_fn(|index| NativeVertex {
                    position: vertices[index].position,
                    w: vertices[index].coverage[1],
                }))
            })
            .collect::<Vec<_>>())
    };
    // Output buffers follow AddPoint's buildMesh order. Native Renderer slots
    // are core -> 224, fringe A -> 232, and fringe B -> 240; paint order is
    // 232, 240, then 224.
    let lanes = [
        triangles(&mesh.buffers.core)?,
        triangles(&mesh.buffers.fringe_a)?,
        triangles(&mesh.buffers.fringe_b)?,
    ];
    let parts = lane_replay_parts(mesh, &lanes)?;
    let batch = NativeMeshBatch {
        core_232: lanes[1].clone(),
        core_240: lanes[2].clone(),
        fringe_224: lanes[0].clone(),
        rgb: mesh.rgb,
    };
    render_with_parts(
        scene,
        &batch,
        Viewport {
            width: 1,
            height: 1,
            origin: [0.0; 2],
            scale: [1.0; 2],
        },
        Some(parts),
        replay,
    )
}

fn lane_replay_parts(
    mesh: &crate::ink::calligraphy::CalligraphyModelMesh,
    lanes: &[Vec<NativeTriangle>; 3],
) -> Result<[Vec<usize>; 3], AdapterError> {
    let counts = lanes.each_ref().map(Vec::len);
    let mut parts: [Vec<usize>; 3] = std::array::from_fn(|lane| vec![0; counts[lane]]);
    let mut previous = [0usize; 3];
    for (sample, ends) in mesh.sample_ends.iter().enumerate() {
        for lane in 0..3 {
            let end = ends[lane];
            if end < previous[lane] || end > counts[lane] {
                return Err(AdapterError::InvalidSampleBoundaries);
            }
            // History omits source point 0, then records each RedrawLine
            // boundary starting at source point 1. ReplayPart is one-based.
            parts[lane][previous[lane]..end].fill(sample + 2);
            previous[lane] = end;
        }
    }
    let source_count = mesh.sample_ends.len() + 2;
    for lane in 0..3 {
        let start = mesh.terminal_start[lane];
        let end = mesh.terminal_end[lane];
        if start != previous[lane] || end < start || end != counts[lane] {
            return Err(AdapterError::InvalidSampleBoundaries);
        }
        // Terminal endPen output belongs to the final saved source point.
        parts[lane][start..end].fill(source_count);
    }
    Ok(parts)
}

fn render_with_parts(
    scene: &mut Scene,
    mesh: &NativeMeshBatch,
    viewport: Viewport,
    parts: Option<[Vec<usize>; 3]>,
    replay: bool,
) -> Result<(), AdapterError> {
    if viewport.width == 0
        || viewport.height == 0
        || viewport.scale.iter().any(|v| !v.is_finite() || *v == 0.0)
        || viewport.origin.iter().any(|v| !v.is_finite())
    {
        return Err(AdapterError::InvalidViewport);
    }
    let color = ColorValue::Rgb(crate::Color {
        r: mesh.rgb[0],
        g: mesh.rgb[1],
        b: mesh.rgb[2],
    });
    let mut definitions = Definitions::new();
    let mut core_paths = Vec::new();
    for (lane, triangles) in [&mesh.core_232, &mesh.core_240].into_iter().enumerate() {
        for (index, triangle) in triangles.iter().enumerate() {
            let part = parts
                .as_ref()
                .map(|parts| if lane == 0 { &parts[1] } else { &parts[2] })
                .and_then(|parts| parts.get(index))
                .copied()
                .filter(|part| replay && *part > 0)
                .map(crate::render::vector::ReplayPart);
            let (gradient, path) = core_path(scene, triangle, viewport, color, part)?;
            if let Some(gradient) = gradient {
                definitions = definitions.add(gradient);
            }
            if let Some(path) = path {
                core_paths.push(path);
            }
        }
    }
    let mut fringe_paths = Vec::with_capacity(mesh.fringe_224.len());
    for (index, triangle) in mesh.fringe_224.iter().enumerate() {
        let part = parts
            .as_ref()
            .and_then(|parts| parts[0].get(index))
            .copied()
            .filter(|part| replay && *part > 0)
            .map(crate::render::vector::ReplayPart);
        let points = transformed(triangle, viewport)?;
        if zero_area(points) {
            if !zero_area(native_points(triangle)) {
                return Err(AdapterError::UnrepresentableGradient);
            }
        } else {
            fringe_paths.push(
                Path::new()
                    .data(path_data(points))
                    .fill(Paint::Solid(color))
                    .crisp_edges()
                    .replay_part(part),
            );
        }
    }
    scene.scope(definitions, |_| {});
    scene.scope(Group::new().linear_rgb(), |scene| {
        for path in core_paths.into_iter().chain(fringe_paths) {
            scene.push(path);
        }
    });
    Ok(())
}

fn transformed(
    triangle: &NativeTriangle,
    viewport: Viewport,
) -> Result<[[f64; 2]; 3], AdapterError> {
    let mut points = [[0.0; 2]; 3];
    for (dst, vertex) in points.iter_mut().zip(triangle.0) {
        let [x, y] = vertex.position;
        if !x.is_finite() || !y.is_finite() || !vertex.w.is_finite() {
            return Err(AdapterError::NonFiniteVertex);
        }
        *dst = [
            f64::from(viewport.origin[0]) + f64::from(viewport.scale[0]) * f64::from(x),
            f64::from(viewport.origin[1]) + f64::from(viewport.scale[1]) * f64::from(y),
        ];
        if dst.iter().any(|v| !v.is_finite()) {
            return Err(AdapterError::NonFiniteVertex);
        }
    }
    Ok(points)
}

fn path_data(points: [[f64; 2]; 3]) -> Data {
    Data::new()
        .move_to((points[0][0], points[0][1]))
        .line_to((points[1][0], points[1][1]))
        .line_to((points[2][0], points[2][1]))
        .close()
}

fn zero_area(points: [[f64; 2]; 3]) -> bool {
    let area = (points[1][0] - points[0][0]) * (points[2][1] - points[0][1])
        - (points[2][0] - points[0][0]) * (points[1][1] - points[0][1]);
    area == 0.0
}

fn native_points(triangle: &NativeTriangle) -> [[f64; 2]; 3] {
    triangle.0.map(|vertex| vertex.position.map(f64::from))
}

fn native_alpha(w: f64) -> f64 {
    ((0.5 - (0.5 - w).abs()) / 0.3).clamp(0.0, 1.0)
}

fn core_path(
    scene: &mut Scene,
    triangle: &NativeTriangle,
    viewport: Viewport,
    color: ColorValue,
    part: Option<crate::render::vector::ReplayPart>,
) -> Result<(Option<LinearGradient>, Option<Path>), AdapterError> {
    let points = transformed(triangle, viewport)?;
    if zero_area(points) {
        if !zero_area(native_points(triangle)) {
            return Err(AdapterError::UnrepresentableGradient);
        }
        return Ok((None, None));
    }
    let data = path_data(points);
    let [w0, w1, w2] = triangle.0.map(|vertex| f64::from(vertex.w));
    if w0 == w1 && w1 == w2 {
        let path = Path::new()
            .data(data)
            .fill(Paint::Solid(color))
            .fill_opacity(native_alpha(w0))
            .replay_part(part);
        return Ok((None, Some(path)));
    }

    let det = (points[1][0] - points[0][0]) * (points[2][1] - points[0][1])
        - (points[2][0] - points[0][0]) * (points[1][1] - points[0][1]);
    if !det.is_finite() || det == 0.0 {
        return Err(AdapterError::UnrepresentableGradient);
    }
    let gx = ((w1 - w0) * (points[2][1] - points[0][1])
        - (w2 - w0) * (points[1][1] - points[0][1]))
        / det;
    let gy = ((points[1][0] - points[0][0]) * (w2 - w0)
        - (points[2][0] - points[0][0]) * (w1 - w0))
        / det;
    let norm = gx * gx + gy * gy;
    if !norm.is_finite() || norm == 0.0 {
        return Err(AdapterError::UnrepresentableGradient);
    }
    let [x0, y0] = points[0];
    let x1 = x0 - w0 * gx / norm;
    let y1 = y0 - w0 * gy / norm;
    let x2 = x0 + (1.0 - w0) * gx / norm;
    let y2 = y0 + (1.0 - w0) * gy / norm;
    if [x1, y1, x2, y2].iter().any(|v| !v.is_finite()) {
        return Err(AdapterError::UnrepresentableGradient);
    }

    let definition = scene.definition::<Gradient>();
    let gradient = LinearGradient::new(&definition)
        .x1(x1)
        .y1(y1)
        .x2(x2)
        .y2(y2)
        .add(Stop::new(0.0, Some(color)).opacity(0.0))
        .add(Stop::new(0.3, Some(color)).opacity(1.0))
        .add(Stop::new(0.7, Some(color)).opacity(1.0))
        .add(Stop::new(1.0, Some(color)).opacity(0.0));
    let path = Path::new()
        .data(data)
        .fill(Paint::Gradient(definition))
        .crisp_edges()
        .replay_part(part);
    Ok((Some(gradient), Some(path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri(vertices: [[f32; 3]; 3]) -> NativeTriangle {
        NativeTriangle(vertices.map(|[x, y, w]| NativeVertex {
            position: [x, y],
            w,
        }))
    }

    fn test_scene(mesh: &NativeMeshBatch) -> String {
        let mut scene = Scene::new(crate::render::vector::Svg::new().width(64).height(64));
        render(&mut scene, mesh, Viewport::default()).unwrap();
        scene.finish()
    }

    fn assert_gradient_reconstructs(triangle: NativeTriangle, viewport: Viewport, tolerance: f64) {
        let mesh = NativeMeshBatch {
            core_232: vec![triangle],
            rgb: [0x11, 0x22, 0x33],
            ..Default::default()
        };
        let mut scene = Scene::new(crate::render::vector::Svg::new().width(64).height(64));
        render(&mut scene, &mesh, viewport).unwrap();
        let svg = scene.finish();
        let gradients = tags(&svg, "linearGradient");
        assert_eq!(gradients.len(), 1, "{svg}");
        let gradient = gradients[0];
        let start = [
            attribute(gradient, "x1").parse::<f64>().unwrap(),
            attribute(gradient, "y1").parse::<f64>().unwrap(),
        ];
        let end = [
            attribute(gradient, "x2").parse::<f64>().unwrap(),
            attribute(gradient, "y2").parse::<f64>().unwrap(),
        ];
        let delta = [end[0] - start[0], end[1] - start[1]];
        let norm = delta[0] * delta[0] + delta[1] * delta[1];
        assert!(norm.is_finite() && norm > 0.0, "{gradient}");
        let points = transformed(&triangle, viewport).unwrap();
        let weights = [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.2, 0.3, 0.5],
        ];
        for lambda in weights {
            let point = [
                (0..3)
                    .map(|index| lambda[index] * points[index][0])
                    .sum::<f64>(),
                (0..3)
                    .map(|index| lambda[index] * points[index][1])
                    .sum::<f64>(),
            ];
            let actual =
                ((point[0] - start[0]) * delta[0] + (point[1] - start[1]) * delta[1]) / norm;
            let expected = (0..3)
                .map(|index| lambda[index] * f64::from(triangle.0[index].w))
                .sum::<f64>();
            assert!(
                (actual - expected).abs() <= tolerance,
                "gradient {gradient} reconstructed {actual} instead of {expected} at {lambda:?}"
            );
        }
    }

    fn fixture() -> NativeMeshBatch {
        NativeMeshBatch {
            core_232: vec![tri([[0.0, 0.0, 0.1], [2.0, 0.0, 0.5], [0.0, 2.0, 0.9]])],
            core_240: vec![tri([[1.0, 0.0, 0.2], [3.0, 0.0, 0.6], [1.0, 2.0, 1.0]])],
            fringe_224: vec![tri([[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]])],
            rgb: [0x44, 0xaa, 0xee],
        }
    }

    fn attribute<'a>(tag: &'a str, name: &str) -> &'a str {
        let needle = format!("{name}=\"");
        let value = tag.split_once(&needle).unwrap().1;
        value.split_once('"').unwrap().0
    }

    fn tags<'a>(svg: &'a str, element: &str) -> Vec<&'a str> {
        let prefix = format!("<{element} ");
        svg.split(&prefix)
            .skip(1)
            .map(|tail| tail.split_once('>').unwrap().0)
            .collect()
    }

    #[test]
    fn affine_core_mesh_keeps_source_triangles_and_native_slot_order() {
        let svg = test_scene(&fixture());
        let gradients = svg
            .match_indices("<linearGradient")
            .map(|x| x.0)
            .collect::<Vec<_>>();
        let paths = svg.match_indices("<path").map(|x| x.0).collect::<Vec<_>>();
        assert_eq!(gradients.len(), 2);
        assert_eq!(paths.len(), 3);
        assert!(
            tags(&svg, "path")
                .iter()
                .all(|path| path.contains("shape-rendering=\"crispEdges\""))
        );
        assert!(gradients[0] < gradients[1] && gradients[1] < paths[0]);
        assert!(svg.contains("stop-opacity=\"0\""));
        assert!(svg.contains("offset=\"0.3\""));
        assert!(svg.contains("offset=\"0.7\""));
        assert!(svg.contains("color-interpolation=\"linearRGB\""));
        assert!(!svg.contains("mix-blend-mode"));
    }

    #[test]
    fn affine_gradient_reconstructs_w_across_small_large_and_translated_coordinates() {
        let triangle = tri([[0.0, 0.0, 0.2], [2.0, 0.0, 0.5], [0.0, 2.0, 0.8]]);
        let viewport = |origin, scale| Viewport {
            width: 64,
            height: 64,
            origin,
            scale,
        };

        assert_gradient_reconstructs(triangle, viewport([17.25, -31.5], [1e-10, 1e-10]), 1e-5);
        assert_gradient_reconstructs(triangle, viewport([0.0, 0.0], [1e15, 1e15]), 1e-6);
        assert_gradient_reconstructs(triangle, viewport([1e6, 1e6], [1.0, 1.0]), 1e-6);
        assert_gradient_reconstructs(triangle, viewport([17.25, -31.5], [1e-8, 1e-8]), 1e-6);
        assert_gradient_reconstructs(triangle, viewport([17.25, -31.5], [-3.0, 0.25]), 1e-6);
    }

    #[test]
    fn native_piecewise_alpha_and_rgb_do_not_apply_saved_argb_alpha() {
        for (w, alpha) in [
            (0.0, 0.0),
            (0.15, 0.5),
            (0.3, 1.0),
            (0.5, 1.0),
            (0.7, 1.0),
            (0.85, 0.5),
            (1.0, 0.0),
        ] {
            assert!((native_alpha(w) - alpha).abs() < 1e-15);
        }
        let mut mesh = fixture();
        mesh.rgb = [0x11, 0x22, 0x33];
        let svg = test_scene(&mesh);
        assert!(svg.contains("#112233"));
        assert!(!svg.contains("#80112233"));
    }

    #[test]
    fn degenerate_mesh_triangles_have_no_emitted_area() {
        let mesh = NativeMeshBatch {
            core_232: vec![tri([[1.0, 1.0, 0.15], [1.0, 1.0, 0.15], [1.0, 1.0, 0.15]])],
            rgb: [1, 2, 3],
            ..Default::default()
        };
        let svg = test_scene(&mesh);
        assert!(!svg.contains("<path"));
    }

    #[test]
    fn transformed_collapses_fail_closed_for_core_constant_and_fringe_triangles() {
        let viewport = Viewport {
            origin: [1e17, 1e17],
            scale: [1.0, 1.0],
            ..Viewport::default()
        };
        let valid = tri([[64.0, 64.0, 0.1], [128.0, 64.0, 0.5], [64.0, 128.0, 0.9]]);
        let varying = tri([[0.0, 0.0, 0.1], [1.0, 0.0, 0.5], [0.0, 1.0, 0.9]]);
        let constant = tri([[0.0, 0.0, 0.5], [1.0, 0.0, 0.5], [0.0, 1.0, 0.5]]);
        for mesh in [
            NativeMeshBatch {
                core_232: vec![valid, varying],
                ..Default::default()
            },
            NativeMeshBatch {
                core_232: vec![valid, constant],
                ..Default::default()
            },
            NativeMeshBatch {
                core_232: vec![valid],
                fringe_224: vec![constant],
                ..Default::default()
            },
        ] {
            let mut scene = Scene::new(crate::render::vector::Svg::new().width(64).height(64));
            assert_eq!(
                render(&mut scene, &mesh, viewport),
                Err(AdapterError::UnrepresentableGradient)
            );
            let svg = scene.finish();
            assert!(!svg.contains("<defs"));
            assert!(!svg.contains("<path"));
        }
    }

    #[test]
    fn constant_and_out_of_range_w_use_native_alpha_endpoints_and_keep_fringe_last() {
        let mesh = NativeMeshBatch {
            core_232: vec![tri([
                [0.0, 0.0, -0.25],
                [2.0, 0.0, -0.25],
                [0.0, 2.0, -0.25],
            ])],
            core_240: vec![
                tri([[0.0, 0.0, 0.5], [2.0, 0.0, 0.5], [0.0, 2.0, 0.5]]),
                tri([[0.0, 0.0, -0.2], [2.0, 0.0, 0.5], [0.0, 2.0, 1.2]]),
            ],
            fringe_224: vec![tri([[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]])],
            rgb: [0x11, 0x22, 0x33],
        };
        let svg = test_scene(&mesh);
        assert_eq!(svg.matches("<path").count(), 4);
        let paths = tags(&svg, "path");
        assert!(paths[0].contains("fill-opacity=\"0\""));
        assert!(paths[1].contains("fill-opacity=\"1\""));
        assert!(paths[2].contains("fill=\"url(#"));
        assert!(paths[3].contains("fill=\"#112233\""));
        assert!(!paths[3].contains("fill-opacity"));
        assert_eq!(native_alpha(-0.25), 0.0);
        assert_eq!(native_alpha(1.25), 0.0);
    }

    #[test]
    fn invalid_native_triangle_fails_without_emitting_a_partial_batch() {
        let mesh = NativeMeshBatch {
            core_232: vec![tri([[0.0, 0.0, 0.1], [2.0, 0.0, 0.5], [0.0, 2.0, 0.9]])],
            core_240: vec![tri([
                [f32::NAN, 0.0, 0.2],
                [3.0, 0.0, 0.6],
                [1.0, 2.0, 1.0],
            ])],
            rgb: [1, 2, 3],
            ..Default::default()
        };
        let mut scene = Scene::new(crate::render::vector::Svg::new().width(64).height(64));
        assert_eq!(
            render(&mut scene, &mesh, Viewport::default()),
            Err(AdapterError::NonFiniteVertex)
        );
        let svg = scene.finish();
        assert!(!svg.contains("<defs"));
        assert!(!svg.contains("<path"));
    }

    #[cfg(feature = "pdf")]
    #[test]
    fn sdk_pdf_keeps_affine_mesh_as_vector_shadings_without_images() {
        let svg = test_scene(&fixture());
        let page = crate::RenderedPage::new(0, 64, 64, svg.clone());
        let bytes = crate::render_svg_pages_pdf(&[page], &crate::PdfOptions::default()).unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let images = pdf
            .objects
            .values()
            .filter_map(|object| object.as_stream().ok().map(|stream| &stream.dict))
            .filter(|dict| {
                dict.get(b"Subtype")
                    .and_then(lopdf::Object::as_name)
                    .is_ok_and(|name| name == b"Image")
            })
            .count();
        assert_eq!(images, 0);
        assert!(pdf.objects.values().any(|object| {
            object
                .as_dict()
                .ok()
                .and_then(|dict| dict.get(b"Shading").ok())
                .is_some()
        }));
    }
}

#[cfg(test)]
mod export_tests;
