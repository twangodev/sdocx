use super::{
    effective_oblique_version, oblique_native_size, prepare_oblique_mesh, triangle_stream_digest,
};
use crate::Stroke;
use crate::ink::tests::oblique_stroke;
use crate::ink::{
    CoverageMesh, InkRenderContext, InkSupport, prepare_stroke, prepare_stroke_for_context,
};

#[test]
fn oblique_canonical_admission_checks_supported_settings_and_context() {
    let input = oblique_stroke();
    let context_free = prepare_stroke(&input, false);
    assert!(context_free.coverage_mesh.is_none());
    assert_eq!(context_free.support, InkSupport::Approximate);
    let ink = prepare_stroke_for_context(&input, false, InkRenderContext::CanonicalPage);
    assert_eq!(ink.profile, Some("ObliquePen"));
    assert!(std::ptr::eq(ink.points.as_ptr(), input.points.as_ptr()));
    assert_eq!(ink.opacity, 128.0 / 255.0);
    assert_eq!(ink.color, "#336699");
    let mesh = ink.coverage_mesh.as_ref().expect("native Oblique mesh");
    assert_eq!(ink.bounds, mesh.bounds);
    assert!(!mesh.triangles.is_empty());
    assert_eq!(mesh.terminal_end, mesh.triangles.len());
    assert!(ink.dot_radii.is_none());
    let same_tool_context = prepare_oblique_mesh(&input.points, 5.0, false, 0, 0.0, [1.0, 1.0])
        .expect("normalized tool context");
    assert_eq!(mesh, &same_tool_context);
    let mut fixed_width = input.clone();
    let style = &mut fixed_width.rendering.as_mut().unwrap().style;
    style.fixed_width = Some(24.0);
    fixed_width
        .rendering
        .as_mut()
        .unwrap()
        .properties
        .fixed_width = true;
    fixed_width.pressures = vec![0.25, 0.8];
    let rejected = prepare_stroke_for_context(&fixed_width, false, InkRenderContext::CanonicalPage);
    let fallback = prepare_stroke(&fixed_width, false);
    assert!(rejected.coverage_mesh.is_none());
    assert_eq!(rejected.support, InkSupport::Approximate);
    assert!(std::ptr::eq(
        rejected.points.as_ptr(),
        fixed_width.points.as_ptr()
    ));
    assert_eq!(rejected.bounds, fallback.bounds);
    assert!(rejected.segment_widths.is_some());
    assert_eq!(rejected.segment_widths, fallback.segment_widths);
    assert_eq!(rejected.color, fallback.color);
    assert_eq!(rejected.opacity, fallback.opacity);
    assert_eq!(
        ink.coverage_mesh,
        prepare_oblique_mesh(&input.points, 5.0, false, 0, 0.0, [1.0, 1.0])
    );
    let mut missing_size = input.clone();
    missing_size.rendering.as_mut().unwrap().style.pen_size = None;
    let missing_size_ink =
        prepare_stroke_for_context(&missing_size, false, InkRenderContext::CanonicalPage);
    assert_eq!(
        missing_size_ink.coverage_mesh,
        prepare_oblique_mesh(&missing_size.points, 0.4, false, 0, 0.0, [1.0, 1.0])
    );
    let mut missing_color = input.clone();
    missing_color.rendering.as_mut().unwrap().style.color_argb = None;
    let missing_color_ink =
        prepare_stroke_for_context(&missing_color, false, InkRenderContext::CanonicalPage);
    assert!(missing_color_ink.coverage_mesh.is_some());
    assert_eq!(missing_color_ink.color, "#000000");
    assert_eq!(missing_color_ink.opacity, 1.0);
    let mut absent_color_type = input.clone();
    absent_color_type
        .rendering
        .as_mut()
        .unwrap()
        .style
        .color_type_raw = None;
    assert!(
        prepare_stroke_for_context(&absent_color_type, false, InkRenderContext::CanonicalPage,)
            .coverage_mesh
            .is_some()
    );
    let mut negative_size = input.clone();
    negative_size.rendering.as_mut().unwrap().style.pen_size = Some(-0.1);
    assert!(
        prepare_stroke_for_context(&negative_size, false, InkRenderContext::CanonicalPage,)
            .coverage_mesh
            .is_none()
    );
    let mut nonstandard_color_type = input.clone();
    nonstandard_color_type
        .rendering
        .as_mut()
        .unwrap()
        .style
        .color_type_raw = Some(1);
    assert!(
        prepare_stroke_for_context(
            &nonstandard_color_type,
            false,
            InkRenderContext::CanonicalPage,
        )
        .coverage_mesh
        .is_none()
    );
    let mut absent_stroke_type = input.clone();
    absent_stroke_type
        .rendering
        .as_mut()
        .unwrap()
        .style
        .stroke_type_raw = None;
    assert!(
        prepare_stroke_for_context(&absent_stroke_type, false, InkRenderContext::CanonicalPage,)
            .coverage_mesh
            .is_some()
    );
    let mut high_size = input.clone();
    high_size.rendering.as_mut().unwrap().style.pen_size = Some(1_000.0);
    assert_eq!(
        prepare_stroke_for_context(&high_size, false, InkRenderContext::CanonicalPage,)
            .coverage_mesh,
        prepare_oblique_mesh(&high_size.points, 800.0, false, 0, 0.0, [1.0, 1.0])
    );

    let mut other_version = input.clone();
    other_version.rendering.as_mut().unwrap().advanced_settings = Some("3;".into());
    assert!(
        prepare_stroke_for_context(&other_version, false, InkRenderContext::CanonicalPage,)
            .coverage_mesh
            .is_none()
    );
    let mut missing_version = input.clone();
    missing_version
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = None;
    assert!(
        prepare_stroke_for_context(&missing_version, false, InkRenderContext::CanonicalPage,)
            .coverage_mesh
            .is_none()
    );
    let mut empty_version = input.clone();
    empty_version.rendering.as_mut().unwrap().advanced_settings = Some(String::new());
    assert!(
        prepare_stroke_for_context(&empty_version, false, InkRenderContext::CanonicalPage,)
            .coverage_mesh
            .is_some()
    );
    let mut clamped_version = input.clone();
    clamped_version
        .rendering
        .as_mut()
        .unwrap()
        .advanced_settings = Some("9;".into());
    assert!(
        prepare_stroke_for_context(&clamped_version, false, InkRenderContext::CanonicalPage,)
            .coverage_mesh
            .is_some()
    );
    let mut other_route = input.clone();
    other_route
        .rendering
        .as_mut()
        .unwrap()
        .style
        .stroke_type_raw = Some(1);
    assert!(
        prepare_stroke_for_context(&other_route, false, InkRenderContext::CanonicalPage,)
            .coverage_mesh
            .is_none()
    );
    let mut unassigned_gl_canvas = other_route.clone();
    unassigned_gl_canvas
        .rendering
        .as_mut()
        .unwrap()
        .style
        .stroke_type_raw = Some(2);
    assert!(
        prepare_stroke_for_context(
            &unassigned_gl_canvas,
            false,
            InkRenderContext::CanonicalPage,
        )
        .coverage_mesh
        .is_none()
    );
    let mut getter_normalized_type = other_route;
    getter_normalized_type
        .rendering
        .as_mut()
        .unwrap()
        .style
        .stroke_type_raw = Some(3);
    assert!(
        prepare_stroke_for_context(
            &getter_normalized_type,
            false,
            InkRenderContext::CanonicalPage,
        )
        .coverage_mesh
        .is_some()
    );

    let mut v1_tool = input.clone();
    {
        let rendering = v1_tool.rendering.as_mut().unwrap();
        rendering.advanced_settings = None;
        rendering.tool_type_raw = 1;
    }
    assert!(
        prepare_stroke_for_context(&v1_tool, false, InkRenderContext::CanonicalPage,)
            .coverage_mesh
            .is_some(),
        "V1 tool 1 uses the captured 50-unit short-path threshold"
    );
    {
        let rendering = v1_tool.rendering.as_mut().unwrap();
        rendering.tool_type_raw = 2;
        rendering.properties.compressed = false;
    }
    v1_tool.points = vec![
        crate::Point { x: 0.0, y: 0.0 },
        crate::Point { x: 0.5, y: 0.0 },
    ];
    assert!(
        prepare_stroke_for_context(&v1_tool, false, InkRenderContext::CanonicalPage,)
            .coverage_mesh
            .is_some(),
        "short V1 no-curve transitions have captured native support"
    );

    for effect in 0..6 {
        let mut unsupported_effect = input.clone();
        let properties = &mut unsupported_effect.rendering.as_mut().unwrap().properties;
        match effect {
            0 => properties.eraser = true,
            1 => properties.alpha_lock = true,
            2 => properties.fixed_opacity = true,
            3 => properties.rainbow_effect = true,
            4 => properties.straighten = true,
            _ => properties.reveal_mode = true,
        }
        assert!(
            prepare_stroke_for_context(
                &unsupported_effect,
                false,
                InkRenderContext::CanonicalPage,
            )
            .coverage_mesh
            .is_none()
        );
    }
}

