use super::cache_tests::preparation_document;
use crate::layout_document;
use crate::render::tests::{document, oblique_saved_stroke, page_with_uncolored_stroke};
use crate::render::{self, RenderOptions};

#[test]
fn pdf_page_slices_keep_note_coordinates_canvas_policy_and_retained_text() {
    let document = preparation_document();
    let layout = layout_document(&document);
    let layout_page = &layout.pages[0];
    let fonts = render::fonts::FontBook::default();
    let options = RenderOptions::default();
    let mut cache = render::DocumentTextCache::default();

    let full_svg = cache
        .render_layout_page_svg(&document, &layout, 0, &options, &fonts)
        .unwrap();
    assert_eq!(full_svg.height, layout_page.page.height);
    let full_request = [render::PageSceneRequest::full_page(layout_page)];
    let full_scene = cache.render_layout_page_scene_requests(
        &document,
        &full_request,
        &options,
        &fonts,
        &mut |_| {},
    );
    assert_eq!(full_scene[0].page.height, layout_page.page.height);
    let full_view_box = roxmltree::Document::parse(&full_scene[0].page.svg).unwrap();
    assert_eq!(
        view_box_numbers(full_view_box.root_element()),
        vec![
            0.0,
            0.0,
            f64::from(layout_page.page.width),
            f64::from(layout_page.page.height),
        ]
    );
    assert!(
        full_scene[0].text.len() > 0,
        "fixture should retain body glyphs"
    );

    let cut_line_top = cache.plans[0]
        .1
        .layout
        .lines
        .get(1)
        .expect("fixture has multiple body lines")
        .top;
    let y = cut_line_top.floor() as u32;
    assert!(y > 0, "fixture must exercise a nonzero body slice");
    let height = (layout_page.page.height - y).min(60);
    let overlay_request =
        [render::PageSceneRequest::sliced(layout_page, y, height, false).unwrap()];
    let overlay = cache.render_layout_page_scene_requests(
        &document,
        &overlay_request,
        &options,
        &fonts,
        &mut |_| {},
    );
    assert_eq!(overlay[0].page.height, height);
    let xml = roxmltree::Document::parse(&overlay[0].page.svg).unwrap();
    assert_eq!(
        view_box_numbers(xml.root_element()),
        vec![
            0.0,
            f64::from(y),
            f64::from(layout_page.page.width),
            f64::from(height),
        ]
    );
    assert!(
        !xml.root_element()
            .children()
            .any(|node| node.has_tag_name("rect"))
    );
    assert!(
        overlay[0].text.len() > 0,
        "visible slice should retain glyphs"
    );
    let glyph_keys = |scene: &render::RenderedScene| {
        scene
            .text
            .iter()
            .flat_map(|(_, block)| block.runs.iter())
            .flat_map(|run| run.glyphs.iter())
            .map(|glyph| (glyph.glyph_id, glyph.origin, glyph.source.clone()))
            .collect::<Vec<_>>()
    };
    let full_glyphs = glyph_keys(&full_scene[0]);
    let overlay_glyphs = glyph_keys(&overlay[0]);
    assert!(
        overlay_glyphs
            .iter()
            .any(|glyph| full_glyphs.contains(glyph)),
        "visible slice retains a glyph at the same absolute note coordinate"
    );

    let legacy_full =
        cache.render_layout_page_scenes(&document, &[layout_page], &options, &fonts, &mut |_| {});
    assert_eq!(legacy_full[0].page.svg, full_scene[0].page.svg);

    let tail_request = [render::PageSceneRequest::sliced(layout_page, 80, 40, true).unwrap()];
    let tail = cache.render_layout_page_scene_requests(
        &document,
        &tail_request,
        &options,
        &fonts,
        &mut |_| {},
    );
    assert_eq!(tail[0].page.height, 40);
    let xml = roxmltree::Document::parse(&tail[0].page.svg).unwrap();
    assert_eq!(
        view_box_numbers(xml.root_element()),
        vec![0.0, 80.0, f64::from(layout_page.page.width), 40.0,]
    );
    let canvas = xml
        .root_element()
        .children()
        .find(|node| node.has_tag_name("rect"))
        .expect("ordinary continuation keeps its canvas");
    assert_eq!(number_attribute(canvas, "y"), 80.0);
    assert_eq!(number_attribute(canvas, "height"), 40.0);

    let full_pdf = crate::pdf::render_scenes_pdf_with_progress(
        &full_scene,
        &crate::pdf::PdfOptions::from_font_book(&fonts),
        &mut |_| {},
    )
    .unwrap();
    let pdf = crate::pdf::render_scenes_pdf_with_progress(
        &overlay,
        &crate::pdf::PdfOptions::from_font_book(&fonts),
        &mut |_| {},
    )
    .unwrap();
    let full_origins = tagged_text_origins(&full_pdf);
    let slice_origins = tagged_text_origins(&pdf);
    let expected_y_delta =
        (f64::from(height) - f64::from(layout_page.page.height) + f64::from(y)) * 0.75;
    assert!(
        full_origins.iter().any(|(full_text, full_origin)| {
            slice_origins.iter().any(|(slice_text, slice_origin)| {
                full_text == slice_text
                    && (full_origin[0] - slice_origin[0]).abs() < 0.02
                    && ((slice_origin[1] - full_origin[1]) - expected_y_delta).abs() < 0.02
            })
        }),
        "PDF text matrix should be rebased by the slice root viewBox"
    );
    let parsed = lopdf::Document::load_mem(&pdf).unwrap();
    assert_eq!(parsed.get_pages().len(), 1);
    let root_id = parsed.trailer.get(b"Root").unwrap().as_reference().unwrap();
    assert!(
        parsed
            .get_dictionary(root_id)
            .unwrap()
            .has(b"StructTreeRoot")
    );
}

