#[cfg(feature = "pdf")]
use super::pdf_object_dictionary;
use super::{document, page_with_uncolored_stroke};
use crate::render::{self, RenderOptions, render_document_svg};
use crate::{ColorPaintSource, Document, GradientStopSource, NativeLine, PaintFloat32};

pub(super) fn line_document(line: NativeLine) -> Document {
    let mut page = page_with_uncolored_stroke();
    page.width = 640;
    page.height = 640;
    page.objects = vec![crate::PageElement::Line(line).into()];
    document(page)
}

pub(super) fn line_gradient_source(line: &mut NativeLine) -> &mut ColorPaintSource {
    let Some(crate::ShapePaintSource::Color(source)) = line.style.paint_source.as_mut() else {
        unreachable!("fixture has a color gradient source");
    };
    source
}

fn line_body<'xml, 'input>(
    xml: &'xml roxmltree::Document<'input>,
) -> roxmltree::Node<'xml, 'input> {
    xml.descendants()
        .find(|node| node.has_tag_name("line"))
        .expect("saved type-8 body remains a line")
}

pub(super) fn line_endpoints(xml: &roxmltree::Document<'_>) -> [String; 4] {
    let body = line_body(xml);
    ["x1", "y1", "x2", "y2"].map(|name| body.attribute(name).unwrap().to_owned())
}

pub(super) fn assert_svg_gradient<'xml, 'input>(
    xml: &'xml roxmltree::Document<'input>,
    tag: &str,
    case: &str,
) -> roxmltree::Node<'xml, 'input> {
    assert!(
        !xml.descendants().any(|node| node.has_tag_name("image")),
        "SVG must keep the paint vector-only for {case}"
    );
    let mut gradients = xml
        .descendants()
        .filter(|node| node.has_tag_name("linearGradient") || node.has_tag_name("radialGradient"));
    let gradient = gradients.next().expect("SVG contains the line gradient");
    assert!(gradient.has_tag_name(tag), "{case}");
    assert!(gradients.next().is_none(), "{case}");
    assert_eq!(
        gradient.attribute("gradientUnits"),
        Some("userSpaceOnUse"),
        "{case}"
    );
    let stroke = format!("url(#{})", gradient.attribute("id").unwrap());
    assert_eq!(
        line_body(xml)
            .ancestors()
            .find_map(|node| node.attribute("stroke")),
        Some(stroke.as_str()),
        "{case}"
    );
    gradient
}

fn assert_svg_stops(gradient: roxmltree::Node<'_, '_>, expected: &[(f64, u32)], case: &str) {
    let stops = gradient
        .children()
        .filter(|node| node.has_tag_name("stop"))
        .collect::<Vec<_>>();
    assert_eq!(stops.len(), expected.len(), "{case}");
    for (stop, &(offset, argb)) in stops.into_iter().zip(expected) {
        let actual_offset = stop.attribute("offset").unwrap().parse::<f64>().unwrap();
        assert!((actual_offset - offset).abs() < 1e-12, "{case}");
        let color = format!("#{:06x}", argb & 0xff_ffff);
        assert_eq!(stop.attribute("stop-color"), Some(color.as_str()), "{case}");
        let opacity = stop
            .attribute("stop-opacity")
            .unwrap_or("1")
            .parse::<f64>()
            .unwrap();
        assert!(
            (opacity - f64::from(argb >> 24) / 255.0).abs() < 1e-12,
            "{case}"
        );
    }
}

pub(super) fn assert_svg_cache_step(
    gradient: roxmltree::Node<'_, '_>,
    bucket: u32,
    low_argb: u32,
    high_argb: u32,
    case: &str,
) {
    if bucket == 0 {
        assert_svg_stops(gradient, &[(0.0, low_argb), (1.0, low_argb)], case);
    } else {
        let boundary = f64::from(bucket) / 256.0;
        assert_svg_stops(
            gradient,
            &[
                (0.0, high_argb),
                (boundary, high_argb),
                (boundary, low_argb),
                (1.0, low_argb),
            ],
            case,
        );
    }
}

#[cfg(feature = "pdf")]
pub(super) fn assert_vector_pdf(document: &Document, shading: Option<i64>, case: &str) {
    let bytes = crate::render_document_pdf(
        document,
        &RenderOptions::default(),
        &crate::PdfOptions::default(),
    )
    .unwrap();
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    assert!(
        pdf.get_pages().contains_key(&1),
        "PDF retains the page for {case}"
    );
    let dictionaries = || pdf.objects.values().filter_map(pdf_object_dictionary);
    assert!(
        !dictionaries().any(|dict| {
            dict.get(b"Subtype").and_then(lopdf::Object::as_name).ok() == Some(b"Image".as_slice())
        }),
        "PDF must keep the paint vector-only for {case}"
    );
    if let Some(shading) = shading {
        assert!(
            dictionaries().any(|dict| {
                dict.get(b"ShadingType")
                    .and_then(lopdf::Object::as_i64)
                    .ok()
                    == Some(shading)
            }),
            "PDF retains shading type {shading} for {case}"
        );
    }
}

