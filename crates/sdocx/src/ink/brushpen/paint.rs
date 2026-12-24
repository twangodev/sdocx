//! Conditional host-Mesa BrushPen V1 paint model joined to a captured native caller.
//! The public canvas supplies explicit textures and uniforms to this host model;
//! saved pages use the calibrated unit-scale approximation below.

use crate::ink::host_rgba8::sample_unorm8_half_rtz;

#[derive(Clone, Copy)]
pub(crate) struct Rgba8<'a> {
    pub width: usize,
    pub height: usize,
    /// RGBA8 bytes in upload order; row zero is the GL texture's first row.
    pub bytes: &'a [u8],
}

#[derive(Clone, Copy)]
pub(crate) struct Context {
    pub width: usize,
    pub height: usize,
    /// Exact column-major uniform submitted to the native V1 program.
    pub projection: [f32; 16],
    pub rgb: [f32; 3],
    pub grain_period: [f32; 2],
    pub grain_offset: [f32; 2],
    pub num_tiles: f32,
}

#[derive(Debug)]
pub(crate) enum Error {
    Texture,
    Context,
    Record,
}

#[derive(Clone, Copy)]
struct ScreenQuad {
    left: f32,
    right: f32,
    bottom: f32,
    top: f32,
    origin: [f32; 2],
    s_gradient: [f32; 2],
    t_gradient: [f32; 2],
}

const MASK_COUNT: usize = 7;
const MASK_SIDE: usize = 48;
const MASK_PIXELS: usize = MASK_SIDE * MASK_SIDE;
const ATLAS_COLUMNS: usize = 3;
const ATLAS_SIDE: usize = ATLAS_COLUMNS * MASK_SIDE;
const GRAIN_WIDTH: usize = 321;
const GRAIN_HEIGHT: usize = 228;
const MASK_BYTES: usize = MASK_COUNT * MASK_PIXELS;
const CHANNEL_BYTES: usize = MASK_BYTES + GRAIN_WIDTH * GRAIN_HEIGHT;
const _: () = assert!(MASK_COUNT <= ATLAS_COLUMNS * ATLAS_COLUMNS);

// The uncompressed bytes of the former brushpen-mask-and-grain.r8.zlib
// fixture contain one red channel per stamp in tile order, then paper grain.
// Expand once to the RGBA8 upload layout used by the native frame controls.
static TEXTURES: std::sync::LazyLock<(Vec<u8>, Vec<u8>)> = std::sync::LazyLock::new(|| {
    let channels: &[u8; CHANNEL_BYTES] = include_bytes!("assets/mask-and-grain.r8");
    let (tiles, grain) = channels.split_at(MASK_BYTES);
    let mut atlas = vec![0; ATLAS_SIDE * ATLAS_SIDE];
    for (index, tile) in tiles.as_chunks::<MASK_PIXELS>().0.iter().enumerate() {
        let left = index % ATLAS_COLUMNS * MASK_SIDE;
        let top = index / ATLAS_COLUMNS * MASK_SIDE;
        for (y, row) in tile.as_chunks::<MASK_SIDE>().0.iter().enumerate() {
            let begin = (top + y) * ATLAS_SIDE + left;
            atlas[begin..begin + MASK_SIDE].copy_from_slice(row);
        }
    }
    let rgba = |red: &[u8]| red.iter().flat_map(|&r| [r, 0, 0, 0]).collect();
    (rgba(&atlas), rgba(grain))
});