#[test]
fn overshooting_slice_keeps_canvas_tail_without_retaining_out_of_page_glyphs() {
    let mut document = preparation_document();
    // Disable the certified native page-line map, so the slice viewport is
    // the authority that keeps another physical page's text out.
    document.metadata.page_mode = Some(1);
    let layout = layout_document(&document);
    assert!(layout.pages.len() >= 2);
    let options = RenderOptions::default();
    let fonts = render::fonts::FontBook::default();
    let mut cache = render::DocumentTextCache::default();
    let requests = [
        render::PageSceneRequest::sliced(&layout.pages[0], 80, 40, true).unwrap(),
        render::PageSceneRequest::full_page(&layout.pages[0]),
        render::PageSceneRequest::full_page(&layout.pages[1]),
    ];
    let scenes = cache.render_layout_page_scene_requests(
        &document,
        &requests,
        &options,
        &fonts,
        &mut |_| {},
    );
    let glyph_keys = |scene: &render::RenderedScene| {
        scene
            .text
            .iter()
            .flat_map(|(_, block)| block.runs.iter())
            .flat_map(|run| run.glyphs.iter())
            .map(|glyph| (glyph.glyph_id, glyph.origin, glyph.source.clone()))
            .collect::<Vec<_>>()
    };
    let tail_glyphs = glyph_keys(&scenes[0]);
    let first_page_glyphs = glyph_keys(&scenes[1]);
    let next_page_glyphs = glyph_keys(&scenes[2]);
    assert!(
        !tail_glyphs.is_empty(),
        "tail includes its visible body line"
    );
    assert!(
        !next_page_glyphs.is_empty(),
        "second physical page retains its body glyphs"
    );
    assert!(
        !first_page_glyphs.is_empty(),
        "first physical page retains its body glyphs"
    );
    assert!(
        tail_glyphs
            .iter()
            .all(|glyph| first_page_glyphs.contains(glyph)),
        "overshooting slice does not retain glyphs beyond the current page's full-page registry"
    );

    // The clip is only for body selection: output viewBox and canvas still
    // span the native 80..120 tail even though the note page ends at 100.
    assert_eq!(scenes[0].page.height, 40);
    let xml = roxmltree::Document::parse(&scenes[0].page.svg).unwrap();
    assert_eq!(
        view_box_numbers(xml.root_element()),
        vec![0.0, 80.0, f64::from(layout.pages[0].page.width), 40.0,]
    );
    let canvas = xml
        .root_element()
        .children()
        .find(|node| node.has_tag_name("rect"))
        .expect("ordinary continuation retains its canvas");
    assert_eq!(number_attribute(canvas, "y"), 80.0);
    assert_eq!(number_attribute(canvas, "height"), 40.0);
}

