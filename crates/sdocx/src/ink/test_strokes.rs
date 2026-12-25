//! Small saved strokes shared by the ink, renderer and PDF regression tests.

use crate::{
    BoundingBox, Color, ObjectMetadata, Point, Stroke, StrokeProperties, StrokeRendering,
    StrokeStyle,
};

pub(crate) fn object_metadata(bbox: BoundingBox) -> ObjectMetadata {
    ObjectMetadata {
        format_version: 0,
        uuid: "stroke".to_owned(),
        modified_time_raw: 0,
        bbox,
        replay_timestamp_raw: 0,
        resize_mode_raw: 0,
        rotatable: false,
        selectable: true,
        movable: true,
        visible: true,
        replayable: true,
        out_of_canvas_enabled: false,
        template: false,
        flip_enabled: false,
        float_drawn_rect: false,
        locked: false,
        removable: true,
        rotation_degrees: None,
        property_mask: Vec::new(),
        field_mask: Vec::new(),
        fixed_trailing_data: Vec::new(),
        flexible_trailing_data: Vec::new(),
    }
}

pub(crate) fn shape_metadata(bbox: BoundingBox) -> Box<ObjectMetadata> {
    integer_extra(bbox, "extra_key_stroke_shape\0", 1)
}

pub(crate) fn integer_extra(bbox: BoundingBox, key: &str, value: i32) -> Box<ObjectMetadata> {
    let mut base = object_metadata(bbox);
    base.field_mask = vec![1 << 5];
    let bundle = &mut base.flexible_trailing_data;
    bundle.push(1 << 1);
    bundle.extend(1_u16.to_le_bytes());
    bundle.extend(u16::try_from(key.len()).unwrap().to_le_bytes());
    bundle.extend(key.as_bytes());
    bundle.extend(value.to_le_bytes());
    Box::new(base)
}

pub(crate) fn inkpen2_color_stroke(argb: u32, color_override: Option<Color>) -> Stroke {
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.InkPen2".into()),
            advanced_settings: Some("9;".into()),
            tool_type_raw: 2,
            properties: StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: true,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: true,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: StrokeStyle {
                color_argb: Some(argb),
                pen_size: Some(4.0),
                initial_tolerance: Some(0.0),
                line_type_raw: Some(0),
                stroke_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: vec![Point { x: 0.0, y: 0.0 }, Point { x: 8.0, y: 0.0 }],
        pressures: vec![0.25, 0.5],
        timestamps: vec![100, 110],
        tilts: vec![0.0, 0.0],
        orientations: vec![0.0, 0.0],
        color: color_override,
        pen_width: 4.0,
    }
}

pub(crate) fn saved_pen(line: u16) -> Stroke {
    let mut stroke = inkpen2_color_stroke(0xff00_0000, None);
    let saved = stroke.rendering.as_mut().unwrap();
    saved.metadata = Some(Box::new(object_metadata(stroke.bbox)));
    saved.properties.millisecond_timestamps = true;
    saved.properties.fixed_width = line != 0;
    saved.style.initial_tolerance = Some(0.33);
    saved.style.particle_density = Some(1);
    saved.style.fixed_width = saved.style.pen_size;
    saved.style.line_type_raw = Some(line);
    saved.style.color_argb = None;
    stroke.points = vec![Point { x: 10.0, y: 20.0 }, Point { x: 90.0, y: 20.0 }];
    stroke.pressures = vec![0.05, 0.9];
    stroke
}

pub(crate) fn stylus_sweep(mut stroke: Stroke, level: i32) -> Stroke {
    stroke.rendering.as_mut().unwrap().style.size_level = Some(level);
    stroke.points = (0..=16)
        .map(|i| Point {
            x: 10. + f64::from(i) * 5.,
            y: 20.,
        })
        .collect();
    stroke.timestamps = (0..=16).map(|i| 4 * i).collect();
    stroke.pressures = vec![0.25; 17];
    stroke.tilts = vec![0.5; 17];
    stroke.orientations = vec![0.; 17];
    stroke
}

pub(crate) fn serialized_brush(payload: &[u8]) -> Stroke {
    let mut stroke = crate::decode::decode_stroke(payload, &crate::ParseLimits::default()).unwrap();
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.BrushPen".into());
    rendering.advanced_settings = Some("10;".into());
    stroke
}

pub(crate) const BRUSH_PAYLOAD: &[u8] =
    include_bytes!("../../tests/fixtures/native/ink_brush/brushpen-v10.bin");

pub(crate) const BRUSH_FRAME_ZLIB: &[u8] =
    include_bytes!("../../tests/fixtures/native/ink_brush/brushpen-v10-frame.rgba.zlib");

pub(crate) fn saved_brush() -> Stroke {
    let mut stroke = serialized_brush(BRUSH_PAYLOAD);
    let saved = stroke.rendering.as_mut().unwrap();
    saved.properties.compressed = true;
    saved.style = StrokeStyle {
        pen_size: Some(20.066_402),
        fixed_width: Some(20.066_402),
        initial_tolerance: Some(0.647_529_66),
        particle_density: Some(1),
        ..StrokeStyle::default()
    };
    stroke.pen_width = saved.style.pen_size.unwrap();
    stroke.color = None;
    stroke.points = [10., 30., 30., 30.25, 50., 50.]
        .map(|x| Point { x, y: 12. })
        .into();
    stroke.timestamps = vec![0, 8, 14, 16, 23, 30];
    stroke.pressures = vec![0.15; 6];
    stroke.tilts = vec![0.6; 6];
    stroke.orientations = vec![-1.6; 6];
    stroke
}
