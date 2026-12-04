use super::device_raster::{self, Context};
use super::frame_tests::native_frame_hash;

pub(super) fn mixed_records() -> Vec<[f32; 14]> {
    device_raster::records(include_bytes!(
        "../../../tests/fixtures/native/ink_pencils/mixed.vbo"
    ))
}

#[test]
fn mixed_stamp_order_and_backdrops_match_native_pixels() {
    let colored = device_raster::records(include_bytes!(
        "../../../tests/fixtures/native/ink_pencils/colored.vbo"
    ));
    let mixed = mixed_records();
    let reversed: Vec<_> = mixed.iter().rev().copied().collect();
    for (records, background, expected) in [
        (
            &colored[..],
            [0, 0, 0, 0],
            "2ad53fb7831f42d633242c3491579e1f4380a73d5a5de0b64cf9f734bb0983a3",
        ),
        (
            &colored[..],
            [64, 32, 96, 128],
            "732e3bd4de7933cabb668ee0b3fc3c801781a9a5b1cc566a2b95c359132bdd38",
        ),
        (
            &colored[..],
            [255, 255, 255, 255],
            "b86d250971a29b84bd151f626f0b2ac21b51901ce620274875ad3d6a1c65d1d1",
        ),
        (
            &colored[..],
            [64, 32, 96, 255],
            "e54b770bcd0a45d2bd734f0c7f414e32df6b1aed4142f004b7c3066a3d43b0a2",
        ),
        (
            &mixed[..],
            [0, 0, 0, 0],
            "32862e05c612a03bc81b3fd4c1f759d61b37d5fb758ef07271cae483e77c9bb6",
        ),
        (
            &mixed[..],
            [64, 32, 96, 128],
            "942e636dfd48ec2d9c9a5add76cc3bc9e26dc137a4958f23a6ae74f1c253df9c",
        ),
        (
            &mixed[..],
            [255, 255, 255, 255],
            "94b55c1f300a82bbe7de5df033aefd118683c3438143c1ef90e5a681c8b008e1",
        ),
        (
            &mixed[..],
            [64, 32, 96, 255],
            "57a5c306858befbaa17dd379066589d63e51912dd661acf43c7b16f43e58e869",
        ),
        (
            &reversed[..],
            [0, 0, 0, 0],
            "d0cbb3457b0f7e4a1cdefa8a0697c972e61ac3ca107cdf1298f11a405c564db4",
        ),
        (
            &reversed[..],
            [64, 32, 96, 128],
            "7d743084b8091cbc2137db45933e2f7a821097435e5594507dba50c186bb7d65",
        ),
        (
            &reversed[..],
            [255, 255, 255, 255],
            "96e8e3414e710c469aaa1a5e26bcef54f159eb0ae8132553d4ce0fecd371aaf6",
        ),
        (
            &reversed[..],
            [64, 32, 96, 255],
            "f23f1c84e0b93f9e0a8437f5e4f0504536cdd7f89d2528455e347c82e0860d27",
        ),
    ] {
        let backdrop = vec![background; 192 * 192];
        let image =
            device_raster::render_with_backdrop(records, Context::default(), Some(&backdrop))
                .unwrap();
        assert_eq!(native_frame_hash(&image), expected);
    }
}

#[test]
fn existing_canvas_preserves_stamp_order_across_submission_boundaries() {
    let mut submitted = vec![[64, 32, 96, 128]; 192 * 192];
    for chunk in mixed_records().chunks(13) {
        submitted =
            device_raster::render_with_backdrop(chunk, Context::default(), Some(&submitted))
                .unwrap();
    }
    assert_eq!(
        native_frame_hash(&submitted),
        "942e636dfd48ec2d9c9a5add76cc3bc9e26dc137a4958f23a6ae74f1c253df9c"
    );
}
