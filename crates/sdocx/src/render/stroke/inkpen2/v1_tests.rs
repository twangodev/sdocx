use super::preparation;
use crate::render::tests::{document, inkpen2_color_stroke, page_with_uncolored_stroke};
use crate::render::{
    self, InkPen2RenderProfile, InkPen2V1OutputScale, RenderOptions, RenderTheme,
    render_document_svg,
};
use crate::{Point, Stroke};
use sha2::{Digest, Sha256};

const STRAIGHT: [(f64, f64); 4] = [(0., 0.), (8., 0.), (16., 3.), (24., 3.)];
const TURN: [(f64, f64); 4] = [(0., 0.), (8., 0.), (8., 8.), (0., 8.)];
const SHORT: [(f64, f64); 4] = [(0., 0.), (0.1, 0.), (0.2, 0.1), (0.3, 0.1)];

fn tablet_stroke(points: [(f64, f64); 4], argb: u32) -> Stroke {
    let mut stroke = inkpen2_color_stroke(argb, None);
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.advanced_settings = None;
    rendering.tool_type_raw = 3;
    stroke.points = points
        .map(|(x, y)| Point {
            x: x + 32.,
            y: y + 32.,
        })
        .to_vec();
    stroke.pressures = vec![0.2, 0.4, 0.6, 0.8];
    stroke.timestamps = vec![0, 10, 20, 30];
    stroke.tilts = vec![0.; 4];
    stroke.orientations = vec![0.; 4];
    stroke
}

