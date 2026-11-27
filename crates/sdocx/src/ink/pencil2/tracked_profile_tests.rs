// Bounded native host-profile controls; these do not establish general saved-page parity.
use super::device_raster::{self, Context};
use super::mixed_rgb_tests::{control_records, error, page_context_receipt};
use sha2::{Digest, Sha256};

#[test]
fn repeated_native_record_retains_rgb_independent_of_final_alpha() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/pencil2-v14-rgb-recurrence-native.json"
    ))
    .unwrap();
    let results = fixture["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(fixture["repetitions"], 84);
    for result in results {
        let outcomes = result["outcomes"].as_array().unwrap();
        assert_eq!(outcomes.len(), 3);
        for outcome in outcomes {
            let source = std::array::from_fn(|i| outcome["single"][i].as_u64().unwrap() as u8);
            let native: [u8; 4] =
                std::array::from_fn(|i| outcome["native_84"][i].as_u64().unwrap() as u8);
            let mut destination = [0; 4];
            for _ in 0..84 {
                device_raster::over(&mut destination, source);
            }
            assert_eq!(destination, native);
        }
    }
    let mut destination = [0; 4];
    for _ in 0..84 {
        device_raster::over(&mut destination, [2, 4, 6, 10]);
    }
    assert_eq!(destination, [39, 90, 141, 243]);
    assert_ne!(&destination[..3], &[49, 97, 146]);
}

#[test]
fn page_coordinate_matrices_match_bounded_native_controls() {
    let receipt = page_context_receipt();
    assert_eq!(receipt.schema, "sdocx-pencil2-v14-page-context-native-v1");
    assert_eq!(receipt.frame, [192, 192]);
    assert_eq!(receipt.results.len(), 52);
    for name in ["colored", "mixed", "mixed_reversed", "inverse_half"] {
        let bytes: Vec<_> = control_records(name)
            .iter()
            .flatten()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            receipt.inputs[name],
            "{name}"
        );
    }
    for (id, target) in &receipt.results {
        let (name, rest) = id
            .split_once("_top_scale")
            .or_else(|| id.split_once("_bottom_scale"))
            .unwrap();
        let scale = rest.as_bytes()[0] - b'0';
        let context = Context {
            scale: f32::from(scale),
            y_up: id.contains("_bottom_scale"),
            ..Context::default()
        };
        let backdrop = vec![target.background; 192 * 192];
        let image =
            device_raster::render_with_backdrop(&control_records(name), context, Some(&backdrop))
                .unwrap();
        let errors = error(&image, &target.image());
        if id.contains("_top_scale2") && name != "inverse_half" {
            assert!(errors.2 <= 3 && errors.1 <= 12, "{id}: {errors:?}");
        } else {
            assert_eq!(errors, (0, 0, 0), "{id}");
        }
    }
}

#[test]
fn raster_preflight_rejects_invalid_channels_dimensions_and_work() {
    let records = control_records("mixed");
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
