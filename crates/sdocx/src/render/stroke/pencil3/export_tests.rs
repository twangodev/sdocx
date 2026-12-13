#[cfg(feature = "pdf")]
use crate::render::tests::pdf_object_dictionary;
use crate::render::tests::{document, inkpen2_color_stroke, page_with_uncolored_stroke};
use crate::render::{
    self, RenderOptions, RenderTheme, render_document_svg, render_layout_page_replay_svg,
};
use crate::{BoundingBox, Color, Point, Stroke, StrokeStyle, layout_document};

fn pencil3_native_profile_stroke() -> Stroke {
    let mut stroke = inkpen2_color_stroke(0xff00_0000, None);
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Pencil3".into());
    rendering.advanced_settings = Some("4;".into());
    rendering.style = StrokeStyle {
        color_argb: Some(0xff00_0000),
        pen_size: Some(10.),
        ..StrokeStyle::default()
    };
    stroke.points = [[160., 100.], [170., 100.], [180., 100.], [190., 110.]]
        .map(|[x, y]| Point { x, y })
        .to_vec();
    stroke.pressures = vec![0.25, 0.5, 0.75, 1.];
    stroke.timestamps = vec![10, 20, 30, 40];
    stroke.tilts = vec![0.; 4];
    stroke.orientations = vec![0.; 4];
    stroke.pen_width = 10.;
    stroke.bbox = BoundingBox {
        x_min: 160.,
        y_min: 100.,
        x_max: 190.,
        y_max: 110.,
    };
    stroke
}

#[test]
fn pencil3_fallback_preserves_supported_saved_rgb() {
    let mut stroke = pencil3_native_profile_stroke();
    stroke.rendering.as_mut().unwrap().style.color_argb = Some(0x8012_3456);
    assert_eq!(crate::stroke_paint(&stroke, false).color, "#123456");
    assert_eq!(render::prepare_stroke_for_page(&stroke, false).opacity, 1.0);
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.clone().into()];
    let svg = render_document_svg(&document(page), &RenderOptions::default())[0]
        .svg
        .clone();
    assert!(svg.contains(r##"stroke="#123456""##));

    stroke.color = Some(Color {
        r: 0xab,
        g: 0xcd,
        b: 0xef,
    });
    assert_eq!(crate::stroke_paint(&stroke, false).color, "#abcdef");
    stroke.color = None;
    stroke.rendering.as_mut().unwrap().advanced_settings = Some("3;".into());
    assert_eq!(crate::stroke_paint(&stroke, false).color, "#1a1a1a");
}

#[cfg(feature = "pdf")]
#[test]
fn pencil3_zero_saved_alpha_is_transparent_in_fallback_and_replay() {
    let mut page = page_with_uncolored_stroke();
    page.width = 320;
    page.height = 180;
    page.objects.clear();
    let empty = document(page.clone());
    let raster = |svg: &str| {
        let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).unwrap();
        let mut pixels = resvg::tiny_skia::Pixmap::new(320, 180).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixels.as_mut(),
        );
        pixels.data().to_vec()
    };
    let options = RenderOptions {
        pencil3_profile: Some(render::Pencil3RenderProfile {
            screen_width: 2560,
            screen_height: 1440,
            canvas_width: 321, // Force the canvas-dependent profile to fall back.
            canvas_height: 180,
            paper_sampler: render::Pencil3PaperSampler::ClampToEdge,
        }),
        ..RenderOptions::default()
    };
    for color in [None, Some(Color { r: 255, g: 0, b: 0 })] {
        let mut stroke = pencil3_native_profile_stroke();
        stroke.rendering.as_mut().unwrap().style.color_argb = Some(0x0012_3456);
        stroke.color = color;
        let mut page = page.clone();
        page.objects = vec![stroke.clone().into()];
        let doc = document(page);
        for opts in [&RenderOptions::default(), &options] {
            let prepared = render::prepare_stroke_for_viewport_with_theme(
                &stroke,
                RenderTheme::for_canvas(false),
                opts,
                [320, 180],
            );
            assert_eq!(prepared.opacity, 0.0);
            let layout = layout_document(&doc);
            let svg = render_document_svg(&doc, opts).remove(0).svg;
            let replay = render_layout_page_replay_svg(&doc, &layout, 0, opts)
                .unwrap()
                .svg;
            let background = render_document_svg(&empty, opts).remove(0).svg;
            assert_eq!(raster(&svg), raster(&background));
            assert_eq!(raster(&replay), raster(&background));
        }
    }

    let mut unsupported = pencil3_native_profile_stroke();
    unsupported.rendering.as_mut().unwrap().advanced_settings = Some("3;".into());
    unsupported.rendering.as_mut().unwrap().style.color_argb = Some(0x0012_3456);
    assert_eq!(crate::prepare_stroke(&unsupported, false).opacity, 1.0);
    let mut partial = pencil3_native_profile_stroke();
    partial.rendering.as_mut().unwrap().style.color_argb = Some(0x8012_3456);
    assert_eq!(crate::prepare_stroke(&partial, false).opacity, 1.0);
    page.objects = vec![unsupported.into()];
    let doc = document(page);
    let mut supported_canvas = options;
    supported_canvas
        .pencil3_profile
        .as_mut()
        .unwrap()
        .canvas_width = 320;
    assert_eq!(
        render_document_svg(&doc, &supported_canvas).remove(0).svg,
        render_document_svg(&doc, &RenderOptions::default())
            .remove(0)
            .svg,
    );
}

