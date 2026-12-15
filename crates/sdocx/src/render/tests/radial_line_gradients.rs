#[cfg(feature = "pdf")]
use super::line_gradients::assert_vector_pdf;
use super::line_gradients::{
    assert_svg_cache_step, assert_svg_gradient, line_document, line_endpoints, line_gradient_source,
};
use crate::render::{self, RenderOptions, RenderedPage, render_document_svg};
use crate::{GradientStopSource, NativeLine, PaintFloat32};

fn radial_line(
    rotation: Option<f64>,
    property_flags: u8,
    position: [f32; 2],
    stops: &[(u32, u32)],
) -> NativeLine {
    let mut line = render::gradient::tests::hf02_line_with_gradient();
    line.metadata.rotation_degrees = rotation;
    let source = line_gradient_source(&mut line);
    source.gradient_type = 1;
    source.property_flags = property_flags;
    source.position = position.map(|value| PaintFloat32::from_bits(value.to_bits()));
    source.stops = stops
        .iter()
        .map(|&(argb, position)| GradientStopSource {
            argb,
            position: PaintFloat32::from_bits(position),
        })
        .collect();
    line
}

const UNROTATED_GEOMETRY: [u32; 3] = [0x4300_deab, 0x4406_6f1a, 0x4339_b42b];

fn radial_geometry_bits(gradient: roxmltree::Node<'_, '_>) -> [u32; 3] {
    ["cx", "cy", "r"].map(|name| {
        gradient
            .attribute(name)
            .unwrap()
            .parse::<f32>()
            .unwrap()
            .to_bits()
    })
}

