use super::{StrokeDispatch, StrokeRequest};
use crate::render::vector::{Data, Definitions, Group, Paint, Path, Scene, Styled, Use};
use crate::render::{MontblancRenderProfile, RenderOptions};
use std::cell::Cell;

#[derive(Clone, Copy)]
pub(super) enum MontblancMode {
    Disabled,
    HostUnitScale,
    TwoPixelsPerPageUnit,
}

impl MontblancMode {
    pub(super) fn from_options(options: &RenderOptions) -> Self {
        match (
            options.montblanc_profile,
            options.montblanc_two_pixels_per_page_unit,
        ) {
            (Some(MontblancRenderProfile::HostUnitScale), false) => Self::HostUnitScale,
            (None, true) => Self::TwoPixelsPerPageUnit,
            _ => Self::Disabled,
        }
    }

    fn output_scale_for_stroke(self, point_count: usize, pen_width: f32) -> Option<f64> {
        // The sampler checks the stroke format and model-specific limits at either scale.
        match (self, point_count) {
            (Self::HostUnitScale, _) => Some(1.0),
            (Self::TwoPixelsPerPageUnit, ..=9) => Some(2.0),
            (Self::TwoPixelsPerPageUnit, 10..=24) if (0.5..=2.5).contains(&pen_width) => Some(2.0),
            _ => None,
        }
    }
}

pub(super) fn try_render(svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
    let StrokeRequest { page, stroke, .. } = request;
    if request.is_full_page()
        && let Some(pixels_per_page_unit) = page
            .montblanc_mode
            .output_scale_for_stroke(stroke.points.len(), stroke.pen_width)
        && !page.viewport.contains(&0)
        && let Some((buffers, color)) = crate::ink::montblanc::prepare(stroke)
        && render(
            svg,
            &buffers,
            &page.theme.foreground(Some(color)),
            &page.budgets.montblanc_remaining_patches,
            pixels_per_page_unit,
        )
    {
        return StrokeDispatch::Handled;
    }
    StrokeDispatch::Fallback
}

// Analytic shader approximation for the three observed draw programs.
fn pieces(buffers: &[Vec<[f32; 5]>; 3], n: usize, scale: f64) -> Vec<(Vec<[f64; 2]>, f64)> {
    pieces_with_interior_fast_path(buffers, n, scale, true)
}