#[test]
fn pencil3_public_profile_retains_native_particles_and_shared_intrinsic_assets() {
    use sha2::Digest;
    let stroke = pencil3_native_profile_stroke();
    let prepared =
        crate::ink::pencil_source::prepare_pencil3_v3_source(&stroke, 2560, 1440).unwrap();
    assert_eq!(prepared.records.len(), 48);
    let bytes: Vec<u8> = prepared
        .records
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    assert_eq!(
        format!("{:x}", sha2::Sha256::digest(bytes)),
        "f5d7ece4ff8260805d3ccdf45d89afbe22c16764855f4ed8b0221b96bf7b09f0"
    );
    let mut page = page_with_uncolored_stroke();
    page.width = 320;
    page.height = 180;
    let mut second = stroke.clone();
    second.color = Some(Color { r: 255, g: 0, b: 0 });
    for point in &mut second.points {
        point.x -= 100.;
    }
    second.bbox.x_min -= 100.;
    second.bbox.x_max -= 100.;
    page.objects = vec![stroke.into(), second.into()];
    let doc = document(page);
    let options = RenderOptions {
        pencil3_profile: Some(render::Pencil3RenderProfile {
            screen_width: 2560,
            screen_height: 1440,
            canvas_width: 320,
            canvas_height: 180,
            paper_sampler: render::Pencil3PaperSampler::ClampToEdge,
        }),
        ..RenderOptions::default()
    };
    let svg = render_document_svg(&doc, &options).remove(0).svg;
    assert_eq!(
        svg.matches("data:image/png;base64,").count(),
        2,
        "both strokes reuse the original brush and paper assets"
    );
    assert_eq!(svg.matches("<mask ").count(), 98);
    assert!(
        svg.contains("fill=\"#ff0000\""),
        "presentation RGB override remains effective"
    );
    #[cfg(feature = "pdf")]
    {
        let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).unwrap();
        assert_eq!(tree.size().width(), 320.);
    }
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
            images, 4,
            "two intrinsic images with their alpha soft masks"
        );
    }
}

#[test]
fn pencil3_tool1_profile_exposes_particles() {
    let mut stroke = pencil3_native_profile_stroke();
    stroke.rendering.as_mut().unwrap().tool_type_raw = 1;
    let options = RenderOptions {
        pencil3_profile: Some(render::Pencil3RenderProfile {
            screen_width: 2560,
            screen_height: 1440,
            canvas_width: 320,
            canvas_height: 180,
            paper_sampler: render::Pencil3PaperSampler::ClampToEdge,
        }),
        ..RenderOptions::default()
    };
    let prepared = render::prepare_stroke_for_viewport_with_theme(
        &stroke,
        RenderTheme::for_canvas(false),
        &options,
        [320, 180],
    );
    assert_eq!(prepared.profile, Some("Pencil3V3"));
    assert!(!prepared.points.is_empty());
}

