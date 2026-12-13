use super::{inkpen_v1_contours, prepare_page_inkpen};
#[cfg(feature = "serde")]
use crate::render::tests::fountain_color_stroke;
use crate::render::tests::{document, inkpen_v1_stroke, page_with_uncolored_stroke};
use crate::render::vector::BoundedContours;
use crate::render::{self, RenderColorMode, RenderOptions, RenderTheme, render_document_svg};
use crate::{Color, Point, layout_document};

#[test]
fn inkpen_v4_serialized_setting_fallback_preserves_saved_paint() {
    let mut stroke = inkpen_v1_stroke();
    stroke.rendering.as_mut().unwrap().advanced_settings = Some("18;0;100;".into());
    let theme = RenderTheme::for_canvas(false);
    let valid = RenderOptions {
        inkpen_profile: Some(render::InkPenRenderProfile {
            screen_width: 1920,
            screen_height: 1080,
        }),
        ..RenderOptions::default()
    };
    let invalid = RenderOptions {
        inkpen_profile: Some(render::InkPenRenderProfile {
            screen_width: 0,
            screen_height: 1080,
        }),
        ..RenderOptions::default()
    };
    let missing = RenderOptions::default();
    for (options, viewport) in [
        (&missing, [100, 100]),
        (&invalid, [100, 100]),
        (&valid, [0, 100]),
    ] {
        let paint =
            render::prepare_stroke_for_viewport_with_theme(&stroke, theme, options, viewport);
        assert_eq!(paint.color, "#336699");
        assert_eq!(paint.opacity, 128.0 / 255.0);
        assert_eq!(paint.support, crate::InkSupport::Approximate);
    }

    stroke.rendering.as_mut().unwrap().style.color_argb = None;
    for (options, viewport) in [
        (&missing, [100, 100]),
        (&invalid, [100, 100]),
        (&valid, [0, 100]),
    ] {
        let paint =
            render::prepare_stroke_for_viewport_with_theme(&stroke, theme, options, viewport);
        assert_eq!(paint.color, "#000000");
        assert_eq!(paint.opacity, 1.0);
        assert_eq!(paint.support, crate::InkSupport::Approximate);
    }
}

#[test]
fn inkpen_v1_scaled_preparation_respects_theme_and_viewport() {
    let stroke = inkpen_v1_stroke();
    let mut page = page_with_uncolored_stroke();
    page.background_color = Some(crate::Color { r: 0, g: 0, b: 0 });
    let mut source = document(page);
    source.metadata.dark_mode_compatibility = Some(false);
    source.pages[0].objects = vec![stroke.clone().into()];
    let theme = RenderTheme::resolve(&source.pages[0], &source.metadata, RenderColorMode::Light);
    let options = RenderOptions {
        inkpen_v1_output_scale: Some(4),
        ..RenderOptions::default()
    };
    let page_paint = render::prepare_stroke_for_page_with_theme(&stroke, theme, &options);
    let viewport_paint =
        render::prepare_stroke_for_viewport_with_theme(&stroke, theme, &options, [100, 100]);
    assert_eq!(page_paint.color, "#336699");
    assert_eq!(viewport_paint.color, page_paint.color);
    assert_eq!(viewport_paint.sample_ends, page_paint.sample_ends);
    assert_eq!(viewport_paint.dot_radii, page_paint.dot_radii);
    assert!(
        render_document_svg(&source, &options)[0]
            .svg
            .contains("fill=\"#336699\"")
    );
    let zero = render::prepare_stroke_for_viewport_with_theme(&stroke, theme, &options, [0, 100]);
    let fallback = crate::ink::prepare_stroke_for_context(
        &stroke,
        theme.is_dark(),
        crate::ink::InkRenderContext::CanonicalPage,
    );
    assert_eq!(zero.profile, fallback.profile);
    assert_eq!(zero.points, fallback.points);
    assert_eq!(zero.dot_radii, fallback.dot_radii);
}