#[test]
fn nonzero_slice_preserves_native_oblique_ink_marker_and_payload() {
    let mut page = page_with_uncolored_stroke();
    let mut stroke = oblique_saved_stroke(false);
    for point in &mut stroke.points {
        point.y += 40.0;
    }
    page.objects = vec![stroke.into()];
    let document = document(page);
    let layout = layout_document(&document);
    let options = RenderOptions::default();
    let fonts = render::fonts::FontBook::default();
    let mut cache = render::DocumentTextCache::default();
    let requests = [
        render::PageSceneRequest::full_page(&layout.pages[0]),
        render::PageSceneRequest::sliced(&layout.pages[0], 30, 40, true).unwrap(),
    ];
    let scenes = cache.render_layout_page_scene_requests(
        &document,
        &requests,
        &options,
        &fonts,
        &mut |_| {},
    );
    assert_eq!(
        scenes[0].ink.len(),
        1,
        "full scene registers native oblique ink"
    );
    assert_eq!(
        scenes[1].ink.len(),
        1,
        "intersecting slice retains native ink"
    );
    let (full_id, full_ink) = scenes[0].ink.iter().next().unwrap();
    let (slice_id, slice_ink) = scenes[1].ink.iter().next().unwrap();
    assert_eq!(full_id.marker_id(0), slice_id.marker_id(0));
    assert_eq!(full_ink.bounds, slice_ink.bounds);
    assert_eq!(full_ink.opacity.to_bits(), slice_ink.opacity.to_bits());
    match (&full_ink.payload, &slice_ink.payload) {
        (
            crate::render::native_ink::NativeInkPayload::Mesh {
                mesh: full_mesh,
                color: full_color,
            },
            crate::render::native_ink::NativeInkPayload::Mesh {
                mesh: slice_mesh,
                color: slice_color,
            },
        ) => {
            assert_eq!(full_mesh, slice_mesh);
            assert_eq!(full_color, slice_color);
        }
        _ => panic!("slice changed the retained native ink payload kind"),
    }
    assert!(slice_ink.bounds.y_min < 70.0 && slice_ink.bounds.y_max > 30.0);
    assert!(scenes[1].page.svg.contains("id=\"sdocx-native-ink-0\""));

    let pdf_options = crate::pdf::PdfOptions::from_font_book(&fonts);
    let full_pdf =
        crate::pdf::render_scenes_pdf_with_progress(&scenes[..1], &pdf_options, &mut |_| {})
            .unwrap();
    let slice_pdf =
        crate::pdf::render_scenes_pdf_with_progress(&scenes[1..], &pdf_options, &mut |_| {})
            .unwrap();
    let assert_field_form = |bytes: &[u8], expected_height: f64| {
        let pdf = lopdf::Document::load_mem(bytes).unwrap();
        assert_eq!(pdf.get_pages().len(), 1);
        let page_id = *pdf.get_pages().values().next().unwrap();
        let page = pdf.get_dictionary(page_id).unwrap();
        let media_box = page.get(b"MediaBox").unwrap().as_array().unwrap();
        let coordinates = media_box
            .iter()
            .map(|value| match value {
                lopdf::Object::Integer(value) => *value as f64,
                lopdf::Object::Real(value) => f64::from(*value),
                _ => panic!("unexpected MediaBox coordinate: {value:?}"),
            })
            .collect::<Vec<_>>();
        assert!((coordinates[2] - coordinates[0] - 75.0).abs() < 0.01);
        assert!((coordinates[3] - coordinates[1] - expected_height).abs() < 0.01);

        let field_forms = pdf
            .objects
            .values()
            .filter_map(|object| object.as_stream().ok())
            .filter(|stream| {
                stream
                    .dict
                    .get(b"Subtype")
                    .and_then(lopdf::Object::as_name)
                    .is_ok_and(|name| name == b"Form")
                    && stream
                        .dict
                        .get(b"BBox")
                        .and_then(lopdf::Object::as_array)
                        .is_ok_and(|bbox| {
                            bbox.len() == 4
                                && bbox
                                    .iter()
                                    .zip([0.0, 0.0, 1.0, 1.0])
                                    .all(|(value, expected)| match value {
                                        lopdf::Object::Integer(value) => *value as f64 == expected,
                                        lopdf::Object::Real(value) => f64::from(*value) == expected,
                                        _ => false,
                                    })
                        })
                    && stream.decompressed_content().is_ok_and(|content| {
                        let marker_operator = b" rg 0 0 1 1 re f";
                        content
                            .windows(marker_operator.len())
                            .any(|window| window == marker_operator)
                    })
            })
            .count();
        assert_eq!(
            field_forms, 1,
            "serialized PDF contains one native ink field Form"
        );
    };
    assert_field_form(&full_pdf, 75.0);
    assert_field_form(&slice_pdf, 30.0);
}