#[test]
fn pencil3_tool3_profile_exposes_particles_and_replay() {
    let mut stroke = pencil3_native_profile_stroke();
    stroke.rendering.as_mut().unwrap().tool_type_raw = 3;
    let source = crate::ink::pencil_source::prepare_pencil3_v3_source(&stroke, 2560, 1440).unwrap();
    assert!(!source.records.is_empty());
    let options = RenderOptions {
        pencil3_profile: Some(render::Pencil3RenderProfile {
            screen_width: 2560,
            screen_height: 1440,
            canvas_width: 320,
            canvas_height: 180,
            paper_sampler: render::Pencil3PaperSampler::ClampToEdge,
        }),
        ..RenderOptions::default()
    };
    let theme = RenderTheme::for_canvas(false);
    let prepared =
        render::prepare_stroke_for_viewport_with_theme(&stroke, theme, &options, [320, 180]);
    assert_eq!(prepared.profile, Some("Pencil3V3"));
    assert_eq!(prepared.points.len(), source.records.len());
    for (point, record) in prepared.points.iter().zip(&source.records) {
        assert_eq!(
            (point.x, point.y),
            (f64::from(record[0]), f64::from(record[1]))
        );
    }
    assert_eq!(prepared.sample_ends.as_ref(), Some(&source.sample_ends));
    assert_eq!(source.sample_ends.last(), Some(&source.records.len()));
    assert_ne!(
        render::prepare_stroke_for_viewport_with_theme(
            &stroke,
            theme,
            &RenderOptions::default(),
            [320, 180],
        )
        .profile,
        Some("Pencil3V3")
    );
    assert_ne!(
        render::prepare_stroke_for_viewport_with_theme(&stroke, theme, &options, [321, 180])
            .profile,
        Some("Pencil3V3")
    );

    let mut page = page_with_uncolored_stroke();
    page.width = 320;
    page.height = 180;
    page.objects = vec![stroke.into()];
    let doc = document(page);
    let layout = layout_document(&doc);
    let normal = render::render_layout_page_svg(&doc, &layout, 0, &options).unwrap();
    let replay = render_layout_page_replay_svg(&doc, &layout, 0, &options).unwrap();
    assert_eq!(normal.svg.matches("data:image/png;base64,").count(), 2);
    assert_eq!(replay.svg.matches("data:image/png;base64,").count(), 2);
    let xml = roxmltree::Document::parse(&replay.svg).unwrap();
    let group = xml
        .descendants()
        .find(|n| n.attribute("data-replay-stroke") == Some("0"))
        .unwrap();
    let parts: Vec<_> = group
        .descendants()
        .filter_map(|n| n.attribute("data-replay-part"))
        .collect();
    assert_eq!(
        parts,
        (1..=source.records.len())
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
    );
}

