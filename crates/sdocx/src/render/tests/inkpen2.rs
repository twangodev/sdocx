use super::{document, inkpen2_color_stroke, page_with_uncolored_stroke};
#[cfg(feature = "pdf")]
use super::{pdf_object_dictionary, sha256_hex};
#[cfg(feature = "pdf")]
use crate::render;
use crate::render::{
    InkPen2RenderProfile, RenderColorMode, RenderOptions, RenderTheme, prepare_inkpen2_v9,
    prepare_stroke_for_page_with_theme, render_document_svg, render_layout_page_replay_svg,
};
use crate::{
    BoundingBox, Color, Document, DocumentMetadata, Page, Point, Stroke, StrokeRendering,
    StrokeStyle, layout_document,
};

#[cfg(feature = "serde")]
#[test]
fn inkpen2_profile_legacy_serde_defaults_enhanced_antialias_off() {
    let profile: InkPen2RenderProfile =
        serde_json::from_str(r#"{"screen_width":1920,"screen_height":1080}"#).unwrap();
    assert!(!profile.enhanced_antialias);
}

#[cfg(feature = "pdf")]
fn assert_inkpen2_pdf_export(
    ink: &crate::PreparedInkPen2V9,
    transform: [f64; 6],
    options: &crate::PdfOptions,
) {
    use render::vector::{Group, Scene, Styled, Svg, Transform};

    let mut scene = Scene::new(Svg::new().width(128).height(96));
    scene.retain_text();
    scene.scope(
        Group::new().transformed(Transform::matrix_unrounded(transform)),
        |scene| render::inkpen2_vector::render(scene, ink, None),
    );
    let text = scene.take_native_text();
    let registered = scene.take_native_ink();
    assert_eq!(registered.len(), usize::from(ink.opacity != 0.));
    if ink.opacity != 0. {
        let (_, retained) = registered.iter().next().unwrap();
        assert_eq!(retained.bounds, ink.bounds);
        match &retained.payload {
            render::NativeInkPayload::Radial {
                records,
                enhanced_antialias,
                ..
            } => {
                assert_eq!(records, &ink.records);
                assert_eq!(*enhanced_antialias, ink.enhanced_antialias);
            }
            _ => panic!("expected retained radial atlas"),
        }
    }
    let text_error = scene.take_native_text_error();
    assert!(text_error.is_none(), "{text_error:?}");
    let svg = scene.finish();
    if ink.opacity != 0. {
        let (native_id, _) = registered.iter().next().unwrap();
        assert!(
            svg.contains(&native_id.svg_id()),
            "native atlas marker required"
        );
    }
    if ink.opacity != 0. && ink.enhanced_antialias {
        assert!(svg.contains("<mask") && svg.contains(r#"mask=""#));
        assert!(svg.contains("<filter") && svg.contains(r#"filter=""#));
    }

    let retained = render::RenderedScene {
        page: render::RenderedPage {
            source_page_index: 0,
            width: 128,
            height: 96,
            svg: svg.clone(),
            text_diagnostics: vec![],
            object_diagnostics: vec![],
            geometry_diagnostics: vec![],
            paint_diagnostics: vec![],
            background_diagnostics: vec![],
        },
        text,
        ink: registered,
        text_error,
    };
    let pdf = crate::pdf::render_native_scene_pdf_for_test(&retained, options).unwrap();
    let parsed = lopdf::Document::load_mem(&pdf).unwrap();
    assert_eq!(parsed.get_pages().len(), 1);
    assert!(
        !parsed
            .objects
            .values()
            .any(|object| object.as_stream().is_ok_and(|stream| stream
                .dict
                .get(b"Subtype")
                .is_ok_and(|v| v.as_name().is_ok_and(|name| name == b"Image"))))
    );
}

#[cfg(feature = "pdf")]
fn inkpen2_bounds(records: &[[f32; 9]]) -> BoundingBox {
    records.iter().fold(
        BoundingBox {
            x_min: f64::INFINITY,
            y_min: f64::INFINITY,
            x_max: f64::NEG_INFINITY,
            y_max: f64::NEG_INFINITY,
        },
        |mut bounds, record| {
            let [cx, cy, rx, ry] = [record[0], record[1], record[2], record[3]];
            bounds.x_min = bounds.x_min.min(f64::from(cx) - f64::from(rx));
            bounds.y_min = bounds.y_min.min(f64::from(cy) - f64::from(ry));
            bounds.x_max = bounds.x_max.max(f64::from(cx) + f64::from(rx));
            bounds.y_max = bounds.y_max.max(f64::from(cy) + f64::from(ry));
            bounds
        },
    )
}

#[cfg(feature = "pdf")]
fn inkpen2_reflected_chart(
    source: &crate::PreparedInkPen2V9,
    page_height: f32,
) -> crate::PreparedInkPen2V9 {
    let mut reflected = source.clone();
    for record in &mut reflected.records {
        record[1] = page_height - record[1];
    }
    reflected.bounds = inkpen2_bounds(&reflected.records);
    reflected
}

#[cfg(feature = "pdf")]
fn record_bytes(records: &[[f32; 9]]) -> Vec<u8> {
    records
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

#[cfg(feature = "pdf")]
fn transformed_point(matrix: [f64; 6], point: [f64; 2]) -> [f64; 2] {
    let [a, b, c, d, e, f] = matrix;
    [
        a * point[0] + c * point[1] + e,
        b * point[0] + d * point[1] + f,
    ]
}

#[cfg(feature = "pdf")]
fn inkpen2_chart_geometry_max_delta(
    source: &[[f32; 9]],
    reflected: &[[f32; 9]],
    baseline_matrix: [f64; 6],
    reflected_matrix: [f64; 6],
) -> f64 {
    assert_eq!(source.len(), reflected.len());
    source
        .iter()
        .zip(reflected)
        .flat_map(|(before, after)| {
            let mut deltas = Vec::with_capacity(6);
            for y_sign in [-1.0, 0.0, 1.0] {
                let before_point = [
                    f64::from(before[0]),
                    f64::from(before[1]) + y_sign * f64::from(before[3]),
                ];
                let after_point = [
                    f64::from(after[0]),
                    f64::from(after[1]) - y_sign * f64::from(after[3]),
                ];
                let before_page = transformed_point(baseline_matrix, before_point);
                let after_page = transformed_point(reflected_matrix, after_point);
                deltas.extend([
                    (before_page[0] - after_page[0]).abs(),
                    (before_page[1] - after_page[1]).abs(),
                ]);
            }
            deltas
        })
        .fold(0.0_f64, f64::max)
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_y_chart_conjugation_preserves_translated_asymmetric_geometry() {
    let records = vec![
        [12.375, 19.25, 2.125, 3.75, 0.125, 0.8, 1.0, 0.0, 0.0],
        [20.625, 31.875, 1.5, 2.25, 0.25, 0.6, 0.0, 0.0, 1.0],
    ];
    let baseline = crate::PreparedInkPen2V9 {
        per_stamp_rgb: true,
        enhanced_antialias: true,
        records,
        sample_ends: vec![0, 2],
        color: Color { r: 1, g: 2, b: 3 },
        opacity: 128.0 / 255.0,
        bounds: inkpen2_bounds(&[
            [12.375, 19.25, 2.125, 3.75, 0.125, 0.8, 1.0, 0.0, 0.0],
            [20.625, 31.875, 1.5, 2.25, 0.25, 0.6, 0.0, 0.0, 1.0],
        ]),
    };
    let page_height = 96.0_f32;
    let reflected = inkpen2_reflected_chart(&baseline, page_height);
    let scale = 2.0_f64;
    let baseline_matrix = [scale, 0.0, 0.0, -scale, 7.25, 91.5];
    let reflected_matrix = [
        scale,
        0.0,
        0.0,
        scale,
        7.25,
        91.5 - scale * f64::from(page_height),
    ];

    assert_eq!(reflected.records.len(), baseline.records.len());
    assert_eq!(reflected.sample_ends, baseline.sample_ends);
    assert_eq!(reflected.color, baseline.color);
    assert_eq!(reflected.opacity, baseline.opacity);
    assert_eq!(reflected.per_stamp_rgb, baseline.per_stamp_rgb);
    assert_eq!(reflected.enhanced_antialias, baseline.enhanced_antialias);
    for (source, reflected) in baseline.records.iter().zip(&reflected.records) {
        assert_eq!(reflected[0], source[0]);
        assert_eq!(reflected[1], page_height - source[1]);
        assert_eq!(&reflected[2..], &source[2..]);
        for y_sign in [-1.0, 1.0] {
            let source_edge = [
                f64::from(source[0]),
                f64::from(source[1]) + y_sign * f64::from(source[3]),
            ];
            let reflected_edge = [
                f64::from(reflected[0]),
                f64::from(reflected[1]) - y_sign * f64::from(reflected[3]),
            ];
            let before = transformed_point(baseline_matrix, source_edge);
            let after = transformed_point(reflected_matrix, reflected_edge);
            assert!((before[0] - after[0]).abs() < 1e-12);
            assert!((before[1] - after[1]).abs() < 1e-12);
        }
    }

    assert_eq!(baseline.bounds.x_min, reflected.bounds.x_min);
    assert_eq!(baseline.bounds.x_max, reflected.bounds.x_max);
    for source_x in [baseline.bounds.x_min, baseline.bounds.x_max] {
        for source_y in [baseline.bounds.y_min, baseline.bounds.y_max] {
            let reflected_y = f64::from(page_height) - source_y;
            let before = transformed_point(baseline_matrix, [source_x, source_y]);
            let after = transformed_point(reflected_matrix, [source_x, reflected_y]);
            assert!((before[0] - after[0]).abs() < 1e-12);
            assert!((before[1] - after[1]).abs() < 1e-12);
        }
    }
    assert!(baseline_matrix[3] < 0.0);
    assert!(reflected_matrix[3] > 0.0);
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_native_records_preserve_reflected_chart_transport() {
    let stroke = inkpen2_active_rainbow_hybrid_stroke();
    let profile = InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: false,
    };
    let native =
        prepare_inkpen2_v9(&stroke, Some(profile), RenderTheme::for_canvas(false)).unwrap();
    let bytes = record_bytes(&native.records);
    assert_eq!(bytes.len(), 900);
    assert_eq!(
        sha256_hex(&bytes),
        "570044bb059690f865cfa6f4f99c8ba7801573144242ee0913654973b0d0e987"
    );
    assert!(
        prepare_inkpen2_v9(
            &stroke,
            Some(InkPen2RenderProfile {
                enhanced_antialias: true,
                ..profile
            }),
            RenderTheme::for_canvas(false)
        )
        .is_none()
    );
    // Exercise field transport directly; public rainbow AA remains rejected.
    let options = crate::PdfOptions::default();
    for alpha in [128_u8, 255] {
        let baseline = crate::PreparedInkPen2V9 {
            enhanced_antialias: true,
            opacity: f64::from(f32::from(alpha) / 255.0),
            ..native.clone()
        };
        let reflected = inkpen2_reflected_chart(&baseline, 96.0);
        assert_eq!(reflected.sample_ends, baseline.sample_ends);
        assert_eq!(reflected.bounds.x_min, baseline.bounds.x_min);
        assert_eq!(reflected.bounds.x_max, baseline.bounds.x_max);
        assert!((reflected.bounds.y_min + baseline.bounds.y_max - 96.0).abs() <= 1e-4);
        assert!((reflected.bounds.y_max + baseline.bounds.y_min - 96.0).abs() <= 1e-4);

        for scale in [1.0, 2.0, 4.0] {
            let original_matrix = [scale, 0.0, 0.0, -scale, 0.0, 96.0];
            let reflected_matrix = [scale, 0.0, 0.0, scale, 0.0, 96.0 - 96.0 * scale];
            assert!(
                inkpen2_chart_geometry_max_delta(
                    &baseline.records,
                    &reflected.records,
                    original_matrix,
                    reflected_matrix
                ) <= 1e-4
            );
            for y in [baseline.bounds.y_min, baseline.bounds.y_max] {
                let a = transformed_point(original_matrix, [baseline.bounds.x_min, y]);
                let b = transformed_point(reflected_matrix, [baseline.bounds.x_min, 96.0 - y]);
                assert!((a[1] - b[1]).abs() <= 1e-4);
            }
            assert_inkpen2_pdf_export(&baseline, original_matrix, &options);
            assert_inkpen2_pdf_export(&reflected, reflected_matrix, &options);
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_native_gradient_records_reach_retained_vector_pdf() {
    use crate::ink::inkpen2::{Input, Rainbow, Runtime, redraw, source_point};
    use sha2::Digest;

    let points = [(0., 0.), (8., 0.), (16., 3.), (24., 3.)].map(|(x, y)| source_point(x, y));
    let output = redraw(Input {
        points: &points,
        times: &[0, 10, 20, 30],
        tools: &[2; 4],
        pressures: &[0.2, 0.4, 0.6, 0.8],
        rgb: [51, 102, 153],
        rainbow: Some(Rainbow {
            distance: 5,
            offset: 2.5,
            palette_argb: &[0xffff0000, 0xff0000ff],
        }),
        size: 4.,
        curve_enabled: true,
        is_shape: false,
        runtime: Runtime {
            inverse_scale: [1., 1.],
            spacing: 1.,
            tolerance: 0.,
            tool_threshold: 20.,
            resolution_min: 1080,
            initial_alternation: false,
            initial_time: 0,
        },
    })
    .unwrap();
    let bytes: Vec<_> = output
        .vertices
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    assert_eq!(bytes.len(), 900);
    assert_eq!(
        format!("{:x}", sha2::Sha256::digest(&bytes)),
        "570044bb059690f865cfa6f4f99c8ba7801573144242ee0913654973b0d0e987"
    );
    let mut bounds = BoundingBox {
        x_min: f64::INFINITY,
        y_min: f64::INFINITY,
        x_max: f64::NEG_INFINITY,
        y_max: f64::NEG_INFINITY,
    };
    for &[x, y, rx, ry, ..] in &output.vertices {
        bounds.x_min = bounds.x_min.min(f64::from(x) - f64::from(rx));
        bounds.y_min = bounds.y_min.min(f64::from(y) - f64::from(ry));
        bounds.x_max = bounds.x_max.max(f64::from(x) + f64::from(rx));
        bounds.y_max = bounds.y_max.max(f64::from(y) + f64::from(ry));
    }
    let options = crate::PdfOptions::new(std::sync::Arc::new(crate::pdf::fontdb::Database::new()));
    for enhanced in [false, true] {
        for alpha in [0_u8, 128, 255] {
            for scale in [1, 2, 4] {
                let ink = crate::PreparedInkPen2V9 {
                    per_stamp_rgb: true,
                    enhanced_antialias: enhanced,
                    records: output.vertices.clone(),
                    sample_ends: output.sample_ends.clone(),
                    color: Color {
                        r: 51,
                        g: 102,
                        b: 153,
                    },
                    opacity: f64::from(f32::from(alpha) / 255.),
                    bounds,
                };
                assert_inkpen2_pdf_export(
                    &ink,
                    [f64::from(scale), 0., 0., -f64::from(scale), 0., 96.],
                    &options,
                );
            }
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn inkpen2_native_thin_rainbow_records_reach_retained_vector_pdf() {
    use crate::ink::inkpen2::{Input, Rainbow, Runtime, redraw, source_point};
    use sha2::Digest;

    let points = [(0., 0.), (8., 0.), (16., 3.), (24., 3.)].map(|(x, y)| source_point(x, y));
    let cases = [
        (
            0.4_f32,
            "0_4",
            "9a439505b800212c5dcaf83bd6033dc9a84ed246a6b2bc5ae51b486200f3ac84",
        ),
        (
            0.6_f32,
            "0_6",
            "913714dd5d0f6dcf390f6c7b86a3cc669343cc64e6f1b7f88e07b1100f185809",
        ),
        (
            1.0_f32,
            "1_0",
            "021014a354c5f65195836a8c7a0ba017884a422dacf91813f73455914a4591b4",
        ),
    ];
    let options = crate::PdfOptions::new(std::sync::Arc::new(crate::pdf::fontdb::Database::new()));
    for (size, _size_tag, expected_hash) in cases {
        let output = redraw(Input {
            points: &points,
            times: &[0, 10, 20, 30],
            tools: &[2; 4],
            pressures: &[0.2, 0.4, 0.6, 0.8],
            rgb: [18, 52, 86],
            rainbow: Some(Rainbow {
                distance: 5,
                offset: 2.5,
                palette_argb: &[0xffff0000, 0xff0000ff],
            }),
            size,
            curve_enabled: true,
            is_shape: false,
            runtime: Runtime {
                inverse_scale: [1., 1.],
                spacing: 1.,
                tolerance: 0.,
                tool_threshold: 20.,
                resolution_min: 1080,
                initial_alternation: false,
                initial_time: 0,
            },
        })
        .unwrap();
        let bytes: Vec<_> = output
            .vertices
            .iter()
            .flatten()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        assert_eq!(bytes.len(), 900);
        assert_eq!(format!("{:x}", sha2::Sha256::digest(&bytes)), expected_hash);
        let mut bounds = BoundingBox {
            x_min: f64::INFINITY,
            y_min: f64::INFINITY,
            x_max: f64::NEG_INFINITY,
            y_max: f64::NEG_INFINITY,
        };
        for &[x, y, rx, ry, ..] in &output.vertices {
            bounds.x_min = bounds.x_min.min(f64::from(x) - f64::from(rx));
            bounds.y_min = bounds.y_min.min(f64::from(y) - f64::from(ry));
            bounds.x_max = bounds.x_max.max(f64::from(x) + f64::from(rx));
            bounds.y_max = bounds.y_max.max(f64::from(y) + f64::from(ry));
        }
        for enhanced in [false, true] {
            for scale in [1, 4] {
                let ink = crate::PreparedInkPen2V9 {
                    per_stamp_rgb: true,
                    enhanced_antialias: enhanced,
                    records: output.vertices.clone(),
                    sample_ends: output.sample_ends.clone(),
                    color: Color {
                        r: 18,
                        g: 52,
                        b: 86,
                    },
                    opacity: f64::from(128_f32 / 255.),
                    bounds,
                };
                assert_inkpen2_pdf_export(
                    &ink,
                    [f64::from(scale), 0., 0., f64::from(scale), 16., 16.],
                    &options,
                );
            }
        }
    }
}

#[test]
fn inkpen2_enhanced_aa_keeps_max_coverage_and_applies_source_alpha_once() {
    let mut base = inkpen2_color_stroke(0xff33_6699, None);
    base.points = vec![
        Point { x: 0.0, y: 0.0 },
        Point { x: 8.0, y: 0.0 },
        Point { x: 16.0, y: 3.0 },
        Point { x: 24.0, y: 3.0 },
    ];
    base.timestamps = vec![100, 110, 120, 130];
    base.pressures = vec![0.2, 0.4, 0.6, 0.8];
    base.tilts = vec![0.0; 4];
    base.orientations = vec![0.0; 4];
    let profile = InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: true,
    };
    let options = RenderOptions {
        inkpen2_profile: Some(profile),
        chinesebrush_profile: None,
        color_mode: RenderColorMode::Light,
        ..RenderOptions::default()
    };
    let mut control_records = None;
    for alpha in [255_u8, 128, 0] {
        let opacity = f64::from(f32::from(alpha) / 255.0);
        let argb = (u32::from(alpha) << 24) | 0x0033_6699;
        let stroke = Stroke {
            rendering: Some(StrokeRendering {
                style: StrokeStyle {
                    color_argb: Some(argb),
                    ..base.rendering.as_ref().unwrap().style.clone()
                },
                ..base.rendering.as_ref().unwrap().clone()
            }),
            ..base.clone()
        };
        let prepared = prepare_inkpen2_v9(&stroke, Some(profile), RenderTheme::for_canvas(false))
            .expect("AA V9 profile admits the captured overlapping source geometry");
        assert!(prepared.enhanced_antialias);
        assert_eq!(prepared.opacity, opacity);
        if let Some(records) = &control_records {
            assert_eq!(
                prepared.records, *records,
                "ARGB alpha does not alter coverage"
            );
        } else {
            control_records = Some(prepared.records.clone());
        }

        let mut page = page_with_uncolored_stroke();
        page.objects = vec![stroke.into()];
        let svg = render_document_svg(&document(page), &options)[0]
            .svg
            .clone();
        if alpha == 0 {
            assert!(!svg.contains("<filter"));
            assert!(!svg.contains("mix-blend-mode:lighten"));
        } else {
            assert!(svg.contains("<filter"));
            assert!(svg.contains("feColorMatrix"));
            assert!(svg.contains("mix-blend-mode:lighten"));
            let root = roxmltree::Document::parse(&svg).unwrap();
            let colorizer = root
                .descendants()
                .find(|node| node.attribute("filter").is_some())
                .expect("one filtered MAX colorizer group");
            let group_opacity = colorizer
                .attribute("opacity")
                .unwrap_or("1")
                .parse::<f64>()
                .unwrap();
            assert!((group_opacity - opacity).abs() < 1e-7);
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn public_inkpen2_enhanced_aa_pdf_has_no_raster_image_fallback() {
    let mut stroke = inkpen2_color_stroke(0x80_336699, None);
    stroke.points = vec![
        Point { x: 0.0, y: 0.0 },
        Point { x: 8.0, y: 0.0 },
        Point { x: 16.0, y: 3.0 },
        Point { x: 24.0, y: 3.0 },
    ];
    stroke.timestamps = vec![100, 110, 120, 130];
    stroke.pressures = vec![0.2, 0.4, 0.6, 0.8];
    stroke.tilts = vec![0.0; 4];
    stroke.orientations = vec![0.0; 4];
    let mut page = page_with_uncolored_stroke();
    let profile = InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: true,
    };
    assert!(
        prepare_inkpen2_v9(&stroke, Some(profile), RenderTheme::for_canvas(false))
            .is_some_and(|ink| ink.enhanced_antialias),
        "the PDF case must take the enhanced-AA profile"
    );
    page.objects = vec![stroke.into()];
    let document = document(page);
    let options = RenderOptions {
        inkpen2_profile: Some(profile),
        chinesebrush_profile: None,
        ..RenderOptions::default()
    };
    let bytes =
        crate::render_document_pdf(&document, &options, &crate::PdfOptions::default()).unwrap();
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    let images = pdf
        .objects
        .values()
        .filter_map(pdf_object_dictionary)
        .filter(|dict| {
            dict.get(b"Subtype")
                .and_then(lopdf::Object::as_name)
                .is_ok_and(|name| name == b"Image")
        })
        .count();
    assert_eq!(images, 0, "enhanced-AA profile must remain vector-only");
}

#[test]
fn straight_inkpen2_v9_alias_matches_native_control_and_public_routes() {
    use sha2::{Digest, Sha256};
    let profile = InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: false,
    };
    let mut base = inkpen2_color_stroke(0xff00_0000, None);
    base.points = vec![
        Point { x: 0.0, y: 0.0 },
        Point { x: 8.0, y: 0.0 },
        Point { x: 16.0, y: 3.0 },
        Point { x: 24.0, y: 3.0 },
    ];
    base.pressures = vec![0.2, 0.4, 0.6, 0.8];
    base.timestamps = vec![0, 10, 20, 30];
    base.tilts = vec![0.0; 4];
    base.orientations = vec![0.0; 4];
    let mut straight = base.clone();
    straight.rendering.as_mut().unwrap().pen_name =
        Some("com.samsung.android.sdk.pen.pen.preload.StraightInkPen2".into());
    let theme = RenderTheme::for_canvas(false);
    let base_ink = prepare_inkpen2_v9(&base, Some(profile), theme).unwrap();
    let ink = prepare_inkpen2_v9(&straight, Some(profile), theme).unwrap();
    assert_eq!(ink.records, base_ink.records);
    let bytes: Vec<u8> = ink
        .records
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/straightinkpen2-v9-alias-native.json"
    ))
    .unwrap();
    assert_eq!(
        bytes.len(),
        receipt["last_callback_buffer_bytes"].as_u64().unwrap() as usize
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        receipt["last_callback_buffer_sha256"].as_str().unwrap()
    );
    let options = RenderOptions {
        inkpen2_profile: Some(profile),
        ..RenderOptions::default()
    };
    let docs = [base, straight.clone()].map(|stroke| {
        document(Page {
            objects: vec![stroke.into()],
            ..page_with_uncolored_stroke()
        })
    });
    assert_eq!(
        render_document_svg(&docs[0], &options)[0].svg,
        render_document_svg(&docs[1], &options)[0].svg
    );
    let replay = |doc: &Document| {
        render_layout_page_replay_svg(doc, &layout_document(doc), 0, &options)
            .unwrap()
            .svg
    };
    assert_eq!(replay(&docs[0]), replay(&docs[1]));
    assert!(
        prepare_stroke_for_page_with_theme(&straight, theme, &RenderOptions::default())
            .inkpen2_v9
            .is_none()
    );
    for setting in [None, Some("8;"), Some("10;")] {
        let mut rejected = straight.clone();
        rejected.rendering.as_mut().unwrap().advanced_settings = setting.map(str::to_owned);
        assert!(prepare_inkpen2_v9(&rejected, Some(profile), theme).is_none());
    }
    let empty_receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/inkpen2-empty-setting-native.json"
    ))
    .unwrap();
    let cases = empty_receipt["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 4);
    for name in ["InkPen2", "StraightInkPen2"] {
        for (setting, value) in [("empty", ""), ("9", "9;")] {
            assert!(cases.iter().any(|case| {
                case["pen_name"] == name
                    && case["advanced_setting"] == setting
                    && case["advanced_getter_nonnull"] == true
                    && case["advanced_getter_utf8"] == value
                    && case["selected_drawable"] == "InkPen2StrokeDrawableGLV9"
            }));
        }
    }
    assert_eq!(empty_receipt["callback_comparison"]["events"], 50);
    assert_eq!(
        empty_receipt["callback_comparison"]["last_buffer_sha256"],
        format!("{:x}", Sha256::digest(&bytes))
    );
    // Native Drawing captured both literal names with an empty setting and
    // explicit 9;. Their complete callback streams match apart from addresses.
    for name in ["InkPen2", "StraightInkPen2"] {
        let mut empty = straight.clone();
        let rendering = empty.rendering.as_mut().unwrap();
        rendering.pen_name = Some(format!("com.samsung.android.sdk.pen.pen.preload.{name}"));
        rendering.advanced_settings = Some(String::new());
        let empty_ink = prepare_inkpen2_v9(&empty, Some(profile), theme).unwrap();
        assert_eq!(empty_ink.records, base_ink.records);
        let mut unsupported = empty.clone();
        unsupported
            .rendering
            .as_mut()
            .unwrap()
            .properties
            .rainbow_effect = true;
        assert!(prepare_inkpen2_v9(&unsupported, Some(profile), theme).is_none());
        unsupported = empty;
        unsupported.rendering.as_mut().unwrap().style.color_type_raw = Some(1);
        assert!(prepare_inkpen2_v9(&unsupported, Some(profile), theme).is_none());
    }
    let mut rainbow = straight.clone();
    rainbow
        .rendering
        .as_mut()
        .unwrap()
        .properties
        .rainbow_effect = true;
    assert!(prepare_inkpen2_v9(&rainbow, Some(profile), theme).is_none());
    let mut non_normal = straight.clone();
    non_normal.rendering.as_mut().unwrap().style.color_type_raw = Some(1);
    assert!(prepare_inkpen2_v9(&non_normal, Some(profile), theme).is_none());
}

#[test]
fn straight_inkpen2_paired_host_paint_receipt() {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    use std::io::Read;

    let receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/straightinkpen2-v9-paired-paint-native.json"
    ))
    .unwrap();
    let producer = &receipt["producer"];
    let uploads = producer["paired_upload_bytes_hex"].as_array().unwrap();
    let decode_hex = |text: &str| -> Vec<u8> {
        text.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    };
    let bytes = decode_hex(uploads[0].as_str().unwrap());
    let empty_receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/inkpen2-empty-setting-paint-native.json"
    ))
    .unwrap();
    let empty_producer = &empty_receipt["producer"];
    assert_eq!(
        decode_hex(empty_producer["shared_upload_bytes_hex"].as_str().unwrap()),
        bytes
    );
    assert_eq!(empty_producer["sha256"], producer["sha256"]);
    assert_eq!(bytes, decode_hex(uploads[1].as_str().unwrap()));
    assert_eq!(bytes.len(), producer["bytes"].as_u64().unwrap() as usize);
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        producer["sha256"].as_str().unwrap()
    );
    let mut stroke = inkpen2_color_stroke(0xff33_6699, None);
    stroke.points = vec![
        Point { x: 0.0, y: 0.0 },
        Point { x: 8.0, y: 0.0 },
        Point { x: 16.0, y: 3.0 },
        Point { x: 24.0, y: 3.0 },
    ];
    stroke.pressures = vec![0.2, 0.4, 0.6, 0.8];
    stroke.timestamps = vec![0, 10, 20, 30];
    stroke.tilts = vec![0.0; 4];
    stroke.orientations = vec![0.0; 4];
    let profile = InkPen2RenderProfile {
        screen_width: 1440,
        screen_height: 2560,
        enhanced_antialias: false,
    };
    for name in ["InkPen2", "StraightInkPen2"] {
        stroke.rendering.as_mut().unwrap().pen_name =
            Some(format!("com.samsung.android.sdk.pen.pen.preload.{name}"));
        for setting in ["", "9;"] {
            stroke.rendering.as_mut().unwrap().advanced_settings = Some(setting.to_owned());
            let actual: Vec<u8> =
                prepare_inkpen2_v9(&stroke, Some(profile), RenderTheme::for_canvas(false))
                    .unwrap()
                    .records
                    .iter()
                    .flatten()
                    .flat_map(|v| v.to_le_bytes())
                    .collect();
            assert_eq!(actual, bytes);
            let cases = empty_receipt["cases"].as_array().unwrap();
            assert_eq!(
                cases
                    .iter()
                    .filter(|case| {
                        case["pen_name"]
                            == format!("com.samsung.android.sdk.pen.pen.preload.{name}")
                            && case["advanced_getter_pointer_nonnull"] == true
                            && case["advanced_getter_utf8"] == setting
                            && case["selected_drawable_version"] == "9"
                            && case["gl_error_after_draw"] == 0
                            && case["gl_errors_recorded"] == serde_json::json!([])
                    })
                    .count(),
                1
            );
        }
    }
    assert_eq!(empty_receipt["cases"].as_array().unwrap().len(), 4);

    let readback = &receipt["readback"];
    let frames: Vec<Vec<u8>> = readback["paired_full_bytes_zlib_base64"]
        .as_array()
        .unwrap()
        .iter()
        .map(|encoded| {
            let compressed = base64::engine::general_purpose::STANDARD
                .decode(encoded.as_str().unwrap())
                .unwrap();
            let mut frame = Vec::new();
            flate2::read::ZlibDecoder::new(compressed.as_slice())
                .read_to_end(&mut frame)
                .unwrap();
            frame
        })
        .collect();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0], frames[1]);
    let compressed = base64::engine::general_purpose::STANDARD
        .decode(
            empty_receipt["readback"]["full_bytes_zlib_base64"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
    let mut empty_frame = Vec::new();
    flate2::read::ZlibDecoder::new(compressed.as_slice())
        .read_to_end(&mut empty_frame)
        .unwrap();
    assert_eq!(empty_frame, frames[0]);
    assert_eq!(empty_receipt["readback"]["sha256"], readback["sha256"]);
    assert_eq!(frames[0].len(), 128 * 96 * 4);
    assert_eq!(
        format!("{:x}", Sha256::digest(&frames[0])),
        readback["sha256"].as_str().unwrap()
    );
    assert_eq!(
        frames[0]
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel.iter().any(|&c| c != 0))
            .count(),
        93
    );
    assert_eq!(receipt["drawable_versions"], serde_json::json!(["9", "9"]));
    assert_eq!(receipt["gl_error_after_draw"], serde_json::json!([0, 0]));
}

#[test]
fn inkpen2_profile_matches_compact_native_caller_streams_and_rejects_single_point() {
    let profile = InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: false,
    };
    let make_stroke = |points: &[[f64; 2]], times: &[i64], pressures: &[f64], curve: bool| {
        let mut stroke = inkpen2_color_stroke(0xff000000, None);
        stroke.points = points
            .iter()
            .map(|xy| Point { x: xy[0], y: xy[1] })
            .collect();
        stroke.timestamps = times.to_vec();
        stroke.pressures = pressures.to_vec();
        stroke.tilts = vec![0.0; points.len()];
        stroke.orientations = vec![0.0; points.len()];
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.properties.compressed = curve;
        rendering.style.initial_tolerance = Some(0.0);
        stroke
    };
    let decode = |hex: &str| -> Vec<u8> {
        hex.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    };
    let cases: [(&str, Stroke, &str); 2] = [
        (
            "native linear source-caller",
            make_stroke(
                &[[0.0, 0.0], [8.0, 0.0], [16.0, 3.0], [24.0, 3.0]],
                &[0, 10, 20, 30],
                &[0.2, 0.4, 0.6, 0.8],
                false,
            ),
            "faff7f3f00000000175d1440175d14409191913e0000803f000000000000000000000000faffff3f0000000090a7144090a71440e4c8913e0000803f000000000000000000000000fcff3f400000000009f2144009f214400000923e0000803f000000000000000000000000faff7f4000000000823c1540823c1540e436923e0000803f000000000000000000000000fcff9f4000000000fb861540fb861540926d923e0000803f000000000000000000000000fcffbf400000000074d1154074d115400aa4923e0000803f000000000000000000000000fbffdf4000000000ed1b1640ed1b16404bda923e0000803f000000000000000000000000faffff400000000066661640666616405710933e0000803f00000000000000000000000034fb0e4170c6b33edfb01640dfb016402d46933e0000803f00000000000000000000000068f61d4170c6333fd6fc1640d6fc1640e17c933e0000803f0000000000000000000000009cf12c41d4d4863fcc481740cc4817405db3933e0000803f000000000000000000000000d0ec3b4170c6b33fc2941740c2941740a2e9933e0000803f00000000000000000000000004e84a410cb8e03fb9e01740b9e01740b21f943e0000803f00000000000000000000000038e35941d4d40640b02c1840b02c18408c55943e0000803f0000000000000000000000006cde6841a24d1d40a6781840a6781840308b943e0000803f000000000000000000000000a0d9774170c633409cc418409cc418409ec0943e0000803f000000000000000000000000e1a58341000040409210194092101940d7f5943e0000803f000000000000000000000000e1a58b41000040409210194092101940d7f5943e0000803f000000000000000000000000e1a59341000040409210194092101940d7f5943e0000803f000000000000000000000000e1a59b41000040409210194092101940d7f5943e0000803f000000000000000000000000e1a5a341000040409210194092101940d7f5943e0000803f000000000000000000000000e0a5ab41000040409210194092101940d7f5943e0000803f000000000000000000000000e0a5b341000040409210194092101940d7f5943e0000803f000000000000000000000000e0a5bb41000040409210194092101940d7f5943e0000803f0000000000000000000000000000c041000040409210194092101940d7f5943e0000803f000000000000000000000000",
        ),
        (
            "native short two-point source-caller",
            make_stroke(&[[0.0, 0.0], [0.75, 0.0]], &[100, 105], &[0.2, 0.6], true),
            "0000403f000000008b2eba3f8b2eba3fffff1f3e0000803f000000000000000000000000",
        ),
    ];
    for (name, stroke, expected_hex) in cases {
        let prepared = prepare_inkpen2_v9(&stroke, Some(profile), RenderTheme::for_canvas(false))
            .unwrap_or_else(|| panic!("{name} must be supported by the captured V9 profile"));
        let actual: Vec<u8> = prepared
            .records
            .iter()
            .flat_map(|record| record.iter().flat_map(|value| value.to_le_bytes()))
            .collect();
        let expected = decode(expected_hex);
        assert_eq!(actual, expected, "{name}: full native RTV3 stream");
    }

    let mut one = inkpen2_color_stroke(0xff000000, None);
    one.points.truncate(1);
    one.timestamps.truncate(1);
    one.pressures.truncate(1);
    one.tilts.truncate(1);
    one.orientations.truncate(1);
    assert!(prepare_inkpen2_v9(&one, Some(profile), RenderTheme::for_canvas(false)).is_none());
}

#[test]
fn inkpen2_serialized_style_mapping_reaches_native_v9_records() {
    // Bounded hybrid source control: this type-0 base prefix is borrowed
    // from a Fountain note, while the type-1 style frame is host-built.
    // The native V9 output below was captured after applying that same
    // 106-byte type-1 frame and resolving its IDs through StringIDManager.
    let hex_bytes = |hex: &str| -> Vec<u8> {
        hex.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    };
    let mut payload = hex_bytes(
        "8900000000006900000002bf010400600400a00f0000240064313630613838652d623534642d313166312d613062392d396663373838333030663136f20edec9f25b06000000000001e55c40000000e0dbbc6940000000e05d9a604000000020769b6c400000000000be7635c6f25b060038070000350a000000000000000000000000000000000000",
    );
    payload.extend(hex_bytes(
            "6a00000001005a000000020504040f000000040000000000000000000000000000000000000100800001600000010080cdcc4c3e330333033303000000000a000a000a00000000000000000000000000000000000000000002000000000001000000563412ff00008040",
        ));
    let mut stroke = crate::decode::decode_stroke(&payload, &crate::ParseLimits::default())
        .expect("parse hybrid native type-1 frame");
    let rendering = stroke.rendering.as_mut().unwrap();
    assert_eq!(rendering.style.legacy_pen_name_id, Some(0));
    assert_eq!(rendering.style.advanced_pen_setting_id, Some(1));
    assert_eq!(rendering.style.color_argb, Some(0xff123456));
    assert_eq!(rendering.style.pen_size, Some(4.0));
    assert_eq!(rendering.style.initial_tolerance, None);
    assert_eq!(rendering.style.stroke_type_raw, None);
    assert_eq!(rendering.style.line_type_raw, None);
    assert_eq!(
        stroke.points,
        [
            crate::Point { x: 0.0, y: 0.0 },
            crate::Point { x: 8.0, y: 0.0 },
            crate::Point { x: 16.0, y: 3.0 },
            crate::Point { x: 24.0, y: 3.0 },
        ]
    );
    crate::StrokeResources::new(&crate::NoteStringTable {
        entries: vec![
            crate::NoteStringId {
                id: 0,
                text: "com.samsung.android.sdk.pen.pen.preload.InkPen2".into(),
            },
            crate::NoteStringId {
                id: 1,
                text: "9;".into(),
            },
        ],
        trailing_data: Vec::new(),
    })
    .resolve(&mut stroke);
    let rendering = stroke.rendering.as_mut().unwrap();
    assert_eq!(
        rendering.pen_name.as_deref(),
        Some("com.samsung.android.sdk.pen.pen.preload.InkPen2")
    );
    assert_eq!(rendering.advanced_settings.as_deref(), Some("9;"));
    // The frame omits these fields. In pinned libSPenModel, ObjectStrokeImpl's
    // constructor zeros offsets 0x1d0 (GetStrokeType) and 0x180
    // (GetLineType), and the native getters read those fields directly.
    // Thus absent parsed style values mean the native zero defaults here.

    let profile = InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: false,
    };
    let prepared = prepare_stroke_for_page_with_theme(
        &stroke,
        RenderTheme::for_canvas(false),
        &RenderOptions {
            inkpen2_profile: Some(profile),
            chinesebrush_profile: None,
            ..RenderOptions::default()
        },
    );
    let ink = prepared
        .inkpen2_v9
        .expect("decoded style IDs admit explicit V9 profile");
    assert_eq!(ink.records.len(), 25);
    let actual: Vec<u32> = ink
        .records
        .iter()
        .flatten()
        .map(|value| value.to_bits())
        .collect();
    let expected: [u32; 225] = [
        0x3f7ffbf4, 0x00000000, 0x40145d17, 0x40145d17, 0x3e919191, 0x3f800000, 0x3d909091,
        0x3e50d0d1, 0x3eacacad, 0x3fe38c67, 0x00000000, 0x4015d174, 0x4015d174, 0x3e92a40a,
        0x3f800000, 0x3d909091, 0x3e50d0d1, 0x3eacacad, 0x4031c686, 0x00000000, 0x401745d1,
        0x401745d1, 0x3e93b13b, 0x3f800000, 0x3d909091, 0x3e50d0d1, 0x3eacacad, 0x407ffff4,
        0x00000000, 0x4018ba2e, 0x4018ba2e, 0x3e94b94b, 0x3f800000, 0x3d909091, 0x3e50d0d1,
        0x3eacacad, 0x409f73b0, 0x3cb97aa8, 0x401a2e8b, 0x401a2e8b, 0x3e95bc60, 0x3f800000,
        0x3d909091, 0x3e50d0d1, 0x3eacacad, 0x40bee760, 0x3db97aa8, 0x401a7cbd, 0x401a7cbd,
        0x3e95f22a, 0x3f800000, 0x3d909091, 0x3e50d0d1, 0x3eacacad, 0x40de5b10, 0x3e50a9fe,
        0x401acaef, 0x401acaef, 0x3e9627bd, 0x3f800000, 0x3d909091, 0x3e50d0d1, 0x3eacacad,
        0x40fdcec0, 0x3eb97aa8, 0x401b1921, 0x401b1921, 0x3e965d1a, 0x3f800000, 0x3d909091,
        0x3e50d0d1, 0x3eacacad, 0x410ea137, 0x3f10e7d2, 0x401b6753, 0x401b6753, 0x3e969241,
        0x3f800000, 0x3d909091, 0x3e50d0d1, 0x3eacacad, 0x411e5b10, 0x3f50a9fe, 0x401bb585,
        0x401bb585, 0x3e96c733, 0x3f800000, 0x3d909091, 0x3e50d0d1, 0x3eacacad, 0x412e14e7,
        0x3f8e01e8, 0x401c03b7, 0x401c03b7, 0x3e96fbf0, 0x3f800000, 0x3d909091, 0x3e50d0d1,
        0x3eacacad, 0x413dcebf, 0x3fb97aa8, 0x401c51e9, 0x401c51e9, 0x3e973078, 0x3f800000,
        0x3d909091, 0x3e50d0d1, 0x3eacacad, 0x414d889a, 0x3fe67454, 0x401ca01d, 0x401ca01d,
        0x3e9764cd, 0x3f800000, 0x3d909091, 0x3e50d0d1, 0x3eacacad, 0x415d4272, 0x4006df7c,
        0x401ca01d, 0x401ca01d, 0x3e9764cd, 0x3f800000, 0x3d909091, 0x3e50d0d1, 0x3eacacad,
        0x416cfc49, 0x40179ee3, 0x401ca01d, 0x401ca01d, 0x3e9764cd, 0x3f800000, 0x3d909091,
        0x3e50d0d1, 0x3eacacad, 0x417cb621, 0x40257860, 0x401ca01d, 0x401ca01d, 0x3e9764cd,
        0x3f800000, 0x3d909091, 0x3e50d0d1, 0x3eacacad, 0x418637fc, 0x40306bf2, 0x401ca01d,
        0x401ca01d, 0x3e9764cd, 0x3f800000, 0x3d909091, 0x3e50d0d1, 0x3eacacad, 0x418e14e8,
        0x4038799a, 0x401ca01d, 0x401ca01d, 0x3e9764cd, 0x3f800000, 0x3d909091, 0x3e50d0d1,
        0x3eacacad, 0x4195f1d4, 0x403da157, 0x401ca01d, 0x401ca01d, 0x3e9764cd, 0x3f800000,
        0x3d909091, 0x3e50d0d1, 0x3eacacad, 0x419dcec0, 0x403fe329, 0x401ca01d, 0x401ca01d,
        0x3e9764cd, 0x3f800000, 0x3d909091, 0x3e50d0d1, 0x3eacacad, 0x41a73ae6, 0x40400000,
        0x401ca01d, 0x401ca01d, 0x3e9764cd, 0x3f800000, 0x3d909091, 0x3e50d0d1, 0x3eacacad,
        0x41afb9bd, 0x40400000, 0x401ca01d, 0x401ca01d, 0x3e9764cd, 0x3f800000, 0x3d909091,
        0x3e50d0d1, 0x3eacacad, 0x41b67181, 0x40400000, 0x401ca01d, 0x401ca01d, 0x3e9764cd,
        0x3f800000, 0x3d909091, 0x3e50d0d1, 0x3eacacad, 0x41bf60c7, 0x40400000, 0x401ca01d,
        0x401ca01d, 0x3e9764cd, 0x3f800000, 0x3d909091, 0x3e50d0d1, 0x3eacacad, 0x41c00000,
        0x40400000, 0x401ca01d, 0x401ca01d, 0x3e9764cd, 0x3f800000, 0x3d909091, 0x3e50d0d1,
        0x3eacacad,
    ];
    assert_eq!(actual, expected, "all 225 native RTV3 float words");

    type StyleMutation = fn(&mut crate::StrokeStyle);
    let unsupported_types: [(&str, StyleMutation); 2] = [
        ("nonzero stroke type", |style| {
            style.stroke_type_raw = Some(1)
        }),
        ("nonzero line type", |style| style.line_type_raw = Some(1)),
    ];
    for (name, mutate) in unsupported_types {
        let mut unsupported = stroke.clone();
        mutate(&mut unsupported.rendering.as_mut().unwrap().style);
        assert!(
            prepare_stroke_for_page_with_theme(
                &unsupported,
                RenderTheme::for_canvas(false),
                &RenderOptions {
                    inkpen2_profile: Some(profile),
                    chinesebrush_profile: None,
                    ..RenderOptions::default()
                },
            )
            .inkpen2_v9
            .is_none(),
            "{name} must remain outside the captured V9 contract"
        );
    }
}

fn inkpen2_active_rainbow_hybrid_stroke() -> Stroke {
    // The 137-byte source prefix is the same borrowed type-0 source used
    // by inkpen2_serialized_style_mapping_reaches_native_v9_records. This
    // 126-byte style frame is the native NewApplyBinary/OnAttach active
    // type-1 rainbow hybrid (SHA-256 9521a7d4b155e59397788993f8d2796b1f43663d7d6d900a0f6d222be371083e), embedded here to keep the regression durable.
    let hex_bytes = |hex: &str| -> Vec<u8> {
        hex.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    };
    let mut payload = hex_bytes(
        "8900000000006900000002bf010400600400a00f0000240064313630613838652d623534642d313166312d613062392d396663373838333030663136f20edec9f25b06000000000001e55c40000000e0dbbc6940000000e05d9a604000000020769b6c400000000000be7635c6f25b060038070000350a000000000000000000000000000000000000",
    );
    payload.extend(hex_bytes(
            "7e00000001005a000000020514040f00c003040000000000000000000000000000000000000100800001600000010080cdcc4c3e330333033303000000000a000a000a00000000000000000000000000000000000000000002000000000001000000563412ff00008040050000000000204002000000ffffff0000ff0100",
        ));
    let mut stroke = crate::decode::decode_stroke(&payload, &crate::ParseLimits::default())
        .expect("parse native active-rainbow hybrid");
    crate::StrokeResources::new(&crate::NoteStringTable {
        entries: vec![
            crate::NoteStringId {
                id: 0,
                text: "com.samsung.android.sdk.pen.pen.preload.InkPen2".into(),
            },
            crate::NoteStringId {
                id: 1,
                text: "9;".into(),
            },
        ],
        trailing_data: Vec::new(),
    })
    .resolve(&mut stroke);
    stroke
}

#[test]
fn inkpen2_active_rainbow_aa_off_uses_native_per_stamp_vbo() {
    use sha2::Digest;

    // Native active hybrid after NewApplyBinary/OnAttach and actual
    // Drawing-selected GLV9 redraw: 25 Vector9 records / 900 bytes.
    // The emitted VBO SHA-256 is 570044bb059690f865cfa6f4f99c8ba7801573144242ee0913654973b0d0e987.
    let stroke = inkpen2_active_rainbow_hybrid_stroke();
    let style = &stroke.rendering.as_ref().unwrap().style;
    assert_eq!(
        stroke.rendering.as_ref().unwrap().pen_name.as_deref(),
        Some("com.samsung.android.sdk.pen.pen.preload.InkPen2")
    );
    assert_eq!(
        stroke
            .rendering
            .as_ref()
            .unwrap()
            .advanced_settings
            .as_deref(),
        Some("9;")
    );
    assert!(stroke.rendering.as_ref().unwrap().properties.rainbow_effect);
    assert_eq!(style.color_type_raw, Some(1));
    assert_eq!(style.rainbow_distance, Some(5));
    assert_eq!(style.rainbow_offset, Some(2.5));
    assert_eq!(
        style.gradient_colors_argb.as_deref(),
        Some(&[0xffff_0000, 0xff00_00ff][..])
    );
    assert_eq!(style.color_argb, Some(0xff12_3456));
    assert_eq!(stroke.points.len(), 4);

    let profile = InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: false,
    };
    let prepared = prepare_inkpen2_v9(&stroke, Some(profile), RenderTheme::for_canvas(false))
        .expect("active native type-1 AA-off profile is supported");
    assert!(prepared.per_stamp_rgb);
    assert!(!prepared.enhanced_antialias);
    assert_eq!(prepared.records.len(), 25);
    assert!(prepared.records.iter().all(|record| record[5] == 1.0));
    let bytes: Vec<u8> = prepared
        .records
        .iter()
        .flat_map(|record| record.iter().flat_map(|value| value.to_le_bytes()))
        .collect();
    assert_eq!(bytes.len(), 900);
    assert_eq!(
        format!("{:x}", sha2::Sha256::digest(&bytes)),
        "570044bb059690f865cfa6f4f99c8ba7801573144242ee0913654973b0d0e987"
    );

    // Source ARGB alpha affects final stroke opacity only; palette RGB
    // remains native data and is never changed by RenderTheme.
    for alpha in [0_u8, 128, 255] {
        let mut variant = stroke.clone();
        variant.rendering.as_mut().unwrap().style.color_argb =
            Some((u32::from(alpha) << 24) | 0x0012_3456);
        let light =
            prepare_inkpen2_v9(&variant, Some(profile), RenderTheme::for_canvas(false)).unwrap();
        let dark =
            prepare_inkpen2_v9(&variant, Some(profile), RenderTheme::for_canvas(true)).unwrap();
        assert_eq!(light.records, prepared.records);
        assert_eq!(dark.records, prepared.records);
        assert_eq!(light.color, dark.color);
        assert_eq!(light.opacity, f64::from(f32::from(alpha) / 255.0));
    }

    // Exercise public dispatch from the parsed source, including PDF transport.
    let mut source = stroke.clone();
    source.bbox = BoundingBox {
        x_min: 0.,
        y_min: 0.,
        x_max: 24.,
        y_max: 3.,
    };
    let mut page = page_with_uncolored_stroke();
    page.width = 128;
    page.height = 96;
    page.objects = vec![source.into()];
    let doc = document(page);
    let options = RenderOptions {
        inkpen2_profile: Some(profile),
        chinesebrush_profile: None,
        ..RenderOptions::default()
    };
    let svg = render_document_svg(&doc, &options).remove(0).svg;
    assert_eq!(svg.matches("<radialGradient").count(), 25);
    assert!(!svg.contains("<mask"));
    assert!(!svg.contains("<filter"));

    #[cfg(feature = "pdf")]
    {
        let bytes =
            crate::render_document_pdf(&doc, &options, &crate::PdfOptions::default()).unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let images = pdf
            .objects
            .values()
            .filter_map(pdf_object_dictionary)
            .filter(|dict| {
                dict.get(b"Subtype")
                    .and_then(lopdf::Object::as_name)
                    .is_ok_and(|name| name == b"Image")
            })
            .count();
        assert_eq!(
            images, 0,
            "active AA-off gradients retain vector PDF shading"
        );
    }
}

#[test]
fn inkpen2_out_of_range_rainbow_uses_whole_stroke_fallback() {
    // The native color callback saturates its quotient for this finite
    // offset and can emit RGB far outside [0, 1]. Those values cannot be
    // represented by the admitted SVG and PDF per-stamp paint routes.
    let mut stroke = inkpen2_active_rainbow_hybrid_stroke();
    stroke.rendering.as_mut().unwrap().style.rainbow_offset = Some(1.0e20);
    let profile = InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: false,
    };
    assert!(prepare_inkpen2_v9(&stroke, Some(profile), RenderTheme::for_canvas(false)).is_none());

    stroke.bbox = BoundingBox {
        x_min: 0.,
        y_min: 0.,
        x_max: 24.,
        y_max: 3.,
    };
    let mut page = page_with_uncolored_stroke();
    page.width = 128;
    page.height = 96;
    page.objects = vec![stroke.into()];
    let doc = document(page);
    let options = RenderOptions {
        inkpen2_profile: Some(profile),
        chinesebrush_profile: None,
        ..RenderOptions::default()
    };
    let fallback = RenderOptions {
        inkpen2_profile: None,
        ..options.clone()
    };
    assert_eq!(
        render_document_svg(&doc, &options).remove(0).svg,
        render_document_svg(&doc, &fallback).remove(0).svg
    );
    #[cfg(feature = "pdf")]
    crate::render_document_pdf(&doc, &options, &crate::PdfOptions::default())
        .expect("unsupported rainbow RGB must fall back before PDF registration");
}