#[test]
fn inkpen_v4_opt_in_matches_replay_and_preserves_fallback() {
    let mut stroke = inkpen_v1_stroke();
    stroke.rendering.as_mut().unwrap().advanced_settings = Some("4;".into());
    let profile = render::InkPenRenderProfile {
        screen_width: 1920,
        screen_height: 1080,
    };
    let options = RenderOptions {
        inkpen_profile: Some(profile),
        ..RenderOptions::default()
    };
    assert!(prepare_page_inkpen(&stroke, None).is_none());
    let ink = prepare_page_inkpen(&stroke, Some(profile)).unwrap();
    let direct = crate::ink::prepare_inkpen_v4_for_page(&stroke, 1920, 1080).unwrap();
    assert_eq!(ink.points, direct.points);
    assert_eq!(ink.sample_ends, direct.sample_ends);
    let theme = RenderTheme::for_canvas(false);
    let replay_paint =
        render::prepare_stroke_for_viewport_with_theme(&stroke, theme, &options, [100, 100]);
    let vector = inkpen_v1_contours(
        &ink.points,
        &ink.radii,
        &ink.sample_ends,
        ink.terminal,
        &mut BoundedContours::measure(),
        1,
    )
    .unwrap();
    assert_eq!(
        replay_paint.sample_ends.as_deref(),
        Some(vector.sample_ends.as_slice())
    );
    assert_eq!(replay_paint.color, "#336699");
    assert_eq!(replay_paint.opacity, 128.0 / 255.0);
    let zero = render::prepare_stroke_for_viewport_with_theme(&stroke, theme, &options, [0, 100]);
    let fallback = crate::ink::prepare_stroke_for_context(
        &stroke,
        false,
        crate::ink::InkRenderContext::CanonicalPage,
    );
    assert_eq!(zero.points, fallback.points);
    assert_eq!(zero.profile, fallback.profile);
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.clone().into()];
    let source = document(page);
    let baseline = render_document_svg(&source, &RenderOptions::default())[0]
        .svg
        .clone();
    let normal = render_document_svg(&source, &options)[0].svg.clone();
    assert_ne!(normal, baseline);
    assert!(normal.contains(r##"fill="#336699""##));
    for scale in [0, 1, 9, u32::MAX] {
        let scaled = RenderOptions {
            inkpen_v4_output_scale: Some(scale),
            ..options.clone()
        };
        assert_eq!(render_document_svg(&source, &scaled)[0].svg, normal);
    }
    for scale in [2, 3, 4, 5, 6, 7, 8] {
        let scaled = RenderOptions {
            inkpen_v4_output_scale: Some(scale),
            ..options.clone()
        };
        assert_ne!(render_document_svg(&source, &scaled)[0].svg, normal);
        let scaled_replay =
            render::render_layout_page_replay_svg(&source, &layout_document(&source), 0, &scaled)
                .unwrap()
                .svg;
        assert_ne!(
            scaled_replay,
            render::render_layout_page_replay_svg(&source, &layout_document(&source), 0, &options,)
                .unwrap()
                .svg
        );
        #[cfg(feature = "pdf")]
        assert_ne!(
            crate::render_document_pdf(&source, &scaled, &crate::PdfOptions::default()).unwrap(),
            crate::render_document_pdf(&source, &options, &crate::PdfOptions::default()).unwrap(),
        );
    }
    let no_profile = RenderOptions {
        inkpen_v4_output_scale: Some(4),
        ..RenderOptions::default()
    };
    assert_eq!(render_document_svg(&source, &no_profile)[0].svg, baseline);
    let no_profile_3 = RenderOptions {
        inkpen_v4_output_scale: Some(3),
        ..RenderOptions::default()
    };
    assert_eq!(render_document_svg(&source, &no_profile_3)[0].svg, baseline);
    #[cfg(feature = "pdf")]
    assert_eq!(
        crate::render_document_pdf(&source, &no_profile_3, &crate::PdfOptions::default()).unwrap(),
        crate::render_document_pdf(
            &source,
            &RenderOptions::default(),
            &crate::PdfOptions::default()
        )
        .unwrap()
    );
    let mut v1_source = source.clone();
    let mut v1_stroke = stroke.clone();
    v1_stroke.rendering.as_mut().unwrap().advanced_settings = None;
    v1_source.pages[0].objects = vec![v1_stroke.into()];
    assert_eq!(
        render_document_svg(&v1_source, &options)[0].svg,
        render_document_svg(&v1_source, &no_profile)[0].svg,
    );
    let v4_scale_3 = RenderOptions {
        inkpen_v4_output_scale: Some(3),
        ..options.clone()
    };
    assert_eq!(
        render_document_svg(&v1_source, &v4_scale_3)[0].svg,
        render_document_svg(&v1_source, &options)[0].svg
    );
    let v1_options = RenderOptions {
        inkpen_v1_output_scale: Some(3),
        ..options.clone()
    };
    let v1_base = render_document_svg(&v1_source, &options)[0].svg.clone();
    for scale in [2, 3, 4, 5, 6, 7, 8] {
        let scaled = RenderOptions {
            inkpen_v1_output_scale: Some(scale),
            ..options.clone()
        };
        assert_ne!(render_document_svg(&v1_source, &scaled)[0].svg, v1_base);
    }
    assert_ne!(render_document_svg(&v1_source, &v1_options)[0].svg, v1_base);
    assert_eq!(render_document_svg(&source, &v1_options)[0].svg, normal);
    for scale in [0, 1, 9, u32::MAX] {
        let invalid = RenderOptions {
            inkpen_v1_output_scale: Some(scale),
            ..options.clone()
        };
        assert_eq!(render_document_svg(&v1_source, &invalid)[0].svg, v1_base);
    }
    assert_ne!(
        render::render_layout_page_replay_svg(
            &v1_source,
            &layout_document(&v1_source),
            0,
            &v1_options
        )
        .unwrap()
        .svg,
        render::render_layout_page_replay_svg(
            &v1_source,
            &layout_document(&v1_source),
            0,
            &options
        )
        .unwrap()
        .svg,
    );
    #[cfg(feature = "pdf")]
    assert_ne!(
        crate::render_document_pdf(&v1_source, &v1_options, &crate::PdfOptions::default()).unwrap(),
        crate::render_document_pdf(&v1_source, &options, &crate::PdfOptions::default()).unwrap(),
    );
    let replay =
        render::render_layout_page_replay_svg(&source, &layout_document(&source), 0, &options)
            .unwrap()
            .svg;
    assert!(replay.contains("data-replay-lengths"));
    assert!(replay.contains(r##"fill="#336699""##));
    stroke.rendering.as_mut().unwrap().properties.fixed_width = true;
    assert!(prepare_page_inkpen(&stroke, Some(profile)).is_none());
    let mut unsupported = source.clone();
    unsupported.pages[0].objects = vec![stroke.into()];
    assert_eq!(
        render_document_svg(&unsupported, &options)[0].svg,
        render_document_svg(&unsupported, &RenderOptions::default())[0].svg
    );
    assert!(
        prepare_page_inkpen(
            &inkpen_v1_stroke(),
            Some(render::InkPenRenderProfile {
                screen_width: 0,
                ..profile
            })
        )
        .is_some()
    );
}

#[cfg(feature = "serde")]
#[test]
fn inkpen_profile_missing_from_legacy_options_defaults_to_none() {
    let mut legacy = serde_json::to_value(RenderOptions::default()).unwrap();
    legacy.as_object_mut().unwrap().remove("inkpen_profile");
    let options: RenderOptions = serde_json::from_value(legacy).unwrap();
    assert!(options.inkpen_profile.is_none());
    let profiled = RenderOptions {
        inkpen_profile: Some(render::InkPenRenderProfile {
            screen_width: 1920,
            screen_height: 1080,
        }),
        ..RenderOptions::default()
    };
    let roundtrip: RenderOptions =
        serde_json::from_value(serde_json::to_value(profiled).unwrap()).unwrap();
    assert_eq!(roundtrip.inkpen_profile.unwrap().screen_width, 1920);
    assert_eq!(roundtrip.inkpen_profile.unwrap().screen_height, 1080);
}

#[test]
fn canonical_v1_page_export_uses_saved_source_geometry_alpha_and_replay_prefixes() {
    let stroke = inkpen_v1_stroke();
    let prepared = crate::prepare_stroke_for_page(&stroke, false);
    assert_eq!(prepared.sample_ends.as_deref(), Some(&[0, 0, 0, 25][..]));
    assert_eq!(prepared.opacity, 128.0 / 255.0);
    assert_eq!(prepared.color, "#336699");

    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.into()];
    let source = document(page);
    let normal = render_document_svg(&source, &RenderOptions::default())[0]
        .svg
        .clone();
    let replay = render::render_layout_page_replay_svg(
        &source,
        &layout_document(&source),
        0,
        &RenderOptions::default(),
    )
    .unwrap()
    .svg;
    for (svg, has_replay) in [(&normal, false), (&replay, true)] {
        let xml = roxmltree::Document::parse(svg).unwrap();
        let paths = xml
            .descendants()
            .filter(|node| node.has_tag_name("path"))
            .collect::<Vec<_>>();
        assert_eq!(paths.len(), 1);
        let path = paths[0];
        assert_eq!(path.attribute("fill"), Some("#336699"));
        if has_replay {
            assert_eq!(
                path.attribute("data-replay-lengths")
                    .unwrap()
                    .split(',')
                    .count(),
                25
            );
        } else {
            assert!(path.attribute("data-replay-lengths").is_none());
        }
        assert_eq!(path.attribute("d").unwrap().matches('Z').count(), 25);
        let opacity = xml
            .descendants()
            .find(|node| node.has_tag_name("g") && node.attribute("opacity").is_some())
            .and_then(|node| node.attribute("opacity"))
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert!((opacity - 128.0 / 255.0).abs() < 1e-6);
    }
    assert!(replay.contains("data-replay-stroke=\"0\""));
    assert!(normal.contains("<path"));
    assert!(!normal.contains("<circle"));

    let mut explicit_color = inkpen_v1_stroke();
    explicit_color.color = Some(Color {
        r: 0xaa,
        g: 0xbb,
        b: 0xcc,
    });
    let explicit = crate::prepare_stroke_for_page(&explicit_color, false);
    assert_eq!(explicit.color, "#aabbcc");
    assert_eq!(explicit.opacity, 128.0 / 255.0);

    let mut non_null_setting = inkpen_v1_stroke();
    non_null_setting
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = Some("4;".into());
    let fallback = crate::prepare_stroke_for_page(&non_null_setting, false);
    assert_eq!(fallback.support, crate::InkSupport::Approximate);
    assert!(fallback.sample_ends.is_none());
}

#[test]
fn v1_path_budget_falls_back_consistently_in_metadata_normal_and_replay() {
    let mut stroke = inkpen_v1_stroke();
    let sample_count = 4_000;
    stroke.points = (0..sample_count)
        .map(|i| Point {
            x: i as f64,
            y: 0.0,
        })
        .collect();
    stroke.pressures = vec![1.0; sample_count];
    stroke.timestamps = (0..sample_count as i64).collect();
    stroke.tilts = vec![0.0; sample_count];
    stroke.orientations = vec![0.0; sample_count];

    let ink = crate::ink::prepare_inkpen_v1_for_page(&stroke).unwrap();
    assert!(
        inkpen_v1_contours(
            &ink.points,
            &ink.radii,
            &ink.sample_ends,
            ink.terminal,
            &mut BoundedContours::measure(),
            1,
        )
        .is_none()
    );

    let prepared = crate::prepare_stroke_for_page(&stroke, false);
    assert_ne!(prepared.support, crate::InkSupport::Reconstructed);
    assert!(prepared.sample_ends.is_none());

    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.into()];
    let source = document(page);
    let normal = render_document_svg(&source, &RenderOptions::default())[0]
        .svg
        .clone();
    let replay = render::render_layout_page_replay_svg(
        &source,
        &layout_document(&source),
        0,
        &RenderOptions::default(),
    )
    .unwrap()
    .svg;
    let scale8 = RenderOptions {
        inkpen_v1_output_scale: Some(8),
        ..Default::default()
    };
    assert_eq!(normal, render_document_svg(&source, &scale8)[0].svg);
    assert_eq!(
        replay,
        render::render_layout_page_replay_svg(&source, &layout_document(&source), 0, &scale8)
            .unwrap()
            .svg
    );
    #[cfg(feature = "pdf")]
    assert_eq!(
        crate::render_document_pdf(
            &source,
            &RenderOptions::default(),
            &crate::PdfOptions::default()
        )
        .unwrap(),
        crate::render_document_pdf(&source, &scale8, &crate::PdfOptions::default()).unwrap()
    );
    assert!(!normal.contains("data-replay-lengths"));
    assert!(!replay.contains("data-replay-lengths"));
    assert!(replay.contains("data-replay-stroke=\"0\""));
}

#[cfg(feature = "serde")]
#[test]
fn public_inkpen_alpha_is_applied_once_in_normal_and_replay_svg() {
    for setting in [None, Some(""), Some("4;"), Some("18;0;100;")] {
        let mut stroke = fountain_color_stroke("14;");
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into());
        rendering.advanced_settings = setting.map(str::to_owned);
        rendering.tool_type_raw = 1;
        rendering.style.stroke_type_raw = Some(0);
        rendering.style.color_argb = Some(0x8033_6699);
        let mut page = page_with_uncolored_stroke();
        page.objects = vec![stroke.into()];
        let document = document(page);
        let normal = render_document_svg(&document, &RenderOptions::default())
            .remove(0)
            .svg;
        let layout = layout_document(&document);
        let replay =
            render::render_layout_page_replay_svg(&document, &layout, 0, &RenderOptions::default())
                .unwrap()
                .svg;
        for output in [&normal, &replay] {
            let xml = roxmltree::Document::parse(output).unwrap();
            let groups = xml
                .descendants()
                .filter(|node| node.has_tag_name("g") && node.attribute("opacity").is_some())
                .collect::<Vec<_>>();
            assert_eq!(groups.len(), 1);
            let opacity: f64 = groups[0].attribute("opacity").unwrap().parse().unwrap();
            assert!((opacity - 128.0 / 255.0).abs() < 1e-6);
            let lines = groups[0]
                .descendants()
                .filter(|node| node.has_tag_name("line"))
                .collect::<Vec<_>>();
            if setting.is_none() {
                let paths = groups[0]
                    .descendants()
                    .filter(|node| node.has_tag_name("path"))
                    .collect::<Vec<_>>();
                assert!(lines.is_empty());
                assert_eq!(paths.len(), 1);
                assert_eq!(paths[0].attribute("fill"), Some("#336699"));
                assert!(paths[0].attribute("fill-opacity").is_none());
            } else {
                assert_eq!(lines.len(), 2);
                assert!(lines.iter().all(|node| node.attribute("opacity").is_none()
                    && node.attribute("stroke-opacity").is_none()));
                assert!(
                    lines
                        .iter()
                        .all(|node| node.attribute("stroke") == Some("#336699"))
                );
            }
        }
        let xml = roxmltree::Document::parse(&replay).unwrap();
        if setting.is_none() {
            let path = xml
                .descendants()
                .find(|node| node.has_tag_name("path"))
                .unwrap();
            let lengths = path.attribute("data-replay-lengths").unwrap();
            let stamp_count = lengths.split(',').count();
            assert!(stamp_count > 0);
            assert_eq!(
                path.attribute("d").unwrap().matches('Z').count(),
                stamp_count
            );
        } else {
            let parts = xml
                .descendants()
                .filter(|node| node.has_tag_name("line"))
                .map(|node| node.attribute("data-replay-part").unwrap())
                .collect::<Vec<_>>();
            assert_eq!(parts, ["2", "3"]);
        }
    }
}
