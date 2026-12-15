use super::fixtures::{BEND, STRAIGHT, VARIED_SCREEN, marker_stroke, native_frame_png};
use super::native_frame::native_rgba;
use crate::render::{
    LegacyMarkerCenterlineProfile,
    vector::{Gradient, Scene, Svg},
};
use crate::{BoundingBox, Color, Document, Page, Point, RenderOptions};

fn document(points: &[[f32; 2]], tool: u16, count: usize) -> Document {
    let stroke = marker_stroke(points, tool, 12., 128);
    let page = Page {
        uuid: "marker-test".into(),
        width: 1920,
        height: 1080,
        content_bbox: BoundingBox::default(),
        background_color: None,
        template: None,
        background: Default::default(),
        objects: std::iter::repeat_n(stroke, count).map(Into::into).collect(),
    };
    Document {
        pages: vec![page],
        metadata: Default::default(),
    }
}
fn options() -> RenderOptions {
    RenderOptions {
        legacy_marker_vector_profile: Some(LegacyMarkerCenterlineProfile {
            screen_width: 1920,
            screen_height: 1080,
        }),
        ..Default::default()
    }
}
fn native_errors<const N: usize>(svgs: [&str; N], native_png: &[u8], scale: f32) -> [u64; N] {
    let native = native_rgba(native_png, 1920, 1080);
    svgs.map(|svg| frame_error(svg, &native, scale))
}

fn frame_error(svg: &str, native: &[u8], scale: f32) -> u64 {
    let tree = resvg::usvg::Tree::from_str(svg, &Default::default()).unwrap();
    let mut pix = resvg::tiny_skia::Pixmap::new(1920, 1080).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pix.as_mut(),
    );
    let data = pix.data();
    let bg = [data[0], data[1], data[2]];
    let mut err = 0u64;
    for (actual, native) in data
        .as_chunks::<4>()
        .0
        .iter()
        .zip(native.as_chunks::<4>().0)
    {
        for c in 0..3 {
            let wanted = (f64::from(native[c])
                + f64::from(bg[c]) * (1. - f64::from(native[3]) / 255.))
                .round()
                .clamp(0., 255.) as i32;
            err += u64::from(actual[c].abs_diff(wanted as u8));
        }
    }
    err
}
fn marker_form_contents(pdf: &lopdf::Document) -> impl Iterator<Item = Vec<u8>> {
    let start_cap = b"/M1 gs /C1 Do";
    pdf.objects
        .values()
        .filter_map(|object| object.as_stream().ok())
        .filter(|stream| {
            stream
                .dict
                .get(b"Subtype")
                .and_then(lopdf::Object::as_name)
                .is_ok_and(|name| name == b"Form")
        })
        .filter_map(|stream| stream.decompressed_content().ok())
        .filter(move |data| {
            data.windows(start_cap.len())
                .any(|window| window == start_cap)
        })
}

#[test]
fn bounded_saved_host_controls_export_svg_and_pdf() {
    for (points, native) in [
        (&STRAIGHT, native_frame_png!("straight")),
        (&BEND, native_frame_png!("bend")),
    ] {
        let doc = document(points, 2, 1);
        let svg = crate::render_document_svg(&doc, &options()).remove(0).svg;
        assert!(svg.contains("linearGradient"));
        let fallback = crate::render_document_svg(&doc, &RenderOptions::default())
            .remove(0)
            .svg;
        let [l1, fallback_l1] = native_errors([&svg, &fallback], native, 1.);
        assert!(
            l1 < 5_000 && l1 < fallback_l1,
            "{points:?}: vector {l1}, fallback {fallback_l1}"
        );
        let pdf =
            crate::render_document_pdf(&doc, &options(), &crate::PdfOptions::default()).unwrap();
        let parsed = lopdf::Document::load_mem(&pdf).unwrap();
        let mut forms = marker_form_contents(&parsed);
        let form = forms.next().expect("retained Marker form");
        assert!(forms.next().is_none());
        let content = std::str::from_utf8(&form).unwrap();
        let body = content.find("/A0 gs").unwrap();
        let start = content.find("/M1 gs /C1 Do").unwrap();
        let last = content.rfind(" gs ").unwrap();
        assert!(
            body < start && start < last,
            "body, start cap and final paint must retain order"
        );
    }
}
#[test]
fn invalid_metadata_and_page_budget_fall_back_atomically() {
    let invalid = crate::render_document_svg(&document(&BEND, 3, 1), &options())
        .remove(0)
        .svg;
    assert!(!invalid.contains("linearGradient"));
    let svg = crate::render_document_svg(&document(&BEND, 2, 8), &options())
        .remove(0)
        .svg;
    let xml = roxmltree::Document::parse(&svg).unwrap();
    let gradients = xml
        .descendants()
        .filter(|n| n.has_tag_name("linearGradient"))
        .count();
    let single = crate::render_document_svg(&document(&BEND, 2, 1), &options())
        .remove(0)
        .svg;
    let single = roxmltree::Document::parse(&single).unwrap();
    let single_gradients = single
        .descendants()
        .filter(|n| n.has_tag_name("linearGradient"))
        .count();
    assert!(single_gradients > 0);
    assert_eq!(gradients, 4 * single_gradients);
    assert!(xml.descendants().any(|n| n.has_tag_name("polyline")));
    let pdf = crate::render_document_pdf(
        &document(&BEND, 2, 8),
        &options(),
        &crate::PdfOptions::default(),
    )
    .unwrap();
    assert!(lopdf::Document::load_mem(&pdf).is_ok());
}