#[test]
fn inkpen2_active_rainbow_admission_fails_closed_outside_aa0_contract() {
    type Mutation = fn(&mut Stroke);
    let mutations: [(&str, Mutation); 17] = [
        ("color type 0", |s| {
            s.rendering.as_mut().unwrap().style.color_type_raw = Some(0)
        }),
        ("color type 2", |s| {
            s.rendering.as_mut().unwrap().style.color_type_raw = Some(2)
        }),
        ("color type unknown", |s| {
            s.rendering.as_mut().unwrap().style.color_type_raw = Some(3)
        }),
        ("color type absent", |s| {
            s.rendering.as_mut().unwrap().style.color_type_raw = None
        }),
        ("distance absent", |s| {
            s.rendering.as_mut().unwrap().style.rainbow_distance = None
        }),
        ("distance zero", |s| {
            s.rendering.as_mut().unwrap().style.rainbow_distance = Some(0)
        }),
        ("distance negative", |s| {
            s.rendering.as_mut().unwrap().style.rainbow_distance = Some(-1)
        }),
        ("offset absent", |s| {
            s.rendering.as_mut().unwrap().style.rainbow_offset = None
        }),
        ("offset negative", |s| {
            s.rendering.as_mut().unwrap().style.rainbow_offset = Some(-0.25)
        }),
        ("offset nonfinite", |s| {
            s.rendering.as_mut().unwrap().style.rainbow_offset = Some(f32::NAN)
        }),
        ("palette absent", |s| {
            s.rendering.as_mut().unwrap().style.gradient_colors_argb = None
        }),
        ("palette empty", |s| {
            s.rendering.as_mut().unwrap().style.gradient_colors_argb = Some(vec![])
        }),
        ("palette singleton", |s| {
            s.rendering.as_mut().unwrap().style.gradient_colors_argb = Some(vec![0xffff_0000])
        }),
        ("palette exceeds bound", |s| {
            s.rendering.as_mut().unwrap().style.gradient_colors_argb = Some(vec![0xffff_0000; 257])
        }),
        ("source ARGB absent", |s| {
            s.rendering.as_mut().unwrap().style.color_argb = None
        }),
        ("unknown style tail", |s| {
            s.rendering.as_mut().unwrap().style.first_unparsed_field = Some(26)
        }),
        ("style trailing bytes", |s| {
            s.rendering.as_mut().unwrap().style.trailing_data = vec![1]
        }),
    ];
    let profile = InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: false,
    };
    for (label, mutate) in mutations {
        let mut stroke = inkpen2_active_rainbow_hybrid_stroke();
        mutate(&mut stroke);
        assert!(
            prepare_inkpen2_v9(&stroke, Some(profile), RenderTheme::for_canvas(false)).is_none(),
            "{label} must be rejected"
        );
    }

    let mut stroke = inkpen2_active_rainbow_hybrid_stroke();
    let mut inactive = stroke.clone();
    inactive
        .rendering
        .as_mut()
        .unwrap()
        .properties
        .rainbow_effect = false;
    let solid = prepare_inkpen2_v9(&inactive, Some(profile), RenderTheme::for_canvas(false))
        .expect("inactive type-1 palette retains the existing solid route");
    assert!(!solid.per_stamp_rgb);
    let aa = InkPen2RenderProfile {
        enhanced_antialias: true,
        ..profile
    };
    assert!(prepare_inkpen2_v9(&stroke, Some(aa), RenderTheme::for_canvas(false)).is_none());
    let wrong_resolution = InkPen2RenderProfile {
        screen_width: 2560,
        screen_height: 1600,
        ..profile
    };
    assert!(
        prepare_inkpen2_v9(
            &stroke,
            Some(wrong_resolution),
            RenderTheme::for_canvas(false)
        )
        .is_none()
    );
    assert!(prepare_inkpen2_v9(&stroke, None, RenderTheme::for_canvas(false)).is_none());

    // Thin radii produce coverage below one and are excluded from the
    // measured direct vector/PDF contract.
    stroke.rendering.as_mut().unwrap().style.pen_size = Some(0.4);
    stroke.pen_width = 0.4;
    assert!(prepare_inkpen2_v9(&stroke, Some(profile), RenderTheme::for_canvas(false)).is_none());

    let mut long = inkpen2_active_rainbow_hybrid_stroke();
    long.points = vec![Point { x: 0., y: 0. }, Point { x: 600., y: 0. }];
    long.timestamps = vec![0, 10];
    long.pressures = vec![0.5; 2];
    long.tilts = vec![0.; 2];
    long.orientations = vec![0.; 2];
    assert!(prepare_inkpen2_v9(&long, Some(profile), RenderTheme::for_canvas(false)).is_none());
}

