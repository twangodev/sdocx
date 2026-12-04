use super::drawing_controls::{
    bottom_up_channel_differences, decode_bottom_up_rgba, pressure_ramp_stroke,
};
use super::prepare_stroke;
use crate::{InkRasterCanvas, InkRasterContext, InkRasterInverseScale, InkRasterOrigin};

fn compare(
    translation: [f32; 2],
    offset: [f32; 2],
    frame: &[u8],
    origin: InkRasterOrigin,
    scale: u32,
) {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "test_assets/drawing/public-replay/drawing-native-target-translated-receipt.json"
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
        fixture["streams"]["draw_object_stroke"]["data_hex"]
            .as_str()
            .unwrap(),
        "geometry stream"
    );
    let mut legacy = InkRasterCanvas::new(
        InkRasterContext {
            width: 192,
            height: 192,
            pixels_per_unit: scale,
            origin,
        },
        [0; 4],
    )
    .unwrap();
    legacy
        .paint_pencil2_translated(&s, InkRasterInverseScale::One, translation)
        .unwrap();
    let mut zero = InkRasterCanvas::new(
        InkRasterContext {
            width: 192,
            height: 192,
            pixels_per_unit: scale,
            origin,
        },
        [0; 4],
    )
    .unwrap();
    zero.paint_pencil2_with_grain_offset(&s, InkRasterInverseScale::One, translation, [0., 0.])
        .unwrap();
    assert_eq!(legacy.pixels(), zero.pixels());
    let mut c = InkRasterCanvas::new(
        InkRasterContext {
            width: 192,
            height: 192,
            pixels_per_unit: scale,
            origin,
        },
        [0; 4],
    )
    .unwrap();
    c.paint_pencil2_with_grain_offset(&s, InkRasterInverseScale::One, translation, offset)
        .unwrap();
    let raw = decode_bottom_up_rgba(frame);
    let (diff, max, sum) = bottom_up_channel_differences(c.pixels(), &raw);
    assert!(
        diff <= usize::from(origin == InkRasterOrigin::TopLeft && scale == 1) && max <= 1,
        "{origin:?} scale {scale}: diff={diff} max={max} sum={sum}"
    );
    println!(
        "stream={} records; rgba channel differences={diff}, max={max}, sum={sum}",
        records.len()
    );
}

#[test]
fn drawing_public_comparison() {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};

    let identity: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/pencil2-offset-lifecycle-native.json"
    ))
    .unwrap();
    let receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../tools/pencil2-public-replay/drawing-native-target-receipt.json"
    ))
    .unwrap();
    let frame = base64::engine::general_purpose::STANDARD
        .decode(
            identity["drawing_identity_frame_zlib_base64"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
    let raw = decode_bottom_up_rgba(&frame);
    assert_eq!(raw.len(), 192 * 192 * 4);
    assert_eq!(
        format!("{:x}", Sha256::digest(&raw)),
        receipt["target"]["readback_sha256"]
    );
    compare([0., 0.], [0., 0.], &frame, InkRasterOrigin::BottomLeft, 1);
    compare(
        [32., 32.],
        [f32::from_bits(32f32.to_bits() + 1); 2],
        include_bytes!(
            "test_assets/drawing/public-replay/drawing-native-target-translated.rgba.zlib"
        ),
        InkRasterOrigin::BottomLeft,
        1,
    );
    compare(
        [6., 9.],
        [6., 9.],
        include_bytes!("test_assets/drawing/origin-offset/bottom-1.zlib"),
        InkRasterOrigin::BottomLeft,
        1,
    );
}

#[test]
fn drawing_origin_offset_comparison() {
    for (origin, scale, offset, frame) in [
        (
            InkRasterOrigin::BottomLeft,
            1,
            [6., 9.],
            &include_bytes!("test_assets/drawing/origin-offset/bottom-1.zlib")[..],
        ),
        (
            InkRasterOrigin::TopLeft,
            1,
            [6., 151.],
            &include_bytes!("test_assets/drawing/origin-offset/top-1.zlib")[..],
        ),
        (
            InkRasterOrigin::BottomLeft,
            2,
            [6., 9.],
            &include_bytes!("test_assets/drawing/origin-offset/bottom-2.zlib")[..],
        ),
        (
            InkRasterOrigin::TopLeft,
            2,
            [6., 151.],
            &include_bytes!("test_assets/drawing/origin-offset/top-2.zlib")[..],
        ),
    ] {
        compare(
            [
                6.,
                if origin == InkRasterOrigin::TopLeft {
                    -41.
                } else {
                    9.
                },
            ],
            offset,
            frame,
            origin,
            scale,
        );
    }
}
