use std::io::Read;

use crate::{BoundingBox, Color, Point, Stroke, StrokeProperties, StrokeRendering, StrokeStyle};

/// Four-sample Pencil2 v14 input from the Drawing native controls.
pub(super) fn pressure_ramp_stroke() -> Stroke {
    Stroke {
        bbox: BoundingBox::default(),
        points: vec![
            Point { x: 0., y: 0. },
            Point { x: 10., y: 0. },
            Point { x: 20., y: 0. },
            Point { x: 30., y: 10. },
        ],
        pressures: vec![0.25, 0.5, 0.75, 1.],
        tilts: vec![0.4; 4],
        orientations: vec![0.; 4],
        timestamps: vec![10, 20, 30, 40],
        color: Some(Color {
            r: 0x33,
            g: 0x66,
            b: 0x99,
        }),
        pen_width: 2.,
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.Pencil2".into()),
            advanced_settings: Some("14;".into()),
            tool_type_raw: 2,
            properties: StrokeProperties {
                compressed: true,
                stylus_channels: true,
                replay_only: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: false,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: StrokeStyle {
                pen_size: Some(2.),
                color_argb: Some(0x80336699),
                size_level: Some(0),
                stroke_type_raw: Some(0),
                color_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
    }
}

pub(super) fn decode_bottom_up_rgba(compressed: &[u8]) -> Vec<u8> {
    let mut rgba = Vec::new();
    flate2::read::ZlibDecoder::new(compressed)
        .read_to_end(&mut rgba)
        .unwrap();
    rgba
}

/// Count, maximum, and sum of absolute channel deltas for 192 × 192 Drawing frames.
pub(super) fn bottom_up_channel_differences(
    top_down_pixels: &[[u8; 4]],
    bottom_up_rgba: &[u8],
) -> (usize, u8, u64) {
    const FRAME_SIDE: usize = 192;
    let mut different_channels = 0;
    let mut maximum = 0;
    let mut sum = 0;
    for (index, actual) in top_down_pixels.iter().enumerate() {
        let x = index % FRAME_SIDE;
        let y = index / FRAME_SIDE;
        let native_offset = ((FRAME_SIDE - 1 - y) * FRAME_SIDE + x) * 4;
        let native = &bottom_up_rgba[native_offset..][..4];
        for (&actual, &native) in actual.iter().zip(native) {
            let delta = actual.abs_diff(native);
            if delta != 0 {
                different_channels += 1;
                maximum = maximum.max(delta);
                sum += u64::from(delta);
            }
        }
    }
    (different_channels, maximum, sum)
}
