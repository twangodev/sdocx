use super::native_geometry::NativeCodeGeometry;
use crate::BoundingBox;
fn bounds(rectangle: [f32; 4]) -> BoundingBox {
    let [x_min, y_min, x_max, y_max] = rectangle.map(f64::from);
    BoundingBox {
        x_min,
        y_min,
        x_max,
        y_max,
    }
}

fn bits(rectangle: BoundingBox) -> [u32; 4] {
    [
        rectangle.x_min,
        rectangle.y_min,
        rectangle.x_max,
        rectangle.y_max,
    ]
    .map(|value| (value as f32).to_bits())
}

#[test]
fn measured_code_frames_match_native_split_and_fractional_density_cases() {
    struct Case {
        source: [f32; 4],
        density: f32,
        split: [f32; 4],
        copy: [f32; 4],
        title: [f32; 4],
        body: [f32; 4],
        padding: [f32; 4],
        measured: [f32; 4],
        minimum: f32,
    }
    for case in [
        Case {
            source: [13.25, 91.5, 253.25, 291.5],
            density: 1.0,
            split: [0.0, 20.0, 240.0, 56.0],
            copy: [200.0, 32.0, 224.0, 56.0],
            title: [16.0, 32.0, 188.0, 56.0],
            body: [16.0, 64.0, 224.0, 64.0],
            padding: [0.0, -44.0, 240.0, -8.0],
            measured: [13.25, 91.5, 253.25, 219.25],
            minimum: 61.25,
        },
        Case {
            source: [0.0, 0.0, 241.25, 200.0],
            density: 1.375,
            split: [7.0, 20.125, 199.0, 56.5],
            copy: [186.25, 36.625, 219.25, 69.625],
            title: [22.0, 36.625, 169.75, 69.625],
            body: [22.0, 80.625, 219.25, 80.625],
            padding: [7.0, -60.5, 199.0, -24.125],
            measured: [0.0, 0.0, 241.25, 151.875],
            minimum: 77.75,
        },
        Case {
            source: [0.0, 0.0, 240.0, 200.0],
            density: 1.0,
            split: [300.0, 35.999996, 400.0, 55.999996],
            copy: [200.0, 47.999996, 224.0, 72.0],
            title: [16.0, 47.999996, 188.0, 72.0],
            body: [16.0, 80.0, 224.0, 80.0],
            padding: [300.0, -44.000004, 400.0, -24.000004],
            measured: [0.0, 0.0, 240.0, 143.75],
            minimum: 61.250004,
        },
        Case {
            source: [0.0, 0.0, 240.0, 200.0],
            density: 1.0,
            split: [300.0, 36.000004, 400.0, 56.000004],
            copy: [200.0, 12.0, 224.0, 36.0],
            title: [16.0, 12.0, 188.0, 36.0],
            body: [16.0, 44.0, 224.0, 44.0],
            padding: [300.0, -7.999996, 400.0, 12.000004],
            measured: [0.0, 0.0, 240.0, 107.75],
            minimum: 61.25,
        },
    ] {
        let split = bounds(case.split);
        let geometry =
            NativeCodeGeometry::new(bounds(case.source), case.density, Some(split)).unwrap();
        for (actual, expected) in [
            (geometry.copy, case.copy),
            (geometry.title, case.title),
            (geometry.body, case.body),
            (geometry.measured_bounds(43.75).unwrap(), case.measured),
        ] {
            assert_eq!(bits(actual), expected.map(f32::to_bits));
        }
        let padding = geometry.body_padding(&[split]).unwrap();
        assert_eq!(padding.len(), 1);
        assert_eq!(bits(padding[0]), case.padding.map(f32::to_bits));
        assert_eq!(
            geometry.minimum_first_page_height(17.25),
            Some(f64::from(case.minimum))
        );
    }
}
