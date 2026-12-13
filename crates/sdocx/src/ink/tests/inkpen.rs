use super::{defaultpen_stroke, disk_stream_sha256, stroke};
use crate::ink::{
    InkSupport, inkpen, prepare_inkpen_v1_for_page, prepare_inkpen_v4_for_page, prepare_stroke,
    saved_inkpen_argb,
};
use crate::{BoundingBox, Stroke, stroke_paint};

#[test]
fn inkpen_source_alpha_preserves_approximate_geometry() {
    for setting in [None, Some(""), Some("4;")] {
        for alpha in [0_u32, 128, 255] {
            let mut input = defaultpen_stroke();
            input.color = None;
            let rendering = input.rendering.as_mut().unwrap();
            rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into());
            rendering.advanced_settings = setting.map(str::to_owned);
            rendering.style.color_argb = Some((alpha << 24) | 0x0033_6699);
            let mut opaque = input.clone();
            opaque.rendering.as_mut().unwrap().style.color_argb = Some(0xff33_6699);
            let actual = prepare_stroke(&input, false);
            let geometry = prepare_stroke(&opaque, false);
            assert_eq!(actual.opacity, f64::from(alpha) / 255.0);
            assert_eq!(actual.color, "#336699");
            assert_eq!(actual.support, InkSupport::Approximate);
            assert_eq!(actual.points, geometry.points);
            assert_eq!(actual.segment_widths, geometry.segment_widths);
            assert_eq!(actual.bounds, geometry.bounds);
            assert!(actual.dot_radii.is_none());
        }
    }
}

#[test]
fn inkpen_v1_fixed_width_fallback_retains_saved_paint() {
    for alpha in [0_u32, 128, 255] {
        let mut input = defaultpen_stroke();
        input.color = None;
        let rendering = input.rendering.as_mut().unwrap();
        rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into());
        rendering.advanced_settings = None;
        rendering.properties.fixed_width = true;
        rendering.style.color_argb = Some((alpha << 24) | 0x0033_6699);
        let prepared = prepare_stroke(&input, false);
        assert_eq!(prepared.color, "#336699");
        assert_eq!(prepared.opacity, f64::from(alpha) / 255.0);
        assert_eq!(prepared.support, InkSupport::Approximate);
        input.color = Some(crate::Color {
            r: 0x11,
            g: 0x22,
            b: 0x33,
        });
        for dark in [false, true] {
            let mut expected = input.clone();
            expected.rendering = None;
            assert_eq!(
                prepare_stroke(&input, dark).color,
                stroke_paint(&expected, dark).color
            );
        }
    }
}

#[test]
fn inkpen_alpha_does_not_change_unverified_profiles_or_effects() {
    for unsupported in 0..14 {
        let mut input = defaultpen_stroke();
        let rendering = input.rendering.as_mut().unwrap();
        rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into());
        rendering.style.color_argb = Some(0x0033_6699);
        match unsupported {
            0 => rendering.advanced_settings = Some("9;".into()),
            1 => {
                rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.InkPen2".into())
            }
            2 => rendering.tool_type_raw = 5,
            3 => rendering.style.stroke_type_raw = Some(1),
            4 => rendering.style.color_type_raw = Some(1),
            5 => rendering.properties.replay_only = true,
            6 => rendering.properties.eraser = true,
            7 => {
                rendering.properties.fixed_width = true;
                rendering.advanced_settings = Some("4;".into());
            }
            8 => rendering.properties.top_layer_pen = true,
            9 => rendering.properties.alpha_lock = true,
            10 => rendering.properties.fixed_opacity = true,
            11 => rendering.properties.rainbow_effect = true,
            12 => rendering.properties.straighten = true,
            13 => rendering.properties.reveal_mode = true,
            _ => unreachable!(),
        }
        assert_eq!(
            prepare_stroke(&input, false).opacity,
            1.0,
            "case {unsupported}"
        );
        input.color = None;
        assert_eq!(
            prepare_stroke(&input, false).color,
            "#1a1a1a",
            "case {unsupported}"
        );
    }
}

