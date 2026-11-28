//! Bounded ColoredPencil RTV1 paint with an optional explicit depth bitmap.
use crate::ink::host_raster::AxisRect;
use crate::ink::host_rgba8::{
    over, premultiply, quantize, sample_linear_clamp_red, sample_unorm8_half_rtz,
};
use crate::{InkRasterContext, InkRasterError, InkRasterOrigin};

const POINT: &[u8] = include_bytes!("assets/point.r8");
const MAX_SAMPLES: usize = 16 * 1024 * 1024;

struct Stamp {
    rect: AxisRect<4>,
    alpha: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct DepthMap<'a> {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) pixels: &'a [[u8; 4]],
    pub(crate) background_scale: f32,
}

pub(crate) struct Plan<'a> {
    stamps: Vec<Stamp>,
    frame: [usize; 2],
    argb: u32,
    work: usize,
    depth: Option<DepthMap<'a>>,
}

pub(crate) fn prepare_depth<'a>(
    rows: &[[f32; 5]],
    context: InkRasterContext,
    argb: u32,
    budget: usize,
    depth: Option<DepthMap<'a>>,
) -> Result<Plan<'a>, InkRasterError> {
    let count = context.pixel_count()?;
    if rows.len() > 16_384 {
        return Err(InkRasterError::WorkLimit);
    }
    let mut work = count + rows.len() * 32;
    if let Some(depth) = depth {
        let context = crate::InkRasterDepthContext {
            width: u32::try_from(depth.width).map_err(|_| InkRasterError::InvalidDepthMap)?,
            height: u32::try_from(depth.height).map_err(|_| InkRasterError::InvalidDepthMap)?,
            background_scale: depth.background_scale,
        };
        let depth_count = context.pixel_count()?;
        if depth_count != depth.pixels.len() {
            return Err(InkRasterError::InvalidDepthMap);
        }
        work += depth_count;
    }
    if work > budget {
        return Err(InkRasterError::WorkLimit);
    }
    let mut stamps = Vec::new();
    stamps
        .try_reserve_exact(rows.len())
        .map_err(|_| InkRasterError::Allocation)?;
    let mut samples = 0usize;
    let [width, height] = [context.width, context.height].map(|n| n as f32);
    let y_up = context.origin == InkRasterOrigin::BottomLeft;
    let scale = context.pixels_per_unit as f32;
    let project = |value: f32, extent: f32, sign: f32| {
        let clip = value * (2. * scale / extent * sign) - sign;
        (clip, clip.mul_add(extent / 2., extent / 2.))
    };
    for &[x, y, half, row, alpha] in rows {
        if [x, y, half, row, alpha].iter().any(|v| !v.is_finite())
            || half <= 0.
            || half > 768.
            || ![0., 1., 2.].contains(&row)
            || !(0. ..=1.).contains(&alpha)
        {
            return Err(InkRasterError::InvalidStroke("ColoredPencil derived stamp"));
        }
        let x_projected = [x - half, x + half].map(|p| project(p, width, 1.));
        let y_projected =
            [y - half, y + half].map(|p| project(p, height, if y_up { 1. } else { -1. }));
        let xx = x_projected.map(|(_, pixel)| pixel);
        let yy = y_projected.map(|(_, pixel)| pixel);
        let pu = x_projected.map(|(clip, _)| (clip + 1.) * 0.5);
        let pv = y_projected.map(|(clip, _)| (clip + 1.) * 0.5);
        let values = [
            [0., 0., 1., 1.],
            [
                (1. + row) * (1. / 3.),
                row * (1. / 3.),
                (1. + row) * (1. / 3.),
                row * (1. / 3.),
            ],
            [pu[0], pu[0], pu[1], pu[1]],
            [pv[0], pv[1], pv[0], pv[1]],
        ];
        let rect = AxisRect::new(xx, yy, [context.width, context.height], values, y_up)
            .ok_or(InkRasterError::InvalidStroke("ColoredPencil varying plane"))?;
        let [xa, ya, xb, yb] = rect.bounds();
        let area = (xb - xa) * (yb - ya);
        samples += area;
        work += area * if depth.is_some() { 5 } else { 1 };
        if samples > MAX_SAMPLES || work > budget {
            return Err(InkRasterError::WorkLimit);
        }
        stamps.push(Stamp { rect, alpha });
    }
    Ok(Plan {
        stamps,
        frame: [context.width as usize, context.height as usize],
        argb,
        work,
        depth,
    })
}

