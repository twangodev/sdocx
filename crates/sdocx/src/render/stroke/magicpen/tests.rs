#[cfg(feature = "pdf")]
use super::{MagicPenMinimumDot, magicpen_minimum_dot_cell};
use super::{magicpen_v1_contours, magicpen_v1_vector_path};
use crate::render::tests::{document, inkpen_v1_stroke, page_with_uncolored_stroke};
use crate::render::vector::BoundedContours;
use crate::render::{self, RenderOptions, render_document_svg};
use crate::{Point, Stroke, layout_document};

fn magicpen_v1_stroke() -> Stroke {
    let mut stroke = inkpen_v1_stroke();
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.MagicPen".into());
    rendering.advanced_settings = Some("1;".into());
    rendering.tool_type_raw = 2;
    rendering.properties.compressed = false;
    stroke.points.truncate(3);
    stroke.pressures.truncate(3);
    stroke.timestamps.truncate(3);
    stroke.tilts.truncate(3);
    stroke.orientations.truncate(3);
    stroke
}

#[test]
fn magicpen_minimum_dot_grid_requires_explicit_pixel_origin() {
    let mut stroke = magicpen_v1_stroke();
    stroke.points = vec![Point { x: 8.5, y: 8.5 }; 3];
    stroke.pressures = vec![0.0; 3];
    stroke.pen_width = 0.4;
    stroke.rendering.as_mut().unwrap().style.pen_size = Some(0.4);
    let mut page = page_with_uncolored_stroke();
    page.width = 32;
    page.height = 32;
    page.objects = vec![stroke.into()];
    let source = document(page);
    let svg = |scale, grid| {
        render_document_svg(
            &source,
            &RenderOptions {
                magicpen_output_scale: scale,
                magicpen_host_minimum_dot_grid: grid,
                ..Default::default()
            },
        )[0]
        .svg
        .clone()
    };
    assert_eq!(svg(None, false), svg(None, true));
    assert_ne!(svg(Some(1), false), svg(Some(1), true));
    assert_eq!(svg(Some(2), false), svg(Some(2), true));
    #[cfg(feature = "pdf")]
    {
        let pdf = |grid| {
            crate::render_document_pdf(
                &source,
                &RenderOptions {
                    magicpen_output_scale: Some(1),
                    magicpen_host_minimum_dot_grid: grid,
                    ..Default::default()
                },
                &crate::PdfOptions::default(),
            )
            .unwrap()
        };
        assert_ne!(pdf(false), pdf(true));
    }
}

#[cfg(feature = "pdf")]
#[test]
fn magicpen_minimum_dot_matches_translated_native_alpha_controls() {
    for (x, y, extent, expected) in [
        (3.25_f32, 3.25_f32, 32, (3, 3, 43)),
        (16.5, 16.5, 32, (16, 16, 64)),
        (33.25, 50.75, 64, (33, 50, 43)),
        (200.5, 150.5, 256, (200, 150, 64)),
    ] {
        let record = [x.to_bits(), y.to_bits(), 0.5_f32.to_bits()];
        let MagicPenMinimumDot::Cell { x, y, alpha } =
            magicpen_minimum_dot_cell(&[record], [extent, extent]).unwrap()
        else {
            panic!("expected an occupied cell")
        };
        assert_eq!((x, y, (alpha * 255.0).round() as u8), expected);
    }
}

fn source_stroke(samples: &[(f32, f32, f32, i64)], size: f32, curved: bool) -> Stroke {
    let mut stroke = magicpen_v1_stroke();
    stroke.points = samples
        .iter()
        .map(|&(x, y, _, _)| Point {
            x: x.into(),
            y: y.into(),
        })
        .collect();
    stroke.pressures = samples.iter().map(|&(_, _, p, _)| p.into()).collect();
    stroke.timestamps = samples.iter().map(|&(_, _, _, t)| t).collect();
    stroke.tilts = vec![0.0; samples.len()];
    stroke.orientations = vec![0.0; samples.len()];
    stroke.pen_width = size;
    let style = stroke.rendering.as_mut().unwrap();
    style.properties.compressed = curved;
    style.style.pen_size = Some(size);
    stroke
}

const BRUSH_SAMPLES: [(f32, f32, f32, i64); 3] = [
    (0.0, 0.0, 0.3, 100),
    (10.0, 0.0, 0.6, 110),
    (20.0, 2.0, 1.0, 120),
];