#[test]
fn public_sdk_radial_line_gradient_rotation_pair_matches_native_factory_centers() {
    // Native V4 pair receipt SHA-256:
    // 5fef3cbe04ec9f9d6576aeaa6225719bc55f21909680b9c9b3cbac6ef3f77247
    // Native RGB changed in 54 pixels with identical alpha across the 640x640 frames.
    let [(control, control_endpoints), (rotated, rotated_endpoints)] = [
        (None, UNROTATED_GEOMETRY),
        (Some(30.0), [0x42e7_bff5, 0x4401_6151, 0x4339_b42b]),
    ]
    .map(|(rotation, expected)| {
        let line = radial_line(
            rotation,
            1,
            [0.25, 0.75],
            &[(0xffff_0000, 0x3f00_0000), (0xff00_00ff, 0x3f40_0000)],
        );
        let doc = line_document(line);
        let rendered = render_document_svg(&doc, &RenderOptions::default()).remove(0);
        let case = format!("radial rotation {rotation:?}");
        assert!(rendered.paint_diagnostics.is_empty(), "{case}");
        let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
        let radial = assert_svg_gradient(&xml, "radialGradient", &case);
        assert_eq!(radial_geometry_bits(radial), expected, "{case}");
        assert_svg_cache_step(radial, 128, 0xffff_0000, 0xff00_00ff, &case);
        let endpoints = line_endpoints(&xml);
        #[cfg(feature = "pdf")]
        assert_vector_pdf(&doc, Some(3), &case);
        (rendered, endpoints)
    });
    assert_eq!(control_endpoints, rotated_endpoints);

    // The SDK raster comparison checks that this geometry change is visible.
    let rasterize = |page: &RenderedPage| {
        let tree = resvg::usvg::Tree::from_str(&page.svg, &Default::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(page.width, page.height).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        pixmap
    };
    let control = rasterize(&control);
    let rotated = rasterize(&rotated);
    assert_eq!(control.data().len(), 640 * 640 * 4);
    assert_eq!(rotated.data().len(), control.data().len());
    assert!(
        control
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(rotated.data().as_chunks::<4>().0)
            .any(|(before, after)| before[..3] != after[..3]),
        "rotation changes visible radial RGB"
    );
}

#[test]
fn public_radial_line_step_keeps_partial_zero_and_nonprimary_stops_vector_only() {
    for (case, low_argb, high_argb) in [
        ("V35 half-red opaque-blue", 0x80ff_0000, 0xff00_00ff),
        ("V36 half-red quarter-blue", 0x80ff_0000, 0x4000_00ff),
        ("V37 hidden red", 0x00ff_0000, 0x4000_00ff),
        ("V38 nonprimary low stop", 0x8059_21cd, 0x4000_00ff),
    ] {
        let line = radial_line(
            None,
            0,
            [0.25, 0.75],
            &[(low_argb, 0x3f00_c49c), (high_argb, 0x3f40_4189)],
        );
        let doc = line_document(line);
        let rendered = render_document_svg(&doc, &RenderOptions::default()).remove(0);
        assert!(rendered.paint_diagnostics.is_empty(), "{case}");
        let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
        let gradient = assert_svg_gradient(&xml, "radialGradient", case);
        assert_eq!(radial_geometry_bits(gradient), UNROTATED_GEOMETRY, "{case}");
        assert_svg_cache_step(gradient, 128, low_argb, high_argb, case);
        #[cfg(feature = "pdf")]
        assert_vector_pdf(&doc, Some(3), case);
    }
}

#[test]
fn public_sdk_radial_nstop_pairs_match_endpoint_projection() {
    // Native N3 V2 and opaque N3 cache receipts, respectively:
    // c626bbe0b9278995052755cb9b11184872bb4190a5055073c1c69995ac123fef
    // 452d75a5ec41fbdf85ffcda990b707c9c8e52c17e728106fe81bb92430c10c4f
    // N3, N4 and N10 leave the cache and frame unchanged after changing interior ARGB.
    // N11 leaves them unchanged after changing the unconsumed stop at sorted index 10.
    let n3 = [
        (0x0000_ffff, 0x3e4c_cccd),
        (0xff00_ff00, 0x3f19_999a),
        (0xff00_0000, 0x3f66_6666),
    ];
    let mut n3_variant = n3;
    n3_variant[1].0 = 0xffff_00ff;
    let n3_opaque = [
        (0xffff_0000, 0x3e4c_cccd),
        (0xff00_ff00, 0x3f19_999a),
        (0xff00_00ff, 0x3f66_6666),
    ];
    let mut n3_opaque_variant = n3_opaque;
    n3_opaque_variant[1].0 = 0x80ff_00ff;
    let n4 = [
        (0xffff_0000, 0x3dcc_cccd),
        (0xff00_ff00, 0x3e99_999a),
        (0xffff_ff00, 0x3f33_3333),
        (0xff00_00ff, 0x3f66_6666),
    ];
    let mut n4_variant = n4;
    n4_variant[1].0 = 0x80ff_00ff;
    let n10 = [
        (0xffff_0000, 0x3dcc_cccd),
        (0xff00_ff00, 0x3e38_51ec),
        (0xffff_ff00, 0x3e8a_3d71),
        (0xffff_8000, 0x3eb8_51ec),
        (0xffff_ffff, 0x3ee6_6666),
        (0xff00_ffff, 0x3f0a_3d71),
        (0xffff_00ff, 0x3f21_47ae),
        (0xff80_8080, 0x3f38_51ec),
        (0xff00_8080, 0x3f4f_5c29),
        (0xff00_00ff, 0x3f66_6666),
    ];
    let mut n10_variant = n10;
    n10_variant[5].0 = 0x80ff_00ff;
    let n11 = render::gradient::tests::RADIAL_N11_STOP_WORDS;
    let mut n11_variant = n11;
    n11_variant[0].0 = 0xff00_ff00;

    let cases = [
        (
            "N3 transparent",
            &[n3.as_slice(), n3_variant.as_slice()][..],
            51,
            0x0000_ffff,
            0xff00_0000,
        ),
        (
            "N3 opaque",
            &[n3_opaque.as_slice(), n3_opaque_variant.as_slice()][..],
            51,
            0xffff_0000,
            0xff00_00ff,
        ),
        (
            "N4 and N10",
            &[
                n4.as_slice(),
                n4_variant.as_slice(),
                n10.as_slice(),
                n10_variant.as_slice(),
            ][..],
            25,
            0xffff_0000,
            0xff00_00ff,
        ),
        (
            "N11 and its consumed prefix",
            &[n11.as_slice(), n11_variant.as_slice(), &n11[1..]][..],
            46,
            0xff00_ff00,
            0xff00_00ff,
        ),
    ];
    let make_document =
        |stops: &[(u32, u32)]| line_document(radial_line(None, 0, [0.5, 0.5], stops));
    for (case, inputs, bucket, low_argb, high_argb) in cases {
        let (control, variants) = inputs.split_first().unwrap();
        let doc = make_document(control);
        let rendered = render_document_svg(&doc, &RenderOptions::default()).remove(0);
        assert!(rendered.paint_diagnostics.is_empty(), "{case}");
        let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
        let gradient = assert_svg_gradient(&xml, "radialGradient", case);
        assert_svg_cache_step(gradient, bucket, low_argb, high_argb, case);

        for (variant, stops) in variants.iter().enumerate() {
            let output =
                render_document_svg(&make_document(stops), &RenderOptions::default()).remove(0);
            assert!(
                output.paint_diagnostics.is_empty(),
                "{case}, variant {variant}"
            );
            assert_eq!(output.svg, rendered.svg, "{case}, variant {variant}");
        }

        #[cfg(feature = "pdf")]
        assert_vector_pdf(&doc, Some(3), case);
    }
}

#[test]
fn public_radial_line_cache_bucket_zero_projects_low_stop_as_constant_vector_paint() {
    // V41/V42 captures retain the full 256x4 cache and matching GL_RGBA upload.
    // Capture pins are recorded in the type-8 radial cache section of shape-fill-findings.md.
    for (case, low_argb, high_argb) in [
        ("V41 opaque control", 0xffff_0000, 0xff00_00ff),
        (
            "V42 partial-alpha nonprimary control",
            0x8059_21cd,
            0x4000_00ff,
        ),
        (
            "transparent low-stop serialization",
            0x00ab_cdef,
            0x4000_00ff,
        ),
    ] {
        let line = radial_line(
            None,
            0,
            [0.5, 0.5],
            &[(low_argb, 0x3b44_9ba6), (high_argb, 0x3f40_4189)],
        );
        let original_source = line.style.paint_source.clone();
        let doc = line_document(line);
        let rendered = render_document_svg(&doc, &RenderOptions::default()).remove(0);
        assert!(rendered.paint_diagnostics.is_empty(), "{case}");
        let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
        let gradient = assert_svg_gradient(&xml, "radialGradient", case);
        assert_svg_cache_step(gradient, 0, low_argb, high_argb, case);

        let crate::PageElement::Line(rendered_line) = doc.pages[0].elements().next().unwrap()
        else {
            unreachable!("test document retains its line source")
        };
        assert_eq!(rendered_line.style.paint_source, original_source);

        #[cfg(feature = "pdf")]
        assert_vector_pdf(&doc, None, case);
    }
}
