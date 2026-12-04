mod airbrush;
mod calligraphy;
mod chinesebrush;
mod defaultpen;
#[cfg(feature = "serde")]
mod fountain;
mod images;
mod inkpen;
mod inkpen2;
mod inkpen2_v1;
mod magicpen;
mod marker;
mod oblique;
mod pencil3;

use super::{
    RenderColorMode, RenderOptions, RenderTheme, is_dark_background, normalized_stroke_width,
    render_document_svg, render_layout_page_svg, sanitize_hyperlink_target,
};
use crate::{
    BoundingBox, Color, Document, DocumentMetadata, Page, PageElement, Point, RichTextBox,
    RichTextParagraph, RichTextParagraphType, RichTextSection, RichTextSpan, RichTextSpanType,
    Stroke, StrokeProperties, StrokeRendering, StrokeStyle, layout_document,
};

#[cfg(feature = "pdf")]
use crate::{
    MediaAsset, ObjectSpanLayoutConstraint, ObjectSpanLayoutOption, ObjectType, PageObjectContent,
    PlacedImage, RichTextObjectContent, RichTextObjectSpan,
};

#[cfg(feature = "pdf")]
fn pdf_object_dictionary(object: &lopdf::Object) -> Option<&lopdf::Dictionary> {
    match object {
        lopdf::Object::Stream(stream) => Some(&stream.dict),
        lopdf::Object::Dictionary(dict) => Some(dict),
        _ => None,
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

fn oblique_saved_stroke(selected_v1: bool) -> Stroke {
    let (fixture, case) = if selected_v1 {
        (
            include_str!("../../../../conformance/oblique-saved-caller-selected-native.json"),
            "three_points_curve",
        )
    } else {
        (
            include_str!("../../../../conformance/oblique-saved-caller-advanced4-native.json"),
            "two_point_at5",
        )
    };
    let fixture: serde_json::Value = serde_json::from_str(fixture).unwrap();
    let input = &fixture["cases"][case]["input"];
    let float = |bits: &str| {
        let bytes = std::array::from_fn(|index| {
            u8::from_str_radix(&bits[index * 2..index * 2 + 2], 16).unwrap()
        });
        f32::from_le_bytes(bytes)
    };
    let points = input["points_f32_bits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| Point {
            x: f64::from(float(pair[0].as_str().unwrap())),
            y: f64::from(float(pair[1].as_str().unwrap())),
        })
        .collect::<Vec<_>>();
    let pressures = input["pressure_f32_bits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|bits| f64::from(float(bits.as_str().unwrap())))
        .collect();
    let argb = 0x8011_2233;
    let pen_size = float(input["pen_size_f32_bits"].as_str().unwrap());
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: input["pen_name"].as_str().map(str::to_owned),
            advanced_settings: input["advanced_setting"].as_str().map(str::to_owned),
            tool_type_raw: input["tool_type"].as_u64().unwrap() as u16,
            properties: StrokeProperties {
                compressed: input["curve_enabled"].as_bool().unwrap(),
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
                color_argb: Some(argb),
                pen_size: Some(pen_size),
                stroke_type_raw: Some(input["stroke_type"].as_u64().unwrap() as u16),
                color_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points,
        pressures,
        timestamps: input["timestamps_i32"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_i64().unwrap())
            .collect(),
        tilts: Vec::new(),
        orientations: Vec::new(),
        color: Some(Color {
            r: 0x11,
            g: 0x22,
            b: 0x33,
        }),
        pen_width: pen_size,
    }
}

fn render_objects(objects: Vec<crate::PageObject>, replay: bool) -> String {
    let mut page = page_with_uncolored_stroke();
    page.objects = objects;
    let document = document(page);
    if replay {
        let layout = layout_document(&document);
        super::render_layout_page_replay_svg(&document, &layout, 0, &RenderOptions::default())
            .unwrap()
            .svg
    } else {
        render_document_svg(&document, &RenderOptions::default())[0]
            .svg
            .clone()
    }
}

#[test]
fn native_paths_reject_unrepresentable_coordinates_without_drawing_a_prefix() {
    let mut bytes = 2_u32.to_le_bytes().to_vec();
    for (verb, x, y) in [(1_u8, 10_f64, 20_f64), (2, f64::MAX, 30.)] {
        bytes.push(verb);
        bytes.extend(x.to_le_bytes());
        bytes.extend(y.to_le_bytes());
    }
    assert!(matches!(
        super::native_svg_path(&bytes),
        Err(super::GeometryDiagnosticKind::UnrepresentablePath)
    ));
}

fn page_with_uncolored_stroke() -> Page {
    Page {
        uuid: "page".into(),
        width: 100,
        height: 100,
        content_bbox: BoundingBox::default(),
        background_color: None,
        template: None,
        background: Default::default(),
        objects: vec![
            Stroke {
                rendering: None,
                bbox: BoundingBox::default(),
                points: vec![Point { x: 1.0, y: 1.0 }, Point { x: 9.0, y: 9.0 }],
                pressures: Vec::new(),
                timestamps: Vec::new(),
                tilts: Vec::new(),
                orientations: Vec::new(),
                color: None,
                pen_width: 2.0,
            }
            .into(),
        ],
    }
}

fn inkpen_v1_stroke() -> Stroke {
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.InkPen".into()),
            advanced_settings: None,
            tool_type_raw: 1,
            properties: StrokeProperties {
                compressed: true,
                replay_only: false,
                stylus_channels: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: false,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: StrokeStyle {
                color_argb: Some(0x8033_6699),
                pen_size: Some(10.0),
                stroke_type_raw: Some(0),
                color_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: vec![
            Point { x: 0.0, y: 0.0 },
            Point { x: 10.0, y: 0.0 },
            Point { x: 20.0, y: 0.0 },
            Point { x: 30.0, y: 10.0 },
        ],
        pressures: vec![0.25, 0.5, 0.75, 1.0],
        timestamps: vec![10, 20, 30, 40],
        tilts: vec![0.0; 4],
        orientations: vec![0.0; 4],
        color: None,
        pen_width: 10.0,
    }
}

#[test]
fn svg_preview_reports_retained_pdf_paper_background_omission() {
    let mut page = page_with_uncolored_stroke();
    page.background.pdf_paper = Some(vec![crate::PdfPaperRecord {
        media_id: -1000,
        page_index: 0,
        rectangle: crate::PdfPaperRectangle::Unspecified([0; 16]),
    }]);
    let imported_document = document(page);
    let rendered = render_document_svg(&imported_document, &RenderOptions::default()).remove(0);
    assert_eq!(
        rendered.background_diagnostics,
        [super::BackgroundDiagnostic::PdfPaperOmitted { record_count: 1 }]
    );

    let mut page = page_with_uncolored_stroke();
    page.background.pdf_paper = Some(Vec::new());
    let document = document(page);
    assert!(
        render_document_svg(&document, &RenderOptions::default())[0]
            .background_diagnostics
            .is_empty()
    );
}

fn document(page: Page) -> Document {
    Document {
        pages: vec![page],
        metadata: DocumentMetadata {
            default_page_dimensions: Some((1080, 1527)),
            orientation: Some(0),
            ..DocumentMetadata::default()
        },
    }
}

#[test]
fn public_svg_projects_type8_gradient_and_keeps_rejected_line_body() {
    let mut page = page_with_uncolored_stroke();
    page.width = 640;
    page.height = 640;
    page.objects =
        vec![crate::PageElement::Line(super::gradient::tests::hf02_line_with_gradient()).into()];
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

    let mut radial_line = super::gradient::tests::hf02_line_with_gradient();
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
        let mut pdf_line = super::gradient::tests::hf02_line_with_gradient();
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

    let mut invalid_radial = super::gradient::tests::hf02_line_with_gradient();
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

    let mut rejected_line = super::gradient::tests::hf02_line_with_gradient();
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
        let mut line = super::gradient::tests::hf02_line_with_gradient();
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

    // Optional public-SDK artifact path for the ignored source-aligned
    // native comparison runner. Normal unit tests remain filesystem-free.
    if let Some(directory) = std::env::var_os("SDOCX_LINEAR_ROTATION_ARTIFACT_DIR") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        for (name, rendered, document) in [
            ("rotation-0", &control, &control_document),
            ("rotation-30", &rotated, &rotated_document),
        ] {
            std::fs::write(directory.join(format!("{name}.svg")), &rendered.svg).unwrap();
            let tree = resvg::usvg::Tree::from_str(&rendered.svg, &Default::default()).unwrap();
            let mut pixmap =
                resvg::tiny_skia::Pixmap::new(rendered.width, rendered.height).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::identity(),
                &mut pixmap.as_mut(),
            );
            std::fs::write(directory.join(format!("{name}.rgba")), pixmap.data()).unwrap();
            #[cfg(feature = "pdf")]
            std::fs::write(
                directory.join(format!("{name}.pdf")),
                crate::render_document_pdf(
                    document,
                    &RenderOptions::default(),
                    &crate::PdfOptions::default(),
                )
                .unwrap(),
            )
            .unwrap();
            #[cfg(not(feature = "pdf"))]
            let _ = document;
        }
    }
}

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
        let mut line = super::gradient::tests::hf02_line_with_gradient();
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

    let rasterize = |page: &super::RenderedPage| {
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
    let mut active_union = 0;
    let mut rgb_delta_sum = 0_u64;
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
            active_union += 1;
            let changed = (0..3).any(|channel| before[channel] != after[channel]);
            rgb_changed_pixels += usize::from(changed);
            rgb_delta_sum += (0..3)
                .map(|channel| u64::from(before[channel].abs_diff(after[channel])))
                .sum::<u64>();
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
    let sdk_rgb_mae = rgb_delta_sum as f64 / (active_union * 3) as f64;

    #[cfg(feature = "pdf")]
    let mut pdf_stats = Vec::new();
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
        pdf_stats.push((bytes, radial_shadings, images));
    }

    if let Some(directory) = std::env::var_os("SDOCX_RADIAL_ROTATION_ARTIFACT_DIR") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        for (name, rendered, rgba) in [
            ("rotation-0", &control, &control_rgba),
            ("rotation-30", &rotated, &rotated_rgba),
        ] {
            std::fs::write(directory.join(format!("{name}.svg")), &rendered.svg).unwrap();
            std::fs::write(directory.join(format!("{name}.rgba")), rgba).unwrap();
        }
        std::fs::write(
            directory.join("pair-metrics.json"),
            serde_json::to_vec(&serde_json::json!({
                "schema": "sdocx.type8-radial-rotation-sdk-pair-metrics.v1",
                "rgb_changed_pixels": rgb_changed_pixels,
                "alpha_changed_pixels": alpha_changed_pixels,
                "sdk_non_background_union_pixels": active_union,
                "sdk_vs_sdk_rgb_mae_non_background_union": sdk_rgb_mae,
                "excluded_page_background_rgba": SDK_PAGE_BACKGROUND,
                "native_comparison_included": false,
            }))
            .unwrap(),
        )
        .unwrap();
        #[cfg(feature = "pdf")]
        for ((name, document), (bytes, radial_shadings, images)) in [
            ("rotation-0", &control_document),
            ("rotation-30", &rotated_document),
        ]
        .into_iter()
        .zip(pdf_stats)
        {
            let _ = document;
            std::fs::write(directory.join(format!("{name}.pdf")), bytes).unwrap();
            std::fs::write(
                directory.join(format!("{name}.pdf.stats.json")),
                serde_json::to_vec(&serde_json::json!({
                    "schema": "sdocx.type8-radial-rotation-pdf-stats.v1",
                    "radial_shading_objects": radial_shadings,
                    "image_xobjects": images,
                }))
                .unwrap(),
            )
            .unwrap();
        }
    }
}