/// Paint a page-space crop at one pixel per note unit. The caller budgets
/// stamp work. Even crop edges keep the shader's 2×2 derivatives aligned to
/// the same grid for full strokes and individual replay batches.
#[cfg(feature = "render")]
pub(crate) fn paint_page(
    records: &[[f32; 11]],
    origin: [f32; 2],
    crop: [i32; 4],
) -> Option<Vec<[u8; 4]>> {
    let [x0, y0, x1, y1] = crop;
    let width = usize::try_from(x1.checked_sub(x0)?).ok()?;
    let height = usize::try_from(y1.checked_sub(y0)?).ok()?;
    let count = width.checked_mul(height)?;
    if count == 0 || count > 4 * 1024 * 1024 || crop.iter().any(|v| v & 1 != 0) {
        return None;
    }

    let (atlas, grain) = &*TEXTURES;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(count).ok()?;
    pixels.resize(count, [0; 4]);
    let sx = 2. / width as f32;
    let sy = -2. / height as f32;
    let tx = -1. - sx * x0 as f32;
    let ty = 1. - sy * y0 as f32;
    paint(
        records,
        Rgba8 {
            width: ATLAS_SIDE,
            height: ATLAS_SIDE,
            bytes: atlas,
        },
        Rgba8 {
            width: GRAIN_WIDTH,
            height: GRAIN_HEIGHT,
            bytes: grain,
        },
        Context {
            width,
            height,
            projection: [
                sx, 0., 0., 0., 0., sy, 0., 0., 0., 0., -1., 0., tx, ty, 0., 1.,
            ],
            rgb: [0.; 3],
            grain_period: [GRAIN_WIDTH as f32, -(GRAIN_HEIGHT as f32)],
            grain_offset: [origin[0] - x0 as f32, y1 as f32 - origin[1]],
            num_tiles: ATLAS_COLUMNS as f32,
        },
        pixels.as_flattened_mut(),
    )
    .ok()?;
    // Convert bottom-origin GL rows to the page's top-origin image order.
    let (top, bottom) = pixels.split_at_mut(count / 2);
    for (a, b) in top
        .chunks_exact_mut(width)
        .zip(bottom.rchunks_exact_mut(width))
    {
        a.swap_with_slice(b);
    }
    Some(pixels)
}

