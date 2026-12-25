use super::{document, marker, page_with_uncolored_stroke};
#[cfg(any(feature = "serde", feature = "pdf"))]
use crate::render::RenderColorMode;
use crate::render::{self, RenderOptions, render_document_svg};
use crate::{BoundingBox, Color, PageElement, Point, RichTextBox, layout_document};

#[cfg(feature = "serde")]
#[test]
fn replay_annotations_preserve_fountain_and_highlighter_composition() {
    let mut fountain = render::stroke::fountain::test_stroke();
    fountain.points = vec![
        crate::Point { x: 10., y: 10. },
        crate::Point { x: 60., y: 40. },
    ];
    fountain.pressures = vec![0.2, 0.8];
    fountain.timestamps = vec![0, 10];
    let mut page = page_with_uncolored_stroke();
    page.objects.push(fountain.into());
    page.objects.push(marker(true, 20.).into());
    let doc = document(page);
    let layout = crate::layout_document(&doc);
    for color_mode in [RenderColorMode::Light, RenderColorMode::Dark] {
        let options = RenderOptions {
            color_mode,
            ..Default::default()
        };
        let normal = render::render_layout_page_svg(&doc, &layout, 0, &options).unwrap();
        let replay = render::render_layout_page_replay_svg(&doc, &layout, 0, &options).unwrap();
        let preview = |svg: &str| {
            let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).unwrap();
            let mut image = resvg::tiny_skia::Pixmap::new(normal.width, normal.height).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::identity(),
                &mut image.as_mut(),
            );
            image
        };
        assert_eq!(preview(&normal.svg).data(), preview(&replay.svg).data());
        assert_eq!(replay.svg.matches("data-replay-stroke=").count(), 3);
        assert!(replay.svg.contains("data-replay-part="));
        assert!(replay.svg.contains("data-replay-lengths="));
        assert!(!replay.svg.contains("<image"));
        assert_eq!(replay.svg.matches("<feColorMatrix").count(), 1);
    }
}

