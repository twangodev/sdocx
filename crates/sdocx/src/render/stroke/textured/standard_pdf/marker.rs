use super::{Coverage, PixelBounds, StrokeRequest, WorkBudget};
use crate::ink::handwriting::{LineStyle, SavedStylus};
use crate::ink::host_raster::{RasterProfile, StripPlanes};
use crate::ink::host_rgba8::{quantize, sample_linear_clamp_red};
use crate::ink::{marker3, marker4, saved_pen_name};
use crate::{Color, Point};
use std::sync::LazyLock;

const SIDE: usize = 200;

static TIP: LazyLock<Vec<[u8; 4]>> = LazyLock::new(|| {
    let corner = |p: usize| (50.5 - p.min(SIDE - 1 - p) as f32).max(0.);
    (0..SIDE * SIDE)
        .map(|i| {
            let x = corner(i % SIDE);
            let y = corner(i / SIDE);
            let alpha = (50.5 * 50.5 - (x * x + y * y)) / 100.;
            [quantize(alpha), 0, 0, 0]
        })
        .collect()
});

#[test]
fn chisel_mask_matches_the_native_rounded_rectangle_upload() {
    let alpha: Vec<_> = TIP.iter().map(|p| p[0]).collect();
    assert_eq!(
        crate::render::tests::sha256_hex(&alpha),
        "1f0760d57a375e67cae7d28f6a37ff5502b505961f3c973da5492d45229cba16"
    );
}

pub(super) fn coverage(
    request: StrokeRequest<'_>,
    frame: PixelBounds,
    budget: &mut WorkBudget<'_>,
) -> Option<(Color, Coverage)> {
    let stroke = request.stroke;
    let saved = SavedStylus::highlighter(stroke)?;
    if saved.line != LineStyle::Solid
        || saved.fixed_opacity
        || saved.fixed_width.is_some()
        || !(1.0..=800.).contains(&saved.size)
        || !(2..=16_384).contains(&stroke.points.len())
    {
        return None;
    }
    let rendering = stroke.rendering.as_ref()?;
    let saved_bounds = crate::decode::stroke_drawn_rect(
        stroke.bbox,
        rendering.metadata.as_ref()?.rotation_degrees,
        rendering.pen_name.as_deref(),
        saved.size,
    )?;
    frame.offset(PixelBounds::from_rect(saved_bounds))?;
    let name = saved_pen_name(stroke)?;
    let version = rendering.advanced_settings.as_deref()?;
    let path_length = stroke
        .points
        .windows(2)
        .map(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y))
        .sum::<f64>();
    let sampling_work = (stroke.points.len() * 8).checked_add(path_length.ceil() as usize)?;
    if sampling_work > budget.remaining {
        return None;
    }
    let radius = (saved.size.trunc() + 1.) * 0.5;
    let (points, tip) = match (name, version) {
        ("Marker3", "5;") => (marker3::standard_centers(stroke)?, Tip::Round),
        ("Marker4" | "StraightHighlighter", "8;") => {
            let ink = marker4::prepare(stroke)?;
            (ink.points, Tip::Chisel(ink.stamp.angle as f32))
        }
        _ => return None,
    };
    budget.try_charge(sampling_work)?;
    let color = stroke
        .color
        .unwrap_or_else(|| crate::theme::argb_rgb(saved.color_argb));
    let alpha = (saved.color_argb >> 24) as f32 / 255.;
    let mask = tip.render(&points, radius, alpha, frame, budget)?;
    Some((request.page.theme.foreground_color(color), mask))
}

fn trim_transparent_overhang(mask: Coverage, frame: PixelBounds) -> Option<Coverage> {
    if frame.offset(mask.crop).is_some() {
        return Some(mask);
    }
    let [left, top, right, bottom] = mask.crop.edges();
    let [x0, y0, x1, y1] = frame.edges();
    let crop = PixelBounds::from_rect([
        left.max(x0) as f32,
        top.max(y0) as f32,
        right.min(x1) as f32,
        bottom.min(y1) as f32,
    ]);
    let [width, height] = crop.dimensions()?.map(|n| n as usize);
    let [x, y] = mask.crop.offset(crop)?;
    let stride = mask.crop.dimensions()?[0] as usize;
    let mut pixels = mask.pixels;
    let mut kept = 0;
    for i in 0..pixels.len() {
        if (y..y + height).contains(&(i / stride)) && (x..x + width).contains(&(i % stride)) {
            pixels[kept] = pixels[i];
            kept += 1;
        } else if pixels[i][3] != 0 {
            return None;
        }
    }
    pixels.truncate(kept);
    Some(Coverage { crop, pixels })
}