/// Paint captured 11-float RTV1 records over an existing bottom-left premultiplied RGBA8 target.
/// This reproduces one specific host-Mesa sampler profile, not portable GLES behavior.
pub(crate) fn paint(
    records: &[[f32; 11]],
    atlas: Rgba8<'_>,
    grain: Rgba8<'_>,
    context: Context,
    destination: &mut [u8],
) -> Result<(), Error> {
    validate_texture(atlas)?;
    validate_texture(grain)?;
    let byte_len = context
        .width
        .checked_mul(context.height)
        .and_then(|n| n.checked_mul(4));
    let determinant = context.projection[0] * context.projection[5]
        - context.projection[1] * context.projection[4];
    if context.width == 0
        || context.height == 0
        || byte_len != Some(destination.len())
        || context.projection.iter().any(|v| !v.is_finite())
        || context.projection[2] != 0.0
        || context.projection[6] != 0.0
        || context.projection[14] != 0.0
        || context.projection[3] != 0.0
        || context.projection[7] != 0.0
        || context.projection[15] != 1.0
        || !determinant.is_finite()
        || determinant == 0.0
        || context
            .rgb
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        || context
            .grain_period
            .iter()
            .any(|v| !v.is_finite() || *v == 0.0)
        || context.grain_offset.iter().any(|v| !v.is_finite())
        || !context.num_tiles.is_finite()
        || context.num_tiles <= 0.0
    {
        return Err(Error::Context);
    }
    for record in records {
        if record.iter().any(|v| !v.is_finite()) || record[2] <= 0.0 {
            return Err(Error::Record);
        }
        let quad = screen_quad(record, context);
        if quad
            .s_gradient
            .iter()
            .chain(&quad.t_gradient)
            .any(|v| !v.is_finite())
        {
            return Err(Error::Context);
        }
        let tile = record[3].floor();
        if tile < 0.0 || tile >= context.num_tiles * context.num_tiles {
            return Err(Error::Record);
        }
    }
    for record in records {
        let quad = screen_quad(record, context);
        let tile = record[3].floor();
        let opacity = record[3].fract() * 1000.0 / 255.0;
        let tile_x = tile % context.num_tiles;
        let tile_y = (tile / context.num_tiles).floor();
        let x0 = (quad.left.floor() as isize)
            .max(0)
            .min(context.width as isize) as usize;
        let x1 = (quad.right.ceil() as isize)
            .max(0)
            .min(context.width as isize) as usize;
        let y0 = (quad.bottom.floor() as isize)
            .max(0)
            .min(context.height as isize) as usize;
        let y1 = (quad.top.ceil() as isize)
            .max(0)
            .min(context.height as isize) as usize;

        for py in y0..y1 {
            for px in x0..x1 {
                let fx = px as f32 + 0.5;
                let fy = py as f32 + 0.5;
                // This is the smooth varying produced by the source vertex shader:
                // aRectPoint.zw is (0,1),(0,0),(1,1),(1,0) on the four corners.
                let [s, t] = interpolate_frag_coord(fx, fy, quad);
                if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&t) {
                    continue;
                }
                let atlas_u = s / context.num_tiles + tile_x / context.num_tiles;
                let atlas_v = (1.0 - t) / context.num_tiles + tile_y / context.num_tiles;
                let mask = sample_nearest(atlas, atlas_u, atlas_v, false);
                if mask == 0.0 {
                    continue;
                }

                let grain_u = (fx - context.grain_offset[0]) / context.grain_period[0];
                let grain_v = (fy - context.grain_offset[1]) / context.grain_period[1];
                let grain_alpha = sample_nearest(grain, grain_u, grain_v, true);
                if grain_alpha <= 0.0 {
                    continue;
                }

                let mag = ((s - 0.5) * record[4] + (0.5 - t) * record[5]) / 0.5;
                let mut grad_min = (record[6] * record[4] + record[7] * record[5]).abs() + 0.5;
                if grad_min > 1.0 {
                    grad_min = 1.0;
                }
                let grad_alpha = (grad_min - 1.0) / 2.0 * mag + (1.0 + grad_min) / 2.0;
                let mut alpha = mask * opacity * grad_alpha;
                if alpha <= 0.0 {
                    continue;
                }
                // Native shader: alpha = alpha*alpha + alpha*grain.r*(1-alpha).
                alpha = alpha * alpha + alpha * grain_alpha * (1.0 - alpha);
                if alpha <= 0.0 {
                    continue;
                }

                let dist = radial_distance(s, t);
                let fwidth = quad_fwidth(px, py, quad);
                if fwidth <= 0.0 {
                    continue;
                }
                let smooth = 1.0 - clamp01((dist - (0.5 - fwidth)) / fwidth);
                if smooth <= 0.0 {
                    continue;
                }
                blend_rgba8(
                    destination,
                    (py * context.width + px) * 4,
                    context.rgb,
                    alpha * smooth,
                );
            }
        }
    }
    Ok(())
}

fn screen_quad(record: &[f32; 11], c: Context) -> ScreenQuad {
    // Execute the source vertex expression and projection, then use the GL
    // viewport's scale/translate form. This preserves f32 operation order instead
    // of reducing the varying to ideal world-center/radius ratios.
    let [x, y, radius] = [record[0], record[1], record[2]];
    let project = |rx: f32, ry: f32| {
        let world_x = x + rx * radius;
        let world_y = y + ry * radius;
        let clip_x = c.projection[0] * world_x + c.projection[4] * world_y + c.projection[12];
        let clip_y = c.projection[1] * world_x + c.projection[5] * world_y + c.projection[13];
        let half_width = c.width as f32 * 0.5;
        let half_height = c.height as f32 * 0.5;
        [
            clip_x * half_width + half_width,
            clip_y * half_height + half_height,
        ]
    };
    let bl = project(-1.0, -1.0);
    let br = project(1.0, -1.0);
    let tl = project(-1.0, 1.0);
    let tr = project(1.0, 1.0);
    let dx = [br[0] - bl[0], br[1] - bl[1]];
    let dy = [tl[0] - bl[0], tl[1] - bl[1]];
    let det = dx[0] * dy[1] - dx[1] * dy[0];
    ScreenQuad {
        left: bl[0].min(br[0]).min(tl[0]).min(tr[0]),
        right: bl[0].max(br[0]).max(tl[0]).max(tr[0]),
        bottom: bl[1].min(br[1]).min(tl[1]).min(tr[1]),
        top: bl[1].max(br[1]).max(tl[1]).max(tr[1]),
        origin: bl,
        s_gradient: [dy[1] / det, -dy[0] / det],
        t_gradient: [dx[1] / det, -dx[0] / det],
    }
}