#[test]
fn inkpen2_inactive_gradient_settings_preserve_native_solid_records() {
    // Native Drawing + saved V9 redraw: type 0 and rainbow=false retain
    // the entire 25-record stream with a populated palette, distance 600,
    // or offset .25. Final native payload SHA-256:
    // f0a840909b835207aaa1add58c5379c1c9ea804985276975844811081025d110.
    let profile = InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: false,
    };
    let mut stroke = inkpen2_color_stroke(0xff336699, None);
    stroke
        .points
        .extend([Point { x: 16., y: 3. }, Point { x: 24., y: 3. }]);
    stroke.timestamps = vec![0, 10, 20, 30];
    stroke.pressures = vec![0.2, 0.4, 0.6, 0.8];
    stroke.tilts = vec![0.; 4];
    stroke.orientations = vec![0.; 4];
    let theme = RenderTheme::for_canvas(false);
    let baseline = prepare_inkpen2_v9(&stroke, Some(profile), theme).unwrap();
    assert_eq!(baseline.records.len(), 25);
    let words: Vec<u8> = baseline
        .records
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    use sha2::Digest;
    assert_eq!(
        format!("{:x}", sha2::Sha256::digest(words)),
        "f0a840909b835207aaa1add58c5379c1c9ea804985276975844811081025d110"
    );
    for (distance, offset) in [(0, 0.), (600, 0.), (0, 0.25)] {
        let style = &mut stroke.rendering.as_mut().unwrap().style;
        style.color_type_raw = Some(0);
        style.gradient_colors_argb = Some(vec![0xff336699, 0xffcc8844]);
        style.rainbow_distance = Some(distance);
        style.rainbow_offset = Some(offset);
        let actual = prepare_inkpen2_v9(&stroke, Some(profile), theme).unwrap();
        assert_eq!(actual.records, baseline.records);
        assert_eq!(actual.sample_ends, baseline.sample_ends);
        assert_eq!(actual.color, baseline.color);
        assert_eq!(actual.opacity, baseline.opacity);
    }
}