#[test]
fn inkpen2_synthetic_null_setting_frame_admits_v1_profile() {
    // Hybrid control only: the type-0 prefix is borrowed from a Fountain
    // note and the type-1 frame is host-built. Removing field bit 1 and
    // its ID models an absent setting; this is not a device InkPen2 note
    // or evidence that native deserialization admits this mutation.
    let decode = |hex: &str| -> Vec<u8> {
        hex.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    };
    let mut payload = decode(
        "8900000000006900000002bf010400600400a00f0000240064313630613838652d623534642d313166312d613062392d396663373838333030663136f20edec9f25b06000000000001e55c40000000e0dbbc6940000000e05d9a604000000020769b6c400000000000be7635c6f25b060038070000350a000000000000000000000000000000000000",
    );
    let mut frame = decode(
        "6a00000001005a000000020504040f000000040000000000000000000000000000000000000100800001600000010080cdcc4c3e330333033303000000000a000a000a00000000000000000000000000000000000000000002000000000001000000563412ff00008040",
    );
    frame[0..4].copy_from_slice(&102u32.to_le_bytes());
    frame[14] &= !2;
    frame.drain(94..98);
    payload.extend(frame);
    let object = crate::StoredObject {
        object_type: crate::ObjectType::Stroke,
        declared_size: (payload.len() + 32) as u32,
        payload_offset: 0,
        payload_size: payload.len(),
        integrity_trailer: [0; 32],
        children: vec![],
    };
    let mut stroke = object
        .decode_stroke(&payload, &crate::ParseLimits::default())
        .unwrap();
    let style = &stroke.rendering.as_ref().unwrap().style;
    assert_eq!(style.legacy_pen_name_id, Some(0));
    assert_eq!(style.advanced_pen_setting_id, None);
    assert_eq!(style.color_argb, Some(0xff123456));
    assert_eq!(style.pen_size, Some(4.0));
    crate::StrokeResources::new(&crate::NoteStringTable {
        entries: vec![crate::NoteStringId {
            id: 0,
            text: "com.samsung.android.sdk.pen.pen.preload.InkPen2".into(),
        }],
        trailing_data: Vec::new(),
    })
    .resolve(&mut stroke);
    assert_eq!(stroke.rendering.as_ref().unwrap().advanced_settings, None);
    let options = RenderOptions {
        inkpen2_profile: Some(InkPen2RenderProfile {
            screen_width: 1920,
            screen_height: 1080,
            enhanced_antialias: false,
        }),
        inkpen2_v1_output_scale: Some(render::InkPen2V1OutputScale::One),
        ..RenderOptions::default()
    };
    let theme = RenderTheme::for_canvas(false);
    let prepared = preparation::prepare_v1_vector(
        &stroke,
        options.inkpen2_profile,
        theme,
        options.inkpen2_v1_output_scale.unwrap(),
    )
    .unwrap();
    // The same sample bytes were loaded by native NewApplyBinary in a
    // separate control whose setting ID resolved to `1;`. Its V1 stream
    // also matches this setter-built null-setting baseline. This checks
    // geometry across those controls, not native loading of this mutation.
    let actual: Vec<u8> = prepared
        .records
        .iter()
        .flat_map(|record| record[..3].iter().flat_map(|value| value.to_le_bytes()))
        .collect();
    assert_eq!(
        format!("{:x}", Sha256::digest(actual)),
        "4c44864e52c01d3134712d1975692b2f6d29ce2a8e06ce141f492ea0d2ecd6fb"
    );
    assert!(preparation::prepare_v9(&stroke, options.inkpen2_profile, theme).is_none());
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_v1_model_tolerance_public_exports_and_boundaries() {
    let mut stroke = tablet_stroke(STRAIGHT, 0xff33_6699);
    stroke.rendering.as_mut().unwrap().tool_type_raw = 2;
    let options = RenderOptions {
        inkpen2_profile: Some(InkPen2RenderProfile {
            screen_width: 1920,
            screen_height: 1080,
            enhanced_antialias: false,
        }),
        inkpen2_v1_output_scale: Some(render::InkPen2V1OutputScale::One),
        ..Default::default()
    };
    let doc = |stroke: Stroke| {
        let mut page = page_with_uncolored_stroke();
        page.width = 64;
        page.height = 64;
        page.objects = vec![stroke.into()];
        document(page)
    };
    let export = |stroke: Stroke, options: &RenderOptions| {
        let doc = doc(stroke);
        (
            render_document_svg(&doc, options)[0].svg.clone(),
            crate::render_document_pdf(&doc, options, &Default::default()).unwrap(),
        )
    };
    let expected = export(stroke.clone(), &options);
    assert_ne!(expected, export(stroke.clone(), &RenderOptions::default()));
    for tolerance in [0., 0.5, 2., 100.] {
        let mut input = stroke.clone();
        input.rendering.as_mut().unwrap().style.initial_tolerance = Some(tolerance);
        assert_eq!(export(input, &options), expected, "tolerance {tolerance}");
    }
    for tolerance in [
        f32::from_bits(0x8000_0001),
        f32::from_bits(100.0_f32.to_bits() + 1),
        f32::INFINITY,
        f32::NAN,
    ] {
        let mut input = stroke.clone();
        input.rendering.as_mut().unwrap().style.initial_tolerance = Some(tolerance);
        assert_eq!(
            export(input.clone(), &options),
            export(input, &RenderOptions::default()),
            "tolerance {tolerance}"
        );
    }
    let mut v9 = stroke;
    v9.rendering.as_mut().unwrap().advanced_settings = Some("9;".into());
    v9.rendering.as_mut().unwrap().style.initial_tolerance = Some(0.5);
    assert!(
        preparation::prepare_v9(&v9, options.inkpen2_profile, RenderTheme::for_canvas(false))
            .is_none()
    );
}

#[test]
fn v1_pen_names_settings_and_tools_match_native_geometry_at_each_scale() {
    let profile = Some(InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: false,
    });
    let theme = RenderTheme::for_canvas(false);
    for (points, size, scale, digest) in [
        (
            STRAIGHT,
            4.,
            InkPen2V1OutputScale::One,
            "4c44864e52c01d3134712d1975692b2f6d29ce2a8e06ce141f492ea0d2ecd6fb",
        ),
        (
            STRAIGHT,
            0.2,
            InkPen2V1OutputScale::One,
            "7bef4ee9c5587ebabe8519003ec1da3f70008bf5afd4095afb212785a5addc39",
        ),
        (
            TURN,
            4.,
            InkPen2V1OutputScale::Half,
            "dba295426f2bcdf542866796c6924d8dc754dba5844adb52cacf0a7bd4271963",
        ),
        (
            SHORT,
            4.,
            InkPen2V1OutputScale::Double,
            "e1b3a4399754c6b2a583a0a37ecaa7ca9ed6f146ebc94ca2bca3edbc5bcf814b",
        ),
        (
            [(0., 0.), (8., 0.), (0., 0.), (-8., 0.)],
            12.,
            InkPen2V1OutputScale::One,
            "d05eafd170df481fd416b4c4b3b36cbfa3ae3be4ddb89cd2646e179f187003fd",
        ),
    ] {
        let mut stroke = tablet_stroke(points, 0xff33_6699);
        stroke.points = points.map(|(x, y)| Point { x, y }).to_vec();
        stroke.pen_width = size;
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(size);
        for name in ["InkPen2", "StraightInkPen2"] {
            for setting in [None, Some("1;")] {
                for tool in [2, 3] {
                    let rendering = stroke.rendering.as_mut().unwrap();
                    rendering.pen_name =
                        Some(format!("com.samsung.android.sdk.pen.pen.preload.{name}"));
                    rendering.advanced_settings = setting.map(str::to_owned);
                    rendering.tool_type_raw = tool;
                    let prepared =
                        preparation::prepare_v1_vector(&stroke, profile, theme, scale).unwrap();
                    let bytes: Vec<_> = prepared
                        .records
                        .iter()
                        .flat_map(|record| record[..3].iter().flat_map(|v| v.to_le_bytes()))
                        .collect();
                    assert_eq!(
                        format!("{:x}", Sha256::digest(bytes)),
                        digest,
                        "{name} {setting:?} {tool}"
                    );
                }
            }
        }
    }
}

