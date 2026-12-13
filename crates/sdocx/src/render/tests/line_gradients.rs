#[cfg(feature = "pdf")]
use super::pdf_object_dictionary;
use super::{document, page_with_uncolored_stroke};
use crate::render::{self, RenderOptions, render_document_svg};

#[test]
fn public_svg_projects_type8_gradient_and_keeps_rejected_line_body() {
    let mut page = page_with_uncolored_stroke();
    page.width = 640;
    page.height = 640;
    page.objects =
        vec![crate::PageElement::Line(render::gradient::tests::hf02_line_with_gradient()).into()];
    let rendered = render_document_svg(&document(page), &RenderOptions::default()).remove(0);
    assert!(rendered.paint_diagnostics.is_empty());
    let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
    let gradients = xml
        .descendants()
        .filter(|node| node.has_tag_name("linearGradient"))
        .collect::<Vec<_>>();
    assert_eq!(gradients.len(), 1);
    assert_eq!(
        gradients[0]
            .children()
            .filter(|node| node.has_tag_name("stop"))
            .count(),
        2
    );
    let body = xml
        .descendants()
        .find(|node| node.has_tag_name("line"))
        .expect("saved type-8 body is retained");
    let expected_stroke = format!("url(#{})", gradients[0].attribute("id").unwrap());
    assert_eq!(
        body.ancestors().find_map(|node| node.attribute("stroke")),
        Some(expected_stroke.as_str())
    );

    let mut radial_line = render::gradient::tests::hf02_line_with_gradient();
    let Some(crate::ShapePaintSource::Color(radial_source)) =
        radial_line.style.paint_source.as_mut()
    else {
        unreachable!("fixture has a color gradient source");
    };
    radial_source.gradient_type = 1;
    radial_source.position =
        [0.25_f32, 0.75_f32].map(|value| crate::PaintFloat32::from_bits(value.to_bits()));
    radial_source.stops[0].argb = 0xffff_0000;
    radial_source.stops[0].position = crate::PaintFloat32::from_bits(0.5_f32.to_bits());
    radial_source.stops[1].argb = 0xff00_00ff;
    radial_source.stops[1].position = crate::PaintFloat32::from_bits(0.75_f32.to_bits());
    let mut page = page_with_uncolored_stroke();
    page.width = 640;
    page.height = 640;
    page.objects = vec![crate::PageElement::Line(radial_line).into()];
    let rendered = render_document_svg(&document(page), &RenderOptions::default()).remove(0);
    assert!(rendered.paint_diagnostics.is_empty());
    let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
    let radial_gradients = xml
        .descendants()
        .filter(|node| node.has_tag_name("radialGradient"))
        .collect::<Vec<_>>();
    assert_eq!(radial_gradients.len(), 1);
    for (attribute, expected) in [
        ("cx", f64::from(f32::from_bits(0x4300_deab))),
        ("cy", f64::from(f32::from_bits(0x4406_6f1a))),
        ("r", f64::from(f32::from_bits(0x4339_b42b))),
    ] {
        let actual = radial_gradients[0]
            .attribute(attribute)
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert!(
            (actual - expected).abs() < 1e-4,
            "{attribute}: {actual} != {expected}"
        );
    }
    let radial_stops = radial_gradients[0]
        .children()
        .filter(|node| node.has_tag_name("stop"))
        .collect::<Vec<_>>();
    assert_eq!(radial_stops.len(), 4);
    assert_eq!(radial_stops[0].attribute("offset"), Some("0"));
    assert_eq!(radial_stops[0].attribute("stop-color"), Some("#0000ff"));
    assert_eq!(radial_stops[1].attribute("offset"), Some("0.5"));
    assert_eq!(radial_stops[1].attribute("stop-color"), Some("#0000ff"));
    assert_eq!(radial_stops[2].attribute("offset"), Some("0.5"));
    assert_eq!(radial_stops[2].attribute("stop-color"), Some("#ff0000"));
    assert_eq!(radial_stops[3].attribute("offset"), Some("1"));
    assert_eq!(radial_stops[3].attribute("stop-color"), Some("#ff0000"));
    assert!(
        !xml.descendants()
            .any(|node| node.has_tag_name("linearGradient"))
    );

    #[cfg(feature = "pdf")]
    {
        let mut pdf_line = render::gradient::tests::hf02_line_with_gradient();
        let Some(crate::ShapePaintSource::Color(pdf_source)) = pdf_line.style.paint_source.as_mut()
        else {
            unreachable!("fixture has a color gradient source");
        };
        pdf_source.gradient_type = 1;
        pdf_source.position =
            [0.25_f32, 0.75_f32].map(|value| crate::PaintFloat32::from_bits(value.to_bits()));
        pdf_source.stops[0].argb = 0xffff_0000;
        pdf_source.stops[0].position = crate::PaintFloat32::from_bits(0.5_f32.to_bits());
        pdf_source.stops[1].argb = 0xff00_00ff;
        pdf_source.stops[1].position = crate::PaintFloat32::from_bits(0.75_f32.to_bits());
        let mut page = page_with_uncolored_stroke();
        page.width = 640;
        page.height = 640;
        page.objects = vec![crate::PageElement::Line(pdf_line).into()];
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
        assert_eq!(images, 0, "radial step paint must stay vector-only");
        assert!(radial_shadings > 0, "PDF retains radial shading paint");
    }

    let mut invalid_radial = render::gradient::tests::hf02_line_with_gradient();
    let Some(crate::ShapePaintSource::Color(invalid_source)) =
        invalid_radial.style.paint_source.as_mut()
    else {
        unreachable!("fixture has a color gradient source");
    };
    invalid_source.gradient_type = 1;
    invalid_source.position[0] = crate::PaintFloat32::from_bits(f32::NAN.to_bits());
    let mut page = page_with_uncolored_stroke();
    page.width = 640;
    page.height = 640;
    page.objects = vec![crate::PageElement::Line(invalid_radial).into()];
    let rendered = render_document_svg(&document(page), &RenderOptions::default()).remove(0);
    assert_eq!(
        rendered.paint_diagnostics[0].kind,
        crate::PaintDiagnosticKind::UnrepresentableGradient
    );
    let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
    assert!(
        !xml.descendants()
            .any(|node| node.has_tag_name("radialGradient") || node.has_tag_name("linearGradient"))
    );

    let mut rejected_line = render::gradient::tests::hf02_line_with_gradient();
    rejected_line.metadata.rotation_degrees = Some(1.0);
    let mut page = page_with_uncolored_stroke();
    page.width = 640;
    page.height = 640;
    page.objects = vec![crate::PageElement::Line(rejected_line).into()];
    let rendered = render_document_svg(&document(page), &RenderOptions::default()).remove(0);
    assert_eq!(
        rendered.paint_diagnostics,
        [crate::PaintDiagnostic {
            source_offset: None,
            object_uuid: "type8-gradient".into(),
            role: crate::PaintRole::Outline,
            kind: crate::PaintDiagnosticKind::UnsupportedGradientFrame,
        }]
    );
    let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
    let body = xml
        .descendants()
        .find(|node| node.has_tag_name("line"))
        .expect("rejected paint retains the line body");
    assert_eq!(
        body.ancestors().find_map(|node| node.attribute("stroke")),
        Some("none")
    );
    assert!(
        !xml.descendants()
            .any(|node| node.has_tag_name("linearGradient"))
    );
}

