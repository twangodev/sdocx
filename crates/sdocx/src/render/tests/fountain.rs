#[cfg(feature = "pdf")]
use super::pdf_object_dictionary;
use super::{document, fountain_color_stroke, page_with_uncolored_stroke};
use crate::render::{
    self, FountainV14OutputScaleProfile, FountainV16OutputScaleProfile,
    FountainV17OutputScaleProfile, FountainV17RainbowRenderProfile, RenderColorMode, RenderOptions,
    render_document_svg,
};
use crate::{Color, Stroke, layout_document};

#[cfg(feature = "pdf")]
#[test]
#[ignore = "large actual-source slice raster oracle; set SDOCX_QUIZ_SDOCX and SDOCX_CS61_SDOCX"]
fn actual_fountain_slice_culling_matches_same_viewport_without_culling() {
    fn intervals(case: &str) -> Vec<(u32, u32)> {
        match case {
            "quiz" => std::iter::once((0, 1485))
                .chain((0..10).map(|index| (1485 + index * 1527, 1527)))
                .collect(),
            "cs61" => vec![
                (0, 1397),
                (1397, 1397),
                (2794, 1398),
                (4192, 1398),
                (5590, 1397),
                (6987, 1398),
                (8385, 1398),
                (9783, 1397),
                (11180, 1398),
                (12578, 1398),
                (13976, 1397),
                (15373, 1398),
                (16771, 1398),
                (18169, 1397),
                (19566, 1398),
                (20964, 1398),
                (22362, 1398),
                (23760, 1397),
                (25157, 1397),
                (26554, 1398),
            ],
            _ => panic!("unknown actual fixture {case}"),
        }
    }

    fn raster(svg: &str, width: u32, height: u32) -> resvg::tiny_skia::Pixmap {
        let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default())
            .expect("rendered slice SVG parses");
        let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
            .expect("slice raster dimensions fit memory");
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        pixmap
    }

    fn assert_visible_native_ink_preserved(
        expected_entries: &[&crate::render::native_ink::NativeInk],
        actual_entries: &[&crate::render::native_ink::NativeInk],
        y: u32,
        height: u32,
    ) {
        use crate::render::native_ink::{NativeInk, NativeInkPayload};

        fn same_entry(expected: &NativeInk, actual: &NativeInk) -> bool {
            if expected.bounds != actual.bounds
                || expected.opacity.to_bits() != actual.opacity.to_bits()
            {
                return false;
            }
            match (&expected.payload, &actual.payload) {
                (
                    NativeInkPayload::Mesh {
                        mesh: expected,
                        color: expected_color,
                    },
                    NativeInkPayload::Mesh {
                        mesh: actual,
                        color: actual_color,
                    },
                ) => expected_color == actual_color && expected == actual,
                (
                    NativeInkPayload::Radial {
                        records: expected,
                        saved_alpha: expected_alpha,
                        enhanced_antialias: expected_enhanced,
                    },
                    NativeInkPayload::Radial {
                        records: actual,
                        saved_alpha: actual_alpha,
                        enhanced_antialias: actual_enhanced,
                    },
                ) => {
                    expected == actual
                        && expected_alpha.to_bits() == actual_alpha.to_bits()
                        && expected_enhanced == actual_enhanced
                }
                (
                    NativeInkPayload::RadialCircles {
                        records: expected,
                        saved_alpha: expected_alpha,
                    },
                    NativeInkPayload::RadialCircles {
                        records: actual,
                        saved_alpha: actual_alpha,
                    },
                ) => expected == actual && expected_alpha.to_bits() == actual_alpha.to_bits(),
                _ => false,
            }
        }

        fn removable_outside_fountain(entry: &NativeInk, y: u32, height: u32) -> bool {
            let NativeInkPayload::RadialCircles {
                records,
                saved_alpha,
            } = &entry.payload
            else {
                return false;
            };
            let b = entry.bounds;
            [b.x_min, b.y_min, b.x_max, b.y_max, entry.opacity]
                .into_iter()
                .all(f64::is_finite)
                && b.x_min <= b.x_max
                && b.y_min <= b.y_max
                && saved_alpha.is_finite()
                && records.iter().flatten().all(|v| v.is_finite())
                && (b.y_max < f64::from(y) || b.y_min > f64::from(y) + f64::from(height))
        }

        let mut actual = actual_entries.iter().copied().peekable();
        for &expected in expected_entries {
            if actual.peek().is_some_and(|next| same_entry(expected, next)) {
                actual.next();
            } else {
                assert!(
                    removable_outside_fountain(expected, y, height),
                    "visible or non-Fountain native ink was removed or changed"
                );
            }
        }
        assert!(
            actual.next().is_none(),
            "native ink was added, changed, or reordered"
        );
    }

    for (case, variable) in [("quiz", "SDOCX_QUIZ_SDOCX"), ("cs61", "SDOCX_CS61_SDOCX")] {
        let path = std::env::var_os(variable)
            .unwrap_or_else(|| panic!("set {variable} to the actual {case} fixture"));
        let document = crate::parse(&path).expect("actual source note parses");
        let layout = layout_document(&document);
        assert_eq!(
            layout.pages.len(),
            1,
            "fixture must remain one visible page"
        );
        let layout_page = &layout.pages[0];
        let options = RenderOptions::default();
        let fonts = render::fonts::FontBook::default();
        let mut cache = render::DocumentTextCache::default();

        for (index, (y, height)) in intervals(case).into_iter().enumerate() {
            let request = render::PageSceneRequest::sliced(layout_page, y, height, false)
                .expect("captured native slice is valid");
            let requests = [request.with_fountain_paint_culling(false), request];
            let scenes = cache.render_layout_page_scene_requests(
                &document,
                &requests,
                &options,
                &fonts,
                &mut |_| {},
            );
            let (without_culling, with_culling) = (&scenes[0], &scenes[1]);
            assert_eq!(without_culling.page.width, with_culling.page.width);
            assert_eq!(without_culling.page.height, with_culling.page.height);
            assert_eq!(
                without_culling.page.text_diagnostics,
                with_culling.page.text_diagnostics
            );
            assert_eq!(
                without_culling.page.object_diagnostics,
                with_culling.page.object_diagnostics
            );
            assert_eq!(
                without_culling.page.geometry_diagnostics,
                with_culling.page.geometry_diagnostics
            );
            assert_eq!(
                without_culling.page.paint_diagnostics,
                with_culling.page.paint_diagnostics
            );
            assert_eq!(without_culling.text.len(), with_culling.text.len());
            assert_visible_native_ink_preserved(
                &without_culling
                    .ink
                    .iter()
                    .map(|(_, entry)| entry)
                    .collect::<Vec<_>>(),
                &with_culling
                    .ink
                    .iter()
                    .map(|(_, entry)| entry)
                    .collect::<Vec<_>>(),
                y,
                height,
            );

            let width = with_culling.page.width;
            let pixmap_without_culling = raster(&without_culling.page.svg, width, height);
            let pixmap_with_culling = raster(&with_culling.page.svg, width, height);
            let reference_circles = without_culling.page.svg.matches("<circle ").count();
            let culled_circles = with_culling.page.svg.matches("<circle ").count();
            assert!(
                culled_circles < reference_circles,
                "{case} slice {index} [{y}, {}) did not cull any Fountain stamps",
                y + height
            );
            if pixmap_without_culling.data() != pixmap_with_culling.data() {
                let first_difference = pixmap_without_culling
                    .data()
                    .iter()
                    .zip(pixmap_with_culling.data())
                    .position(|(left, right)| left != right)
                    .unwrap();
                panic!(
                    "{case} slice {index} [{y}, {}) differs at byte {first_difference}",
                    y + height
                );
            }
            eprintln!(
                "slice-equivalence case={case} index={index} y={y} height={height} circles={reference_circles}->{culled_circles} pixels=exact",
            );
        }
    }
}

