use super::document;
use crate::render::{
    self, ChineseBrushFwidthOutputProfile, ChineseBrushRenderProfile, RenderOptions, RenderTheme,
    render_document_svg,
};
use crate::{Color, Point, layout_document};

#[test]
fn parsed_chinesebrush_missing_color_uses_native_objectstroke_default() {
    let document = crate::parse_bytes(include_bytes!(
        "../../../tests/assets/chinesebrush/synthetic_v3.sdocx"
    ))
    .unwrap();
    let stroke = document.pages[0].strokes().next().unwrap();
    let rendering = stroke.rendering.as_ref().unwrap();
    assert_eq!(
        rendering.pen_name.as_deref(),
        Some("com.samsung.android.sdk.pen.pen.preload.ChineseBrush")
    );
    assert_eq!(rendering.advanced_settings.as_deref(), Some("3;"));
    assert!(rendering.metadata.is_some());
    assert_eq!(rendering.style.color_argb, None);
    assert_eq!(stroke.color, None);

    assert_eq!(
        render::stroke_source_color(stroke),
        Some(Color { r: 0, g: 0, b: 0 })
    );
    assert_eq!(render::stroke_paint(stroke, false).color, "#000000");
    assert_eq!(render::stroke_paint(stroke, true).color, "#ffffff");
    assert_eq!(crate::prepare_stroke(stroke, false).color, "#000000");
    assert_eq!(
        render::prepare_stroke_for_page(stroke, false).color,
        "#000000"
    );
    assert_eq!(
        render::prepare_stroke_for_page_with_theme(
            stroke,
            RenderTheme::for_canvas(false),
            &RenderOptions::default(),
        )
        .color,
        "#000000"
    );
    assert!(
        render_document_svg(&document, &RenderOptions::default())[0]
            .svg
            .contains(r##"stroke="#000000""##)
    );
    let layout = layout_document(&document);
    assert!(
        render::render_layout_page_replay_svg(&document, &layout, 0, &RenderOptions::default(),)
            .unwrap()
            .svg
            .contains(r##"stroke="#000000""##)
    );

    let mut public_override = stroke.clone();
    public_override.color = Some(Color {
        r: 0x33,
        g: 0x66,
        b: 0x99,
    });
    assert_eq!(
        render::stroke_paint(&public_override, false).color,
        "#336699"
    );
    assert_eq!(
        render::prepare_stroke_for_page(&public_override, false).color,
        "#336699"
    );

    let mut saved_override = stroke.clone();
    saved_override.color = None;
    saved_override.rendering.as_mut().unwrap().style.color_argb = Some(0xff12_3456);
    assert_eq!(
        render::stroke_source_color(&saved_override),
        Some(Color {
            r: 0x12,
            g: 0x34,
            b: 0x56
        })
    );

    let mut generic = stroke.clone();
    generic.rendering.as_mut().unwrap().metadata = None;
    assert_eq!(render::stroke_paint(&generic, false).color, "#1a1a1a");

    let mut captured_alias = stroke.clone();
    captured_alias.rendering.as_mut().unwrap().advanced_settings = Some("4;".into());
    assert_eq!(
        render::stroke_paint(&captured_alias, false).color,
        "#000000"
    );
    assert_eq!(render::stroke_paint(&captured_alias, true).color, "#ffffff");

    let mut unknown_version = stroke.clone();
    unknown_version
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = Some("5;".into());
    assert_eq!(
        render::stroke_paint(&unknown_version, false).color,
        "#1a1a1a"
    );
}

#[test]
fn chinesebrush_v1_saved_aliases_match_public_svg_and_pdf() {
    let mut one = crate::parse_bytes(include_bytes!(
        "../../../tests/assets/chinesebrush/synthetic_v3.sdocx"
    ))
    .unwrap();
    let options = RenderOptions {
        chinesebrush_profile: Some(ChineseBrushRenderProfile {
            screen_width: 1920,
            screen_height: 1080,
        }),
        ..RenderOptions::default()
    };
    for color in [None, Some(0xff12_3456)] {
        let rendering = one.pages[0]
            .strokes_mut()
            .next()
            .unwrap()
            .rendering
            .as_mut()
            .unwrap();
        rendering.advanced_settings = Some("1;".into());
        rendering.style.color_argb = color;
        let expected_svg = render_document_svg(&one, &options)[0].svg.clone();
        #[cfg(feature = "pdf")]
        let expected_pdf = crate::render_document_pdf(&one, &options, &Default::default()).unwrap();
        for setting in [None, Some("0;")] {
            let mut alias = one.clone();
            alias.pages[0]
                .strokes_mut()
                .next()
                .unwrap()
                .rendering
                .as_mut()
                .unwrap()
                .advanced_settings = setting.map(str::to_owned);
            assert_eq!(render_document_svg(&alias, &options)[0].svg, expected_svg);
            #[cfg(feature = "pdf")]
            assert_eq!(
                crate::render_document_pdf(&alias, &options, &Default::default()).unwrap(),
                expected_pdf
            );
        }
    }
}

#[test]
fn chinesebrush_v1_captured_color_alpha_matches_public_svg_and_pdf() {
    let receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/chinesebrush-v1-color-alpha-host.json"
    ))
    .unwrap();
    assert_ne!(
        receipt["cases"][0]["input_color_f32_le_hex"],
        receipt["cases"][1]["input_color_f32_le_hex"]
    );
    let mut document = crate::parse_bytes(include_bytes!(
        "../../../tests/assets/chinesebrush/synthetic_v3.sdocx"
    ))
    .unwrap();
    let options = RenderOptions {
        chinesebrush_profile: Some(ChineseBrushRenderProfile {
            screen_width: 1920,
            screen_height: 1080,
        }),
        ..RenderOptions::default()
    };
    let rendering = document.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap();
    rendering.advanced_settings = Some("1;".into());
    rendering.style.color_argb = Some(0xff6c_dd8f);
    let opaque_svg = render_document_svg(&document, &options)[0].svg.clone();
    assert!(opaque_svg.contains("data:image/png;base64,"));
    #[cfg(feature = "pdf")]
    let opaque_pdf = crate::render_document_pdf(&document, &options, &Default::default()).unwrap();
    document.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .style
        .color_argb = Some(0x406c_dd8f);
    assert_eq!(render_document_svg(&document, &options)[0].svg, opaque_svg);
    #[cfg(feature = "pdf")]
    assert_eq!(
        crate::render_document_pdf(&document, &options, &Default::default()).unwrap(),
        opaque_pdf
    );
}