fn captured_oblique_stroke(
    points: &[(f64, f64)],
    size: f32,
    tool: u16,
    curved: bool,
    setting: Option<&str>,
) -> Stroke {
    let mut input = oblique_stroke();
    input.points = points.iter().map(|&(x, y)| crate::Point { x, y }).collect();
    input.pen_width = size;
    let style = input.rendering.as_mut().unwrap();
    style.advanced_settings = setting.map(str::to_owned);
    style.tool_type_raw = tool;
    style.properties.compressed = curved;
    style.style.pen_size = Some(size);
    input
}

fn canonical_mesh(input: &Stroke) -> CoverageMesh {
    assert!(prepare_stroke(input, false).coverage_mesh.is_none());
    let mesh = prepare_stroke_for_context(input, false, InkRenderContext::CanonicalPage)
        .coverage_mesh
        .unwrap();
    assert_eq!(mesh.sample_ends.len(), input.points.len() - 1);
    assert_eq!(mesh.terminal_end, mesh.triangles.len());
    mesh
}

#[test]
fn v4_curves_skip_tiny_moves_before_alternating_short_moves() {
    let points = [
        (10., 12.),
        (10.75, 12.75),
        (11., 12.),
        (11.5, 12.5),
        (11.5, 13.),
        (13., 13.),
        (14., 13.),
        (19., 10.),
        (19.25, 10.5),
    ];
    let mut stroke = captured_oblique_stroke(&points, 5., 2, true, Some("4;"));
    stroke.rendering.as_mut().unwrap().style.initial_tolerance = Some(1.);
    let mesh = canonical_mesh(&stroke);
    assert_eq!(mesh.sample_ends, [0, 0, 0, 0, 0, 128, 256, 256]);
    assert_eq!(mesh.terminal_start..mesh.terminal_end, 256..392);
    assert_eq!(
        triangle_stream_digest(&mesh),
        "35ffc1eefa2bb9c7f417a1a5ce016f6c0682868962e892a63228d249b88ccc25"
    );
}