#[test]
fn invalid_cap_gradients_and_empty_mesh_reject_the_whole_stroke() {
    let valid_cap = vec![
        [0., 0., 0., 0.],
        [1., 0., 1., 0.],
        [0., 1., 0., 1.],
        [1., 0., 1., 0.],
        [1., 1., 1., 1.],
        [0., 1., 0., 1.],
    ];
    let mut mesh = crate::ink::legacy_marker_mesh::Mesh {
        body: vec![[0., 0.], [1., 0.], [0., 1.]],
        fringe: [vec![], vec![]],
        caps: [valid_cap.clone(), valid_cap.clone()],
    };
    assert!(super::run(&mesh, 0x80ffcb30, 10_000., &[], [1920., 1080.]).is_some());
    mesh.caps[0][2] = mesh.caps[0][0];
    assert!(super::run(&mesh, 0x80ffcb30, 10_000., &[], [1920., 1080.]).is_none());
    mesh.caps[0] = valid_cap.clone();
    mesh.caps[1][0] = [999_999., 0., 0., 0.];
    mesh.caps[1][1] = [1_000_000., 0., 1., 0.];
    mesh.caps[1][2] = [999_999., 1., 0., 1.];
    assert!(super::run(&mesh, 0x80ffcb30, 10_000., &[], [1920., 1080.]).is_none());
    mesh.caps[1] = valid_cap;
    mesh.body.clear();
    assert!(super::run(&mesh, 0x80ffcb30, 10_000., &[], [1920., 1080.]).is_none());
}

#[test]
fn admitted_marker_advances_rendering_progress() {
    let document = document(&BEND, 2, 1);
    let layout = crate::layout_document(&document);
    let mut events = Vec::new();
    let rendered = crate::DocumentTextCache::default()
        .render_layout_page_svg_with_progress(
            &document,
            &layout,
            0,
            &options(),
            &crate::fonts::FontBook::default(),
            &mut |event| events.push(event),
        )
        .unwrap();
    assert!(rendered.svg.contains("linearGradient"));
    assert!(events.contains(&crate::Progress::new(
        crate::ProgressStage::Rendering,
        1,
        Some(1)
    )));
}

#[test]
fn top_layer_marker_keeps_order_after_base_stroke() {
    let mut doc = document(&BEND, 2, 1);
    let marker = doc.pages[0].objects.remove(0);
    let mut base = marker.clone();
    let crate::PageObjectContent::Stroke(stroke) = &mut base.content else {
        panic!("stroke")
    };
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.tool_type_raw = 3;
    rendering.properties.top_layer_pen = false;
    doc.pages[0].objects = vec![marker, base];
    let svg = crate::render_document_svg(&doc, &options()).remove(0).svg;
    let xml = roxmltree::Document::parse(&svg).unwrap();
    let polyline = xml
        .descendants()
        .find(|n| n.has_tag_name("polyline"))
        .unwrap();
    let gradient = xml
        .descendants()
        .find(|n| n.has_tag_name("linearGradient"))
        .unwrap();
    assert!(polyline.range().start < gradient.range().start);
    assert!(gradient.ancestors().any(|n| {
        n.attribute("style")
            .is_some_and(|s| s.contains("mix-blend-mode"))
    }));
    let pdf = crate::render_document_pdf(&doc, &options(), &crate::PdfOptions::default()).unwrap();
    let pdf = lopdf::Document::load_mem(&pdf).unwrap();
    assert!(marker_form_contents(&pdf).next().is_some());
}