#[test]
fn opt_in_chinesebrush_paints_parsed_records_and_keeps_atomic_fallback() {
    let document = crate::parse_bytes(include_bytes!(
        "../../../tests/assets/chinesebrush/synthetic_v3.sdocx"
    ))
    .unwrap();
    let profile = ChineseBrushRenderProfile {
        screen_width: 1920,
        screen_height: 1080,
    };
    let options = RenderOptions {
        chinesebrush_profile: Some(profile),
        ..RenderOptions::default()
    };
    let paint = render_document_svg(&document, &options).remove(0).svg;
    let paint_xml = roxmltree::Document::parse(&paint).unwrap();
    let images = paint_xml
        .descendants()
        .filter(|node| node.has_tag_name("image"))
        .collect::<Vec<_>>();
    assert_eq!(images.len(), 7, "the native atlas has seven used cells");
    assert!(images.iter().all(|image| {
        image
            .attribute("href")
            .is_some_and(|href| href.starts_with("data:image/png;base64,"))
            && image
                .attribute("image-rendering")
                .is_some_and(|value| value == "optimizeSpeed")
            && image
                .attribute("style")
                .is_some_and(|value| value.contains("image-rendering:pixelated"))
    }));
    let stamps = paint_xml
        .descendants()
        .filter(|node| node.has_tag_name("use"))
        .collect::<Vec<_>>();
    assert_eq!(stamps.len(), 33, "one ordered reference per native dab");
    let oracle = include_bytes!("../../../tests/assets/chinesebrush/native_packed.bin");
    assert_eq!(oracle.len(), stamps.len() * 16);
    let definition_ids = images
        .iter()
        .map(|image| image.attribute("id").unwrap())
        .collect::<Vec<_>>();
    for (stamp, record) in stamps.iter().zip(oracle.as_chunks::<16>().0) {
        let lane = |index: usize| {
            f64::from(f32::from_le_bytes(
                record[index * 4..index * 4 + 4].try_into().unwrap(),
            ))
        };
        let group = stamp.parent_element().unwrap();
        let transform = group
            .attribute("transform")
            .unwrap()
            .parse::<svgtypes::Transform>()
            .unwrap();
        assert_eq!(
            [
                transform.a,
                transform.b,
                transform.c,
                transform.d,
                transform.e,
                transform.f
            ],
            [lane(2), 0.0, 0.0, lane(2), lane(0), lane(1)],
            "public paint must retain native dab geometry and order"
        );
        let tile = lane(3).floor() as usize;
        assert_eq!(
            stamp.attribute("href"),
            Some(format!("#{}", definition_ids[tile]).as_str())
        );
        assert!(stamp.attribute("clip-path").is_some());
    }
    let render_with_size = |size| {
        let mut sized = document.clone();
        sized.pages[0]
            .strokes_mut()
            .next()
            .unwrap()
            .rendering
            .as_mut()
            .unwrap()
            .style
            .pen_size = Some(size);
        render_document_svg(&sized, &options).remove(0).svg
    };
    assert_eq!(render_with_size(0.0), render_with_size(0.4));
    assert_eq!(render_with_size(900.0), render_with_size(800.0));

    let layout = layout_document(&document);
    let replay = render::render_layout_page_replay_svg(&document, &layout, 0, &options)
        .unwrap()
        .svg;
    let replay_xml = roxmltree::Document::parse(&replay).unwrap();
    let replay_stamps = replay_xml
        .descendants()
        .filter(|node| node.has_tag_name("g") && node.attribute("data-replay-part").is_some())
        .collect::<Vec<_>>();
    assert_eq!(replay_stamps.len(), 33);

    let generic = render_document_svg(&document, &RenderOptions::default())
        .remove(0)
        .svg;
    let mut empty_setting = document.clone();
    empty_setting.pages[0]
        .strokes_mut()
        .find(|stroke| {
            stroke.rendering.as_ref().is_some_and(|rendering| {
                rendering.pen_name.as_deref()
                    == Some("com.samsung.android.sdk.pen.pen.preload.ChineseBrush")
                    && rendering.advanced_settings.as_deref() == Some("3;")
            })
        })
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = Some(String::new());
    assert_eq!(
        render_document_svg(&empty_setting, &options).remove(0).svg,
        paint
    );
    let mut unsupported_setting = empty_setting.clone();
    unsupported_setting.pages[0]
        .strokes_mut()
        .find(|stroke| {
            stroke.rendering.as_ref().is_some_and(|rendering| {
                rendering.pen_name.as_deref()
                    == Some("com.samsung.android.sdk.pen.pen.preload.ChineseBrush")
            })
        })
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = Some("5;".into());
    assert_eq!(
        render_document_svg(&empty_setting, &RenderOptions::default())
            .remove(0)
            .svg,
        render_document_svg(&unsupported_setting, &RenderOptions::default())
            .remove(0)
            .svg
    );
    #[cfg(feature = "pdf")]
    let pdf_options = crate::PdfOptions::default();
    #[cfg(feature = "pdf")]
    assert_eq!(
        crate::render_document_pdf(&empty_setting, &options, &pdf_options).unwrap(),
        crate::render_document_pdf(&document, &options, &pdf_options).unwrap()
    );
    #[cfg(feature = "pdf")]
    assert_eq!(
        crate::render_document_pdf(&empty_setting, &RenderOptions::default(), &pdf_options)
            .unwrap(),
        crate::render_document_pdf(
            &unsupported_setting,
            &RenderOptions::default(),
            &pdf_options
        )
        .unwrap()
    );
    let generic_xml = roxmltree::Document::parse(&generic).unwrap();
    assert_eq!(
        generic_xml
            .descendants()
            .filter(|node| node.has_tag_name("image"))
            .count(),
        0,
        "the route remains opt-in"
    );
    assert_eq!(
        generic_xml
            .descendants()
            .filter(|node| node.has_tag_name("use"))
            .count(),
        0,
        "generic fallback has no atlas references"
    );

    let fwidth_options = RenderOptions {
        chinesebrush_profile: Some(profile),
        chinesebrush_fwidth_output_profile: Some(ChineseBrushFwidthOutputProfile {
            pixels_per_page_unit: 10.0,
        }),
        ..RenderOptions::default()
    };
    let fwidth_svg = render_document_svg(&document, &fwidth_options)
        .remove(0)
        .svg;
    let fwidth_xml = roxmltree::Document::parse(&fwidth_svg).unwrap();
    let fwidth_stamps = fwidth_xml
        .descendants()
        .filter(|node| node.has_tag_name("use"))
        .collect::<Vec<_>>();
    assert_eq!(fwidth_stamps.len(), 33);
    assert!(fwidth_stamps.iter().all(|stamp| {
        stamp.attribute("mask").is_some() && stamp.attribute("clip-path").is_none()
    }));
    let masks = fwidth_xml
        .descendants()
        .filter(|node| node.has_tag_name("mask"))
        .collect::<Vec<_>>();
    let distinct_mask_refs = fwidth_stamps
        .iter()
        .map(|stamp| stamp.attribute("mask").unwrap())
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(masks.len(), distinct_mask_refs.len());
    assert!(masks.iter().all(|mask| {
        mask.children()
            .filter(|child| child.has_tag_name("path"))
            .count()
            == 64
            && mask.children().any(|child| child.has_tag_name("circle"))
    }));
    assert_eq!(
        fwidth_xml
            .descendants()
            .filter(|node| node.has_tag_name("radialGradient"))
            .count(),
        masks.len() * 64,
        "masks are reused exactly by source dab radius"
    );

    for invalid_scale in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let invalid = RenderOptions {
            chinesebrush_profile: Some(profile),
            chinesebrush_fwidth_output_profile: Some(ChineseBrushFwidthOutputProfile {
                pixels_per_page_unit: invalid_scale,
            }),
            ..RenderOptions::default()
        };
        assert_eq!(
            render_document_svg(&document, &invalid).remove(0).svg,
            generic,
            "invalid explicit output scales fall back atomically"
        );
    }

    let mut budget_case = document.clone();
    let stroke = budget_case.pages[0].strokes_mut().next().unwrap();
    stroke.points = (0..512)
        .map(|index| Point {
            x: f64::from(index) * 16.0,
            y: 100.0 + f64::from((index % 7) * 3) * 0.01,
        })
        .collect();
    stroke.pressures = (0..512)
        .map(|index| 0.1 + f64::from((index * 37) % 512) * (0.8 / 512.0))
        .collect();
    stroke.timestamps = (0..512).map(|index| i64::from(index * 10)).collect();
    let rendering = stroke.rendering.as_ref().unwrap();
    let source_points = stroke
        .points
        .iter()
        .map(|point| [point.x as f32, point.y as f32])
        .collect::<Vec<_>>();
    let source_pressures = stroke
        .pressures
        .iter()
        .map(|pressure| *pressure as f32)
        .collect::<Vec<_>>();
    let source_times = stroke
        .timestamps
        .iter()
        .map(|time| i32::try_from(*time).unwrap())
        .collect::<Vec<_>>();
    let source_samples = crate::ink::chinesebrush_glv123::run_model_bounded_with_sample_ends(
        &source_points,
        &source_pressures,
        &source_times,
        rendering.style.pen_size.unwrap(),
        3,
        profile.screen_width as i32,
        profile.screen_height as i32,
        i32::from(rendering.tool_type_raw),
        rendering.properties.compressed,
        32_768,
    )
    .unwrap();
    let unique_radii = source_samples
        .records
        .iter()
        .map(|record| record[2].to_bits())
        .collect::<std::collections::HashSet<_>>();
    assert!(
        unique_radii.len() > 128,
        "fixture exercises unique-mask budget"
    );
    assert!(
        render::chinesebrush::prepare(
            budget_case.pages[0].strokes().next().unwrap(),
            profile,
            None,
        )
        .is_some(),
        "the hard-circle control admits this otherwise-supported stroke"
    );
    assert!(
        render::chinesebrush::prepare(
            budget_case.pages[0].strokes().next().unwrap(),
            profile,
            fwidth_options.chinesebrush_fwidth_output_profile,
        )
        .is_none(),
        "more than 128 distinct masks exceed the pre-emission budget"
    );
    let budget_generic = render_document_svg(&budget_case, &RenderOptions::default())
        .remove(0)
        .svg;
    assert_eq!(
        render_document_svg(&budget_case, &fwidth_options)
            .remove(0)
            .svg,
        budget_generic,
        "an over-budget Fwidth stroke falls back atomically"
    );

    let mut unsupported = document.clone();
    unsupported.pages[0]
        .strokes_mut()
        .find(|stroke| {
            stroke.rendering.as_ref().is_some_and(|rendering| {
                rendering.pen_name.as_deref()
                    == Some("com.samsung.android.sdk.pen.pen.preload.ChineseBrush")
            })
        })
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = Some("6;".into());
    let fallback = render_document_svg(&unsupported, &options).remove(0).svg;
    assert_eq!(
        fallback,
        render_document_svg(&unsupported, &RenderOptions::default())
            .remove(0)
            .svg,
        "unsupported settings fall back for the whole stroke"
    );

    let mut over_budget = document.clone();
    let stroke = over_budget.pages[0].strokes_mut().next().unwrap();
    stroke.points = vec![
        Point { x: 0.0, y: 0.0 },
        Point {
            x: 100_000_000.0,
            y: 0.0,
        },
    ];
    stroke.pressures = vec![1.0, 1.0];
    stroke.timestamps = vec![0, 100];
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.properties.compressed = false;
    rendering.style.pen_size = Some(800.0);
    let bounded_fallback = render_document_svg(&over_budget, &options).remove(0).svg;
    let bounded_xml = roxmltree::Document::parse(&bounded_fallback).unwrap();
    assert_eq!(
        bounded_xml
            .descendants()
            .filter(|node| node.has_tag_name("image"))
            .count(),
        0,
        "bounded record generation must fall back atomically"
    );
}