fn view_box_numbers(root: roxmltree::Node<'_, '_>) -> Vec<f64> {
    root.attribute("viewBox")
        .unwrap()
        .split_whitespace()
        .map(|component| component.parse().unwrap())
        .collect()
}

fn number_attribute(node: roxmltree::Node<'_, '_>, name: &str) -> f64 {
    node.attribute(name).unwrap().parse().unwrap()
}

fn tagged_text_origins(bytes: &[u8]) -> Vec<(Vec<u8>, [f64; 2])> {
    let pdf = lopdf::Document::load_mem(bytes).unwrap();
    let page_id = *pdf.get_pages().values().next().unwrap();
    let content = lopdf::content::Content::decode(&pdf.get_page_content(page_id).unwrap()).unwrap();
    let number = |object: &lopdf::Object| match object {
        lopdf::Object::Integer(value) => *value as f64,
        lopdf::Object::Real(value) => f64::from(*value),
        _ => panic!("expected PDF numeric operand, got {object:?}"),
    };
    let mut ctm = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut graphics_stack = Vec::new();
    let mut tags: Vec<Option<Vec<u8>>> = Vec::new();
    let mut origins = Vec::new();
    for operation in content.operations {
        match operation.operator.as_str() {
            "q" => graphics_stack.push(ctm),
            "Q" => ctm = graphics_stack.pop().unwrap(),
            "cm" => {
                let next: [f64; 6] = operation
                    .operands
                    .iter()
                    .map(number)
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap();
                let [a, b, c, d, e, f] = ctm;
                let [na, nb, nc, nd, ne, nf] = next;
                ctm = [
                    a * na + c * nb,
                    b * na + d * nb,
                    a * nc + c * nd,
                    b * nc + d * nd,
                    a * ne + c * nf + e,
                    b * ne + d * nf + f,
                ];
            }
            "BDC" => {
                let actual = operation
                    .operands
                    .get(1)
                    .and_then(|properties| properties.as_dict().ok())
                    .and_then(|properties| properties.get(b"ActualText").ok())
                    .and_then(|text| text.as_str().ok())
                    .map(<[u8]>::to_vec);
                tags.push(actual.or_else(|| tags.last().cloned().flatten()));
            }
            "BMC" => tags.push(tags.last().cloned().flatten()),
            "EMC" => {
                tags.pop().unwrap();
            }
            "Tm" => {
                let Some(actual_text) = tags.last().and_then(Option::as_ref) else {
                    continue;
                };
                let [_, _, _, _, x, y]: [f64; 6] = operation
                    .operands
                    .iter()
                    .map(number)
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap();
                origins.push((
                    actual_text.clone(),
                    [
                        ctm[0] * x + ctm[2] * y + ctm[4],
                        ctm[1] * x + ctm[3] * y + ctm[5],
                    ],
                ));
            }
            _ => {}
        }
    }
    origins
}
