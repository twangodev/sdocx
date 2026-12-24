use crate::ink::test_strokes::serialized_brush;

#[test]
fn independent_serialized_brushpen_native() {
    let stroke = serialized_brush(include_bytes!(
        "../../../tests/assets/brushpen-independent/payload.bin"
    ));
    let records = crate::sample_brushpen_glv10_host(&stroke, 1920, 1080).unwrap();
    let bytes: Vec<_> = records
        .iter()
        .flat_map(|r| r.iter().flat_map(|v| v.to_le_bytes()))
        .collect();
    assert_eq!(
        bytes,
        include_bytes!("../../../tests/assets/brushpen-independent/geometry.bin")
    );
}
#[test]
fn third_serialized_brushpen_native() {
    let stroke = serialized_brush(include_bytes!(
        "../../../tests/assets/brushpen-third/payload.bin"
    ));
    let point_bytes: Vec<u8> = stroke
        .points
        .iter()
        .flat_map(|p| {
            [(p.x as f32).to_le_bytes(), (p.y as f32).to_le_bytes()]
                .into_iter()
                .flatten()
        })
        .collect();
    assert_eq!(
        point_bytes,
        include_bytes!("../../../tests/assets/brushpen-third/GetPoint.bin")
    );
    for (actual, native) in [
        (
            &stroke.pressures,
            &include_bytes!("../../../tests/assets/brushpen-third/GetPressure.bin")[..],
        ),
        (
            &stroke.tilts,
            &include_bytes!("../../../tests/assets/brushpen-third/GetTilt.bin")[..],
        ),
        (
            &stroke.orientations,
            &include_bytes!("../../../tests/assets/brushpen-third/GetOrientation.bin")[..],
        ),
    ] {
        let bytes: Vec<u8> = actual
            .iter()
            .flat_map(|v| (*v as f32).to_le_bytes())
            .collect();
        assert_eq!(bytes, native);
    }
    let timestamps: Vec<u8> = stroke
        .timestamps
        .iter()
        .flat_map(|v| (*v as i32).to_le_bytes())
        .collect();
    assert_eq!(
        timestamps,
        include_bytes!("../../../tests/assets/brushpen-third/GetTimeStamp.bin")
    );
    let records = crate::sample_brushpen_glv10_host(&stroke, 1920, 1080).unwrap();
    let bytes: Vec<_> = records
        .iter()
        .flat_map(|r| r.iter().flat_map(|v| v.to_le_bytes()))
        .collect();
    assert_eq!(
        bytes,
        include_bytes!("../../../tests/assets/brushpen-third/geometry.bin")
    );
}
