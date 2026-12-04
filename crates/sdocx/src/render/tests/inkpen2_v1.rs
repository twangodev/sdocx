#[cfg(any(feature = "pdf", feature = "serde"))]
use super::{document, inkpen2_color_stroke, page_with_uncolored_stroke};
#[cfg(any(feature = "pdf", feature = "serde"))]
use crate::Point;
#[cfg(any(feature = "pdf", feature = "serde"))]
use crate::render::render_document_svg;
#[cfg(feature = "pdf")]
use crate::render::render_layout_page_replay_svg;
use crate::render::{self, InkPen2RenderProfile, RenderOptions, RenderTheme};
#[cfg(feature = "pdf")]
use crate::{BoundingBox, Color, layout_document};
#[cfg(all(feature = "pdf", feature = "serde"))]
use crate::{Stroke, StrokeStyle};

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
    let prepared = render::prepare_inkpen2_v1(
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
    let native: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/inkpen2-null-v1-controls-native.json"
    ))
    .unwrap();
    let expected = decode(native["cases"]["baseline"]["stream_hex"].as_str().unwrap());
    let actual: Vec<u8> = prepared
        .records
        .iter()
        .flat_map(|record| record[..3].iter().flat_map(|value| value.to_le_bytes()))
        .collect();
    assert_eq!(actual, expected);
    assert!(render::prepare_inkpen2_v9(&stroke, options.inkpen2_profile, theme).is_none());
}

