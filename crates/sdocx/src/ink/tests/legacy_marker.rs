use super::oblique_stroke;
use crate::ink::prepare_stroke;

#[test]
fn legacy_marker_fallback_uses_captured_argb_alpha_only_for_bounded_metadata() {
    let mut input = oblique_stroke();
    let rendering = input.rendering.as_mut().unwrap();
    rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Marker".into());
    rendering.tool_type_raw = 2;
    rendering.advanced_settings = None;
    rendering.properties.compressed = true;
    for alpha in [0_u32, 1, 64, 96, 128, 200, 255] {
        input.rendering.as_mut().unwrap().style.color_argb = Some((alpha << 24) | 0x00ff_cb30);
        assert_eq!(
            prepare_stroke(&input, false).opacity,
            f64::from(alpha) / 255.0
        );
    }
    input.rendering.as_mut().unwrap().style.color_argb = Some(0x80ff_cb30);
    input.rendering.as_mut().unwrap().advanced_settings = Some("unknown".into());
    assert_eq!(prepare_stroke(&input, false).opacity, 1.0);
    input.rendering.as_mut().unwrap().advanced_settings = None;
    input.rendering.as_mut().unwrap().tool_type_raw = 99;
    assert_eq!(prepare_stroke(&input, false).opacity, 1.0);
    input.rendering.as_mut().unwrap().tool_type_raw = 2;
    input.rendering.as_mut().unwrap().properties.eraser = true;
    assert_eq!(prepare_stroke(&input, false).opacity, 1.0);
    input.rendering = None;
    assert_eq!(prepare_stroke(&input, false).opacity, 1.0);
}

#[test]
fn legacy_marker_fallback_uses_quantized_size_and_ignores_pressure() {
    let mut input = oblique_stroke();
    let rendering = input.rendering.as_mut().unwrap();
    rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Marker".into());
    rendering.tool_type_raw = 2;
    rendering.advanced_settings = None;
    rendering.properties.compressed = true;
    input.pressures = vec![0.1, 0.5, 0.9];
    for (size, expected) in [(2.0, 2.0), (2.5, 2.0), (12.75, 12.0), (900.0, 800.0)] {
        input.rendering.as_mut().unwrap().style.pen_size = Some(size);
        let prepared = prepare_stroke(&input, false);
        assert_eq!(prepared.width, expected);
        assert!(prepared.segment_widths.is_none());
    }
    for size in [1.75, f32::NAN] {
        input.rendering.as_mut().unwrap().style.pen_size = Some(size);
        assert!(prepare_stroke(&input, false).segment_widths.is_some());
    }
    input.rendering.as_mut().unwrap().style.pen_size = Some(12.75);
    input.rendering.as_mut().unwrap().style.color_argb = None;
    let defaulted = prepare_stroke(&input, false);
    assert_eq!(defaulted.opacity, 1.0);
    assert_eq!(defaulted.width, 12.0);
    assert!(defaulted.segment_widths.is_none());
    assert_eq!(defaulted.color, "#000000");
    input.color = Some(crate::Color {
        r: 12,
        g: 34,
        b: 56,
    });
    assert_eq!(prepare_stroke(&input, false).color, "#0c2238");
    input.color = None;
    input.rendering.as_mut().unwrap().advanced_settings = Some("unknown".into());
    assert!(prepare_stroke(&input, false).segment_widths.is_some());
    input.rendering.as_mut().unwrap().advanced_settings = None;
    input.rendering.as_mut().unwrap().pen_name = Some("unrecognized".into());
    assert!(prepare_stroke(&input, false).segment_widths.is_some());
}
