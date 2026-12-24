use super::{Coverage, PixelBounds, StrokeRequest, WorkBudget};
use crate::ink::host_rgba8::{multiply, quantize, sample_linear};
use crate::ink::tapepen::{self, PATTERN_SIDE};
use crate::render::stroke::tape::TapePlan;
use std::sync::LazyLock;

static CROSSES: LazyLock<Option<Vec<u8>>> =
    LazyLock::new(|| crate::tapepen_pattern::cross_tile(PATTERN_SIDE).ok());

#[test]
fn cross_pattern_matches_the_native_identity_scale_canvas() {
    assert_eq!(
        crate::render::tests::sha256_hex(CROSSES.as_deref().unwrap()),
        "509d4dce5006d4a48e4581a89fc64592e4d4b04af6032dc3508155b87723b78c"
    );
}

pub(super) fn paint(
    request: StrokeRequest<'_>,
    frame: PixelBounds,
    budget: &mut WorkBudget<'_>,
) -> Option<Coverage> {
    let stroke = request.stroke;
    let saved = stroke.rendering.as_ref()?;
    let size = stroke.pen_width;
    let tolerance = saved.style.initial_tolerance.unwrap_or(0.);
    if saved.advanced_settings.as_deref() != Some("1;")
        || !saved.properties.compressed
        || !saved.properties.stylus_channels
        || !saved.properties.millisecond_timestamps
        || !saved.properties.binary_added
        || saved.style.particle_density != Some(1)
        || !(2..=16_384).contains(&stroke.points.len())
        || !(8.0..=800.).contains(&size)
        || !tolerance.is_finite()
        || tolerance < 0.
        || !stroke
            .points
            .iter()
            .all(|p| p.x.abs() <= 1e6 && p.y.abs() <= 1e6)
    {
        return None;
    }
    let plan = TapePlan::prepare(stroke)?;
    let origin = stroke.points[0];
    let fill = if let Some(color) = plan.solid_color() {
        let c = request.page.theme.foreground_color(color);
        Face::Solid([c.r, c.g, c.b])
    } else {
        Face::Pattern(CROSSES.as_deref()?)
    };
    budget.try_charge(stroke.points.len() * 8)?;
    let limit = (budget.remaining / 8).min(65_536);
    let stamps = tapepen::sample(&stroke.points, tolerance, limit);
    budget.try_charge(stamps.as_ref().map_or(limit, |v| v.centers.len()) * 8)?;
    let centers = stamps?.centers;
    let (rx, ry) = (size / 8., size / 2.);
    let [dx, dy] = [rx * 0.18, ry * 0.05];
    let aa = tapepen::aa_width(size);
    let crop = centers
        .iter()
        .map(|&[x, y]| PixelBounds::from_rect([x - rx, y - ry, x + rx + dx + 1., y + ry + dy + 1.]))
        .reduce(PixelBounds::union)?;
    frame.offset(crop)?;
    let [left, top] = crop.origin();
    let [width, height] = crop.dimensions()?.map(|n| n as usize);
    let area = width * height;
    budget.try_charge(area * 2)?;
    let mut mask = vec![0; area];
    for [x, y] in centers {
        let (cx, cy) = (x - left, y - top);
        let xs = (cx - rx).floor() as usize..((cx + rx).ceil() as usize).min(width);
        let ys = (cy - ry).floor() as usize..((cy + ry).ceil() as usize).min(height);
        budget.try_charge(xs.len() * ys.len())?;
        for y in ys {
            let v = (y as f32 + 0.5 - cy) / ry;
            for x in xs.clone() {
                let u = (x as f32 + 0.5 - cx) / rx;
                let t = ((1. - (u * u + v * v)) / aa).clamp(0., 1.);
                let coverage = quantize(t * t * (3. - 2. * t));
                let dst = &mut mask[y * width + x];
                *dst = coverage.max(*dst);
            }
        }
    }

    let mut pixels = vec![[0; 4]; area];
    let at = |x: i32, y: i32| {
        if (x as usize) < width && (y as usize) < height {
            [mask[y as usize * width + x as usize]]
        } else {
            [0]
        }
    };
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let x = (i % width) as f32 + 0.5;
        let y = (i / width) as f32 + 0.5;
        let [shadow] = sample_linear([x - dx, y - dy], at);
        let opacity = f32::from(mask[i]) / 255.;
        let alpha = opacity + 0.2 * (f32::from(shadow) / 255.) * (1. - opacity);
        pixel[3] = quantize(alpha);
        if mask[i] != 0 {
            let rgb = fill.rgb([x - (origin.x as f32 - left), y - (origin.y as f32 - top)]);
            for (k, c) in rgb.into_iter().enumerate() {
                let channel = quantize((f32::from(c) / 255.) * opacity / alpha);
                pixel[k] = multiply(channel, pixel[3]);
            }
        }
    }
    Some(Coverage { crop, pixels })
}

enum Face<'a> {
    Solid([u8; 3]),
    Pattern(&'a [u8]),
}

impl Face<'_> {
    fn rgb(&self, position: [f32; 2]) -> [u8; 3] {
        match self {
            Self::Solid(rgb) => *rgb,
            Self::Pattern(tile) => sample_linear(position, |x, y| {
                let wrap = |i: i32| i.rem_euclid(PATTERN_SIDE as i32) as usize;
                let start = 4 * (wrap(y) * PATTERN_SIDE + wrap(x));
                [tile[start], tile[start + 1], tile[start + 2]]
            }),
        }
    }
}
