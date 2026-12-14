#[cfg(feature = "pdf")]
use super::pdf_object_dictionary;
use super::{document, page_with_uncolored_stroke};
use crate::render::{self, RenderOptions, render_document_svg};

#[test]
fn public_sdk_radial_line_gradient_rotation_pair_matches_native_factory_centers() {
    // Native V4 pair receipt SHA-256:
    // 5fef3cbe04ec9f9d6576aeaa6225719bc55f21909680b9c9b3cbac6ef3f77247
    // Native geometry: centers [4300deab,44066f1a] ->
    // [42e7bff5,44016151], with the same radius 4339b42b.
    // Native RGB changed in 54 pixels while alpha stayed identical across
    // the full 640x640 frames. These paired metrics are not an SDK/native
    // pixel-parity measure; the SDK raster is retained separately below.
    let render_pair = |rotation| {
        let mut line = render::gradient::tests::hf02_line_with_gradient();
        line.metadata.rotation_degrees = rotation;
        let Some(crate::ShapePaintSource::Color(source)) = line.style.paint_source.as_mut() else {
            unreachable!("gradient fixture has a color paint source");
        };
        source.gradient_type = 1;
        source.property_flags = 1;
        source.position =
            [0.25_f32, 0.75].map(|value| crate::PaintFloat32::from_bits(value.to_bits()));
        source.stops = vec![
            crate::GradientStopSource {
                argb: 0xffff_0000,
                position: crate::PaintFloat32::from_bits(0x3f00_0000),
            },
            crate::GradientStopSource {
                argb: 0xff00_00ff,
                position: crate::PaintFloat32::from_bits(0x3f40_0000),
            },
        ];
        let mut page = page_with_uncolored_stroke();
        page.width = 640;
        page.height = 640;
        page.objects = vec![crate::PageElement::Line(line).into()];
        let document = document(page);
        let rendered = render_document_svg(&document, &RenderOptions::default()).remove(0);
        (rendered, document)
    };
    let (control, control_document) = render_pair(None);
    let (rotated, rotated_document) = render_pair(Some(30.0));
    #[cfg(not(feature = "pdf"))]
    let _ = (&control_document, &rotated_document);
    for page in [&control, &rotated] {
        assert!(page.paint_diagnostics.is_empty());
    }
    let control_xml = roxmltree::Document::parse(&control.svg).unwrap();
    let rotated_xml = roxmltree::Document::parse(&rotated.svg).unwrap();
    let radial_geometry = |xml: &roxmltree::Document<'_>| {
        let radial = xml
            .descendants()
            .find(|node| node.has_tag_name("radialGradient"))
            .expect("public export contains radial line paint");
        assert!(
            !xml.descendants().any(|node| node.has_tag_name("image")),
            "radial gradient remains vector-only in SVG"
        );
        ["cx", "cy", "r"].map(|name| {
            radial
                .attribute(name)
                .expect("radial gradient geometry attribute")
                .parse::<f32>()
                .unwrap()
                .to_bits()
        })
    };
    assert_eq!(
        radial_geometry(&control_xml),
        [0x4300_deab, 0x4406_6f1a, 0x4339_b42b]
    );
    assert_eq!(
        radial_geometry(&rotated_xml),
        [0x42e7_bff5, 0x4401_6151, 0x4339_b42b]
    );
    let body_line = |xml: &roxmltree::Document<'_>| {
        let node = xml
            .descendants()
            .find(|node| node.has_tag_name("line"))
            .expect("saved line body remains vector geometry");
        ["x1", "y1", "x2", "y2"].map(|name| node.attribute(name).unwrap().to_owned())
    };
    assert_eq!(body_line(&control_xml), body_line(&rotated_xml));
    for xml in [&control_xml, &rotated_xml] {
        let radial = xml
            .descendants()
            .find(|node| node.has_tag_name("radialGradient"))
            .unwrap();
        let stops = radial
            .children()
            .filter(|node| node.has_tag_name("stop"))
            .map(|stop| {
                (
                    stop.attribute("offset").unwrap(),
                    stop.attribute("stop-color").unwrap(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            stops,
            [
                ("0", "#0000ff"),
                ("0.5", "#0000ff"),
                ("0.5", "#ff0000"),
                ("1", "#ff0000")
            ]
        );
    }

    let rasterize = |page: &render::RenderedPage| {
        let tree = resvg::usvg::Tree::from_str(&page.svg, &Default::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(page.width, page.height).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        pixmap.data().to_vec()
    };
    let control_rgba = rasterize(&control);
    let rotated_rgba = rasterize(&rotated);
    assert_eq!(control_rgba.len(), 640 * 640 * 4);
    assert_eq!(rotated_rgba.len(), control_rgba.len());
    let mut rgb_changed_pixels = 0;
    let mut alpha_changed_pixels = 0;
    const SDK_PAGE_BACKGROUND: [u8; 4] = [252, 252, 252, 255];
    for (before, after) in control_rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rotated_rgba.as_chunks::<4>().0)
    {
        if before[3] != after[3] {
            alpha_changed_pixels += 1;
        }
        let before_is_page_background = *before == SDK_PAGE_BACKGROUND;
        let after_is_page_background = *after == SDK_PAGE_BACKGROUND;
        if !before_is_page_background || !after_is_page_background {
            let changed = (0..3).any(|channel| before[channel] != after[channel]);
            rgb_changed_pixels += usize::from(changed);
        }
    }
    assert!(
        rgb_changed_pixels > 0,
        "rotation changes visible radial RGB"
    );
    assert_eq!(
        alpha_changed_pixels, 0,
        "opaque paint keeps the stroke mask fixed"
    );

    #[cfg(feature = "pdf")]
    for document in [&control_document, &rotated_document] {
        let bytes = crate::render_document_pdf(
            document,
            &RenderOptions::default(),
            &crate::PdfOptions::default(),
        )
        .unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let dictionaries = pdf.objects.values().filter_map(pdf_object_dictionary);
        let mut radial_shadings = 0;
        let mut images = 0;
        for dictionary in dictionaries {
            images += usize::from(
                dictionary
                    .get(b"Subtype")
                    .and_then(lopdf::Object::as_name)
                    .ok()
                    == Some(b"Image".as_slice()),
            );
            radial_shadings += usize::from(
                dictionary
                    .get(b"ShadingType")
                    .and_then(lopdf::Object::as_i64)
                    .ok()
                    == Some(3),
            );
        }
        assert_eq!(images, 0, "radial gradient remains vector-only in PDF");
        assert!(radial_shadings > 0, "PDF retains radial shading");
    }
}

#[test]
fn public_radial_line_step_keeps_partial_zero_and_nonprimary_stops_vector_only() {
    let cases = [
        // V35: red alpha 128, blue alpha 255.
        (0x80ff_0000, 0xff00_00ff),
        // V36: red alpha 128, blue alpha 64.
        (0x80ff_0000, 0x4000_00ff),
        // V37: serialized red RGB remains but alpha is zero.
        (0x00ff_0000, 0x4000_00ff),
        // V38: partial-alpha low stop carries nonprimary RGB.
        (0x8059_21cd, 0x4000_00ff),
    ];
    for (low_argb, high_argb) in cases {
        let mut line = render::gradient::tests::hf02_line_with_gradient();
        let Some(crate::ShapePaintSource::Color(source)) = line.style.paint_source.as_mut() else {
            unreachable!("fixture has a color gradient source");
        };
        source.gradient_type = 1;
        source.position =
            [0.25_f32, 0.75_f32].map(|value| crate::PaintFloat32::from_bits(value.to_bits()));
        source.stops[0] = crate::GradientStopSource {
            argb: low_argb,
            position: crate::PaintFloat32::from_bits(0x3f00_c49c),
        };
        source.stops[1] = crate::GradientStopSource {
            argb: high_argb,
            position: crate::PaintFloat32::from_bits(0x3f40_4189),
        };

        let mut page = page_with_uncolored_stroke();
        page.width = 640;
        page.height = 640;
        page.objects = vec![crate::PageElement::Line(line).into()];
        let rendered =
            render_document_svg(&document(page.clone()), &RenderOptions::default()).remove(0);
        assert!(rendered.paint_diagnostics.is_empty());
        let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
        assert!(
            !xml.descendants().any(|node| node.has_tag_name("image")),
            "type-8 radial step remains vector-only"
        );
        let gradients = xml
            .descendants()
            .filter(|node| node.has_tag_name("radialGradient"))
            .collect::<Vec<_>>();
        assert_eq!(gradients.len(), 1);
        let stops = gradients[0]
            .children()
            .filter(|node| node.has_tag_name("stop"))
            .collect::<Vec<_>>();
        assert_eq!(stops.len(), 4);
        let expected = [
            (0.0, high_argb),
            (0.5, high_argb),
            (0.5, low_argb),
            (1.0, low_argb),
        ];
        for (node, (offset, argb)) in stops.iter().zip(expected) {
            let actual_offset = node.attribute("offset").unwrap().parse::<f64>().unwrap();
            assert!((actual_offset - offset).abs() < 1e-12);
            assert_eq!(
                node.attribute("stop-color"),
                Some(
                    format!(
                        "#{:02x}{:02x}{:02x}",
                        (argb >> 16) as u8,
                        (argb >> 8) as u8,
                        argb as u8
                    )
                    .as_str()
                )
            );
            let actual_opacity = node
                .attribute("stop-opacity")
                .unwrap_or("1")
                .parse::<f64>()
                .unwrap();
            let expected_opacity = f64::from((argb >> 24) as u8) / 255.0;
            assert!((actual_opacity - expected_opacity).abs() < 1e-12);
        }

        #[cfg(feature = "pdf")]
        {
            let bytes = crate::render_document_pdf(
                &document(page),
                &RenderOptions::default(),
                &crate::PdfOptions::default(),
            )
            .unwrap();
            let pdf = lopdf::Document::load_mem(&bytes).unwrap();
            let dictionaries = pdf.objects.values().filter_map(pdf_object_dictionary);
            let mut radial_shadings = 0;
            let mut images = 0;
            for dictionary in dictionaries {
                images += usize::from(
                    dictionary
                        .get(b"Subtype")
                        .and_then(lopdf::Object::as_name)
                        .ok()
                        == Some(b"Image".as_slice()),
                );
                radial_shadings += usize::from(
                    dictionary
                        .get(b"ShadingType")
                        .and_then(lopdf::Object::as_i64)
                        .ok()
                        == Some(3),
                );
            }
            assert_eq!(images, 0, "radial stop controls stay vector-only in PDF");
            assert!(radial_shadings > 0, "PDF retains radial shading paint");
        }
    }
}

#[test]
fn public_sdk_radial_nstop_pairs_match_endpoint_projection() {
    // Native N3, N4 and N10 pairs record identical caches/frames after
    // changing consumed interior ARGB. The native N11 pair changes only
    // unconsumed index 10 and retains identical cache/frame/texture bytes.
    // This SDK export also compares both N11 inputs with their consumed-
    // prefix N10 baseline. These source-grid cases do not claim a saved
    // gradient or device fixture.
    let n4 = vec![
        (0xffff_0000, 0x3dcc_cccd),
        (0xff00_ff00, 0x3e99_999a),
        (0xffff_ff00, 0x3f33_3333),
        (0xff00_00ff, 0x3f66_6666),
    ];
    let n4_variant = vec![
        (0xffff_0000, 0x3dcc_cccd),
        (0x80ff_00ff, 0x3e99_999a),
        (0xffff_ff00, 0x3f33_3333),
        (0xff00_00ff, 0x3f66_6666),
    ];
    let n10 = vec![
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
    let mut n10_variant = n10.clone();
    n10_variant[5].0 = 0x80ff_00ff;
    let n11 = vec![
        (0xffff_0000, 0x3dcc_cccd),
        (0xff00_ff00, 0x3e38_51ec),
        (0xffff_ff00, 0x3e85_1eb8),
        (0xffff_8000, 0x3eae_147b),
        (0xffff_ffff, 0x3ed7_0a3d),
        (0xff00_ffff, 0x3f00_0000),
        (0xffff_00ff, 0x3f14_7ae1),
        (0xff80_8080, 0x3f28_f5c3),
        (0xff00_8080, 0x3f3d_70a4),
        (0xff80_40c0, 0x3f51_eb85),
        (0xff00_00ff, 0x3f66_6666),
    ];
    let mut n11_unused_index10_variant = n11.clone();
    n11_unused_index10_variant[0].0 = 0xff00_ff00;
    let n11_consumed_prefix_baseline = n11[1..].to_vec();
    let cases = [
        (
            "v2-green",
            "n3",
            vec![
                (0x0000_ffff, 0x3e4c_cccd),
                (0xff00_ff00, 0x3f19_999a),
                (0xff00_0000, 0x3f66_6666),
            ],
            51.0 / 256.0,
        ),
        (
            "v2-magenta",
            "n3",
            vec![
                (0x0000_ffff, 0x3e4c_cccd),
                (0xffff_00ff, 0x3f19_999a),
                (0xff00_0000, 0x3f66_6666),
            ],
            51.0 / 256.0,
        ),
        (
            "opaque-green",
            "n3-opaque",
            vec![
                (0xffff_0000, 0x3e4c_cccd),
                (0xff00_ff00, 0x3f19_999a),
                (0xff00_00ff, 0x3f66_6666),
            ],
            51.0 / 256.0,
        ),
        (
            "opaque-half-magenta",
            "n3-opaque",
            vec![
                (0xffff_0000, 0x3e4c_cccd),
                (0x80ff_00ff, 0x3f19_999a),
                (0xff00_00ff, 0x3f66_6666),
            ],
            51.0 / 256.0,
        ),
        ("n4-control", "n4", n4, 25.0 / 256.0),
        ("n4-interior-change", "n4", n4_variant, 25.0 / 256.0),
        ("n10-control", "n10", n10, 25.0 / 256.0),
        ("n10-interior-change", "n10", n10_variant, 25.0 / 256.0),
        ("n11-control", "n11", n11, 46.0 / 256.0),
        (
            "n11-index10-color-change",
            "n11",
            n11_unused_index10_variant,
            46.0 / 256.0,
        ),
        (
            "n11-consumed-prefix-baseline",
            "n11-prefix",
            n11_consumed_prefix_baseline,
            46.0 / 256.0,
        ),
    ];

    let mut outputs = Vec::new();
    for (name, pair, stops_input, boundary) in cases {
        let mut line = render::gradient::tests::hf02_line_with_gradient();
        let Some(crate::ShapePaintSource::Color(source)) = line.style.paint_source.as_mut() else {
            unreachable!("fixture has a color gradient source");
        };
        source.gradient_type = 1;
        source.property_flags = 0;
        source.position = [crate::PaintFloat32::from_bits(0x3f00_0000); 2];
        source.stops = stops_input
            .iter()
            .map(|&(argb, position)| crate::GradientStopSource {
                argb,
                position: crate::PaintFloat32::from_bits(position),
            })
            .collect();
        let low_argb = source.stops[source.stops.len().saturating_sub(10)].argb;
        let high_argb = source.stops.last().unwrap().argb;
        let mut page = page_with_uncolored_stroke();
        page.width = 640;
        page.height = 640;
        page.objects = vec![crate::PageElement::Line(line).into()];
        let document = document(page);
        let rendered = render_document_svg(&document, &RenderOptions::default()).remove(0);
        assert!(
            rendered.paint_diagnostics.is_empty(),
            "{name}: {:?}",
            rendered.paint_diagnostics
        );
        let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
        assert!(
            !xml.descendants().any(|node| node.has_tag_name("image")),
            "radial n-stop projection remains vector-only"
        );
        let gradient = xml
            .descendants()
            .find(|node| node.has_tag_name("radialGradient"))
            .expect("public export contains radial line paint");
        let stops = gradient
            .children()
            .filter(|node| node.has_tag_name("stop"))
            .collect::<Vec<_>>();
        assert_eq!(stops.len(), 4, "interior stops are skipped by cache spans");
        for (node, (offset, argb)) in stops.iter().zip([
            (0.0, high_argb),
            (boundary, high_argb),
            (boundary, low_argb),
            (1.0, low_argb),
        ]) {
            assert!(
                (node.attribute("offset").unwrap().parse::<f64>().unwrap() - offset).abs() < 1e-12
            );
            let color = format!(
                "#{:02x}{:02x}{:02x}",
                (argb >> 16) as u8,
                (argb >> 8) as u8,
                argb as u8
            );
            assert_eq!(node.attribute("stop-color"), Some(color.as_str()));
            let opacity = node
                .attribute("stop-opacity")
                .unwrap_or("1")
                .parse::<f64>()
                .unwrap();
            assert!((opacity - f64::from((argb >> 24) as u8) / 255.0).abs() < 1e-12);
        }

        let tree = resvg::usvg::Tree::from_str(&rendered.svg, &Default::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(rendered.width, rendered.height).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        let rgba = pixmap.data().to_vec();

        #[cfg(feature = "pdf")]
        let pdf_bytes = crate::render_document_pdf(
            &document,
            &RenderOptions::default(),
            &crate::PdfOptions::default(),
        )
        .unwrap();
        #[cfg(feature = "pdf")]
        {
            let pdf = lopdf::Document::load_mem(&pdf_bytes).unwrap();
            let dictionaries = pdf.objects.values().filter_map(pdf_object_dictionary);
            let mut radial_shadings = 0;
            let mut images = 0;
            for dictionary in dictionaries {
                images += usize::from(
                    dictionary
                        .get(b"Subtype")
                        .and_then(lopdf::Object::as_name)
                        .ok()
                        == Some(b"Image".as_slice()),
                );
                radial_shadings += usize::from(
                    dictionary
                        .get(b"ShadingType")
                        .and_then(lopdf::Object::as_i64)
                        .ok()
                        == Some(3),
                );
            }
            assert_eq!(images, 0, "radial n-stop paint stays vector-only");
            assert!(radial_shadings > 0, "PDF retains radial shading");
        }

        outputs.push((pair, rendered.svg, rgba));
    }
    for pair in ["n3", "n3-opaque", "n4", "n10", "n11"] {
        let paired = outputs
            .iter()
            .filter(|(name, _, _)| *name == pair)
            .collect::<Vec<_>>();
        assert_eq!(paired.len(), 2, "{pair} has a native paired control");
        assert_eq!(paired[0].1, paired[1].1, "{pair} SVG is endpoint-only");
        assert_eq!(paired[0].2, paired[1].2, "{pair} raster is endpoint-only");
    }
    let n11_outputs = outputs
        .iter()
        .filter(|(pair, _, _)| *pair == "n11")
        .collect::<Vec<_>>();
    let n11_prefix = outputs
        .iter()
        .find(|(pair, _, _)| *pair == "n11-prefix")
        .expect("N11 case has the same-first-ten N10 baseline");
    assert_eq!(n11_outputs.len(), 2);
    for output in n11_outputs {
        assert_eq!(
            output.1, n11_prefix.1,
            "N11 export equals the consumed-prefix SVG"
        );
        assert_eq!(
            output.2, n11_prefix.2,
            "N11 raster equals the consumed-prefix baseline"
        );
    }
}

#[test]
fn public_radial_line_cache_bucket_zero_projects_low_stop_as_constant_vector_paint() {
    // The V41/V42 captures retain the full native 256x4 cache and its
    // matching GL_RGBA source upload; capture pins are recorded in the
    // type-8 radial cache section of shape-fill-findings.md.
    for (low_argb, high_argb) in [
        (0xffff_0000, 0xff00_00ff), // V41 opaque control
        (0x8059_21cd, 0x4000_00ff), // V42 partial-alpha, nonprimary control
        (0x00ab_cdef, 0x4000_00ff), // transparent low-stop serialization control
    ] {
        let mut line = render::gradient::tests::hf02_line_with_gradient();
        let Some(crate::ShapePaintSource::Color(source)) = line.style.paint_source.as_mut() else {
            unreachable!("fixture has a color gradient source");
        };
        source.gradient_type = 1;
        source.position = [0.5_f32; 2].map(|value| crate::PaintFloat32::from_bits(value.to_bits()));
        source.stops[0] = crate::GradientStopSource {
            argb: low_argb,
            position: crate::PaintFloat32::from_bits(0x3b44_9ba6),
        };
        source.stops[1] = crate::GradientStopSource {
            argb: high_argb,
            position: crate::PaintFloat32::from_bits(0x3f40_4189),
        };
        let original_source = line.style.paint_source.clone();

        let mut page = page_with_uncolored_stroke();
        page.width = 640;
        page.height = 640;
        page.objects = vec![crate::PageElement::Line(line).into()];
        let doc = document(page);
        let rendered = render_document_svg(&doc, &RenderOptions::default()).remove(0);
        assert!(rendered.paint_diagnostics.is_empty());
        let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
        let gradients = xml
            .descendants()
            .filter(|node| node.has_tag_name("radialGradient"))
            .collect::<Vec<_>>();
        assert_eq!(gradients.len(), 1);
        let stops = gradients[0]
            .children()
            .filter(|node| node.has_tag_name("stop"))
            .collect::<Vec<_>>();
        assert_eq!(stops.len(), 2);
        let expected_color = format!(
            "#{:02x}{:02x}{:02x}",
            (low_argb >> 16) as u8,
            (low_argb >> 8) as u8,
            low_argb as u8
        );
        let expected_opacity = f64::from((low_argb >> 24) as u8) / 255.0;
        for (stop, offset) in stops.iter().zip(["0", "1"]) {
            assert_eq!(stop.attribute("offset"), Some(offset));
            assert_eq!(stop.attribute("stop-color"), Some(expected_color.as_str()));
            let actual_opacity = stop.attribute("stop-opacity").unwrap_or("1");
            assert!((actual_opacity.parse::<f64>().unwrap() - expected_opacity).abs() < 1e-12);
        }
        assert!(!xml.descendants().any(|node| node.has_tag_name("image")));
        let crate::PageElement::Line(rendered_line) = doc.pages[0].elements().next().unwrap()
        else {
            unreachable!("test document retains its line source")
        };
        assert_eq!(rendered_line.style.paint_source, original_source);

        #[cfg(feature = "pdf")]
        {
            let bytes = crate::render_document_pdf(
                &doc,
                &RenderOptions::default(),
                &crate::PdfOptions::default(),
            )
            .unwrap();
            let pdf = lopdf::Document::load_mem(&bytes).unwrap();
            let dictionaries = pdf.objects.values().filter_map(pdf_object_dictionary);
            let mut images = 0;
            for dictionary in dictionaries {
                images += usize::from(
                    dictionary
                        .get(b"Subtype")
                        .and_then(lopdf::Object::as_name)
                        .ok()
                        == Some(b"Image".as_slice()),
                );
            }
            assert_eq!(images, 0, "bucket-zero paint remains vector-only in PDF");
            assert!(
                pdf.get_pages().contains_key(&1),
                "bucket-zero PDF retains its vector page"
            );
        }
    }
}
