pub(crate) fn quantize(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round_ties_even() as u8
}

/// Captured lowp R8 sample: normalize in F32, narrow to F16 toward zero, widen.
pub(crate) fn sample_unorm8_half_rtz(byte: u8) -> f32 {
    let normalized = f32::from(byte) * f32::from_bits(0x3b80_8081);
    // Nonzero R8 UNORM values are normal in F16, so narrowing drops 13 bits.
    f32::from_bits(normalized.to_bits() & !0x1fff)
}

/// Captured RGBA8 linear/clamp sampler, red result narrowed to F16 RTZ.
/// Callers validate dimensions, storage and finite bounded coordinates first.
pub(crate) fn sample_linear_clamp_red(
    pixels: &[[u8; 4]],
    width: usize,
    height: usize,
    uv: [f32; 2],
) -> f32 {
    let texel = [uv[0] * width as f32, uv[1] * height as f32];
    let [red] = sample_linear(texel, |x, y| {
        let x = x.clamp(0, width as i32 - 1) as usize;
        let y = y.clamp(0, height as i32 - 1) as usize;
        [pixels[y * width + x][0]]
    });
    sample_unorm8_half_rtz(red)
}

pub(crate) fn sample_linear<const N: usize>(
    texel: [f32; 2],
    read: impl Fn(i32, i32) -> [u8; N],
) -> [u8; N] {
    let [u, v] = texel.map(|value| (value * 256.).round_ties_even() as i32 - 128);
    let (x, y) = (u >> 8, v >> 8);
    let [a, b, c, d] = [
        read(x, y),
        read(x + 1, y),
        read(x, y + 1),
        read(x + 1, y + 1),
    ];
    let lerp = |a: u8, b: u8, fraction: i32| {
        (i32::from(a) + ((fraction * (i32::from(b) - i32::from(a)) + 128) >> 8)).clamp(0, 255) as u8
    };
    std::array::from_fn(|i| {
        lerp(
            lerp(a[i], b[i], u & 255),
            lerp(c[i], d[i], u & 255),
            v & 255,
        )
    })
}

pub(crate) fn multiply(a: u8, b: u8) -> u8 {
    let product = u32::from(a) * u32::from(b);
    ((product + (product >> 8) + 128) >> 8) as u8
}

pub(crate) fn premultiply(source: [u8; 4]) -> [u8; 4] {
    let [r, g, b, a] = source;
    [multiply(r, a), multiply(g, a), multiply(b, a), a]
}

pub(crate) fn over(destination: [u8; 4], source: [u8; 4]) -> [u8; 4] {
    let inverse_alpha = 255 - source[3];
    std::array::from_fn(|channel| {
        source[channel].saturating_add(multiply(destination[channel], inverse_alpha))
    })
}

pub(crate) fn over_straight(destination: [u8; 4], source: [u8; 4]) -> [u8; 4] {
    let [r, g, b, a] = source;
    let alpha = u16::from(a);
    let blend = |src: u8, dst: u8| {
        let sum = u16::from(src) * alpha + u16::from(dst) * (255 - alpha);
        ((sum + 127) / 255) as u8
    };
    [
        blend(r, destination[0]),
        blend(g, destination[1]),
        blend(b, destination[2]),
        blend(255, destination[3]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalized_byte_multiply_preserves_host_boundary_cases() {
        for (a, b, expected) in [(152, 229, 136), (191, 253, 189), (255, 255, 255)] {
            assert_eq!(multiply(a, b), expected);
            assert_eq!(multiply(b, a), expected);
        }
        let mismatches = (0..=255u8)
            .flat_map(|a| (0..=255u8).map(move |b| (a, b)))
            .filter(|&(a, b)| {
                u32::from(multiply(a, b)) != (u32::from(a) * u32::from(b) + 127) / 255
            })
            .count();
        assert_eq!(mismatches, 24);
    }

    // Independent native Marker4 drawables, bounded to one Mesa host control.
    #[test]
    fn marker4_independent_colors_composite_in_draw_order() {
        let pixels = include_bytes!("../../tests/assets/marker4-independent-colors.rgba");
        assert_eq!(pixels.len(), 282 * 24);
        let background = [32, 64, 128, 255];
        let mut different = 0;
        for record in pixels.as_chunks::<24>().0 {
            let pixel =
                |index: usize| -> [u8; 4] { record[index * 4..index * 4 + 4].try_into().unwrap() };
            let [a, b, ab, ba, bg, bg0] = std::array::from_fn(pixel);
            assert_eq!(over(a, b), ab);
            assert_eq!(over(b, a), ba);
            assert_eq!(over(background, a), bg0);
            assert_eq!(over(bg0, b), bg);
            different += usize::from(ab != ba);
        }
        assert!(different > 0);
    }
}
