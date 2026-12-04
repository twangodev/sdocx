use super::sha256_hex;
use crate::render::{
    self, RenderOptions, RenderTheme, render_document_svg, render_layout_page_replay_svg,
    render_layout_page_svg,
};
use crate::{BoundingBox, Color, Document, Point, Stroke, layout_document};

#[test]
fn saved_v2_tool0_matches_native_and_tool2_exports() {
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = (0..5)
        .map(|i| Point {
            x: 128.453125 + i as f64 * 3.0,
            y: 128.515625 + (i * i) as f64 * 0.5,
        })
        .collect();
    stroke.pressures = vec![0.3; 5];
    stroke.tilts = vec![0.12; 5];
    stroke.orientations = vec![0.2; 5];
    stroke.timestamps = vec![300, 315, 330, 345, 360];
    stroke.rendering.as_mut().unwrap().tool_type_raw = 0;
    stroke.rendering.as_mut().unwrap().style.color_argb = Some(0xff44aaee);
    let sampled = crate::ink::airbrush::saved_v2_from_stroke(stroke).unwrap();
    let stream: String = sampled
        .rows
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let evidence: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/airbrush-tool023-probe-native.json"
    ))
    .unwrap();
    assert_eq!(stream, evidence["curved_stream_hex"].as_str().unwrap());
    let mut unsupported = stroke.clone();
    unsupported.rendering.as_mut().unwrap().advanced_settings = Some("2;".into());
    let literal = crate::ink::airbrush::saved_v2_from_stroke(&unsupported).unwrap();
    assert_eq!(literal.rows, sampled.rows);
    unsupported.rendering.as_mut().unwrap().advanced_settings = None;
    assert!(
        crate::ink::airbrush::saved_from_stroke(
            &unsupported,
            crate::ink::airbrush::SavedVersion::V1
        )
        .is_some()
    );
    let mut other = document.clone();
    other.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .tool_type_raw = 4;
    assert!(
        crate::ink::airbrush::saved_v2_from_stroke(other.pages[0].strokes().next().unwrap())
            .is_none()
    );
    other.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .tool_type_raw = 2;
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let page = |doc: &Document| {
        let layout = layout_document(doc);
        render_layout_page_svg(doc, &layout, 0, &options).unwrap()
    };
    let first = page(&document);
    let second = page(&other);
    assert_eq!(first.svg, second.svg);
    #[cfg(feature = "pdf")]
    {
        let scene = |doc: &Document| {
            let layout = layout_document(doc);
            let request =
                render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
            render::DocumentTextCache::default()
                .render_layout_page_scene_requests(
                    doc,
                    &[request],
                    &options,
                    &render::fonts::FontBook::default(),
                    &mut |_| {},
                )
                .remove(0)
        };
        let first = scene(&document);
        let second = scene(&other);
        let tree =
            resvg::usvg::Tree::from_str(&first.page.svg, &resvg::usvg::Options::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        let bottom_up = pixmap
            .data()
            .as_chunks::<{ 256 * 4 }>()
            .0
            .iter()
            .rev()
            .flatten()
            .copied()
            .collect::<Vec<_>>();
        assert_eq!(
            sha256_hex(&bottom_up),
            "2d5ceec07d29c5fe44b79bc73610891c468857d6c5e97a40bf65f7e6d045e3cb"
        );
        let pdf = |scene| {
            crate::pdf::render_scenes_pdf_with_progress(
                std::slice::from_ref(scene),
                &crate::PdfOptions::default(),
                &mut |_| {},
            )
            .unwrap()
        };
        assert_eq!(pdf(&first), pdf(&second));
    }
}