#[test]
fn public_sdk_linear_line_gradient_partial_alpha_controls_are_vector_only() {
    // Native alpha controls include the original descending .75/.5 pair
    // plus low-stop cache buckets 0 and 51. Optional files feed the
    // offline source-grid comparator; this test never launches the oracle.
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
    let artifact_dir =
        std::env::var_os("SDOCX_LINEAR_ALPHA_ARTIFACT_DIR").map(std::path::PathBuf::from);
    if let Some(directory) = &artifact_dir {
        std::fs::create_dir_all(directory).unwrap();
    }

    for (name, low_argb, high_argb, low_position_bits, expected_bucket) in cases {
        let mut line = super::gradient::tests::hf02_line_with_gradient();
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
            if let Some(directory) = &artifact_dir {
                let stats = serde_json::json!({
                    "schema": "sdocx.type8-linear-alpha-pdf-stats.v1",
                    "linear_shading_objects": linear_shadings,
                    "image_xobjects": images,
                });
                std::fs::write(
                    directory.join(format!("{name}.pdf.stats.json")),
                    serde_json::to_vec(&stats).unwrap(),
                )
                .unwrap();
            }
        }

        if let Some(directory) = &artifact_dir {
            std::fs::write(directory.join(format!("{name}.svg")), &rendered.svg).unwrap();
            let tree = resvg::usvg::Tree::from_str(&rendered.svg, &Default::default()).unwrap();
            let mut pixmap =
                resvg::tiny_skia::Pixmap::new(rendered.width, rendered.height).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::identity(),
                &mut pixmap.as_mut(),
            );
            std::fs::write(directory.join(format!("{name}.rgba")), pixmap.data()).unwrap();
            #[cfg(feature = "pdf")]
            std::fs::write(directory.join(format!("{name}.pdf")), pdf_bytes).unwrap();
        }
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
        let mut line = super::gradient::tests::hf02_line_with_gradient();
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
    let artifact_dir =
        std::env::var_os("SDOCX_RADIAL_NSTOP_ARTIFACT_DIR").map(std::path::PathBuf::from);
    if let Some(directory) = &artifact_dir {
        std::fs::create_dir_all(directory).unwrap();
    }

    let mut outputs = Vec::new();
    for (name, pair, stops_input, boundary) in cases {
        let mut line = super::gradient::tests::hf02_line_with_gradient();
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
            if let Some(directory) = &artifact_dir {
                std::fs::write(directory.join(format!("{name}.pdf")), &pdf_bytes).unwrap();
                std::fs::write(
                    directory.join(format!("{name}.pdf.stats.json")),
                    serde_json::to_vec(&serde_json::json!({
                        "schema": "sdocx.type8-radial-nstop-pdf-stats.v1",
                        "radial_shading_objects": radial_shadings,
                        "image_xobjects": images,
                    }))
                    .unwrap(),
                )
                .unwrap();
            }
        }

        if let Some(directory) = &artifact_dir {
            std::fs::write(directory.join(format!("{name}.svg")), &rendered.svg).unwrap();
            std::fs::write(directory.join(format!("{name}.rgba")), &rgba).unwrap();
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
        let mut line = super::gradient::tests::hf02_line_with_gradient();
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

fn empty_bullet_body(kind: u32) -> RichTextBox {
    RichTextBox {
        text_area_type: None,
        bbox: BoundingBox::default(),
        rotation_degrees: None,
        text: String::new(),
        color: None,
        highlight_color: None,
        underline: false,
        font_size: Some(18.0),
        runs: Vec::new(),
        spans: Vec::new(),
        paragraphs: vec![RichTextParagraph {
            kind: RichTextParagraphType::Bullet,
            start_paragraph: 0,
            end_paragraph: 1,
            payload: [kind, 1, 0, 1]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect(),
        }],
        object_spans: Vec::new(),
        text_sections: vec![RichTextSection {
            start_utf16: 0,
            length_utf16: 0,
        }],
        margins: None,
        gravity: None,
    }
}

#[test]
fn empty_arrow_body_marker_survives_svg_replay_and_pdf() {
    let mut page = page_with_uncolored_stroke();
    page.objects.clear();
    let mut source = document(page);
    source.metadata.page_mode = Some(0);
    source.metadata.note_text = Some(empty_bullet_body(1));
    let layout = layout_document(&source);
    assert!(layout.pages[0].body_text_slice().is_some());

    let normal = render_document_svg(&source, &RenderOptions::default())
        .remove(0)
        .svg;
    let replay =
        super::render_layout_page_replay_svg(&source, &layout, 0, &RenderOptions::default())
            .unwrap()
            .svg;
    assert!(
        normal.contains("<circle"),
        "empty Arrow marker missing from SVG"
    );
    assert!(
        replay.contains("<circle"),
        "empty Arrow marker missing from replay"
    );

    #[cfg(feature = "pdf")]
    {
        let arrow = crate::render_document_pdf(
            &source,
            &RenderOptions::default(),
            &crate::PdfOptions::default(),
        )
        .unwrap();
        let arrow = lopdf::Document::load_mem(&arrow).unwrap();
        let arrow_page = *arrow.get_pages().values().next().unwrap();
        let arrow_content = arrow.get_page_content(arrow_page).unwrap();
        assert!(
            lopdf::content::Content::decode(&arrow_content)
                .unwrap()
                .operations
                .iter()
                .any(|operation| operation.operator == "c"),
            "the marker's curved path must survive PDF lowering"
        );

        let mut no_bullet = source.clone();
        no_bullet.metadata.note_text = Some(empty_bullet_body(0));
        let blank = crate::render_document_pdf(
            &no_bullet,
            &RenderOptions::default(),
            &crate::PdfOptions::default(),
        )
        .unwrap();
        let blank = lopdf::Document::load_mem(&blank).unwrap();
        let blank_page = *blank.get_pages().values().next().unwrap();
        assert_ne!(arrow_content, blank.get_page_content(blank_page).unwrap());
    }
}

#[test]
fn saved_singleton_strokes_are_not_admitted_to_page_paint_or_replay() {
    let page = page_with_uncolored_stroke();
    let crate::PageObjectContent::Stroke(generic) = page.objects[0].content.leaf() else {
        panic!("expected stroke fixture");
    };
    let mut generic = generic.clone();
    generic.points.truncate(1);
    generic.points[0] = Point { x: 40.0, y: 40.0 };
    generic.pressures.truncate(1);
    generic.timestamps.truncate(1);
    generic.tilts.truncate(1);
    generic.orientations.truncate(1);

    let mut native = inkpen2_color_stroke(0xff00_0000, None);
    native.points.truncate(1);
    native.points[0] = Point { x: 40.0, y: 40.0 };
    native.pressures.truncate(1);
    native.timestamps.truncate(1);
    native.tilts.truncate(1);
    native.orientations.truncate(1);
    let mut chinese = native.clone();
    chinese.rendering.as_mut().unwrap().pen_name = Some("ChineseBrush".into());

    for stroke in [&generic, &chinese, &native] {
        let options = RenderOptions::default();
        let prepared = [
            super::prepare_stroke_for_page(stroke, false),
            super::prepare_stroke_for_page_with_theme(
                stroke,
                RenderTheme::for_canvas(false),
                &options,
            ),
            super::prepare_stroke_for_viewport_with_theme(
                stroke,
                RenderTheme::for_canvas(false),
                &options,
                [100, 100],
            ),
        ];
        for prepared in &prepared {
            assert!(prepared.points.is_empty());
            assert!(prepared.bounds.is_none());
            assert_eq!(prepared.sample_ends.as_deref(), Some(&[0][..]));
        }
        #[cfg(feature = "serde")]
        {
            let serialized = serde_json::to_value(&prepared[1]).unwrap();
            assert_eq!(serialized["points"], serde_json::json!([]));
            assert_eq!(serialized["bounds"], serde_json::Value::Null);
        }

        let mut page = page_with_uncolored_stroke();
        page.objects = vec![stroke.clone().into()];
        let source = document(page);
        let normal = render_document_svg(&source, &RenderOptions::default())[0]
            .svg
            .clone();
        let replay = super::render_layout_page_replay_svg(
            &source,
            &layout_document(&source),
            0,
            &RenderOptions::default(),
        )
        .unwrap()
        .svg;
        assert!(!normal.contains("<path"), "singleton page export painted");
        assert!(!normal.contains("<circle"), "singleton page export painted");
        assert!(!replay.contains("<path"), "singleton replay painted");
        assert!(!replay.contains("<circle"), "singleton replay painted");

        #[cfg(feature = "pdf")]
        {
            let bytes = crate::render_document_pdf(
                &source,
                &RenderOptions::default(),
                &crate::PdfOptions::default(),
            )
            .unwrap();
            let pdf = lopdf::Document::load_mem(&bytes).unwrap();
            let page_id = *pdf.get_pages().values().next().unwrap();
            let content = pdf.get_page_content(page_id).unwrap();
            let mut blank_page = page_with_uncolored_stroke();
            blank_page.objects.clear();
            let blank = document(blank_page);
            let blank_bytes = crate::render_document_pdf(
                &blank,
                &RenderOptions::default(),
                &crate::PdfOptions::default(),
            )
            .unwrap();
            let blank_pdf = lopdf::Document::load_mem(&blank_bytes).unwrap();
            let blank_id = *blank_pdf.get_pages().values().next().unwrap();
            assert_eq!(
                content,
                blank_pdf.get_page_content(blank_id).unwrap(),
                "singleton PDF export must match a page with no stroke"
            );
        }
    }

    let mut coincident = generic.clone();
    coincident.points.push(coincident.points[0]);
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![coincident.into()];
    let svg = render_document_svg(&document(page), &RenderOptions::default())[0]
        .svg
        .clone();
    assert!(
        svg.contains("<polyline"),
        "two-point tap was rejected: {svg}"
    );

    assert_eq!(crate::prepare_stroke(&generic, false).points.len(), 1);
}

fn inkpen2_color_stroke(argb: u32, color_override: Option<Color>) -> Stroke {
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.InkPen2".into()),
            advanced_settings: Some("9;".into()),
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
                color_argb: Some(argb),
                pen_size: Some(4.0),
                initial_tolerance: Some(0.0),
                line_type_raw: Some(0),
                stroke_type_raw: Some(0),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        points: vec![Point { x: 0.0, y: 0.0 }, Point { x: 8.0, y: 0.0 }],
        pressures: vec![0.25, 0.5],
        timestamps: vec![100, 110],
        tilts: vec![0.0, 0.0],
        orientations: vec![0.0, 0.0],
        color: color_override,
        pen_width: 4.0,
    }
}

#[test]
fn normalizes_and_clamps_stroke_widths() {
    assert_eq!(normalized_stroke_width(f32::NAN), 1.0);
    assert_eq!(normalized_stroke_width(f32::INFINITY), 1.0);
    assert_eq!(normalized_stroke_width(0.0), 1.0);
    assert_eq!(normalized_stroke_width(-1.0), 1.0);
    assert_eq!(normalized_stroke_width(0.1), 0.4);
    assert_eq!(normalized_stroke_width(10_000.0), 12.0);
    assert_eq!(normalized_stroke_width(5.0), 2.0);
}

#[test]
fn uses_native_document_density_for_text_units() {
    assert_eq!(
        super::TextSettings {
            scale: 3.0,
            font_size_delta: 0.0,
            ..Default::default()
        }
        .font_size(15.0),
        45.0
    );
}

#[test]
fn detects_the_active_theme_from_canvas_color() {
    assert!(!is_dark_background(Color {
        r: 0xfc,
        g: 0xfc,
        b: 0xfc
    }));
    assert!(is_dark_background(Color {
        r: 0x25,
        g: 0x25,
        b: 0x25
    }));
}