impl Plan<'_> {
    pub(crate) fn work(&self) -> usize {
        self.work
    }

    pub(crate) fn render(&self, prior: &[[u8; 4]]) -> Result<Vec<[u8; 4]>, InkRasterError> {
        if prior.len() != self.frame[0] * self.frame[1] {
            return Err(InkRasterError::InvalidBackdrop);
        }
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(prior.len())
            .map_err(|_| InkRasterError::Allocation)?;
        pixels.extend_from_slice(prior);
        let color = [
            (self.argb >> 16) as u8,
            (self.argb >> 8) as u8,
            self.argb as u8,
        ];
        let alpha = (self.argb >> 24) as u8 as f32 / 255.;
        let depth = self.depth.map(|depth| {
            (
                depth,
                [
                    (self.frame[0] as f32 / depth.width as f32) / depth.background_scale,
                    (self.frame[1] as f32 / depth.height as f32) / depth.background_scale,
                ],
            )
        });
        for stamp in &self.stamps {
            let [xa, ya, xb, yb] = stamp.rect.bounds();
            for y in ya..yb {
                for x in xa..xb {
                    let Some(uv) = stamp.rect.sample(x, y) else {
                        continue;
                    };
                    let index = |q: f32, n: usize| {
                        (q * n as f32).floor().clamp(0., (n - 1) as f32) as usize
                    };
                    let sample =
                        sample_unorm8_half_rtz(POINT[index(uv[1], 30) * 10 + index(uv[0], 10)]);
                    let coverage = alpha * sample;
                    let coverage = if let Some((depth, scale)) = depth {
                        coverage
                            * sample_linear_clamp_red(
                                depth.pixels,
                                depth.width,
                                depth.height,
                                [uv[2] * scale[0], uv[3] * scale[1]],
                            )
                    } else {
                        coverage
                    };
                    let source_alpha = quantize(coverage * stamp.alpha);
                    let source = premultiply([color[0], color[1], color[2], source_alpha]);
                    let pixel = &mut pixels[y * self.frame[0] + x];
                    *pixel = over(*pixel, source);
                }
            }
        }
        Ok(pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::saved_records;
    use super::*;
    use sha2::{Digest, Sha256};

    fn frame_digest(
        rows: &[[f32; 5]],
        origin: InkRasterOrigin,
        scale: u32,
        argb: u32,
        background: [u8; 4],
        depth: Option<DepthMap<'_>>,
    ) -> String {
        let context = InkRasterContext {
            width: 256,
            height: 256,
            pixels_per_unit: scale,
            origin,
        };
        let plan = prepare_depth(rows, context, argb, 64 * 1024 * 1024, depth).unwrap();
        assert!(plan.work() >= 256 * 256);
        let pixels = plan.render(&vec![background; 256 * 256]).unwrap();
        let mut hash = Sha256::new();
        let (scanlines, remainder) = pixels.as_chunks::<256>();
        assert!(remainder.is_empty());
        for scanline in scanlines.iter().rev() {
            hash.update(scanline.as_flattened());
        }
        format!("{:x}", hash.finalize())
    }

    #[test]
    fn varying_records_match_native_rgba_over_verified_priors() {
        let records = saved_records();
        for (origin, scale, argb, prior, expected) in [
            (
                InkRasterOrigin::TopLeft,
                1,
                0x8044aaee,
                [0, 0, 0, 0],
                "0bdbe9f41441e4c6886643803669daee0e844b11ae38aa1fe7e0ce28d34459b9",
            ),
            (
                InkRasterOrigin::BottomLeft,
                2,
                0x8044aaee,
                [64, 32, 96, 128],
                "6783a7bf8d257c4973b27ba6e23cd8c71c3f11d9c1bcce9ba973e6defafbc44d",
            ),
            (
                InkRasterOrigin::TopLeft,
                1,
                0xff44aaee,
                [255, 255, 255, 255],
                "152752a390b4c70f42479afde3b6e125b23cf5208d0870d14b782f09cb829bc6",
            ),
            (
                InkRasterOrigin::BottomLeft,
                2,
                0x0044aaee,
                [64, 32, 96, 128],
                "adfeb95af82709a4b8b5cfa685831c86b290df3de24bf9da0a3ac9721ba4aa2d",
            ),
            (
                InkRasterOrigin::BottomLeft,
                2,
                0x80c04020,
                [64, 32, 96, 128],
                "0754708459ae56ad3ae333a7ff40ea77e1f8548806f006d668ae55d8875430c1",
            ),
        ] {
            assert_eq!(
                frame_digest(&records, origin, scale, argb, prior, None),
                expected
            );
        }
    }

    #[test]
    fn native_depth_branch_matches_bitmap_sampling_and_ordered_rgba() {
        let records = saved_records();
        let grid: Vec<[u8; 4]> = (0..17)
            .flat_map(|y| (0..31).map(move |x| [(x * 37 + y * 61) as u8, 11, 229, 255]))
            .collect();
        let alpha_zero: Vec<_> = grid.iter().map(|p| [p[0], p[1], p[2], 0]).collect();
        for (red, expected) in [
            (
                255,
                "81ca97d775df4059facbc278ecb43e580aa7fd295c20f91f0c9f5ab0206e9225",
            ),
            (
                0,
                "adfeb95af82709a4b8b5cfa685831c86b290df3de24bf9da0a3ac9721ba4aa2d",
            ),
            (
                128,
                "3d265e0285cf546342f1a0a1d3cb55b76d9911547cf55685007c2201c3333a57",
            ),
        ] {
            let depth = DepthMap {
                width: 1,
                height: 1,
                pixels: &[[red, 77, 199, 255]],
                background_scale: 0.5,
            };
            assert_eq!(
                frame_digest(
                    &records,
                    InkRasterOrigin::TopLeft,
                    1,
                    0x8044aaee,
                    [64, 32, 96, 128],
                    Some(depth)
                ),
                expected
            );
        }
        for (origin, scale, background_scale, expected) in [
            (
                InkRasterOrigin::TopLeft,
                1,
                0.5,
                "2717de80976368262d85e41b0637ef2b9f236bd533a006386c1e01830b58e0d4",
            ),
            (
                InkRasterOrigin::BottomLeft,
                2,
                2.0,
                "193b6be5e5ee26da26e4c2a3919c915c22a6598acfcdeff6e54a03ae19d1e926",
            ),
        ] {
            for pixels in [&grid, &alpha_zero] {
                let depth = DepthMap {
                    width: 31,
                    height: 17,
                    pixels,
                    background_scale,
                };
                assert_eq!(
                    frame_digest(
                        &records,
                        origin,
                        scale,
                        0x8044aaee,
                        [64, 32, 96, 128],
                        Some(depth)
                    ),
                    expected
                );
            }
        }
    }
}
