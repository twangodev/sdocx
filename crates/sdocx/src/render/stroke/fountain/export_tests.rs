#[cfg(feature = "pdf")]
use crate::render::tests::pdf_object_dictionary;
use crate::render::tests::{document, fountain_color_stroke, page_with_uncolored_stroke};
use crate::render::{
    self, FountainV14OutputScaleProfile, FountainV16OutputScaleProfile,
    FountainV17OutputScaleProfile, FountainV17RainbowRenderProfile, RenderColorMode, RenderOptions,
    render_document_svg,
};
use crate::{Color, layout_document};
use std::collections::BTreeSet;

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

fn replay_stamp_count(source: &crate::Document, options: &RenderOptions, gradient: &str) -> usize {
    let layout = layout_document(source);
    let replay = render::render_layout_page_replay_svg(source, &layout, 0, options).unwrap();
    let tree = roxmltree::Document::parse(&replay.svg).unwrap();
    assert!(
        tree.descendants()
            .any(|node| node.attribute("data-replay-stroke") == Some("0"))
    );
    let mut count = 0;
    for stamp in tree
        .descendants()
        .filter(|node| node.has_attribute("data-replay-part"))
    {
        count += 1;
        let part = stamp.attribute("data-replay-part").unwrap();
        assert_eq!(part.parse::<usize>().unwrap(), count);
        if count == 1 {
            assert!(super::tests::stamp_gradient(stamp).has_tag_name(gradient));
        }
    }
    assert!(count > 0, "replay includes FountainPen stamps");
    count
}

#[test]
fn scaled_fountain_replay_uses_the_same_stamp_cutoffs_as_page_paint() {
    let options = RenderOptions {
        fountain_v14_output_scale_profile: Some(FountainV14OutputScaleProfile {
            pixels_per_page_unit: 2.0,
        }),
        fountain_v16_output_scale_profile: Some(FountainV16OutputScaleProfile {
            pixels_per_page_unit: 2.0,
        }),
        ..RenderOptions::default()
    };
    let theme = render::RenderTheme::for_canvas(false);
    for (settings, flagged) in [("14;", false), ("18;0;100;", false), ("18;0;100;", true)] {
        let mut stroke = fountain_color_stroke(settings);
        stroke.rendering.as_mut().unwrap().properties.rainbow_effect = flagged;
        let mut page = page_with_uncolored_stroke();
        page.objects = vec![stroke.into()];
        let source = document(page);
        let stroke = source.pages[0].strokes().next().unwrap();
        let gradient = if settings == "14;" {
            "linearGradient"
        } else {
            "radialGradient"
        };
        let count = replay_stamp_count(&source, &options, gradient);
        let prepared = render::prepare_stroke_for_page_with_theme(stroke, theme, &options);
        let viewport =
            render::prepare_stroke_for_viewport_with_theme(stroke, theme, &options, [100, 100]);
        assert_eq!(
            prepared.points.len(),
            count,
            "{settings}, rainbow flag {flagged}"
        );
        assert_eq!(prepared.sample_ends.as_ref().unwrap().last(), Some(&count));
        assert_eq!(prepared.sample_ends, viewport.sample_ends);
        assert_eq!(prepared.fountain_output_scale, Some(2.0));
        assert_ne!(
            count,
            render::prepare_stroke_for_page(stroke, false).points.len()
        );
    }
}

#[test]
fn explicit_fountain_replay_retains_only_the_required_palette() {
    let mut stroke = fountain_color_stroke("18;0;100;");
    stroke.rendering.as_mut().unwrap().properties.rainbow_effect = true;
    let options = RenderOptions {
        fountain_v17_rainbow_profile: Some(FountainV17RainbowRenderProfile {
            palette_argb: vec![0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
            period: 3,
            initial_offset: 0.125,
        }),
        ..RenderOptions::default()
    };
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.into()];
    let source = document(page);
    let stroke = source.pages[0].strokes().next().unwrap();
    let paint = render::prepare_stroke_for_page_with_theme(
        stroke,
        render::RenderTheme::for_canvas(false),
        &options,
    );
    let colors = paint.fountain_v17_rgb.as_ref().unwrap();
    assert_eq!(
        colors.len(),
        replay_stamp_count(&source, &options, "radialGradient")
    );
    assert!(
        colors.capacity() < 32_000,
        "a short stroke retained the entire stamp budget"
    );
}

