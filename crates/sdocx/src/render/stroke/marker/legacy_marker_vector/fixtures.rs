use crate::{BoundingBox, Color, Point, Stroke, StrokeProperties, StrokeRendering, StrokeStyle};

pub(in crate::render::stroke::marker) const STRAIGHT: [[f32; 2]; 4] =
    [[10., 20.], [18., 20.], [26., 20.], [35., 20.]];
pub(in crate::render::stroke::marker) const BEND: [[f32; 2]; 4] =
    [[10., 20.], [10., 28.], [18., 28.], [18., 36.]];
pub(super) const VARIED_SCREEN: [[f32; 2]; 6] = [
    [50., 50.],
    [58., 56.],
    [65., 49.],
    [69., 58.],
    [78., 61.],
    [84., 53.],
];

macro_rules! native_frame_png {
    ($sample:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/native/render_pens/legacy-marker/",
            $sample,
            ".png"
        ))
        .as_slice()
    };
}
pub(in crate::render::stroke::marker) use native_frame_png;

pub(in crate::render::stroke::marker) fn marker_stroke(
    coordinates: &[[f32; 2]],
    tool: u16,
    size: f32,
    alpha: u8,
) -> Stroke {
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.Marker".into()),
            advanced_settings: None,
            tool_type_raw: tool,
            properties: StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: true,
                alpha_lock: false,
                binary_added: true,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: StrokeStyle {
                color_argb: Some(u32::from(alpha) << 24 | 0xffcb30),
                pen_size: Some(size),
                stroke_type_raw: Some(0),
                ..Default::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: coordinates
            .iter()
            .map(|&[x, y]| Point {
                x: x.into(),
                y: y.into(),
            })
            .collect(),
        pressures: vec![],
        timestamps: vec![],
        tilts: vec![],
        orientations: vec![],
        color: Some(Color {
            r: 255,
            g: 203,
            b: 48,
        }),
        pen_width: size,
    }
}