#[cfg(all(feature = "pdf", feature = "serde"))]
#[test]
fn inkpen2_v1_model_tolerance_public_exports_and_boundaries() {
    let mut stroke: Stroke = serde_json::from_str(include_str!(
        "../../../tests/assets/fountain-v14/saved-source-29.json"
    ))
    .unwrap();
    for point in &mut stroke.points {
        point.x -= 96.;
        point.y -= 268.;
    }
    stroke.pen_width = 9.;
    stroke.color = Some(Color {
        r: 51,
        g: 102,
        b: 153,
    });
    stroke.bbox = BoundingBox {
        x_min: 0.,
        y_min: 0.,
        x_max: 64.,
        y_max: 64.,
    };
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.metadata = None;
    rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.InkPen2".into());
    rendering.advanced_settings = None;
    rendering.tool_type_raw = 2;
    rendering.properties.generated = false;
    rendering.properties.millisecond_timestamps = false;
    rendering.properties.top_layer_pen = false;
    rendering.style = StrokeStyle::default();
    rendering.style.color_argb = Some(0xff336699);
    rendering.style.pen_size = Some(9.);
    rendering.style.line_type_raw = Some(0);
    rendering.style.stroke_type_raw = Some(0);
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
        render::prepare_inkpen2_v9(&v9, options.inkpen2_profile, RenderTheme::for_canvas(false))
            .is_none()
    );
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_null_v1_candidate_beats_generic_at_native_scale() {
    use render::vector::{Scene, Svg};
    let v: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/inkpen2-null-v1-paint-native.json"
    ))
    .unwrap();
    let h = v["geometry_hex"].as_str().unwrap().as_bytes();
    let bytes: Vec<u8> = h
        .as_chunks::<2>()
        .0
        .iter()
        .map(|x| u8::from_str_radix(std::str::from_utf8(x).unwrap(), 16).unwrap())
        .collect();
    let records: Vec<[f32; 9]> = bytes
        .as_chunks::<12>()
        .0
        .iter()
        .map(|c| {
            let f = |i| f32::from_le_bytes(c[i..i + 4].try_into().unwrap());
            let r = f(8);
            [
                f(0) + 32.,
                f(4) + 32.,
                r,
                r,
                ((r - 1.).max(0.) / r) / 2.,
                1.,
                0.2,
                0.4,
                0.6,
            ]
        })
        .collect();
    let ink = crate::PreparedInkPen2V9 {
        records,
        sample_ends: vec![25],
        color: Color {
            r: 51,
            g: 102,
            b: 153,
        },
        opacity: 1.,
        enhanced_antialias: false,
        per_stamp_rgb: false,
        bounds: BoundingBox {
            x_min: 0.,
            y_min: 0.,
            x_max: 128.,
            y_max: 96.,
        },
    };
    let mut scene = Scene::new(Svg::new().width(128).height(96));
    render::inkpen2_vector::render(&mut scene, &ink, None);
    let svg = scene.finish();
    let mut stroke = inkpen2_color_stroke(0xff33_6699, None);
    stroke.rendering.as_mut().unwrap().advanced_settings = None;
    stroke.points = vec![
        Point { x: 32., y: 32. },
        Point { x: 40., y: 32. },
        Point { x: 48., y: 35. },
        Point { x: 56., y: 35. },
    ];
    stroke.pressures = vec![0.2, 0.4, 0.6, 0.8];
    stroke.timestamps = vec![0, 10, 20, 30];
    stroke.tilts = vec![0.; 4];
    stroke.orientations = vec![0.; 4];
    let mut page = page_with_uncolored_stroke();
    page.width = 128;
    page.height = 96;
    let admitted = stroke.clone();
    page.objects = vec![stroke.into()];
    let doc = document(page);
    let layout = layout_document(&doc);
    let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 96, false).unwrap();
    let mut cache = render::DocumentTextCache::default();
    let generic = cache
        .render_layout_page_scene_requests(
            &doc,
            &[request],
            &RenderOptions::default(),
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0)
        .page
        .svg;
    let options = RenderOptions {
        inkpen2_profile: Some(InkPen2RenderProfile {
            screen_width: 1920,
            screen_height: 1080,
            enhanced_antialias: false,
        }),
        inkpen2_v1_output_scale: Some(render::InkPen2V1OutputScale::One),
        ..RenderOptions::default()
    };
    let profile = options.inkpen2_profile;
    let theme = RenderTheme::for_canvas(false);
    let scale = render::InkPen2V1OutputScale::One;
    assert!(render::prepare_inkpen2_v1(&admitted, profile, theme, scale).is_some());
    for id in [-1, 123456] {
        let mut unresolved = admitted.clone();
        unresolved
            .rendering
            .as_mut()
            .unwrap()
            .style
            .advanced_pen_setting_id = Some(id);
        assert!(render::prepare_inkpen2_v1(&unresolved, profile, theme, scale).is_none());
        let mut page = page_with_uncolored_stroke();
        page.width = 128;
        page.height = 96;
        page.objects = vec![unresolved.into()];
        let doc = document(page);
        let layout = layout_document(&doc);
        let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 96, false).unwrap();
        let render = |options: &RenderOptions| {
            render::DocumentTextCache::default()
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
        let fallback = render(&RenderOptions::default());
        let selected = render(&options);
        assert_eq!(selected, fallback, "unresolved setting ID {id}");
        #[cfg(feature = "pdf")]
        {
            let pdf = |svg| {
                crate::render_svg_pages_pdf(
                    &[crate::RenderedPage::new(0, 128, 96, svg)],
                    &Default::default(),
                )
                .unwrap()
            };
            assert_eq!(pdf(selected), pdf(fallback), "unresolved setting ID {id}");
        }
    }
    let mut rejected = admitted.clone();
    rejected.rendering.as_mut().unwrap().style.color_argb = Some(0x8033_6699);
    assert_eq!(
        render::prepare_inkpen2_v1(&rejected, profile, theme, scale)
            .unwrap()
            .opacity,
        1.0
    );
    rejected = admitted.clone();
    rejected.rendering.as_mut().unwrap().advanced_settings = Some(String::new());
    assert!(render::prepare_inkpen2_v1(&rejected, profile, theme, scale).is_none());
    rejected = admitted.clone();
    rejected.points.truncate(1);
    assert!(render::prepare_inkpen2_v1(&rejected, profile, theme, scale).is_none());
    rejected = admitted.clone();
    rejected.color = Some(Color { r: 255, g: 0, b: 0 });
    assert!(render::prepare_inkpen2_v1(&rejected, profile, theme, scale).is_none());
    rejected = admitted.clone();
    rejected.pen_width = 0.2;
    rejected.rendering.as_mut().unwrap().style.pen_size = Some(0.2);
    for point in &mut rejected.points {
        point.x -= 32.0;
        point.y -= 32.0;
    }
    let small = render::prepare_inkpen2_v1(&rejected, profile, theme, scale).unwrap();
    let controls: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/inkpen2-null-v1-controls-native.json"
    ))
    .unwrap();
    let hex = controls["cases"]["small_size"]["stream_hex"]
        .as_str()
        .unwrap()
        .as_bytes();
    let expected: Vec<u8> = hex
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    let actual: Vec<u8> = small
        .records
        .iter()
        .flat_map(|r| r[..3].iter().flat_map(|f| f.to_le_bytes()))
        .collect();
    assert_eq!(actual, expected, "small V1 must retain native 0.2 size");
    rejected.pen_width = 0.19;
    rejected.rendering.as_mut().unwrap().style.pen_size = Some(0.19);
    assert!(render::prepare_inkpen2_v1(&rejected, profile, theme, scale).is_none());
    assert!(render::prepare_inkpen2_v1(&admitted, None, theme, scale).is_none());
    let wrong_profile = Some(InkPen2RenderProfile {
        screen_width: 0,
        screen_height: 1080,
        enhanced_antialias: false,
    });
    assert!(render::prepare_inkpen2_v1(&admitted, wrong_profile, theme, scale).is_none());
    let unverified_profile = Some(InkPen2RenderProfile {
        screen_width: 1440,
        screen_height: 2560,
        enhanced_antialias: false,
    });
    assert!(render::prepare_inkpen2_v1(&admitted, unverified_profile, theme, scale).is_some());
    assert!(
        render::prepare_inkpen2_v1(
            &admitted,
            unverified_profile,
            theme,
            render::InkPen2V1OutputScale::Half
        )
        .is_none()
    );
    assert!(
        render::prepare_inkpen2_v1(
            &admitted,
            unverified_profile,
            theme,
            render::InkPen2V1OutputScale::Double
        )
        .is_some()
    );
    let replay = render_layout_page_replay_svg(&doc, &layout, 0, &options)
        .unwrap()
        .svg;
    let generic_replay = render_layout_page_replay_svg(&doc, &layout, 0, &RenderOptions::default())
        .unwrap()
        .svg;
    assert_eq!(replay, generic_replay);
    let actual = cache
        .render_layout_page_scene_requests(
            &doc,
            &[request],
            &options,
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0)
        .page
        .svg;
    // Native RTV1 ignores the source alpha byte, even when it is zero.
    // Exercise the public page path so an earlier cull cannot hide a stroke.
    let color_capture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/inkpen2-null-v1-color-alpha-native.json"
    ))
    .unwrap();
    let colors = &color_capture["cases"];
    assert_eq!(
        colors["transparent_zero_blue"]["rgba_sha256"],
        v["translated_control"]["rgba_sha256"]
    );
    assert_eq!(
        colors["transparent_half_red"]["rgba_sha256"],
        colors["transparent_opaque_red"]["rgba_sha256"]
    );
    assert_eq!(
        colors["white_zero_blue"]["rgba_sha256"],
        colors["white_opaque_blue"]["rgba_sha256"]
    );
    assert_eq!(
        colors["white_half_red"]["rgba_sha256"],
        colors["white_opaque_red"]["rgba_sha256"]
    );
    for rgb in [0x33_6699, 0xff_0000] {
        let mut variants = Vec::new();
        for alpha in [0_u32, 0x80, 0xff] {
            let mut input = admitted.clone();
            input.rendering.as_mut().unwrap().style.color_argb = Some((alpha << 24) | rgb);
            let mut page = page_with_uncolored_stroke();
            page.width = 128;
            page.height = 96;
            page.objects = vec![input.into()];
            let doc = document(page);
            let layout = layout_document(&doc);
            let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 96, false).unwrap();
            let svg = render::DocumentTextCache::default()
                .render_layout_page_scene_requests(
                    &doc,
                    &[request],
                    &options,
                    &render::fonts::FontBook::default(),
                    &mut |_| {},
                )
                .remove(0)
                .page
                .svg;
            let pdf = crate::render_svg_pages_pdf(
                &[crate::RenderedPage::new(0, 128, 96, svg.clone())],
                &Default::default(),
            )
            .unwrap();
            variants.push((svg, pdf));
        }
        assert_eq!(variants[0], variants[2]);
        assert_eq!(variants[1], variants[2]);
        assert!(variants[0].0.contains("radialGradient"));
    }
    use base64::Engine as _;
    use std::io::Read;
    let compressed = base64::engine::general_purpose::STANDARD
        .decode(
            v["translated_control"]["rgba_zlib_base64"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
    let mut native = Vec::new();
    flate2::read::ZlibDecoder::new(compressed.as_slice())
        .read_to_end(&mut native)
        .unwrap();
    let alpha_error = |source: &str| {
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
    let actual_error = alpha_error(&actual);
    assert!(
        actual_error <= 1200,
        "public candidate alpha L1: {actual_error}"
    );
    let candidate_error = alpha_error(&svg);
    let generic_error = alpha_error(&generic);
    assert!(
        candidate_error <= 1000,
        "candidate alpha L1: {candidate_error}"
    );
    assert!(
        generic_error > candidate_error * 10,
        "generic alpha L1: {generic_error}"
    );
    let scaled: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/inkpen2-null-v1-paint-scales-native.json"
    ))
    .unwrap();
    for (name, factor, scale, max_error) in [
        ("half", 0.5_f32, render::InkPen2V1OutputScale::Half, 700_u64),
        (
            "double",
            2.0_f32,
            render::InkPen2V1OutputScale::Double,
            2500_u64,
        ),
    ] {
        let capture = &scaled["cases"][name];
        let encoded = capture["rgba_zlib_base64"].as_str().unwrap();
        let compressed = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        let mut expected = Vec::new();
        flate2::read::ZlibDecoder::new(compressed.as_slice())
            .read_to_end(&mut expected)
            .unwrap();
        let mut options = options.clone();
        options.inkpen2_v1_output_scale = Some(scale);
        let public = cache
            .render_layout_page_scene_requests(
                &doc,
                &[request],
                &options,
                &render::fonts::FontBook::default(),
                &mut |_| {},
            )
            .remove(0)
            .page
            .svg;
        let error = |source: &str| {
            let tree = resvg::usvg::Tree::from_str(source, &Default::default()).unwrap();
            let width = capture["output_size"][0].as_u64().unwrap() as u32;
            let height = capture["output_size"][1].as_u64().unwrap() as u32;
            let mut pixels = resvg::tiny_skia::Pixmap::new(width, height).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(factor, factor),
                &mut pixels.as_mut(),
            );
            pixels
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .zip(expected.as_chunks::<4>().0.iter())
                .map(|(a, b)| u64::from(a[3].abs_diff(b[3])))
                .sum::<u64>()
        };
        let public_error = error(&public);
        let fallback_error = error(&generic);
        assert!(
            public_error <= max_error && public_error < fallback_error,
            "{name}: public={public_error}, fallback={fallback_error}"
        );
        let pdf = crate::render_svg_pages_pdf(
            &[crate::RenderedPage::new(0, 128, 96, public)],
            &Default::default(),
        )
        .unwrap();
        assert_eq!(
            lopdf::Document::load_mem(&pdf).unwrap().get_pages().len(),
            1
        );
    }
    #[cfg(feature = "serde")]
    for malformed in ["\"0.5\"", "0.5", "\"bogus\""] {
        assert!(serde_json::from_str::<render::InkPen2V1OutputScale>(malformed).is_err());
    }
    for source in [actual, svg, generic] {
        let page = crate::RenderedPage::new(0, 128, 96, source);
        let pdf = crate::render_svg_pages_pdf(&[page], &Default::default()).unwrap();
        let parsed = lopdf::Document::load_mem(&pdf).unwrap();
        assert_eq!(parsed.get_pages().len(), 1);
    }
}