fn interpolate_frag_coord(px: f32, py: f32, q: ScreenQuad) -> [f32; 2] {
    let dx = px - q.origin[0];
    let dy = py - q.origin[1];
    [
        dx * q.s_gradient[0] + dy * q.s_gradient[1],
        1.0 + dx * q.t_gradient[0] + dy * q.t_gradient[1],
    ]
}

fn radial_distance(s: f32, t: f32) -> f32 {
    ((s - 0.5) * (s - 0.5) + (0.5 - t) * (0.5 - t)).sqrt()
}

fn quad_fwidth(px: usize, py: usize, q: ScreenQuad) -> f32 {
    // Mesa's captured 8-lane lowering has two 2x2 quads. For each quad, ddx
    // pairs lanes (0,1)/(2,3), while ddy pairs (0,2)/(1,3). Pixel grouping is
    // assumed aligned to framebuffer origin (x&!1,y&!1), as in this host path.
    // Neighbor values deliberately extrapolate the smooth varying beyond the stamp;
    // this represents derivative helper invocations on discarded/outside lanes.
    let qx = (px & !1) as f32;
    let qy = (py & !1) as f32;
    let d_x0 = radial_distance(
        interpolate_frag_coord(qx + 0.5, py as f32 + 0.5, q)[0],
        interpolate_frag_coord(qx + 0.5, py as f32 + 0.5, q)[1],
    );
    let d_x1 = radial_distance(
        interpolate_frag_coord(qx + 1.5, py as f32 + 0.5, q)[0],
        interpolate_frag_coord(qx + 1.5, py as f32 + 0.5, q)[1],
    );
    let d_y0 = radial_distance(
        interpolate_frag_coord(px as f32 + 0.5, qy + 0.5, q)[0],
        interpolate_frag_coord(px as f32 + 0.5, qy + 0.5, q)[1],
    );
    let d_y1 = radial_distance(
        interpolate_frag_coord(px as f32 + 0.5, qy + 1.5, q)[0],
        interpolate_frag_coord(px as f32 + 0.5, qy + 1.5, q)[1],
    );
    (d_x1 - d_x0).abs() + (d_y1 - d_y0).abs()
}

fn sample_nearest(tex: Rgba8<'_>, mut u: f32, mut v: f32, repeat: bool) -> f32 {
    if repeat {
        u -= u.floor();
        v -= v.floor();
    } else {
        u = clamp01(u);
        v = clamp01(v);
    }
    let x = ((u * tex.width as f32).floor() as usize).min(tex.width - 1);
    let y = ((v * tex.height as f32).floor() as usize).min(tex.height - 1);
    sample_unorm8_half_rtz(tex.bytes[(y * tex.width + x) * 4])
}

fn validate_texture(tex: Rgba8<'_>) -> Result<(), Error> {
    if tex.width == 0
        || tex.height == 0
        || tex
            .width
            .checked_mul(tex.height)
            .and_then(|n| n.checked_mul(4))
            != Some(tex.bytes.len())
    {
        return Err(Error::Texture);
    }
    Ok(())
}

fn blend_rgba8(dst: &mut [u8], offset: usize, rgb: [f32; 3], alpha: f32) {
    // Mesa 25.0.7 llvmpipe's RGBA8 path converts fragment RGBA to an
    // 8-bit normalized blend row before applying these captured factors. The
    // retained V7 frame labels the target RGBA8; if its internal format differs,
    // this host-source model is not applicable.
    let src = [
        unorm8(rgb[0]),
        unorm8(rgb[1]),
        unorm8(rgb[2]),
        unorm8(alpha),
    ];
    let inv_alpha = 255 - src[3];
    for i in 0..3 {
        let src_term = mul_unorm8(src[i], src[3]);
        let dst_term = mul_unorm8(dst[offset + i], inv_alpha);
        dst[offset + i] = src_term.saturating_add(dst_term);
    }
    // Separate alpha factors are ONE and ONE_MINUS_SRC_ALPHA.
    let dst_term = mul_unorm8(dst[offset + 3], inv_alpha);
    dst[offset + 3] = src[3].saturating_add(dst_term);
}

