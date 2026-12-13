use crate::render;
#[cfg(feature = "pdf")]
use crate::render::RenderOptions;
use crate::render::tests::render_objects;
#[cfg(feature = "pdf")]
use crate::render::tests::{document, page_with_uncolored_stroke, pdf_object_dictionary};
use crate::{
    BoundingBox, Color, PageElement, Point, Stroke, StrokeProperties, StrokeRendering, StrokeStyle,
};

fn calligraphy_stroke(rows: &[(f32, f32, f32, i64, f32, f32)], size: f32) -> Stroke {
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some(
                "com.samsung.android.sdk.pen.pen.preload.MontblancCalligraphyPen".into(),
            ),
            advanced_settings: None,
            tool_type_raw: 2,
            properties: StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: true,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: true,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: StrokeStyle {
                color_argb: Some(0x8011_2233),
                pen_size: Some(size),
                stroke_type_raw: Some(0),
                color_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: rows
            .iter()
            .map(|&(x, y, ..)| Point {
                x: x.into(),
                y: y.into(),
            })
            .collect(),
        pressures: rows.iter().map(|r| f64::from(r.2)).collect(),
        timestamps: rows.iter().map(|r| r.3).collect(),
        tilts: rows.iter().map(|r| f64::from(r.4)).collect(),
        orientations: rows.iter().map(|r| f64::from(r.5)).collect(),
        color: Some(Color {
            r: 0x11,
            g: 0x22,
            b: 0x33,
        }),
        pen_width: size,
    }
}

fn paired_strokes() -> [Stroke; 2] {
    [
        calligraphy_stroke(
            &[
                (0.0, 0.0, 0.3, 100, 0.1, 0.0),
                (4.0, 1.0, 0.6, 115, 0.2, 0.35),
                (9.0, 5.0, 0.8, 130, 0.3, 0.7),
            ],
            6.0,
        ),
        calligraphy_stroke(
            &[
                (30.0, 2.0, 0.75, 200, 0.05, 0.9),
                (31.25, 2.5, 0.4, 215, 0.25, 1.1),
            ],
            4.25,
        ),
    ]
}

fn path_data(svg: &str) -> Vec<String> {
    roxmltree::Document::parse(svg)
        .unwrap()
        .descendants()
        .filter(|node| node.has_tag_name("path"))
        .filter_map(|node| node.attribute("d").map(str::to_owned))
        .collect()
}

fn gradient_path_data(svg: &str) -> Vec<String> {
    roxmltree::Document::parse(svg)
        .unwrap()
        .descendants()
        .filter(|node| node.has_tag_name("path"))
        .filter(|node| {
            node.attribute("fill")
                .is_some_and(|fill| fill.starts_with("url(#"))
        })
        .filter_map(|node| node.attribute("d").map(str::to_owned))
        .collect()
}

fn expected_calligraphy_paths(strokes: &[Stroke], reset_each: bool) -> Vec<String> {
    let mut scene = render::Scene::new(render::Svg::new().width(100).height(100));
    let mut session = crate::ink::calligraphy::CalligraphySession::new();
    for stroke in strokes {
        if reset_each {
            session.reset();
        }
        if let crate::ink::calligraphy::CalligraphyAdmission::Mesh(mesh) =
            crate::ink::calligraphy::prepare_model_stroke(&mut session, stroke)
        {
            super::render_model(&mut scene, &mesh, None).unwrap();
        }
    }
    path_data(&scene.finish())
}

#[test]
fn rejected_mesh_leaves_its_replay_index_for_the_fallback() {
    use crate::ink::calligraphy::{CalligraphyAdmission, CalligraphySession, prepare_model_stroke};
    use crate::render::vector::{Scene, Svg};
    let mut session = CalligraphySession::new();
    let [stroke, _] = paired_strokes();
    let CalligraphyAdmission::Mesh(mut mesh) = prepare_model_stroke(&mut session, &stroke) else {
        panic!("expected a Calligraphy mesh");
    };
    mesh.terminal_end[0] += 1;
    let mut scene = Scene::new(Svg::new().width(64).height(64));
    let result = super::render_model(&mut scene, &mesh, Some(7));
    assert_eq!(result, Err(super::AdapterError::InvalidSampleBoundaries));
    let paint = crate::prepare_stroke(&stroke, false);
    super::super::render_page_stroke_paint(&mut scene, &paint, Some(7), None);
    let svg = scene.finish();
    let tree = roxmltree::Document::parse(&svg).unwrap();
    let groups: Vec<_> = tree
        .descendants()
        .filter(|node| node.has_attribute("data-replay-stroke"))
        .collect();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].attribute("data-replay-stroke"), Some("7"));
    assert!(groups[0].has_children());
}

#[test]
fn public_svg_render_uses_chained_calligraphy_sessions_and_root_boundaries() {
    let strokes = paired_strokes();
    let chained = render_objects(strokes.iter().cloned().map(Into::into).collect(), false);
    assert_eq!(
        path_data(&chained),
        expected_calligraphy_paths(&strokes, false)
    );
    assert!(chained.contains("#112233"));

    let mut promoted_calligraphy = strokes[0].clone();
    for point in &mut promoted_calligraphy.points {
        point.x += 37.0;
    }
    let promoted_descendant = crate::PageObject {
        render_layer: crate::ObjectRenderLayer::Base,
        source_offset: None,
        content: crate::PageObjectContent::Descendant(Box::new(crate::PageObjectContent::Stroke(
            promoted_calligraphy,
        ))),
    };
    let with_promoted_child = render_objects(
        vec![
            strokes[0].clone().into(),
            promoted_descendant,
            strokes[1].clone().into(),
        ],
        false,
    );
    assert_eq!(
        gradient_path_data(&with_promoted_child),
        gradient_path_data(&chained),
        "a promoted non-container child is drawn generically and leaves the native session untouched"
    );

    let separated = render_objects(
        vec![
            strokes[0].clone().into(),
            PageElement::Image {
                bbox: BoundingBox::default(),
                media_index: usize::MAX,
            }
            .into(),
            strokes[1].clone().into(),
        ],
        false,
    );
    assert_eq!(
        path_data(&separated),
        expected_calligraphy_paths(&strokes, true),
        "a root image boundary starts a fresh Standard bitmap Drawing"
    );
}