#[test]
fn public_fountain_v14_scale_profile_keeps_svg_and_pdf_vector_output() {
    let mut page = page_with_uncolored_stroke();
    page.width = 64;
    page.height = 64;
    page.objects = vec![fountain_color_stroke("14;").into()];
    let document = document(page);
    let canonical = render_document_svg(&document, &RenderOptions::default())
        .remove(0)
        .svg;
    let options = RenderOptions {
        fountain_v14_output_scale_profile: Some(FountainV14OutputScaleProfile {
            pixels_per_page_unit: 2.0,
        }),
        ..RenderOptions::default()
    };
    let scaled = render_document_svg(&document, &options).remove(0).svg;
    assert_ne!(scaled, canonical);
    assert!(scaled.contains("<mask"));
    assert!(scaled.contains("radialGradient"));
    assert!(!scaled.contains("<image"));
    let invalid = RenderOptions {
        fountain_v14_output_scale_profile: Some(FountainV14OutputScaleProfile {
            pixels_per_page_unit: f32::NAN,
        }),
        ..RenderOptions::default()
    };
    assert_eq!(
        render_document_svg(&document, &invalid).remove(0).svg,
        canonical
    );
    #[cfg(feature = "pdf")]
    {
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
        assert_eq!(images, 0, "the V14 scale profile remains vector PDF paint");
    }
}