#[test]
fn pencil3_replay_retains_particles_resources_and_source_cutoffs() {
    let stroke = pencil3_native_profile_stroke();
    let mut page = page_with_uncolored_stroke();
    page.width = 320;
    page.height = 180;
    page.objects = vec![stroke.clone().into()];
    let doc = document(page);
    let layout = layout_document(&doc);
    for sampler in [
        render::Pencil3PaperSampler::Repeat,
        render::Pencil3PaperSampler::ClampToEdge,
    ] {
        let options = RenderOptions {
            pencil3_profile: Some(render::Pencil3RenderProfile {
                screen_width: 2560,
                screen_height: 1440,
                canvas_width: 320,
                canvas_height: 180,
                paper_sampler: sampler,
            }),
            ..RenderOptions::default()
        };
        let prepared = render::prepare_stroke_for_viewport_with_theme(
            &stroke,
            RenderTheme::for_canvas(false),
            &options,
            [320, 180],
        );
        assert_eq!(prepared.profile, Some("Pencil3V3"));
        assert_eq!(prepared.points.len(), 48);
        let ends = prepared.sample_ends.as_ref().unwrap();
        assert_eq!(ends.len(), stroke.points.len());
        assert_eq!(ends[0], 7);
        assert_eq!(ends.last(), Some(&48));
        assert!(ends.windows(2).all(|pair| pair[0] <= pair[1]));
        let normal = render::render_layout_page_svg(&doc, &layout, 0, &options).unwrap();
        let replay = render_layout_page_replay_svg(&doc, &layout, 0, &options).unwrap();
        let xml = roxmltree::Document::parse(&replay.svg).unwrap();
        let group = xml
            .descendants()
            .find(|n| n.attribute("data-replay-stroke") == Some("0"))
            .unwrap();
        let parts: Vec<_> = group
            .descendants()
            .filter_map(|n| n.attribute("data-replay-part"))
            .collect();
        assert_eq!(parts, (1..=48).map(|i| i.to_string()).collect::<Vec<_>>());
        assert!(!group.descendants().any(|n| n.has_tag_name("defs")));
        assert_eq!(replay.svg.matches("data:image/png;base64,").count(), 2);
        #[cfg(feature = "pdf")]
        {
            let raster = |svg: &str| {
                let tree =
                    resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).unwrap();
                let mut pixmap = resvg::tiny_skia::Pixmap::new(80, 45).unwrap();
                resvg::render(
                    &tree,
                    resvg::tiny_skia::Transform::from_scale(0.25, 0.25),
                    &mut pixmap.as_mut(),
                );
                pixmap
            };
            assert_eq!(raster(&normal.svg).data(), raster(&replay.svg).data());
        }
        #[cfg(not(feature = "pdf"))]
        assert_eq!(normal.width, replay.width);
    }
}