#[test]
fn inkpen2_constant_rgb_profile_rejects_active_and_unknown_color_modes() {
    let options = RenderOptions {
        inkpen2_profile: Some(InkPen2RenderProfile {
            screen_width: 1920,
            screen_height: 1080,
            enhanced_antialias: false,
        }),
        ..RenderOptions::default()
    };
    let mut stroke = inkpen2_color_stroke(0xff336699, None);
    for (color_type, rainbow) in [
        (0, true),
        (1, true),
        (2, true),
        (3, false),
        (u16::MAX, false),
    ] {
        // Enabled effects and unknown native modes do not inherit the
        // separately verified inactive-effect contract.
        stroke.rendering.as_mut().unwrap().style.color_type_raw = Some(color_type);
        stroke.rendering.as_mut().unwrap().properties.rainbow_effect = rainbow;
        let prepared =
            prepare_stroke_for_page_with_theme(&stroke, RenderTheme::for_canvas(false), &options);
        assert!(
            prepared.inkpen2_v9.is_none(),
            "native color mode {color_type}"
        );
    }
}

#[test]
fn inkpen2_inactive_effect_modes_match_native_solid_geometry_and_paint_input() {
    // The actual InkPen2 Pen::GetPatternable returns null (PenCommon
    // RVA 0x46480). Drawing skips pattern setup, and native type 0/2
    // controls produce this same VBO and full RGBA readback.
    // Native type-2 capture SHA-256:
    // 81c2930aff4c3c3ed1271d434c607f1e193fa43d03f49185bde50fd2d9319bdb.
    // Type 1 forwards red/blue palette but disables rainbow; capture:
    // f98563790d775b882098e36bc83aa612167a6eb0f8f6c9bc350725420307a376.
    let mut stroke = inkpen2_color_stroke(0xff336699, None);
    stroke
        .points
        .extend([Point { x: 16., y: 3. }, Point { x: 24., y: 3. }]);
    stroke.timestamps = vec![0, 10, 20, 30];
    stroke.pressures = vec![0.2, 0.4, 0.6, 0.8];
    stroke.tilts = vec![0.; 4];
    stroke.orientations = vec![0.; 4];
    let theme = RenderTheme::for_canvas(false);
    let profile = InkPen2RenderProfile {
        screen_width: 1440,
        screen_height: 2560,
        enhanced_antialias: false,
    };
    let plain = prepare_inkpen2_v9(&stroke, Some(profile), theme).unwrap();
    use sha2::Digest;
    for (color_type, index, scale) in [(1, 1, 2.), (2, 7, 1.75)] {
        let style = &mut stroke.rendering.as_mut().unwrap().style;
        style.color_type_raw = Some(color_type);
        style.pattern_index = Some(index);
        style.pattern_scale = Some(scale);
        style.gradient_colors_argb = Some(vec![0xffff0000, 0xff0000ff]);
        let prepared = prepare_inkpen2_v9(&stroke, Some(profile), theme).unwrap();
        assert_eq!(prepared.records, plain.records);
        assert_eq!(prepared.sample_ends, plain.sample_ends);
        assert_eq!(prepared.color, plain.color);
        assert_eq!(prepared.opacity, plain.opacity);
        let payload: Vec<u8> = prepared
            .records
            .iter()
            .flatten()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        assert_eq!(
            format!("{:x}", sha2::Sha256::digest(payload)),
            "80ead21b09828b444750eda94ed3bbf2fb7c5628fcce575afc4cb9bfd543e436"
        );
    }
}