fn native_record_digest(records: &[[u32; 3]]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for word in records.iter().flatten() {
        hash.update(word.to_le_bytes());
    }
    format!("{:x}", hash.finalize())
}

#[test]
fn magicpen_uncompressed_records_match_native_source() {
    let stroke = source_stroke(&BRUSH_SAMPLES, 10.0, false);
    let prepared = crate::ink::prepare_magicpen_v1_source(&stroke).unwrap();
    assert_eq!(
        native_record_digest(&prepared.records),
        "170dda4d45a289d32db43b8450b2221d44c4090414ee2da65283c9ce652f1522"
    );
}

#[test]
fn magicpen_output_scale_is_opt_in_and_replay_stays_canonical() {
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![magicpen_v1_stroke().into()];
    let source = document(page);
    let svg = |scale| {
        render_document_svg(
            &source,
            &RenderOptions {
                magicpen_output_scale: scale,
                ..Default::default()
            },
        )[0]
        .svg
        .clone()
    };
    let canonical = svg(None);
    assert_eq!(svg(Some(1)), canonical);
    assert_eq!(svg(Some(3)), canonical);
    assert_eq!(svg(Some(0)), canonical);
    assert_ne!(svg(Some(2)), canonical);
    assert_ne!(svg(Some(4)), svg(Some(2)));
    let replay = |scale| {
        render::render_layout_page_replay_svg(
            &source,
            &layout_document(&source),
            0,
            &RenderOptions {
                magicpen_output_scale: scale,
                ..Default::default()
            },
        )
        .unwrap()
        .svg
    };
    assert_eq!(replay(None), replay(Some(4)));
    #[cfg(feature = "pdf")]
    {
        let slice = |scale| {
            let layout = layout_document(&source);
            let request = render::PageSceneRequest::sliced(&layout.pages[0], 0, 50, false).unwrap();
            render::DocumentTextCache::default()
                .render_layout_page_scene_requests(
                    &source,
                    &[request],
                    &RenderOptions {
                        magicpen_output_scale: scale,
                        ..Default::default()
                    },
                    &render::fonts::FontBook::default(),
                    &mut |_| {},
                )
                .remove(0)
                .page
                .svg
        };
        assert_eq!(slice(None), slice(Some(4)));
    }
    let mut child = crate::PageObject::from(magicpen_v1_stroke());
    child.content = crate::PageObjectContent::Descendant(Box::new(child.content));
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![child];
    let descendant = document(page);
    let descendant_svg = |scale| {
        render_document_svg(
            &descendant,
            &RenderOptions {
                magicpen_output_scale: scale,
                ..Default::default()
            },
        )[0]
        .svg
        .clone()
    };
    assert_eq!(descendant_svg(None), descendant_svg(Some(4)));
    #[cfg(feature = "pdf")]
    {
        let pdf = |scale| {
            crate::render_document_pdf(
                &source,
                &RenderOptions {
                    magicpen_output_scale: scale,
                    ..Default::default()
                },
                &crate::PdfOptions::default(),
            )
            .unwrap()
        };
        assert_eq!(pdf(None), pdf(Some(0)));
        assert_ne!(pdf(None), pdf(Some(4)));
    }
}