#[test]
fn saved_v2_tool1_native_motion_exports() {
    let evidence: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/airbrush-tool-motion-native.json"
    ))
    .unwrap();
    let case = &evidence["cases"][0];
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = (0..5)
        .map(|i| Point {
            x: 128.453125 + i as f64 * 3.0,
            y: 128.515625 + (i * i) as f64 * 0.5,
        })
        .collect();
    stroke.pressures = vec![0.3; 5];
    stroke.tilts = vec![0.12; 5];
    stroke.orientations = vec![0.2; 5];
    stroke.timestamps = vec![300, 315, 330, 345, 360];
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.tool_type_raw = 1;
    rendering.style.color_argb = Some(0xff44aaee);
    let sampled = crate::ink::airbrush::saved_v2_from_stroke(stroke).unwrap();
    let hex: String = sampled
        .rows
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(hex, case["stream_hex"].as_str().unwrap());
    let mut unsupported = stroke.clone();
    unsupported.rendering.as_mut().unwrap().advanced_settings = Some("2;".into());
    let alias_sampled = crate::ink::airbrush::saved_v2_from_stroke(&unsupported).unwrap();
    assert_eq!(alias_sampled.rows, sampled.rows);
    let matrix: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/airbrush-tool1-matrix-native.json"
    ))
    .unwrap();
    assert_eq!(matrix["cases"][2]["stream_hex"], case["stream_hex"]);
    assert_eq!(
        matrix["cases"][2]["frame"]["sha256"],
        case["frame"]["sha256"]
    );
    let tool3: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/airbrush-tool3-matrix-native.json"
    ))
    .unwrap();
    for (index, size, color, tool) in [
        (0, 8.75, 0x8044ee11, 1),
        (1, 2.25, 0xffdf2255, 1),
        (0, 8.75, 0x8044ee11, 3),
        (1, 2.25, 0xffdf2255, 3),
        (2, 3.144, 0xff44aaee, 3),
    ] {
        let mut probe = stroke.clone();
        probe.points = (0..5)
            .map(|i| {
                if index == 0 {
                    Point {
                        x: 128.453125 + i as f64 * 4.0,
                        y: 128.515625 + (i % 2) as f64 * 7.0,
                    }
                } else if index == 1 {
                    Point {
                        x: 128.453125 - i as f64 * 2.5,
                        y: 128.515625 - i as f64 * 1.25,
                    }
                } else {
                    Point {
                        x: 128.453125 + i as f64 * 3.0,
                        y: 128.515625 + (i * i) as f64 * 0.5,
                    }
                }
            })
            .collect();
        let rendering = probe.rendering.as_mut().unwrap();
        rendering.style.pen_size = Some(size);
        rendering.style.color_argb = Some(color);
        rendering.tool_type_raw = tool;
        if index == 2 {
            rendering.advanced_settings = Some("2;".into());
        }
        let output = crate::ink::airbrush::saved_v2_from_stroke(&probe).unwrap();
        let hex: String = output
            .rows
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            hex,
            matrix["cases"][index]["stream_hex"].as_str().unwrap(),
            "tool-1 matrix case {index}"
        );
        if tool == 3 {
            let bytes = output
                .rows
                .iter()
                .flatten()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<_>>();
            assert_eq!(
                sha256_hex(&bytes),
                tool3["cases"][index]["stream_sha256"].as_str().unwrap()
            );
            assert_eq!(tool3["cases"][index]["selected_profile"], 2);
        }
        #[cfg(feature = "pdf")]
        {
            let mut probe_document = public_airbrush_v2_document();
            *probe_document.pages[0].strokes_mut().next().unwrap() = probe;
            let probe_layout = layout_document(&probe_document);
            let options = RenderOptions {
                airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
                ..RenderOptions::default()
            };
            let request =
                render::PageSceneRequest::sliced(&probe_layout.pages[0], 0, 256, false).unwrap();
            let mut cache = render::DocumentTextCache::default();
            let scene = cache
                .render_layout_page_scene_requests(
                    &probe_document,
                    &[request],
                    &options,
                    &render::fonts::FontBook::default(),
                    &mut |_| {},
                )
                .remove(0);
            if tool == 3 {
                let mut reference = probe_document.clone();
                reference.pages[0]
                    .strokes_mut()
                    .next()
                    .unwrap()
                    .rendering
                    .as_mut()
                    .unwrap()
                    .tool_type_raw = 1;
                let reference_layout = layout_document(&reference);
                let reference_request =
                    render::PageSceneRequest::sliced(&reference_layout.pages[0], 0, 256, false)
                        .unwrap();
                let reference_scene = cache
                    .render_layout_page_scene_requests(
                        &reference,
                        &[reference_request],
                        &options,
                        &render::fonts::FontBook::default(),
                        &mut |_| {},
                    )
                    .remove(0);
                assert_eq!(scene.page.svg, reference_scene.page.svg);
                let pdf = |value| {
                    crate::pdf::render_scenes_pdf_with_progress(
                        std::slice::from_ref(value),
                        &crate::PdfOptions::default(),
                        &mut |_| {},
                    )
                    .unwrap()
                };
                assert_eq!(pdf(&scene), pdf(&reference_scene));
            }
            let tree =
                resvg::usvg::Tree::from_str(&scene.page.svg, &resvg::usvg::Options::default())
                    .unwrap();
            let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::identity(),
                &mut pixmap.as_mut(),
            );
            let bottom_up = pixmap
                .data()
                .as_chunks::<{ 256 * 4 }>()
                .0
                .iter()
                .rev()
                .flatten()
                .copied()
                .collect::<Vec<_>>();
            if index == 2 {
                assert_eq!(
                    tool3["cases"][index]["frame_sha256"],
                    case["frame"]["sha256"]
                );
            } else {
                assert_eq!(
                    sha256_hex(&bottom_up),
                    if tool == 3 {
                        tool3["cases"][index]["frame_sha256"].as_str().unwrap()
                    } else {
                        matrix["cases"][index]["frame"]["sha256"].as_str().unwrap()
                    },
                    "tool-{tool} matrix case {index} native frame"
                );
            }
        }
    }
    unsupported.rendering.as_mut().unwrap().advanced_settings = None;
    assert!(
        crate::ink::airbrush::saved_from_stroke(
            &unsupported,
            crate::ink::airbrush::SavedVersion::V1
        )
        .is_none()
    );
    unsupported.rendering.as_mut().unwrap().advanced_settings = Some(String::new());
    unsupported
        .rendering
        .as_mut()
        .unwrap()
        .properties
        .fixed_width = true;
    assert!(crate::ink::airbrush::saved_v2_from_stroke(&unsupported).is_none());
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let layout = layout_document(&document);
    let page = render_layout_page_svg(&document, &layout, 0, &options).unwrap();
    let default_page =
        render_layout_page_svg(&document, &layout, 0, &RenderOptions::default()).unwrap();
    assert_ne!(page.svg, default_page.svg);
    let mut alias_document = document.clone();
    alias_document.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = Some("2;".into());
    let alias_layout = layout_document(&alias_document);
    let alias_page = render_layout_page_svg(&alias_document, &alias_layout, 0, &options).unwrap();
    assert_eq!(page.svg, alias_page.svg);
    #[cfg(feature = "pdf")]
    {
        let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
        let mut cache = render::DocumentTextCache::default();
        let scene = cache
            .render_layout_page_scene_requests(
                &document,
                &[request],
                &options,
                &render::fonts::FontBook::default(),
                &mut |_| {},
            )
            .remove(0);
        let pdf = crate::pdf::render_scenes_pdf_with_progress(
            std::slice::from_ref(&scene),
            &crate::PdfOptions::default(),
            &mut |_| {},
        )
        .unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        let parsed_pdf = lopdf::Document::load_mem(&pdf).unwrap();
        let functions: Vec<_> = parsed_pdf
            .objects
            .values()
            .filter_map(|object| {
                let dict = object.as_dict().ok()?;
                (dict.get(b"FunctionType").ok() == Some(&lopdf::Object::Integer(2)))
                    .then(|| format!("{dict:?}"))
            })
            .collect();
        assert!(!functions.is_empty());
        let unique: std::collections::HashSet<_> = functions.iter().collect();
        assert_eq!(
            functions.len(),
            unique.len(),
            "AirBrush gradient functions should be reused in the exported PDF"
        );
        let alias_request =
            render::PageSceneRequest::sliced(&alias_layout.pages[0], 0, 256, false).unwrap();
        let mut alias_cache = render::DocumentTextCache::default();
        let alias_scene = alias_cache
            .render_layout_page_scene_requests(
                &alias_document,
                &[alias_request],
                &options,
                &render::fonts::FontBook::default(),
                &mut |_| {},
            )
            .remove(0);
        let alias_pdf = crate::pdf::render_scenes_pdf_with_progress(
            std::slice::from_ref(&alias_scene),
            &crate::PdfOptions::default(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(pdf, alias_pdf);
        let tree =
            resvg::usvg::Tree::from_str(&scene.page.svg, &resvg::usvg::Options::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        let mut native = vec![0_u8; 256 * 256 * 4];
        for pixel in case["frame"]["nonzero_top_left_pixels"].as_array().unwrap() {
            let x = pixel[0].as_u64().unwrap() as usize;
            let y = pixel[1].as_u64().unwrap() as usize;
            for channel in 0..4 {
                native[(y * 256 + x) * 4 + channel] = pixel[2][channel].as_u64().unwrap() as u8;
            }
        }
        let error: usize = (120..155)
            .flat_map(|y| (120..155).flat_map(move |x| (0..4).map(move |c| (y * 256 + x) * 4 + c)))
            .map(|i| pixmap.data()[i].abs_diff(native[i]) as usize)
            .sum();
        assert!(
            error <= 12,
            "SVG versus native RGBA absolute error: {error}"
        );
    }
}

fn public_airbrush_v2_document() -> Document {
    let mut document = crate::parse_bytes(include_bytes!(
        "../../../tests/assets/chinesebrush/synthetic_v3.sdocx"
    ))
    .unwrap();
    let mut stroke = document.pages[0].strokes().next().unwrap().clone();
    stroke.points = vec![
        Point { x: 1.0, y: -2.0 },
        Point { x: 3.0, y: 1.0 },
        Point { x: 6.0, y: 4.0 },
    ];
    stroke.pressures = vec![0.3, 0.6, 0.85];
    stroke.timestamps = vec![300, 315, 340];
    stroke.tilts = vec![0.12, 0.32, 0.55];
    stroke.orientations = vec![0.2, 0.35, 0.55];
    stroke.color = None;
    stroke.pen_width = 3.144;
    stroke.bbox = BoundingBox {
        x_min: 1.0,
        y_min: -2.0,
        x_max: 6.0,
        y_max: 4.0,
    };
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.AirBrushPen".into());
    rendering.advanced_settings = Some(String::new());
    rendering.tool_type_raw = 2;
    rendering.properties.compressed = true;
    rendering.properties.replay_only = false;
    rendering.properties.eraser = false;
    rendering.properties.fixed_width = false;
    rendering.properties.top_layer_pen = false;
    rendering.properties.alpha_lock = false;
    rendering.properties.fixed_opacity = false;
    rendering.properties.rainbow_effect = false;
    rendering.properties.straighten = false;
    rendering.properties.reveal_mode = false;
    rendering.style.pen_size = Some(3.144);
    rendering.style.color_argb = Some(0xff6c_dd8f);
    rendering.style.stroke_type_raw = Some(0);
    rendering.style.color_type_raw = Some(0);
    let page = &mut document.pages[0];
    page.width = 256;
    page.height = 256;
    page.background_color = None;
    page.objects = vec![stroke.into()];
    document.metadata.dark_mode_compatibility = Some(false);
    document
}

#[test]
fn airbrush_converted_trajectory_capture_preserves_source_and_frame() {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    use std::io::Read as _;

    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/airbrush-v1-curved-export-control.json"
    ))
    .unwrap();
    let receipt: serde_json::Value =
        serde_json::from_str(fixture["converted_trajectory_original"].as_str().unwrap()).unwrap();
    let source = include_bytes!("../../../../../tools/marker2-note-v306/receipt.json");
    assert_eq!(
        format!("{:x}", Sha256::digest(source)),
        receipt["source_sha256"]
    );
    let source: serde_json::Value = serde_json::from_slice(source).unwrap();
    let decode_hex = |s: &str| -> Vec<u8> {
        s.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    };
    let actual_points = decode_hex(receipt["input"]["points"]["data_hex"].as_str().unwrap());
    let expected_points: Vec<u8> = source["input"]["points_f32_bits"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|point| point.as_array().unwrap().iter())
        .flat_map(|coordinate| {
            let bits = decode_hex(coordinate.as_str().unwrap());
            let value = f32::from_le_bytes(bits.try_into().unwrap());
            (value + 100.).to_le_bytes()
        })
        .collect();
    assert_eq!(actual_points, expected_points);
    assert_eq!(actual_points.len() / 8, 57);
    assert_eq!(
        decode_hex(receipt["vector_hex"].as_str().unwrap()).len(),
        19 * 16
    );
    let compressed = base64::engine::general_purpose::STANDARD
        .decode(receipt["frame"]["data_base64"].as_str().unwrap())
        .unwrap();
    let mut frame = Vec::new();
    flate2::read::ZlibDecoder::new(compressed.as_slice())
        .read_to_end(&mut frame)
        .unwrap();
    assert_eq!(frame.len(), 256 * 256 * 4);
    assert_eq!(
        format!("{:x}", Sha256::digest(&frame)),
        receipt["frame"]["sha256"]
    );
}