#[cfg(feature = "pdf")]
#[test]
fn public_calligraphy_pdf_keeps_mesh_vector_only() {
    let strokes = paired_strokes();
    let document = document({
        let mut page = page_with_uncolored_stroke();
        page.objects = strokes.into_iter().map(Into::into).collect();
        page
    });
    let bytes = crate::render_document_pdf(
        &document,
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
    assert_eq!(
        images, 0,
        "Calligraphy export must stay in vector paths/shadings"
    );
    assert!(pdf.objects.values().any(|object| {
        object
            .as_dict()
            .ok()
            .and_then(|dict| dict.get(b"Shading").ok())
            .is_some()
    }));
}

#[test]
fn unknown_calligraphy_input_poisons_until_a_root_boundary_resets_the_session() {
    let [first, second] = paired_strokes();
    let mut unsupported = first.clone();
    unsupported.rendering.as_mut().unwrap().style.pen_size = Some(f32::NAN);

    let first_only = render_objects(vec![first.clone().into()], false);
    let poisoned = render_objects(
        vec![
            first.clone().into(),
            unsupported.clone().into(),
            second.clone().into(),
        ],
        false,
    );
    assert_eq!(
        poisoned.matches("<linearGradient").count(),
        first_only.matches("<linearGradient").count(),
        "unsupported matching input prevents a later stroke from reusing stale native state"
    );

    let reset = render_objects(
        vec![
            first.clone().into(),
            unsupported.clone().into(),
            PageElement::Image {
                bbox: BoundingBox::default(),
                media_index: usize::MAX,
            }
            .into(),
            second.clone().into(),
        ],
        false,
    );
    let mut expected_fresh_paths = path_data(&render_objects(vec![first.clone().into()], false));
    expected_fresh_paths.extend(path_data(&render_objects(vec![unsupported.into()], false)));
    expected_fresh_paths.extend(path_data(&render_objects(
        vec![second.clone().into()],
        false,
    )));
    assert_eq!(
        path_data(&reset),
        expected_fresh_paths,
        "the generic unsupported stroke remains visible, then a native type-3 boundary restores fresh Calligraphy geometry"
    );
}

#[test]
fn replay_part_indices_follow_source_samples_and_terminal_sample() {
    let stroke = calligraphy_stroke(
        &[
            (0.0, 0.0, 0.3, 100, 0.1, 0.05),
            (4.0, 2.0, 0.4, 120, 0.2, 0.2),
            (9.0, 1.0, 0.55, 140, 0.3, 0.4),
            (15.0, 5.0, 0.7, 160, 0.4, 0.6),
            (22.0, 4.0, 0.85, 180, 0.5, 0.8),
            (30.0, 9.0, 1.0, 200, 0.6, 1.0),
        ],
        6.0,
    );
    let rendered = render_objects(vec![stroke.into()], true);
    let xml = roxmltree::Document::parse(&rendered).unwrap();
    let parts = xml
        .descendants()
        .filter(|node| node.has_tag_name("path"))
        .map(|node| {
            node.attribute("data-replay-part")
                .unwrap()
                .parse::<usize>()
                .unwrap()
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        parts,
        [4, 6].into_iter().collect(),
        "every emitted native range must carry its exact source sample boundary"
    );
    assert!(xml.descendants().any(|node| {
        node.has_tag_name("g") && node.attribute("data-replay-stroke") == Some("0")
    }));
}

#[test]
fn saved_stroke_geometry_matches_the_three_native_vertex_buffers() {
    use sha2::{Digest, Sha256};
    let stroke = calligraphy_stroke(
        &[
            (0.0, 0.0, 0.5, 0, 0.0, 0.1),
            (4.5, 1.5, 0.5, 1, 0.0, 0.35),
            (9.0, 4.0, 0.5, 2, 0.0, 0.7),
        ],
        6.0,
    );
    let mut session = crate::ink::calligraphy::CalligraphySession::new();
    let crate::ink::calligraphy::CalligraphyAdmission::Mesh(mesh) =
        crate::ink::calligraphy::prepare_model_stroke(&mut session, &stroke)
    else {
        panic!("three-sample calligraphy stroke must produce a mesh")
    };
    for (vertices, expected) in [
        (
            &mesh.buffers.core,
            "34b52c1cfe06cd5ceb238224bb24ae7ff05ab8c82f2f3d52a87934988b0cfa13",
        ),
        (
            &mesh.buffers.fringe_a,
            "e7ea0effd92c3762be32e4697408ba57a0cf26404a7a8f1e379d4eef61a677d7",
        ),
        (
            &mesh.buffers.fringe_b,
            "887ed96ad5ba4addfb7be24ce173e2f22a06bfc0dfd28116bc80d31914968346",
        ),
    ] {
        let mut digest = Sha256::new();
        for vertex in vertices {
            for value in vertex.position.into_iter().chain(vertex.coverage) {
                digest.update(value.to_le_bytes());
            }
        }
        assert_eq!(format!("{:x}", digest.finalize()), expected);
    }
}