#[test]
fn public_fountain_v16_scale_profile_is_explicit_and_v16_only() {
    let mut page = page_with_uncolored_stroke();
    page.width = 64;
    page.height = 64;
    page.objects = vec![fountain_color_stroke("18;0;100;").into()];
    let note = document(page);
    let canonical = render_document_svg(&note, &RenderOptions::default())
        .remove(0)
        .svg;
    let unit = RenderOptions {
        fountain_v16_output_scale_profile: Some(FountainV16OutputScaleProfile {
            pixels_per_page_unit: 1.0,
        }),
        ..RenderOptions::default()
    };
    assert_eq!(
        render_document_svg(&note, &unit).remove(0).svg,
        canonical,
        "explicit unit scale preserves the default SVG bytes"
    );
    let scaled = RenderOptions {
        fountain_v16_output_scale_profile: Some(FountainV16OutputScaleProfile {
            pixels_per_page_unit: 2.0,
        }),
        ..RenderOptions::default()
    };
    let scaled_svg = render_document_svg(&note, &scaled).remove(0).svg;
    assert_ne!(scaled_svg, canonical);
    assert!(!scaled_svg.contains("<image"));
    let invalid = RenderOptions {
        fountain_v16_output_scale_profile: Some(FountainV16OutputScaleProfile {
            pixels_per_page_unit: f32::NAN,
        }),
        ..RenderOptions::default()
    };
    assert_eq!(
        render_document_svg(&note, &invalid).remove(0).svg,
        canonical,
        "invalid scale falls back for the whole stroke"
    );
    let over_budget = RenderOptions {
        fountain_v16_output_scale_profile: Some(FountainV16OutputScaleProfile {
            pixels_per_page_unit: 20_000.0,
        }),
        ..RenderOptions::default()
    };
    assert_eq!(
        render_document_svg(&note, &over_budget).remove(0).svg,
        canonical,
        "an over-budget scale preserves canonical whole-stroke rendering"
    );

    let mut rainbow_stroke = fountain_color_stroke("18;0;100;");
    let rendering = rainbow_stroke.rendering.as_mut().unwrap();
    rendering.properties.rainbow_effect = true;
    rendering.properties.fixed_width = false;
    rendering.properties.stylus_channels = true;
    rendering.tool_type_raw = 2;
    rendering.style.rainbow_distance = Some(37);
    rendering.style.rainbow_offset = Some(2.75);
    rendering.style.gradient_colors_argb = Some(vec![0xffff_0000, 0xff00_ff00, 0xff00_00ff]);
    let mut rainbow_page = page_with_uncolored_stroke();
    rainbow_page.width = 64;
    rainbow_page.height = 64;
    rainbow_page.objects = vec![rainbow_stroke.into()];
    let rainbow_note = document(rainbow_page);
    let rainbow_canonical = render_document_svg(&rainbow_note, &RenderOptions::default())
        .remove(0)
        .svg;
    let rainbow_unit = render_document_svg(&rainbow_note, &unit).remove(0).svg;
    assert_eq!(rainbow_unit, rainbow_canonical);
    let rainbow_scaled = render_document_svg(&rainbow_note, &scaled).remove(0).svg;
    assert_ne!(rainbow_scaled, rainbow_canonical);
    assert!(!rainbow_scaled.contains("<image"));
    assert_eq!(
        render_document_svg(&rainbow_note, &over_budget)
            .remove(0)
            .svg,
        rainbow_canonical,
        "over-budget flag-ignored V16 keeps its canonical sampler"
    );

    let mut v14_page = page_with_uncolored_stroke();
    v14_page.width = 64;
    v14_page.height = 64;
    v14_page.objects = vec![fountain_color_stroke("14;").into()];
    let v14 = document(v14_page);
    assert_eq!(
        render_document_svg(&v14, &scaled).remove(0).svg,
        render_document_svg(&v14, &RenderOptions::default())
            .remove(0)
            .svg,
        "V16 output scale does not affect saved V14 strokes"
    );
}

