use super::device_raster::{self, Context};
use super::frame_tests::native_pixels;
use super::mixed_rgb_tests::mixed_records;

#[test]
fn repeated_stamp_alpha_and_rgb_match_native_rounding() {
    for (source, native) in [
        ([0, 0, 1, 1], [0, 0, 84, 84]),
        ([0, 1, 1, 2], [0, 64, 64, 116]),
        ([2, 4, 6, 10], [39, 90, 141, 243]),
        ([1, 0, 0, 1], [84, 0, 0, 84]),
        ([2, 0, 1, 2], [116, 0, 64, 116]),
        ([9, 1, 3, 10], [217, 13, 64, 243]),
    ] {
        let mut actual = [0; 4];
        for _ in 0..84 {
            actual = crate::ink::host_rgba8::over(actual, source);
        }
        assert_eq!(actual, native);
    }
}

#[test]
fn top_origin_scale_two_matches_native_within_known_pixel_error() {
    let native = native_pixels(include_bytes!(
        "../../../tests/fixtures/native/ink_pencils/mixed-top-scale2.rgba.zlib"
    ));
    let actual = device_raster::render(
        &mixed_records(),
        Context {
            scale: 2.,
            y_up: false,
            ..Context::default()
        },
    )
    .unwrap();
    let permitted = [(11, 190), (23, 190), (9, 187), (21, 187)];
    let mut error_sum = 0usize;
    for (i, (a, b)) in actual.iter().zip(&native).enumerate() {
        if a != b {
            let coord = (i % 192, 191 - i / 192);
            assert!(
                permitted.contains(&coord),
                "unexpected difference at {coord:?}"
            );
            for (&x, &y) in a.iter().zip(b) {
                let d = x.abs_diff(y);
                assert!(d <= 3);
                error_sum += usize::from(d);
            }
        }
    }
    assert!(error_sum <= 12);
}

#[test]
fn raster_preflight_rejects_invalid_channels_dimensions_and_work() {
    let records = mixed_records();
    for frame in [
        [0, 192],
        [192, 0],
        [u32::MAX, u32::MAX],
        [8193, 1],
        [4096, 4096],
    ] {
        assert!(
            device_raster::render(
                &records,
                Context {
                    frame,
                    ..Context::default()
                }
            )
            .is_none()
        );
    }
    for scale in [f32::NAN, f32::INFINITY, 0., -1.] {
        assert!(
            device_raster::render(
                &records,
                Context {
                    scale,
                    ..Context::default()
                }
            )
            .is_none()
        );
    }
    assert!(
        device_raster::render(
            &records,
            Context {
                translation: [f32::NAN, 0.],
                ..Context::default()
            }
        )
        .is_none()
    );
    for lane in 0..14 {
        let mut invalid = records.clone();
        invalid[83][lane] = f32::NAN;
        assert!(device_raster::render(&invalid, Context::default()).is_none());
    }
    let mut large = records[40];
    large[0] = 96.;
    large[1] = 96.;
    large[2] = 100.;
    large[3] = 100.;
    assert!(device_raster::render(&vec![large; 456], Context::default()).is_none());
    assert!(device_raster::render(&vec![records[40]; 16_385], Context::default()).is_none());
    assert!(
        device_raster::render_with_backdrop(&records, Context::default(), Some(&[[255; 4]; 10]))
            .is_none()
    );
    let invisible = Context {
        translation: [-1000., -1000.],
        ..Context::default()
    };
    assert!(
        device_raster::render(&records, invisible)
            .unwrap()
            .iter()
            .all(|p| *p == [0; 4])
    );
}