#[test]
fn inkpen2_profile_rejects_output_amplification_at_the_generation_budget() {
    let profile = InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: false,
    };
    let mut stroke = inkpen2_color_stroke(0xff000000, None);
    stroke.points = vec![
        Point { x: 0.0, y: 0.0 },
        Point {
            x: 40_000.0,
            y: 0.0,
        },
    ];
    stroke.timestamps = vec![0, 10];
    stroke.pressures = vec![0.2, 0.8];
    stroke.tilts = vec![0.0; 2];
    stroke.orientations = vec![0.0; 2];

    assert!(prepare_inkpen2_v9(&stroke, Some(profile), RenderTheme::for_canvas(false)).is_none());
}

#[test]
fn inkpen2_profile_adapts_rgb_by_theme_but_preserves_native_records_and_alpha() {
    let profile = InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: false,
    };
    let black = inkpen2_color_stroke(0xff00_0000, None);
    let light = prepare_inkpen2_v9(&black, Some(profile), RenderTheme::for_canvas(false)).unwrap();
    let dark = prepare_inkpen2_v9(&black, Some(profile), RenderTheme::for_canvas(true)).unwrap();
    assert_eq!(light.color, Color { r: 0, g: 0, b: 0 });
    assert_eq!(
        dark.color,
        Color {
            r: 255,
            g: 255,
            b: 255
        }
    );
    assert_eq!(light.records, dark.records);
    assert!(light.records.iter().all(|record| record[6..9] == [0.0; 3]));

    // Auto on a page without stored background resolves to the light canvas.
    let page = page_with_uncolored_stroke();
    let auto = RenderTheme::resolve(&page, &DocumentMetadata::default(), RenderColorMode::Auto);
    assert_eq!(
        prepare_inkpen2_v9(&black, Some(profile), auto)
            .unwrap()
            .color,
        light.color
    );
    for (mode, expected) in [
        (RenderColorMode::Light, "stop-color=\"#000000\""),
        (RenderColorMode::Dark, "stop-color=\"#ffffff\""),
        (RenderColorMode::Auto, "stop-color=\"#000000\""),
    ] {
        let mut page = page_with_uncolored_stroke();
        page.objects = vec![black.clone().into()];
        let options = RenderOptions {
            inkpen2_profile: Some(profile),
            chinesebrush_profile: None,
            color_mode: mode,
            ..RenderOptions::default()
        };
        let svg = render_document_svg(&document(page), &options)[0]
            .svg
            .clone();
        assert!(svg.contains(expected), "{mode:?}: {expected}");
    }

    // A stored page background plus compatibility=false suppresses the
    // normal dark-canvas foreground adaptation. The same resolved theme
    // must drive both page SVG and replay metadata.
    let mut page = page_with_uncolored_stroke();
    page.background_color = Some(Color {
        r: 16,
        g: 16,
        b: 16,
    });
    page.objects = vec![black.clone().into()];
    let metadata = DocumentMetadata {
        dark_mode_compatibility: Some(false),
        ..DocumentMetadata::default()
    };
    let resolved = RenderTheme::resolve(&page, &metadata, RenderColorMode::Dark);
    let options = RenderOptions {
        inkpen2_profile: Some(profile),
        chinesebrush_profile: None,
        color_mode: RenderColorMode::Dark,
        ..RenderOptions::default()
    };
    let prepared = prepare_stroke_for_page_with_theme(&black, resolved, &options);
    assert_eq!(prepared.color, "#000000");
    let page_svg = render_document_svg(
        &Document {
            pages: vec![page],
            metadata,
        },
        &options,
    )[0]
    .svg
    .clone();
    assert!(page_svg.contains("stop-color=\"#000000\""));
    assert!(!page_svg.contains("stop-color=\"#ffffff\""));

    let argb = 0x80_336699;
    let override_color = Color {
        r: 10,
        g: 30,
        b: 50,
    };
    let partial = inkpen2_color_stroke(argb, Some(override_color));
    let themed =
        prepare_inkpen2_v9(&partial, Some(profile), RenderTheme::for_canvas(false)).unwrap();
    assert_eq!(themed.color, override_color);
    assert_eq!(themed.opacity, f64::from(128.0_f32 / 255.0_f32));
    let raw = [(51.0_f32 / 255.0), (102.0_f32 / 255.0), (153.0_f32 / 255.0)];
    assert!(themed.records.iter().all(|record| record[6..9] == raw));

    let options = RenderOptions {
        inkpen2_profile: Some(profile),
        chinesebrush_profile: None,
        ..RenderOptions::default()
    };
    let prepared_light =
        prepare_stroke_for_page_with_theme(&partial, RenderTheme::for_canvas(false), &options);
    let prepared_dark =
        prepare_stroke_for_page_with_theme(&partial, RenderTheme::for_canvas(true), &options);
    assert_eq!(prepared_light.color, "#0a1e32");
    assert_eq!(prepared_light.opacity, f64::from(128.0_f32 / 255.0_f32));
    assert_eq!(prepared_dark.color, "#cde1f5");
    assert_eq!(
        prepared_dark.inkpen2_v9.as_ref().unwrap().records,
        themed.records
    );

    let mut page = page_with_uncolored_stroke();
    page.objects = vec![partial.into()];
    let mut options = RenderOptions {
        inkpen2_profile: Some(profile),
        chinesebrush_profile: None,
        ..RenderOptions::default()
    };
    options.color_mode = RenderColorMode::Light;
    let svg = render_document_svg(&document(page), &options)[0]
        .svg
        .clone();
    assert!(svg.contains("stop-color=\"#0a1e32\""));
    assert!(svg.contains(&format!(
        "stop-opacity=\"{}\"",
        f64::from(128.0_f32 / 255.0_f32)
    )));
}