#[cfg(feature = "serde")]
#[test]
fn inkpen2_v1_output_scale_accepts_named_wire_values() {
    for (name, scale) in [
        ("Half", InkPen2V1OutputScale::Half),
        ("One", InkPen2V1OutputScale::One),
        ("Double", InkPen2V1OutputScale::Double),
    ] {
        assert_eq!(
            serde_json::to_value(scale).unwrap(),
            serde_json::json!(name)
        );
        assert_eq!(
            serde_json::from_value::<InkPen2V1OutputScale>(name.into()).unwrap(),
            scale
        );
    }
    for invalid in [serde_json::json!(0.5), "0.5".into(), "bogus".into()] {
        assert!(serde_json::from_value::<InkPen2V1OutputScale>(invalid).is_err());
    }
}

#[test]
fn v1_rejects_unresolved_settings_and_unsupported_viewports() {
    let stroke = tablet_stroke(TURN, 0xff33_6699);
    let theme = RenderTheme::for_canvas(false);
    let profile = |screen_width, screen_height| InkPen2RenderProfile {
        screen_width,
        screen_height,
        enhanced_antialias: false,
    };
    let admits = |stroke: &Stroke, width, height, scale| {
        preparation::prepare_v1_vector(stroke, Some(profile(width, height)), theme, scale).is_some()
    };
    for (width, height) in [(1920, 1080), (1080, 1920), (2560, 1440), (1440, 2560)] {
        assert!(admits(&stroke, width, height, InkPen2V1OutputScale::One));
        assert!(admits(&stroke, width, height, InkPen2V1OutputScale::Double));
        assert_eq!(
            admits(&stroke, width, height, InkPen2V1OutputScale::Half),
            width.min(height) == 1080
        );
        assert_eq!(
            preparation::prepare_v1_half_grid(&stroke, Some(profile(width, height)), theme)
                .is_some(),
            width.min(height) == 1440
        );
    }
    assert!(!admits(&stroke, 1200, 720, InkPen2V1OutputScale::One));
    for id in [-1, 123456] {
        let mut unresolved = stroke.clone();
        unresolved
            .rendering
            .as_mut()
            .unwrap()
            .style
            .advanced_pen_setting_id = Some(id);
        assert!(!admits(&unresolved, 1920, 1080, InkPen2V1OutputScale::One));
    }
    let mut altered = stroke.clone();
    altered
        .rendering
        .as_mut()
        .unwrap()
        .properties
        .rainbow_effect = true;
    assert!(!admits(&altered, 1920, 1080, InkPen2V1OutputScale::One));
    altered = stroke.clone();
    altered.rendering.as_mut().unwrap().style.color_type_raw = Some(1);
    assert!(!admits(&altered, 1920, 1080, InkPen2V1OutputScale::One));
    for (width, accepted) in [(0.19, false), (0.2, true), (12.0, true), (12.01, false)] {
        altered = stroke.clone();
        altered.pen_width = width;
        altered.rendering.as_mut().unwrap().style.pen_size = Some(width);
        assert_eq!(
            admits(&altered, 1920, 1080, InkPen2V1OutputScale::One),
            accepted
        );
    }
    for setting in ["", "9;"] {
        let mut unsupported = stroke.clone();
        unsupported.rendering.as_mut().unwrap().advanced_settings = Some(setting.to_owned());
        assert!(!admits(&unsupported, 1920, 1080, InkPen2V1OutputScale::One));
    }
}

