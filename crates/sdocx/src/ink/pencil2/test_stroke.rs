use super::SampledRecord;
use crate::{BoundingBox, Color, Point, Stroke, StrokeProperties, StrokeRendering, StrokeStyle};

pub(super) fn stroke(size: f32, argb: u32) -> Stroke {
    let [_, r, g, b] = argb.to_be_bytes();
    Stroke {
        bbox: BoundingBox::default(),
        points: vec![
            Point { x: 0., y: 0. },
            Point { x: 10., y: 0. },
            Point { x: 20., y: 0. },
            Point { x: 30., y: 10. },
        ],
        pressures: vec![0.5; 4],
        tilts: vec![0.; 4],
        orientations: vec![0.; 4],
        timestamps: vec![10, 20, 30, 40],
        color: Some(Color { r, g, b }),
        pen_width: size,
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
                pen_size: Some(size),
                color_argb: Some(argb),
                size_level: Some(0),
                stroke_type_raw: Some(0),
                color_type_raw: Some(0),
                ..Default::default()
            },
        }),
    }
}

pub(super) fn record_bytes(records: &[SampledRecord]) -> Vec<u8> {
    records
        .iter()
        .flat_map(|record| record.lanes.into_iter().flat_map(f32::to_le_bytes))
        .collect()
}
