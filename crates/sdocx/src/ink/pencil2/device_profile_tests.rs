use super::device_raster::{self, Context};
use super::frame_tests::native_frame_hash;
use sha2::{Digest, Sha256};
#[test]
fn packaged_raster_textures_match_native_uploads() {
    assert_eq!(
        format!("{:x}", Sha256::digest(include_bytes!("assets/grain.r8"))),
        "dbe4f006debde4b765c1e5ee6966798dd8b14cdc939b149c9e22770a2c0f97f9"
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(include_bytes!("assets/point.r8"))),
        "475d71a47445657c58c944fb14a4746a248b57d33aff7bff864f30dc72d9ad6f"
    );
}

#[test]
fn full_rgba_frames_match_native_transform_receipts() {
    let records = device_raster::records(include_bytes!(
        "../../../tests/fixtures/native/ink_pencils/scaled.vbo"
    ));
    for (scale, translation_x, expected) in [
        (
            1.,
            0.,
            "a062fad3bde64ecb689a3b8a75531ec0ad7af0471e5b104e94479741284a30dd",
        ),
        (
            1.,
            6.,
            "a12c58b452789cb4bb9394f39033117384370c949deb76bfbab728eec022cd3c",
        ),
        (
            2.,
            0.,
            "1df543b31da78bb794955e572ca80c781eaeb4ce4ac2384eb95aaa1ed6bfeccd",
        ),
    ] {
        let image = device_raster::render(
            &records,
            Context {
                scale,
                translation: [translation_x, 0.],
                ..Context::default()
            },
        )
        .unwrap();
        assert_eq!(native_frame_hash(&image), expected);
    }
}