#[test]
fn public_sdk_linear_line_gradient_rotation_pair_matches_native_factory_points() {
    // Native pair receipt SHA-256:
    // a9badc002cc9c9ae51f84f27642df5478097201d04520b244236f5951295cdf4
    // Native RGBA: alpha is byte-identical across both 640x640 frames;
    // 149 covered pixels change RGB. This isolates gradient appearance,
    // while the SDK's line-body endpoints must remain unchanged.
    let render_pair = |rotation| {
        let mut line = render::gradient::tests::hf02_line_with_gradient();
        line.metadata.rotation_degrees = rotation;
        let Some(crate::ShapePaintSource::Color(source)) = line.style.paint_source.as_mut() else {
            unreachable!("gradient fixture has a color paint source");
        };
        source.property_flags = 1;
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
        render_document_svg(&document(page), &RenderOptions::default()).remove(0)
    };
    let control = render_pair(None);
    let rotated = render_pair(Some(30.0));
    for page in [&control, &rotated] {
        assert!(page.paint_diagnostics.is_empty());
    }
    let control_xml = roxmltree::Document::parse(&control.svg).unwrap();
    let rotated_xml = roxmltree::Document::parse(&rotated.svg).unwrap();
    let gradient_points = |xml: &roxmltree::Document<'_>| {
        let gradient = xml
            .descendants()
            .find(|node| node.has_tag_name("linearGradient"))
            .expect("public export contains the linear line paint");
        ["x1", "y1", "x2", "y2"].map(|name| {
            gradient
                .attribute(name)
                .expect("gradient endpoint attribute")
                .parse::<f32>()
                .unwrap()
                .to_bits()
        })
    };
    assert_eq!(
        gradient_points(&control_xml),
        [0x42c3_4a24, 0x43fb_b093, 0x435e_8b75, 0x43fb_b093]
    );
    assert_eq!(
        gradient_points(&rotated_xml),
        [0x42d4_05e6, 0x43ec_13c6, 0x4356_2d94, 0x4405_a6b0]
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
        let gradient = xml
            .descendants()
            .find(|node| node.has_tag_name("linearGradient"))
            .unwrap();
        let stops = gradient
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
}