#[test]
fn inkpen_saved_rgb_preserves_explicit_color_and_theme_mapping() {
    let saved_rgb = crate::Color {
        r: 0x33,
        g: 0x66,
        b: 0x99,
    };
    let override_rgb = crate::Color {
        r: 0x11,
        g: 0x22,
        b: 0x33,
    };
    for setting in [None, Some(""), Some("4;")] {
        let mut input = defaultpen_stroke();
        let rendering = input.rendering.as_mut().unwrap();
        rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into());
        rendering.advanced_settings = setting.map(str::to_owned);
        rendering.style.color_argb = Some(0x8033_6699);
        for explicit in [None, Some(override_rgb)] {
            input.color = explicit;
            let mut expected = input.clone();
            expected.rendering = None;
            expected.color = explicit.or(Some(saved_rgb));
            for dark in [false, true] {
                assert_eq!(
                    prepare_stroke(&input, dark).color,
                    stroke_paint(&expected, dark).color
                );
            }
        }
    }
}

fn inkpen_v1_stroke_for_default_color_test(setting: Option<&str>, argb: Option<u32>) -> Stroke {
    let mut input = stroke(&[(0., 0.), (10., 3.), (22., 8.), (35., 10.)]);
    input.rendering = Some(crate::StrokeRendering {
        metadata: None,
        pen_name: Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into()),
        advanced_settings: setting.map(str::to_owned),
        tool_type_raw: 1,
        properties: crate::StrokeProperties {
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
        style: crate::StrokeStyle {
            color_argb: argb,
            color_type_raw: Some(0),
            pen_size: Some(10.0),
            stroke_type_raw: Some(0),
            ..crate::StrokeStyle::default()
        },
    });
    input
}

#[test]
fn v4_page_preparation_requires_supported_context_and_effects() {
    for setting in [Some(""), Some("4;")] {
        let mut input = inkpen_v1_stroke_for_default_color_test(setting, Some(0x8033_6699));
        input.pressures = vec![0.5; input.points.len()];
        input.timestamps = vec![0, 10, 20, 30];
        let prepared = prepare_inkpen_v4_for_page(&input, 1920, 1080).unwrap();
        assert_eq!(prepared.argb, 0x8033_6699);
        assert!(!prepared.points.is_empty());
        for (width, height) in [(0, 1080), (1920, 0), (u32::MAX, 1080), (1920, u32::MAX)] {
            assert!(prepare_inkpen_v4_for_page(&input, width, height).is_none());
        }
        let mut missing_color = input.clone();
        missing_color.rendering.as_mut().unwrap().style.color_argb = None;
        assert!(prepare_inkpen_v4_for_page(&missing_color, 1920, 1080).is_none());
        let mut effect = input.clone();
        effect.rendering.as_mut().unwrap().properties.fixed_width = true;
        assert!(prepare_inkpen_v4_for_page(&effect, 1920, 1080).is_none());
        let mut single = input.clone();
        single.points.truncate(1);
        assert!(prepare_inkpen_v4_for_page(&single, 1920, 1080).is_none());
    }
    for setting in [
        None,
        Some("1;"),
        Some("4;extra"),
        Some("18;0;101;"),
        Some("18;0;100;extra"),
    ] {
        let input = inkpen_v1_stroke_for_default_color_test(setting, Some(0xff00_0000));
        assert!(prepare_inkpen_v4_for_page(&input, 1920, 1080).is_none());
    }
}

#[test]
fn v4_bounded_preparation_rejects_before_exceeding_budget() {
    let mut input = inkpen_v1_stroke_for_default_color_test(Some("4;"), Some(0xff00_0000));
    input.pressures = vec![0.5; input.points.len()];
    input.timestamps = vec![0, 10, 20, 30];
    let context = || inkpen::RuntimeContext {
        curve_enabled: true,
        screen_width: 1920,
        screen_height: 1080,
    };
    let full = inkpen::prepare_bounded(&input, context(), 65_536).unwrap();
    let count = full.points.len();
    assert!(count > 0);
    assert!(inkpen::prepare_bounded(&input, context(), count - 1).is_none());
    assert!(inkpen::prepare_bounded(&input, context(), 0).is_none());
}

#[test]
fn serialized_v4_setting_retains_saved_fallback_color() {
    let colored = inkpen_v1_stroke_for_default_color_test(Some("18;0;100;"), Some(0x8033_6699));
    assert_eq!(saved_inkpen_argb(&colored), Some(0x8033_6699));
    let missing = inkpen_v1_stroke_for_default_color_test(Some("18;0;100;"), None);
    assert_eq!(saved_inkpen_argb(&missing), Some(0xff00_0000));
}

