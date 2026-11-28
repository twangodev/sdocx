use super::device_raster::{self, Context};
use super::frame_tests::native_pixels;

#[test]
fn isolated_stamp_matches_native_pixels_over_three_backdrops() {
    let records = device_raster::records(include_bytes!(
        "test_assets/isolated_record/fragment-isolated-record.bin"
    ));
    for (before, after) in [
        (
            include_bytes!(
                "test_assets/isolated_record/fragment-isolated-record-transparent-prior.rgba.zlib"
            )
            .as_slice(),
            include_bytes!(
                "test_assets/isolated_record/fragment-isolated-record-transparent.rgba.zlib"
            )
            .as_slice(),
        ),
        (
            include_bytes!(
                "test_assets/isolated_record/fragment-isolated-record-opaque-prior.rgba.zlib"
            )
            .as_slice(),
            include_bytes!("test_assets/isolated_record/fragment-isolated-record-opaque.rgba.zlib")
                .as_slice(),
        ),
        (
            include_bytes!(
                "test_assets/isolated_record/fragment-isolated-record-translucent-prior.rgba.zlib"
            )
            .as_slice(),
            include_bytes!(
                "test_assets/isolated_record/fragment-isolated-record-translucent.rgba.zlib"
            )
            .as_slice(),
        ),
    ] {
        let prior = native_pixels(before);
        let native = native_pixels(after);
        let rust = device_raster::render_with_backdrop(
            &records,
            Context {
                translation: [12., 12.],
                grain_offset: [132.41742, 138.9748],
                ..Context::default()
            },
            Some(&prior),
        )
        .unwrap();
        assert_eq!(rust, native);
    }
}