#[test]
fn finer_grid_admits_varied_blue_native_control() {
    let mut doc = document(&BEND, 2, 1);
    let crate::PageObjectContent::Stroke(stroke) = &mut doc.pages[0].objects[0].content else {
        panic!("stroke")
    };
    stroke.points = VARIED_SCREEN
        .into_iter()
        .map(|[x, y]| Point {
            x: x.into(),
            y: y.into(),
        })
        .collect();
    stroke.pen_width = 8.;
    stroke.color = Some(Color {
        r: 0x40,
        g: 0x80,
        b: 0xf0,
    });
    let style = &mut stroke.rendering.as_mut().unwrap().style;
    style.pen_size = Some(8.);
    style.color_argb = Some(0xc84080f0);
    let mut opts = options();
    opts.legacy_marker_vector_profile = Some(LegacyMarkerCenterlineProfile {
        screen_width: 720,
        screen_height: 480,
    });
    let svg = crate::render_document_svg(&doc, &opts).remove(0).svg;
    let fallback = crate::render_document_svg(&doc, &RenderOptions::default())
        .remove(0)
        .svg;
    let native = native_frame_png!("varied-screen");
    assert!(svg.contains("linearGradient"));
    let [actual, generic] = native_errors([&svg, &fallback], native, 1.);
    assert!(
        actual < 10_000 && actual < generic,
        "vector {actual}, fallback {generic}"
    );
    let pdf = crate::render_document_pdf(&doc, &opts, &crate::PdfOptions::default()).unwrap();
    let pdf = lopdf::Document::load_mem(&pdf).unwrap();
    assert!(marker_form_contents(&pdf).next().is_some());
}

#[test]
fn self_overlap_native_control_uses_bounded_vector_paint() {
    let mut doc = document(&BEND, 2, 1);
    let crate::PageObjectContent::Stroke(stroke) = &mut doc.pages[0].objects[0].content else {
        panic!("stroke")
    };
    stroke.points = [
        [30., 30.],
        [50., 30.],
        [50., 50.],
        [30., 50.],
        [30., 30.],
        [50., 30.],
    ]
    .into_iter()
    .map(|[x, y]| Point { x, y })
    .collect();
    let native = native_frame_png!("self-overlap");
    let svg = crate::render_document_svg(&doc, &options()).remove(0).svg;
    let fallback = crate::render_document_svg(&doc, &RenderOptions::default())
        .remove(0)
        .svg;
    assert!(svg.contains("linearGradient"));
    let [actual, generic] = native_errors([&svg, &fallback], native, 1.);
    assert!(
        actual < 8_000 && actual < generic,
        "vector {actual}, fallback {generic}"
    );
    let pdf = crate::render_document_pdf(&doc, &options(), &crate::PdfOptions::default()).unwrap();
    let pdf = lopdf::Document::load_mem(&pdf).unwrap();
    assert!(marker_form_contents(&pdf).next().is_some());
}

#[test]
fn measured_svg_budget_covers_real_nodes_with_large_ids() {
    let doc = document(&BEND, 2, 1);
    let crate::PageObjectContent::Stroke(stroke) = &doc.pages[0].objects[0].content else {
        panic!("stroke")
    };
    let source = super::SourceStroke {
        points: stroke
            .points
            .iter()
            .map(|p| [p.x as f32, p.y as f32])
            .collect(),
        size: 12.,
        screen: [1920, 1080],
        argb: 0x80ffcb30,
        scale: 1.,
        page: [1920., 1080.],
    };
    let mut budget = super::SourcePageBudget::default();
    let prepared = super::execute(&source, &mut budget).unwrap();
    let reserved = budget.svg_bytes;
    let mut scene = Scene::new(Svg::new().width(1920).height(1080));
    for _ in 0..10_000 {
        let _ = scene.definition::<Gradient>();
    }
    assert!(super::emit(&mut scene, prepared));
    assert!(scene.finish().len() <= reserved);
}