#[test]
fn v4_straight_lines_ignore_the_curve_tolerance() {
    let mut stroke = captured_oblique_stroke(
        &[(10., 12.), (10.75, 12.75), (18., 12.)],
        5.,
        2,
        false,
        Some("4;"),
    );
    stroke.rendering.as_mut().unwrap().style.initial_tolerance = None;
    let straight = canonical_mesh(&stroke);
    for tolerance in [1., -1.] {
        stroke.rendering.as_mut().unwrap().style.initial_tolerance = Some(tolerance);
        assert_eq!(canonical_mesh(&stroke), straight);
    }
}

#[test]
fn v4_rejects_a_nib_whose_edges_collapse_at_page_precision() {
    let points = [67_108_864., 67_108_880.].map(|x| crate::Point { x, y: 67_108_864. });
    assert!(prepare_oblique_mesh(&points, 4., false, 2, 0., [1.; 2]).is_none());
}

#[test]
fn v4_keeps_the_native_fringe_when_moving_along_the_nib_in_both_directions() {
    let stroke = captured_oblique_stroke(
        &[(10., 10.), (16., 4.), (10., 10.)],
        5.,
        2,
        true,
        Some("4;"),
    );
    assert_eq!(
        triangle_stream_digest(&canonical_mesh(&stroke)),
        "3df595eb9d9984546498f137f481e2b0a96f7edb90acdb9e24ebd3ea57d52f21"
    );
}

#[test]
fn canonical_v1_adapter_matches_selected_native_full_vector() {
    let input = captured_oblique_stroke(&[(10., 20.), (18., 25.), (26., 20.)], 4., 0, true, None);
    assert_eq!(
        triangle_stream_digest(&canonical_mesh(&input)),
        "9af81e056827a1f50b1a231b1785b7e0b07c7e204e797edd92c59d055e41b676"
    );
}

