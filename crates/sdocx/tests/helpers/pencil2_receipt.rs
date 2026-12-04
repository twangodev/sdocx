use sdocx::{
    BoundingBox, Color, InkRasterContext, InkRasterOrigin, Point, Stroke, StrokeRendering,
    StrokeStyle,
};
use serde_json::{Value, json};

pub(super) fn stroke_from_receipt(case_id: &str, argb: u32) -> Stroke {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../conformance/pencil2-v14-native.json"
    ))
    .unwrap();
    let input = &fixture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == case_id)
        .unwrap()["input"];
    let hex = input["object_stroke_size_f32_bits"].as_str().unwrap();
    let size = f32::from_le_bytes(std::array::from_fn(|i| {
        u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()
    }));
    let mut style = serde_json::to_value(StrokeStyle::default()).unwrap();
    for (key, value) in [
        ("color_argb", json!(argb)),
        ("pen_size", json!(size)),
        ("size_level", json!(0)),
        ("stroke_type_raw", json!(0)),
        ("color_type_raw", json!(0)),
    ] {
        style[key] = value;
    }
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
    let channel = |name: &str| {
        input[name]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect()
    };
    Stroke {
        bbox: BoundingBox::default(),
        points: input["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| Point {
                x: p[0].as_f64().unwrap(),
                y: p[1].as_f64().unwrap(),
            })
            .collect(),
        pressures: channel("pressure"),
        tilts: channel("tilt"),
        orientations: channel("orientation"),
        timestamps: input["timestamps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect(),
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