#[test]
fn saved_v1_airbrush_tool_matrix_matches_native_vectors() {
    use sha2::{Digest, Sha256};
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/airbrush-v1-curved-export-control.json"
    ))
    .unwrap();
    let native: serde_json::Value =
        serde_json::from_str(fixture["tool_matrix_original"].as_str().unwrap()).unwrap();
    let input = &fixture["input"];
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = input["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| Point {
            x: p[0].as_f64().unwrap(),
            y: p[1].as_f64().unwrap(),
        })
        .collect();
    stroke.pressures = input["pressure"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    stroke.tilts = input["tilt"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    stroke.orientations = input["orientation"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    stroke.timestamps = input["timestamps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect();
    stroke.pen_width = input["size"].as_f64().unwrap() as f32;
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.advanced_settings = None;
    rendering.style.pen_size = Some(stroke.pen_width);
    rendering.style.color_argb = Some(0x8044ee11);
    for tool in [0, 1, 2, 3] {
        stroke.rendering.as_mut().unwrap().tool_type_raw = tool;
        let output =
            crate::ink::airbrush::saved_from_stroke(stroke, crate::ink::airbrush::SavedVersion::V1);
        if tool == 1 {
            assert!(output.is_none());
            continue;
        }
        let output = output.unwrap();
        let bytes: Vec<u8> = output
            .rows
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let case = &native["cases"][tool.to_string()];
        assert_eq!(
            output.rows.len() as u64,
            case["producer_record_count"].as_u64().unwrap()
        );
        assert_eq!(
            format!("{:x}", Sha256::digest(&bytes)),
            case["producer_vector_sha256"]
        );
    }
    assert_ne!(
        native["cases"]["1"]["producer_vector_sha256"],
        native["cases"]["2"]["producer_vector_sha256"]
    );
}

#[test]
fn saved_v1_profile_keeps_unsupported_fallbacks() {
    let mut document = public_airbrush_v2_document();
    document.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = None;
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV1),
        ..RenderOptions::default()
    };
    let default = RenderOptions::default();
    let svg = |doc: &Document, opts: &RenderOptions| render_document_svg(doc, opts).remove(0).svg;
    assert!(svg(&document, &options).contains("data:image/png;base64,"));
    for setting in ["", "2;", "3;"] {
        document.pages[0]
            .strokes_mut()
            .next()
            .unwrap()
            .rendering
            .as_mut()
            .unwrap()
            .advanced_settings = Some(setting.into());
        assert_eq!(
            svg(&document, &options),
            svg(&document, &default),
            "setting {setting:?}"
        );
    }

    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.rendering.as_mut().unwrap().advanced_settings = None;
    stroke.points = vec![
        Point {
            x: 128.453125,
            y: 128.515625
        };
        5
    ];
    stroke.pressures = vec![0.3; 5];
    stroke.tilts = vec![0.12; 5];
    stroke.orientations = vec![0.2; 5];
    stroke.timestamps = vec![300, 315, 330, 345, 360];
    let mut empty = document.clone();
    empty.pages[0].objects.clear();
    for size in [3.144, 8.0] {
        document.pages[0]
            .strokes_mut()
            .next()
            .unwrap()
            .rendering
            .as_mut()
            .unwrap()
            .style
            .pen_size = Some(size);
        assert_eq!(svg(&document, &options), svg(&empty, &options));
        assert_ne!(svg(&document, &options), svg(&document, &default));
        let layout = layout_document(&document);
        let replay = render_layout_page_replay_svg(&document, &layout, 0, &options).unwrap();
        assert!(!replay.svg.contains("data-replay-part"));
        assert!(!replay.svg.contains("data:image/png;base64,"));
    }
    document.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = Some(String::new());
    assert_eq!(svg(&document, &options), svg(&document, &default));
    document.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = None;
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points.truncate(3);
    stroke.pressures.truncate(3);
    stroke.tilts.truncate(3);
    stroke.orientations.truncate(3);
    stroke.timestamps.truncate(3);
    assert!(
        svg(&document, &options).contains("data:image/png;base64,"),
        "native three-point stationary stroke emits one stamp"
    );
}

#[test]
fn saved_v1_public_replay_uses_native_curve_boundaries() {
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = [(0., 0.), (8., 5.), (16., 0.), (24., -5.), (32., 0.)]
        .map(|(x, y)| Point { x, y })
        .into();
    stroke.pressures = vec![0.3; 5];
    stroke.tilts = vec![0.12; 5];
    stroke.orientations = vec![0.2; 5];
    stroke.timestamps = vec![300, 315, 330, 345, 360];
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.advanced_settings = None;
    rendering.style.pen_size = Some(10.0);
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV1),
        ..RenderOptions::default()
    };
    let layout = layout_document(&document);
    let replay = render_layout_page_replay_svg(&document, &layout, 0, &options).unwrap();
    let xml = roxmltree::Document::parse(&replay.svg).unwrap();
    let mut parts = std::collections::BTreeMap::new();
    for part in xml
        .descendants()
        .filter_map(|node| node.attribute("data-replay-part"))
    {
        *parts.entry(part.parse::<usize>().unwrap()).or_insert(0) += 1;
    }
    // Each native stamp is rendered as two triangle images. Native drawLine
    // exits are 4, 4, 20 and the terminal endPen exit is 32.
    assert_eq!(parts, [(2, 8), (4, 32), (5, 24)].into());

    document.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = Some(String::new());
    let v2_options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let v2_layout = layout_document(&document);
    let v2_replay = render_layout_page_replay_svg(&document, &v2_layout, 0, &v2_options).unwrap();
    assert_eq!(replay.svg, v2_replay.svg);
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_stationary_public_route_matches_native_frame() {
    use sha2::{Digest, Sha256};
    let evidence: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/airbrush-v1-v2-boundary-native.json"
    ))
    .unwrap();
    let evidence = &evidence["retained_controls"]["v2_stationary"];
    assert_eq!(evidence["selected_profile"], 2);
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = vec![
        Point {
            x: 128.453125,
            y: 128.515625
        };
        4
    ];
    stroke.pressures = vec![0.3; 4];
    stroke.tilts = vec![0.12; 4];
    stroke.orientations = vec![0.2; 4];
    stroke.timestamps = vec![300, 315, 330, 345];
    stroke.rendering.as_mut().unwrap().style.color_argb = Some(0xff44aaee);
    let sampled = crate::ink::airbrush::saved_v2_from_stroke(stroke).unwrap();
    let bytes: Vec<u8> = sampled
        .rows
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, evidence["instance_hex"].as_str().unwrap());
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let layout = layout_document(&document);
    let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
    let mut cache = render::DocumentTextCache::default();
    let scene = cache
        .render_layout_page_scene_requests(
            &document,
            &[request],
            &options,
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0);
    if let Some(path) = std::env::var_os("SDOCX_AIRBRUSH_STATIONARY_PDF") {
        let pdf = crate::pdf::render_scenes_pdf_with_progress(
            std::slice::from_ref(&scene),
            &crate::PdfOptions::default(),
            &mut |_| {},
        )
        .unwrap();
        std::fs::write(path, pdf).unwrap();
    }
    let tree =
        resvg::usvg::Tree::from_str(&scene.page.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let mut expected = vec![0u8; 256 * 256 * 4];
    for entry in evidence["frame_nonzero_pixels"].as_array().unwrap() {
        let x = entry[0].as_u64().unwrap() as usize;
        let y = entry[1].as_u64().unwrap() as usize;
        for (channel, value) in entry[2].as_array().unwrap().iter().enumerate() {
            expected[(y * 256 + x) * 4 + channel] = value.as_u64().unwrap() as u8;
        }
    }
    assert_eq!(
        format!("{:x}", Sha256::digest(&expected)),
        evidence["frame_sha256"].as_str().unwrap()
    );
    let flipped: Vec<u8> = expected
        .as_chunks::<{ 256 * 4 }>()
        .0
        .iter()
        .rev()
        .flatten()
        .copied()
        .collect();
    assert_eq!(
        pixmap.data(),
        flipped,
        "public V2 SVG versus native host frame"
    );
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v1_tool_matrix_public_exports() {
    use base64::Engine;
    use std::io::Read;
    let receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../tools/pen-capture/airbrush_v1_matrix_receipt.json"
    ))
    .unwrap();
    for path in ["zigzag", "reverse"] {
        for tool in [0, 2, 3] {
            let case = &receipt["cases"][format!("{path}-{tool}")];
            let mut bytes = Vec::new();
            let z = base64::engine::general_purpose::STANDARD
                .decode(case["frame"]["data_base64"].as_str().unwrap())
                .unwrap();
            flate2::read::ZlibDecoder::new(z.as_slice())
                .read_to_end(&mut bytes)
                .unwrap();
            let native: Vec<u8> = bytes
                .as_chunks::<{ 256 * 4 }>()
                .0
                .iter()
                .rev()
                .flatten()
                .copied()
                .collect();
            let mut document = public_airbrush_v2_document();
            let stroke = document.pages[0].strokes_mut().next().unwrap();
            stroke.points = (0..5)
                .map(|i| {
                    let i = i as f64;
                    if path == "zigzag" {
                        Point {
                            x: 128.453125 + i * 4.,
                            y: 128.515625 + (i as i32 % 2) as f64 * 7.,
                        }
                    } else {
                        Point {
                            x: 128.453125 - i * 2.5,
                            y: 128.515625 - i * 1.25,
                        }
                    }
                })
                .collect();
            stroke.pressures = vec![0.3; 5];
            stroke.tilts = vec![0.12; 5];
            stroke.orientations = vec![0.2; 5];
            stroke.timestamps = vec![300, 315, 330, 345, 360];
            let size = if path == "zigzag" { 8.75 } else { 2.25 };
            stroke.pen_width = size;
            let rendering = stroke.rendering.as_mut().unwrap();
            rendering.advanced_settings = None;
            rendering.tool_type_raw = tool;
            rendering.style.pen_size = Some(size);
            rendering.style.color_argb = Some(if path == "zigzag" {
                0x8044ee11
            } else {
                0xffdf2255
            });
            let sampled = crate::ink::airbrush::saved_from_stroke(
                stroke,
                crate::ink::airbrush::SavedVersion::V1,
            )
            .unwrap();
            let actual = sampled
                .rows
                .iter()
                .flatten()
                .flat_map(|lane| lane.to_le_bytes())
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            assert_eq!(
                actual,
                case["vector_hex"].as_str().unwrap(),
                "{path}-{tool} native geometry"
            );
            let layout = layout_document(&document);
            for (name, profile) in [
                ("candidate", Some(render::AirBrushRenderProfile::SavedV1)),
                ("generic", None),
            ] {
                let options = RenderOptions {
                    airbrush_profile: profile,
                    ..RenderOptions::default()
                };
                let request =
                    render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
                let scene = render::DocumentTextCache::default()
                    .render_layout_page_scene_requests(
                        &document,
                        &[request],
                        &options,
                        &render::fonts::FontBook::default(),
                        &mut |_| {},
                    )
                    .remove(0);
                let tree =
                    resvg::usvg::Tree::from_str(&scene.page.svg, &resvg::usvg::Options::default())
                        .unwrap();
                let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
                resvg::render(
                    &tree,
                    resvg::tiny_skia::Transform::identity(),
                    &mut pixmap.as_mut(),
                );
                let error: u64 = pixmap
                    .data()
                    .iter()
                    .zip(&native)
                    .map(|(&a, &b)| a.abs_diff(b) as u64)
                    .sum();
                if name == "candidate" {
                    assert_eq!(error, 0, "{path}-{tool} SVG versus native");
                } else {
                    let expected = match (path, tool) {
                        ("zigzag", 2) => 32093,
                        ("zigzag", _) => 20838,
                        ("reverse", 2) => 874,
                        _ => 1658,
                    };
                    assert_eq!(error, expected, "{path}-{tool} generic SVG error");
                }
                if let Some(directory) = std::env::var_os("SDOCX_AIRBRUSH_MATRIX_DIR") {
                    let pdf = crate::pdf::render_scenes_pdf_with_progress(
                        std::slice::from_ref(&scene),
                        &crate::PdfOptions::default(),
                        &mut |_| {},
                    )
                    .unwrap();
                    std::fs::write(
                        std::path::Path::new(&directory).join(format!("{path}-{tool}-{name}.pdf")),
                        pdf,
                    )
                    .unwrap();
                }
            }
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v1_curved_public_exports_match_native_control() {
    let evidence: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/airbrush-v1-curved-export-control.json"
    ))
    .unwrap();
    assert_eq!(evidence["selected_profile"], 1);
    use base64::Engine;
    use sha2::{Digest, Sha256};
    use std::io::Read;

    let compressed = base64::engine::general_purpose::STANDARD
        .decode(evidence["native_frame"]["data_base64"].as_str().unwrap())
        .unwrap();
    let mut native_bottom_up = Vec::new();
    flate2::read::ZlibDecoder::new(compressed.as_slice())
        .read_to_end(&mut native_bottom_up)
        .unwrap();
    assert_eq!(native_bottom_up.len(), 256 * 256 * 4);
    assert_eq!(
        format!("{:x}", Sha256::digest(&native_bottom_up)),
        evidence["native_frame"]["sha256"].as_str().unwrap()
    );
    let native: Vec<u8> = native_bottom_up
        .as_chunks::<{ 256 * 4 }>()
        .0
        .iter()
        .rev()
        .flatten()
        .copied()
        .collect();
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = [
        (120., 120.),
        (120.125, 120.25),
        (122., 121.),
        (124., 118.),
        (124.0625, 118.),
        (126., 123.),
    ]
    .map(|(x, y)| Point { x, y })
    .into();
    stroke.pressures = vec![0., 0.1, 0.9, 0.3, 1., 0.5];
    stroke.tilts = vec![0., 0.1, 0.5, 0.2, 0.7, 0.3];
    stroke.orientations = vec![0., 0.2, 0.9, 0.4, 1.2, 0.6];
    stroke.timestamps = vec![300, 301, 310, 450, 451, 900];
    stroke.pen_width = 8.75;
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.advanced_settings = None;
    rendering.style.pen_size = Some(8.75);
    rendering.style.color_argb = Some(0x8044ee11);
    let layout = layout_document(&document);
    for (name, options) in [
        (
            "candidate",
            RenderOptions {
                airbrush_profile: Some(render::AirBrushRenderProfile::SavedV1),
                ..RenderOptions::default()
            },
        ),
        ("generic", RenderOptions::default()),
    ] {
        let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
        let mut cache = render::DocumentTextCache::default();
        let scene = cache
            .render_layout_page_scene_requests(
                &document,
                &[request],
                &options,
                &render::fonts::FontBook::default(),
                &mut |_| {},
            )
            .remove(0);
        let tree =
            resvg::usvg::Tree::from_str(&scene.page.svg, &resvg::usvg::Options::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        if name == "candidate" {
            assert_eq!(pixmap.data(), native);
        }
        let error: u64 = pixmap
            .data()
            .iter()
            .zip(&native)
            .map(|(&a, &b)| a.abs_diff(b) as u64)
            .sum();
        assert_eq!(
            error,
            evidence["results"][name]["svg"]["sum_absolute_channel_error"]
                .as_u64()
                .unwrap()
        );
        if let Some(directory) = std::env::var_os("SDOCX_AIRBRUSH_CURVE_CAPTURE_DIR") {
            let bytes = crate::pdf::render_scenes_pdf_with_progress(
                std::slice::from_ref(&scene),
                &crate::PdfOptions::default(),
                &mut |_| {},
            )
            .unwrap();
            std::fs::write(
                std::path::Path::new(&directory).join(format!("{name}.pdf")),
                bytes,
            )
            .unwrap();
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v1_public_short_stroke_matches_native_frame() {
    use sha2::{Digest, Sha256};
    let evidence: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/airbrush-v1-v2-boundary-native.json"
    ))
    .unwrap();
    let evidence = &evidence["retained_controls"]["short_v1_v2"];
    let case = &evidence["cases"][0];
    assert_eq!(case["selected_drawable_profile_version"], 1);
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = [128.453125, 128.484375, 128.515625, 128.546875, 128.578125]
        .into_iter()
        .map(|x| Point { x, y: 128.515625 })
        .collect();
    stroke.pressures = vec![0.3; 5];
    stroke.tilts = vec![0.12; 5];
    stroke.orientations = vec![0.2; 5];
    stroke.timestamps = vec![300, 315, 330, 345, 360];
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.advanced_settings = None;
    rendering.style.color_argb = Some(0xff44aaee);
    let mut expected = vec![0_u8; 256 * 256 * 4];
    for (x, y, rgba) in [
        (127, 126, [0, 1, 1, 1]),
        (128, 126, [6, 16, 22, 23]),
        (129, 126, [0, 1, 1, 1]),
        (127, 127, [6, 14, 20, 22]),
        (128, 127, [14, 34, 48, 52]),
        (129, 127, [3, 8, 11, 12]),
        (127, 128, [0, 1, 1, 1]),
        (128, 128, [4, 9, 13, 14]),
        (129, 128, [0, 1, 1, 1]),
    ] {
        let offset = (y * 256 + x) * 4;
        expected[offset..offset + 4].copy_from_slice(&rgba);
    }
    assert_eq!(
        format!("{:x}", Sha256::digest(&expected)),
        case["post_rgba8_sha256"].as_str().unwrap()
    );
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV1),
        ..RenderOptions::default()
    };
    let layout = layout_document(&document);
    let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
    let mut cache = render::DocumentTextCache::default();
    let scene = cache
        .render_layout_page_scene_requests(
            &document,
            &[request],
            &options,
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0);
    if let Some(directory) = std::env::var_os("SDOCX_AIRBRUSH_PDF_CAPTURE_DIR") {
        let generic_request =
            render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
        let generic = cache
            .render_layout_page_scene_requests(
                &document,
                &[generic_request],
                &RenderOptions::default(),
                &render::fonts::FontBook::default(),
                &mut |_| {},
            )
            .remove(0);
        for (name, source) in [("saved-v1.pdf", &scene), ("generic.pdf", &generic)] {
            let bytes = crate::pdf::render_scenes_pdf_with_progress(
                std::slice::from_ref(source),
                &crate::PdfOptions::default(),
                &mut |_| {},
            )
            .unwrap();
            std::fs::write(std::path::Path::new(&directory).join(name), bytes).unwrap();
        }
    }
    let rendered = scene.page;
    let tree =
        resvg::usvg::Tree::from_str(&rendered.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let flipped: Vec<u8> = expected
        .as_chunks::<{ 256 * 4 }>()
        .0
        .iter()
        .rev()
        .flatten()
        .copied()
        .collect();
    assert_eq!(
        format!("{:x}", Sha256::digest(pixmap.data())),
        format!("{:x}", Sha256::digest(&flipped)),
        "public V1 SVG versus native host frame"
    );
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v1_literal_one_matches_native_and_null_public_exports() {
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = [128.453125, 128.484375]
        .into_iter()
        .map(|x| Point { x, y: 128.515625 })
        .collect();
    stroke.pressures = vec![0.3; 2];
    stroke.tilts = vec![0.12; 2];
    stroke.orientations = vec![0.2; 2];
    stroke.timestamps = vec![300, 315];
    stroke.rendering.as_mut().unwrap().style.color_argb = Some(0xff44aaee);
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV1),
        ..RenderOptions::default()
    };
    let mut outputs = Vec::new();
    for setting in [None, Some("1;")] {
        document.pages[0]
            .strokes_mut()
            .next()
            .unwrap()
            .rendering
            .as_mut()
            .unwrap()
            .advanced_settings = setting.map(str::to_owned);
        let layout = layout_document(&document);
        let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
        let scene = render::DocumentTextCache::default()
            .render_layout_page_scene_requests(
                &document,
                &[request],
                &options,
                &render::fonts::FontBook::default(),
                &mut |_| {},
            )
            .remove(0);
        let pdf =
            crate::render_document_pdf(&document, &options, &crate::PdfOptions::default()).unwrap();
        outputs.push((scene.page.svg, pdf));
    }
    assert_eq!(outputs[0], outputs[1]);
    let tree =
        resvg::usvg::Tree::from_str(&outputs[1].0, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let mut expected = vec![0_u8; 256 * 256 * 4];
    for (x, y, rgba) in [
        (127, 126, [2, 4, 6, 6]),
        (128, 126, [1, 2, 3, 3]),
        (127, 127, [1, 3, 5, 5]),
        (128, 127, [6, 16, 22, 24]),
        (129, 127, [1, 2, 3, 3]),
        (127, 128, [1, 3, 4, 4]),
        (128, 128, [4, 9, 13, 14]),
    ] {
        let offset = ((255 - y) * 256 + x) * 4;
        expected[offset..offset + 4].copy_from_slice(&rgba);
    }
    assert_eq!(pixmap.data(), expected);
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_advanced_two_public_route_matches_native_v29_full_rgba() {
    use sha2::{Digest, Sha256};

    const NATIVE_INSTANCE_SHA256: &str =
        "086947babde38e1f14f1dbd4a7fe419a3fc64cee8f2921515d5a3b2f8d2154ca";
    const NATIVE_FRAME_SHA256: &str =
        "c0a0b566e23fda9f7aef64415849abd682da9f8260dbc8ec915571546b2edbda";
    const NATIVE_PIXELS: [([u16; 2], [u8; 4]); 19] = [
        ([1, 0], [24, 47, 32, 54]),
        ([2, 0], [54, 111, 71, 127]),
        ([3, 0], [33, 65, 41, 76]),
        ([4, 0], [4, 11, 8, 12]),
        ([2, 1], [17, 35, 24, 41]),
        ([3, 1], [44, 90, 59, 104]),
        ([4, 1], [31, 63, 40, 71]),
        ([5, 1], [0, 1, 1, 1]),
        ([2, 2], [0, 1, 1, 1]),
        ([3, 2], [33, 67, 43, 76]),
        ([4, 2], [40, 83, 54, 95]),
        ([5, 2], [14, 32, 21, 35]),
        ([6, 2], [1, 3, 2, 3]),
        ([4, 3], [22, 44, 30, 52]),
        ([5, 3], [41, 84, 54, 96]),
        ([6, 3], [4, 10, 7, 11]),
        ([4, 4], [1, 3, 2, 3]),
        ([5, 4], [11, 23, 15, 27]),
        ([6, 4], [5, 10, 6, 11]),
    ];

    let evidence: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/airbrush-advanced-two-native.json"
    ))
    .unwrap();
    let version = &evidence["setting_to_version"];
    assert_eq!(version["ObjectStroke_GetAdvancedPenSetting_text"], "2;");
    assert_eq!(version["selected_Pen_getVersion"], 2);
    assert_eq!(version["selected_drawable_profile_version"], 2);
    let setter = &version["Drawing_call_with_exact_getter"][0];
    assert_eq!(
        setter["setting_pointer"],
        version["ObjectStroke_getter_pointer"]
    );

    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.rendering.as_mut().unwrap().advanced_settings = Some("2;".into());
    assert_eq!(
        stroke
            .rendering
            .as_ref()
            .unwrap()
            .advanced_settings
            .as_deref(),
        Some("2;")
    );
    let sampler = crate::ink::airbrush::saved_v2_from_stroke(stroke)
        .expect("explicit advanced 2; SavedV2 tool-2 source-zero stroke");
    assert_eq!(sampler.rows.len(), 26);
    assert_eq!(sampler.native_argb, 0x326cdd8f);
    let model_instance_bytes: Vec<u8> = sampler
        .rows
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    assert_eq!(model_instance_bytes.len(), 26 * 16);
    assert_eq!(
        format!("{:x}", Sha256::digest(&model_instance_bytes)),
        NATIVE_INSTANCE_SHA256,
        "native V29 26-row AddPoint buffer"
    );

    let mut expected = vec![0_u8; 256 * 256 * 4];
    for ([x, y], rgba) in NATIVE_PIXELS {
        let start = (usize::from(y) * 256 + usize::from(x)) * 4;
        expected[start..start + 4].copy_from_slice(&rgba);
    }
    assert_eq!(
        format!("{:x}", Sha256::digest(&expected)),
        NATIVE_FRAME_SHA256,
        "reconstructed native V29 transparent RGBA8 frame"
    );

    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let layout = layout_document(&document);
    let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
    let mut cache = render::DocumentTextCache::default();
    let rendered = cache
        .render_layout_page_scene_requests(
            &document,
            &[request],
            &options,
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0)
        .page;
    assert_eq!((rendered.width, rendered.height), (256, 256));
    let tree =
        resvg::usvg::Tree::from_str(&rendered.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(pixmap.data())),
        NATIVE_FRAME_SHA256,
        "public SavedV2 PageScene RGBA8 versus native V29 advanced-two frame"
    );
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_overlay_profile_matches_native_pageflip_full_rgba() {
    use sha2::{Digest, Sha256};

    const JSON: &str = include_str!("../../../../../conformance/airbrush-pageflip-native.json");
    const BIN: &[u8] = include_bytes!("../../../../../conformance/airbrush-pageflip-native.bin");
    const BIN_SHA256: &str = "d73101e402f80ce63d35a5a7a711ebf427bc36b325dae930caf107253ad99a08";
    const CAPTURE_SHA256: &str = "ccb761e2b52b631637d66e07cd0d69f9ea452fae138c16006f5070a1a86e95e9";
    const FRAME_SHA256: &str = "c0a0b566e23fda9f7aef64415849abd682da9f8260dbc8ec915571546b2edbda";

    assert_eq!(format!("{:x}", Sha256::digest(BIN)), BIN_SHA256);
    let metadata: serde_json::Value = serde_json::from_str(JSON).unwrap();
    assert_eq!(
        metadata["schema"],
        "sdocx.airbrush-pageflip-paint-oracles.v1"
    );
    let capture_sha = metadata["cases"][0]["native_capture_sha256"]
        .as_str()
        .unwrap();
    assert_eq!(capture_sha, CAPTURE_SHA256);
    let case = &metadata["cases"][0];
    assert_eq!(case["native_readback_top_down_sha256"], FRAME_SHA256);
    assert_eq!(case["native_nonzero_pixels"], 19);
    assert_eq!(case["native_instance_count"], 26);
    assert_eq!(
        case["native_instance_sha256"],
        "086947babde38e1f14f1dbd4a7fe419a3fc64cee8f2921515d5a3b2f8d2154ca"
    );
    assert_eq!(case["source"]["advanced_setting_mode"], "explicit-empty");
    assert_eq!(case["source"]["selected_drawable_version"], 2);
    assert_eq!(case["source"]["tool_type_raw"], 2);
    assert_eq!(case["source"]["motion_event_source"], 0);
    assert_eq!(case["source"]["counter_seed"], 0);
    assert_eq!(case["source"]["native_rt_size_u32"], 3);
    assert_eq!(case["source"]["draw_matrix3_column_major_f32"][4], -1.0);
    assert_eq!(case["source"]["draw_matrix3_column_major_f32"][7], 256.0);

    assert_eq!(&BIN[..4], b"ABP1");
    assert_eq!(u16::from_le_bytes(BIN[4..6].try_into().unwrap()), 1);
    assert_eq!(u16::from_le_bytes(BIN[6..8].try_into().unwrap()), 1);
    let mut offset = 8;
    assert_eq!(BIN[offset], 0);
    offset += 1;
    let vector_bytes = u16::from_le_bytes(BIN[offset..offset + 2].try_into().unwrap()) as usize;
    offset += 2;
    let sparse_count = u16::from_le_bytes(BIN[offset..offset + 2].try_into().unwrap()) as usize;
    offset += 2;
    assert_eq!(vector_bytes, 26 * 16);
    assert_eq!(sparse_count, 19);
    let native_rows = &BIN[offset..offset + vector_bytes];
    assert_eq!(
        format!("{:x}", Sha256::digest(native_rows)),
        case["native_instance_sha256"]
    );

    let document = public_airbrush_v2_document();
    let source_stroke = document.pages[0].strokes().next().unwrap();
    let sampler = crate::ink::airbrush::saved_v2_from_stroke(source_stroke)
        .expect("explicit-empty SavedV2 tool-2 source-zero stroke");
    let model_rows: Vec<u8> = sampler
        .rows
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    assert_eq!(
        model_rows, native_rows,
        "production SavedV2 sampler row stream"
    );
    assert_eq!(sampler.native_argb, 0x326cdd8f);

    offset += vector_bytes;
    let mut expected = vec![0_u8; 256 * 256 * 4];
    for _ in 0..sparse_count {
        let x = u16::from_le_bytes(BIN[offset..offset + 2].try_into().unwrap()) as usize;
        let y = u16::from_le_bytes(BIN[offset + 2..offset + 4].try_into().unwrap()) as usize;
        let rgba = &BIN[offset + 4..offset + 8];
        offset += 8;
        let pixel = (y * 256 + x) * 4;
        expected[pixel..pixel + 4].copy_from_slice(rgba);
    }
    assert_eq!(offset, BIN.len());
    assert_eq!(format!("{:x}", Sha256::digest(&expected)), FRAME_SHA256);

    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    // The native control starts with a transparent canvas. Exercise the same
    // page-content renderer used by PDF overlays, which omits the paper fill.
    let layout = layout_document(&document);
    let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
    let mut cache = render::DocumentTextCache::default();
    let rendered = cache
        .render_layout_page_scene_requests(
            &document,
            &[request],
            &options,
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0)
        .page;
    assert_eq!((rendered.width, rendered.height), (256, 256));
    assert_eq!(rendered.svg.matches("data:image/png;base64,").count(), 1);
    let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("image"))
            .count(),
        1
    );
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("use"))
            .count(),
        52
    );
    assert!(
        xml.descendants()
            .filter(|node| node.has_tag_name("g"))
            .all(|node| node.attribute("opacity").is_none())
    );

    let tree =
        resvg::usvg::Tree::from_str(&rendered.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let differences: Vec<_> = pixmap
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(expected.as_chunks::<4>().0.iter())
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(i, (a, b))| (i % 256, i / 256, a, b))
        .collect();
    assert!(
        differences.is_empty(),
        "{} pixels differ; first: {:?}",
        differences.len(),
        differences.iter().take(8).collect::<Vec<_>>()
    );

    // Compare the generic fallback on this synthetic tool-2, source-zero,
    // empty-setting control and transparent 1x canvas.
    let fallback = cache
        .render_layout_page_scene_requests(
            &document,
            &[request],
            &RenderOptions::default(),
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0)
        .page;
    let fallback_tree =
        resvg::usvg::Tree::from_str(&fallback.svg, &resvg::usvg::Options::default()).unwrap();
    let mut fallback_pixels = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &fallback_tree,
        resvg::tiny_skia::Transform::identity(),
        &mut fallback_pixels.as_mut(),
    );
    let fallback_error: u64 = fallback_pixels
        .data()
        .iter()
        .zip(&expected)
        .map(|(actual, native)| u64::from(actual.abs_diff(*native)))
        .sum();
    assert_eq!(fallback_error, 2634, "generic fallback absolute RGBA error");
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_integer_edge_overlay_matches_native_full_rgba() {
    use sha2::{Digest, Sha256};

    const JSON: &str =
        include_str!("../../../../../conformance/airbrush-pageflip-integer-edge.json");
    const BIN: &[u8] =
        include_bytes!("../../../../../conformance/airbrush-pageflip-integer-edge.bin");
    const FRAME_SHA256: &str = "3ad2010aa04fb518253e6acaa6fd8f733a1a9954bf919b1d90db13c5aadf2613";

    let metadata: serde_json::Value = serde_json::from_str(JSON).unwrap();
    assert_eq!(
        metadata["schema"],
        "sdocx.airbrush-integer-edge-pixel-and-sampler-receipt.v1"
    );
    assert_eq!(
        metadata["case_id"],
        "airbrush-explicit-empty-tool2-v2-material-r125-bg00000000-integer-edge"
    );
    assert_eq!(
        metadata["frame"]["top_down_full_frame_sha256"],
        FRAME_SHA256
    );
    assert_eq!(metadata["frame"]["native_nonzero_pixel_count"], 5);
    assert_eq!(BIN.get(..4), Some(&b"AIE1"[..]));
    assert_eq!(u16::from_le_bytes(BIN[4..6].try_into().unwrap()), 1);
    assert_eq!(u16::from_le_bytes(BIN[6..8].try_into().unwrap()), 5);
    assert_eq!(
        format!("{:x}", Sha256::digest(BIN)),
        "14c1d4f418a967c796c1c8b9f0b7e97b9f20a81431df8b44ab5bd1b8c1b40cb8"
    );

    let case = &metadata["native_draw"];
    assert_eq!(case["draw_call"]["mode"], 5);
    assert_eq!(case["draw_call"]["vertex_count"], 4);
    assert_eq!(case["draw_call"]["instance_count"], 1);
    assert_eq!(
        case["native_instance_hex"],
        "0000004300000043000000000000803f"
    );
    assert_eq!(case["effective_texture_and_sampler"]["texture_2d"], 3);
    assert_eq!(case["effective_texture_and_sampler"]["sampler_object"], 3);
    assert_eq!(case["active_sampler"]["name_bytes_hex"], "73616d706c657230");
    assert_eq!(case["active_sampler"]["units"][0], 0);
    assert_eq!(
        metadata["sampler_row_reference"]["row_file"],
        "actual-sampler-rows.r8"
    );

    let mut expected = vec![0_u8; 256 * 256 * 4];
    let mut offset = 8;
    for _ in 0..5 {
        let x = u16::from_le_bytes(BIN[offset..offset + 2].try_into().unwrap()) as usize;
        let y = u16::from_le_bytes(BIN[offset + 2..offset + 4].try_into().unwrap()) as usize;
        let rgba = &BIN[offset + 4..offset + 8];
        offset += 8;
        let pixel = (y * 256 + x) * 4;
        expected[pixel..pixel + 4].copy_from_slice(rgba);
    }
    assert_eq!(offset, BIN.len());
    assert_eq!(format!("{:x}", Sha256::digest(&expected)), FRAME_SHA256);

    let mut document = public_airbrush_v2_document();
    let mut stroke = document.pages[0].strokes().next().unwrap().clone();
    stroke.points = vec![
        Point { x: 128.0, y: 128.0 },
        Point {
            x: 128.03125,
            y: 128.0,
        },
    ];
    stroke.pressures = vec![0.3, 0.6];
    stroke.timestamps = vec![300, 315];
    stroke.tilts = vec![0.12, 0.32];
    stroke.orientations = vec![0.2, 0.35];
    stroke.bbox = BoundingBox {
        x_min: 128.0,
        y_min: 128.0,
        x_max: 128.03125,
        y_max: 128.0,
    };
    document.pages[0].objects = vec![stroke.into()];
    let source_stroke = document.pages[0].strokes().next().unwrap();
    assert_eq!(
        source_stroke.points,
        [
            Point { x: 128.0, y: 128.0 },
            Point {
                x: 128.03125,
                y: 128.0
            }
        ]
    );
    assert_eq!(source_stroke.pressures, [0.3, 0.6]);
    assert_eq!(source_stroke.timestamps, [300, 315]);
    assert_eq!(source_stroke.tilts, [0.12, 0.32]);
    assert_eq!(source_stroke.orientations, [0.2, 0.35]);
    let sampler = crate::ink::airbrush::saved_v2_from_stroke(source_stroke)
        .expect("explicit-empty SavedV2 tool-2 source-zero integer-edge stroke");
    let native_rows: Vec<u8> = case["native_instance_hex"]
        .as_str()
        .unwrap()
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    let model_rows: Vec<u8> = sampler
        .rows
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    assert_eq!(
        model_rows, native_rows,
        "production SavedV2 native one-stamp row"
    );
    assert_eq!(sampler.rows.len(), 1);
    assert_eq!(sampler.native_argb, 0x326cdd8f);

    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let layout = layout_document(&document);
    let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
    let mut cache = render::DocumentTextCache::default();
    let rendered = cache
        .render_layout_page_scene_requests(
            &document,
            &[request],
            &options,
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0)
        .page;
    assert_eq!((rendered.width, rendered.height), (256, 256));
    let tree =
        resvg::usvg::Tree::from_str(&rendered.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(pixmap.data())),
        FRAME_SHA256,
        "all PageScene RGBA8 pixels versus native full-frame oracle"
    );
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_public_document_background_matches_native_pageflip_rgba() {
    use sha2::{Digest, Sha256};

    const JSON: &str = include_str!("../../../../../conformance/airbrush-pageflip-bg-native.json");
    const BIN: &[u8] = include_bytes!("../../../../../conformance/airbrush-pageflip-bg-native.bin");
    const V27_JSON: &str = include_str!("../../../../../conformance/airbrush-pageflip-native.json");
    const V27_BIN: &[u8] =
        include_bytes!("../../../../../conformance/airbrush-pageflip-native.bin");
    const BG_BIN_SHA256: &str = "652b51cb8c0bdf9b7fc58d88a10404117c18bbbaf49cb856eb1029093d0f460b";
    const V27_BIN_SHA256: &str = "d73101e402f80ce63d35a5a7a711ebf427bc36b325dae930caf107253ad99a08";
    const NATIVE_FRAME_SHA256: &str =
        "46749a09577a07f94bb21bc1cd532f7d913a3a3db85eec44c1e685d2766c2f65";

    assert_eq!(format!("{:x}", Sha256::digest(BIN)), BG_BIN_SHA256);
    assert_eq!(format!("{:x}", Sha256::digest(V27_BIN)), V27_BIN_SHA256);
    let metadata: serde_json::Value = serde_json::from_str(JSON).unwrap();
    assert_eq!(
        metadata["schema"],
        "sdocx.airbrush-public-bg-pixel-oracle.v1"
    );
    assert_eq!(
        metadata["case_id"],
        "airbrush-explicit-empty-tool2-v2-bgfcfcfcff"
    );
    assert_eq!(
        metadata["background_rgba8"],
        serde_json::json!([252, 252, 252, 255])
    );
    assert_eq!(metadata["dimensions"], serde_json::json!([256, 256]));
    assert_eq!(
        metadata["native_input_checks"]["same_target_pre_draw_equals_input"],
        true
    );
    assert_eq!(
        metadata["native_input_checks"]["same_target_pre_draw_rgba8_sha256"],
        "58451335f520887b25c551445b3bdfdb812bf4ce076de9270c502a0ef73c545a"
    );
    assert_eq!(
        metadata["native_input_checks"]["post_draw_document_top_down_sha256"],
        NATIVE_FRAME_SHA256
    );
    assert_eq!(
        metadata["native_input_checks"]["post_draw_changed_pixels_from_background"],
        19
    );
    assert_eq!(
        metadata["native_source"]["native_instance_sha256"],
        "086947babde38e1f14f1dbd4a7fe419a3fc64cee8f2921515d5a3b2f8d2154ca"
    );
    assert_eq!(metadata["reuse_geometry"]["binary_sha256"], V27_BIN_SHA256);

    let prior: serde_json::Value = serde_json::from_str(V27_JSON).unwrap();
    assert_eq!(
        prior["cases"][0]["source"]["advanced_setting_mode"],
        "explicit-empty"
    );
    assert_eq!(prior["cases"][0]["source"]["selected_drawable_version"], 2);
    assert_eq!(prior["cases"][0]["source"]["tool_type_raw"], 2);
    assert_eq!(prior["cases"][0]["source"]["motion_event_source"], 0);

    assert_eq!(&BIN[..4], b"ABBG");
    assert_eq!(u16::from_le_bytes(BIN[4..6].try_into().unwrap()), 1);
    let sparse_count = u16::from_le_bytes(BIN[6..8].try_into().unwrap()) as usize;
    assert_eq!(sparse_count, 19);
    assert_eq!(BIN.len(), 8 + sparse_count * 8);
    let mut expected = [252_u8, 252, 252, 255].repeat(256 * 256);
    let mut offset = 8;
    for _ in 0..sparse_count {
        let x = u16::from_le_bytes(BIN[offset..offset + 2].try_into().unwrap()) as usize;
        let y = u16::from_le_bytes(BIN[offset + 2..offset + 4].try_into().unwrap()) as usize;
        let pixel = (y * 256 + x) * 4;
        expected[pixel..pixel + 4].copy_from_slice(&BIN[offset + 4..offset + 8]);
        offset += 8;
    }
    assert_eq!(
        format!("{:x}", Sha256::digest(&expected)),
        NATIVE_FRAME_SHA256
    );

    let document = public_airbrush_v2_document();
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let rendered = render_document_svg(&document, &options).remove(0);
    assert_eq!((rendered.width, rendered.height), (256, 256));
    assert_eq!(rendered.svg.matches("data:image/png;base64,").count(), 1);
    let tree =
        resvg::usvg::Tree::from_str(&rendered.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    assert!(
        pixmap.data() == expected,
        "public AirBrush SVG background RGBA must match native"
    );
}

#[test]
fn saved_v2_strokes_share_texture_and_keep_unique_mask_resources() {
    let mut document = public_airbrush_v2_document();
    let object = document.pages[0].objects[0].clone();
    document.pages[0].objects.push(object);
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let rendered = render_document_svg(&document, &options).remove(0);
    let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
    assert_eq!(
        xml.descendants()
            .filter(|n| n.has_tag_name("image"))
            .count(),
        1
    );
    assert_eq!(
        xml.descendants().filter(|n| n.has_tag_name("use")).count(),
        104
    );
    let mut ids = std::collections::HashSet::new();
    for id in xml.descendants().filter_map(|n| n.attribute("id")) {
        assert!(ids.insert(id), "duplicate scene resource {id}");
    }
}

#[test]
fn saved_v2_over_budget_stroke_keeps_whole_generic_fallback() {
    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points[1].x = 6_000.0;
    stroke.points[2].x = 12_000.0;
    stroke.bbox.x_max = 12_000.0;
    let source = crate::ink::airbrush::saved_v2_from_stroke(stroke).unwrap();
    assert!(
        render::airbrush::prepare_paint(
            source,
            stroke.color,
            RenderTheme::for_canvas(false),
            [256, 256]
        )
        .is_none()
    );
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let selected = render_document_svg(&document, &options).remove(0);
    let fallback = render_document_svg(&document, &RenderOptions::default()).remove(0);
    assert_eq!(
        selected.svg, fallback.svg,
        "budget rejection must not drop any part of the stroke"
    );
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_public_transparent_material_r125_matches_native_full_rgba() {
    use sha2::{Digest, Sha256};

    const JSON: &str =
        include_str!("../../../../../conformance/airbrush-material-r125-native.json");
    // Exact native sparse pixel receipt, retained with its original hash below.
    const BIN: &[u8] = &[
        0x41, 0x42, 0x4d, 0x54, 0x01, 0x00, 0x07, 0x00, 0x7f, 0x00, 0x7f, 0x00, 0x02, 0x03, 0x02,
        0x04, 0x80, 0x00, 0x7f, 0x00, 0x06, 0x0c, 0x08, 0x0e, 0x7f, 0x00, 0x80, 0x00, 0x02, 0x04,
        0x03, 0x05, 0x80, 0x00, 0x80, 0x00, 0x0a, 0x15, 0x0d, 0x18, 0x81, 0x00, 0x80, 0x00, 0x01,
        0x03, 0x02, 0x03, 0x7f, 0x00, 0x81, 0x00, 0x03, 0x05, 0x03, 0x06, 0x80, 0x00, 0x81, 0x00,
        0x01, 0x03, 0x02, 0x03,
    ];
    const BIN_SHA256: &str = "98614e0343dc3b98dbccdd747e2aef992fee3765a540adbb23ad510d4191aac0";
    const FRAME_SHA256: &str = "a2fd2de1b00bb90edff32b2c083468dac9c8f2839b8ed7a69fcbae746d148acc";
    const NATIVE_VBO_HEX: &str = "0074004300840043000000000000803f";

    assert_eq!(format!("{:x}", Sha256::digest(BIN)), BIN_SHA256);
    let metadata: serde_json::Value = serde_json::from_str(JSON).unwrap();
    assert_eq!(
        metadata["schema"],
        "sdocx.airbrush-material-r125-pixel-oracle.v1"
    );
    assert_eq!(
        metadata["case_id"],
        "airbrush-explicit-empty-tool2-v2-material-r125-bg00000000"
    );
    assert_eq!(metadata["material_witness"]["r8"], 125);
    assert_eq!(
        metadata["material_witness"]["texel_top_down_xy"],
        serde_json::json!([49, 48])
    );
    assert_eq!(
        metadata["material_witness"]["native_rgba8"],
        serde_json::json!([10, 21, 13, 24])
    );
    assert_eq!(metadata["native_vbo"]["row_count"], 1);
    assert_eq!(
        metadata["native_vbo"]["little_endian_f32_hex"],
        NATIVE_VBO_HEX
    );
    assert_eq!(
        metadata["native_capture"]["post_draw_document_top_down_sha256"],
        FRAME_SHA256
    );
    assert_eq!(metadata["native_capture"]["post_draw_changed_pixels"], 7);
    assert_eq!(
        metadata["native_capture"]["pre_post_gl_errors"],
        serde_json::json!([])
    );

    assert_eq!(&BIN[..4], b"ABMT");
    assert_eq!(u16::from_le_bytes(BIN[4..6].try_into().unwrap()), 1);
    let sparse_count = u16::from_le_bytes(BIN[6..8].try_into().unwrap()) as usize;
    assert_eq!(sparse_count, 7);
    assert_eq!(BIN.len(), 8 + sparse_count * 8);
    let mut expected = vec![0_u8; 256 * 256 * 4];
    let mut offset = 8;
    for _ in 0..sparse_count {
        let x = u16::from_le_bytes(BIN[offset..offset + 2].try_into().unwrap()) as usize;
        let y = u16::from_le_bytes(BIN[offset + 2..offset + 4].try_into().unwrap()) as usize;
        let pixel = (y * 256 + x) * 4;
        expected[pixel..pixel + 4].copy_from_slice(&BIN[offset + 4..offset + 8]);
        offset += 8;
    }
    assert_eq!(format!("{:x}", Sha256::digest(&expected)), FRAME_SHA256);
    assert_eq!(expected[(128 * 256 + 128) * 4..][..4], [10, 21, 13, 24]);

    let mut document = public_airbrush_v2_document();
    let stroke = document.pages[0].strokes_mut().next().unwrap();
    stroke.points = vec![
        Point {
            x: 128.453125,
            y: 128.515625,
        },
        Point {
            x: 128.484375,
            y: 128.515625,
        },
    ];
    stroke.pressures = vec![0.3, 0.6];
    stroke.timestamps = vec![300, 315];
    stroke.tilts = vec![0.12, 0.32];
    stroke.orientations = vec![0.2, 0.35];
    stroke.bbox = BoundingBox {
        x_min: 128.453125,
        y_min: 128.515625,
        x_max: 128.484375,
        y_max: 128.515625,
    };
    let sampler = crate::ink::airbrush::saved_v2_from_stroke(stroke)
        .expect("explicit-empty SavedV2 R8 material control");
    assert_eq!(sampler.rows.len(), 1);
    let model_rows: Vec<u8> = sampler
        .rows
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let native_vbo: Vec<u8> = NATIVE_VBO_HEX
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    assert_eq!(
        model_rows, native_vbo,
        "production sampler row versus captured native AddPoint VBO"
    );
    assert_eq!(sampler.native_argb, 0x326cdd8f);

    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let layout = layout_document(&document);
    let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
    let mut cache = render::DocumentTextCache::default();
    let rendered = cache
        .render_layout_page_scene_requests(
            &document,
            &[request],
            &options,
            &render::fonts::FontBook::default(),
            &mut |_| {},
        )
        .remove(0)
        .page;
    assert_eq!((rendered.width, rendered.height), (256, 256));
    let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("image"))
            .count(),
        1
    );
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("use"))
            .count(),
        2
    );
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("mask"))
            .count(),
        6
    );
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("linearGradient"))
            .count(),
        6
    );
    let tree =
        resvg::usvg::Tree::from_str(&rendered.svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    assert_eq!(
        pixmap.data(),
        expected,
        "public AirBrush transparent RGBA versus native material control"
    );
}