#[cfg(feature = "pdf")]
#[test]
fn pencil3_profile_slice_preserves_crossing_particles_and_replay_indices() {
    let stroke = pencil3_native_profile_stroke();
    let ink = crate::ink::pencil_source::prepare_pencil3_v3_source(&stroke, 2560, 1440).unwrap();
    // Choose an integer boundary through a particle, with at least one
    // other particle outside the one-unit slice.
    let y = ink
        .records
        .iter()
        .find_map(|record| {
            let boundary = f64::from(record[1]).ceil();
            let half = f64::from(record[2]);
            (boundary > 0.0
                && boundary < 179.0
                && boundary > f64::from(record[1]) - half
                && boundary < f64::from(record[1]) + half
                && ink.records.iter().any(|r| {
                    f64::from(r[1]) + f64::from(r[2]) < boundary
                        || f64::from(r[1]) - f64::from(r[2]) > boundary + 1.0
                }))
            .then_some(boundary as u32)
        })
        .expect("fixture contains a crossing particle and an off-slice particle");
    let expected: Vec<String> = ink
        .records
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            f64::from(r[1]) + f64::from(r[2]) >= f64::from(y)
                && f64::from(r[1]) - f64::from(r[2]) <= f64::from(y + 1)
        })
        .map(|(index, _)| (index + 1).to_string())
        .collect();
    let mut page = page_with_uncolored_stroke();
    page.width = 320;
    page.height = 180;
    page.objects = vec![stroke.into()];
    let doc = document(page);
    let layout = layout_document(&doc);
    let options = RenderOptions {
        pencil3_profile: Some(render::Pencil3RenderProfile {
            screen_width: 2560,
            screen_height: 1440,
            canvas_width: 320,
            canvas_height: 180,
            paper_sampler: render::Pencil3PaperSampler::ClampToEdge,
        }),
        ..RenderOptions::default()
    };
    let fonts = render::fonts::FontBook::default();
    let mut cache = render::DocumentTextCache::default();
    cache.bind(&doc, &options, &fonts);
    let render = |cache: &mut render::DocumentTextCache, request| {
        let (_, scene) = cache.prepare_page(
            &doc,
            request,
            &options,
            &fonts,
            render::PageRenderMode::Replay,
            &mut |_| {},
        );
        scene.finish()
    };
    let page = &layout.pages[0];
    let full = render(&mut cache, render::PageSceneRequest::full_page(page));
    let request = render::PageSceneRequest::sliced(page, y, 1, true).unwrap();
    let sliced = render(&mut cache, request);
    let xml = roxmltree::Document::parse(&sliced).unwrap();
    let group = xml
        .descendants()
        .find(|n| n.attribute("data-replay-stroke") == Some("0"))
        .unwrap();
    let actual: Vec<_> = group
        .descendants()
        .filter_map(|n| n.attribute("data-replay-part"))
        .map(str::to_owned)
        .collect();
    assert_eq!(actual, expected);
    assert!(actual.len() < ink.records.len());
    // Give the unculled full-page SVG the exact same root viewport as the
    // slice. Comparing different viewports can introduce unrelated usvg
    // rounding differences even when they map to the same document row.
    let sliced_xml = roxmltree::Document::parse(&sliced).unwrap();
    let slice_root = sliced_xml.root_element();
    let mut unculled_slice = full.clone();
    for attribute in ["viewBox", "height"] {
        let value = slice_root.attribute(attribute).unwrap();
        let root_end = unculled_slice.find('>').unwrap();
        let prefix = format!("{attribute}=\"");
        let start = unculled_slice[..root_end].find(&prefix).unwrap() + prefix.len();
        let end = start + unculled_slice[start..root_end].find('"').unwrap();
        unculled_slice.replace_range(start..end, value);
    }
    let raster = |svg: &str| {
        let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(320, 1).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        pixmap
    };
    assert_eq!(raster(&unculled_slice).data(), raster(&sliced).data());

    // Keep the slice SVG and transform fixed while changing only the
    // target pixmap height. This isolates a resvg viewport-size effect
    // from the particle culling above; it is not a native-device oracle.
    let full_tree = resvg::usvg::Tree::from_str(&full, &Default::default()).unwrap();
    let slice_tree = resvg::usvg::Tree::from_str(&unculled_slice, &Default::default()).unwrap();
    let mut full_target = resvg::tiny_skia::Pixmap::new(320, 180).unwrap();
    let mut large_slice_target = resvg::tiny_skia::Pixmap::new(320, 180).unwrap();
    resvg::render(
        &full_tree,
        resvg::tiny_skia::Transform::identity(),
        &mut full_target.as_mut(),
    );
    resvg::render(
        &slice_tree,
        resvg::tiny_skia::Transform::identity(),
        &mut large_slice_target.as_mut(),
    );
    let row = &full_target.data()[y as usize * 320 * 4..(y as usize + 1) * 320 * 4];
    let large_row = &large_slice_target.data()[..320 * 4];
    assert!(
        row == large_row,
        "same slice in a full-height target must preserve this control"
    );
    let small_target = raster(&unculled_slice);
    let max_difference = small_target
        .data()
        .iter()
        .zip(large_row)
        .map(|(small, large)| small.abs_diff(*large))
        .max()
        .unwrap_or(0);
    assert!(
        max_difference <= 186,
        "one-row target exceeded the observed sampling residual: {max_difference}"
    );
}

#[test]
fn pencil3_replay_metadata_falls_back_when_paper_exceeds_budget() {
    let stroke = pencil3_native_profile_stroke();
    let mut page = page_with_uncolored_stroke();
    page.width = 4096;
    page.height = 4096;
    page.objects = vec![stroke.clone().into()];
    let doc = document(page);
    let options = RenderOptions {
        pencil3_profile: Some(render::Pencil3RenderProfile {
            screen_width: 2560,
            screen_height: 1440,
            canvas_width: 4096,
            canvas_height: 4096,
            paper_sampler: render::Pencil3PaperSampler::Repeat,
        }),
        ..RenderOptions::default()
    };
    let ink = super::prepare_source(
        &stroke,
        options.pencil3_profile.unwrap(),
        RenderTheme::for_canvas(false),
        [4096, 4096],
    )
    .unwrap();
    let mut context = super::paint_context(options.pencil3_profile.unwrap());
    assert!(!super::eligible(&ink, context));
    context.canvas_width = 128;
    context.canvas_height = 128;
    assert!(super::eligible(&ink, context));
    assert_eq!(
        render_document_svg(&doc, &options).remove(0).svg,
        render_document_svg(&doc, &RenderOptions::default())
            .remove(0)
            .svg,
    );
    let layout = layout_document(&doc);
    let replay = render::render_layout_page_replay_svg(&doc, &layout, 0, &options)
        .unwrap()
        .svg;
    let fallback_replay =
        render::render_layout_page_replay_svg(&doc, &layout, 0, &RenderOptions::default())
            .unwrap()
            .svg;
    assert_eq!(replay, fallback_replay);
    let prepared = render::prepare_stroke_for_viewport_with_theme(
        &stroke,
        RenderTheme::for_canvas(false),
        &options,
        [4096, 4096],
    );
    assert_ne!(prepared.profile, Some("Pencil3V3"));
}