fn unorm8(x: f32) -> u8 {
    (clamp01(x) * 255.0).round_ties_even().clamp(0.0, 255.0) as u8
}

fn mul_unorm8(a: u8, b: u8) -> u8 {
    // Exact Mesa lp_build_mul_norm rounding: (ab + (ab >> 8) + 128) >> 8.
    let ab = a as u16 * b as u16;
    ((ab + (ab >> 8) + 128) >> 8).min(255) as u8
}
fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "render")]
    #[test]
    fn page_mask_keeps_texture_and_derivative_alignment_across_crops() {
        let record = [15.25, 10.5, 5., 0.255, 0.2, -0.4, 1., 0., 0., 0., 0.];
        let render = |crop| paint_page(&[record], [15.25, 10.5], crop);
        let full = render([0, 0, 32, 32]).unwrap();
        let crop = render([8, 2, 24, 18]).unwrap();
        assert!(full[10 * 32 + 15][3] > 0);
        assert_eq!(full[21 * 32 + 15][3], 0);
        for (y, row) in crop.as_chunks::<16>().0.iter().enumerate() {
            let offset = (y + 2) * 32 + 8;
            assert_eq!(row, &full[offset..offset + 16]);
        }
        for invalid in [
            [1, 0, 16, 16],
            [4, 0, 4, 8],
            [0, 0, 4096, 4096],
            [0, 0, -4, 6],
        ] {
            assert!(render(invalid).is_none());
        }
    }

    #[test]
    fn invalid_projection_or_late_record_leaves_destination_unchanged() {
        let bytes = [255; 4];
        let texture = Rgba8 {
            width: 1,
            height: 1,
            bytes: &bytes,
        };
        let mut projection = [0.0; 16];
        projection[0] = 1.0;
        projection[5] = 1.0;
        projection[15] = 1.0;
        let context = Context {
            width: 12,
            height: 8,
            projection,
            rgb: [1.0; 3],
            grain_period: [1.0; 2],
            grain_offset: [0.0; 2],
            num_tiles: 1.0,
        };
        let mut destination = [19; 12 * 8 * 4];
        for index in [3, 7, 2, 6, 14] {
            let mut invalid = context;
            invalid.projection[index] = 0.5;
            assert!(matches!(
                paint(&[], texture, texture, invalid, &mut destination),
                Err(Error::Context)
            ));
            assert_eq!(destination, [19; 12 * 8 * 4]);
        }
        let mut singular = context;
        singular.projection[5] = 0.0;
        assert!(matches!(
            paint(&[], texture, texture, singular, &mut destination),
            Err(Error::Context)
        ));
        let good = [0.0, 0.0, 1.0, 0.1, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let mut painted = destination;
        paint(&[good], texture, texture, context, &mut painted).unwrap();
        assert_ne!(painted, destination, "the valid record must paint pixels");
        let mut bad = good;
        bad[2] = 0.0;
        assert!(matches!(
            paint(&[good, bad], texture, texture, context, &mut destination),
            Err(Error::Record)
        ));
        assert_eq!(destination, [19; 12 * 8 * 4]);
    }
}

#[cfg(all(test, feature = "render"))]
mod native_canvas_tests {
    use crate::ink::test_strokes::{BRUSH_FRAME_ZLIB, BRUSH_PAYLOAD, serialized_brush};
    use flate2::read::ZlibDecoder;
    use sha2::{Digest, Sha256};
    use std::io::Read;

    fn inflate(bytes: &[u8]) -> Vec<u8> {
        let mut decoded = Vec::new();
        ZlibDecoder::new(bytes).read_to_end(&mut decoded).unwrap();
        decoded
    }