#[test]
fn public_svg_ignores_linear_position_and_retains_rejected_line_bodies() {
    let mut linear = render::gradient::tests::hf02_line_with_gradient();
    line_gradient_source(&mut linear).position[0] = PaintFloat32::from_bits(f32::NAN.to_bits());
    let mut invalid_radial = linear.clone();
    line_gradient_source(&mut invalid_radial).gradient_type = 1;
    let mut rejected_rotation = linear.clone();
    rejected_rotation.metadata.rotation_degrees = Some(1.0);

    let rendered = render_document_svg(&line_document(linear), &RenderOptions::default()).remove(0);
    assert!(rendered.paint_diagnostics.is_empty());
    let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
    let gradient = assert_svg_gradient(&xml, "linearGradient", "inactive NaN position");
    assert_svg_cache_step(
        gradient,
        0,
        0x8012_3456,
        0x8012_3457,
        "inactive NaN position",
    );

    for (line, kind) in [
        (
            invalid_radial,
            crate::PaintDiagnosticKind::UnrepresentableGradient,
        ),
        (
            rejected_rotation,
            crate::PaintDiagnosticKind::UnsupportedGradientFrame,
        ),
    ] {
        let rendered =
            render_document_svg(&line_document(line), &RenderOptions::default()).remove(0);
        assert_eq!(
            rendered.paint_diagnostics,
            [crate::PaintDiagnostic {
                source_offset: None,
                object_uuid: "type8-gradient".into(),
                role: crate::PaintRole::Outline,
                kind,
            }]
        );
        let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
        assert_eq!(
            line_body(&xml)
                .ancestors()
                .find_map(|node| node.attribute("stroke")),
            Some("none")
        );
        assert!(!xml.descendants().any(|node| {
            node.has_tag_name("linearGradient") || node.has_tag_name("radialGradient")
        }));
    }
}

#[test]
fn public_sdk_linear_line_gradient_rotation_pair_matches_native_factory_points() {
    // Native pair receipt SHA-256:
    // a9badc002cc9c9ae51f84f27642df5478097201d04520b244236f5951295cdf4
    // 149 covered pixels change RGB in the 640x640 native frames with identical alpha.
    let [control, rotated] = [
        (None, [0x42c3_4a24, 0x43fb_b093, 0x435e_8b75, 0x43fb_b093]),
        (
            Some(30.0),
            [0x42d4_05e6, 0x43ec_13c6, 0x4356_2d94, 0x4405_a6b0],
        ),
    ]
    .map(|(rotation, expected)| {
        let mut line = render::gradient::tests::hf02_line_with_gradient();
        line.metadata.rotation_degrees = rotation;
        let source = line_gradient_source(&mut line);
        source.property_flags = 1;
        source.stops = vec![
            GradientStopSource {
                argb: 0xffff_0000,
                position: PaintFloat32::from_bits(0x3f00_0000),
            },
            GradientStopSource {
                argb: 0xff00_00ff,
                position: PaintFloat32::from_bits(0x3f40_0000),
            },
        ];
        let rendered =
            render_document_svg(&line_document(line), &RenderOptions::default()).remove(0);
        assert!(rendered.paint_diagnostics.is_empty());
        let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
        let case = format!("linear rotation {rotation:?}");
        let gradient = assert_svg_gradient(&xml, "linearGradient", &case);
        assert_eq!(
            ["x1", "y1", "x2", "y2"].map(|name| {
                gradient
                    .attribute(name)
                    .unwrap()
                    .parse::<f32>()
                    .unwrap()
                    .to_bits()
            }),
            expected,
            "{case}"
        );
        assert_svg_cache_step(gradient, 128, 0xffff_0000, 0xff00_00ff, &case);
        line_endpoints(&xml)
    });
    assert_eq!(control, rotated);
}

#[test]
fn public_sdk_linear_line_gradient_partial_alpha_controls_are_vector_only() {
    // Native controls cover the descending .75/.5 pair and low-stop cache buckets 0 and 51.
    for (case, low_argb, high_argb, low_position, bucket) in
        render::gradient::tests::LINEAR_ALPHA_CACHE_CASES
    {
        let mut line = render::gradient::tests::hf02_line_with_gradient();
        line.metadata.rotation_degrees = Some(30.0);
        let source = line_gradient_source(&mut line);
        source.property_flags = 1;
        source.stops = vec![
            GradientStopSource {
                argb: low_argb,
                position: PaintFloat32::from_bits(low_position),
            },
            GradientStopSource {
                argb: high_argb,
                position: PaintFloat32::from_bits(0x3f40_0000),
            },
        ];
        let doc = line_document(line);
        let rendered = render_document_svg(&doc, &RenderOptions::default()).remove(0);
        assert!(rendered.paint_diagnostics.is_empty(), "{case}");
        let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
        let gradient = assert_svg_gradient(&xml, "linearGradient", case);
        assert_svg_cache_step(gradient, bucket, low_argb, high_argb, case);
        #[cfg(feature = "pdf")]
        assert_vector_pdf(&doc, Some(2), case);
    }
}