#[test]
fn pencil3_public_profile_falls_back_for_unverified_selector_or_canvas() {
    let mut page = page_with_uncolored_stroke();
    page.width = 320;
    page.height = 180;
    page.objects = vec![pencil3_native_profile_stroke().into()];
    let doc = document(page);
    let fallback = render_document_svg(&doc, &RenderOptions::default())
        .remove(0)
        .svg;
    let options = RenderOptions {
        pencil3_profile: Some(render::Pencil3RenderProfile {
            screen_width: 2560,
            screen_height: 1440,
            canvas_width: 321,
            canvas_height: 180,
            paper_sampler: render::Pencil3PaperSampler::Repeat,
        }),
        ..RenderOptions::default()
    };
    assert_eq!(render_document_svg(&doc, &options).remove(0).svg, fallback);
    let layout = layout_document(&doc);
    assert_eq!(
        render_layout_page_replay_svg(&doc, &layout, 0, &options)
            .unwrap()
            .svg,
        render_layout_page_replay_svg(&doc, &layout, 0, &RenderOptions::default())
            .unwrap()
            .svg,
        "mismatched replay canvas uses the same fallback",
    );
    let geometry = render::prepare_stroke_for_viewport_with_theme(
        &pencil3_native_profile_stroke(),
        RenderTheme::for_canvas(false),
        &options,
        [320, 180],
    )
    .profile;
    assert_ne!(geometry, Some("Pencil3V3"));
    let mut unsupported = pencil3_native_profile_stroke();
    unsupported.rendering.as_mut().unwrap().advanced_settings = Some("3;".into());
    let mut page = doc.pages[0].clone();
    page.objects = vec![unsupported.into()];
    let doc = document(page);
    let mut options = options;
    options.pencil3_profile.as_mut().unwrap().canvas_width = 320;
    assert_eq!(
        render_document_svg(&doc, &options).remove(0).svg,
        render_document_svg(&doc, &RenderOptions::default())
            .remove(0)
            .svg
    );
}