#[test]
fn renders_page_dimensions_background_and_source_index() {
    let mut page = page_with_uncolored_stroke();
    page.width = 1080;
    page.height = 1527;
    page.background_color = Some(Color {
        r: 0xcb,
        g: 0xda,
        b: 0xdd,
    });
    let pages = render_document_svg(&document(page), &RenderOptions::default());

    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].source_page_index, 0);
    assert_eq!((pages[0].width, pages[0].height), (1080, 1527));
    assert!(pages[0].svg.contains(r#"viewBox="0.0 0.0 1080.0 1527.0""#));
    assert!(pages[0].svg.contains(r##"fill="#cbdadd""##));
}

#[test]
fn renders_a_page_from_a_precomputed_layout() {
    let document = document(page_with_uncolored_stroke());
    let layout = layout_document(&document);
    let rendered =
        render_layout_page_svg(&document, &layout, 0, &RenderOptions::default()).unwrap();

    assert_eq!(rendered.source_page_index, 0);
    assert!(rendered.svg.contains(r#"viewBox="0.0 0.0 100.0 100.0""#));
    assert!(render_layout_page_svg(&document, &layout, 1, &RenderOptions::default()).is_none());
}

#[cfg(feature = "serde")]
fn fountain_color_stroke(advanced_setting: &str) -> Stroke {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("../../../../conformance/fountain-v14.json")).unwrap();
    let mut stroke: Stroke = serde_json::from_value(reference["stroke"].clone()).unwrap();
    stroke.points = vec![
        Point { x: 10., y: 10. },
        Point { x: 30., y: 20. },
        Point { x: 40., y: 40. },
    ];
    stroke.pressures = vec![0.2, 0.7, 0.4];
    stroke.timestamps = vec![0, 10, 20];
    stroke.tilts = vec![0.4, 0.6, 0.5];
    stroke.color = None;
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.advanced_settings = Some(advanced_setting.into());
    rendering.style.color_argb = None;
    rendering.style.color_type_raw = Some(0);
    rendering.style.pen_size = Some(2.5);
    rendering.style.initial_tolerance = (advanced_setting == "14;").then_some(0.0);
    stroke.pen_width = 2.5;
    stroke
}

#[test]
fn saved_textured_brush_rgb_is_bounded_to_observed_profiles() {
    const PENCIL2: &str = "com.samsung.android.sdk.pen.pen.preload.Pencil2";
    const COLORED_PENCIL: &str = "com.samsung.android.sdk.pen.pen.preload.ColoredPencil";
    const WATERCOLOR: &str = "com.samsung.android.sdk.pen.pen.preload.WaterColorBrush";
    const SIMPLE_BRUSH: &str = "com.samsung.android.sdk.pen.pen.preload.Brush";
    let source = crate::parse_bytes(include_bytes!(
        "../../tests/assets/chinesebrush/synthetic_v3.sdocx"
    ))
    .unwrap();
    let make_document = |pen_name: &str, advanced_setting: Option<&str>| {
        let mut document = source.clone();
        let stroke = document.pages[0].strokes_mut().next().unwrap();
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.pen_name = Some(pen_name.to_owned());
        rendering.advanced_settings = advanced_setting.map(str::to_owned);
        rendering.tool_type_raw = 2;
        rendering.style.color_argb = Some(0x8044_aaee);
        rendering.style.color_type_raw = Some(0);
        rendering.style.stroke_type_raw = Some(0);
        rendering.properties.replay_only = false;
        rendering.properties.eraser = false;
        rendering.properties.fixed_width = false;
        rendering.properties.top_layer_pen = false;
        rendering.properties.alpha_lock = false;
        rendering.properties.fixed_opacity = false;
        rendering.properties.rainbow_effect = false;
        rendering.properties.straighten = false;
        rendering.properties.reveal_mode = false;
        stroke.color = None;
        document
    };

    // Native Drawing controls preserve saved RGB for the selected factory
    // routes; the SimpleBrush color control is synthetic and uses an identity
    // host conversion. These SVG
    // checks cover RGB selection only; they do not assert mask/texture
    // paint or whole-stroke alpha parity.
    for (pen_name, setting) in [
        (PENCIL2, Some("")),
        (PENCIL2, Some("14;")),
        (COLORED_PENCIL, Some("4;")),
        (WATERCOLOR, None),
        (WATERCOLOR, Some("")),
        (SIMPLE_BRUSH, None),
    ] {
        let document = make_document(pen_name, setting);
        let stroke = document.pages[0].strokes().next().unwrap();
        assert_eq!(
            super::stroke_source_color(stroke),
            Some(Color {
                r: 0x44,
                g: 0xaa,
                b: 0xee,
            })
        );
        assert_eq!(super::stroke_paint(stroke, false).color, "#44aaee");
        assert_eq!(super::prepare_stroke_for_page(stroke, false).opacity, 1.0);
        let svg = render_document_svg(&document, &RenderOptions::default())[0]
            .svg
            .clone();
        assert!(
            svg.contains(r##"stroke="#44aaee""##),
            "{pen_name} {setting:?}"
        );
    }

    let mut public_override = make_document(SIMPLE_BRUSH, None);
    public_override.pages[0].strokes_mut().next().unwrap().color = Some(Color {
        r: 0x12,
        g: 0x34,
        b: 0x56,
    });
    let public_stroke = public_override.pages[0].strokes().next().unwrap();
    assert_eq!(super::stroke_paint(public_stroke, false).color, "#123456");
    assert!(
        render_document_svg(&public_override, &RenderOptions::default())[0]
            .svg
            .contains(r##"stroke="#123456""##)
    );

    let mut pencil = make_document(PENCIL2, Some("14;"));
    pencil.pages[0]
        .strokes_mut()
        .next()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap()
        .style
        .color_argb = Some(0x8033_6699);
    assert_eq!(
        super::stroke_paint(pencil.pages[0].strokes().next().unwrap(), false).color,
        "#336699"
    );
    let mut explicit = pencil.clone();
    explicit.pages[0].strokes_mut().next().unwrap().color = Some(Color {
        r: 0x33,
        g: 0x66,
        b: 0x99,
    });
    assert_eq!(
        render_document_svg(&pencil, &RenderOptions::default())[0].svg,
        render_document_svg(&explicit, &RenderOptions::default())[0].svg
    );
    #[cfg(feature = "pdf")]
    {
        let pdf = |doc| {
            crate::render_document_pdf(
                doc,
                &RenderOptions::default(),
                &crate::PdfOptions::default(),
            )
            .unwrap()
        };
        assert_eq!(pdf(&pencil), pdf(&explicit));
    }
    let mut override_color = pencil.clone();
    override_color.pages[0].strokes_mut().next().unwrap().color = Some(Color {
        r: 0x12,
        g: 0x34,
        b: 0x56,
    });
    assert_eq!(
        super::stroke_paint(override_color.pages[0].strokes().next().unwrap(), false).color,
        "#123456"
    );
    for setting in [None, Some("1;"), Some("13;")] {
        let unsupported = make_document(PENCIL2, setting);
        assert_eq!(
            super::stroke_paint(unsupported.pages[0].strokes().next().unwrap(), false).color,
            "#1a1a1a"
        );
        let mut default_color = unsupported.clone();
        default_color.pages[0].strokes_mut().next().unwrap().color = Some(Color {
            r: 0x1a,
            g: 0x1a,
            b: 0x1a,
        });
        assert_eq!(
            render_document_svg(&unsupported, &RenderOptions::default())[0].svg,
            render_document_svg(&default_color, &RenderOptions::default())[0].svg
        );
        #[cfg(feature = "pdf")]
        assert_eq!(
            crate::render_document_pdf(
                &unsupported,
                &RenderOptions::default(),
                &crate::PdfOptions::default()
            )
            .unwrap(),
            crate::render_document_pdf(
                &default_color,
                &RenderOptions::default(),
                &crate::PdfOptions::default()
            )
            .unwrap()
        );
    }

    type RejectedCase = (&'static str, fn(&mut Stroke));
    let rejected: [RejectedCase; 16] = [
        ("unobserved ColoredPencil version", |s| {
            s.rendering.as_mut().unwrap().advanced_settings = Some("3;".into())
        }),
        ("unobserved WaterColor version", |s| {
            s.rendering.as_mut().unwrap().advanced_settings = Some("1;".into())
        }),
        ("tool type", |s| {
            s.rendering.as_mut().unwrap().tool_type_raw = 1
        }),
        ("color type", |s| {
            s.rendering.as_mut().unwrap().style.color_type_raw = Some(1)
        }),
        ("stroke type", |s| {
            s.rendering.as_mut().unwrap().style.stroke_type_raw = Some(1)
        }),
        ("rainbow effect", |s| {
            s.rendering.as_mut().unwrap().properties.rainbow_effect = true
        }),
        ("replay only", |s| {
            s.rendering.as_mut().unwrap().properties.replay_only = true
        }),
        ("eraser", |s| {
            s.rendering.as_mut().unwrap().properties.eraser = true
        }),
        ("fixed width", |s| {
            s.rendering.as_mut().unwrap().properties.fixed_width = true
        }),
        ("top layer", |s| {
            s.rendering.as_mut().unwrap().properties.top_layer_pen = true
        }),
        ("alpha lock", |s| {
            s.rendering.as_mut().unwrap().properties.alpha_lock = true
        }),
        ("fixed opacity", |s| {
            s.rendering.as_mut().unwrap().properties.fixed_opacity = true
        }),
        ("straighten", |s| {
            s.rendering.as_mut().unwrap().properties.straighten = true
        }),
        ("reveal mode", |s| {
            s.rendering.as_mut().unwrap().properties.reveal_mode = true
        }),
        ("metadata", |s| {
            s.rendering.as_mut().unwrap().metadata = None
        }),
        ("missing saved color", |s| {
            s.rendering.as_mut().unwrap().style.color_argb = None
        }),
    ];
    for (reason, mutate) in rejected {
        for (pen, setting) in [
            (WATERCOLOR, None),
            (SIMPLE_BRUSH, None),
            (PENCIL2, Some("14;")),
        ] {
            let mut unsupported = make_document(pen, setting);
            let stroke = unsupported.pages[0].strokes_mut().next().unwrap();
            mutate(stroke);
            assert_eq!(
                super::stroke_paint(stroke, false).color,
                "#1a1a1a",
                "{pen}: {reason}"
            );
        }
    }

    let unsupported = make_document(SIMPLE_BRUSH, Some(""));
    assert_eq!(
        super::stroke_paint(unsupported.pages[0].strokes().next().unwrap(), false).color,
        "#1a1a1a"
    );

    let unsupported = make_document(COLORED_PENCIL, Some("3;"));
    assert!(
        render_document_svg(&unsupported, &RenderOptions::default())[0]
            .svg
            .contains(r##"stroke="#1a1a1a""##)
    );
}

#[cfg(feature = "serde")]
#[test]
fn replay_annotations_preserve_fountain_and_highlighter_composition() {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("../../../../conformance/fountain-v14.json")).unwrap();
    let mut fountain: Stroke = serde_json::from_value(reference["stroke"].clone()).unwrap();
    fountain.points = vec![
        crate::Point { x: 10., y: 10. },
        crate::Point { x: 60., y: 40. },
    ];
    fountain.pressures = vec![0.2, 0.8];
    fountain.timestamps = vec![0, 10];
    let mut page = page_with_uncolored_stroke();
    page.objects.push(fountain.into());
    page.objects.push(marker(true, 20.).into());
    let doc = document(page);
    let layout = crate::layout_document(&doc);
    for color_mode in [RenderColorMode::Light, RenderColorMode::Dark] {
        let options = RenderOptions {
            color_mode,
            ..Default::default()
        };
        let normal = super::render_layout_page_svg(&doc, &layout, 0, &options).unwrap();
        let replay = super::render_layout_page_replay_svg(&doc, &layout, 0, &options).unwrap();
        let preview = |svg: &str| {
            let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).unwrap();
            let mut image = resvg::tiny_skia::Pixmap::new(normal.width, normal.height).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::identity(),
                &mut image.as_mut(),
            );
            image
        };
        assert_eq!(preview(&normal.svg).data(), preview(&replay.svg).data());
        assert_eq!(replay.svg.matches("data-replay-stroke=").count(), 3);
        assert!(replay.svg.contains("data-replay-part="));
        assert!(replay.svg.contains("data-replay-lengths="));
        assert!(!replay.svg.contains("<image"));
        assert_eq!(replay.svg.matches("<feColorMatrix").count(), 1);
    }
}

#[test]
fn explicit_color_modes_select_matching_ink_and_canvas() {
    let doc = document(page_with_uncolored_stroke());
    let light = render_document_svg(
        &doc,
        &RenderOptions {
            color_mode: RenderColorMode::Light,
            ..Default::default()
        },
    );
    let dark = render_document_svg(
        &doc,
        &RenderOptions {
            color_mode: RenderColorMode::Dark,
            ..Default::default()
        },
    );

    assert!(light[0].svg.contains(r##"fill="#fcfcfc""##));
    assert!(light[0].svg.contains(r##"stroke="#1a1a1a""##));
    assert!(dark[0].svg.contains(r##"fill="#252525""##));
    assert!(dark[0].svg.contains(r##"stroke="#ffffff""##));
}

#[test]
fn stored_backgrounds_and_foregrounds_resolve_together() {
    let gray = |v| Color { r: v, g: v, b: v };
    for (page_background, document_background, compatibility, mode, expected_bg, expected_ink) in [
        (
            Some(gray(252)),
            Some(gray(252)),
            Some(true),
            RenderColorMode::Dark,
            "#252525",
            "#ffffff",
        ),
        (
            Some(gray(37)),
            Some(gray(37)),
            Some(true),
            RenderColorMode::Light,
            "#fcfcfc",
            "#1a1a1a",
        ),
        (
            Some(gray(0)),
            Some(gray(255)),
            Some(true),
            RenderColorMode::Auto,
            "#000000",
            "#ffffff",
        ),
        (
            Some(gray(255)),
            Some(gray(0)),
            Some(true),
            RenderColorMode::Auto,
            "#ffffff",
            "#1a1a1a",
        ),
        (
            None,
            Some(gray(37)),
            None,
            RenderColorMode::Auto,
            "#252525",
            "#ffffff",
        ),
        (
            Some(gray(252)),
            None,
            Some(false),
            RenderColorMode::Dark,
            "#fcfcfc",
            "#1a1a1a",
        ),
        (
            Some(gray(37)),
            None,
            Some(false),
            RenderColorMode::Light,
            "#252525",
            "#ffffff",
        ),
        (
            Some(Color {
                r: 203,
                g: 218,
                b: 221,
            }),
            None,
            Some(true),
            RenderColorMode::Dark,
            "#cbdadd",
            "#1a1a1a",
        ),
    ] {
        let mut page = page_with_uncolored_stroke();
        page.background_color = page_background;
        let mut doc = document(page);
        doc.metadata.background_color = document_background;
        doc.metadata.dark_mode_compatibility = compatibility;
        let svg = render_document_svg(
            &doc,
            &RenderOptions {
                color_mode: mode,
                ..Default::default()
            },
        )
        .remove(0)
        .svg;
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let background = xml
            .root_element()
            .children()
            .find(|n| n.has_tag_name("rect"))
            .unwrap();
        assert_eq!(background.attribute("fill"), Some(expected_bg));
        assert!(
            xml.descendants()
                .any(|n| n.attribute("stroke") == Some(expected_ink))
        );
    }
}

fn theme_test_text() -> RichTextBox {
    RichTextBox {
        text_area_type: None,
        bbox: BoundingBox {
            x_min: 10.,
            y_min: 20.,
            x_max: 95.,
            y_max: 90.,
        },
        rotation_degrees: None,
        text: "visible".into(),
        color: Some(Color { r: 0, g: 0, b: 0 }),
        highlight_color: None,
        underline: false,
        font_size: Some(12.),
        runs: vec![],
        spans: vec![],
        paragraphs: vec![],
        object_spans: vec![],
        text_sections: vec![],
        margins: None,
        gravity: None,
    }
}

fn preparation_document() -> Document {
    let mut body = theme_test_text();
    body.bbox = BoundingBox::default();
    body.text = "visible body ".repeat(40);
    let mut page = page_with_uncolored_stroke();
    page.objects.clear();
    let mut document = document(page.clone());
    document.pages = vec![page; 4];
    document.metadata.note_text = Some(body);
    document.metadata.default_page_dimensions = Some((360, 100));
    document.metadata.page_mode = Some(0);
    document.metadata.flow_page_padding = Some((0, 0));
    document
}

#[test]
fn body_preparation_reuses_identity_across_svg_replay_and_native_pdf_paint() {
    let document = preparation_document();
    let layout = layout_document(&document);
    let fonts = super::fonts::FontBook::default();
    let options = RenderOptions::default();
    let mut cache = super::DocumentTextCache::default();
    cache.render_layout_page_svg(&document, &layout, 0, &options, &fonts);
    let plan = super::Rc::clone(&cache.plans[0].1);
    for index in 0..layout.pages.len() {
        cache.render_layout_page_svg(&document, &layout, index, &options, &fonts);
        cache.render_layout_page_replay_svg(&document, &layout, index, &options, &fonts);
        assert_eq!(cache.plans.len(), 1);
        assert!(super::Rc::ptr_eq(&plan, &cache.plans[0].1));
    }
    #[cfg(feature = "pdf")]
    {
        let pages = layout.pages.iter().collect::<Vec<_>>();
        let scenes =
            cache.render_layout_page_scenes(&document, &pages, &options, &fonts, &mut |_| {});
        assert!(scenes.iter().all(|scene| scene.text_error.is_none()));
        assert!(super::Rc::ptr_eq(&plan, &cache.plans[0].1));
    }
}

#[cfg(feature = "pdf")]
#[test]
fn pdf_page_slices_keep_note_coordinates_canvas_policy_and_retained_text() {
    let document = preparation_document();
    let layout = layout_document(&document);
    let layout_page = &layout.pages[0];
    let fonts = super::fonts::FontBook::default();
    let options = RenderOptions::default();
    let mut cache = super::DocumentTextCache::default();

    let full_svg = cache
        .render_layout_page_svg(&document, &layout, 0, &options, &fonts)
        .unwrap();
    assert_eq!(full_svg.height, layout_page.page.height);
    let full_request = [super::PageSceneRequest::full_page(layout_page)];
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
    let overlay_request = [super::PageSceneRequest::sliced(layout_page, y, height, false).unwrap()];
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
    let glyph_keys = |scene: &super::RenderedScene| {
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

    let tail_request = [super::PageSceneRequest::sliced(layout_page, 80, 40, true).unwrap()];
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

// Measured Block Image cases only; this does not claim a generic native query adapter.
#[cfg(feature = "pdf")]
#[test]
fn continuous_body_block_image_lines_match_native_layout_cases() {
    // anchor, image height, page width, density, font delta, native top/bottom bits
    let cases = [
        (0, 100.0, 1080, 1, 0, [1092616192, 1122494185]),
        (1, 100.0, 1080, 1, 0, [1107545293, 1124787880]),
        (7, 100.0, 1080, 1, 0, [1126868582, 1133137133]),
        (1, 200.0, 1080, 1, 0, [1107545293, 1131341480]),
        (1, 681.36181640625, 1080, 1, 0, [1107545293, 1144262866]),
        (1, 1000.0, 1080, 1, 0, [1107545293, 1149361365]),
        // Native 36px / 48,30px maps to logical 17px / 16,10px at density 3, delta -5.
        (7, 681.36181640625, 1812, 3, -5, [1136204187, 1149568310]),
        (112, 681.36181640625, 1812, 3, -5, [1168837030, 1170258266]),
    ];

    for (anchor, image_height, width, density, delta, native_bits) in cases {
        let quiz = anchor == 112;
        let frame_width = if quiz { 1_080 } else { width };
        let page_height = 9_162;
        let flow_width = if quiz { 1_080 } else { width };
        let image_top = if quiz { 5_473.2021484375 } else { 100.0 };
        let mut body = theme_test_text();
        body.bbox = if quiz {
            BoundingBox::default()
        } else {
            BoundingBox {
                x_min: 0.0,
                y_min: 0.0,
                x_max: f64::from(width),
                y_max: f64::from(page_height),
            }
        };
        body.text = format!("{}\u{fffc}\n\n\n", "\n".repeat(anchor));
        body.font_size = Some(17.0);
        body.margins = Some([16.0, 10.0, 16.0, 10.0]);
        let left = 16.0 * density as f32;
        body.object_spans = vec![RichTextObjectSpan {
            object_type: ObjectType::Image,
            object_data: Vec::new(),
            content: Some(RichTextObjectContent::Image(Box::new(PlacedImage {
                bbox: BoundingBox {
                    x_min: f64::from(left),
                    y_min: image_top,
                    x_max: f64::from(left + 519.48206),
                    y_max: image_top + image_height,
                },
                rotation_degrees: None,
                media_id: Some(0),
                media_index: Some(0),
                crop_rect: None,
                original_bbox: None,
                border_media_id: None,
                original_media_id: None,
                nine_patch: None,
                fill_effect_transparency: 0.0,
            }))),
            text_index_utf16: anchor as i32,
            layout_option: ObjectSpanLayoutOption::Block,
            layout_constraint: ObjectSpanLayoutConstraint::Normal,
        }];

        let mut page = page_with_uncolored_stroke();
        page.width = frame_width;
        page.height = page_height;
        let mut document = document(page);
        document.metadata.page_mode = Some(1);
        document.metadata.default_page_dimensions = Some((360 * density, 1_527));
        document.metadata.flow_dimensions = Some((flow_width, 9_162));
        document.metadata.flow_page_padding = Some((0, 24));
        document.metadata.body_font_size_delta = Some(delta);
        document.metadata.note_text = Some(body);
        if quiz {
            document.metadata.media_assets = vec![MediaAsset {
                name: "0.png".to_owned(),
                archive_id: Some(0),
                mime_type: "image/png".to_owned(),
                data: include_bytes!("../../tests/assets/crop-quadrants.png").to_vec(),
            }];
        }

        let layout = layout_document(&document);
        let fonts = super::fonts::FontBook::default();
        let mut cache = super::DocumentTextCache::default();
        let _ =
            cache.render_layout_page_svg(&document, &layout, 0, &RenderOptions::default(), &fonts);
        let plan = &cache
            .plans
            .first()
            .expect("continuous body plan prepared")
            .1;
        let source = &plan.text.text;
        let utf16 = source.encode_utf16().collect::<Vec<_>>();
        let to_utf16 = |i: usize| source.chars().take(i).map(char::len_utf16).sum::<usize>();
        assert_eq!(source.chars().nth(anchor), Some('\u{fffc}'));
        assert_eq!(plan.layout.lines.len(), anchor + 4);
        let (line_index, line) = plan
            .layout
            .lines
            .iter()
            .enumerate()
            .find(|(_, line)| line.line.source.start <= anchor && anchor < line.line.source.end)
            .expect("image marker belongs to an SDK line");
        assert_eq!(line_index, anchor);
        let image_range = to_utf16(line.line.source.start)..to_utf16(line.line.source.end);
        assert_eq!(image_range, anchor..anchor + 1);
        assert!(super::text::native_text_range_has_visible_content(
            &utf16,
            image_range,
            &[]
        ));
        assert_eq!(
            (line.top as f32).to_bits(),
            native_bits[0],
            "top at anchor {anchor}"
        );
        assert_eq!(
            (line.bottom as f32).to_bits(),
            native_bits[1],
            "bottom at anchor {anchor}"
        );

        let (top, bottom) = (
            f32::from_bits(native_bits[0]),
            f32::from_bits(native_bits[1]),
        );
        let visible = |a: f32, b: f32| {
            if a >= b {
                return false;
            }
            let selected = plan
                .layout
                .lines
                .iter()
                .filter(|line| line.top < f64::from(b) && line.bottom > f64::from(a))
                .collect::<Vec<_>>();
            let Some(first) = selected.first() else {
                return false;
            };
            let last = selected.last().unwrap();
            super::text::native_text_range_has_visible_content(
                &utf16,
                to_utf16(first.line.source.start)..to_utf16(last.line.source.end),
                &[],
            )
        };
        let mid = (top + bottom) * 0.5;
        for (a, b, expected) in [
            (top - 1.0, top, false),
            (top, top + 1.0, true),
            (top, bottom, true),
            (bottom - 1.0, bottom, true),
            (bottom, bottom + 1.0, false),
            (top, top, false),
            (mid, mid, false),
            (bottom, bottom, false),
        ] {
            assert_eq!(visible(a, b), expected, "band {a}..{b} at anchor {anchor}");
        }
        if quiz {
            assert!((line.baseline - 6_154.56884765625).abs() < 0.001);
            for (a, b, expected) in [
                (5_424.60595703125_f64, 5_473.2060546875_f64, false),
                (5_473.2060546875, 5_474.2060546875, true),
                (6_065.0, 6_066.0, true),
                (6_154.0, 6_155.0, true),
                (6_166.1689453125, 6_167.1689453125, true),
                (6_167.1689453125, 6_168.1689453125, false),
            ] {
                assert_eq!(visible(a as f32, b as f32), expected, "quiz band {a}..{b}");
            }

            let cached_plan = super::Rc::clone(&cache.plans[0].1);
            let snapshot = cache
                .continuous_body_query_snapshot(
                    &document,
                    &layout.pages[0],
                    &RenderOptions::default(),
                    &fonts,
                )
                .expect("bounded LF-plus-resolved-image body query snapshot");
            assert!(super::Rc::ptr_eq(&cached_plan, &cache.plans[0].1));
            let first_line = snapshot.line_rect(0).unwrap();
            assert_eq!(first_line[0].to_bits(), 0.0_f32.to_bits());
            assert_eq!(first_line[2].to_bits(), 0.0_f32.to_bits());
            let image_line = snapshot.line_rect(112).unwrap();
            assert_eq!(image_line[0].to_bits(), 48.0_f32.to_bits());
            assert_eq!(image_line[1].to_bits(), native_bits[0]);
            assert_eq!(
                image_line[2].to_bits(),
                f32::from_bits(0x440ddeda).to_bits()
            );
            assert_eq!(image_line[3].to_bits(), native_bits[1]);
            assert_eq!(
                snapshot
                    .query([
                        0.0,
                        f32::from_bits(0x45ab09a6),
                        1_080.0,
                        f32::from_bits(0x45ab11a6)
                    ])
                    .line_count,
                116
            );
            assert_eq!(
                snapshot.line_index(f32::from_bits(native_bits[0])),
                Some(111)
            );
            assert_eq!(
                snapshot.line_index(f32::from_bits(native_bits[0] + 1)),
                Some(112)
            );
            for (left, top, right, bottom, expected) in [
                (
                    0.0,
                    f32::from_bits(0x45a984d9),
                    1_080.0,
                    f32::from_bits(0x45ab09a6),
                    false,
                ),
                (
                    0.0,
                    f32::from_bits(0x45ab09a6),
                    1_080.0,
                    f32::from_bits(0x45ab11a6),
                    true,
                ),
                (0.0, 6_155.0, 1_080.0, 6_160.0, true),
                (
                    0.0,
                    f32::from_bits(0x45c0b15a),
                    1_080.0,
                    f32::from_bits(0x45c0b95a),
                    true,
                ),
                (
                    0.0,
                    f32::from_bits(0x45c0b95a),
                    1_080.0,
                    f32::from_bits(0x45c0c15a),
                    false,
                ),
                (0.0, 6_170.0, 1_080.0, 6_180.0, false),
                (2_000.0, 5_500.0, 2_010.0, 5_510.0, false),
            ] {
                assert_eq!(
                    snapshot.query([left, top, right, bottom]).visible,
                    expected,
                    "native body query band ({left}, {top}, {right}, {bottom})"
                );
            }
        }
    }
}

#[cfg(feature = "pdf")]
#[test]
fn continuous_body_two_block_images_keep_one_sdk_owner_per_anchor() {
    let mut body = theme_test_text();
    body.bbox = BoundingBox::default();
    body.text = "\u{fffc}\n\u{fffc}".into();
    body.font_size = Some(20.0);
    body.margins = Some([0.0; 4]);
    body.object_spans = [(0_i32, 0.0_f64, 0_u32), (2, 24.0, 1)]
        .into_iter()
        .map(|(anchor, x, media_id)| RichTextObjectSpan {
            object_type: ObjectType::Image,
            object_data: Vec::new(),
            content: Some(RichTextObjectContent::Image(Box::new(PlacedImage {
                bbox: BoundingBox {
                    x_min: x,
                    y_min: 0.0,
                    x_max: x + 20.0,
                    y_max: 20.0,
                },
                rotation_degrees: None,
                media_id: Some(media_id),
                media_index: Some(media_id as usize),
                crop_rect: None,
                original_bbox: None,
                border_media_id: None,
                original_media_id: None,
                nine_patch: None,
                fill_effect_transparency: 0.0,
            }))),
            text_index_utf16: anchor,
            layout_option: ObjectSpanLayoutOption::Block,
            layout_constraint: ObjectSpanLayoutConstraint::Normal,
        })
        .collect();

    let mut page = page_with_uncolored_stroke();
    page.width = 200;
    page.height = 200;
    page.objects.clear();
    let mut document = document(page);
    document.metadata.page_mode = Some(1);
    // Density 1 preserves the native 20px body font and 200px Widget width.
    document.metadata.default_page_dimensions = Some((360, 1_527));
    document.metadata.flow_dimensions = Some((200, 200));
    document.metadata.flow_page_padding = Some((0, 0));
    document.metadata.note_text = Some(body);
    document.metadata.media_assets = [0_u32, 1_u32]
        .into_iter()
        .map(|archive_id| MediaAsset {
            name: format!("{archive_id}.png"),
            archive_id: Some(archive_id),
            mime_type: "image/png".to_owned(),
            data: include_bytes!("../../tests/assets/crop-quadrants.png").to_vec(),
        })
        .collect();

    let layout = layout_document(&document);
    let fonts = super::fonts::FontBook::default();
    let mut cache = super::DocumentTextCache::default();
    cache
        .render_layout_page_svg(&document, &layout, 0, &RenderOptions::default(), &fonts)
        .expect("page renders");
    let plan = &cache.plans[0].1;
    assert_eq!(plan.text.text, "\u{fffc}\n\u{fffc}");
    assert_eq!(plan.text.object_spans.len(), 2);
    assert!(plan.object_issues.is_empty());
    assert_eq!(plan.layout.lines.len(), 2);
    let owners = plan
        .layout
        .lines
        .iter()
        .flat_map(|line| line.line.objects.iter())
        .map(|object| (object.object.span_index, object.object.source.clone()))
        .collect::<Vec<_>>();
    assert_eq!(owners, [(0, 0..1), (1, 2..3)]);
    for (span_index, anchor) in [(0, 0), (1, 2)] {
        assert_eq!(
            plan.text.text.chars().nth(anchor),
            Some('\u{fffc}'),
            "span {span_index} must own a replacement-character anchor"
        );
        let span = &plan.text.object_spans[span_index];
        assert_eq!(span.text_index_utf16, anchor as i32);
        let Some(RichTextObjectContent::Image(image)) = span.content.as_ref() else {
            panic!("span {span_index} should retain resolved image content");
        };
        assert_eq!(image.media_index, Some(span_index));
        assert_eq!(image.media_id, Some(span_index as u32));
    }

    // Reject duplicate anchors before layout can collapse distinct spans.
    let mut duplicate_anchor = document.metadata.note_text.clone().unwrap();
    duplicate_anchor.object_spans[1].text_index_utf16 = 0;
    assert!(super::body_query::query_image_sources(&duplicate_anchor, &document).is_none());

    // The recovered multi-image contract has LF-separated Block objects.
    let mut adjacent = document.metadata.note_text.clone().unwrap();
    adjacent.text = "\u{fffc}\u{fffc}".into();
    adjacent.object_spans[1].text_index_utf16 = 1;
    assert!(super::body_query::query_image_sources(&adjacent, &document).is_none());

    let mut missing_span = document.metadata.note_text.clone().unwrap();
    missing_span.object_spans.pop();
    assert!(super::body_query::query_image_sources(&missing_span, &document).is_none());

    let mut extra_span = document.metadata.note_text.clone().unwrap();
    extra_span
        .object_spans
        .push(extra_span.object_spans[0].clone());
    assert!(super::body_query::query_image_sources(&extra_span, &document).is_none());

    let mut out_of_range_anchor = document.metadata.note_text.clone().unwrap();
    out_of_range_anchor.object_spans[1].text_index_utf16 = 3;
    assert!(super::body_query::query_image_sources(&out_of_range_anchor, &document).is_none());

    let snapshot = cache
        .continuous_body_query_snapshot(
            &document,
            &layout.pages[0],
            &RenderOptions::default(),
            &fonts,
        )
        .expect("both resolved image anchors have one measured owner");
    let expected_lines = [
        [0, 0, 1_101_004_800, 1_104_675_340],
        [0, 1_104_675_340, 1_101_004_800, 1_113_063_948],
    ];
    for (index, expected) in expected_lines.into_iter().enumerate() {
        assert_eq!(
            snapshot.line_rect(index).unwrap().map(f32::to_bits),
            expected,
            "native two-image Block line {index}"
        );
    }
    let second_top = f32::from_bits(1_104_675_340);
    assert!(snapshot.query([0.0, 0.0, 200.0, 20.0]).visible);
    assert!(
        snapshot
            .query([0.0, second_top, 200.0, second_top + 20.0])
            .visible
    );
    assert!(!snapshot.query([0.0, second_top, 200.0, second_top]).visible);
    assert_eq!(snapshot.line_index(second_top), Some(0));
    assert_eq!(
        snapshot.line_index(f32::from_bits(second_top.to_bits() + 1)),
        Some(1)
    );

    let mut gap_document = document.clone();
    let gap_body = gap_document.metadata.note_text.as_mut().unwrap();
    gap_body.text = "\u{fffc}\n\n\u{fffc}".into();
    gap_body.object_spans[1].text_index_utf16 = 3;
    let gap_layout = layout_document(&gap_document);
    let mut gap_cache = super::DocumentTextCache::default();
    gap_cache
        .render_layout_page_svg(
            &gap_document,
            &gap_layout,
            0,
            &RenderOptions::default(),
            &fonts,
        )
        .expect("LF-gap page renders");
    let gap_plan = &gap_cache.plans[0].1;
    assert_eq!(gap_plan.layout.lines.len(), 3);
    let gap_owners = gap_plan
        .layout
        .lines
        .iter()
        .flat_map(|line| line.line.objects.iter())
        .map(|object| (object.object.span_index, object.object.source.clone()))
        .collect::<Vec<_>>();
    assert_eq!(gap_owners, [(0, 0..1), (1, 3..4)]);
    let gap_snapshot = gap_cache
        .continuous_body_query_snapshot(
            &gap_document,
            &gap_layout.pages[0],
            &RenderOptions::default(),
            &fonts,
        )
        .expect("LF-gap image anchors retain unique owners");
    let expected_gap_lines = [
        [0, 0, 1_101_004_800, 1_104_675_340],
        [0, 1_104_675_340, 0, 1_113_063_686],
        [0, 1_113_063_686, 1_101_004_800, 1_117_913_350],
    ];
    for (index, expected) in expected_gap_lines.into_iter().enumerate() {
        assert_eq!(
            gap_snapshot.line_rect(index).unwrap().map(f32::to_bits),
            expected,
            "native two-image LF-gap line {index}"
        );
    }
    let gap_top = f32::from_bits(1_104_675_340);
    let second_image_top = f32::from_bits(1_113_063_686);
    assert!(!gap_snapshot.query([0.0, 30.0, 200.0, 50.0]).visible);
    assert!(
        !gap_snapshot
            .query([0.0, gap_top, 200.0, second_image_top])
            .visible
    );
    assert!(gap_snapshot.query([0.0, 0.0, 200.0, 20.0]).visible);
    assert!(
        gap_snapshot
            .query([0.0, second_image_top, 200.0, f32::from_bits(1_116_995_715)])
            .visible
    );
    assert_eq!(gap_snapshot.line_index(gap_top), Some(0));
    assert_eq!(
        gap_snapshot.line_index(f32::from_bits(gap_top.to_bits() + 1)),
        Some(1)
    );
    assert_eq!(gap_snapshot.line_index(second_image_top), Some(1));
    assert_eq!(
        gap_snapshot.line_index(f32::from_bits(second_image_top.to_bits() + 1)),
        Some(2)
    );
}

#[cfg(feature = "pdf")]
#[test]
fn single_page_continuous_uses_full_source_without_replacing_inspection_slice() {
    let mut body = theme_test_text();
    body.text = format!("{}\u{fffc}tail", "\n".repeat(112));
    body.text_sections = vec![RichTextSection {
        start_utf16: 0,
        length_utf16: 36,
    }];
    body.object_spans = vec![RichTextObjectSpan {
        object_type: ObjectType::Image,
        object_data: Vec::new(),
        content: Some(RichTextObjectContent::Image(Box::new(PlacedImage {
            bbox: BoundingBox {
                x_min: 40.0,
                y_min: 5_400.0,
                x_max: 180.0,
                y_max: 5_600.0,
            },
            rotation_degrees: None,
            media_id: Some(7),
            media_index: Some(0),
            crop_rect: None,
            original_bbox: None,
            border_media_id: None,
            original_media_id: None,
            nine_patch: None,
            fill_effect_transparency: 0.0,
        }))),
        text_index_utf16: 112,
        layout_option: ObjectSpanLayoutOption::Block,
        layout_constraint: ObjectSpanLayoutConstraint::Normal,
    }];
    let mut page = page_with_uncolored_stroke();
    page.width = 1_812;
    page.height = 15_372;
    let mut document = document(page);
    document.metadata.page_mode = Some(1);
    document.metadata.default_page_dimensions = Some((1_080, 1_527));
    document.metadata.flow_dimensions = Some((1_080, 9_162));
    document.metadata.note_text = Some(body);
    document.metadata.media_assets = vec![MediaAsset {
            name: "0.svg".to_owned(),
            archive_id: Some(0),
            mime_type: "image/svg+xml".to_owned(),
            data: br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="red"/></svg>"#.to_vec(),
        }];

    let layout = layout_document(&document);
    let layout_page = &layout.pages[0];
    let inspection = layout_page.body_text_slice().unwrap();
    assert_eq!(inspection.source_range, 0..36);
    let PageObjectContent::Element(PageElement::TextBox(inspection_text)) =
        layout_page.page.objects[inspection.object_index]
            .content
            .leaf()
    else {
        panic!("expected the generated inspection text box");
    };
    assert_eq!(inspection_text.text.encode_utf16().count(), 36);
    assert!(inspection_text.object_spans.is_empty());

    let fonts = super::fonts::FontBook::default();
    let options = RenderOptions::default();
    let mut cache = super::DocumentTextCache::default();
    let inspection_svg = cache
        .render_layout_page_svg(&document, &layout, 0, &options, &fonts)
        .unwrap();
    assert!(inspection_svg.svg.contains("data:image/svg+xml;base64,"));
    assert_eq!(cache.plans[0].1.text.text.encode_utf16().count(), 117);
    assert_eq!(cache.plans[0].1.text.object_spans[0].text_index_utf16, 112);
    let first_plan = super::Rc::clone(&cache.plans[0].1);

    let replay_svg = cache
        .render_layout_page_replay_svg(&document, &layout, 0, &options, &fonts)
        .unwrap();
    assert!(replay_svg.svg.contains("data:image/svg+xml;base64,"));
    assert!(super::Rc::ptr_eq(&first_plan, &cache.plans[0].1));

    let requests = [super::PageSceneRequest::full_page(layout_page)];
    let scene = cache.render_layout_page_scene_requests(
        &document,
        &requests,
        &options,
        &fonts,
        &mut |_| {},
    );
    assert!(scene[0].page.svg.contains("data:image/svg+xml;base64,"));
    assert_eq!(cache.plans[0].1.text.text.encode_utf16().count(), 117);
    assert_eq!(cache.plans[0].1.text.object_spans[0].text_index_utf16, 112);
    assert!(super::Rc::ptr_eq(&first_plan, &cache.plans[0].1));
    document
        .metadata
        .note_text
        .as_mut()
        .unwrap()
        .text
        .push_str(" changed-source");
    let edited_layout = layout_document(&document);
    let request = [super::PageSceneRequest::full_page(&edited_layout.pages[0])];
    let changed =
        cache.render_layout_page_scene_requests(&document, &request, &options, &fonts, &mut |_| {});
    assert!(changed[0].page.svg.contains("data:image/svg+xml;base64,"));
    assert_eq!(cache.plans.len(), 1);
    assert!(!super::Rc::ptr_eq(&first_plan, &cache.plans[0].1));
    assert!(cache.plans[0].1.text.text.ends_with(" changed-source"));

    let mut edited_layout = layout_document(&document);
    let object_index = edited_layout.pages[0]
        .body_text_slice()
        .unwrap()
        .object_index;
    let PageObjectContent::Element(PageElement::TextBox(inspection_text)) =
        &mut edited_layout.pages[0].page.objects[object_index].content
    else {
        panic!("expected the generated inspection text box");
    };
    inspection_text.text.push_str(" edited-layout");
    let request = [super::PageSceneRequest::full_page(&edited_layout.pages[0])];
    let edited =
        cache.render_layout_page_scene_requests(&document, &request, &options, &fonts, &mut |_| {});
    assert!(!edited[0].page.svg.contains("data:image/svg+xml;base64,"));

    let mut stale_document = Document {
        pages: document.pages.clone(),
        metadata: document.metadata.clone(),
    };
    stale_document
        .metadata
        .note_text
        .as_mut()
        .unwrap()
        .text
        .replace_range(..1, "x");
    let request = [super::PageSceneRequest::full_page(&layout.pages[0])];
    let stale = cache.render_layout_page_scene_requests(
        &stale_document,
        &request,
        &options,
        &fonts,
        &mut |_| {},
    );
    assert!(!stale[0].page.svg.contains("data:image/svg+xml;base64,"));
}

#[cfg(feature = "pdf")]
#[test]
fn overshooting_slice_keeps_canvas_tail_without_retaining_out_of_page_glyphs() {
    let mut document = preparation_document();
    // Disable the certified native page-line map, so the slice viewport is
    // the authority that keeps another physical page's text out.
    document.metadata.page_mode = Some(1);
    let layout = layout_document(&document);
    assert!(layout.pages.len() >= 2);
    let options = RenderOptions::default();
    let fonts = super::fonts::FontBook::default();
    let mut cache = super::DocumentTextCache::default();
    let requests = [
        super::PageSceneRequest::sliced(&layout.pages[0], 80, 40, true).unwrap(),
        super::PageSceneRequest::full_page(&layout.pages[0]),
        super::PageSceneRequest::full_page(&layout.pages[1]),
    ];
    let scenes = cache.render_layout_page_scene_requests(
        &document,
        &requests,
        &options,
        &fonts,
        &mut |_| {},
    );
    let glyph_keys = |scene: &super::RenderedScene| {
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

#[cfg(feature = "pdf")]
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
    let fonts = super::fonts::FontBook::default();
    let mut cache = super::DocumentTextCache::default();
    let requests = [
        super::PageSceneRequest::full_page(&layout.pages[0]),
        super::PageSceneRequest::sliced(&layout.pages[0], 30, 40, true).unwrap(),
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

#[cfg(feature = "pdf")]
fn view_box_numbers(root: roxmltree::Node<'_, '_>) -> Vec<f64> {
    root.attribute("viewBox")
        .unwrap()
        .split_whitespace()
        .map(|component| component.parse().unwrap())
        .collect()
}

#[cfg(feature = "pdf")]
fn number_attribute(node: roxmltree::Node<'_, '_>, name: &str) -> f64 {
    node.attribute(name).unwrap().parse().unwrap()
}

#[cfg(feature = "pdf")]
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

#[test]
fn body_preparation_invalidates_native_name_configuration_with_shared_database() {
    let mut document = preparation_document();
    let body = document.metadata.note_text.as_mut().unwrap();
    body.text = "AV To office".into();
    body.font_size = Some(17.0);
    let layout = layout_document(&document);
    let native_fonts = super::fonts::FontBook::default();
    let compatibility_fonts = super::fonts::FontBook::new(native_fonts.database());
    let equivalent_fonts = super::fonts::FontBook::new(native_fonts.database())
        .with_native_name_config(native_fonts.native_name_config().unwrap().clone());
    let options = RenderOptions::default();
    let cold = |fonts: &super::fonts::FontBook| {
        let mut cache = super::DocumentTextCache::default();
        let page = cache
            .render_layout_page_svg(&document, &layout, 0, &options, fonts)
            .unwrap();
        (page, super::Rc::clone(&cache.plans[0].1))
    };
    let has_native_facts = |plan: &super::PreparedBodyPlan| {
        plan.layout.lines[0].line.placements[0]
            .cluster
            .run
            .native_entries
            .as_ref()
            .is_some_and(|native| {
                native
                    .entry_facts_at_utf16(native.geometry().source_range_utf16().start)
                    .is_some()
            })
    };
    let (native_page, native_cold_plan) = cold(&native_fonts);
    let (compatibility_page, _) = cold(&compatibility_fonts);
    assert!(has_native_facts(&native_cold_plan));
    let positions = |svg: &str| {
        roxmltree::Document::parse(svg)
            .unwrap()
            .descendants()
            .filter(|node| node.has_tag_name("tspan"))
            .map(|node| node.attribute("x").map(str::to_owned))
            .collect::<Vec<_>>()
    };
    assert_ne!(
        positions(&native_page.svg),
        positions(&compatibility_page.svg)
    );

    let mut cache = super::DocumentTextCache::default();
    cache.render_layout_page_svg(&document, &layout, 0, &options, &native_fonts);
    let native_plan = super::Rc::clone(&cache.plans[0].1);
    cache.render_layout_page_svg(&document, &layout, 0, &options, &native_fonts.clone());
    assert!(super::Rc::ptr_eq(&native_plan, &cache.plans[0].1));
    let equivalent_warm = cache
        .render_layout_page_svg(&document, &layout, 0, &options, &equivalent_fonts)
        .unwrap();
    let (equivalent_cold, equivalent_cold_plan) = cold(&equivalent_fonts);
    assert_eq!(
        equivalent_warm.text_diagnostics,
        equivalent_cold.text_diagnostics
    );
    assert_eq!(equivalent_warm.svg, equivalent_cold.svg);
    assert!(!super::Rc::ptr_eq(&native_plan, &cache.plans[0].1));
    assert!(!has_native_facts(&equivalent_cold_plan));
    assert_eq!(
        has_native_facts(&cache.plans[0].1),
        has_native_facts(&equivalent_cold_plan)
    );
    let equivalent_plan = super::Rc::clone(&cache.plans[0].1);
    let rebuilt_fonts = super::fonts::FontBook::new(native_fonts.database())
        .with_native_name_config(native_fonts.native_name_config().unwrap().clone());
    cache.render_layout_page_svg(&document, &layout, 0, &options, &rebuilt_fonts);
    assert!(super::Rc::ptr_eq(&equivalent_plan, &cache.plans[0].1));

    let compatibility_warm = cache
        .render_layout_page_svg(&document, &layout, 0, &options, &compatibility_fonts)
        .unwrap();
    assert!(!super::Rc::ptr_eq(&equivalent_plan, &cache.plans[0].1));
    assert_eq!(compatibility_warm.svg, compatibility_page.svg);
    assert_eq!(
        compatibility_warm.text_diagnostics,
        compatibility_page.text_diagnostics
    );
    let compatibility_plan = super::Rc::clone(&cache.plans[0].1);
    let native_warm = cache
        .render_layout_page_svg(&document, &layout, 0, &options, &native_fonts)
        .unwrap();
    assert!(!super::Rc::ptr_eq(&compatibility_plan, &cache.plans[0].1));
    assert_eq!(native_warm.svg, native_page.svg);
    assert_eq!(native_warm.text_diagnostics, native_page.text_diagnostics);
    assert_eq!(
        has_native_facts(&cache.plans[0].1),
        has_native_facts(&native_cold_plan)
    );
}

#[test]
fn body_preparation_keeps_distinct_capture_windows_and_themes_bounded() {
    let mut document = preparation_document();
    let fonts = super::fonts::FontBook::default();
    let options = RenderOptions::default();
    let mut cache = super::DocumentTextCache::default();
    for (index, page) in document.pages.iter_mut().enumerate() {
        let gray = (index * 70) as u8;
        page.background_color = Some(Color {
            r: gray,
            g: gray,
            b: gray,
        });
    }
    let layout = layout_document(&document);
    for index in 0..layout.pages.len() {
        cache.render_layout_page_svg(&document, &layout, index, &options, &fonts);
        assert_eq!(
            cache.plans.len(),
            (index + 1).min(super::BODY_PLAN_CACHE_CAPACITY)
        );
    }
    let source = document.metadata.note_text.as_mut().unwrap();
    source.text_sections = (0..4)
        .map(|index| crate::RichTextSection {
            start_utf16: index * 40,
            length_utf16: 40,
        })
        .collect();
    let layout = layout_document(&document);
    for index in 0..layout.pages.len() {
        cache.render_layout_page_svg(&document, &layout, index, &options, &fonts);
        assert_eq!(
            cache.plans.len(),
            (index + 1).min(super::BODY_PLAN_CACHE_CAPACITY)
        );
        assert_eq!(cache.plans.last().unwrap().0.last_page_index, index);
    }
}

#[test]
fn body_preparation_reuses_unchanged_nan_and_invalidates_changed_nan() {
    let mut document = preparation_document();
    document.metadata.note_text.as_mut().unwrap().font_size = Some(f32::from_bits(0x7fc00001));
    let fonts = super::fonts::FontBook::default();
    let options = RenderOptions::default();
    let layout = layout_document(&document);
    let mut cache = super::DocumentTextCache::default();
    cache.render_layout_page_svg(&document, &layout, 0, &options, &fonts);
    let plan = super::Rc::clone(&cache.plans[0].1);
    cache.render_layout_page_replay_svg(&document, &layout, 1, &options, &fonts);
    assert!(super::Rc::ptr_eq(&plan, &cache.plans[0].1));
    document.metadata.note_text.as_mut().unwrap().font_size = Some(f32::from_bits(0x7fc00002));
    cache.render_layout_page_svg(&document, &layout, 0, &options, &fonts);
    assert!(cache.plans.is_empty());
    let layout = layout_document(&document);
    cache.render_layout_page_svg(&document, &layout, 0, &options, &fonts);
    assert!(!super::Rc::ptr_eq(&plan, &cache.plans[0].1));
}

#[test]
fn collapsed_native_clone_keeps_source_without_stale_code_artwork() {
    let fixture = |padding: u32| {
        let mut body = theme_test_text();
        body.bbox = BoundingBox::default();
        body.text = "A\u{fffc}".into();
        body.object_spans.push(crate::RichTextObjectSpan {
            object_type: crate::ObjectType::CodeBlock,
            object_data: Vec::new(),
            content: Some(crate::RichTextObjectContent::CodeBlock(Box::new(
                crate::RichTextCodeBlock {
                    bbox: BoundingBox {
                        x_min: 0.0,
                        y_min: 0.0,
                        x_max: 1.0,
                        y_max: 20.0,
                    },
                    rotation_degrees: None,
                    title: None,
                    body: None,
                },
            ))),
            text_index_utf16: 1,
            layout_option: crate::ObjectSpanLayoutOption::Inline,
            layout_constraint: crate::ObjectSpanLayoutConstraint::Normal,
        });
        Document {
            pages: vec![Page {
                uuid: "collapsed-clone".into(),
                width: 2 * padding + 100,
                height: 500,
                content_bbox: BoundingBox::default(),
                background_color: None,
                template: None,
                background: Default::default(),
                objects: Vec::new(),
            }],
            metadata: DocumentMetadata {
                note_text: Some(body),
                page_mode: Some(0),
                default_page_dimensions: Some((360, 500)),
                orientation: Some(0),
                flow_page_padding: Some((padding, 0)),
                ..Default::default()
            },
        }
    };
    for padding in [0, 16_777_216] {
        let document = fixture(padding);
        let layout = layout_document(&document);
        for rendered in [
            render_layout_page_svg(&document, &layout, 0, &Default::default()).unwrap(),
            super::render_layout_page_replay_svg(&document, &layout, 0, &Default::default())
                .unwrap(),
        ] {
            let xml = roxmltree::Document::parse(&rendered.svg).unwrap();
            let source = xml
                .descendants()
                .filter(|node| node.has_tag_name("tspan"))
                .filter_map(|node| node.text())
                .collect::<String>();
            let artwork = xml
                .descendants()
                .any(|node| node.attribute("data-sdocx-object") == Some("code-block"));
            if padding == 0 {
                assert_eq!(source, "A");
                assert!(artwork);
                assert!(rendered.object_diagnostics.is_empty());
            } else {
                assert_eq!(source, "A\u{fffc}");
                assert!(!artwork);
                assert!(
                    rendered
                        .object_diagnostics
                        .iter()
                        .any(|issue| issue.anchor_utf16 == 1
                            && issue.kind == crate::ObjectDiagnosticKind::InvalidBounds)
                );
            }
        }
    }
}

#[test]
fn explicit_ink_and_text_adapt_together_and_honor_compatibility() {
    for (compatible, background, foreground) in
        [(true, "#252525", "#ffffff"), (false, "#fcfcfc", "#000000")]
    {
        let mut page = page_with_uncolored_stroke();
        page.background_color = Some(Color {
            r: 252,
            g: 252,
            b: 252,
        });
        page.strokes_mut().next().unwrap().color = Some(Color { r: 0, g: 0, b: 0 });
        page.objects
            .push(PageElement::TextBox(theme_test_text()).into());
        let mut doc = document(page);
        doc.metadata.dark_mode_compatibility = Some(compatible);
        let options = RenderOptions {
            color_mode: RenderColorMode::Dark,
            ..Default::default()
        };
        let svg = render_document_svg(&doc, &options).remove(0).svg;
        let xml = roxmltree::Document::parse(&svg).unwrap();
        assert!(
            xml.descendants()
                .any(|n| n.has_tag_name("rect") && n.attribute("fill") == Some(background))
        );
        assert!(
            xml.descendants()
                .any(|n| n.attribute("stroke") == Some(foreground))
        );
        assert!(
            xml.descendants()
                .any(|n| n.has_tag_name("tspan") && n.attribute("fill") == Some(foreground))
        );
        let theme = super::RenderTheme::resolve(&doc.pages[0], &doc.metadata, options.color_mode);
        assert_eq!(
            super::shape_paint(&crate::ShapePaint::Solid(0x80000000), theme),
            (foreground.into(), 128. / 255.)
        );
    }
}

#[test]
fn dark_mode_keeps_black_text_on_a_white_highlight() {
    let mut page = page_with_uncolored_stroke();
    let mut text = theme_test_text();
    text.highlight_color = Some(Color {
        r: 255,
        g: 255,
        b: 255,
    });
    page.objects.push(PageElement::TextBox(text).into());
    let svg = render_document_svg(
        &document(page),
        &RenderOptions {
            color_mode: RenderColorMode::Dark,
            ..Default::default()
        },
    )
    .remove(0)
    .svg;
    let xml = roxmltree::Document::parse(&svg).unwrap();
    assert!(
        xml.descendants()
            .any(|n| n.has_tag_name("tspan") && n.attribute("fill") == Some("#000000"))
    );
    assert!(
        xml.descendants()
            .any(|n| n.has_tag_name("rect") && n.attribute("fill") == Some("#ffffff"))
    );
}

#[test]
fn light_mode_adapts_white_ink_when_dark_paper_changes_to_light() {
    let mut page = page_with_uncolored_stroke();
    page.background_color = Some(Color {
        r: 37,
        g: 37,
        b: 37,
    });
    page.strokes_mut().next().unwrap().color = Some(Color {
        r: 255,
        g: 255,
        b: 255,
    });
    let mut text = theme_test_text();
    text.color = page.strokes().next().unwrap().color;
    page.objects.push(PageElement::TextBox(text).into());
    let doc = document(page);
    for (mode, ink) in [
        (RenderColorMode::Auto, "#ffffff"),
        (RenderColorMode::Light, "#000000"),
    ] {
        let svg = render_document_svg(
            &doc,
            &RenderOptions {
                color_mode: mode,
                ..Default::default()
            },
        )
        .remove(0)
        .svg;
        let xml = roxmltree::Document::parse(&svg).unwrap();
        assert!(
            xml.descendants()
                .any(|n| n.attribute("stroke") == Some(ink))
        );
        assert!(
            xml.descendants()
                .any(|n| n.has_tag_name("tspan") && n.attribute("fill") == Some(ink))
        );
    }
}

#[test]
fn light_page_text_adapts_to_a_dark_local_highlight() {
    let mut page = page_with_uncolored_stroke();
    let mut text = theme_test_text();
    text.highlight_color = Some(Color { r: 0, g: 0, b: 0 });
    page.objects.push(PageElement::TextBox(text).into());
    let svg = render_document_svg(&document(page), &RenderOptions::default())
        .remove(0)
        .svg;
    let xml = roxmltree::Document::parse(&svg).unwrap();
    assert!(
        xml.descendants()
            .any(|n| n.has_tag_name("tspan") && n.attribute("fill") == Some("#ffffff"))
    );
}

#[test]
fn cell_text_uses_its_own_surface_and_inherited_paper_stays_custom() {
    let mut page = page_with_uncolored_stroke();
    page.background_color = Some(Color {
        r: 20,
        g: 30,
        b: 40,
    });
    let theme =
        super::RenderTheme::resolve(&page, &DocumentMetadata::default(), RenderColorMode::Auto);
    let mut cell = crate::RichTextTableCell {
        border: None,
        metadata: Default::default(),
        column_index: 0,
        row_span: 1,
        column_span: 1,
        background_color: 0xff000000,
        has_own_background_color: true,
        bbox: BoundingBox::default(),
        editable: false,
        content: theme_test_text(),
    };
    let table = super::table::tests::grid(&[10.0], &[20.0]);
    let fill = super::table::CellFill::resolve(&table.style, 0, &cell, theme);
    assert_eq!(
        super::StyledText::new(
            &cell.content,
            super::TextContext::Flow,
            super::TextSettings::from_document(&DocumentMetadata::default())
        )
        .style_at(0, fill.theme(theme), None)
        .color,
        "#000000"
    );
    cell.has_own_background_color = false;
    assert_eq!(
        super::table::CellFill::resolve(&table.style, 0, &cell, theme)
            .theme(theme)
            .background(),
        page.background_color.unwrap()
    );
    assert_eq!(
        super::StyledText::new(
            &cell.content,
            super::TextContext::Flow,
            super::TextSettings::from_document(&DocumentMetadata::default())
        )
        .style_at(0, theme, None)
        .color,
        "#ffffff"
    );
}

#[test]
fn clamps_pressure_while_rendering_strokes() {
    let mut page = page_with_uncolored_stroke();
    page.strokes_mut().next().unwrap().pressures = vec![f64::MAX, f64::MAX];
    let pages = render_document_svg(&document(page), &RenderOptions::default());

    assert!(pages[0].svg.contains(r#"stroke-width="0.80""#));
    assert!(!pages[0].svg.contains("inf"));
}

#[test]
fn dark_mode_makes_compatibility_text_visible() {
    let mut page = page_with_uncolored_stroke();
    page.clear_strokes();
    page.objects.push(
        PageElement::TextBox(RichTextBox {
            text_area_type: None,
            bbox: BoundingBox::default(),
            rotation_degrees: None,
            text: "visible body text".into(),
            color: Some(Color {
                r: 0x25,
                g: 0x25,
                b: 0x25,
            }),
            highlight_color: None,
            underline: false,
            font_size: None,
            runs: Vec::new(),
            spans: Vec::new(),
            paragraphs: Vec::new(),
            object_spans: Vec::new(),
            text_sections: Vec::new(),
            margins: None,
            gravity: None,
        })
        .into(),
    );
    let pages = render_document_svg(
        &document(page),
        &RenderOptions {
            color_mode: RenderColorMode::Dark,
            ..Default::default()
        },
    );

    let xml = roxmltree::Document::parse(&pages[0].svg).unwrap();
    assert!(xml.descendants().any(|node| node.has_tag_name("text")
        && node.attribute("x") == Some("48.00")
        && node.attribute("y") == Some("51.00")));
    assert!(pages[0].svg.contains(r##"<tspan fill="#dadada""##));
    assert!(!pages[0].svg.contains(r##"<tspan fill="#252525""##));
}

#[test]
fn renders_hyperlink_color_and_target_from_sdk_span() {
    let target = "https://example.com/markdown-test";
    let mut payload = Vec::new();
    payload.extend_from_slice(&3_u32.to_le_bytes());
    payload.extend_from_slice(&0_u32.to_le_bytes());
    payload.extend_from_slice(&(target.encode_utf16().count() as u32).to_le_bytes());
    payload.extend(target.encode_utf16().flat_map(u16::to_le_bytes));
    let mut page = page_with_uncolored_stroke();
    page.width = 1080;
    page.clear_strokes();
    page.objects.push(
        PageElement::TextBox(RichTextBox {
            text_area_type: None,
            bbox: BoundingBox::default(),
            rotation_degrees: None,
            text: "Example link".into(),
            color: None,
            highlight_color: None,
            underline: false,
            font_size: Some(15.0),
            runs: Vec::new(),
            spans: vec![RichTextSpan {
                kind: RichTextSpanType::Hyperlink,
                start_utf16: 0,
                end_utf16: 12,
                interval_type: crate::SpanIntervalType::from(0),
                payload,
            }],
            paragraphs: Vec::new(),
            object_spans: Vec::new(),
            text_sections: Vec::new(),
            margins: None,
            gravity: None,
        })
        .into(),
    );
    let pages = render_document_svg(&document(page), &RenderOptions::default());

    assert!(
        pages[0]
            .svg
            .contains(r##"<a href="https://example.com/markdown-test">"##)
    );
    assert!(pages[0].svg.contains(r##"fill="#0054ff""##));
    let xml = roxmltree::Document::parse(&pages[0].svg).unwrap();
    assert!(
        xml.descendants()
            .any(|node| node.has_tag_name("rect") && node.attribute("fill") == Some("#0054ff"))
    );
}

#[test]
fn allows_only_safe_svg_hyperlink_targets() {
    for target in [
        "https://example.com/note",
        "HTTP://example.com/note",
        "mailto:notes@example.com",
        "tel:+15551234567",
        "/notes/one",
        "./notes/one",
        "../notes/one",
        "notes/one?mode=preview#section",
        "#section",
        "?page=2",
    ] {
        assert_eq!(
            sanitize_hyperlink_target(target.to_string()).as_deref(),
            Some(target),
            "expected {target:?} to remain linkable"
        );
    }

    for target in [
        "javascript:alert(1)",
        "JaVaScRiPt:alert(1)",
        "data:text/html,unsafe",
        "file:///tmp/note",
        "blob:https://example.com/id",
        "//example.com/note",
        r"\\example.com\note",
        "https://example.com/line\nfeed",
    ] {
        assert_eq!(
            sanitize_hyperlink_target(target.to_string()),
            None,
            "expected {target:?} to be stripped"
        );
    }

    assert_eq!(
        sanitize_hyperlink_target("  https://example.com/note  ".to_string()).as_deref(),
        Some("https://example.com/note")
    );
}

fn marker(top_layer: bool, x: f64) -> Stroke {
    Stroke {
        rendering: Some(StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.Marker2".into()),
            advanced_settings: Some("2;".into()),
            tool_type_raw: 2,
            properties: StrokeProperties {
                compressed: false,
                replay_only: false,
                stylus_channels: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: top_layer,
                alpha_lock: false,
                binary_added: true,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: StrokeStyle {
                color_argb: Some(0x80ff_ee00),
                pen_size: Some(8.),
                ..StrokeStyle::default()
            },
        }),
        bbox: BoundingBox::default(),
        // Saved Drawing requires two source events even for a stationary tap.
        points: vec![Point { x, y: 20. }; 2],
        pressures: vec![0.4; 2],
        timestamps: vec![],
        tilts: vec![],
        orientations: vec![],
        color: Some(Color {
            r: 255,
            g: 238,
            b: 0,
        }),
        pen_width: 8.,
    }
}

#[test]
fn top_layer_marker_is_one_darken_batch_after_text() {
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![marker(false, 10.).into(), marker(true, 40.).into()];
    page.objects.push(
        PageElement::TextBox(RichTextBox {
            text_area_type: None,
            bbox: BoundingBox {
                x_min: 4.,
                y_min: 4.,
                x_max: 80.,
                y_max: 40.,
            },
            rotation_degrees: None,
            text: "under the highlighter".into(),
            color: Some(Color { r: 0, g: 0, b: 0 }),
            highlight_color: None,
            underline: false,
            font_size: Some(12.),
            runs: Vec::new(),
            spans: Vec::new(),
            paragraphs: Vec::new(),
            object_spans: Vec::new(),
            text_sections: Vec::new(),
            margins: None,
            gravity: None,
        })
        .into(),
    );
    let svg = render_document_svg(&document(page), &RenderOptions::default())[0]
        .svg
        .clone();
    let xml = roxmltree::Document::parse(&svg).unwrap();
    let text = xml
        .descendants()
        .filter(|node| node.has_tag_name("tspan"))
        .filter_map(|node| node.text())
        .collect::<String>();
    assert_eq!(text, "under the highlighter");
    let text_at = svg.find("<text").unwrap();
    let group_at = svg.find(r#"<g style="mix-blend-mode:darken">"#).unwrap();
    assert!(text_at < group_at);
    assert_eq!(svg.matches(r#"mix-blend-mode:darken"#).count(), 1);
    let body = &svg[..group_at];
    let batch = &svg[group_at..];
    assert_eq!(body.matches("fill-opacity=\"0.5020\"").count(), 1);
    assert_eq!(batch.matches("fill-opacity=\"0.5020\"").count(), 1);
    assert!(body.contains("M6,20"));
    assert!(batch.contains("M36,20"));
    assert!(!batch.contains("M6,20"));
}

#[test]
fn top_layer_marker_darkens_covered_ink_and_leaves_bare_paper() {
    let mut page = page_with_uncolored_stroke();
    page.width = 32;
    page.height = 32;
    page.background_color = Some(Color {
        r: 255,
        g: 255,
        b: 255,
    });
    let mut red = marker(false, 16.);
    red.rendering.as_mut().unwrap().pen_name = None;
    red.rendering.as_mut().unwrap().advanced_settings = None;
    red.points = vec![Point { x: 16., y: 16. }, Point { x: 17., y: 16. }];
    red.color = Some(Color { r: 255, g: 0, b: 0 });
    red.pen_width = 30.;
    red.pressures.clear();
    let mut cyan = marker(true, 16.);
    cyan.points = vec![Point { x: 16., y: 16. }; 2];
    cyan.rendering.as_mut().unwrap().style.color_argb = Some(0xff00_ffff);
    cyan.color = Some(Color {
        r: 0,
        g: 255,
        b: 255,
    });
    page.objects = vec![red.into(), cyan.into()];
    page.clear_elements();
    let svg = &render_document_svg(&document(page), &RenderOptions::default())[0].svg;
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(32, 32).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let pixel = |x, y| {
        let p = pixmap.pixel(x, y).unwrap();
        (p.red(), p.green(), p.blue())
    };
    assert_eq!(pixel(0, 0), (255, 255, 255), "bare paper");
    assert_eq!(pixel(16, 16), (0, 0, 0), "cyan over red darkens to black");
}
#[test]
fn dark_paper_highlighter_is_visible_and_preserves_white_ink() {
    let mut page = page_with_uncolored_stroke();
    page.background_color = Some(Color { r: 0, g: 0, b: 0 });
    page.width = 40;
    page.height = 40;
    page.strokes_mut().next().unwrap().points =
        vec![Point { x: 24., y: 18. }, Point { x: 24., y: 22. }];
    page.strokes_mut().next().unwrap().color = Some(Color {
        r: 255,
        g: 255,
        b: 255,
    });
    page.strokes_mut().next().unwrap().pen_width = 10.;
    page.objects
        .extend([marker(true, 12.).into(), marker(true, 24.).into()]);
    let doc = document(page);
    let layout = layout_document(&doc);
    let options = RenderOptions::default();
    let normal = render_document_svg(&doc, &options).remove(0);
    let replay = super::render_layout_page_replay_svg(&doc, &layout, 0, &options).unwrap();
    let mut pixels = Vec::new();
    for rendered in [&normal, &replay] {
        assert!(!rendered.svg.contains("<image"));
        assert!(!rendered.svg.contains("<filter"));
        let tree = resvg::usvg::Tree::from_str(&rendered.svg, &Default::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(40, 40).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        let yellow = pixmap.pixel(12, 20).unwrap();
        assert!(yellow.red() > 100 && yellow.green() > 100 && yellow.blue() == 0);
        let white = pixmap.pixel(24, 20).unwrap();
        assert_eq!((white.red(), white.green(), white.blue()), (255, 255, 255));
        pixels.push(pixmap.data().to_vec());
    }
    assert_eq!(pixels[0], pixels[1]);
    #[cfg(feature = "pdf")]
    {
        let bytes = crate::render_svg_pages_pdf(&[normal], &crate::PdfOptions::default()).unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let mut lighten = false;
        for object in pdf.objects.values() {
            let dict = match object {
                lopdf::Object::Dictionary(dict) => dict,
                lopdf::Object::Stream(stream) => &stream.dict,
                _ => continue,
            };
            assert_ne!(
                dict.get(b"Subtype").and_then(lopdf::Object::as_name).ok(),
                Some(b"Image".as_slice())
            );
            lighten |= dict.get(b"BM").and_then(lopdf::Object::as_name).ok()
                == Some(b"Lighten".as_slice());
        }
        assert!(lighten);
    }
}