#[test]
fn inkpen2_v1_replay_and_unresolved_settings_use_generic_strokes() {
    let mut stroke = tablet_stroke(STRAIGHT, 0xff33_6699);
    let options = RenderOptions {
        inkpen2_profile: Some(InkPen2RenderProfile {
            screen_width: 1920,
            screen_height: 1080,
            enhanced_antialias: false,
        }),
        inkpen2_v1_output_scale: Some(InkPen2V1OutputScale::One),
        ..Default::default()
    };
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.clone().into()];
    let resolved = document(page.clone());
    let layout = crate::layout_document(&resolved);
    let replay = |options| {
        render::render_layout_page_replay_svg(&resolved, &layout, 0, options)
            .unwrap()
            .svg
    };
    let generic = RenderOptions::default();
    assert_ne!(
        render_document_svg(&resolved, &options)[0].svg,
        render_document_svg(&resolved, &generic)[0].svg
    );
    assert_eq!(replay(&options), replay(&generic));
    stroke
        .rendering
        .as_mut()
        .unwrap()
        .style
        .advanced_pen_setting_id = Some(123456);
    page.objects = vec![stroke.into()];
    let unresolved = document(page);
    assert_eq!(
        render_document_svg(&unresolved, &options)[0].svg,
        render_document_svg(&unresolved, &generic)[0].svg
    );
}

