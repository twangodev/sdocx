/*
 * Copyright (c) 2013-14 Mikko Mononen memon@inside.org
 *
 * This software is provided 'as-is', without any express or implied
 * warranty.  In no event will the authors be held liable for any damages
 * arising from the use of this software.
 *
 * Permission is granted to anyone to use this software for any purpose,
 * including commercial applications, and to alter it and redistribute it
 * freely, subject to the following restrictions:
 *
 * 1. The origin of this software must not be misrepresented; you must not
 * claim that you wrote the original software. If you use this software
 * in a product, an acknowledgment in the product documentation would be
 * appreciated but is not required.
 * 2. Altered source versions must be plainly marked as such, and must not be
 * misrepresented as being the original software.
 * 3. This notice may not be removed or altered from any source distribution.
 *
 * The polygon rasterization is heavily based on stb_truetype rasterizer
 * by Sean Barrett - http://nothings.org/
 *
 */
//! Altered Rust translation of NanoSVG solid blending and defringing.

#[expect(
    clippy::arithmetic_side_effects,
    reason = "products of 8-bit channels and 257 stay inside u32"
)]
fn div255(x: u32) -> u32 {
    ((x + 1) * 257) >> 16
}

/// Blends `color` over the pixels `coverage` reaches; NaN opacity draws nothing.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "8-bit channel arithmetic stays inside u32"
)]
pub fn blend(dst: &mut [u8], coverage: &[u8], color: u32, opacity: f32) {
    let alpha = ((color >> 24) * (opacity.clamp(0.0, 1.0) * 256.0) as u32) >> 8;
    for (pixel, &cover) in dst.as_chunks_mut::<4>().0.iter_mut().zip(coverage) {
        let a = div255(u32::from(cover) * alpha);
        let inverse = 255 - a;
        for (i, channel) in pixel[..3].iter_mut().enumerate() {
            let c = (color >> (8 * i)) & 255;
            *channel = (div255(c * a) + div255(inverse * u32::from(*channel))) as u8;
        }
        pixel[3] = (a + div255(inverse * u32::from(pixel[3]))) as u8;
    }
}

pub fn finish(image: &mut [u8], width: usize, height: usize) {
    if width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
        != Some(image.len())
    {
        return;
    }
    let pixels = image.as_chunks_mut::<4>().0;
    for [red, green, blue, alpha] in pixels.iter_mut() {
        for channel in [red, green, blue] {
            if let Some(value) = u32::from(*channel)
                .saturating_mul(255)
                .checked_div(u32::from(*alpha))
            {
                *channel = value as u8;
            }
        }
    }
    // Defringe: a transparent pixel takes the mean color of its opaque neighbors.
    // Only transparent pixels change and only opaque ones are read, so order is free.
    let at = |pixels: &[[u8; 4]], x: usize, y: usize| {
        y.checked_mul(width)
            .and_then(|row| row.checked_add(x))
            .and_then(|index| pixels.get(index))
            .copied()
    };
    for y in 0..height {
        for x in 0..width {
            if at(pixels, x, y).is_none_or(|[_, _, _, alpha]| alpha != 0) {
                continue;
            }
            // NanoSVG skips the first column and row as left and upper neighbors.
            let neighbors = [
                x.checked_sub(1).filter(|_| x > 1).map(|left| (left, y)),
                x.checked_add(1)
                    .filter(|&right| right < width)
                    .map(|right| (right, y)),
                y.checked_sub(1).filter(|_| y > 1).map(|up| (x, up)),
                y.checked_add(1)
                    .filter(|&down| down < height)
                    .map(|down| (x, down)),
            ];
            let (sum, count) = neighbors
                .into_iter()
                .flatten()
                .filter_map(|(nx, ny)| at(pixels, nx, ny))
                .filter(|[_, _, _, alpha]| *alpha != 0)
                .fold(([0_u32; 3], 0_u32), |(sum, count), [r, g, b, _]| {
                    let [sr, sg, sb] = sum;
                    let channels = [
                        sr.saturating_add(r.into()),
                        sg.saturating_add(g.into()),
                        sb.saturating_add(b.into()),
                    ];
                    (channels, count.saturating_add(1))
                });
            let index = y.checked_mul(width).and_then(|row| row.checked_add(x));
            if let Some([red, green, blue, _]) = index.and_then(|index| pixels.get_mut(index)) {
                for (channel, total) in [red, green, blue].into_iter().zip(sum) {
                    if let Some(value) = total.checked_div(count) {
                        *channel = value as u8;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_solid_overlap_and_defringe() {
        let mut image = vec![0; 12];
        blend(&mut image, &[0, 255, 0], 0x800000ff, 1.0);
        blend(&mut image, &[0, 255, 0], 0x8000ff00, 1.0);
        assert_eq!(&image[4..8], &[63, 128, 0, 191]);
        finish(&mut image, 3, 1);
        assert_eq!(image, [84, 170, 0, 0, 84, 170, 0, 191, 84, 170, 0, 0]);
    }
}
