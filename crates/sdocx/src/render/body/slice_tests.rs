use super::cache_tests::preparation_document;
use crate::layout_document;
use crate::model::text_index::TextSource;
use crate::render::tests::{document, oblique_saved_stroke, page_with_uncolored_stroke};
use crate::render::{self, RenderOptions};

#[test]
fn overlay_slice_uses_note_coordinates_and_rebases_tagged_pdf_text() {
    let document = preparation_document();
    let layout = layout_document(&document);
    let layout_page = &layout.pages[0];
    let fonts = render::fonts::FontBook::default();
    let options = RenderOptions::default();
    let mut cache = render::DocumentTextCache::default();

    let full =
        cache.render_layout_page_scenes(&document, &[layout_page], &options, &fonts, &mut |_| {});
    let width = layout_page.page.width;
    assert_scene_view_box(&full[0], width, 0, layout_page.page.height);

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
    let xml = assert_scene_view_box(&overlay[0], width, y, height);
    assert!(
        !xml.root_element()
            .children()
            .any(|node| node.has_tag_name("rect"))
    );
    let full_glyphs = glyph_keys(&full[0]);
    assert!(
        glyph_keys(&overlay[0])
            .iter()
            .any(|glyph| full_glyphs.contains(glyph)),
        "visible slice retains a glyph at the same absolute note coordinate"
    );

    let pdf_options = crate::pdf::PdfOptions::from_font_book(&fonts);
    let render_pdf = |scenes: &[render::RenderedScene]| {
        let bytes =
            crate::pdf::render_scenes_pdf_with_progress(scenes, &pdf_options, &mut |_| {}).unwrap();
        lopdf::Document::load_mem(&bytes).unwrap()
    };
    let full_origins = tagged_text_origins(&render_pdf(&full));
    let pdf = render_pdf(&overlay);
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
    assert_eq!(pdf.get_pages().len(), 1);
    let root_id = pdf.trailer.get(b"Root").unwrap().as_reference().unwrap();
    assert!(pdf.get_dictionary(root_id).unwrap().has(b"StructTreeRoot"));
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
    let (top, height) = (80, 40);
    assert!(top + height > layout.pages[0].page.height);
    let requests = [
        render::PageSceneRequest::sliced(&layout.pages[0], top, height, true).unwrap(),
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
    let [tail, first_page, next_page] = scenes.as_slice() else {
        panic!("expected tail and two full pages");
    };
    let tail_glyphs = glyph_keys(tail);
    let first_page_glyphs = glyph_keys(first_page);
    assert!(
        !tail_glyphs.is_empty(),
        "tail includes its visible body line"
    );
    assert!(
        !glyph_keys(next_page).is_empty(),
        "second physical page retains its body glyphs"
    );
    assert!(
        tail_glyphs
            .iter()
            .all(|glyph| first_page_glyphs.contains(glyph)),
        "overshooting slice does not retain glyphs beyond the current page's full-page registry"
    );

    // The clip is only for body selection: output viewBox and canvas still
    // span the native 80..120 tail even though the note page ends at 100.
    let xml = assert_scene_view_box(tail, layout.pages[0].page.width, top, height);
    let canvas = xml
        .root_element()
        .children()
        .find(|node| node.has_tag_name("rect"))
        .expect("ordinary continuation retains its canvas");
    assert_eq!(number_attribute(canvas, "y"), f64::from(top));
    assert_eq!(number_attribute(canvas, "height"), f64::from(height));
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
        scenes[0].ink.group_count(),
        1,
        "full scene registers native oblique ink"
    );
    assert_eq!(
        scenes[1].ink.group_count(),
        1,
        "intersecting slice retains native ink"
    );
    let (full_id, full_ink) = scenes[0].ink.fields().next().unwrap();
    let (slice_id, slice_ink) = scenes[1].ink.fields().next().unwrap();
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
    for (scene, expected_height) in [(&scenes[0], 75.0), (&scenes[1], 30.0)] {
        let bytes = crate::pdf::render_scenes_pdf_with_progress(
            std::slice::from_ref(scene),
            &pdf_options,
            &mut |_| {},
        )
        .unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        assert_eq!(pdf.get_pages().len(), 1);
        let page_id = *pdf.get_pages().values().next().unwrap();
        let page = pdf.get_dictionary(page_id).unwrap();
        let media_box = page.get(b"MediaBox").unwrap().as_array().unwrap();
        let coordinates = media_box.iter().map(pdf_number).collect::<Vec<_>>();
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
                        .is_ok_and(|bbox| bbox.iter().map(pdf_number).eq([0.0, 0.0, 1.0, 1.0]))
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
    }
}

fn assert_scene_view_box(
    scene: &render::RenderedScene,
    width: u32,
    top: u32,
    height: u32,
) -> roxmltree::Document<'_> {
    assert_eq!(scene.page.height, height);
    let xml = roxmltree::Document::parse(&scene.page.svg).unwrap();
    let view_box = xml
        .root_element()
        .attribute("viewBox")
        .unwrap()
        .split_whitespace()
        .map(|component| component.parse::<f64>().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        view_box,
        [0.0, f64::from(top), f64::from(width), f64::from(height)]
    );
    xml
}

fn glyph_keys(scene: &render::RenderedScene) -> Vec<(u32, [f64; 2], &TextSource)> {
    scene
        .text
        .iter()
        .flat_map(|(_, block)| &block.runs)
        .flat_map(|run| &run.glyphs)
        .map(|glyph| (glyph.glyph_id, glyph.origin, &glyph.source))
        .collect()
}

fn number_attribute(node: roxmltree::Node<'_, '_>, name: &str) -> f64 {
    node.attribute(name).unwrap().parse().unwrap()
}

fn pdf_number(object: &lopdf::Object) -> f64 {
    match object {
        lopdf::Object::Integer(value) => *value as f64,
        lopdf::Object::Real(value) => f64::from(*value),
        _ => panic!("expected PDF numeric operand, got {object:?}"),
    }
}

fn tagged_text_origins(pdf: &lopdf::Document) -> Vec<(Vec<u8>, [f64; 2])> {
    let page_id = *pdf.get_pages().values().next().unwrap();
    let content = lopdf::content::Content::decode(&pdf.get_page_content(page_id).unwrap()).unwrap();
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
                    .map(pdf_number)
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
                    .map(pdf_number)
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