#[test]
fn canonical_magicpen_v1_page_export_uses_source_contours_and_event_prefixes() {
    let stroke = magicpen_v1_stroke();
    let prepared = crate::prepare_stroke_for_page(&stroke, false);
    assert_eq!(prepared.profile, Some("MagicPen"));
    assert_eq!(prepared.support, crate::InkSupport::Reconstructed);
    assert_eq!(prepared.sample_ends.as_deref(), Some(&[0, 6, 12][..]));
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
        assert_eq!(path.attribute("d").unwrap().matches('M').count(), 12);
        assert_eq!(path.attribute("d").unwrap().matches('Z').count(), 12);
        if has_replay {
            let lengths = path.attribute("data-replay-lengths").unwrap();
            assert_eq!(lengths.split(',').count(), 12);
            let values = lengths
                .split(',')
                .map(|value| value.parse::<usize>().unwrap())
                .collect::<Vec<_>>();
            let stroke = magicpen_v1_stroke();
            let prepared = crate::prepare_stroke_for_page(&stroke, false);
            for count in prepared.sample_ends.unwrap() {
                // Match the web ReplaySvg cutoff contract, including the
                // empty initial event and a six-stamp intermediate event.
                let end = if count >= values.len() {
                    path.attribute("d").unwrap().len()
                } else {
                    count.checked_sub(1).map_or(0, |index| values[index])
                };
                let prefix = &path.attribute("d").unwrap()[..end];
                assert_eq!(prefix.matches('M').count(), count);
                assert!(prefix.is_empty() || prefix.ends_with('Z'));
            }
        } else {
            assert!(path.attribute("data-replay-lengths").is_none());
        }
        let opacity = xml
            .descendants()
            .find(|node| node.has_tag_name("g") && node.attribute("opacity").is_some())
            .and_then(|node| node.attribute("opacity"))
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert!((opacity - 128.0 / 255.0).abs() < 1e-6);
    }
    assert!(replay.contains(r#"data-replay-stroke="0""#));

    let mut fallback = magicpen_v1_stroke();
    fallback.rendering.as_mut().unwrap().advanced_settings = Some("2;".into());
    assert_eq!(
        crate::prepare_stroke_for_page(&fallback, false).support,
        crate::InkSupport::Approximate
    );
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![fallback.into()];
    let fallback_svg = render_document_svg(&document(page), &RenderOptions::default())[0]
        .svg
        .clone();
    assert!(!fallback_svg.contains("data-replay-lengths"));
    assert!(!fallback_svg.contains(r##"fill="#336699""##));

    let mut budget = magicpen_v1_stroke();
    budget.rendering.as_mut().unwrap().properties.compressed = false;
    let count = 2_000;
    budget.points = (0..count)
        .map(|index| Point {
            x: index as f64 * 2.0,
            y: 0.0,
        })
        .collect();
    budget.pressures = vec![1.0; count];
    budget.timestamps = (0..count as i64).collect();
    budget.tilts = vec![0.0; count];
    budget.orientations = vec![0.0; count];
    let ink = crate::ink::prepare_magicpen_v1_source(&budget).unwrap();
    assert!(magicpen_v1_vector_path(&ink, false, 1).is_none());
    assert!(magicpen_v1_vector_path(&ink, false, 4).is_none());
    let mut budget_page = page_with_uncolored_stroke();
    budget_page.objects = vec![budget.clone().into()];
    let budget_document = document(budget_page);
    let baseline = render_document_svg(&budget_document, &RenderOptions::default())[0]
        .svg
        .clone();
    let scaled = render_document_svg(
        &budget_document,
        &RenderOptions {
            magicpen_output_scale: Some(4),
            ..Default::default()
        },
    )[0]
    .svg
    .clone();
    assert_eq!(baseline, scaled);
    let prepared = crate::prepare_stroke_for_page(&budget, false);
    assert_eq!(prepared.support, crate::InkSupport::Approximate);
    assert!(prepared.sample_ends.is_none());
}

#[test]
fn magicpen_v1_curved_public_replay_matches_native_records_and_sample_cutoffs() {
    for (id, source, digest, ends) in [
        (
            "tool2_baseline",
            BRUSH_SAMPLES.as_slice(),
            "48fab498fb7b870d2fb0ebcf3d725efbcf1352324592286aa9082df635b1377d",
            [0, 0, 8].as_slice(),
        ),
        (
            "curve_2point_axis_equality_1_5",
            &[(0.0, 0.0, 0.0, 100), (1.5, 0.0, 1.0, 111)],
            "9e65d403e1cadd0f1dffcb4b47cf2611b4fdfa3e0fd88c0cac538364b5f53f2d",
            [0, 4].as_slice(),
        ),
        (
            "curve_all_duplicates_varied_pressure",
            &[
                (0., 0., 0., 100),
                (0., 0., 0.25, 111),
                (0., 0., 0.5, 127),
                (0., 0., 0.75, 143),
                (0., 0., 1., 162),
            ],
            "b2654eddde7df9f4f5224eba751633de1f94b891ab2c0dced7ba163386b54675",
            [0, 0, 0, 0, 1].as_slice(),
        ),
    ] {
        let stroke = source_stroke(source, 10.0, true);
        let ink = crate::ink::prepare_magicpen_v1_source(&stroke).unwrap();
        assert_eq!(native_record_digest(&ink.records), digest, "{id}");
        let count = ink.records.len();
        let prepared = crate::prepare_stroke_for_page(&stroke, false);
        assert_eq!(prepared.support, crate::InkSupport::Reconstructed, "{id}");
        assert_eq!(prepared.sample_ends.as_deref(), Some(ends), "{id} cutoffs");
        let mut page = page_with_uncolored_stroke();
        page.objects = vec![stroke.clone().into()];
        let document = document(page);
        let normal = render_document_svg(&document, &RenderOptions::default()).remove(0);
        let replay = render::render_layout_page_replay_svg(
            &document,
            &layout_document(&document),
            0,
            &RenderOptions::default(),
        )
        .unwrap();
        let xml = roxmltree::Document::parse(&replay.svg).unwrap();
        let path = xml
            .descendants()
            .find(|node| node.has_tag_name("path"))
            .unwrap();
        let data = path.attribute("d").unwrap();
        let lengths: Vec<usize> = path
            .attribute("data-replay-lengths")
            .unwrap()
            .split(',')
            .map(|value| value.parse().unwrap())
            .collect();
        assert_eq!(lengths.len(), count, "{id} prepared-record prefixes");
        for &end in ends {
            let bytes = end.checked_sub(1).map_or(0, |index| lengths[index]);
            assert_eq!(
                data[..bytes].matches('M').count(),
                end,
                "{id} replay cutoff"
            );
        }
        let normal_xml = roxmltree::Document::parse(&normal.svg).unwrap();
        let normal_path = normal_xml
            .descendants()
            .find(|node| node.has_tag_name("path"))
            .unwrap();
        assert_eq!(
            normal_path.attribute("d"),
            Some(data),
            "{id} stable geometry"
        );
        assert!(!normal.svg.contains("<image"));
        if id == "tool2_baseline" {
            #[cfg(feature = "pdf")]
            {
                let bytes = crate::render_svg_pages_pdf(&[normal], &Default::default()).unwrap();
                let pdf = lopdf::Document::load_mem(&bytes).unwrap();
                assert!(!pdf.objects.values().any(|object| {
                    object.as_stream().ok().is_some_and(|stream| {
                        stream
                            .dict
                            .get(b"Subtype")
                            .ok()
                            .and_then(|value| value.as_name().ok())
                            == Some(b"Image")
                    })
                }));
            }
        }
    }
}

#[test]
fn magicpen_v1_native_zero_pressure_dot_retains_vector_and_zoom_coverage() {
    // Native transparent 1x witness: center (8.25,8.25), stored radius
    // 0.5, one visible pixel RGBA [4,8,12,20]. The old half-coverage
    // contour collapsed this native stamp to a zero-area path.
    let mut stroke = magicpen_v1_stroke();
    stroke.points = vec![Point { x: 8.25, y: 8.25 }; 3];
    stroke.pressures = vec![0.0; 3];
    stroke.pen_width = 0.4;
    stroke.rendering.as_mut().unwrap().style.pen_size = Some(0.4);
    stroke.rendering.as_mut().unwrap().style.color_argb = Some(0xff33_6699);
    let ink = crate::ink::prepare_magicpen_v1_source(&stroke).unwrap();
    assert_eq!(
        ink.records,
        vec![[8.25_f32.to_bits(), 8.25_f32.to_bits(), 0.5_f32.to_bits()]]
    );
    assert_eq!(ink.sample_ends, vec![0, 0, 0]);
    assert_eq!(ink.terminal_range, 0..1);
    let raster = |stroke: Option<Stroke>, scale: u32| {
        let mut page = page_with_uncolored_stroke();
        page.objects.clear();
        if let Some(stroke) = stroke {
            page.objects.push(stroke.into());
        }
        let rendered = render_document_svg(&document(page), &RenderOptions::default()).remove(0);
        assert!(!rendered.svg.contains("<image"));
        let tree = resvg::usvg::Tree::from_str(&rendered.svg, &Default::default()).unwrap();
        let mut pixels =
            resvg::tiny_skia::Pixmap::new(rendered.width * scale, rendered.height * scale).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(scale as f32, scale as f32),
            &mut pixels.as_mut(),
        );
        pixels.data().to_vec()
    };
    // resvg still drops this subpixel phase at 1x. Check the unchanged
    // exported contour at 2x/4x; the old zero-area contour stays blank.
    for scale in [2, 4] {
        let blank = raster(None, scale);
        assert!(raster(Some(stroke.clone()), scale) != blank);
        let mut transparent = stroke.clone();
        transparent.rendering.as_mut().unwrap().style.color_argb = Some(0x0033_6699);
        assert!(raster(Some(transparent), scale) == blank);
    }
}

#[test]
fn magicpen_v1_public_exports_use_native_thick_stroke_repeat_counts() {
    for (size, count) in [(500.0, 8), (800.0, 6)] {
        let stroke = source_stroke(
            &[
                (0., 0., 0.1, 100),
                (24.26, 0., 0.1, 111),
                (48.52, 0., 0.1, 122),
            ],
            size,
            false,
        );
        let prepared = crate::prepare_stroke_for_page(&stroke, false);
        assert_eq!(
            prepared.support,
            crate::InkSupport::Reconstructed,
            "size {size}"
        );
        assert_eq!(
            prepared.sample_ends.as_deref(),
            Some(&[0, count / 2, count][..]),
            "size {size}"
        );
        let mut page = page_with_uncolored_stroke();
        page.objects = vec![stroke.into()];
        let svg = render_document_svg(&document(page), &RenderOptions::default()).remove(0);
        let xml = roxmltree::Document::parse(&svg.svg).unwrap();
        let path = xml
            .descendants()
            .find(|node| node.has_tag_name("path"))
            .unwrap();
        assert_eq!(
            path.attribute("d").unwrap().matches('M').count(),
            count,
            "size {size}"
        );
    }
}

#[test]
fn magicpen_v1_omitted_native_style_defaults_preserve_public_exports() {
    let exports = |stroke: Stroke| {
        let prepared = crate::prepare_stroke_for_page(&stroke, false);
        assert_eq!(prepared.support, crate::InkSupport::Reconstructed);
        assert_eq!(prepared.sample_ends.as_deref(), Some(&[0, 6, 12][..]));
        let mut page = page_with_uncolored_stroke();
        page.objects = vec![stroke.into()];
        let source = document(page);
        let normal = render_document_svg(&source, &RenderOptions::default()).remove(0);
        let replay = render::render_layout_page_replay_svg(
            &source,
            &layout_document(&source),
            0,
            &RenderOptions::default(),
        )
        .unwrap();
        (normal, replay)
    };
    let expected = exports(magicpen_v1_stroke());
    for (stroke_type, color_type) in [(None, Some(0)), (Some(0), None), (None, None)] {
        let mut stroke = magicpen_v1_stroke();
        let style = &mut stroke.rendering.as_mut().unwrap().style;
        style.stroke_type_raw = stroke_type;
        style.color_type_raw = color_type;
        crate::prepare_stroke_for_page(&stroke, false);
        let style = &stroke.rendering.as_ref().unwrap().style;
        assert_eq!(style.stroke_type_raw, stroke_type);
        assert_eq!(style.color_type_raw, color_type);
        let actual = exports(stroke);
        assert_eq!(actual.0.svg, expected.0.svg);
        assert_eq!(actual.1.svg, expected.1.svg);
        #[cfg(feature = "pdf")]
        for (actual, expected) in [(&actual.0, &expected.0), (&actual.1, &expected.1)] {
            assert_eq!(
                crate::render_svg_pages_pdf(std::slice::from_ref(actual), &Default::default())
                    .unwrap(),
                crate::render_svg_pages_pdf(std::slice::from_ref(expected), &Default::default())
                    .unwrap(),
            );
        }
    }
}

#[test]
fn magicpen_v1_omitted_size_matches_native_and_zero_size_exports() {
    let mut stroke = source_stroke(&BRUSH_SAMPLES, 0.8, true);
    stroke.rendering.as_mut().unwrap().style.pen_size = None;
    let native = crate::ink::prepare_magicpen_v1_source(&stroke).unwrap();
    assert_eq!(
        native_record_digest(&native.records),
        "6cca65a0dd792a710303ed567e1fb15939ac28bdb3e78baafac4f6b5bea55d9c"
    );
    for curved in [true, false] {
        stroke.rendering.as_mut().unwrap().properties.compressed = curved;
        let mut explicit = stroke.clone();
        explicit.rendering.as_mut().unwrap().style.pen_size = Some(0.0);
        let mut page = page_with_uncolored_stroke();
        page.objects = vec![stroke.clone().into()];
        let omitted_document = document(page.clone());
        page.objects = vec![explicit.into()];
        let explicit_document = document(page);
        let options = RenderOptions::default();
        assert_eq!(
            render_document_svg(&omitted_document, &options)[0].svg,
            render_document_svg(&explicit_document, &options)[0].svg
        );
        #[cfg(feature = "pdf")]
        assert_eq!(
            crate::render_document_pdf(&omitted_document, &options, &Default::default()).unwrap(),
            crate::render_document_pdf(&explicit_document, &options, &Default::default()).unwrap()
        );
        assert_eq!(stroke.rendering.as_ref().unwrap().style.pen_size, None);
    }
}

#[test]
fn magicpen_v1_omitted_settings_and_color_match_native_defaults() {
    let mut source = source_stroke(&BRUSH_SAMPLES, 10.0, false);
    source.rendering.as_mut().unwrap().style.color_argb = Some(0xff00_0000);
    let exports = |stroke: Stroke| {
        let ink = crate::ink::prepare_magicpen_v1_source(&stroke).unwrap();
        assert_eq!(
            native_record_digest(&ink.records),
            "170dda4d45a289d32db43b8450b2221d44c4090414ee2da65283c9ce652f1522"
        );
        assert_eq!(ink.argb, 0xff00_0000);
        let mut page = page_with_uncolored_stroke();
        page.objects = vec![stroke.into()];
        let document = document(page);
        let normal = render_document_svg(&document, &RenderOptions::default()).remove(0);
        let replay = render::render_layout_page_replay_svg(
            &document,
            &layout_document(&document),
            0,
            &RenderOptions::default(),
        )
        .unwrap();
        [normal, replay]
    };
    let expected = exports(source.clone());
    for (advanced, argb) in [(None, Some(0xff00_0000)), (Some("1;"), None), (None, None)] {
        let mut stroke = source.clone();
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.advanced_settings = advanced.map(str::to_owned);
        rendering.style.color_argb = argb;
        let actual = exports(stroke.clone());
        assert_eq!(
            stroke
                .rendering
                .as_ref()
                .unwrap()
                .advanced_settings
                .as_deref(),
            advanced
        );
        assert_eq!(stroke.rendering.as_ref().unwrap().style.color_argb, argb);
        for (actual, expected) in actual.iter().zip(&expected) {
            assert_eq!(actual.svg, expected.svg);
            #[cfg(feature = "pdf")]
            assert_eq!(
                crate::render_svg_pages_pdf(std::slice::from_ref(actual), &Default::default())
                    .unwrap(),
                crate::render_svg_pages_pdf(std::slice::from_ref(expected), &Default::default())
                    .unwrap(),
            );
        }
    }
    for advanced in ["", "2;", "unknown"] {
        let mut stroke = source.clone();
        stroke.rendering.as_mut().unwrap().advanced_settings = Some(advanced.into());
        assert!(crate::ink::prepare_magicpen_v1_source(&stroke).is_none());
    }
}

#[test]
fn magicpen_v1_unknown_saved_effects_stay_on_generic_fallback() {
    let mutations: [fn(&mut crate::StrokeRendering); 11] = [
        |r| r.properties.replay_only = true,
        |r| r.properties.eraser = true,
        |r| r.properties.fixed_width = true,
        |r| r.properties.top_layer_pen = true,
        |r| r.properties.alpha_lock = true,
        |r| r.properties.fixed_opacity = true,
        |r| r.properties.rainbow_effect = true,
        |r| r.properties.straighten = true,
        |r| r.properties.reveal_mode = true,
        |r| r.style.stroke_type_raw = Some(1),
        |r| r.style.color_type_raw = Some(1),
    ];
    for mutate in mutations {
        let mut stroke = magicpen_v1_stroke();
        mutate(stroke.rendering.as_mut().unwrap());
        let prepared = crate::prepare_stroke_for_page(&stroke, false);
        assert_eq!(prepared.support, crate::InkSupport::Approximate);
        assert!(prepared.sample_ends.is_none());

        let mut page = page_with_uncolored_stroke();
        page.objects = vec![stroke.into()];
        let svg = render_document_svg(&document(page), &RenderOptions::default())[0]
            .svg
            .clone();
        assert!(!svg.contains("data-replay-lengths"));
        assert!(!svg.contains(r##"fill="#336699""##));
    }
}

#[test]
fn magicpen_rejects_a_nonfinite_stamp_in_metadata_and_vector_output() {
    let mut ink = crate::ink::prepare_magicpen_v1_source(&magicpen_v1_stroke()).unwrap();
    ink.records.last_mut().unwrap()[2] = f32::NAN.to_bits();
    assert!(magicpen_v1_contours(&ink, 1, &mut BoundedContours::measure()).is_none());
    for replay in [false, true] {
        assert!(magicpen_v1_vector_path(&ink, replay, 1).is_none());
    }
}