    fn paint_native_frame(
        stroke: &crate::Stroke,
        rgb: [u8; 3],
        atlas: &[u8],
        grain: &[u8],
    ) -> Vec<u8> {
        let mut canvas = crate::InkRasterCanvas::new(
            crate::InkRasterContext {
                width: 321,
                height: 228,
                pixels_per_unit: 1,
                origin: crate::InkRasterOrigin::TopLeft,
            },
            [0; 4],
        )
        .unwrap();
        canvas
            .paint_brushpen_glv10_host(
                stroke,
                crate::BrushPenPaintContext {
                    screen_width: 1920,
                    screen_height: 1080,
                    projection: [
                        0.006_230_529_4,
                        0.,
                        0.,
                        0.,
                        0.,
                        0.008_771_93,
                        0.,
                        0.,
                        0.,
                        0.,
                        -0.000_030_518_51,
                        0.,
                        -1.,
                        -1.,
                        0.,
                        1.,
                    ],
                    rgb: rgb.map(|channel| f32::from(channel) / 255.0),
                    grain_period: [321., 228.],
                    grain_offset: [132.823_96, 211.381_33],
                    num_tiles: 3.,
                    atlas: crate::BrushPenTexture {
                        width: 144,
                        height: 144,
                        rgba: atlas,
                    },
                    grain: crate::BrushPenTexture {
                        width: 321,
                        height: 228,
                        rgba: grain,
                    },
                },
            )
            .unwrap();
        // GL readback starts at the bottom row of the frame.
        canvas
            .pixels()
            .rchunks_exact(321)
            .flat_map(|row| row.as_flattened().iter().copied())
            .collect()
    }

    #[test]
    fn colored_pressure_stroke_matches_native_rgba_frame() {
        let mut stroke = serialized_brush(BRUSH_PAYLOAD);
        stroke.pen_width = 16.0;
        stroke.points[2] = stroke.points[0];
        for (pressure, captured) in stroke
            .pressures
            .iter_mut()
            .zip([0.15, 0.35, 0.65, 0.9].into_iter().cycle())
        {
            *pressure = captured;
        }
        let style = &mut stroke.rendering.as_mut().unwrap().style;
        style.pen_size = Some(16.0);
        style.color_argb = Some(0xff2379d1);

        let (atlas, grain) = &*super::TEXTURES;
        let frame = paint_native_frame(&stroke, [35, 121, 209], atlas, grain);
        // Native host capture from be5dc219:tools/brushpen-color-pressure/receipt.json.
        assert_eq!(
            format!("{:x}", Sha256::digest(frame)),
            "554a378bc9c23ca9f710c45297616208f4ae9d41f682c33af217b4f56438f7be"
        );
    }

    #[test]
    fn serialized_strokes_paint_native_rgba_frames() {
        let (atlas, grain) = &*super::TEXTURES;
        for (payload, expected, tolerance) in [
            (BRUSH_PAYLOAD, BRUSH_FRAME_ZLIB, 1),
            (
                include_bytes!("../../../tests/assets/brushpen-independent/payload.bin").as_slice(),
                include_bytes!("../../../tests/assets/brushpen-independent/frame.rgba.zlib")
                    .as_slice(),
                0,
            ),
            (
                include_bytes!("../../../tests/assets/brushpen-third/payload.bin").as_slice(),
                include_bytes!("../../../tests/assets/brushpen-third/frame.rgba.zlib").as_slice(),
                0,
            ),
        ] {
            let stroke = serialized_brush(payload);
            let actual = paint_native_frame(&stroke, [0; 3], atlas, grain);
            let expected = inflate(expected);
            assert_eq!(actual.len(), expected.len());
            let total_error: usize = actual
                .iter()
                .zip(&expected)
                .map(|(a, b)| usize::from(a.abs_diff(*b)))
                .sum();
            assert!(
                total_error <= tolerance,
                "native frame error: {total_error}"
            );
        }
    }
}