#[test]
fn narrow_effective_widths_choose_backend_fallback() {
    for size in [2.0, 2.5, 3.0, 4.0, 5.0, 5.99, 6.0] {
        let mut doc = document(&STRAIGHT, 2, 1);
        let crate::PageObjectContent::Stroke(stroke) = &mut doc.pages[0].objects[0].content else {
            panic!("stroke");
        };
        stroke.pen_width = size;
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(size);
        let vector_svg = crate::render_document_svg(&doc, &options()).remove(0).svg;
        let fallback_svg = crate::render_document_svg(&doc, &RenderOptions::default())
            .remove(0)
            .svg;
        assert_eq!(vector_svg == fallback_svg, size < 3.0, "SVG size {size}");
        assert_eq!(
            vector_svg.contains("shape-rendering=\"crispEdges\""),
            (3.0..4.0).contains(&size),
            "SVG hint size {size}"
        );
        let vector_pdf =
            crate::render_document_pdf(&doc, &options(), &crate::PdfOptions::default()).unwrap();
        let fallback_pdf = crate::render_document_pdf(
            &doc,
            &RenderOptions::default(),
            &crate::PdfOptions::default(),
        )
        .unwrap();
        assert_eq!(vector_pdf == fallback_pdf, size < 6.0, "PDF size {size}");
    }
}

#[test]
fn width_six_svg_improves_on_native_host_control() {
    let mut doc = document(&STRAIGHT, 2, 1);
    let crate::PageObjectContent::Stroke(stroke) = &mut doc.pages[0].objects[0].content else {
        panic!("stroke");
    };
    stroke.pen_width = 6.0;
    stroke.rendering.as_mut().unwrap().style.pen_size = Some(6.0);
    let candidate = crate::render_document_svg(&doc, &options()).remove(0).svg;
    let fallback = crate::render_document_svg(&doc, &RenderOptions::default())
        .remove(0)
        .svg;
    let native = native_frame_png!("size6");
    let [actual, generic] = native_errors([&candidate, &fallback], native, 1.);
    assert!(actual < generic);
}

#[test]
fn identical_top_layer_strokes_improve_against_native_two_draws() {
    let doc = document(&STRAIGHT, 2, 2);
    let candidate = crate::render_document_svg(&doc, &options()).remove(0).svg;
    let fallback = crate::render_document_svg(&doc, &RenderOptions::default())
        .remove(0)
        .svg;
    let native = native_frame_png!("two-drawing");
    let [actual, generic] = native_errors([&candidate, &fallback], native, 1.);
    assert!(
        actual < 4_000 && actual < generic,
        "vector {actual}, fallback {generic}"
    );
    let pdf = crate::render_document_pdf(&doc, &options(), &crate::PdfOptions::default()).unwrap();
    let pdf = lopdf::Document::load_mem(&pdf).unwrap();
    assert_eq!(marker_form_contents(&pdf).count(), 2);
    let wrapper = pdf
        .objects
        .values()
        .filter_map(|o| o.as_stream().ok())
        .filter_map(|s| s.decompressed_content().ok())
        .find(|data| {
            data.windows(b"/x0 Do".len()).any(|w| w == b"/x0 Do")
                && data.windows(b"/x1 Do".len()).any(|w| w == b"/x1 Do")
        })
        .expect("ordered two-stroke wrapper");
    let wrapper = std::str::from_utf8(&wrapper).unwrap();
    assert!(wrapper.find("/x0 Do").unwrap() < wrapper.find("/x1 Do").unwrap());
}

#[test]
fn distinct_top_layer_strokes_match_native_order() {
    let mut doc = document(&STRAIGHT, 2, 2);
    let crate::PageObjectContent::Stroke(stroke) = &mut doc.pages[0].objects[1].content else {
        panic!("stroke");
    };
    for point in &mut stroke.points {
        point.y += 5.0;
    }
    stroke.color = Some(Color {
        r: 0,
        g: 96,
        b: 255,
    });
    stroke.rendering.as_mut().unwrap().style.color_argb = Some(0x800060ff);
    let native = native_frame_png!("two-distinct");
    let candidate = crate::render_document_svg(&doc, &options()).remove(0).svg;
    let fallback = crate::render_document_svg(&doc, &RenderOptions::default())
        .remove(0)
        .svg;
    doc.pages[0].objects.swap(0, 1);
    let reversed = crate::render_document_svg(&doc, &options()).remove(0).svg;
    let [actual, generic, reversed_error] =
        native_errors([&candidate, &fallback, &reversed], native, 1.);
    assert!(
        actual < 6_000 && actual < generic && actual < reversed_error,
        "vector {actual}, fallback {generic}, reversed {reversed_error}"
    );
}