#[cfg(feature = "pdf")]
#[test]
fn straight_inkpen2_v1_paired_public_outputs() {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/straightinkpen2-null-v1-paired-paint-native.json"
    ))
    .unwrap();
    for (name, case) in receipt["cases"].as_object().unwrap() {
        let compressed = base64::engine::general_purpose::STANDARD
            .decode(case["rgba_zlib_base64"].as_str().unwrap())
            .unwrap();
        let mut frame = Vec::new();
        flate2::read::ZlibDecoder::new(compressed.as_slice())
            .read_to_end(&mut frame)
            .unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&frame)),
            case["rgba_sha256"].as_str().unwrap()
        );
        let input = &case["input"];
        let color = u32::from_str_radix(
            case["color_argb"]
                .as_str()
                .unwrap()
                .trim_start_matches("0x"),
            16,
        )
        .unwrap();
        let scale = match case["scale"].as_f64().unwrap() {
            0.5 => render::InkPen2V1OutputScale::Half,
            1.0 => render::InkPen2V1OutputScale::One,
            2.0 => render::InkPen2V1OutputScale::Double,
            _ => panic!("unexpected scale"),
        };
        let mut stroke = inkpen2_color_stroke(color, None);
        stroke.rendering.as_mut().unwrap().advanced_settings = None;
        let size = input["size"].as_f64().unwrap() as f32;
        stroke.pen_width = size;
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(size);
        stroke.points = input["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| Point {
                x: p[0].as_f64().unwrap() + 32.,
                y: p[1].as_f64().unwrap() + 32.,
            })
            .collect();
        stroke.pressures = vec![0.2, 0.4, 0.6, 0.8];
        stroke.timestamps = vec![0, 10, 20, 30];
        stroke.tilts = vec![0.; 4];
        stroke.orientations = vec![0.; 4];
        let options = RenderOptions {
            inkpen2_profile: Some(InkPen2RenderProfile {
                screen_width: 1920,
                screen_height: 1080,
                enhanced_antialias: false,
            }),
            inkpen2_v1_output_scale: Some(scale),
            ..Default::default()
        };
        let mut results = Vec::new();
        for pen in ["InkPen2", "StraightInkPen2"] {
            stroke.rendering.as_mut().unwrap().pen_name =
                Some(format!("com.samsung.android.sdk.pen.pen.preload.{pen}"));
            let prepared = render::prepare_inkpen2_v1(
                &stroke,
                options.inkpen2_profile,
                RenderTheme::for_canvas(false),
                scale,
            )
            .unwrap();
            // Native geometry is captured before the draw translation.
            let mut untranslated = stroke.clone();
            for point in &mut untranslated.points {
                point.x -= 32.;
                point.y -= 32.;
            }
            let geometry = render::prepare_inkpen2_v1(
                &untranslated,
                options.inkpen2_profile,
                RenderTheme::for_canvas(false),
                scale,
            )
            .unwrap();
            let bytes: Vec<u8> = geometry
                .records
                .iter()
                .flat_map(|r| r[..3].iter().flat_map(|f| f.to_le_bytes()))
                .collect();
            assert_eq!(
                format!("{:x}", Sha256::digest(bytes)),
                case["geometry_sha256"].as_str().unwrap(),
                "{name} {pen}"
            );
            assert!(!prepared.records.is_empty());
            let mut page = page_with_uncolored_stroke();
            page.width = 128;
            page.height = 96;
            page.objects = vec![stroke.clone().into()];
            let doc = document(page);
            let layout = layout_document(&doc);
            let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 96, false).unwrap();
            let svg = render::DocumentTextCache::default()
                .render_layout_page_scene_requests(
                    &doc,
                    &[request],
                    &options,
                    &render::fonts::FontBook::default(),
                    &mut |_| {},
                )
                .remove(0)
                .page
                .svg;
            let pdf = crate::render_svg_pages_pdf(
                &[crate::RenderedPage::new(0, 128, 96, svg.clone())],
                &Default::default(),
            )
            .unwrap();
            results.push((svg, pdf));
        }
        assert_eq!(results[0], results[1], "{name}");
        assert_eq!(case["selected_versions"], serde_json::json!(["1", "1"]));
        let theme = RenderTheme::for_canvas(false);
        let mut rejected = stroke.clone();
        rejected.rendering.as_mut().unwrap().advanced_settings = Some(String::new());
        assert!(
            render::prepare_inkpen2_v1(&rejected, options.inkpen2_profile, theme, scale).is_none()
        );
        rejected = stroke.clone();
        rejected
            .rendering
            .as_mut()
            .unwrap()
            .properties
            .rainbow_effect = true;
        assert!(
            render::prepare_inkpen2_v1(&rejected, options.inkpen2_profile, theme, scale).is_none()
        );
        rejected = stroke.clone();
        rejected.rendering.as_mut().unwrap().style.color_type_raw = Some(1);
        assert!(
            render::prepare_inkpen2_v1(&rejected, options.inkpen2_profile, theme, scale).is_none()
        );
        assert!(render::prepare_inkpen2_v1(&stroke, None, theme, scale).is_none());
    }
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_literal_v1_paired_public_outputs() {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/straightinkpen2-literal-v1-paired-paint-native.json"
    ))
    .unwrap();
    for (name, case) in receipt["cases"].as_object().unwrap() {
        let compressed = base64::engine::general_purpose::STANDARD
            .decode(case["rgba_zlib_base64"].as_str().unwrap())
            .unwrap();
        let mut frame = Vec::new();
        flate2::read::ZlibDecoder::new(compressed.as_slice())
            .read_to_end(&mut frame)
            .unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&frame)),
            case["rgba_sha256"].as_str().unwrap()
        );
        let input = &case["input"];
        let color = u32::from_str_radix(
            case["color_argb"]
                .as_str()
                .unwrap()
                .trim_start_matches("0x"),
            16,
        )
        .unwrap();
        let scale = match case["scale"].as_f64().unwrap() {
            0.5 => render::InkPen2V1OutputScale::Half,
            1.0 => render::InkPen2V1OutputScale::One,
            2.0 => render::InkPen2V1OutputScale::Double,
            _ => panic!("unexpected scale"),
        };
        let mut stroke = inkpen2_color_stroke(color, None);
        stroke.rendering.as_mut().unwrap().advanced_settings = None;
        let size = input["size"].as_f64().unwrap() as f32;
        stroke.pen_width = size;
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(size);
        stroke.points = input["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| Point {
                x: p[0].as_f64().unwrap() + 32.,
                y: p[1].as_f64().unwrap() + 32.,
            })
            .collect();
        stroke.pressures = vec![0.2, 0.4, 0.6, 0.8];
        stroke.timestamps = vec![0, 10, 20, 30];
        stroke.tilts = vec![0.; 4];
        stroke.orientations = vec![0.; 4];
        let options = RenderOptions {
            inkpen2_profile: Some(InkPen2RenderProfile {
                screen_width: 1920,
                screen_height: 1080,
                enhanced_antialias: false,
            }),
            inkpen2_v1_output_scale: Some(scale),
            ..Default::default()
        };
        let mut results = Vec::new();
        for (pen, setting) in [
            ("InkPen2", None),
            ("InkPen2", Some("1;")),
            ("StraightInkPen2", None),
            ("StraightInkPen2", Some("1;")),
        ] {
            let rendering = stroke.rendering.as_mut().unwrap();
            rendering.pen_name = Some(format!("com.samsung.android.sdk.pen.pen.preload.{pen}"));
            rendering.advanced_settings = setting.map(str::to_owned);
            rendering.style.advanced_pen_setting_id = setting.map(|_| 1);
            let prepared = render::prepare_inkpen2_v1(
                &stroke,
                options.inkpen2_profile,
                RenderTheme::for_canvas(false),
                scale,
            )
            .unwrap();
            // Native geometry is captured before the draw translation.
            let mut untranslated = stroke.clone();
            for point in &mut untranslated.points {
                point.x -= 32.;
                point.y -= 32.;
            }
            let geometry = render::prepare_inkpen2_v1(
                &untranslated,
                options.inkpen2_profile,
                RenderTheme::for_canvas(false),
                scale,
            )
            .unwrap();
            let bytes: Vec<u8> = geometry
                .records
                .iter()
                .flat_map(|r| r[..3].iter().flat_map(|f| f.to_le_bytes()))
                .collect();
            assert_eq!(
                format!("{:x}", Sha256::digest(bytes)),
                case["geometry_sha256"].as_str().unwrap(),
                "{name} {setting:?}"
            );
            assert!(!prepared.records.is_empty());
            let mut page = page_with_uncolored_stroke();
            page.width = 128;
            page.height = 96;
            page.objects = vec![stroke.clone().into()];
            let doc = document(page);
            let layout = layout_document(&doc);
            let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 96, false).unwrap();
            let svg = render::DocumentTextCache::default()
                .render_layout_page_scene_requests(
                    &doc,
                    &[request],
                    &options,
                    &render::fonts::FontBook::default(),
                    &mut |_| {},
                )
                .remove(0)
                .page
                .svg;
            let pdf = crate::render_svg_pages_pdf(
                &[crate::RenderedPage::new(0, 128, 96, svg.clone())],
                &Default::default(),
            )
            .unwrap();
            let document_pdf =
                crate::render_document_pdf(&doc, &options, &Default::default()).unwrap();
            results.push((svg, pdf, document_pdf));
        }
        for result in &results[1..] {
            assert_eq!(&results[0], result, "{name}");
        }
        assert_eq!(
            case["selected_versions"],
            serde_json::json!(["1", "1", "1", "1"])
        );
        let theme = RenderTheme::for_canvas(false);
        let mut rejected = stroke.clone();
        rejected.rendering.as_mut().unwrap().advanced_settings = Some(String::new());
        assert!(
            render::prepare_inkpen2_v1(&rejected, options.inkpen2_profile, theme, scale).is_none()
        );
        rejected = stroke.clone();
        rejected
            .rendering
            .as_mut()
            .unwrap()
            .properties
            .rainbow_effect = true;
        assert!(
            render::prepare_inkpen2_v1(&rejected, options.inkpen2_profile, theme, scale).is_none()
        );
        rejected = stroke.clone();
        rejected.rendering.as_mut().unwrap().style.color_type_raw = Some(1);
        assert!(
            render::prepare_inkpen2_v1(&rejected, options.inkpen2_profile, theme, scale).is_none()
        );
        assert!(render::prepare_inkpen2_v1(&stroke, None, theme, scale).is_none());
    }
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_v1_distinct_native_shapes_public_svg() {
    use base64::Engine as _;
    use std::io::Read;
    let receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/inkpen2-null-v1-shapes-paint-native.json"
    ))
    .unwrap();
    let profiles: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/inkpen2-v1-screen-paint-native.json"
    ))
    .unwrap();
    for (name, capture) in receipt["cases"].as_object().unwrap() {
        let input = &capture["input"];
        let mut stroke = inkpen2_color_stroke(0xff33_6699, None);
        stroke.rendering.as_mut().unwrap().advanced_settings = None;
        let size = input["size"].as_f64().unwrap() as f32;
        stroke.pen_width = size;
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(size);
        stroke.points = input["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| Point {
                x: p[0].as_f64().unwrap() + 32.,
                y: p[1].as_f64().unwrap() + 32.,
            })
            .collect();
        stroke.pressures = vec![0.2, 0.4, 0.6, 0.8];
        stroke.timestamps = vec![0, 10, 20, 30];
        stroke.tilts = vec![0.; 4];
        stroke.orientations = vec![0.; 4];
        let mut page = page_with_uncolored_stroke();
        page.width = 128;
        page.height = 96;
        page.objects = vec![stroke.into()];
        let doc = document(page);
        let layout = layout_document(&doc);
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
        let portrait_capture = &profiles["cases"][name]["1080x1920"];
        assert_eq!(
            portrait_capture["geometry_sha256"], capture["geometry_sha256"],
            "{name}"
        );
        assert_eq!(
            portrait_capture["rgba_sha256"], capture["rgba_sha256"],
            "{name}"
        );
        let mut portrait_options = options.clone();
        portrait_options
            .inkpen2_profile
            .as_mut()
            .unwrap()
            .screen_width = 1080;
        portrait_options
            .inkpen2_profile
            .as_mut()
            .unwrap()
            .screen_height = 1920;
        let portrait = render(&mut cache, &portrait_options);
        assert_eq!(actual, portrait, "{name}: public SVG");
        let pdf = |svg: String| {
            crate::render_svg_pages_pdf(
                &[crate::RenderedPage::new(0, 128, 96, svg)],
                &Default::default(),
            )
            .unwrap()
        };
        assert_eq!(pdf(actual.clone()), pdf(portrait), "{name}: public PDF");
        let mut high_options = options.clone();
        high_options.inkpen2_profile.as_mut().unwrap().screen_width = 1440;
        high_options.inkpen2_profile.as_mut().unwrap().screen_height = 2560;
        high_options.inkpen2_v1_output_scale = Some(render::InkPen2V1OutputScale::Half);
        assert_eq!(
            render(&mut cache, &high_options),
            render(&mut cache, &RenderOptions::default()),
            "{name}: 0.5x fallback"
        );
        high_options.inkpen2_v1_output_scale = Some(render::InkPen2V1OutputScale::One);
        let high = render(&mut cache, &high_options);
        let high_capture = &profiles["cases"][name]["1440x2560"];
        let high_compressed = base64::engine::general_purpose::STANDARD
            .decode(high_capture["rgba_zlib_base64"].as_str().unwrap())
            .unwrap();
        let mut high_native = Vec::new();
        flate2::read::ZlibDecoder::new(high_compressed.as_slice())
            .read_to_end(&mut high_native)
            .unwrap();
        let generic = render(&mut cache, &RenderOptions::default());
        if let Some(directory) = std::env::var_os("SDOCX_V1_SHAPE_PDF_CAPTURE") {
            let directory = std::path::Path::new(&directory);
            for (kind, source) in [("profile", &actual), ("high", &high), ("generic", &generic)] {
                let pdf = crate::render_svg_pages_pdf(
                    &[crate::RenderedPage::new(0, 128, 96, source.clone())],
                    &Default::default(),
                )
                .unwrap();
                let path = directory.join(format!("v1-{name}-{kind}.pdf"));
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(path)
                    .unwrap();
                std::io::Write::write_all(&mut file, &pdf).unwrap();
            }
        }
        let compressed = base64::engine::general_purpose::STANDARD
            .decode(capture["rgba_zlib_base64"].as_str().unwrap())
            .unwrap();
        let mut native = Vec::new();
        flate2::read::ZlibDecoder::new(compressed.as_slice())
            .read_to_end(&mut native)
            .unwrap();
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
        let a = error(&actual);
        let g = error(&generic);
        eprintln!("{name}: public={a}, generic={g}");
        assert!(a <= g, "{name}: public={a}, generic={g}");
        let high_error = |source: &str| {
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
                .zip(high_native.as_chunks::<4>().0.iter())
                .map(|(a, b)| u64::from(a[3].abs_diff(b[3])))
                .sum::<u64>()
        };
        let h = high_error(&high);
        let hg = high_error(&generic);
        eprintln!("{name} 1440x2560: public={h}, generic={hg}");
        assert!(h <= hg, "{name}: public={h}, generic={hg}");
        let scales: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../conformance/inkpen2-v1-high-scales-native.json"
        ))
        .unwrap();
        for (scale, key, choice) in [(2.0, "2", render::InkPen2V1OutputScale::Double)] {
            high_options.inkpen2_v1_output_scale = Some(choice);
            let candidate = render(&mut cache, &high_options);
            let capture = &scales["cases"][name][key];
            let compressed = base64::engine::general_purpose::STANDARD
                .decode(capture["rgba_zlib_base64"].as_str().unwrap())
                .unwrap();
            let mut native = Vec::new();
            flate2::read::ZlibDecoder::new(compressed.as_slice())
                .read_to_end(&mut native)
                .unwrap();
            let error = |source: &str| {
                let tree = resvg::usvg::Tree::from_str(source, &Default::default()).unwrap();
                let mut pixmap =
                    resvg::tiny_skia::Pixmap::new((128.0 * scale) as u32, (96.0 * scale) as u32)
                        .unwrap();
                resvg::render(
                    &tree,
                    resvg::tiny_skia::Transform::from_scale(scale as f32, scale as f32),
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
            let (a, g) = (error(&candidate), error(&generic));
            eprintln!("{name} 1440x2560 {key}x: public={a}, generic={g}");
            assert!(a <= g, "{name} {key}: public={a}, generic={g}");
            if let Some(directory) = std::env::var_os("SDOCX_V1_SHAPE_PDF_CAPTURE") {
                for (kind, source) in [("candidate", &candidate), ("generic", &generic)] {
                    let pdf = crate::render_svg_pages_pdf(
                        &[crate::RenderedPage::new(0, 128, 96, source.clone())],
                        &Default::default(),
                    )
                    .unwrap();
                    use std::io::Write as _;
                    let path = std::path::Path::new(&directory)
                        .join(format!("v1-{name}-{key}-{kind}.pdf"));
                    let mut file = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(path)
                        .unwrap();
                    file.write_all(&pdf).unwrap();
                }
            }
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_v1_pressure_and_diagonal_native_pixels() {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/inkpen2-v1-pressure-paint-native.json"
    ))
    .unwrap();
    for (name, capture) in receipt["cases"].as_object().unwrap() {
        let input = &capture["input"];
        let mut stroke = inkpen2_color_stroke(0xff33_6699, None);
        stroke.rendering.as_mut().unwrap().advanced_settings = None;
        let size = input["size"].as_f64().unwrap() as f32;
        stroke.pen_width = size;
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(size);
        stroke.points = input["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| Point {
                x: p[0].as_f64().unwrap() + 32.,
                y: p[1].as_f64().unwrap() + 32.,
            })
            .collect();
        stroke.pressures = input["pressure"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect();
        stroke.timestamps = vec![0, 10, 20, 30];
        stroke.tilts = vec![0.; 4];
        stroke.orientations = vec![0.; 4];
        let mut page = page_with_uncolored_stroke();
        page.width = 128;
        page.height = 96;
        page.objects = vec![stroke.into()];
        let doc = document(page);
        let layout = layout_document(&doc);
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
        let compressed = base64::engine::general_purpose::STANDARD
            .decode(capture["rgba_zlib_base64"].as_str().unwrap())
            .unwrap();
        let mut native = Vec::new();
        flate2::read::ZlibDecoder::new(compressed.as_slice())
            .read_to_end(&mut native)
            .unwrap();
        assert_eq!(
            capture["output_size"],
            serde_json::json!([128, 96]),
            "{name}"
        );
        assert_eq!(native.len(), 128 * 96 * 4, "{name}");
        assert_eq!(
            format!("{:x}", Sha256::digest(&native)),
            capture["rgba_sha256"].as_str().unwrap(),
            "{name}"
        );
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
        eprintln!("{name}: public={a}, generic={g}");
        assert!(a <= 1_500, "{name}: public={a}");
        assert!(a * 4 < g, "{name}: public={a}, generic={g}");
        for source in [&actual, &generic] {
            crate::render_svg_pages_pdf(
                &[crate::RenderedPage::new(0, 128, 96, source.clone())],
                &Default::default(),
            )
            .unwrap();
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_half_grid_mixed_order_exports() {
    use sha2::{Digest, Sha256};
    use std::io::Read;

    for (compressed, expected) in [
        (
            &include_bytes!(
                "../../../../../tools/inkpen2-v1-tablet-half/mixed-scene-order-before.rgba.zlib"
            )[..],
            "ef2d94b172caedab5d4047969a2e74fc71c95a8351e718c1c62cf6d22020576a",
        ),
        (
            &include_bytes!(
                "../../../../../tools/inkpen2-v1-tablet-half/mixed-scene-order-line.rgba.zlib"
            )[..],
            "5dcb9735e677eafac26f0c4a03c1fab2e2d0f29b602ea98fe2f2da7ccac5bf8a",
        ),
        (
            &include_bytes!(
                "../../../../../tools/inkpen2-v1-tablet-half/mixed-scene-order-final.rgba.zlib"
            )[..],
            "77fb3c431261e44d9608c744fe2a09caf0267bb80dda26bd40725d721b7d2234",
        ),
    ] {
        let mut frame = Vec::new();
        flate2::read::ZlibDecoder::new(compressed)
            .read_to_end(&mut frame)
            .unwrap();
        assert_eq!(frame.len(), 64 * 48 * 4);
        assert_eq!(format!("{:x}", Sha256::digest(&frame)), expected);
    }

    let mut strokes = Vec::new();
    for (dx, dy) in [(0., 0.), (4., 2.)] {
        let mut stroke = inkpen2_color_stroke(0xffff0000, None);
        stroke.rendering.as_mut().unwrap().advanced_settings = None;
        stroke.rendering.as_mut().unwrap().tool_type_raw = 3;
        stroke.pen_width = 4.;
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(4.);
        stroke.points = [(0., 0.), (8., 0.), (8., 8.), (0., 8.)]
            .into_iter()
            .map(|(x, y)| Point {
                x: x + 32. + dx,
                y: y + 32. + dy,
            })
            .collect();
        stroke.pressures = vec![0.2, 0.4, 0.6, 0.8];
        stroke.timestamps = vec![0, 10, 20, 30];
        stroke.tilts = vec![0.; 4];
        stroke.orientations = vec![0.; 4];
        stroke.bbox = BoundingBox {
            x_min: -100.,
            y_min: -100.,
            x_max: 200.,
            y_max: 200.,
        };
        strokes.push(stroke);
    }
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
        strokes[0].clone().into(),
        crate::PageElement::Line(line).into(),
        strokes[1].clone().into(),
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
    let pdf = crate::render_document_pdf(&doc, &candidate, &Default::default()).unwrap();
    assert_ne!(
        pdf,
        crate::render_document_pdf(&doc, &ordinary, &Default::default()).unwrap()
    );
}

#[cfg(feature = "serde")]
#[test]
fn inkpen2_half_grid_traversal_budget_fallback() {
    let receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../tools/inkpen2-v1-tablet-half/receipt.json"
    ))
    .unwrap();
    let make = |name: &str, color| {
        let input = &receipt["cases"][name]["input"];
        let mut stroke = inkpen2_color_stroke(color, None);
        stroke.rendering.as_mut().unwrap().advanced_settings = None;
        stroke.rendering.as_mut().unwrap().tool_type_raw = 3;
        stroke.pen_width = input["size"].as_f64().unwrap() as f32;
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(stroke.pen_width);
        stroke.points = input["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| Point {
                x: p[0].as_f64().unwrap() + 32.,
                y: p[1].as_f64().unwrap() + 32.,
            })
            .collect();
        stroke.pressures = input["pressure"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_f64().unwrap())
            .collect();
        stroke.timestamps = vec![0, 10, 20, 30];
        stroke.tilts = vec![0.; 4];
        stroke.orientations = vec![0.; 4];
        stroke
    };
    let first = make("short", 0xffff0000);
    let middle = make("turn", 0xff0000ff);
    let last = make("short", 0xff00ff00);
    let profile = InkPen2RenderProfile {
        screen_width: 1440,
        screen_height: 2560,
        enhanced_antialias: false,
    };
    let theme = RenderTheme::for_canvas(false);
    let count = render::prepare_inkpen2_internal(
        &first,
        Some(profile),
        theme,
        Some(render::InkPen2V1OutputScale::Half),
        true,
    )
    .unwrap()
    .records
    .len();
    assert!(
        render::prepare_inkpen2_internal(
            &middle,
            Some(profile),
            theme,
            Some(render::InkPen2V1OutputScale::Half),
            true
        )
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

#[cfg(all(feature = "pdf", feature = "serde"))]
#[test]
fn inkpen2_half_grid_public_admission_and_fallback() {
    let receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../tools/inkpen2-v1-tablet-half/receipt.json"
    ))
    .unwrap();
    let input = &receipt["cases"]["turn"]["input"];
    let mut stroke = inkpen2_color_stroke(0xff33_6699, None);
    stroke.rendering.as_mut().unwrap().advanced_settings = None;
    stroke.rendering.as_mut().unwrap().tool_type_raw = 3;
    stroke.pen_width = input["size"].as_f64().unwrap() as f32;
    stroke.rendering.as_mut().unwrap().style.pen_size = Some(stroke.pen_width);
    stroke.points = input["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| Point {
            x: p[0].as_f64().unwrap() + 32.,
            y: p[1].as_f64().unwrap() + 32.,
        })
        .collect();
    stroke.pressures = input["pressure"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    stroke.timestamps = vec![0, 10, 20, 30];
    stroke.tilts = vec![0.; 4];
    stroke.orientations = vec![0.; 4];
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

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_v1_tool3_native_alias_exports() {
    let receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../tools/inkpen2-v1-tool3/receipt.json"
    ))
    .unwrap();
    let options = RenderOptions {
        inkpen2_profile: Some(InkPen2RenderProfile {
            screen_width: 1920,
            screen_height: 1080,
            enhanced_antialias: false,
        }),
        inkpen2_v1_output_scale: Some(render::InkPen2V1OutputScale::One),
        ..Default::default()
    };
    for (name, pair) in receipt["cases"].as_object().unwrap() {
        assert_eq!(pair["2"]["geometry_sha256"], pair["3"]["geometry_sha256"]);
        assert_eq!(pair["2"]["rgba_sha256"], pair["3"]["rgba_sha256"]);
        let input = &pair["2"]["input"];
        let mut stroke = inkpen2_color_stroke(0xff33_6699, None);
        stroke.rendering.as_mut().unwrap().advanced_settings = None;
        let size = input["size"].as_f64().unwrap() as f32;
        stroke.pen_width = size;
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(size);
        stroke.points = input["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| Point {
                x: p[0].as_f64().unwrap() + 32.,
                y: p[1].as_f64().unwrap() + 32.,
            })
            .collect();
        stroke.pressures = input["pressure"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect();
        stroke.timestamps = vec![0, 10, 20, 30];
        stroke.tilts = vec![0.; 4];
        stroke.orientations = vec![0.; 4];
        let mut outputs = Vec::new();
        for tool in [2, 3] {
            stroke.rendering.as_mut().unwrap().tool_type_raw = tool;
            assert!(
                render::prepare_inkpen2_v1(
                    &stroke,
                    options.inkpen2_profile,
                    RenderTheme::for_canvas(false),
                    render::InkPen2V1OutputScale::One
                )
                .is_some()
            );
            if tool == 3 {
                stroke.rendering.as_mut().unwrap().advanced_settings = Some("9;".into());
                assert!(
                    render::prepare_inkpen2_v9(
                        &stroke,
                        options.inkpen2_profile,
                        RenderTheme::for_canvas(false)
                    )
                    .is_none()
                );
                stroke.rendering.as_mut().unwrap().advanced_settings = None;
            }
            let mut page = page_with_uncolored_stroke();
            page.width = 128;
            page.height = 96;
            page.objects = vec![stroke.clone().into()];
            let doc = document(page);
            let layout = layout_document(&doc);
            let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 96, false).unwrap();
            let svg = render::DocumentTextCache::default()
                .render_layout_page_scene_requests(
                    &doc,
                    &[request],
                    &options,
                    &render::fonts::FontBook::default(),
                    &mut |_| {},
                )
                .remove(0)
                .page
                .svg;
            let pdf = crate::render_layout_pages_pdf_detailed_with_fonts(
                &doc,
                &layout,
                &[0],
                &options,
                &Default::default(),
                &render::fonts::FontBook::default(),
            )
            .unwrap()
            .bytes;
            if let Some(dir) = std::env::var_os("SDOCX_V1_TOOL3_EXPORT_DIR") {
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("{name}-{tool}.svg")),
                    &svg,
                )
                .unwrap();
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("{name}-{tool}.pdf")),
                    &pdf,
                )
                .unwrap();
            }
            outputs.push((svg, pdf));
        }
        assert_eq!(outputs[0], outputs[1], "{name}");
        if let Some(dir) = std::env::var_os("SDOCX_V1_TOOL3_EXPORT_DIR") {
            let mut page = page_with_uncolored_stroke();
            page.width = 128;
            page.height = 96;
            page.objects = vec![stroke.clone().into()];
            let doc = document(page);
            let layout = layout_document(&doc);
            let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 96, false).unwrap();
            let generic = RenderOptions::default();
            let svg = render::DocumentTextCache::default()
                .render_layout_page_scene_requests(
                    &doc,
                    &[request],
                    &generic,
                    &render::fonts::FontBook::default(),
                    &mut |_| {},
                )
                .remove(0)
                .page
                .svg;
            let pdf = crate::render_layout_pages_pdf_detailed_with_fonts(
                &doc,
                &layout,
                &[0],
                &generic,
                &Default::default(),
                &render::fonts::FontBook::default(),
            )
            .unwrap()
            .bytes;
            std::fs::write(
                std::path::Path::new(&dir).join(format!("{name}-generic.svg")),
                svg,
            )
            .unwrap();
            std::fs::write(
                std::path::Path::new(&dir).join(format!("{name}-generic.pdf")),
                pdf,
            )
            .unwrap();
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_v1_tool3_extended_native_alias_exports() {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    use std::io::Read as _;
    for source in [
        include_str!("../../../../../tools/inkpen2-v1-tool3/extended-receipt.json"),
        include_str!("../../../../../tools/inkpen2-v1-landscape/receipt.json"),
    ] {
        let receipt: serde_json::Value = serde_json::from_str(source).unwrap();
        if receipt["cases"]["landscape1"].is_object() {
            for scale in [1, 2] {
                let portrait = &receipt["cases"][format!("portrait{scale}")]["pair"]["2"];
                let landscape = &receipt["cases"][format!("landscape{scale}")]["pair"]["2"];
                assert_eq!(portrait["geometry_hex"], landscape["geometry_hex"]);
                assert_eq!(portrait["rgba_sha256"], landscape["rgba_sha256"]);
            }
        }
        for (name, case) in receipt["cases"].as_object().unwrap() {
            let pair = &case["pair"];
            let mut frames = Vec::new();
            let mut geometries = Vec::new();
            for tool in ["2", "3"] {
                let capture = &pair[tool];
                let hex = capture["geometry_hex"].as_str().unwrap();
                let geometry: Vec<u8> = hex
                    .as_bytes()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|digits| {
                        u8::from_str_radix(std::str::from_utf8(digits).unwrap(), 16).unwrap()
                    })
                    .collect();
                assert_eq!(hex.len() % 2, 0);
                assert_eq!(
                    format!("{:x}", Sha256::digest(&geometry)),
                    capture["geometry_sha256"].as_str().unwrap(),
                    "{name} tool {tool}"
                );
                let compressed = base64::engine::general_purpose::STANDARD
                    .decode(capture["rgba_zlib_base64"].as_str().unwrap())
                    .unwrap();
                let mut frame = Vec::new();
                flate2::read::ZlibDecoder::new(compressed.as_slice())
                    .read_to_end(&mut frame)
                    .unwrap();
                assert_eq!(capture["output_size"], serde_json::json!([128, 96]));
                assert_eq!(frame.len(), 128 * 96 * 4);
                assert_eq!(
                    format!("{:x}", Sha256::digest(&frame)),
                    capture["rgba_sha256"].as_str().unwrap(),
                    "{name} tool {tool}"
                );
                frames.push(frame);
                geometries.push(geometry);
            }
            assert_eq!(geometries[0], geometries[1], "{name}");
            assert_eq!(frames[0], frames[1], "{name}");
            let input = &receipt["input"];
            let scale = match case["scale"].as_f64().unwrap() {
                0.5 => render::InkPen2V1OutputScale::Half,
                1.0 => render::InkPen2V1OutputScale::One,
                2.0 => render::InkPen2V1OutputScale::Double,
                _ => unreachable!(),
            };
            let options = RenderOptions {
                inkpen2_profile: Some(InkPen2RenderProfile {
                    screen_width: case["profile"][0].as_u64().unwrap() as u32,
                    screen_height: case["profile"][1].as_u64().unwrap() as u32,
                    enhanced_antialias: false,
                }),
                inkpen2_v1_output_scale: Some(scale),
                ..Default::default()
            };
            let mut stroke = inkpen2_color_stroke(0xff33_6699, None);
            stroke.rendering.as_mut().unwrap().advanced_settings =
                (case["setting"] == "1").then(|| "1;".into());
            stroke.rendering.as_mut().unwrap().pen_name = Some(format!(
                "com.samsung.android.sdk.pen.pen.preload.{}",
                case["pen"].as_str().unwrap()
            ));
            let size = input["size"].as_f64().unwrap() as f32;
            stroke.pen_width = size;
            stroke.rendering.as_mut().unwrap().style.pen_size = Some(size);
            stroke.points = input["points"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| Point {
                    x: p[0].as_f64().unwrap() + 32.,
                    y: p[1].as_f64().unwrap() + 32.,
                })
                .collect();
            stroke.pressures = input["pressure"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            stroke.timestamps = vec![0, 10, 20, 30];
            stroke.tilts = vec![0.; 4];
            stroke.orientations = vec![0.; 4];
            if name.starts_with("landscape") {
                assert!(
                    render::prepare_inkpen2_v1(
                        &stroke,
                        options.inkpen2_profile,
                        RenderTheme::for_canvas(false),
                        render::InkPen2V1OutputScale::Half,
                    )
                    .is_none()
                );
                let mut unsupported = stroke.clone();
                unsupported.rendering.as_mut().unwrap().advanced_settings = Some("1;".into());
                assert!(
                    render::prepare_inkpen2_v1(
                        &unsupported,
                        options.inkpen2_profile,
                        RenderTheme::for_canvas(false),
                        scale
                    )
                    .is_some()
                );
                unsupported.rendering.as_mut().unwrap().advanced_settings = None;
                unsupported.rendering.as_mut().unwrap().pen_name =
                    Some("com.samsung.android.sdk.pen.pen.preload.StraightInkPen2".into());
                assert!(
                    render::prepare_inkpen2_v1(
                        &unsupported,
                        options.inkpen2_profile,
                        RenderTheme::for_canvas(false),
                        scale
                    )
                    .is_some()
                );
                unsupported.rendering.as_mut().unwrap().pen_name =
                    Some("com.samsung.android.sdk.pen.pen.preload.InkPen2".into());
                unsupported.rendering.as_mut().unwrap().advanced_settings = Some("9;".into());
                assert!(
                    render::prepare_inkpen2_v9(
                        &unsupported,
                        options.inkpen2_profile,
                        RenderTheme::for_canvas(false)
                    )
                    .is_some()
                );
            }
            let mut outputs = Vec::new();
            for tool in [2, 3] {
                stroke.rendering.as_mut().unwrap().tool_type_raw = tool;
                assert!(
                    render::prepare_inkpen2_v1(
                        &stroke,
                        options.inkpen2_profile,
                        RenderTheme::for_canvas(false),
                        scale
                    )
                    .is_some()
                );
                let mut page = page_with_uncolored_stroke();
                page.width = 128;
                page.height = 96;
                page.objects = vec![stroke.clone().into()];
                let doc = document(page);
                let layout = layout_document(&doc);
                let request =
                    render::PageSceneRequest::sliced(&layout.pages[0], 0, 96, false).unwrap();
                let svg = render::DocumentTextCache::default()
                    .render_layout_page_scene_requests(
                        &doc,
                        &[request],
                        &options,
                        &render::fonts::FontBook::default(),
                        &mut |_| {},
                    )
                    .remove(0)
                    .page
                    .svg;
                let pdf = crate::render_layout_pages_pdf_detailed_with_fonts(
                    &doc,
                    &layout,
                    &[0],
                    &options,
                    &Default::default(),
                    &render::fonts::FontBook::default(),
                )
                .unwrap()
                .bytes;
                if let Some(dir) = std::env::var_os("SDOCX_V1_TOOL3_EXTENDED_EXPORT_DIR") {
                    std::fs::write(
                        std::path::Path::new(&dir).join(format!("{name}-{tool}.svg")),
                        &svg,
                    )
                    .unwrap();
                    std::fs::write(
                        std::path::Path::new(&dir).join(format!("{name}-{tool}.pdf")),
                        &pdf,
                    )
                    .unwrap();
                }
                outputs.push((svg, pdf));
            }
            assert_eq!(outputs[0], outputs[1], "{name}");
            if let Some(dir) = std::env::var_os("SDOCX_V1_TOOL3_EXTENDED_EXPORT_DIR") {
                let mut page = page_with_uncolored_stroke();
                page.width = 128;
                page.height = 96;
                page.objects = vec![stroke.clone().into()];
                let doc = document(page);
                let layout = layout_document(&doc);
                let request =
                    render::PageSceneRequest::sliced(&layout.pages[0], 0, 96, false).unwrap();
                let generic = RenderOptions::default();
                let svg = render::DocumentTextCache::default()
                    .render_layout_page_scene_requests(
                        &doc,
                        &[request],
                        &generic,
                        &render::fonts::FontBook::default(),
                        &mut |_| {},
                    )
                    .remove(0)
                    .page
                    .svg;
                let pdf = crate::render_layout_pages_pdf_detailed_with_fonts(
                    &doc,
                    &layout,
                    &[0],
                    &generic,
                    &Default::default(),
                    &render::fonts::FontBook::default(),
                )
                .unwrap()
                .bytes;
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("{name}-generic.svg")),
                    svg,
                )
                .unwrap();
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("{name}-generic.pdf")),
                    pdf,
                )
                .unwrap();
            }
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_v1_landscape_expanded_exports() {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    use std::io::Read as _;
    for source in [include_str!(
        "../../../../../tools/inkpen2-v1-landscape-expanded/receipt.json"
    )] {
        let receipt: serde_json::Value = serde_json::from_str(source).unwrap();
        for (name, case) in receipt["cases"].as_object().unwrap() {
            let pair = &case["pair"];
            let mut frames = Vec::new();
            let mut geometries = Vec::new();
            for tool in ["portrait", "landscape"] {
                let capture = &pair[tool];
                let hex = capture["geometry_hex"].as_str().unwrap();
                let geometry: Vec<u8> = hex
                    .as_bytes()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|digits| {
                        u8::from_str_radix(std::str::from_utf8(digits).unwrap(), 16).unwrap()
                    })
                    .collect();
                assert_eq!(hex.len() % 2, 0);
                assert_eq!(
                    format!("{:x}", Sha256::digest(&geometry)),
                    capture["geometry_sha256"].as_str().unwrap(),
                    "{name} tool {tool}"
                );
                let compressed = base64::engine::general_purpose::STANDARD
                    .decode(capture["rgba_zlib_base64"].as_str().unwrap())
                    .unwrap();
                let mut frame = Vec::new();
                flate2::read::ZlibDecoder::new(compressed.as_slice())
                    .read_to_end(&mut frame)
                    .unwrap();
                assert_eq!(capture["output_size"], serde_json::json!([128, 96]));
                assert_eq!(frame.len(), 128 * 96 * 4);
                assert_eq!(
                    format!("{:x}", Sha256::digest(&frame)),
                    capture["rgba_sha256"].as_str().unwrap(),
                    "{name} tool {tool}"
                );
                frames.push(frame);
                geometries.push(geometry);
            }
            assert_eq!(geometries[0], geometries[1], "{name}");
            assert_eq!(frames[0], frames[1], "{name}");
            let input = &receipt["paths"][case["path"].as_str().unwrap()];
            let scale = match case["scale"].as_f64().unwrap() {
                0.5 => render::InkPen2V1OutputScale::Half,
                1.0 => render::InkPen2V1OutputScale::One,
                2.0 => render::InkPen2V1OutputScale::Double,
                _ => unreachable!(),
            };
            let options = RenderOptions {
                inkpen2_profile: Some(InkPen2RenderProfile {
                    screen_width: 2560,
                    screen_height: 1440,
                    enhanced_antialias: false,
                }),
                inkpen2_v1_output_scale: Some(scale),
                ..Default::default()
            };
            let mut stroke = inkpen2_color_stroke(0xff33_6699, None);
            stroke.rendering.as_mut().unwrap().advanced_settings =
                (case["setting"] == "1").then(|| "1;".into());
            stroke.rendering.as_mut().unwrap().pen_name = Some(format!(
                "com.samsung.android.sdk.pen.pen.preload.{}",
                case["pen"].as_str().unwrap()
            ));
            let size = 4.0;
            stroke.pen_width = size;
            stroke.rendering.as_mut().unwrap().style.pen_size = Some(size);
            stroke.points = input["points"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| Point {
                    x: p[0].as_f64().unwrap() + 32.,
                    y: p[1].as_f64().unwrap() + 32.,
                })
                .collect();
            stroke.pressures = input["pressure"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            stroke.timestamps = vec![0, 10, 20, 30];
            stroke.tilts = vec![0.; 4];
            stroke.orientations = vec![0.; 4];
            let mut outputs = Vec::new();
            for tool in [2, 3] {
                stroke.rendering.as_mut().unwrap().tool_type_raw = tool;
                assert!(
                    render::prepare_inkpen2_v1(
                        &stroke,
                        options.inkpen2_profile,
                        RenderTheme::for_canvas(false),
                        scale
                    )
                    .is_some()
                );
                let mut page = page_with_uncolored_stroke();
                page.width = 128;
                page.height = 96;
                page.objects = vec![stroke.clone().into()];
                let doc = document(page);
                let layout = layout_document(&doc);
                let request =
                    render::PageSceneRequest::sliced(&layout.pages[0], 0, 96, false).unwrap();
                let svg = render::DocumentTextCache::default()
                    .render_layout_page_scene_requests(
                        &doc,
                        &[request],
                        &options,
                        &render::fonts::FontBook::default(),
                        &mut |_| {},
                    )
                    .remove(0)
                    .page
                    .svg;
                let pdf = crate::render_layout_pages_pdf_detailed_with_fonts(
                    &doc,
                    &layout,
                    &[0],
                    &options,
                    &Default::default(),
                    &render::fonts::FontBook::default(),
                )
                .unwrap()
                .bytes;
                if let Some(dir) = std::env::var_os("SDOCX_V1_LANDSCAPE_EXPANDED_EXPORT_DIR") {
                    std::fs::write(
                        std::path::Path::new(&dir).join(format!("{name}-{tool}.svg")),
                        &svg,
                    )
                    .unwrap();
                    std::fs::write(
                        std::path::Path::new(&dir).join(format!("{name}-{tool}.pdf")),
                        &pdf,
                    )
                    .unwrap();
                }
                outputs.push((svg, pdf));
            }
            assert_eq!(outputs[0], outputs[1], "{name}");
            if let Some(dir) = std::env::var_os("SDOCX_V1_LANDSCAPE_EXPANDED_EXPORT_DIR") {
                let mut page = page_with_uncolored_stroke();
                page.width = 128;
                page.height = 96;
                page.objects = vec![stroke.clone().into()];
                let doc = document(page);
                let layout = layout_document(&doc);
                let request =
                    render::PageSceneRequest::sliced(&layout.pages[0], 0, 96, false).unwrap();
                let generic = RenderOptions::default();
                let svg = render::DocumentTextCache::default()
                    .render_layout_page_scene_requests(
                        &doc,
                        &[request],
                        &generic,
                        &render::fonts::FontBook::default(),
                        &mut |_| {},
                    )
                    .remove(0)
                    .page
                    .svg;
                let pdf = crate::render_layout_pages_pdf_detailed_with_fonts(
                    &doc,
                    &layout,
                    &[0],
                    &generic,
                    &Default::default(),
                    &render::fonts::FontBook::default(),
                )
                .unwrap()
                .bytes;
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("{name}-generic.svg")),
                    svg,
                )
                .unwrap();
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("{name}-generic.pdf")),
                    pdf,
                )
                .unwrap();
            }
        }
    }
}
