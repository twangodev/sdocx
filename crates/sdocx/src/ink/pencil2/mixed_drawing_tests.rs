use super::drawing_controls::{
    bottom_up_channel_differences, decode_bottom_up_rgba, pressure_ramp_stroke,
};
use super::offset_candidate;
use super::prepare_stroke;
use crate::{InkRasterCanvas, InkRasterContext, InkRasterInverseScale, InkRasterOrigin};

fn compare() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "test_assets/drawing/mixed-drawing/receipt.json"
    ))
    .unwrap();
    let s = pressure_ramp_stroke();
    let records = prepare_stroke(&s, 1.).unwrap();
    let actual: String = records
        .iter()
        .flat_map(|r| r.lanes.iter().flat_map(|f| f.to_le_bytes()))
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        actual,
        fixture["geometry_data_hex"].as_str().unwrap(),
        "geometry stream"
    );
    let mut c = InkRasterCanvas::new(
        InkRasterContext {
            width: 192,
            height: 192,
            pixels_per_unit: 1,
            origin: InkRasterOrigin::BottomLeft,
        },
        [64, 128, 191, 255],
    )
    .unwrap();
    let projection = [
        0x3c2aaaab, 0, 0, 0, 0, 0x3c2aaaab, 0, 0, 0, 0, 0xb8000100, 0, 0xbf800000, 0xbf800000,
        0x80000000, 0x3f800000,
    ]
    .map(f32::from_bits);
    let mut grain = offset_candidate::Pencil2V14HostGrainState::default();
    for (translation, offset, frame) in [
        (
            [6., 9.],
            [6., 9.],
            include_bytes!("test_assets/drawing/independent-drawing/first.zlib").as_slice(),
        ),
        (
            [12., 12.],
            [6., 9.],
            include_bytes!("test_assets/drawing/mixed-drawing/second.zlib").as_slice(),
        ),
    ] {
        let mut matrix = [0.; 16];
        for i in 0..4 {
            matrix[5 * i] = 1.;
        }
        matrix[12] = translation[0];
        matrix[13] = translation[1];
        if translation == [6., 9.] {
            grain.set_start_point([s.points[0].x as f32, s.points[0].y as f32]);
        }
        let computed = grain.draw(projection, matrix, [192, 192]).unwrap();
        assert_eq!(computed.map(f32::to_bits), offset.map(f32::to_bits));
        c.paint_pencil2_with_grain_offset(&s, InkRasterInverseScale::One, translation, computed)
            .unwrap();
        let raw = decode_bottom_up_rgba(frame);
        let (diff, max, sum) = bottom_up_channel_differences(c.pixels(), &raw);
        assert_eq!(diff, 0, "translation {translation:?}: max={max}, sum={sum}");
    }
}

#[test]
fn mixed_native() {
    compare();
}
