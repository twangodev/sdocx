#[cfg(feature = "pdf")]
use crate::render::tests::pdf_object_dictionary;
use crate::render::tests::{document, oblique_saved_stroke, page_with_uncolored_stroke};
use crate::render::{self, RenderOptions, render_document_svg};
use crate::{Color, layout_document};

#[test]
fn public_oblique_svg_uses_native_saved_mesh_color_and_replay_parts() {
    for selected_v1 in [false, true] {
        let stroke = oblique_saved_stroke(selected_v1);
        let sample_count = stroke.points.len();
        let mut page = page_with_uncolored_stroke();
        page.background_color = Some(Color {
            r: 37,
            g: 37,
            b: 37,
        });
        page.objects = vec![stroke.into()];
        let document = document(page);
        let normal = render_document_svg(&document, &RenderOptions::default())
            .remove(0)
            .svg;
        assert!(normal.contains("mix-blend-mode:lighten"));
        assert!(normal.contains("shape-rendering=\"crispEdges\""));
        let document_svg = roxmltree::Document::parse(&normal).unwrap();
        let opacity = document_svg
            .descendants()
            .find(|node| node.has_tag_name("g") && node.attribute("filter").is_some())
            .unwrap()
            .attribute("opacity")
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert!((opacity - 128.0 / 255.0).abs() < 1e-6);
        let matrix = document_svg
            .descendants()
            .find(|node| node.has_tag_name("feColorMatrix"))
            .unwrap()
            .attribute("values")
            .unwrap()
            .split_whitespace()
            .map(|value| value.parse::<f64>().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(matrix.len(), 20);
        assert!((matrix[4] - 17.0 / 255.0).abs() < 1e-6);
        assert!((matrix[9] - 34.0 / 255.0).abs() < 1e-6);
        assert!((matrix[14] - 51.0 / 255.0).abs() < 1e-6);

        let layout = layout_document(&document);
        let replay =
            render::render_layout_page_replay_svg(&document, &layout, 0, &RenderOptions::default())
                .unwrap()
                .svg;
        assert!(replay.contains("data-replay-stroke=\"0\""));
        let parts = roxmltree::Document::parse(&replay)
            .unwrap()
            .descendants()
            .filter_map(|node| node.attribute("data-replay-part"))
            .map(|value| value.parse::<usize>().unwrap())
            .collect::<Vec<_>>();
        assert!(!parts.is_empty());
        assert!(parts.iter().all(|part| (1..=sample_count).contains(part)));
        assert!(
            parts.contains(&sample_count),
            "terminal field is attributed to the final saved sample"
        );
    }
}

#[test]
fn long_oblique_svg_only_expands_triangles_that_reach_the_page() {
    let mut stroke = oblique_saved_stroke(false);
    stroke.points[0].y = 10.0;
    stroke.points[1] = crate::Point { x: 4096.0, y: 10.0 };
    stroke.rendering.as_mut().unwrap().properties.compressed = false;
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.into()];
    let document = document(page);
    let options = RenderOptions::default();
    let svg = render_document_svg(&document, &options).remove(0).svg;
    let layout = layout_document(&document);
    let replay = render::render_layout_page_replay_svg(&document, &layout, 0, &options)
        .unwrap()
        .svg;
    let paths = svg.matches("<path").count();
    assert!((1..2000).contains(&paths), "visible path count {paths}");
    assert_eq!(replay.matches("<path").count(), paths);
    assert!(replay.contains(r#"data-replay-part="2""#));
}

#[test]
fn descendant_oblique_keeps_the_context_free_fallback() {
    for selected_v1 in [false, true] {
        let stroke = oblique_saved_stroke(selected_v1);
        let mut page = page_with_uncolored_stroke();
        page.objects = vec![crate::PageObject {
            render_layer: crate::ObjectRenderLayer::Base,
            source_offset: None,
            content: crate::PageObjectContent::Descendant(Box::new(
                crate::PageObjectContent::Stroke(stroke),
            )),
        }];
        let svg = render_document_svg(&document(page), &RenderOptions::default())
            .remove(0)
            .svg;
        assert!(!svg.contains("mix-blend-mode:lighten"));
        assert!(!svg.contains("feColorMatrix"));
        assert!(!svg.contains("sdocx-native-ink"));
    }
}

#[cfg(feature = "pdf")]
#[test]
fn oversized_oblique_pdf_mesh_uses_one_vector_silhouette() {
    let mut stroke = oblique_saved_stroke(false);
    stroke.points[1].x = 4096.0;
    stroke.rendering.as_mut().unwrap().properties.compressed = false;
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.into()];
    let document = document(page);
    let layout = layout_document(&document);
    let scenes = render::DocumentTextCache::default().render_layout_page_scenes(
        &document,
        &[&layout.pages[0]],
        &RenderOptions::default(),
        &crate::fonts::FontBook::default(),
        &mut |_| {},
    );
    let scene = &scenes[0];
    assert!(scene.ink.is_empty());
    assert!(!scene.page.svg.contains("sdocx-native-ink"));
    assert!(!scene.page.svg.contains("linearGradient"));
    assert_eq!(scene.page.svg.matches("<path").count(), 1);
    let svg = roxmltree::Document::parse(&scene.page.svg).unwrap();
    let path = svg.descendants().find(|n| n.has_tag_name("path")).unwrap();
    assert_eq!(path.attribute("fill"), Some("#112233"));
    let opacity: f64 = path.attribute("fill-opacity").unwrap().parse().unwrap();
    assert!((opacity - 128.0 / 255.0).abs() < 1e-6);
    let bytes =
        crate::pdf::render_native_scene_pdf_for_test(scene, &crate::PdfOptions::default()).unwrap();
    let output = lopdf::Document::load_mem(&bytes).unwrap();
    assert_eq!(output.get_pages().len(), 1);
    assert!(
        output
            .objects
            .values()
            .filter_map(pdf_object_dictionary)
            .all(
                |dict| dict.get(b"Subtype").and_then(lopdf::Object::as_name).ok() != Some(b"Image")
            )
    );
}

#[cfg(feature = "pdf")]
#[test]
fn fully_clipped_oblique_silhouette_does_not_fall_back_to_the_centerline() {
    let mut stroke = oblique_saved_stroke(false);
    stroke.points[1].x = 4096.0;
    stroke.rendering.as_mut().unwrap().properties.compressed = false;
    let paint = crate::prepare_stroke_for_page(&stroke, false);
    assert!(
        paint.coverage_mesh.as_ref().unwrap().triangles.len() > crate::pdf::MAX_FIELD_TRIANGLES
    );
    let mut scene = render::vector::Scene::for_page(300, 100., 300);
    scene.retain_native_paint();
    assert!(super::render(&mut scene, &paint, false));
    assert!(scene.native_ink().is_empty());
    assert!(!scene.finish().contains("<path"));
}

#[cfg(feature = "pdf")]
#[test]
fn public_oblique_pdf_lowers_the_saved_mesh_without_raster_images() {
    for selected_v1 in [false, true] {
        let mut page = page_with_uncolored_stroke();
        page.objects = vec![oblique_saved_stroke(selected_v1).into()];
        let bytes = crate::render_document_pdf(
            &document(page),
            &RenderOptions::default(),
            &crate::PdfOptions::default(),
        )
        .unwrap();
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
        assert_eq!(images, 0);
        let native_forms = pdf
            .objects
            .values()
            .filter_map(|object| object.as_stream().ok())
            .filter(|stream| {
                stream
                    .dict
                    .get(b"Subtype")
                    .and_then(lopdf::Object::as_name)
                    .is_ok_and(|name| name == b"Form")
            })
            .filter(|stream| {
                stream.decompressed_content().is_ok_and(|content| {
                    content.windows(4).any(|window| window == b" rg ")
                        && content.windows(2).any(|window| window == b" f")
                })
            })
            .count();
        assert!(
            native_forms > 0,
            "native coverage must lower into a colored PDF Form"
        );
    }
}