#[test]
fn canonical_v1_tool_adapters_match_native_mesh_and_keep_gates() {
    for (stroke, expected) in [
        (
            captured_oblique_stroke(
                &[
                    (0., 0.),
                    (60., 0.),
                    (61., 0.),
                    (121., 0.),
                    (122., 0.),
                    (182., 0.),
                ],
                4.,
                1,
                true,
                None,
            ),
            "5444c0070bd5028c6594e4f7feacfaa087ed7b538e62ad4343601b522fc49dda",
        ),
        (
            captured_oblique_stroke(
                &[
                    (0., 0.),
                    (60., 0.),
                    (61., 0.),
                    (121., 0.),
                    (122., 0.),
                    (182., 0.),
                ],
                4.,
                3,
                true,
                None,
            ),
            "5444c0070bd5028c6594e4f7feacfaa087ed7b538e62ad4343601b522fc49dda",
        ),
        (
            captured_oblique_stroke(
                &[(10., 20.), (18., 25.), (26., 20.), (34., 25.)],
                4.,
                3,
                false,
                None,
            ),
            "a7546578f10db2a0fe37257292a30faa5f3fc82b40bad30596e822664750120e",
        ),
    ] {
        assert_eq!(triangle_stream_digest(&canonical_mesh(&stroke)), expected);
        let mut unsupported_tool = stroke.clone();
        unsupported_tool.rendering.as_mut().unwrap().tool_type_raw = 4;
        assert!(
            prepare_stroke_for_context(&unsupported_tool, false, InkRenderContext::CanonicalPage)
                .coverage_mesh
                .is_none()
        );
        for gate in 0..3 {
            let mut unsupported = stroke.clone();
            let rendering = unsupported.rendering.as_mut().unwrap();
            match gate {
                0 => rendering.properties.top_layer_pen = true,
                1 => {
                    rendering.properties.fixed_width = true;
                    rendering.style.fixed_width = rendering.style.pen_size;
                }
                _ => rendering.properties.eraser = true,
            }
            assert!(
                prepare_stroke_for_context(&unsupported, false, InkRenderContext::CanonicalPage)
                    .coverage_mesh
                    .is_none(),
                "unsupported drawing gate {gate}"
            );
        }
    }
}

#[test]
fn canonical_v1_duplicate_short_linear_input_matches_native_mesh() {
    let input = captured_oblique_stroke(
        &[
            (10., 20.),
            (10., 20.),
            (11.25, 21.25),
            (12.5, 22.5),
            (14., 22.5),
            (18., 22.5),
        ],
        4.,
        0,
        false,
        None,
    );
    let mesh = canonical_mesh(&input);
    assert_eq!(mesh.sample_ends, [8, 136, 264, 392, 520]);
    assert_eq!(mesh.terminal_start, 520);
    assert_eq!(
        triangle_stream_digest(&mesh),
        "d9ffa5bc3a952371cfb62c4fc5e4d3dbe1720dc89548a0c70e5e4a6ae1a7b490"
    );
}

#[test]
fn canonical_oblique_native_missing_style_defaults_match_full_vectors() {
    for setting in [None, Some("4;")] {
        for (size, color, expected_color, opacity) in [
            (None, None, "#000000", 1.),
            (Some(1.), None, "#000000", 1.),
            (None, Some(0x80402010), "#402010", 128. / 255.),
        ] {
            let mut input = captured_oblique_stroke(
                &[(0., 0.), (2., 0.)],
                size.unwrap_or(0.),
                0,
                true,
                setting,
            );
            let style = &mut input.rendering.as_mut().unwrap().style;
            style.pen_size = size;
            style.color_argb = color;
            style.color_type_raw = None;
            let prepared =
                prepare_stroke_for_context(&input, false, InkRenderContext::CanonicalPage);
            assert_eq!(prepared.color, expected_color);
            assert_eq!(prepared.opacity, opacity);
            assert_eq!(
                triangle_stream_digest(prepared.coverage_mesh.as_ref().unwrap()),
                "34f6f672da8b0642a05bb1561bce9dff6ea4596fb08b2f63399d2d6ae92fd16e"
            );
        }
    }
}