#[test]
fn flagged_fountain_replay_cutoffs_follow_the_rendered_stamps() {
    let mut stroke = fountain_color_stroke("18;0;100;");
    stroke.rendering.as_mut().unwrap().properties.rainbow_effect = true;
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.into()];
    let source = document(page);
    let entry = source.pages[0].replay_strokes(false).next().unwrap();
    let options = RenderOptions::default();
    let count = replay_stamp_count(&source, &options, "radialGradient");
    assert!(count > entry.stroke.points.len());
    let ends = entry
        .geometry
        .sample_ends
        .as_deref()
        .expect("Fountain stamp cutoffs");
    assert_eq!(ends.len(), entry.stroke.points.len());
    assert_eq!(ends.last(), Some(&count));
    assert_eq!(entry.geometry.points.len(), count);
    assert!(entry.geometry.fountain_v17_rgb.is_none());
    let mut plain = entry.stroke.clone();
    plain.rendering.as_mut().unwrap().properties.rainbow_effect = false;
    let control = render::prepare_stroke_for_page(&plain, false);
    assert_eq!(entry.geometry.sample_ends, control.sample_ends);
    assert_eq!(entry.geometry.dot_radii, control.dot_radii);
}

fn single_stroke_document(stroke: crate::Stroke) -> crate::Document {
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.into()];
    document(page)
}

fn rainbow_flagged_fountain_stroke(advanced_settings: &str) -> crate::Stroke {
    let mut stroke = fountain_color_stroke(advanced_settings);
    stroke.rendering.as_mut().unwrap().properties.rainbow_effect = true;
    stroke
}

fn rainbow_flagged_glv16_document() -> crate::Document {
    single_stroke_document(rainbow_flagged_fountain_stroke("18;0;100;"))
}

fn fountain_v17_rainbow_options(initial_offset: f32) -> RenderOptions {
    RenderOptions {
        fountain_v17_rainbow_profile: Some(FountainV17RainbowRenderProfile {
            palette_argb: vec![0x40e0_2010, 0x8010_20e0, 0x7f40_f010],
            period: 3,
            initial_offset,
        }),
        ..RenderOptions::default()
    }
}

fn fountain_svg(source: &crate::Document, options: &RenderOptions) -> String {
    render_document_svg(source, options).remove(0).svg
}

fn svg_stop_colors<'a>(xml: &'a roxmltree::Document<'_>) -> BTreeSet<&'a str> {
    xml.descendants()
        .filter(|node| node.has_tag_name("stop"))
        .filter_map(|node| node.attribute("stop-color"))
        .collect()
}