fn pieces_with_interior_fast_path(
    buffers: &[Vec<[f32; 5]>; 3],
    n: usize,
    scale: f64,
    interior_fast_path: bool,
) -> Vec<(Vec<[f64; 2]>, f64)> {
    let mut result = Vec::new();
    let planes: [(f64, f64); 32] = std::array::from_fn(|side| {
        let angle = std::f64::consts::TAU * (side as f64 + 0.5) / 32.0;
        angle.sin_cos()
    });
    let limit = 0.5 * (std::f64::consts::PI / 32.0).cos();
    let mut poly = Vec::with_capacity(35);
    let mut next = Vec::with_capacity(35);
    for (program, buffer) in [3, 4, 5].into_iter().zip(buffers) {
        for t in buffer.as_chunks::<3>().0 {
            let triangle = [
                t[0].map(f64::from),
                t[1].map(f64::from),
                t[2].map(f64::from),
            ];
            let p = triangle.map(|v| [scale * v[0], -scale * v[1]]);
            let det = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1])
                - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1]);
            let mut derivative = [[0.0; 2]; 2];
            if det.abs() >= 1e-14 {
                for k in 0..2 {
                    let a = triangle[1][k + 2] - triangle[0][k + 2];
                    let b = triangle[2][k + 2] - triangle[0][k + 2];
                    derivative[k] = [
                        (a * (p[2][1] - p[0][1]) - b * (p[1][1] - p[0][1])) / det,
                        ((p[1][0] - p[0][0]) * b - (p[2][0] - p[0][0]) * a) / det,
                    ];
                }
            }
            let vertex = |i: usize, j: usize| {
                let u = i as f64 / n as f64;
                let v = j as f64 / n as f64;
                std::array::from_fn::<_, 5, _>(|k| {
                    (1.0 - u - v) * triangle[0][k] + u * triangle[1][k] + v * triangle[2][k]
                })
            };
            for i in 0..n {
                for j in 0..n - i {
                    let a = vertex(i, j);
                    let b = vertex(i + 1, j);
                    let c = vertex(i, j + 1);
                    for patch in [
                        Some([a, b, c]),
                        (i + j + 2 <= n).then(|| [b, vertex(i + 1, j + 1), c]),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        poly.clear();
                        poly.extend_from_slice(&patch);
                        let wholly_inside = interior_fast_path
                            && patch.iter().all(|v| {
                                let u = v[2] - 0.5;
                                let v = v[3] - 0.5;
                                u * u + v * v < limit * limit * (1.0 - 1e-12)
                            });
                        for &(sn, cs) in planes.iter().filter(|_| !wholly_inside) {
                            let distance =
                                |v: &[f64; 5]| limit - ((v[2] - 0.5) * cs + (v[3] - 0.5) * sn);
                            next.clear();
                            if !poly.is_empty() {
                                for i in 0..poly.len() {
                                    let a = poly[i];
                                    let b = poly[(i + 1) % poly.len()];
                                    let da = distance(&a);
                                    let db = distance(&b);
                                    if da >= 0.0 {
                                        next.push(a);
                                    }
                                    if (da >= 0.0) != (db >= 0.0) {
                                        let t = da / (da - db);
                                        next.push(std::array::from_fn(|k| {
                                            a[k] + t * (b[k] - a[k])
                                        }));
                                    }
                                }
                            }
                            std::mem::swap(&mut poly, &mut next);
                            if poly.is_empty() {
                                break;
                            }
                        }
                        if poly.len() >= 3 {
                            let centre = std::array::from_fn::<_, 5, _>(|k| {
                                if poly.len() == 3 {
                                    (poly[0][k] + poly[1][k] + poly[2][k]) / 3.0
                                } else {
                                    poly.iter().map(|v| v[k]).sum::<f64>() / poly.len() as f64
                                }
                            });
                            let u = centre[2];
                            let v = centre[3];
                            let d = (u - 0.5).hypot(v - 0.5);
                            let fw = if d == 0.0 {
                                0.0
                            } else {
                                (((u - 0.5) * derivative[0][0] + (v - 0.5) * derivative[1][0]) / d)
                                    .abs()
                                    + (((u - 0.5) * derivative[0][1]
                                        + (v - 0.5) * derivative[1][1])
                                        / d)
                                        .abs()
                            };
                            let smooth = |x: f64| {
                                let z = if fw == 0.0 {
                                    if x < 0.5 { 0.0 } else { 1.0 }
                                } else {
                                    ((x - (0.5 - fw)) / fw).clamp(0.0, 1.0)
                                };
                                z * z * (3.0 - 2.0 * z)
                            };
                            let alpha = match program {
                                3 => {
                                    centre[4]
                                        * (1.0 - (0.93 / 0.4) * (0.4 - (0.5 - (0.5 - v).abs())))
                                            .clamp(0.0, 1.0)
                                        * (if d < 0.5 {
                                            1.0
                                        } else if d > 0.5 {
                                            -1.0
                                        } else {
                                            0.0
                                        })
                                        * (1.0 - smooth((0.5 - u).abs()))
                                }
                                4 => centre[4] * v * (1.0 - smooth(d)),
                                _ => {
                                    centre[4]
                                        * (2.0 * (1.0 - v)).clamp(0.0, 1.0)
                                        * (1.0 - smooth(d))
                                }
                            }
                            .clamp(0.0, 1.0);
                            if alpha > 0.0 {
                                result.push((
                                    poly.iter().map(|v| [v[0], -v[1]]).collect(),
                                    (alpha * 10000.0).round() / 10000.0,
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
    result
}

#[test]
fn interior_fast_path_matches_clipping_at_cutoff() {
    let mut buffers: [Vec<[f32; 5]>; 3] = Default::default();
    for (program, buffer) in buffers.iter_mut().enumerate() {
        for radius in [0.1_f32, 0.48, 0.497, 0.4975, 0.499, 0.5, 0.501, 0.55] {
            for angle in [0.0_f32, 0.07, 0.4, 1.0, 2.0] {
                for (index, offset) in [-0.04_f32, 0.0, 0.04].into_iter().enumerate() {
                    let a = angle + offset;
                    buffer.push([
                        index as f32 * 4.0 + radius * 10.0,
                        (index * index) as f32 * 3.0 + program as f32,
                        0.5 + radius * a.cos(),
                        0.5 + radius * a.sin(),
                        0.2 + index as f32 * 0.3,
                    ]);
                }
            }
        }
    }
    for n in [1, 3, 8] {
        for scale in [0.5, 1.0, 2.0] {
            assert_eq!(
                pieces_with_interior_fast_path(&buffers, n, scale, true),
                pieces_with_interior_fast_path(&buffers, n, scale, false),
                "n={n}, scale={scale}"
            );
        }
    }
}

fn render(
    scene: &mut Scene,
    buffers: &[Vec<[f32; 5]>; 3],
    color: &str,
    remaining: &Cell<usize>,
    scale: f64,
) -> bool {
    let Some(count) = buffers
        .iter()
        .map(|b| b.len() / 3)
        .sum::<usize>()
        .checked_mul(64)
    else {
        return false;
    };
    if count > remaining.get() || count > 32_768 {
        return false;
    }
    let patches = pieces(buffers, 8, scale);
    if patches
        .iter()
        .any(|(p, a)| !a.is_finite() || p.iter().flatten().any(|v| !v.is_finite()))
    {
        return false;
    }
    // Reuse a repeated prefix only when the full patch sequence is exactly
    // equal. Keep both invocations in their original source-over positions.
    // The Z algorithm bounds detection to linear time even on repeated input.
    let mut z = vec![0; patches.len()];
    let (mut left, mut right) = (0, 0);
    let mut best = (0, 0);
    for i in 1..patches.len() {
        if i < right {
            z[i] = z[i - left].min(right - i);
        }
        while i + z[i] < patches.len() && patches[z[i]] == patches[i + z[i]] {
            z[i] += 1;
        }
        if i + z[i] > right {
            left = i;
            right = i + z[i];
        }
        let length = z[i].min(i);
        if length > best.1 {
            best = (i, length);
        }
    }
    let patch_group = |mut group: Group, items: &[(Vec<[f64; 2]>, f64)]| {
        for (p, alpha) in items {
            let mut data = Data::new().move_to((p[0][0], p[0][1]));
            for point in &p[1..] {
                data = data.line_to((point[0], point[1]));
            }
            group = group.add(Path::new().data(data.close()).fill_opacity(*alpha));
        }
        group
    };
    let mut group = Group::new().fill(Paint::from_hex(color));
    if best.1 >= 32 {
        let id = scene.definition::<()>().id_text();
        group = group
            .add(Definitions::new().add(patch_group(Group::new(), &patches[..best.1]).id(&id)));
        let first = format!(
            "sdocx-montblanc-reuse-{}",
            scene.definition::<()>().id_text()
        );
        let second = format!(
            "sdocx-montblanc-reuse-{}",
            scene.definition::<()>().id_text()
        );
        group = group.add(Group::new().id(&first).add(Use::href(&id)));
        group = group.add(patch_group(Group::new(), &patches[best.1..best.0]));
        group = group.add(Group::new().id(&second).add(Use::href(&id)));
        group = group.add(patch_group(Group::new(), &patches[best.0 + best.1..]));
    } else {
        group = patch_group(group, &patches);
    }
    scene.push(group);
    remaining.set(remaining.get() - count);
    true
}

#[test]
fn shared_fill_preserves_individual_patch_opacity() {
    use crate::render::vector::Svg;
    let triangle = vec![
        [0., 0., 0.3, 0.3, 0.8],
        [8., 0., 0.7, 0.3, 0.8],
        [0., 8., 0.3, 0.7, 0.8],
    ];
    let shifted = triangle
        .iter()
        .map(|v| [v[0] + 2.0, v[1], v[2], v[3], v[4]])
        .collect::<Vec<_>>();
    let buffers = [
        [triangle.clone(), shifted, triangle].concat(),
        vec![],
        vec![],
    ];
    let expected = pieces(&buffers, 8, 1.0).len();
    let mut scene = Scene::new(Svg::new().width(16).height(16));
    let budget = std::cell::Cell::new(192);
    assert!(render(&mut scene, &buffers, "#336699", &budget, 1.0));
    let svg = scene.finish();
    assert_eq!(budget.get(), 0);
    assert_eq!(svg.matches("fill=\"#336699\"").count(), 1);
    assert_eq!(svg.matches("<path").count(), expected * 2 / 3);
    assert_eq!(svg.matches("<use").count(), 2);
    assert_eq!(svg.matches("fill-opacity=").count(), expected * 2 / 3);
}

#[cfg(feature = "pdf")]
#[test]
fn repeated_prefix_matches_unshared_transformed_svg_and_native_pdf() {
    use crate::render::vector::{FinishedRetainedScene, Svg};
    use crate::render::{RenderedPage, RenderedScene};
    use lopdf::content::{Content, Operation};
    let triangle = vec![
        [1., -1., 0.3, 0.3, 0.8],
        [9., -1., 0.7, 0.3, 0.8],
        [1., -9., 0.3, 0.7, 0.8],
    ];
    let shifted = triangle
        .iter()
        .map(|v| [v[0] + 2.0, v[1], v[2], v[3], v[4]])
        .collect::<Vec<_>>();
    let buffers = [
        [triangle.clone(), shifted, triangle].concat(),
        vec![],
        vec![],
    ];
    let mut grouped = Scene::new(Svg::new().width(32).height(32));
    grouped.retain_native_paint();
    assert!(render(
        &mut grouped,
        &buffers,
        "#336699",
        &std::cell::Cell::new(192),
        1.0
    ));
    let mut separate = Scene::new(Svg::new().width(32).height(32));
    separate.retain_native_paint();
    for (points, alpha) in pieces(&buffers, 8, 1.0) {
        let mut data = Data::new().move_to((points[0][0], points[0][1]));
        for point in &points[1..] {
            data = data.line_to((point[0], point[1]));
        }
        separate.push(
            Path::new()
                .data(data.close())
                .fill(Paint::from_hex("#336699"))
                .fill_opacity(alpha),
        );
    }
    let retained = |scene: Scene| {
        let FinishedRetainedScene {
            svg,
            text,
            ink,
            text_error,
        } = scene.finish_retained();
        let svg = svg
            .replacen('>', "><g transform=\"translate(5 4) scale(1.4)\">", 1)
            .replace("</svg>", "</g></svg>");
        RenderedScene {
            page: RenderedPage::new(0, 32, 32, svg),
            text,
            ink,
            text_error,
        }
    };
    let grouped = retained(grouped);
    let separate = retained(separate);
    let pdf = |scene: &RenderedScene| {
        let bytes =
            crate::pdf::render_native_scene_pdf_for_test(scene, &crate::PdfOptions::default())
                .unwrap();
        lopdf::Document::load_mem(&bytes).unwrap()
    };
    let is_fill = |op: &Operation| matches!(op.operator.as_str(), "f" | "f*");
    let page_paints = |pdf: &lopdf::Document| {
        pdf.get_and_decode_page_content(pdf.get_pages()[&1])
            .unwrap()
            .operations
            .into_iter()
            .filter(|op| op.operator == "Do" || is_fill(op))
            .collect::<Vec<_>>()
    };
    let grouped_pdf = pdf(&grouped);
    let paints = page_paints(&grouped_pdf);
    let [first, shifted @ .., second] = paints.as_slice() else {
        panic!("expected two Form calls around the shifted triangle's fills");
    };
    assert_eq!(
        (first.operator.as_str(), second.operator.as_str()),
        ("Do", "Do")
    );
    assert!(!shifted.is_empty() && shifted.iter().all(is_fill));
    let name = first.operands[0].as_name().unwrap();
    assert_eq!(second.operands[0].as_name().unwrap(), name);

    let form = grouped_pdf
        .get_dictionary(grouped_pdf.get_pages()[&1])
        .unwrap()
        .get_deref(b"Resources", &grouped_pdf)
        .unwrap()
        .as_dict()
        .unwrap()
        .get_deref(b"XObject", &grouped_pdf)
        .unwrap()
        .as_dict()
        .unwrap()
        .get_deref(name, &grouped_pdf)
        .unwrap()
        .as_stream()
        .unwrap();
    assert_eq!(
        form.dict.get(b"Subtype").unwrap().as_name().unwrap(),
        b"Form"
    );
    let form_ops = Content::decode(&form.decompressed_content().unwrap()).unwrap();
    let shared_fills = form_ops.operations.iter().filter(|op| is_fill(op)).count();
    assert!(shared_fills >= 32);
    let separate_paints = page_paints(&pdf(&separate));
    assert!(separate_paints.iter().all(is_fill));
    assert_eq!(shifted.len() + 2 * shared_fills, separate_paints.len());

    let raster = |svg: String| {
        let tree = resvg::usvg::Tree::from_str(&svg, &Default::default()).unwrap();
        let mut pixels = resvg::tiny_skia::Pixmap::new(32, 32).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixels.as_mut(),
        );
        pixels.data().to_vec()
    };
    assert_eq!(raster(grouped.page.svg), raster(separate.page.svg));
}

#[test]
fn cutoff_clips_to_circle_and_keeps_inside_triangle() {
    let inside = vec![
        [0., 0., 0.4, 0.4, 0.8],
        [8., 0., 0.6, 0.4, 0.8],
        [0., 8., 0.4, 0.6, 0.8],
    ];
    let inside_pieces = pieces(&[inside.clone(), vec![], vec![]], 1, 1.0);
    assert_eq!(inside_pieces.len(), 1);
    assert_eq!(inside_pieces[0].0, vec![[0., 0.], [8., 0.], [0., -8.]]);
    let crossing = vec![
        [0., 0., 0.5, 0.5, 0.8],
        [8., 0., 1.2, 0.5, 0.8],
        [0., 8., 0.5, 1.2, 0.8],
    ];
    let clipped = pieces(&[crossing, vec![], vec![]], 1, 1.0);
    assert_eq!(clipped.len(), 1);
    assert!(clipped[0].0.len() > 3 && clipped[0].0.len() <= 35);
    for p in &clipped[0].0 {
        let u = 0.5 + p[0] * 0.7 / 8.0;
        let v = 0.5 - p[1] * 0.7 / 8.0;
        assert!((u - 0.5).hypot(v - 0.5) <= 0.50000001);
    }
}

#[cfg(test)]
mod tests;