#[test]
fn inkpen2_profile_metadata_cutoffs_match_sequential_replay_parts() {
    let profile = InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: false,
    };
    let mut stroke = inkpen2_color_stroke(0x80_336699, None);
    // Duplicate samples exercise equal adjacent event cutoffs; the terminal
    // suffix belongs to the final source event.
    stroke.points = vec![
        Point { x: 0.0, y: 0.0 },
        Point { x: 8.0, y: 0.0 },
        Point { x: 8.0, y: 0.0 },
        Point { x: 16.0, y: 1.0 },
    ];
    stroke.timestamps = vec![100, 110, 120, 130];
    stroke.pressures = vec![0.2, 0.3, 0.4, 0.5];
    stroke.tilts = vec![0.0; 4];
    stroke.orientations = vec![0.0; 4];
    let page = Page {
        objects: vec![stroke.clone().into()],
        ..page_with_uncolored_stroke()
    };
    let document = document(page);
    let options = RenderOptions {
        inkpen2_profile: Some(profile),
        chinesebrush_profile: None,
        ..RenderOptions::default()
    };
    let theme = RenderTheme::resolve(&document.pages[0], &document.metadata, options.color_mode);
    let prepared = prepare_stroke_for_page_with_theme(&stroke, theme, &options);
    let native = prepared.inkpen2_v9.as_ref().expect("profiled V9 metadata");
    assert_eq!(
        prepared.sample_ends.as_deref(),
        Some(native.sample_ends.as_slice())
    );
    assert_eq!(native.sample_ends.len(), stroke.points.len());
    assert_eq!(native.sample_ends.last(), Some(&native.records.len()));
    let all_parts: Vec<usize> = (1..=native.records.len()).collect();
    for &cutoff in &native.sample_ends {
        let visible: Vec<_> = all_parts
            .iter()
            .copied()
            .filter(|part| *part <= cutoff)
            .collect();
        assert_eq!(visible.len(), cutoff);
        assert!(
            visible
                .iter()
                .enumerate()
                .all(|(index, part)| *part == index + 1)
        );
    }
    assert_eq!(
        stroke.points[1], stroke.points[2],
        "fixture retains duplicate source event"
    );

    let replay = render_layout_page_replay_svg(&document, &layout_document(&document), 0, &options)
        .unwrap()
        .svg;
    let actual_parts: Vec<usize> = roxmltree::Document::parse(&replay)
        .unwrap()
        .descendants()
        .filter_map(|node| node.attribute("data-replay-part"))
        .map(|part| part.parse().unwrap())
        .collect();
    assert_eq!(actual_parts, all_parts);

    let enhanced_options = RenderOptions {
        inkpen2_profile: Some(InkPen2RenderProfile {
            enhanced_antialias: true,
            ..profile
        }),
        ..RenderOptions::default()
    };
    let enhanced_replay =
        render_layout_page_replay_svg(&document, &layout_document(&document), 0, &enhanced_options)
            .unwrap()
            .svg;
    let enhanced_parts: Vec<usize> = roxmltree::Document::parse(&enhanced_replay)
        .unwrap()
        .descendants()
        .filter_map(|node| node.attribute("data-replay-part"))
        .map(|part| part.parse().unwrap())
        .collect();
    assert_eq!(enhanced_parts, all_parts, "AA keeps native source cutoffs");

    let legacy = prepare_stroke_for_page_with_theme(&stroke, theme, &RenderOptions::default());
    assert!(
        legacy.inkpen2_v9.is_none(),
        "no-profile preparation retains fallback"
    );
    assert!(
        !render_document_svg(&document, &RenderOptions::default())[0]
            .svg
            .contains("<radialGradient")
    );
}