#[test]
fn missing_argb_defaults_only_for_null_advanced_inkpen_v1() {
    let v1 = inkpen_v1_stroke_for_default_color_test(None, None);
    assert_eq!(saved_inkpen_argb(&v1), Some(0xff00_0000));

    for setting in [Some(""), Some("4;")] {
        let other = inkpen_v1_stroke_for_default_color_test(setting, None);
        assert_eq!(saved_inkpen_argb(&other), None, "setting {setting:?}");
        assert!(
            prepare_inkpen_v1_for_page(&other).is_none(),
            "setting {setting:?}"
        );
    }

    let explicit = inkpen_v1_stroke_for_default_color_test(None, Some(0x8033_6699));
    assert_eq!(saved_inkpen_argb(&explicit), Some(0x8033_6699));

    let mutations: [fn(&mut Stroke); 6] = [
        |stroke: &mut Stroke| stroke.rendering.as_mut().unwrap().properties.replay_only = true,
        |stroke: &mut Stroke| stroke.rendering.as_mut().unwrap().properties.eraser = true,
        |stroke: &mut Stroke| stroke.rendering.as_mut().unwrap().properties.top_layer_pen = true,
        |stroke: &mut Stroke| stroke.rendering.as_mut().unwrap().tool_type_raw = 5,
        |stroke: &mut Stroke| stroke.rendering.as_mut().unwrap().style.stroke_type_raw = Some(1),
        |stroke: &mut Stroke| stroke.rendering.as_mut().unwrap().style.color_type_raw = Some(1),
    ];
    for mutate in mutations {
        let mut unsupported = v1.clone();
        mutate(&mut unsupported);
        assert_eq!(saved_inkpen_argb(&unsupported), None);
    }
}

#[test]
fn serialized_inkpen_missing_argb_preparers_match_native_drawing() {
    let doc = crate::parse_bytes(include_bytes!(
        "../../../tests/fixtures/native/ink_misc/inkpen-stroke.sdocx"
    ))
    .unwrap();
    let mut input = doc.pages[0].strokes().next().unwrap().clone();
    let rendering = input.rendering.as_mut().unwrap();
    rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into());
    assert_eq!(rendering.style.color_argb, None);
    let prepared = prepare_inkpen_v1_for_page(&input).unwrap();
    assert_eq!(prepared.argb, 0xff00_0000);
    assert_eq!(prepared.terminal, 64..68);
    assert_eq!(
        disk_stream_sha256(&prepared.points, &prepared.radii),
        "89ec7813be3240ec2057158ff775dc3432e6326eb68967bd12c881daa07a2029"
    );
    use sha2::{Digest, Sha256};
    let ends: Vec<u8> = prepared
        .sample_ends
        .iter()
        .flat_map(|&n| u32::try_from(n).unwrap().to_le_bytes())
        .collect();
    assert_eq!(
        format!("{:x}", Sha256::digest(ends)),
        "8ef7729761552953d0e6a7ffb890c5466a1d001b0e8ec0cce624441eaeaaefb4"
    );
    let mut v4_input = input;
    v4_input.rendering.as_mut().unwrap().advanced_settings = Some("18;0;100;".into());
    let actual = prepare_inkpen_v4_for_page(&v4_input, 1920, 1080).unwrap();
    assert_eq!(actual.argb, 0xff00_0000);
    assert_eq!(actual.points.len(), 75);
    assert_eq!(
        disk_stream_sha256(&actual.points, &actual.radii),
        "ba210c31db12c036facbc682ce85fe69643ed28ee575da0fcc169b443043e934"
    );
    let options = crate::RenderOptions {
        inkpen_profile: Some(crate::InkPenRenderProfile {
            screen_width: 1920,
            screen_height: 1080,
        }),
        ..crate::RenderOptions::default()
    };
    let page = crate::Page {
        uuid: "inkpen-v4-native-control".into(),
        width: 1920,
        height: 1080,
        content_bbox: BoundingBox::default(),
        background_color: None,
        template: None,
        background: Default::default(),
        objects: vec![v4_input.clone().into()],
    };
    let theme = crate::RenderTheme::resolve(
        &page,
        &crate::DocumentMetadata::default(),
        crate::RenderColorMode::Light,
    );
    let rendered = crate::prepare_stroke_for_page_with_theme(&v4_input, theme, &options);
    assert_eq!(rendered.points.as_ref(), actual.points.as_slice());
    assert_eq!(rendered.color, "#000000");
    assert_eq!(rendered.opacity, 1.0);
    let document = crate::Document {
        pages: vec![page],
        metadata: Default::default(),
    };
    let svg = crate::render_document_svg(&document, &options)
        .remove(0)
        .svg;
    assert!(svg.contains("<path ") && svg.contains("fill=\"#000000\""));
}