#[test]
fn low_alpha_second_stroke_improves_against_native() {
    let mut doc = document(&STRAIGHT, 2, 2);
    let crate::PageObjectContent::Stroke(stroke) = &mut doc.pages[0].objects[1].content else {
        panic!("stroke");
    };
    for point in &mut stroke.points {
        point.y += 5.0;
    }
    stroke.color = Some(Color {
        r: 0,
        g: 96,
        b: 255,
    });
    stroke.rendering.as_mut().unwrap().style.color_argb = Some(0x200060ff);
    let native = native_frame_png!("two-alpha20");
    let candidate = crate::render_document_svg(&doc, &options()).remove(0).svg;
    let fallback = crate::render_document_svg(&doc, &RenderOptions::default())
        .remove(0)
        .svg;
    let [actual, generic] = native_errors([&candidate, &fallback], native, 1.);
    assert!(
        actual < 4_000 && actual < generic,
        "vector {actual}, fallback {generic}"
    );
}

#[test]
fn zero_alpha_retains_native_caps_in_svg_and_pdf() {
    let mut doc = document(&STRAIGHT, 2, 1);
    let crate::PageObjectContent::Stroke(stroke) = &mut doc.pages[0].objects[0].content else {
        panic!("stroke");
    };
    stroke.rendering.as_mut().unwrap().style.color_argb = Some(0x00ffcb30);
    let candidate = crate::render_document_svg(&doc, &options()).remove(0).svg;
    let fallback = crate::render_document_svg(&doc, &RenderOptions::default())
        .remove(0)
        .svg;
    let native = native_frame_png!("alpha00");
    let [actual, generic] = native_errors([&candidate, &fallback], native, 1.);
    assert!(
        actual < 500 && actual < generic,
        "vector {actual}, fallback {generic}"
    );
    assert_eq!(candidate.matches("<linearGradient").count(), 2);
    let pdf = crate::render_document_pdf(&doc, &options(), &crate::PdfOptions::default()).unwrap();
    let pdf = lopdf::Document::load_mem(&pdf).unwrap();
    assert!(marker_form_contents(&pdf).next().is_some());
}

#[test]
fn size_three_crisp_edges_improve_curved_native_host_frames() {
    let mut doc = document(&STRAIGHT, 2, 1);
    let crate::PageObjectContent::Stroke(stroke) = &mut doc.pages[0].objects[0].content else {
        panic!("stroke")
    };
    stroke.points = [(10.5, 20.5), (18.5, 20.5), (26.5, 27.5), (35.5, 20.5)]
        .into_iter()
        .map(|(x, y)| Point { x, y })
        .collect();
    stroke.pen_width = 3.;
    stroke.rendering.as_mut().unwrap().style.pen_size = Some(3.);
    let svg = crate::render_document_svg(&doc, &options()).remove(0).svg;
    let plain = svg.replace(" shape-rendering=\"crispEdges\"", "");
    for (scale, native) in [
        (1., native_frame_png!("size3-curve-phase-v2")),
        (2., native_frame_png!("size3-curve-scale2-v2")),
    ] {
        let [crisp, regular] = native_errors([&svg, &plain], native, scale);
        assert!(
            crisp < regular,
            "scale {scale}: crisp {crisp}, regular {regular}"
        );
    }
}

#[test]
fn size_three_crisp_edges_improve_half_pixel_native_host_frame() {
    let mut doc = document(&STRAIGHT, 2, 1);
    let crate::PageObjectContent::Stroke(stroke) = &mut doc.pages[0].objects[0].content else {
        panic!("stroke")
    };
    stroke.points = [(10.5, 20.5), (18.5, 20.5), (26.5, 20.5), (35.5, 20.5)]
        .into_iter()
        .map(|(x, y)| Point { x, y })
        .collect();
    stroke.pen_width = 3.;
    stroke.rendering.as_mut().unwrap().style.pen_size = Some(3.);
    let svg = crate::render_document_svg(&doc, &options()).remove(0).svg;
    let plain = svg.replace(" shape-rendering=\"crispEdges\"", "");
    let native = native_frame_png!("size3-half-phase");
    let [crisp, regular] = native_errors([&svg, &plain], native, 1.);
    assert!(crisp < regular);
}
