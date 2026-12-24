use crate::ink::test_strokes::saved_pen;
use crate::render::{
    RenderOptions, render_document_svg,
    tests::{document, marker, page_with_uncolored_stroke},
};
use crate::{Color, Point};

#[test]
fn straight_marker3_reveals_a_single_translucent_line_from_the_first_cap() {
    use crate::render::tests::{rasterize_svg, render_objects};

    let mut stroke = saved_pen(0);
    let saved = stroke.rendering.as_mut().unwrap();
    saved.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Marker3".into());
    saved.advanced_settings = Some("5;".into());
    saved.properties.top_layer_pen = true;
    saved.tool_type_raw = 0;
    saved.style.color_argb = Some(0x8000_00ff);
    stroke.pressures.fill(0.5);
    let geometry = crate::prepare_stroke_for_page(&stroke, false);
    let initial_points = geometry.sample_ends.unwrap()[0];
    let preview = rasterize_svg(&render_objects(vec![stroke.clone().into()], false));
    let replay = render_objects(vec![stroke.into()], true);
    assert_eq!(preview.data(), rasterize_svg(&replay).data());
    let tree = roxmltree::Document::parse(&replay).unwrap();
    let line = tree
        .descendants()
        .find(|n| n.has_tag_name("polyline"))
        .unwrap();
    assert_eq!(line.attribute("stroke"), Some("#0000ff"));
    let points = line.attribute("points").unwrap();
    let cutoffs = line.attribute("data-replay-lengths").unwrap();
    let end: usize = cutoffs
        .split(',')
        .nth(initial_points - 1)
        .unwrap()
        .parse()
        .unwrap();
    let first = rasterize_svg(&replay.replace(points, &points[..end]));
    assert!(first.pixel(50, 20).unwrap().red() > 240);
    for x in [10, 50, 90] {
        assert!((124..=128).contains(&preview.pixel(x, 20).unwrap().red()));
    }
    assert_eq!(first.pixel(10, 20), preview.pixel(10, 20));
}

#[test]
fn marker2_empty_setting_matches_explicit_v2_public_exports() {
    let mut page = page_with_uncolored_stroke();
    page.objects.clear();
    page.clear_elements();
    let explicit = marker(false, 10.);
    let mut empty = explicit.clone();
    empty.rendering.as_mut().unwrap().advanced_settings = Some(String::new());
    page.objects.push(crate::PageObject::from(explicit));
    let explicit = document(page.clone());
    page.objects.clear();
    page.objects.push(crate::PageObject::from(empty));
    let empty = document(page);
    let options = RenderOptions::default();
    assert_eq!(
        render_document_svg(&empty, &options)[0].svg,
        render_document_svg(&explicit, &options)[0].svg
    );
    #[cfg(feature = "pdf")]
    assert_eq!(
        crate::render_document_pdf(&empty, &options, &Default::default()).unwrap(),
        crate::render_document_pdf(&explicit, &options, &Default::default()).unwrap()
    );
}

#[test]
fn marker_zero_saved_size_does_not_paint_a_generic_fallback() {
    let mut page = page_with_uncolored_stroke();
    page.width = 64;
    page.height = 64;
    page.objects.clear();
    page.clear_elements();
    let pixels = |page| {
        let rendered = render_document_svg(&document(page), &RenderOptions::default()).remove(0);
        let tree = resvg::usvg::Tree::from_str(&rendered.svg, &Default::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(64, 64).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        pixmap.data().to_vec()
    };
    let blank = pixels(page.clone());
    for (saved_size, presentation_width) in [(Some(0.), 0.), (None, 0.8)] {
        let mut ink = marker(false, 10.);
        ink.points = [(10., 20.), (18., 25.), (26., 20.), (34., 25.)]
            .map(|(x, y)| Point { x, y })
            .to_vec();
        ink.pressures = vec![1.; 4];
        ink.timestamps = vec![0, 8, 16, 24];
        ink.rendering.as_mut().unwrap().tool_type_raw = 1;
        ink.rendering.as_mut().unwrap().style.pen_size = saved_size;
        ink.pen_width = presentation_width;
        let mut candidate = page.clone();
        candidate.objects.push(ink.into());
        assert_eq!(pixels(candidate), blank, "saved size {saved_size:?}");
    }
    page.objects.push(marker(false, 20.).into());
    assert_ne!(pixels(page), blank, "nonzero size must still paint");
}

#[test]
fn marker4_keeps_full_width_and_applies_alpha_once_across_overlapping_stamps() {
    for (settings, height) in [("7;", 36.828), ("8;", 35.64)] {
        let mut stroke = marker(true, 30.);
        stroke.pen_width = 36.2;
        stroke.points = vec![
            Point { x: 30., y: 30. },
            Point { x: 50., y: 30. },
            Point { x: 70., y: 30. },
        ];
        stroke.pressures = vec![0.1, 0.9, 0.1];
        stroke.timestamps = vec![0, 8, 16];
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Marker4".into());
        rendering.advanced_settings = Some(settings.into());
        rendering.style.pen_size = Some(36.2);
        let ink = crate::prepare_stroke(&stroke, false);
        let stamp = ink.rect_stamp.unwrap();
        assert!((stamp.height - height).abs() < 1e-4);
        assert!(ink.segment_widths.is_none());
        assert_eq!(
            ink.sample_ends.as_ref().unwrap().last(),
            Some(&ink.points.len())
        );
        let mut page = page_with_uncolored_stroke();
        page.width = 100;
        page.height = 60;
        page.background_color = Some(Color {
            r: 255,
            g: 255,
            b: 255,
        });
        page.objects = vec![stroke.into()];
        page.clear_elements();
        let svg = &render_document_svg(&document(page), &RenderOptions::default())[0].svg;
        assert!(!svg.contains("<image"));
        assert!(!svg.contains("<filter"));
        let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(100, 60).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        // Native ARGB 0x80ffee00 over white, even where many stamps overlap.
        for (x, y) in [(40, 30), (50, 20), (60, 40)] {
            let p = pixmap.pixel(x, y).unwrap();
            assert_eq!((p.red(), p.green(), p.blue()), (255, 246, 127));
        }
        assert_eq!(pixmap.pixel(50, 5).unwrap().blue(), 255);
    }
}