#[test]
fn public_sdk_linear_line_gradient_partial_alpha_controls_are_vector_only() {
    // Native alpha controls include the original descending .75/.5 pair
    // plus low-stop cache buckets 0 and 51.
    let cases = [
        (
            "half-red-opaque-blue",
            0x80ff_0000,
            0xff00_00ff,
            0x3f00_0000,
            128,
        ),
        (
            "half-red-quarter-blue",
            0x80ff_0000,
            0x4000_00ff,
            0x3f00_0000,
            128,
        ),
        (
            "zero-red-quarter-blue",
            0x00ff_0000,
            0x4000_00ff,
            0x3f00_0000,
            128,
        ),
        (
            "nonprimary-half-quarter",
            0x8059_21cd,
            0x4000_00ff,
            0x3f00_0000,
            128,
        ),
        (
            "low-zero-high-quarter",
            0x8059_21cd,
            0x4000_00ff,
            0x0000_0000,
            0,
        ),
        (
            "low-sub-bucket-high-quarter",
            0x8059_21cd,
            0x4000_00ff,
            0x3b00_0000,
            0,
        ),
        (
            "low-offgrid-high-quarter",
            0x8059_21cd,
            0x4000_00ff,
            0x3e4c_cccd,
            51,
        ),
    ];

    for (name, low_argb, high_argb, low_position_bits, expected_bucket) in cases {
        let mut line = render::gradient::tests::hf02_line_with_gradient();
        line.metadata.rotation_degrees = Some(30.0);
        let Some(crate::ShapePaintSource::Color(source)) = line.style.paint_source.as_mut() else {
            unreachable!("gradient fixture has a color paint source");
        };
        source.property_flags = 1;
        source.stops = vec![
            crate::GradientStopSource {
                argb: low_argb,
                position: crate::PaintFloat32::from_bits(low_position_bits),
            },
            crate::GradientStopSource {
                argb: high_argb,
                position: crate::PaintFloat32::from_bits(0x3f40_0000), // .75
            },
        ];
        let mut page = page_with_uncolored_stroke();
        page.width = 640;
        page.height = 640;
        page.objects = vec![crate::PageElement::Line(line).into()];
        let document = document(page);
        let rendered = render_document_svg(&document, &RenderOptions::default()).remove(0);
        assert!(rendered.paint_diagnostics.is_empty(), "{name}");
        let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
        assert!(
            !xml.descendants().any(|node| node.has_tag_name("image")),
            "linear alpha control remains vector-only: {name}"
        );
        let gradient = xml
            .descendants()
            .find(|node| node.has_tag_name("linearGradient"))
            .expect("public export contains the linear line paint");
        let stops = gradient
            .children()
            .filter(|node| node.has_tag_name("stop"))
            .collect::<Vec<_>>();
        let expected = if expected_bucket == 0 {
            vec![(0.0, low_argb), (1.0, low_argb)]
        } else {
            let boundary = f64::from(expected_bucket) / 256.0;
            vec![
                (0.0, high_argb),
                (boundary, high_argb),
                (boundary, low_argb),
                (1.0, low_argb),
            ]
        };
        assert_eq!(stops.len(), expected.len(), "{name}");
        for (node, (offset, argb)) in stops.iter().zip(expected) {
            let actual_offset = node.attribute("offset").unwrap().parse::<f64>().unwrap();
            assert!((actual_offset - offset).abs() < 1e-12, "{name}");
            let expected_color = format!(
                "#{:02x}{:02x}{:02x}",
                (argb >> 16) as u8,
                (argb >> 8) as u8,
                argb as u8
            );
            assert_eq!(node.attribute("stop-color"), Some(expected_color.as_str()));
            let opacity = node
                .attribute("stop-opacity")
                .unwrap_or("1")
                .parse::<f64>()
                .unwrap();
            assert!((opacity - f64::from((argb >> 24) as u8) / 255.0).abs() < 1e-12);
        }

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
            let mut linear_shadings = 0;
            let mut images = 0;
            for dictionary in dictionaries {
                images += usize::from(
                    dictionary
                        .get(b"Subtype")
                        .and_then(lopdf::Object::as_name)
                        .ok()
                        == Some(b"Image".as_slice()),
                );
                linear_shadings += usize::from(
                    dictionary
                        .get(b"ShadingType")
                        .and_then(lopdf::Object::as_i64)
                        .ok()
                        == Some(2),
                );
            }
            assert_eq!(
                images, 0,
                "linear alpha control remains vector-only: {name}"
            );
            assert!(linear_shadings > 0, "PDF retains linear shading: {name}");
        }
    }
}