#[test]
fn inkpen2_v1_uses_opaque_rgb_in_either_screen_orientation() {
    let render = |argb, width, height| {
        let mut page = page_with_uncolored_stroke();
        page.objects = vec![tablet_stroke(STRAIGHT, argb).into()];
        let options = RenderOptions {
            inkpen2_profile: Some(InkPen2RenderProfile {
                screen_width: width,
                screen_height: height,
                enhanced_antialias: false,
            }),
            inkpen2_v1_output_scale: Some(InkPen2V1OutputScale::One),
            ..Default::default()
        };
        render_document_svg(&document(page), &options).remove(0).svg
    };
    for rgb in [0x33_6699, 0xff_0000] {
        let opaque = render(0xff00_0000 | rgb, 2560, 1440);
        assert!(opaque.contains("radialGradient"));
        assert!(opaque.contains(&format!("#{rgb:06x}")));
        for alpha in [0, 0x80, 0xff] {
            assert_eq!(render((alpha << 24) | rgb, 1440, 2560), opaque);
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_v1_pressure_and_diagonal_native_pixels() {
    use std::io::Read;
    // The three native straight-stroke pressure captures have identical RGBA pixels.
    let straight = include_bytes!(
        "../../../../tests/fixtures/native/render_pens/inkpen2-v1-straight.rgba.zlib"
    )
    .as_slice();
    let diagonal = include_bytes!(
        "../../../../tests/fixtures/native/render_pens/inkpen2-v1-diagonal.rgba.zlib"
    )
    .as_slice();
    for (points, pressures, compressed) in [
        (STRAIGHT, [0.; 4], straight),
        (STRAIGHT, [1.; 4], straight),
        (STRAIGHT, [0., 1., 0., 1.], straight),
        (
            [(0., 0.), (8., 8.), (16., 16.), (24., 24.)],
            [0.2, 0.4, 0.6, 0.8],
            diagonal,
        ),
    ] {
        let mut stroke = tablet_stroke(points, 0xff33_6699);
        stroke.rendering.as_mut().unwrap().tool_type_raw = 2;
        stroke.pressures = pressures.to_vec();
        let mut page = page_with_uncolored_stroke();
        page.width = 128;
        page.height = 96;
        page.objects = vec![stroke.into()];
        let doc = document(page);
        let layout = crate::layout_document(&doc);
        let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 96, false).unwrap();
        let mut cache = render::DocumentTextCache::default();
        let options = RenderOptions {
            inkpen2_profile: Some(InkPen2RenderProfile {
                screen_width: 1920,
                screen_height: 1080,
                enhanced_antialias: false,
            }),
            inkpen2_v1_output_scale: Some(render::InkPen2V1OutputScale::One),
            ..Default::default()
        };
        let render = |cache: &mut render::DocumentTextCache, options: &RenderOptions| {
            cache
                .render_layout_page_scene_requests(
                    &doc,
                    &[request],
                    options,
                    &render::fonts::FontBook::default(),
                    &mut |_| {},
                )
                .remove(0)
                .page
                .svg
        };
        let actual = render(&mut cache, &options);
        let mut native = Vec::new();
        flate2::read::ZlibDecoder::new(compressed)
            .read_to_end(&mut native)
            .unwrap();
        assert_eq!(native.len(), 128 * 96 * 4);
        let error = |source: &str| {
            let tree = resvg::usvg::Tree::from_str(source, &Default::default()).unwrap();
            let mut pixmap = resvg::tiny_skia::Pixmap::new(128, 96).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::identity(),
                &mut pixmap.as_mut(),
            );
            pixmap
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .zip(native.as_chunks::<4>().0.iter())
                .map(|(a, b)| u64::from(a[3].abs_diff(b[3])))
                .sum::<u64>()
        };
        let generic = render(&mut cache, &RenderOptions::default());
        let a = error(&actual);
        let g = error(&generic);
        assert!(a <= 1_500, "{points:?} public error {a}");
        assert!(a * 4 < g, "{points:?} public={a}, generic={g}");
    }
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_half_grid_mixed_order_exports() {
    let first = tablet_stroke(TURN, 0xffff0000);
    let last = tablet_stroke(TURN.map(|(x, y)| (x + 4., y + 2.)), 0xffff0000);
    let mut line = render::gradient::tests::hf02_line_with_gradient();
    line.begin = [8., 32.];
    line.end = [120., 32.];
    line.style.paint = crate::ShapePaint::Solid(0xff000000);
    line.style.paint_source = None;
    line.style.width = 12.;
    let mut page = page_with_uncolored_stroke();
    page.width = 128;
    page.height = 96;
    page.objects = vec![
        first.into(),
        crate::PageElement::Line(line).into(),
        last.into(),
    ];
    let doc = document(page);
    let ordinary = RenderOptions {
        inkpen2_profile: Some(InkPen2RenderProfile {
            screen_width: 1440,
            screen_height: 2560,
            enhanced_antialias: false,
        }),
        inkpen2_v1_output_scale: Some(render::InkPen2V1OutputScale::One),
        ..Default::default()
    };
    let mut candidate = ordinary.clone();
    candidate.inkpen2_half_grid_viewport = Some(render::InkPen2HalfGridViewport {
        width: 64,
        height: 48,
    });
    let svg = render_document_svg(&doc, &candidate).remove(0).svg;
    assert_ne!(svg, render_document_svg(&doc, &ordinary)[0].svg);
    let tree = resvg::usvg::Tree::from_str(&svg, &Default::default()).unwrap();
    let mut pixels = resvg::tiny_skia::Pixmap::new(64, 48).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(0.5, 0.5),
        &mut pixels.as_mut(),
    );
    // Native capture samples on opposite sides of the upper stroke's leading edge.
    for (x, y, rgb) in [(16, 16, [0, 0, 0]), (18, 16, [255, 0, 0])] {
        let sample = pixels.pixel(x, y).unwrap();
        assert_eq!(sample.alpha(), 255);
        assert_eq!([sample.red(), sample.green(), sample.blue()], rgb);
    }
    let pdf = crate::render_document_pdf(&doc, &candidate, &Default::default()).unwrap();
    assert_ne!(
        pdf,
        crate::render_document_pdf(&doc, &ordinary, &Default::default()).unwrap()
    );
}

#[test]
fn inkpen2_half_grid_traversal_budget_fallback() {
    let first = tablet_stroke(SHORT, 0xffff0000);
    let middle = tablet_stroke(TURN, 0xff0000ff);
    let last = tablet_stroke(SHORT, 0xff00ff00);
    let profile = InkPen2RenderProfile {
        screen_width: 1440,
        screen_height: 2560,
        enhanced_antialias: false,
    };
    let theme = RenderTheme::for_canvas(false);
    let count = preparation::prepare_v1_half_grid(&first, Some(profile), theme)
        .unwrap()
        .records
        .len();
    assert!(
        preparation::prepare_v1_half_grid(&middle, Some(profile), theme)
            .unwrap()
            .records
            .len()
            > count
    );
    let mut page = page_with_uncolored_stroke();
    page.width = 128;
    page.height = 96;
    page.objects = vec![first.into(), middle.into(), last.into()];
    let doc = document(page);
    let opts = RenderOptions {
        inkpen2_profile: Some(profile),
        inkpen2_half_grid_viewport: Some(render::InkPen2HalfGridViewport {
            width: 64,
            height: 48,
        }),
        inkpen2_half_grid_test_budget: Some([count * 2, 1_000_000, 100_000]),
        ..Default::default()
    };
    let svg = &render_document_svg(&doc, &opts)[0].svg;
    let red = svg
        .find("<rect fill=\"#ff0000\"")
        .unwrap_or_else(|| panic!("red absent: {svg}"));
    let blue = svg
        .find("<line ")
        .unwrap_or_else(|| panic!("fallback absent: {svg}"));
    let green = svg
        .find("<rect fill=\"#00ff00\"")
        .unwrap_or_else(|| panic!("green absent: {svg}"));
    assert!(red < blue && blue < green);
    assert!(!svg.contains("<rect fill=\"#0000ff\""));
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_half_grid_public_admission_and_fallback() {
    let stroke = tablet_stroke(TURN, 0xff33_6699);
    let mut page = page_with_uncolored_stroke();
    page.width = 128;
    page.height = 96;
    page.objects = vec![stroke.into()];
    let doc = document(page);
    let base = RenderOptions {
        inkpen2_profile: Some(InkPen2RenderProfile {
            screen_width: 1440,
            screen_height: 2560,
            enhanced_antialias: false,
        }),
        ..Default::default()
    };
    let mut candidate = base.clone();
    candidate.inkpen2_half_grid_viewport = Some(render::InkPen2HalfGridViewport {
        width: 64,
        height: 48,
    });
    let svg = render_document_svg(&doc, &candidate);
    assert_ne!(svg[0].svg, render_document_svg(&doc, &base)[0].svg);
    let pdf = crate::render_document_pdf(&doc, &candidate, &Default::default()).unwrap();
    assert_ne!(
        pdf,
        crate::render_document_pdf(&doc, &base, &Default::default()).unwrap()
    );
    candidate.inkpen2_half_grid_viewport.as_mut().unwrap().width = 63;
    assert_eq!(
        render_document_svg(&doc, &candidate)[0].svg,
        render_document_svg(&doc, &base)[0].svg
    );
    assert_eq!(
        crate::render_document_pdf(&doc, &candidate, &Default::default()).unwrap(),
        crate::render_document_pdf(&doc, &base, &Default::default()).unwrap()
    );
}