#[cfg(feature = "pdf")]
#[test]
fn saved_v2_public_material_matrix_matches_native_page_scene_rgba() {
    use sha2::{Digest, Sha256};

    const JSON: &str =
        include_str!("../../../../../conformance/airbrush-material-matrix-native.json");
    const BIN: &[u8] =
        include_bytes!("../../../../../conformance/airbrush-material-matrix-native.bin");
    const JSON_SHA256: &str = "8ea53d0dbc087a6dd24aa19c80210f1207cd043b7a546347cd8f24413943d54a";
    const BIN_SHA256: &str = "790f41410ad84341d1291c84272a04131931f8e9e1b8e38ad52c84e17db5315d";
    const NATIVE_PATTERN_SHA256: &str =
        "2bcc637332cb6ca7da347f6bc0010a3312901fc19aa69dee31e4d8b4ced75172";

    fn bytes_from_hex(value: &str) -> Vec<u8> {
        assert!(value.len().is_multiple_of(2));
        value
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }
    fn f32_values(value: &str) -> Vec<f64> {
        bytes_from_hex(value)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| f64::from(f32::from_le_bytes(*bytes)))
            .collect()
    }
    fn argb(value: &str) -> u32 {
        u32::from_str_radix(value.strip_prefix("0x").unwrap(), 16).unwrap()
    }

    assert_eq!(
        format!("{:x}", Sha256::digest(JSON.as_bytes())),
        JSON_SHA256
    );
    assert_eq!(format!("{:x}", Sha256::digest(BIN)), BIN_SHA256);
    let metadata: serde_json::Value = serde_json::from_str(JSON).unwrap();
    assert_eq!(
        metadata["schema"],
        "sdocx.airbrush-material-matrix-native-oracles.v1"
    );
    assert_eq!(metadata["dimensions"], serde_json::json!([256, 256]));
    assert_eq!(metadata["pattern_asset_sha256"], NATIVE_PATTERN_SHA256);
    assert_eq!(&BIN[..4], b"ABMX");
    assert_eq!(u16::from_le_bytes(BIN[4..6].try_into().unwrap()), 1);
    let case_count = u16::from_le_bytes(BIN[6..8].try_into().unwrap()) as usize;
    assert_eq!(case_count, 8);
    assert_eq!(metadata["cases"].as_array().unwrap().len(), case_count);

    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    let mut failures = Vec::new();
    let mut offset = 8;
    for case_index in 0..case_count {
        let fixture = &metadata["cases"][case_index];
        assert_eq!(fixture["index"], case_index);
        let index = BIN[offset] as usize;
        offset += 1;
        assert_eq!(index, case_index);
        let vbo_bytes = u16::from_le_bytes(BIN[offset..offset + 2].try_into().unwrap()) as usize;
        let sparse_count =
            u16::from_le_bytes(BIN[offset + 2..offset + 4].try_into().unwrap()) as usize;
        offset += 4;
        assert_eq!(
            vbo_bytes,
            fixture["native_vbo"]["bytes"].as_u64().unwrap() as usize
        );
        let native_vbo = &BIN[offset..offset + vbo_bytes];
        offset += vbo_bytes;
        assert_eq!(
            format!("{:x}", Sha256::digest(native_vbo)),
            fixture["native_vbo"]["sha256"]
        );
        assert_eq!(
            sparse_count,
            fixture["native_frame"]["painted_pixels"].as_u64().unwrap() as usize
        );
        assert_eq!(
            sparse_count,
            fixture["native_frame"]["binary_sparse_count"]
                .as_u64()
                .unwrap() as usize
        );

        let mut expected = vec![0_u8; 256 * 256 * 4];
        for _ in 0..sparse_count {
            let x = u16::from_le_bytes(BIN[offset..offset + 2].try_into().unwrap()) as usize;
            let y = u16::from_le_bytes(BIN[offset + 2..offset + 4].try_into().unwrap()) as usize;
            let pixel = (y * 256 + x) * 4;
            expected[pixel..pixel + 4].copy_from_slice(&BIN[offset + 4..offset + 8]);
            offset += 8;
        }
        assert_eq!(
            format!("{:x}", Sha256::digest(&expected)),
            fixture["native_frame"]["post_document_top_down_sha256"]
        );
        assert_eq!(
            fixture["native_frame"]["background_rgba8"],
            serde_json::json!([0, 0, 0, 0])
        );
        assert_eq!(fixture["native_frame"]["gl_errors"], serde_json::json!([]));
        assert_eq!(
            fixture["native_vbo"]["draw_call"],
            serde_json::json!([5, 0, 4, 1])
        );

        let source = &fixture["native_inputs"];
        assert_eq!(source["advanced_setting_mode"], "explicit-empty");
        assert_eq!(source["tool_type_raw"], 2);
        assert_eq!(source["motion_event_source"], 0);
        let source_size_bytes = bytes_from_hex(source["source_size_f32_bits_le"].as_str().unwrap());
        let source_size = f32::from_le_bytes(source_size_bytes.try_into().unwrap());
        let source_argb = argb(source["source_argb_u32"].as_str().unwrap());
        assert_eq!(
            argb(source["model_color_getter_u32"].as_str().unwrap()),
            source_argb
        );
        let source_arrays = &source["source_arrays"];
        let point_values = f32_values(source_arrays["points"]["data_hex"].as_str().unwrap());
        assert_eq!(point_values.len(), 4);
        let points = point_values
            .as_chunks::<2>()
            .0
            .iter()
            .map(|point| Point {
                x: point[0],
                y: point[1],
            })
            .collect::<Vec<_>>();
        let pressures = f32_values(source_arrays["pressures"]["data_hex"].as_str().unwrap());
        let timestamps = bytes_from_hex(source_arrays["timestamps"]["data_hex"].as_str().unwrap())
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| i64::from(i32::from_le_bytes(*bytes)))
            .collect::<Vec<_>>();
        let tilts = f32_values(source_arrays["tilts"]["data_hex"].as_str().unwrap());
        let orientations = f32_values(source_arrays["orientations"]["data_hex"].as_str().unwrap());
        assert_eq!(pressures.len(), 2);
        assert_eq!(timestamps.len(), 2);
        assert_eq!(tilts.len(), 2);
        assert_eq!(orientations.len(), 2);

        let mut document = public_airbrush_v2_document();
        let stroke = document.pages[0].strokes_mut().next().unwrap();
        stroke.points = points;
        stroke.pressures = pressures;
        stroke.timestamps = timestamps;
        stroke.tilts = tilts;
        stroke.orientations = orientations;
        stroke.color = None;
        stroke.pen_width = source_size;
        let (x_min, x_max) = stroke
            .points
            .iter()
            .map(|point| point.x)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), x| {
                (min.min(x), max.max(x))
            });
        let (y_min, y_max) = stroke
            .points
            .iter()
            .map(|point| point.y)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), y| {
                (min.min(y), max.max(y))
            });
        stroke.bbox = BoundingBox {
            x_min,
            y_min,
            x_max,
            y_max,
        };
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.advanced_settings = Some(String::new());
        rendering.tool_type_raw = 2;
        rendering.style.pen_size = Some(source_size);
        rendering.style.color_argb = Some(source_argb);
        let sampler = crate::ink::airbrush::saved_v2_from_stroke(stroke)
            .expect("explicit-empty SavedV2 native material case");

        let native_paint = &fixture["native_paint"];
        let rt_argb = argb(native_paint["rt_set_pen_data_argb_u32"].as_str().unwrap());
        assert_eq!(sampler.native_argb, rt_argb, "native RTV1 SetPenData color");
        let rt_size_bits = u32::from_str_radix(
            native_paint["rt_set_pen_data_size_f32_bits"]
                .as_str()
                .unwrap()
                .trim_start_matches("0x"),
            16,
        )
        .unwrap();
        assert_eq!(
            rt_size_bits,
            source_size.to_bits(),
            "native RTV1 SetPenData size argument"
        );
        let rgb_a = [
            ((rt_argb >> 16) & 0xff) as u8,
            ((rt_argb >> 8) & 0xff) as u8,
            (rt_argb & 0xff) as u8,
            (rt_argb >> 24) as u8,
        ];
        let native_uniform: Vec<u8> = rgb_a
            .iter()
            .flat_map(|byte| (f32::from(*byte) / 255.0).to_le_bytes())
            .collect();
        assert_eq!(
            native_uniform,
            bytes_from_hex(native_paint["uniform_rgba_f32_le_hex"].as_str().unwrap()),
            "actual captured AirBrush inputColor uniform"
        );

        let model_rows: Vec<u8> = sampler
            .rows
            .iter()
            .flatten()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        assert_eq!(
            model_rows, native_vbo,
            "production sampler versus actual native AddPoint rows"
        );
        assert_eq!(
            sampler.rows.len(),
            fixture["native_vbo"]["row_count"].as_u64().unwrap() as usize
        );

        let layout = layout_document(&document);
        let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 256, false).unwrap();
        let mut cache = render::DocumentTextCache::default();
        let rendered = cache
            .render_layout_page_scene_requests(
                &document,
                &[request],
                &options,
                &render::fonts::FontBook::default(),
                &mut |_| {},
            )
            .remove(0)
            .page;
        assert_eq!((rendered.width, rendered.height), (256, 256));
        let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
        assert_eq!(
            xml.descendants()
                .filter(|node| node.has_tag_name("image"))
                .count(),
            1
        );
        assert_eq!(
            xml.descendants()
                .filter(|node| node.has_tag_name("use"))
                .count(),
            sampler.rows.len() * 2
        );
        assert_eq!(
            xml.descendants()
                .filter(|node| node.has_tag_name("mask"))
                .count(),
            sampler.rows.len() * 6
        );
        assert_eq!(
            xml.descendants()
                .filter(|node| node.has_tag_name("linearGradient"))
                .count(),
            sampler.rows.len() * 6
        );
        let tree =
            resvg::usvg::Tree::from_str(&rendered.svg, &resvg::usvg::Options::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        if pixmap.data() != expected {
            let differing_pixels = pixmap
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .zip(expected.as_chunks::<4>().0)
                .filter(|(a, b)| a != b)
                .count();
            failures.push((
                fixture["case_id"].as_str().unwrap().to_owned(),
                differing_pixels,
                format!("{:x}", Sha256::digest(pixmap.data())),
            ));
        }
    }
    assert_eq!(offset, BIN.len(), "trailing material matrix fixture bytes");
    assert!(
        failures.is_empty(),
        "native full-frame mismatches: {failures:?}"
    );
}

