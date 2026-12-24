use super::{Coverage, PixelBounds, StrokeRequest, WorkBudget};
use crate::ink::handwriting::{LineStyle, SavedStylus};
use crate::ink::host_raster::{LayerProjection, projected_triangle, triangle_contains};
use crate::ink::host_rgba8::quantize;
use crate::ink::prepare_oblique_pdf_mesh;
use crate::{Color, CoverageMesh};

const SOURCE_POINT_COST: usize = 8;
const TRIANGLE_COST: usize = 8;

pub(super) fn coverage(
    request: StrokeRequest<'_>,
    frame: PixelBounds,
    budget: &mut WorkBudget<'_>,
) -> Option<(Color, Coverage)> {
    let stroke = request.stroke;
    let saved = SavedStylus::from_stroke(stroke)?;
    if stroke.rendering.as_ref()?.advanced_settings.as_deref() != Some("4;")
        || saved.line != LineStyle::Solid
        || saved.color_argb >> 24 != 255
        || saved.fixed_width.is_some()
        || saved.fixed_opacity
        || !saved.size.is_finite()
        || saved.size < 0.
        || !(2..=16_384).contains(&stroke.points.len())
    {
        return None;
    }
    budget.try_charge(stroke.points.len() * SOURCE_POINT_COST)?;
    let affordable_triangles = budget.remaining / TRIANGLE_COST;
    let mut triangles_left = affordable_triangles;
    let mesh = prepare_oblique_pdf_mesh(&saved, &mut triangles_left);
    budget.try_charge((affordable_triangles - triangles_left) * TRIANGLE_COST)?;
    let mesh = mesh?;
    let color = crate::theme::argb_rgb(saved.color_argb);
    Some((color, rasterize(&mesh, frame, budget)?))
}

fn rasterize(
    mesh: &CoverageMesh,
    frame: PixelBounds,
    budget: &mut WorkBudget<'_>,
) -> Option<Coverage> {
    let crop = PixelBounds::from_rect(mesh.bounds?.f32_edges());
    let projection = LayerProjection::new(frame.edges(), crop.edges())?;
    let [width, height] = crop.dimensions()?.map(|v| v as usize);
    let area = width * height;
    budget.try_charge(area)?;
    let mut pixels = vec![[0; 4]; area];
    for triangle in &mesh.triangles {
        let position = triangle
            .vertices
            .map(|v| (projection.project(0, v.x), projection.project(1, v.y)));
        let values = triangle.vertices.map(|v| [v.coverage, 0.]);
        let Some(projected) = projected_triangle(position, values).ok()? else {
            continue;
        };
        let span = |[a, b, c]: [i64; 3], extent: usize| {
            let start = a.min(b).min(c) >> 8;
            let end = (a.max(b).max(c) + 255) >> 8;
            start.clamp(0, extent as i64) as usize..end.clamp(0, extent as i64) as usize
        };
        let xs = span(projected.coverage.map(|v| v.0), width);
        let ys = span(projected.coverage.map(|v| v.1), height);
        budget.try_charge(xs.len() * ys.len())?;
        let (a, dx, dy) = projected.uv[0];
        for y in ys {
            for x in xs.clone() {
                let center = (x as i64 * 256 + 128, y as i64 * 256 + 128);
                if triangle_contains(projected.coverage, center) {
                    let alpha = dy.mul_add(y as f32, dx.mul_add(x as f32, a));
                    let dst = &mut pixels[(height - 1 - y) * width + x][3];
                    *dst = (*dst).max(quantize(alpha));
                }
            }
        }
    }
    Some(Coverage { crop, pixels })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoundingBox, CoverageTriangle, CoverageVertex};
    use std::cell::Cell;

    #[test]
    fn a_tight_pdf_budget_never_truncates_the_vector_nib() {
        use crate::ink::{InkRenderContext, prepare_stroke_for_context, test_strokes::saved_pen};

        let mut stroke = saved_pen(0);
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.ObliquePen".into());
        rendering.advanced_settings = Some("4;".into());
        let saved = SavedStylus::from_stroke(&stroke).unwrap();
        let vector = prepare_stroke_for_context(&stroke, false, InkRenderContext::CanonicalPage)
            .coverage_mesh
            .unwrap();
        let mut short = vector.triangles.len() - 1;
        assert!(prepare_oblique_pdf_mesh(&saved, &mut short).is_none());
        assert!(short < 10);
        let mut exact = vector.triangles.len();
        assert_eq!(
            prepare_oblique_pdf_mesh(&saved, &mut exact).unwrap(),
            vector
        );
        assert_eq!(exact, 0);
    }

    #[test]
    fn the_nib_interpolates_at_pixel_centers_and_keeps_maximum_coverage() {
        let triangle = |peak| CoverageTriangle {
            vertices: [(12., 20., 0.), (16., 20., 0.), (12., 24., peak)]
                .map(|(x, y, coverage)| CoverageVertex { x, y, coverage }),
        };
        let mesh = CoverageMesh {
            triangles: vec![triangle(1.), triangle(0.5)],
            sample_ends: vec![2],
            terminal_start: 2,
            terminal_end: 2,
            bounds: Some(BoundingBox {
                x_min: 12.,
                y_min: 20.,
                x_max: 16.,
                y_max: 24.,
            }),
        };
        let page = Cell::new(512);
        let frame = PixelBounds::from_rect([4., 14., 96., 26.]);
        let mask = rasterize(&mesh, frame, &mut WorkBudget::new(&page)).unwrap();
        assert_eq!(mask.pixels[0][3], 32);
        assert_eq!(mask.pixels[4][3], 96);
        assert_eq!(mask.pixels[8][3], 159);
        assert_eq!(mask.pixels[15][3], 0);
    }
}
