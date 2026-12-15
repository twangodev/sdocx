use crate::render::{
    DefaultPenOutputScale as Pen, FountainV16OutputScaleProfile, FountainV17OutputScaleProfile,
    FountainV17RainbowRenderProfile, InkPenRenderProfile, Marker3OutputScale as Marker,
    RenderOptions, SimpleBrushRenderProfile,
};
use serde::Deserialize;
use serde_json::{Value, json};

fn assert_round_trip(options: RenderOptions) -> Value {
    let encoded = serde_json::to_value(&options).unwrap();
    assert_eq!(RenderOptions::deserialize(&encoded).unwrap(), options);
    encoded
}

#[test]
fn legacy_options_with_only_a_color_mode_leave_profiles_disabled() {
    let legacy: RenderOptions = serde_json::from_str(r#"{"color_mode":"Auto"}"#).unwrap();
    assert_eq!(legacy, RenderOptions::default());
}

#[test]
fn explicit_render_profiles_survive_a_json_round_trip() {
    assert_round_trip(RenderOptions {
        old_pencil_svg_profile: true,
        #[cfg(feature = "pdf")]
        old_pencil_pdf_profile: true,
        simplebrush_profile: Some(SimpleBrushRenderProfile::HostV25),
        simplebrush_two_pixels_per_page_unit: true,
        montblanc_two_pixels_per_page_unit: true,
        rotated_arc_sector_approximation: true,
        inkpen_profile: Some(InkPenRenderProfile {
            screen_width: 1920,
            screen_height: 1080,
        }),
        fountain_v17_rainbow_profile: Some(FountainV17RainbowRenderProfile {
            palette_argb: vec![0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
            period: 3,
            initial_offset: 0.125,
        }),
        fountain_v17_output_scale_profile: Some(FountainV17OutputScaleProfile {
            pixels_per_page_unit: 2.0,
        }),
        fountain_v16_output_scale_profile: Some(FountainV16OutputScaleProfile {
            pixels_per_page_unit: 0.5,
        }),
        ..RenderOptions::default()
    });
}

#[test]
fn default_pen_and_marker3_scales_use_named_values() {
    for (name, pen, marker) in [
        ("Half", Pen::Half, Marker::Half),
        ("One", Pen::One, Marker::One),
        ("Two", Pen::Two, Marker::Two),
        ("Four", Pen::Four, Marker::Four),
        ("Eight", Pen::Eight, Marker::Eight),
    ] {
        let encoded = assert_round_trip(RenderOptions {
            defaultpen_output_scale: Some(pen),
            marker3_output_scale: Some(marker),
            ..RenderOptions::default()
        });
        assert_eq!(encoded["defaultpen_output_scale"], name);
        assert_eq!(encoded["marker3_output_scale"], name);
    }
}

#[test]
fn marker2_keeps_numeric_scales_even_when_rendering_will_fall_back() {
    for scale in [None, Some(2), Some(3)] {
        let encoded = assert_round_trip(RenderOptions {
            marker2_output_scale: scale,
            ..RenderOptions::default()
        });
        assert_eq!(encoded.get("marker2_output_scale"), Some(&json!(scale)));
    }
}