#[derive(Clone, Copy)]
enum Tip {
    Round,
    Chisel(f32),
}

impl Tip {
    fn render(
        self,
        points: &[Point],
        radius: f32,
        alpha: f32,
        frame: PixelBounds,
        budget: &mut WorkBudget<'_>,
    ) -> Option<Coverage> {
        let (rx, angle) = match self {
            Self::Round => (radius, 0.),
            Self::Chisel(angle) => (0.77 * radius, angle),
        };
        let (sin, cos) = angle.sin_cos();
        let dx = rx * cos.abs() + radius * sin.abs();
        let dy = rx * sin.abs() + radius * cos.abs();
        let crop = points
            .iter()
            .map(|p| PixelBounds::ellipse(p.x as f32, p.y as f32, dx, dy))
            .reduce(PixelBounds::union)?
            .align_to_pixel_pairs()?;

        let [left, top] = crop.origin();
        let [width, height] = crop.dimensions()?.map(|n| n as usize);
        let area = width * height;
        budget.try_charge(area)?;
        let mut pixels = vec![[0; 4]; area];
        let offsets = [(-rx, -radius), (-rx, radius), (rx, -radius), (rx, radius)]
            .map(|(x, y)| (cos * x - sin * y, sin * x + cos * y));
        for p in points {
            let cx = p.x as f32 - left;
            let cy = p.y as f32 - top;
            let positions = offsets.map(|(x, y)| {
                (
                    RasterProfile::SavedPage.vertex(cx + x),
                    RasterProfile::SavedPage.vertex(height as f32 - (cy + y)),
                )
            });
            let planes = StripPlanes::new(positions, [[0., 0., 1., 1.], [1., 0., 1., 0.]], false)?;
            let xs = (cx - dx).floor() as usize..((cx + dx).ceil() as usize).min(width);
            let ys = (cy - dy).floor() as usize..((cy + dy).ceil() as usize).min(height);
            budget.try_charge(8 + xs.len() * ys.len())?;
            for y in ys {
                for x in xs.clone() {
                    let row = height - 1 - y;
                    let [s, t] = planes.sample(0, x, row);
                    if !(0. ..1.).contains(&s) || !(0. ..1.).contains(&t) {
                        continue;
                    }
                    let sample = |x, y| planes.sample(usize::from(s > t), x, y);
                    let (x0, y0) = (x & !1, row | 1);
                    let opacity = self.opacity(
                        sample(x, row),
                        sample(x0, y0),
                        sample(x0 ^ 1, y0),
                        sample(x0, y0 ^ 1),
                    );
                    let dst = &mut pixels[y * width + x][3];
                    *dst = (*dst).max(quantize(opacity * alpha));
                }
            }
        }
        trim_transparent_overhang(Coverage { crop, pixels }, frame)
    }

    fn opacity(
        self,
        center: [f32; 2],
        origin: [f32; 2],
        next_x: [f32; 2],
        next_y: [f32; 2],
    ) -> f32 {
        let fringe = |distance: fn([f32; 2]) -> f32| {
            let d = distance(center);
            let base = distance(origin);
            let width = (distance(next_x) - base).abs() + (distance(next_y) - base).abs();
            if width == 0. {
                return if d < 0.5 { 1. } else { 0. };
            }
            ((0.5 - d) / width).clamp(0., 1.)
        };
        match self {
            Self::Round => fringe(|[u, v]| ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt()),
            Self::Chisel(_) => {
                let tip = sample_linear_clamp_red(&TIP, SIDE, SIDE, center);
                tip * fringe(|[u, _]| (u - 0.5).abs()) * fringe(|[_, v]| (v - 0.5).abs())
            }
        }
    }
}
