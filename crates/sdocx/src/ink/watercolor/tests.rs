use super::{DrawableVersion, Point, SavedStrokeInput, raster, sample_saved_stroke, shader};
use crate::ink::host_rgba8::over;
use sha2::{Digest, Sha256};

fn saved_dabs(version: DrawableVersion) -> Vec<[f32; 6]> {
    let points = [(0., 0.), (10., 0.), (20., 5.), (30., 5.)].map(|(x, y)| Point { x, y });
    sample_saved_stroke(
        SavedStrokeInput {
            points: &points,
            pressures: &[0.1, 0.35, 0.7, 1.0],
            timestamps: &[0, 8, 19, 37],
            pen_size: 8.0,
            color_argb: 0x8044aaee,
            color_type: 0,
            stroke_type: 0,
            curve_enabled: true,
            tool_type: 2,
            canvas: [1920, 1080],
        },
        version,
    )
    .unwrap()
}

#[test]
fn saved_stroke_v1_v2_match_native_addpoint_streams() {
    for (version, native_sha256) in [
        (
            DrawableVersion::V1,
            "54a75f68b07b8b3a4b61eff9bd4c6bc0f36113b3755d189c8e48a799dba620e6",
        ),
        (
            DrawableVersion::V2,
            "bd4aec92206505f7450c675ec926ceb0c351e499864631ac2ae9ca7cf1439f82",
        ),
    ] {
        let dabs = saved_dabs(version);
        assert_eq!(dabs.len(), 15, "{version:?}");
        let bytes: Vec<_> = dabs
            .into_iter()
            .flatten()
            .flat_map(f32::to_le_bytes)
            .collect();
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            native_sha256,
            "{version:?}"
        );
    }
}

#[test]
fn native_composite_kernel_matches_every_mask_red_green_pair() {
    for (argb, backdrop, native_sha256) in [
        (
            0x8044aaee,
            [0; 4],
            "5497b535de099fd0a7c2763127e0b98a0b4f5320545b441792a758fc450bbb3e",
        ),
        (
            0xff44aaee,
            [0; 4],
            "605d7204f7ff7c522921ad4d544af238b1d823316b85120a02a8a42e6dc89ef3",
        ),
        (
            0x0044aaee,
            [0; 4],
            "34a150a2ae881b05b90251d43b50e1369702d4387a12010bd7539a178984e528",
        ),
        (
            0x80c04020,
            [0; 4],
            "e69afb9b2bdcdb3404943b119a31b43d8858b87668cbd7e1edd1f14b5fea7338",
        ),
        (
            0x8044aaee,
            [255; 4],
            "58c5d7ca059f49770fad4d4ecdc2a97030d5e21ba571a115602b97f262c57fd5",
        ),
        (
            0x8044aaee,
            [64, 32, 96, 128],
            "a7ed1f8a8572d5bae289561b5b16465abf6ddd741aa7f2a812e9aa7d54c34212",
        ),
    ] {
        let color = shader::input_color(argb);
        let mut pixels = Vec::with_capacity(256 * 256 * 4);
        for green in 0..=255 {
            for red in 0..=255 {
                let source = if red == 0 {
                    [0; 4]
                } else {
                    shader::source_shader_rgba(green, color, red).1
                };
                pixels.extend_from_slice(&over(backdrop, source));
            }
        }
        assert_eq!(
            format!("{:x}", Sha256::digest(pixels)),
            native_sha256,
            "{argb:08x} over {backdrop:?}"
        );
    }
}

#[test]
fn saved_dabs_match_native_non_square_frames_on_a_translucent_backdrop() {
    let dabs = saved_dabs(DrawableVersion::V1);
    let projection = [
        2. / 384.,
        0.,
        0.,
        0.,
        0.,
        -2. / 320.,
        0.,
        0.,
        0.,
        0.,
        -1. / 32767.,
        0.,
        -1.,
        1.,
        0.,
        1.,
    ];
    for ([width, height], native_sha256) in [
        (
            [384, 320],
            "cdf31d4fa6dfa107131b80c311613ba3e4a4d7747d2c0acecb75624387798a7d",
        ),
        (
            [768, 640],
            "88e92267ab65a1899d051eda4694efa82f6c8aff7727de108901ca3581eeb760",
        ),
    ] {
        let plan =
            raster::prepare(&dabs, [width, height], projection, 0x8044aaee, usize::MAX).unwrap();
        let backdrop = vec![[64, 32, 96, 128]; width as usize * height as usize];
        let pixels = plan.render(&backdrop).unwrap();
        let mut native_order = Sha256::new();
        for row in pixels.chunks_exact(width as usize).rev() {
            native_order.update(row.as_flattened());
        }
        assert_eq!(
            format!("{:x}", native_order.finalize()),
            native_sha256,
            "{width} x {height}"
        );
    }
}

#[test]
fn watercolor_getter_matches_all_native_alpha_controls() {
    let mut alpha_bytes = Sha256::new();
    for alpha in 0..=255 {
        let [red, green, blue, opacity] = shader::input_color((alpha << 24) | 0x0044aaee);
        assert_eq!(
            [red, green, blue].map(f32::to_bits),
            [0x3e888889, 0x3f2aaaab, 0x3f6eeeef],
        );
        alpha_bytes.update(opacity.to_le_bytes());
    }
    assert_eq!(
        format!("{:x}", alpha_bytes.finalize()),
        "717f967df4fe141c60cb2e2fb86f23b063a588b6694b5bd71e9bf5a837ae7f89"
    );
}

#[test]
fn packaged_pattern_matches_native_rgba_channels() {
    assert_eq!(
        format!("{:x}", Sha256::digest(include_bytes!("assets/pattern.rg8"))),
        "b28f0150d930aa8c95534b0fe8c70803079956632328b882bde03936fa54d2b8",
    );
}