#[test]
fn public_saved_v2_profile_fails_closed_for_unset_v1_and_unsupported_setting() {
    let mut document = public_airbrush_v2_document();
    let options = RenderOptions {
        airbrush_profile: Some(render::AirBrushRenderProfile::SavedV2),
        ..RenderOptions::default()
    };
    for setting in [None, Some("3;")] {
        let stroke = document.pages[0].strokes_mut().next().unwrap();
        stroke.rendering.as_mut().unwrap().advanced_settings = setting.map(str::to_owned);
        let selected = render_document_svg(&document, &options).remove(0).svg;
        let fallback = render_document_svg(&document, &RenderOptions::default())
            .remove(0)
            .svg;
        assert_eq!(selected, fallback);
    }
}

#[test]
fn parsed_airbrush_missing_color_recovers_native_rgb_without_group_opacity() {
    let source = crate::parse_bytes(include_bytes!(
        "../../../tests/assets/chinesebrush/synthetic_v3.sdocx"
    ))
    .unwrap();
    let make_airbrush = |mut document: Document, metadata_present: bool| {
        let stroke = document.pages[0].strokes_mut().next().unwrap();
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.AirBrushPen".into());
        rendering.advanced_settings = None;
        rendering.tool_type_raw = 2;
        rendering.style.color_argb = None;
        if !metadata_present {
            rendering.metadata = None;
        }
        stroke.color = None;
        document
    };
    let generic = make_airbrush(source.clone(), false);
    let corrected = make_airbrush(source, true);
    let stroke = corrected.pages[0].strokes().next().unwrap();

    // This is an authored parsed-fixture mutation to exercise rendering
    // integration; the native evidence comes from the separate Drawing
    // caller control (null/empty settings -> black GetColor/SetPenData).
    // Native per-stamp alpha remains outside the generic path, whose group
    // opacity must stay unchanged.
    assert!(
        render_document_svg(&generic, &RenderOptions::default())[0]
            .svg
            .contains(r##"stroke="#1a1a1a""##)
    );
    assert!(
        render_document_svg(&corrected, &RenderOptions::default())[0]
            .svg
            .contains(r##"stroke="#000000""##)
    );
    assert_eq!(render::stroke_paint(stroke, false).color, "#000000");
    let prepared = render::prepare_stroke_for_page(stroke, false);
    assert_eq!(prepared.color, "#000000");
    assert_eq!(prepared.opacity, 1.0);
    let layout = layout_document(&corrected);
    assert!(
        render::render_layout_page_replay_svg(&corrected, &layout, 0, &RenderOptions::default())
            .unwrap()
            .svg
            .contains(r##"stroke="#000000""##)
    );

    let mut empty_setting = stroke.clone();
    empty_setting.rendering.as_mut().unwrap().advanced_settings = Some(String::new());
    assert_eq!(render::stroke_paint(&empty_setting, false).color, "#000000");
    assert_eq!(
        render::prepare_stroke_for_page(&empty_setting, false).opacity,
        1.0
    );

    let mut public_color = stroke.clone();
    public_color.color = Some(Color {
        r: 0x33,
        g: 0x66,
        b: 0x99,
    });
    assert_eq!(render::stroke_paint(&public_color, false).color, "#336699");

    let mut saved_color = stroke.clone();
    saved_color.color = None;
    saved_color.rendering.as_mut().unwrap().style.color_argb = Some(0x326c_dd8f);
    assert_eq!(render::stroke_paint(&saved_color, false).color, "#6cdd8f");
    assert_eq!(
        render::prepare_stroke_for_page(&saved_color, false).opacity,
        1.0
    );

    type RejectedCase = (&'static str, fn(&mut Stroke));
    let rejected: [RejectedCase; 5] = [
        ("setting", |s| {
            s.rendering.as_mut().unwrap().advanced_settings = Some("3;".into())
        }),
        ("tool", |s| s.rendering.as_mut().unwrap().tool_type_raw = 1),
        ("fixed opacity", |s| {
            s.rendering.as_mut().unwrap().properties.fixed_opacity = true
        }),
        ("rainbow", |s| {
            s.rendering.as_mut().unwrap().properties.rainbow_effect = true
        }),
        ("metadata", |s| {
            s.rendering.as_mut().unwrap().metadata = None
        }),
    ];
    for (reason, mutate) in rejected {
        let mut unsupported = stroke.clone();
        mutate(&mut unsupported);
        assert_eq!(
            render::stroke_paint(&unsupported, false).color,
            "#1a1a1a",
            "{reason}"
        );
    }
}
