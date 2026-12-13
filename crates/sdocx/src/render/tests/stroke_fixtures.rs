#[cfg(feature = "serde")]
use crate::render;
use crate::{BoundingBox, Color, Point, Stroke, StrokeProperties, StrokeRendering, StrokeStyle};

pub(in crate::render) fn marker(top_layer: bool, x: f64) -> Stroke {
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.Marker2".into()),
            advanced_settings: Some("2;".into()),
            tool_type_raw: 2,
            properties: StrokeProperties {
                compressed: false,
                replay_only: false,
                stylus_channels: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: top_layer,
                alpha_lock: false,
                binary_added: true,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: StrokeStyle {
                color_argb: Some(0x80ff_ee00),
                pen_size: Some(8.),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        // Saved Drawing requires two source events even for a stationary tap.
        points: vec![Point { x, y: 20. }; 2],
        pressures: vec![0.4; 2],
        timestamps: vec![],
        tilts: vec![],
        orientations: vec![],
        color: Some(Color {
            r: 255,
            g: 238,
            b: 0,
        }),
        pen_width: 8.,
    }
}

pub(in crate::render) fn oblique_saved_stroke(selected_v1: bool) -> Stroke {
    let (points, pressures, timestamps, pen_size) = if selected_v1 {
        (
            vec![(10.0, 20.0), (18.0, 25.0), (26.0, 20.0)],
            vec![0.5; 3],
            vec![0, 8, 16],
            4.0,
        )
    } else {
        (
            vec![(0.0, 0.0), (5.0, 0.0)],
            vec![0.5, 0.75],
            vec![100, 110],
            1.0,
        )
    };
    let argb = 0x8011_2233;
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.ObliquePen".into()),
            advanced_settings: (!selected_v1).then(|| "4;".into()),
            tool_type_raw: 0,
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
                pen_size: Some(pen_size),
                stroke_type_raw: Some(0),
                color_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: points.into_iter().map(|(x, y)| Point { x, y }).collect(),
        pressures,
        timestamps,
        tilts: Vec::new(),
        orientations: Vec::new(),
        color: Some(Color {
            r: 0x11,
            g: 0x22,
            b: 0x33,
        }),
        pen_width: pen_size,
    }
}

pub(in crate::render) fn inkpen_v1_stroke() -> Stroke {
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into()),
            advanced_settings: None,
            tool_type_raw: 1,
            properties: StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: false,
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
                color_argb: Some(0x8033_6699),
                pen_size: Some(10.0),
                stroke_type_raw: Some(0),
                color_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: vec![
            Point { x: 0.0, y: 0.0 },
            Point { x: 10.0, y: 0.0 },
            Point { x: 20.0, y: 0.0 },
            Point { x: 30.0, y: 10.0 },
        ],
        pressures: vec![0.25, 0.5, 0.75, 1.0],
        timestamps: vec![10, 20, 30, 40],
        tilts: vec![0.0; 4],
        orientations: vec![0.0; 4],
        color: None,
        pen_width: 10.0,
    }
}

pub(in crate::render) fn inkpen2_color_stroke(argb: u32, color_override: Option<Color>) -> Stroke {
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

#[cfg(feature = "serde")]
pub(in crate::render) fn fountain_color_stroke(advanced_setting: &str) -> Stroke {
    let mut stroke = render::stroke::fountain::test_stroke();
    stroke.points = vec![
        Point { x: 10., y: 10. },
        Point { x: 30., y: 20. },
        Point { x: 40., y: 40. },
    ];
    stroke.pressures = vec![0.2, 0.7, 0.4];
    stroke.timestamps = vec![0, 10, 20];
    stroke.tilts = vec![0.4, 0.6, 0.5];
    stroke.color = None;
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.advanced_settings = Some(advanced_setting.into());
    rendering.style.color_argb = None;
    rendering.style.color_type_raw = Some(0);
    rendering.style.pen_size = Some(2.5);
    rendering.style.initial_tolerance = (advanced_setting == "14;").then_some(0.0);
    stroke.pen_width = 2.5;
    stroke
}