#[test]
fn fountain_v17_svg_preserves_glv16_defaults_without_an_explicit_rainbow_profile() {
    let flagged = rainbow_flagged_glv16_document();
    let ordinary = single_stroke_document(fountain_color_stroke("18;0;100;"));
    let ordinary_svg = fountain_svg(&ordinary, &RenderOptions::default());
    let flagged_svg = fountain_svg(&flagged, &RenderOptions::default());
    assert!(flagged_svg.contains("radialGradient"));
    assert_eq!(flagged_svg, ordinary_svg);

    for (mode, expected) in [
        (RenderColorMode::Light, "#000000"),
        (RenderColorMode::Dark, "#ffffff"),
    ] {
        let options = RenderOptions {
            color_mode: mode,
            ..RenderOptions::default()
        };
        let ordinary_svg = fountain_svg(&ordinary, &options);
        let flagged_svg = fountain_svg(&flagged, &options);
        let ordinary_xml = roxmltree::Document::parse(&ordinary_svg).unwrap();
        let flagged_xml = roxmltree::Document::parse(&flagged_svg).unwrap();
        let flagged_colors = svg_stop_colors(&flagged_xml);
        assert_eq!(
            flagged_colors,
            svg_stop_colors(&ordinary_xml),
            "rainbow-flag GLV16 theme {mode:?}"
        );
        assert_eq!(flagged_colors, BTreeSet::from([expected]));
    }

    let scaled = RenderOptions {
        fountain_v17_output_scale_profile: Some(FountainV17OutputScaleProfile {
            pixels_per_page_unit: 4.0,
        }),
        ..RenderOptions::default()
    };
    assert_eq!(fountain_svg(&ordinary, &scaled), ordinary_svg);
}

#[test]
fn fountain_v17_invalid_offset_and_scale_fall_back_for_the_whole_stroke() {
    let source = rainbow_flagged_glv16_document();
    let unsupported = single_stroke_document(rainbow_flagged_fountain_stroke("17;0;100;"));
    let generic_fallback = fountain_svg(&unsupported, &RenderOptions::default());
    assert!(
        roxmltree::Document::parse(&generic_fallback)
            .unwrap()
            .descendants()
            .any(|node| node.has_tag_name(("http://www.w3.org/2000/svg", "line")))
    );
    assert!(!generic_fallback.contains("radialGradient"));

    let invalid_offset = fountain_svg(&source, &fountain_v17_rainbow_options(f32::NAN));
    assert_eq!(
        invalid_offset, generic_fallback,
        "invalid explicit values use whole-stroke fallback"
    );
    assert_ne!(
        invalid_offset,
        fountain_svg(&source, &RenderOptions::default())
    );

    let invalid_scale = RenderOptions {
        fountain_v17_output_scale_profile: Some(FountainV17OutputScaleProfile {
            pixels_per_page_unit: f32::NAN,
        }),
        ..fountain_v17_rainbow_options(0.125)
    };
    assert_eq!(fountain_svg(&source, &invalid_scale), generic_fallback);
}

#[test]
fn fountain_v17_rainbow_svg_keeps_fractional_colors_at_unit_scale() {
    let source = rainbow_flagged_glv16_document();
    let options = fountain_v17_rainbow_options(0.125);
    let unscaled = fountain_svg(&source, &options);
    let xml = roxmltree::Document::parse(&unscaled).unwrap();
    assert!(
        svg_stop_colors(&xml).len() > 3,
        "per-stamp RGB retains fractional channels"
    );
    assert!(
        xml.descendants()
            .any(|node| node.has_tag_name("radialGradient"))
    );

    let unit_scale = RenderOptions {
        fountain_v17_output_scale_profile: Some(FountainV17OutputScaleProfile {
            pixels_per_page_unit: 1.0,
        }),
        ..options
    };
    assert_eq!(fountain_svg(&source, &unit_scale), unscaled);
}

#[test]
fn fountain_v17_rainbow_svg_ignores_the_v16_scale_profile() {
    let source = rainbow_flagged_glv16_document();
    let v17_scale = RenderOptions {
        fountain_v17_output_scale_profile: Some(FountainV17OutputScaleProfile {
            pixels_per_page_unit: 2.0,
        }),
        ..fountain_v17_rainbow_options(0.125)
    };
    let scaled = fountain_svg(&source, &v17_scale);
    let both_scales = RenderOptions {
        fountain_v16_output_scale_profile: Some(FountainV16OutputScaleProfile {
            pixels_per_page_unit: 0.5,
        }),
        ..v17_scale
    };
    assert_eq!(fountain_svg(&source, &both_scales), scaled);
}