#[test]
fn pencil3_generated_serialized_frame_reaches_native_v3_records() {
    use sha2::{Digest, Sha256};
    let mut fixed = 5500_u32.to_le_bytes().to_vec();
    fixed.extend_from_slice(&36_u16.to_le_bytes());
    fixed.extend_from_slice(b"00000000-0000-0000-0000-000000000001");
    fixed.extend_from_slice(&1234_i64.to_le_bytes());
    for value in [10.0_f64, 10.0, 40.0, 20.0] {
        fixed.extend_from_slice(&value.to_le_bytes());
    }
    fixed.extend_from_slice(&0_i32.to_le_bytes());
    fixed.push(0);
    let offset = 18 + fixed.len();
    let mut payload = ((offset + 16) as u32).to_le_bytes().to_vec();
    payload.extend_from_slice(&0_i16.to_le_bytes());
    payload.extend_from_slice(&(offset as u32).to_le_bytes());
    payload.extend_from_slice(&[2, 8, 0, 4]);
    payload.extend_from_slice(&0x6000_u32.to_le_bytes());
    payload.extend_from_slice(&fixed);
    payload.extend_from_slice(&[0; 16]);
    payload.extend_from_slice(include_bytes!(
        "../../../../tests/fixtures/native/render_pens/pencil3-stroke-frame.bin"
    ));
    let mut stroke =
        crate::decode::decode_stroke(&payload, &crate::ParseLimits::default()).unwrap();
    crate::StrokeResources::new(&crate::NoteStringTable {
        entries: vec![
            crate::NoteStringId {
                id: 1,
                text: "4;".into(),
            },
            crate::NoteStringId {
                id: 2,
                text: "com.samsung.android.sdk.pen.pen.preload.Pencil3".into(),
            },
        ],
        trailing_data: Vec::new(),
    })
    .resolve(&mut stroke);
    let rendering = stroke.rendering.as_ref().unwrap();
    assert_eq!(rendering.advanced_settings.as_deref(), Some("4;"));
    assert_eq!(rendering.style.color_argb, Some(0xff00_0000));
    assert_eq!(stroke.points.len(), 4);
    let prepared =
        crate::ink::pencil_source::prepare_pencil3_v3_source(&stroke, 1920, 1080).unwrap();
    let actual: Vec<u8> = prepared
        .records
        .iter()
        .flat_map(|record| record.iter().flat_map(|value| value.to_le_bytes()))
        .collect();
    assert_eq!(
        format!("{:x}", Sha256::digest(actual)),
        "9612cb736eb61da292a3c34b6787c2a05f1da56bbeb2075ed9de6f6a270a6ae3"
    );
    let options = RenderOptions {
        pencil3_profile: Some(render::Pencil3RenderProfile {
            screen_width: 1920,
            screen_height: 1080,
            canvas_width: 320,
            canvas_height: 180,
            paper_sampler: render::Pencil3PaperSampler::ClampToEdge,
        }),
        ..RenderOptions::default()
    };
    let public = render::prepare_stroke_for_viewport_with_theme(
        &stroke,
        RenderTheme::for_canvas(false),
        &options,
        [320, 180],
    );
    assert_eq!(public.profile, Some("Pencil3V3"));
    assert_eq!(public.points.len(), prepared.records.len());
}

#[test]
fn public_svg_tracks_translated_native_host_crop() {
    let mut stroke = pencil3_native_profile_stroke();
    for point in &mut stroke.points {
        point.x -= 100.0;
    }
    stroke.bbox.x_min -= 100.0;
    stroke.bbox.x_max -= 100.0;
    let mut page = page_with_uncolored_stroke();
    page.width = 320;
    page.height = 180;
    page.content_bbox = stroke.bbox;
    page.objects = vec![stroke.into()];
    let document = document(page);
    let options = RenderOptions {
        pencil3_profile: Some(render::Pencil3RenderProfile {
            screen_width: 2560,
            screen_height: 1440,
            canvas_width: 320,
            canvas_height: 180,
            paper_sampler: render::Pencil3PaperSampler::Repeat,
        }),
        ..Default::default()
    };
    let svg = &render_document_svg(&document, &options)[0].svg;
    assert!(
        svg.contains("sdocx-pencil3-brush-atlas"),
        "Pencil3 profile was not admitted"
    );
    let tree = resvg::usvg::Tree::from_str(svg, &Default::default()).unwrap();
    let mut pixels = resvg::tiny_skia::Pixmap::new(320, 180).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixels.as_mut(),
    );
    let native = include_bytes!(
        "../../../../tests/fixtures/native/render_pens/pencil3-shift-native-crop.rgba"
    );
    let mut error = 0_u64;
    let mut visible = 0_usize;
    for y in 0..31 {
        for x in 0..52 {
            let i = (y * 52 + x) * 4;
            let j = ((y + 88) * 320 + x + 48) * 4;
            let alpha = u32::from(native[i + 3]);
            let background = (252 * (255 - alpha) + 127) / 255;
            for c in 0..3 {
                let expected = u32::from(native[i + c]) + background;
                error += u64::from(expected.abs_diff(u32::from(pixels.data()[j + c])));
            }
            visible += usize::from(alpha > 1);
        }
    }
    assert_eq!(visible, 440);
    assert!(error <= 2700, "native crop RGB error: {error}");
    for y in 0..180 {
        for x in 0..320 {
            if (48..100).contains(&x) && (88..119).contains(&y) {
                continue;
            }
            let i = (y * 320 + x) * 4;
            assert!(
                pixels.data()[i..i + 3]
                    .iter()
                    .all(|&v| v.abs_diff(252) <= 1),
                "unexpected paint outside native crop at ({x}, {y})"
            );
        }
    }
}
