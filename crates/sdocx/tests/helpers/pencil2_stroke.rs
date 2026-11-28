use sdocx::{
    BoundingBox, Color, InkRasterContext, InkRasterOrigin, Point, Stroke, StrokeRendering,
    StrokeStyle,
};
use serde_json::json;

pub(super) fn stroke(case_id: &str, argb: u32) -> Stroke {
    let flat = [0.5; 4];
    let pressure_ramp = [0.25, 0.5, 0.75, 1.0];
    let angle_ramp = [0.0, 0.25, 0.5, 0.75];
    let zero = [0.0; 4];
    let (size, pressures, tilts, orientations) = match case_id {
        "channel_baseline" => (2.0, flat, zero, zero),
        "pressure_ramp" => (2.0, pressure_ramp, zero, zero),
        "v5_exact_combined" => (
            f32::from_bits(0x3e69_78d5),
            pressure_ramp,
            angle_ramp,
            angle_ramp,
        ),
        "tilt_all_079" => (2.0, flat, [0.79; 4], zero),
        "orientation_all_075" => (2.0, flat, zero, [0.75; 4]),
        "size_8" => (8.0, flat, zero, zero),
        _ => panic!("unknown Pencil2 stroke {case_id}"),
    };
    let mut style = StrokeStyle::default();
    style.color_argb = Some(argb);
    style.pen_size = Some(size);
    style.size_level = Some(0);
    style.stroke_type_raw = Some(0);
    style.color_type_raw = Some(0);
    let rendering: StrokeRendering = serde_json::from_value(json!({
        "metadata": null,
        "pen_name": "com.samsung.android.sdk.pen.pen.preload.Pencil2",
        "advanced_settings": "14;",
        "tool_type_raw": 2,
        "style": style,
        "properties": {
            "compressed": true,
            "stylus_channels": true,
            "replay_only": false,
            "eraser": false,
            "fixed_width": false,
            "millisecond_timestamps": false,
            "top_layer_pen": false,
            "alpha_lock": false,
            "binary_added": false,
            "generated": false,
            "fixed_opacity": false,
            "rainbow_effect": false,
            "straighten": false,
            "reveal_mode": false,
        },
    }))
    .unwrap();
    Stroke {
        bbox: BoundingBox::default(),
        points: [(0.0, 0.0), (10.0, 0.0), (20.0, 0.0), (30.0, 10.0)]
            .map(|(x, y)| Point { x, y })
            .into(),
        pressures: pressures.into(),
        tilts: tilts.into(),
        orientations: orientations.into(),
        timestamps: vec![10, 20, 30, 40],
        rendering: Some(rendering),
        color: Some(Color {
            r: (argb >> 16) as u8,
            g: (argb >> 8) as u8,
            b: argb as u8,
        }),
        pen_width: size,
    }
}

pub(super) fn canvas_context(origin: InkRasterOrigin, pixels_per_unit: u32) -> InkRasterContext {
    InkRasterContext {
        width: 192,
        height: 192,
        pixels_per_unit,
        origin,
    }
}