#[test]
fn canonical_context_adapter_matches_native_advanced4_vectors() {
    for (input, native_mesh) in [
        (
            captured_oblique_stroke(
                &[(10., 20.), (18., 25.), (26., 20.)],
                4.,
                0,
                true,
                Some("4;"),
            ),
            "104b086716ec2031e40e3d679d450b705a73fd369c71ef44d658b8d794c4da2d",
        ),
        (
            captured_oblique_stroke(&[(0., 0.), (5.001, 0.)], 1., 0, true, Some("4;")),
            "d02bf08872df342d6a4316d1ab5313a4cc5329e3380462d152d110d0652940e8",
        ),
        (
            captured_oblique_stroke(&[(0., 0.), (5., 0.)], 1., 0, true, Some("4;")),
            "81540ebe21de906efd1a1cbdc6ed0906481c3a55a054b33de0d4d7e3c3de9930",
        ),
        (
            captured_oblique_stroke(&[(0., 0.), (4.999, 0.)], 1., 0, true, Some("4;")),
            "8d292ab9b7e3092b242d3a3ed6c53173177498008dacbf038bc319969a7a0669",
        ),
        (
            captured_oblique_stroke(&[(0., 0.), (2., 0.)], 1., 0, true, Some("4;")),
            "34f6f672da8b0642a05bb1561bce9dff6ea4596fb08b2f63399d2d6ae92fd16e",
        ),
        (
            captured_oblique_stroke(&[(0., 0.), (20., 0.)], 1., 0, true, Some("4;")),
            "25df4fde4834d0912f4de4320c79600aa301aed936f01936a4f7ff10adb61dfc",
        ),
        (
            captured_oblique_stroke(&[(0., 0.), (0.5, 0.)], 1., 0, true, Some("4;")),
            "858c8597062227ef4b57a69bfcd6da9085b7e960ef03c0d4789061f7d30e113d",
        ),
        (
            captured_oblique_stroke(&[(10., 20.), (12., 20.)], 1., 0, true, Some("4;")),
            "f682da1238cfb67fdc81df55bed566d40987f1b851354dd42c6c76dcdc3ac91a",
        ),
        (
            captured_oblique_stroke(&[(10., 20.), (15., 20.)], 1., 0, true, Some("4;")),
            "aac1819d1432c85250b55d30de51ed3bbec8aa482c8ea9c457c60afa146ddc50",
        ),
    ] {
        assert_eq!(triangle_stream_digest(&canonical_mesh(&input)), native_mesh);
    }
}

#[test]
fn oblique_size_applies_native_set_size_clamp_before_conversion() {
    assert_eq!(oblique_native_size(0.1), Some(0.4_f32));
    assert_eq!(oblique_native_size(0.4), Some(0.4_f32));
    assert_eq!(oblique_native_size(1_000.0), Some(800.0_f32));
    assert_eq!(oblique_native_size(800.0), Some(800.0_f32));
    assert_eq!(oblique_native_size(-0.1), Some(0.4_f32));
    assert_eq!(oblique_native_size(f32::NAN), None);
    assert_eq!(oblique_native_size(f32::INFINITY), None);
}

#[test]
fn oblique_advanced_setting_matches_native_drawable_version_selection() {
    // Executed through Drawing with a synthetic ObjectStroke: absent,
    // empty, signed, malformed, and boundary-token cases all report the
    // selected GL drawable vtable before saved redraw.
    for (setting, expected) in [
        (None, 1),
        (Some(""), 4),
        (Some(";;;"), 4),
        (Some(";4;"), 4),
        (Some("0;"), 1),
        (Some("1;"), 1),
        (Some("2;"), 2),
        (Some("3;"), 3),
        (Some("4;"), 4),
        (Some("9;"), 4),
        (Some("-1;"), 4),
        (Some("-2;"), 1),
        (Some(" 4;"), 4),
        (Some("4 ;"), 4),
        (Some("+4;"), 4),
        (Some("   "), 1),
        (Some("oops"), 1),
        (Some("4;tail"), 4),
    ] {
        assert_eq!(
            effective_oblique_version(setting),
            Some(expected),
            "{setting:?}"
        );
    }
    assert_eq!(effective_oblique_version(Some("2147483648;")), None);
}
