use super::*;

#[test]
fn v1_fixed_width_fallback_saved_paint_public_exports() {
    for color in [0xff33_6699u32, 0x80d0_4721, 0x20a0_30e0, 0x0019_aa44] {
        let mut stroke = sample_stroke(None);
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.properties.fixed_width = true;
        rendering.style.fixed_width = Some(6.);
        rendering.style.color_argb = Some(color);
        stroke.color = None;
        for mode in [crate::RenderColorMode::Light, crate::RenderColorMode::Dark] {
            let page = crate::Page {
                uuid: "fallback".into(),
                width: 128,
                height: 64,
                content_bbox: BoundingBox::default(),
                background_color: None,
                template: None,
                background: Default::default(),
                objects: vec![stroke.clone().into()],
            };
            let doc = crate::Document {
                pages: vec![page],
                metadata: Default::default(),
            };
            let options = crate::RenderOptions {
                color_mode: mode,
                ..Default::default()
            };
            let svg = crate::render_document_svg(&doc, &options).remove(0).svg;
            let expected_color = match (color, mode) {
                (0xff33_6699, _) => "#336699",
                (0x80d0_4721, _) => "#d04721",
                (0x20a0_30e0, _) => "#a030e0",
                (0x0019_aa44, crate::RenderColorMode::Light) => "#19aa44",
                (0x0019_aa44, crate::RenderColorMode::Dark) => "#55e680",
                _ => panic!("unexpected native color or mode"),
            };
            let expected_opacity = f64::from((color >> 24) as u8) / 255.0;
            assert!(svg.contains(expected_color), "{svg}");
            if expected_opacity < 1.0 {
                assert!(
                    svg.contains(&format!("opacity=\"{}\"", expected_opacity)),
                    "{svg}"
                );
            }
            let pdf =
                crate::render_document_pdf(&doc, &options, &crate::PdfOptions::default()).unwrap();
            let pdf = lopdf::Document::load_mem(&pdf).unwrap();
            let rgb = [
                u8::from_str_radix(&expected_color[1..3], 16).unwrap(),
                u8::from_str_radix(&expected_color[3..5], 16).unwrap(),
                u8::from_str_radix(&expected_color[5..7], 16).unwrap(),
            ];
            let has_rgb = pdf
                .objects
                .values()
                .filter_map(|o| o.as_stream().ok())
                .any(|stream| {
                    let Ok(bytes) = stream.decompressed_content() else {
                        return false;
                    };
                    let Ok(content) = lopdf::content::Content::decode(&bytes) else {
                        return false;
                    };
                    content.operations.iter().any(|op| {
                        matches!(op.operator.as_str(), "rg" | "RG")
                            && op.operands.len() == 3
                            && op.operands.iter().zip(rgb).all(|(v, channel)| {
                                let value = match v {
                                    lopdf::Object::Real(value) => f64::from(*value),
                                    lopdf::Object::Integer(value) => *value as f64,
                                    _ => return false,
                                };
                                (value - f64::from(channel) / 255.0).abs() < 0.0001
                            })
                    })
                });
            assert!(has_rgb, "missing PDF RGB {expected_color}");
            let has_alpha = pdf
                .objects
                .values()
                .filter_map(|o| o.as_dict().ok())
                .any(|d| {
                    [b"ca".as_slice(), b"CA".as_slice()].iter().any(|key| {
                        d.get(key)
                            .ok()
                            .and_then(|v| v.as_float().ok())
                            .is_some_and(|v| (f64::from(v) - expected_opacity).abs() < 0.00001)
                    })
                });
            assert!(
                expected_opacity == 1.0 || has_alpha,
                "missing PDF alpha {}",
                expected_opacity
            );
        }
    }
}

#[test]
fn unsupported_fixed_width_tools_and_settings_fall_back_to_default_paint() {
    for (tool, setting) in [
        (3, None),
        (5, None),
        (1, Some("4;")),
        (1, Some("unsupported")),
    ] {
        let mut stroke = sample_stroke(setting);
        let r = stroke.rendering.as_mut().unwrap();
        r.properties.fixed_width = true;
        r.style.fixed_width = Some(6.);
        r.style.color_argb = Some(0x8033_6699);
        r.tool_type_raw = tool;
        assert_eq!(crate::ink::saved_inkpen_argb(&stroke), None);
        let prepared = crate::prepare_stroke(&stroke, false);
        assert_eq!(prepared.opacity, 1.0);
        assert_eq!(prepared.color, "#1a1a1a");
    }
}