#[test]
fn fountain_v17_overflowing_scale_falls_back_in_svg_and_replay_geometry() {
    let mut wide = rainbow_flagged_fountain_stroke("18;0;100;");
    wide.pen_width = 20.0;
    wide.rendering.as_mut().unwrap().style.pen_size = Some(20.0);
    let source = single_stroke_document(wide);
    let wide = source.pages[0].strokes().next().unwrap();
    let theme = render::RenderTheme::for_canvas(false);
    let options = fountain_v17_rainbow_options(0.125);
    let unscaled = render::prepare_stroke_for_page_with_theme(wide, theme, &options);
    assert!(
        unscaled
            .dot_radii
            .as_ref()
            .unwrap()
            .iter()
            .any(|radius| *radius > 1.0)
    );

    let overflowing = RenderOptions {
        fountain_v17_output_scale_profile: Some(FountainV17OutputScaleProfile {
            pixels_per_page_unit: f32::MAX,
        }),
        ..options
    };
    let replay = render::prepare_stroke_for_page_with_theme(wide, theme, &overflowing);
    assert!(replay.fountain_v17_rgb.is_none());
    assert!(replay.dot_radii.is_none());
    assert_eq!(replay.points.as_ref(), wide.points);
    let generic_fallback = fountain_svg(&source, &fountain_v17_rainbow_options(f32::NAN));
    assert_eq!(fountain_svg(&source, &overflowing), generic_fallback);
}

#[cfg(feature = "pdf")]
#[test]
fn fountain_rainbow_flagged_glv16_paint_is_culled_outside_the_page_slice() {
    let source = rainbow_flagged_glv16_document();
    let layout = layout_document(&source);
    let request = [render::PageSceneRequest::sliced(&layout.pages[0], 80, 10, false).unwrap()];
    let mut cache = render::DocumentTextCache::default();
    let mut progress = |_: crate::Progress| {};
    let sliced = cache
        .render_layout_page_scene_requests(
            &source,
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

#[cfg(feature = "pdf")]
#[test]
fn fountain_v17_rainbow_pdf_keeps_vector_shading_and_the_initial_palette_color() {
    let source = rainbow_flagged_glv16_document();
    let options = fountain_v17_rainbow_options(0.125);
    let bytes =
        crate::render_document_pdf(&source, &options, &crate::PdfOptions::default()).unwrap();
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    assert_eq!(pdf.get_pages().len(), 1);
    let dictionaries = pdf.objects.values().filter_map(pdf_object_dictionary);
    assert!(
        dictionaries.clone().all(|dictionary| {
            dictionary
                .get(b"Subtype")
                .and_then(lopdf::Object::as_name)
                .ok()
                != Some(b"Image".as_slice())
        }),
        "the explicit rainbow profile must retain vector paint"
    );
    assert!(
        dictionaries.clone().any(|dictionary| {
            dictionary
                .get(b"ShadingType")
                .and_then(lopdf::Object::as_i64)
                .ok()
                == Some(3)
        }),
        "stamp coverage must remain vector shading"
    );

    // The first native V17 color is fractional RGB. The PDF SVG parser rounds
    // it to bytes, so check the actual transported color.
    let initial_palette_color = dictionaries
        .flat_map(|dictionary| [b"C0", b"C1"].map(|key| dictionary.get(key)))
        .filter_map(|entry| entry.and_then(lopdf::Object::as_array).ok())
        .any(|channels| {
            channels.len() == 3
                && channels
                    .iter()
                    .zip([198., 32., 42.])
                    .all(|(channel, byte)| {
                        channel
                            .as_float()
                            .is_ok_and(|value| (value - byte / 255.).abs() < 0.00002)
                    })
        });
    assert!(
        initial_palette_color,
        "PDF must retain the initial palette color"
    );
}

#[test]
fn fountain_svg_keeps_reconstructed_ink_as_vector_primitives() {
    let mut stroke = super::test_stroke();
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