#[test]
fn public_fountain_missing_color_uses_native_default_without_changing_other_fallbacks() {
    let fountain_rgb = |svg: &str| {
        let xml = roxmltree::Document::parse(svg).unwrap();
        let Some(matrix) = xml
            .descendants()
            .find(|node| node.has_tag_name("feColorMatrix"))
        else {
            let colors = xml
                .descendants()
                .filter(|node| node.has_tag_name("stop"))
                .map(|node| node.attribute("stop-color").unwrap())
                .collect::<Vec<_>>();
            let color = colors.first().expect("V16 colored radial gradient stops");
            assert!(colors.iter().all(|candidate| candidate == color));
            let color = color.strip_prefix('#').unwrap();
            assert_eq!(color.len(), 6);
            return [0, 2, 4].map(|offset| {
                f64::from(u8::from_str_radix(&color[offset..offset + 2], 16).unwrap()) / 255.
            });
        };
        let matrix = matrix.attribute("values").unwrap();
        let values = matrix
            .split_whitespace()
            .map(|value| value.parse::<f64>().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(values.len(), 20);
        [values[4], values[9], values[14]]
    };

    for setting in ["14;", "18;0;100;"] {
        for (mode, expected) in [
            (RenderColorMode::Light, [0., 0., 0.]),
            (RenderColorMode::Dark, [1., 1., 1.]),
        ] {
            let mut page = page_with_uncolored_stroke();
            page.objects = vec![fountain_color_stroke(setting).into()];
            let svg = render_document_svg(
                &document(page),
                &RenderOptions {
                    color_mode: mode,
                    ..RenderOptions::default()
                },
            )
            .remove(0)
            .svg;
            assert_eq!(fountain_rgb(&svg), expected, "{setting}, {mode:?}");
        }
    }

    let mut explicit = fountain_color_stroke("18;0;100;");
    explicit.color = Some(Color {
        r: 0x33,
        g: 0x66,
        b: 0x99,
    });
    explicit.rendering.as_mut().unwrap().style.color_argb = Some(0xff33_6699);
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![explicit.into()];
    let svg = render_document_svg(&document(page), &RenderOptions::default())
        .remove(0)
        .svg;
    let actual = fountain_rgb(&svg);
    for (actual, expected) in actual.into_iter().zip([51., 102., 153.].map(|v| v / 255.)) {
        assert!((actual - expected).abs() < 1e-6);
    }

    let mut unsupported = fountain_color_stroke("17;0;100;");
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![unsupported.clone().into()];
    let svg = render_document_svg(&document(page), &RenderOptions::default())
        .remove(0)
        .svg;
    assert!(svg.contains(r##"stroke="#1a1a1a""##));
    assert!(!svg.contains("<feColorMatrix"));

    unsupported.rendering = None;
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![unsupported.into()];
    let svg = render_document_svg(&document(page), &RenderOptions::default())
        .remove(0)
        .svg;
    assert!(svg.contains(r##"stroke="#1a1a1a""##));
}

#[test]
fn fountain_v17_rainbow_is_explicit_and_invalid_profiles_fall_back_atomically() {
    let mut stroke = fountain_color_stroke("18;0;100;");
    stroke.rendering.as_mut().unwrap().properties.rainbow_effect = true;
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.into()];
    let fountain_document = document(page);

    let plain_glv16 = render_document_svg(&fountain_document, &RenderOptions::default())
        .remove(0)
        .svg;
    assert!(plain_glv16.contains("radialGradient"));
    let mut unsupported_fallback_stroke = fountain_color_stroke("17;0;100;");
    unsupported_fallback_stroke
        .rendering
        .as_mut()
        .unwrap()
        .properties
        .rainbow_effect = true;
    let mut unsupported_page = page_with_uncolored_stroke();
    unsupported_page.objects = vec![unsupported_fallback_stroke.into()];
    let generic_fallback =
        render_document_svg(&document(unsupported_page), &RenderOptions::default())
            .remove(0)
            .svg;
    assert!(
        roxmltree::Document::parse(&generic_fallback)
            .unwrap()
            .descendants()
            .any(|node| node.has_tag_name(("http://www.w3.org/2000/svg", "line")))
    );
    assert!(!generic_fallback.contains("radialGradient"));

    let invalid = render_document_svg(
        &fountain_document,
        &RenderOptions {
            fountain_v17_rainbow_profile: Some(FountainV17RainbowRenderProfile {
                palette_argb: vec![0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
                period: 3,
                initial_offset: f32::NAN,
            }),
            ..RenderOptions::default()
        },
    )
    .remove(0)
    .svg;
    assert_eq!(
        invalid, generic_fallback,
        "invalid explicit values use whole-stroke fallback"
    );
    assert_ne!(invalid, plain_glv16);

    let output_scale_one = render_document_svg(
        &fountain_document,
        &RenderOptions {
            fountain_v17_rainbow_profile: Some(FountainV17RainbowRenderProfile {
                palette_argb: vec![0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
                period: 3,
                initial_offset: 0.125,
            }),
            fountain_v17_output_scale_profile: Some(FountainV17OutputScaleProfile {
                pixels_per_page_unit: 1.0,
            }),
            ..RenderOptions::default()
        },
    )
    .remove(0)
    .svg;
    let unscaled_explicit = render_document_svg(
        &fountain_document,
        &RenderOptions {
            fountain_v17_rainbow_profile: Some(FountainV17RainbowRenderProfile {
                palette_argb: vec![0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
                period: 3,
                initial_offset: 0.125,
            }),
            ..RenderOptions::default()
        },
    )
    .remove(0)
    .svg;
    assert_eq!(output_scale_one, unscaled_explicit);
    let v17_scale_with_v16_profile = render_document_svg(
        &fountain_document,
        &RenderOptions {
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
        },
    )
    .remove(0)
    .svg;
    let v17_scale_only = render_document_svg(
        &fountain_document,
        &RenderOptions {
            fountain_v17_rainbow_profile: Some(FountainV17RainbowRenderProfile {
                palette_argb: vec![0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
                period: 3,
                initial_offset: 0.125,
            }),
            fountain_v17_output_scale_profile: Some(FountainV17OutputScaleProfile {
                pixels_per_page_unit: 2.0,
            }),
            ..RenderOptions::default()
        },
    )
    .remove(0)
    .svg;
    assert_eq!(v17_scale_with_v16_profile, v17_scale_only);

    let invalid_output_scale = render_document_svg(
        &fountain_document,
        &RenderOptions {
            fountain_v17_rainbow_profile: Some(FountainV17RainbowRenderProfile {
                palette_argb: vec![0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
                period: 3,
                initial_offset: 0.125,
            }),
            fountain_v17_output_scale_profile: Some(FountainV17OutputScaleProfile {
                pixels_per_page_unit: f32::NAN,
            }),
            ..RenderOptions::default()
        },
    )
    .remove(0)
    .svg;
    assert_eq!(invalid_output_scale, generic_fallback);
    let mut wide_stroke = fountain_color_stroke("18;0;100;");
    wide_stroke.pen_width = 20.0;
    wide_stroke.rendering.as_mut().unwrap().style.pen_size = Some(20.0);
    wide_stroke
        .rendering
        .as_mut()
        .unwrap()
        .properties
        .rainbow_effect = true;
    let wide_prepared = crate::ink::prepare_stroke_for_context_with_fountain_v17_rainbow(
        &wide_stroke,
        crate::ink::InkRenderContext::CanonicalPage,
        &[0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
        3,
        0.125,
        None,
    );
    assert!(
        wide_prepared
            .dot_radii
            .as_ref()
            .unwrap()
            .iter()
            .any(|radius| *radius > 1.0)
    );
    let mut wide_page = page_with_uncolored_stroke();
    wide_page.objects = vec![wide_stroke.into()];
    let wide_document = document(wide_page);
    let wide_generic = render_document_svg(
        &wide_document,
        &RenderOptions {
            fountain_v17_rainbow_profile: Some(FountainV17RainbowRenderProfile {
                palette_argb: vec![0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
                period: 3,
                initial_offset: f32::NAN,
            }),
            ..RenderOptions::default()
        },
    )
    .remove(0)
    .svg;
    let overflowing_derived_scale = render_document_svg(
        &wide_document,
        &RenderOptions {
            fountain_v17_rainbow_profile: Some(FountainV17RainbowRenderProfile {
                palette_argb: vec![0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
                period: 3,
                initial_offset: 0.125,
            }),
            fountain_v17_output_scale_profile: Some(FountainV17OutputScaleProfile {
                pixels_per_page_unit: f32::MAX,
            }),
            ..RenderOptions::default()
        },
    )
    .remove(0)
    .svg;
    assert_eq!(overflowing_derived_scale, wide_generic);

    let mut ordinary = fountain_color_stroke("18;0;100;");
    ordinary
        .rendering
        .as_mut()
        .unwrap()
        .properties
        .rainbow_effect = false;
    let mut ordinary_page = page_with_uncolored_stroke();
    ordinary_page.objects = vec![ordinary.clone().into()];
    let ordinary_document = document(ordinary_page);
    let ordinary_default = render_document_svg(&ordinary_document, &RenderOptions::default())
        .remove(0)
        .svg;
    let mut rainbow_flag_control = ordinary.clone();
    rainbow_flag_control
        .rendering
        .as_mut()
        .unwrap()
        .properties
        .rainbow_effect = true;
    let mut rainbow_flag_page = page_with_uncolored_stroke();
    rainbow_flag_page.objects = vec![rainbow_flag_control.into()];
    let rainbow_flag_default =
        render_document_svg(&document(rainbow_flag_page), &RenderOptions::default())
            .remove(0)
            .svg;
    assert_eq!(rainbow_flag_default, ordinary_default);
    let stop_colors = |svg: &str| {
        roxmltree::Document::parse(svg)
            .unwrap()
            .descendants()
            .filter(|node| node.has_tag_name("stop"))
            .filter_map(|node| node.attribute("stop-color").map(str::to_owned))
            .collect::<std::collections::BTreeSet<_>>()
    };
    for (mode, expected) in [
        (RenderColorMode::Light, "#000000"),
        (RenderColorMode::Dark, "#ffffff"),
    ] {
        let themed = render_document_svg(
            &document({
                let mut page = page_with_uncolored_stroke();
                page.objects = vec![ordinary.clone().into()];
                page
            }),
            &RenderOptions {
                color_mode: mode,
                ..RenderOptions::default()
            },
        )
        .remove(0)
        .svg;
        let mut themed_rainbow = ordinary.clone();
        themed_rainbow
            .rendering
            .as_mut()
            .unwrap()
            .properties
            .rainbow_effect = true;
        let mut themed_page = page_with_uncolored_stroke();
        themed_page.objects = vec![themed_rainbow.into()];
        let rainbow_svg = render_document_svg(
            &document(themed_page),
            &RenderOptions {
                color_mode: mode,
                ..RenderOptions::default()
            },
        )
        .remove(0)
        .svg;
        assert_eq!(
            stop_colors(&rainbow_svg),
            stop_colors(&themed),
            "rainbow-flag GLV16 theme {mode:?}"
        );
        assert_eq!(
            stop_colors(&rainbow_svg),
            [expected.to_owned()]
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
        );
    }

    let replay_layout = layout_document(&fountain_document);
    let replay = render::render_layout_page_replay_svg(
        &fountain_document,
        &replay_layout,
        0,
        &RenderOptions::default(),
    )
    .unwrap()
    .svg;
    let replay_xml = roxmltree::Document::parse(&replay).unwrap();
    assert!(
        replay_xml
            .descendants()
            .any(|node| node.attribute("data-replay-stroke") == Some("0"))
    );
    assert!(
        replay_xml
            .descendants()
            .any(|node| node.attribute("data-replay-part").is_some())
    );
    assert!(replay.contains("radialGradient"));

    #[cfg(feature = "pdf")]
    {
        let request =
            [render::PageSceneRequest::sliced(&replay_layout.pages[0], 80, 10, false).unwrap()];
        let mut cache = render::DocumentTextCache::default();
        let mut progress = |_: crate::Progress| {};
        let sliced = cache
            .render_layout_page_scene_requests(
                &fountain_document,
                &request,
                &RenderOptions::default(),
                &crate::render::fonts::FontBook::default(),
                &mut progress,
            )
            .remove(0)
            .page
            .svg;
        assert!(!sliced.contains("radialGradient"));
        assert!(!sliced.contains("<polyline"));
    }
    let ordinary_scaled = render_document_svg(
        &ordinary_document,
        &RenderOptions {
            fountain_v17_output_scale_profile: Some(FountainV17OutputScaleProfile {
                pixels_per_page_unit: 4.0,
            }),
            ..RenderOptions::default()
        },
    )
    .remove(0)
    .svg;
    assert_eq!(ordinary_scaled, ordinary_default);

    let options = RenderOptions {
        fountain_v17_rainbow_profile: Some(FountainV17RainbowRenderProfile {
            palette_argb: vec![0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
            period: 3,
            initial_offset: 0.125,
        }),
        ..RenderOptions::default()
    };
    let actual = render_document_svg(&fountain_document, &options)
        .remove(0)
        .svg;
    let xml = roxmltree::Document::parse(&actual).unwrap();
    let colors = xml
        .descendants()
        .filter(|node| node.has_tag_name("stop"))
        .filter_map(|node| node.attribute("stop-color"))
        .collect::<std::collections::BTreeSet<_>>();
    assert!(
        colors.len() > 3,
        "per-stamp RGB retains fractional channels"
    );
    assert!(
        xml.descendants()
            .any(|node| node.has_tag_name("radialGradient"))
    );

    let layout = layout_document(&fountain_document);
    let replay = render::render_layout_page_replay_svg(&fountain_document, &layout, 0, &options)
        .unwrap()
        .svg;
    let replay_xml = roxmltree::Document::parse(&replay).unwrap();
    let parts = replay_xml
        .descendants()
        .filter_map(|node| node.attribute("data-replay-part"))
        .collect::<Vec<_>>();
    assert!(!parts.is_empty());
    assert!(parts.iter().all(|part| part.parse::<usize>().unwrap() > 0));

    #[cfg(feature = "pdf")]
    {
        let bytes =
            crate::render_document_pdf(&fountain_document, &options, &crate::PdfOptions::default())
                .unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        assert_eq!(pdf.get_pages().len(), 1);
        let dictionaries = pdf.objects.values().filter_map(pdf_object_dictionary);
        let mut radial_shadings = 0;
        let mut initial_palette_color = false;
        for dictionary in dictionaries {
            // The first native V17 color is fractional RGB. The PDF SVG
            // parser rounds it to bytes, so check the actual transported
            // color as well as the presence of vector shading.
            for key in [b"C0", b"C1"] {
                if let Ok(channels) = dictionary.get(key).and_then(lopdf::Object::as_array)
                    && channels.len() == 3
                {
                    initial_palette_color |=
                        channels
                            .iter()
                            .zip([198., 32., 42.])
                            .all(|(channel, byte)| {
                                channel
                                    .as_float()
                                    .is_ok_and(|value| (value - byte / 255.).abs() < 0.00002)
                            });
                }
            }
            assert_ne!(
                dictionary
                    .get(b"Subtype")
                    .and_then(lopdf::Object::as_name)
                    .ok(),
                Some(b"Image".as_slice()),
                "the explicit rainbow profile must retain vector paint"
            );
            radial_shadings += usize::from(
                dictionary
                    .get(b"ShadingType")
                    .and_then(lopdf::Object::as_i64)
                    .ok()
                    == Some(3),
            );
        }
        assert!(
            radial_shadings > 0,
            "stamp coverage must remain vector shading"
        );
        assert!(
            initial_palette_color,
            "PDF must retain the initial palette color"
        );
    }
}

#[test]
fn fountain_v17_profile_serde_preserves_legacy_default_and_explicit_controls() {
    let mut legacy = serde_json::to_value(RenderOptions::default()).unwrap();
    legacy
        .as_object_mut()
        .unwrap()
        .remove("fountain_v17_rainbow_profile");
    legacy
        .as_object_mut()
        .unwrap()
        .remove("fountain_v17_output_scale_profile");
    legacy
        .as_object_mut()
        .unwrap()
        .remove("fountain_v16_output_scale_profile");
    let restored: RenderOptions = serde_json::from_value(legacy).unwrap();
    assert!(restored.fountain_v17_rainbow_profile.is_none());
    assert!(restored.fountain_v17_output_scale_profile.is_none());
    assert!(restored.fountain_v16_output_scale_profile.is_none());
    let profile = FountainV17RainbowRenderProfile {
        palette_argb: vec![0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
        period: 3,
        initial_offset: 0.125,
    };
    let restored: FountainV17RainbowRenderProfile =
        serde_json::from_value(serde_json::to_value(&profile).unwrap()).unwrap();
    assert_eq!(restored, profile);
    let output_scale = FountainV17OutputScaleProfile {
        pixels_per_page_unit: 2.0,
    };
    let restored: FountainV17OutputScaleProfile =
        serde_json::from_value(serde_json::to_value(output_scale).unwrap()).unwrap();
    assert_eq!(restored, output_scale);
    let output_scale = FountainV16OutputScaleProfile {
        pixels_per_page_unit: 0.5,
    };
    let restored: FountainV16OutputScaleProfile =
        serde_json::from_value(serde_json::to_value(output_scale).unwrap()).unwrap();
    assert_eq!(restored, output_scale);
}

#[test]
fn fountain_svg_keeps_reconstructed_ink_as_vector_primitives() {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../conformance/fountain-v14.json")).unwrap();
    let mut stroke: Stroke = serde_json::from_value(reference["stroke"].clone()).unwrap();
    stroke.points = vec![
        crate::Point { x: 10., y: 10. },
        crate::Point { x: 30., y: 20. },
        crate::Point { x: 40., y: 40. },
    ];
    stroke.pressures = vec![0.2, 0.7, 0.4];
    stroke.timestamps = vec![0, 10, 20];
    stroke.tilts = vec![0.4, 0.6, 0.5];
    for (tool, fixed_width) in [1, 2, 3]
        .into_iter()
        .flat_map(|tool| [false, true].map(|fixed| (tool, fixed)))
    {
        stroke.rendering.as_mut().unwrap().tool_type_raw = tool;
        stroke.rendering.as_mut().unwrap().properties.fixed_width = fixed_width;
        assert!(
            crate::prepare_stroke(&stroke, false)
                .dot_directions
                .is_some()
        );
        let mut page = page_with_uncolored_stroke();
        page.objects = vec![stroke.clone().into()];
        let rendered = render_document_svg(&document(page), &RenderOptions::default());
        assert!(rendered[0].svg.contains("<linearGradient"));
        assert!(rendered[0].svg.contains("<circle "));
        assert!(!rendered[0].svg.contains("<image"));
        assert_eq!(rendered[0].svg.matches("<feColorMatrix").count(), 1);
    }
}