#[test]
fn top_layer_marker_is_one_darken_batch_after_text() {
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![marker(false, 10.).into(), marker(true, 40.).into()];
    page.objects.push(
        PageElement::TextBox(RichTextBox {
            bbox: BoundingBox {
                x_min: 4.,
                y_min: 4.,
                x_max: 80.,
                y_max: 40.,
            },
            color: Some(Color { r: 0, g: 0, b: 0 }),
            font_size: Some(12.),
            ..crate::render::tests::plain_text("under the highlighter")
        })
        .into(),
    );
    let svg = render_document_svg(&document(page), &RenderOptions::default())[0]
        .svg
        .clone();
    let xml = roxmltree::Document::parse(&svg).unwrap();
    let text = xml
        .descendants()
        .filter(|node| node.has_tag_name("tspan"))
        .filter_map(|node| node.text())
        .collect::<String>();
    assert_eq!(text, "under the highlighter");
    let text_at = svg.find("<text").unwrap();
    let group_at = svg.find(r#"<g style="mix-blend-mode:darken">"#).unwrap();
    assert!(text_at < group_at);
    assert_eq!(svg.matches(r#"mix-blend-mode:darken"#).count(), 1);
    let body = &svg[..group_at];
    let batch = &svg[group_at..];
    assert_eq!(body.matches("fill-opacity=\"0.5020\"").count(), 1);
    assert_eq!(batch.matches("fill-opacity=\"0.5020\"").count(), 1);
    assert!(body.contains("M6,20"));
    assert!(batch.contains("M36,20"));
    assert!(!batch.contains("M6,20"));
}

#[test]
fn top_layer_marker_darkens_covered_ink_and_leaves_bare_paper() {
    let mut page = page_with_uncolored_stroke();
    page.width = 32;
    page.height = 32;
    page.background_color = Some(Color {
        r: 255,
        g: 255,
        b: 255,
    });
    let mut red = marker(false, 16.);
    red.rendering.as_mut().unwrap().pen_name = None;
    red.rendering.as_mut().unwrap().advanced_settings = None;
    red.points = vec![Point { x: 16., y: 16. }, Point { x: 17., y: 16. }];
    red.color = Some(Color { r: 255, g: 0, b: 0 });
    red.pen_width = 30.;
    red.pressures.clear();
    let mut cyan = marker(true, 16.);
    cyan.points = vec![Point { x: 16., y: 16. }; 2];
    cyan.rendering.as_mut().unwrap().style.color_argb = Some(0xff00_ffff);
    cyan.color = Some(Color {
        r: 0,
        g: 255,
        b: 255,
    });
    page.objects = vec![red.into(), cyan.into()];
    page.clear_elements();
    let svg = &render_document_svg(&document(page), &RenderOptions::default())[0].svg;
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(32, 32).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let pixel = |x, y| {
        let p = pixmap.pixel(x, y).unwrap();
        (p.red(), p.green(), p.blue())
    };
    assert_eq!(pixel(0, 0), (255, 255, 255), "bare paper");
    assert_eq!(pixel(16, 16), (0, 0, 0), "cyan over red darkens to black");
}
#[test]
fn dark_paper_highlighter_is_visible_and_preserves_white_ink() {
    let mut page = page_with_uncolored_stroke();
    page.background_color = Some(Color { r: 0, g: 0, b: 0 });
    page.width = 40;
    page.height = 40;
    page.strokes_mut().next().unwrap().points =
        vec![Point { x: 24., y: 18. }, Point { x: 24., y: 22. }];
    page.strokes_mut().next().unwrap().color = Some(Color {
        r: 255,
        g: 255,
        b: 255,
    });
    page.strokes_mut().next().unwrap().pen_width = 10.;
    page.objects
        .extend([marker(true, 12.).into(), marker(true, 24.).into()]);
    let doc = document(page);
    let layout = layout_document(&doc);
    let options = RenderOptions::default();
    let normal = render_document_svg(&doc, &options).remove(0);
    let replay = render::render_layout_page_replay_svg(&doc, &layout, 0, &options).unwrap();
    let mut pixels = Vec::new();
    for rendered in [&normal, &replay] {
        assert!(!rendered.svg.contains("<image"));
        assert!(!rendered.svg.contains("<filter"));
        let tree = resvg::usvg::Tree::from_str(&rendered.svg, &Default::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(40, 40).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        let yellow = pixmap.pixel(12, 20).unwrap();
        assert!(yellow.red() > 100 && yellow.green() > 100 && yellow.blue() == 0);
        let white = pixmap.pixel(24, 20).unwrap();
        assert_eq!((white.red(), white.green(), white.blue()), (255, 255, 255));
        pixels.push(pixmap.data().to_vec());
    }
    assert_eq!(pixels[0], pixels[1]);
    #[cfg(feature = "pdf")]
    {
        let bytes = crate::render_svg_pages_pdf(&[normal], &crate::PdfOptions::default()).unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let mut lighten = false;
        for object in pdf.objects.values() {
            let dict = match object {
                lopdf::Object::Dictionary(dict) => dict,
                lopdf::Object::Stream(stream) => &stream.dict,
                _ => continue,
            };
            assert_ne!(
                dict.get(b"Subtype").and_then(lopdf::Object::as_name).ok(),
                Some(b"Image".as_slice())
            );
            lighten |= dict.get(b"BM").and_then(lopdf::Object::as_name).ok()
                == Some(b"Lighten".as_slice());
        }
        assert!(lighten);
    }
}

#[cfg(feature = "pdf")]
fn saved_stylus_highlight_pdf(options: &RenderOptions) -> lopdf::Document {
    let mut swipe = crate::ink::test_strokes::saved_pen(0);
    swipe.bbox = BoundingBox {
        x_min: 10.,
        y_min: 20.,
        x_max: 90.,
        y_max: 20.,
    };
    let saved = swipe.rendering.as_mut().unwrap();
    saved.metadata.as_mut().unwrap().bbox = swipe.bbox;
    saved.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Marker3".into());
    saved.advanced_settings = Some("5;".into());
    saved.properties.top_layer_pen = true;
    saved.style.color_argb = Some(0x73ff_ee00);

    let mut page = page_with_uncolored_stroke();
    page.background_color = Some(Color { r: 0, g: 0, b: 0 });
    page.objects = vec![swipe.into()];
    let bytes = crate::render_document_pdf(&document(page), options, &crate::PdfOptions::default())
        .unwrap();
    lopdf::Document::load_mem(&bytes).unwrap()
}

#[cfg(feature = "pdf")]
fn highlight_mask(pdf: &lopdf::Document) -> Vec<u8> {
    let masks: Vec<_> = pdf
        .objects
        .values()
        .filter_map(|obj| {
            let dict = &obj.as_stream().ok()?.dict;
            let id = dict.get(b"SMask").ok()?.as_reference().ok()?;
            pdf.get_object(id).ok()?.as_stream().ok()
        })
        .collect();
    let [mask] = masks.as_slice() else {
        panic!("expected one highlight image with a soft mask");
    };
    mask.get_plain_content().unwrap()
}

#[cfg(feature = "pdf")]
#[test]
fn non_stylus_marker_scale_keeps_the_saved_stylus_mask() {
    let mask = |marker3_output_scale| {
        highlight_mask(&saved_stylus_highlight_pdf(&RenderOptions {
            marker3_output_scale,
            ..Default::default()
        }))
    };
    assert_eq!(mask(Some(crate::Marker3OutputScale::Two)), mask(None));
}

#[cfg(feature = "pdf")]
#[test]
fn standard_pdf_highlighter_uses_darken_even_on_stored_black_paper() {
    for (color_mode, expected) in [
        (RenderColorMode::Auto, b"Darken".as_slice()),
        (RenderColorMode::Dark, b"Lighten".as_slice()),
    ] {
        let options = RenderOptions {
            color_mode,
            ..Default::default()
        };
        let pdf = saved_stylus_highlight_pdf(&options);
        assert_eq!(highlight_mask(&pdf).into_iter().max(), Some(0x73));
        let blends: Vec<_> = pdf
            .objects
            .values()
            .filter_map(|obj| {
                let name = obj.as_dict().ok()?.get(b"BM").ok()?.as_name().ok()?;
                matches!(name, b"Darken" | b"Lighten").then_some(name)
            })
            .collect();
        assert_eq!(blends, [expected]);
    }
}
