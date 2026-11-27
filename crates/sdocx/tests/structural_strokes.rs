mod support;

use support::{archive, object, page, page_with_current_layer};

use sdocx::{Color, Error, PageObjectContent, ParseLimits, ParseOptions, Point};

// Small synthetic WDoc records built from the native serializer contract.
// These intentionally contain short strokes, unusual masks, children and
// multiple layers that the former fixed-offset walker could not traverse.
fn frame(kind: i16, properties: u16, fields: u32, fixed: &[u8], flexible: &[u8]) -> Vec<u8> {
    let offset = 18 + fixed.len();
    let mut data = Vec::new();
    data.extend_from_slice(&((offset + flexible.len()) as u32).to_le_bytes());
    data.extend_from_slice(&kind.to_le_bytes());
    data.extend_from_slice(&(offset as u32).to_le_bytes());
    data.push(2);
    data.extend_from_slice(&properties.to_le_bytes());
    data.push(4);
    data.extend_from_slice(&fields.to_le_bytes());
    data.extend_from_slice(fixed);
    data.extend_from_slice(flexible);
    data
}

fn base() -> Vec<u8> {
    base_with_extensions(None, &[], &[0; 16])
}

fn base_with_extensions(rotation: Option<f32>, fixed_tail: &[u8], flexible_tail: &[u8]) -> Vec<u8> {
    let mut fixed = 5500_u32.to_le_bytes().to_vec();
    fixed.extend_from_slice(&36_u16.to_le_bytes());
    fixed.extend_from_slice(b"00000000-0000-0000-0000-000000000001");
    fixed.extend_from_slice(&1234_i64.to_le_bytes());
    for value in [10.0_f64, 17.0, 312.0, 21.0] {
        fixed.extend_from_slice(&value.to_le_bytes());
    }
    fixed.extend_from_slice(&0_i32.to_le_bytes());
    fixed.push(0);
    fixed.extend_from_slice(fixed_tail);
    let mut flexible = Vec::new();
    if let Some(rotation) = rotation {
        flexible.extend_from_slice(&rotation.to_le_bytes());
    }
    flexible.extend_from_slice(flexible_tail);
    frame(
        0,
        1 << 3,
        0x6000 | u32::from(rotation.is_some()),
        &fixed,
        &flexible,
    )
}

fn stroke(properties: u16, count: u16, channels: &[u8], fields: u32, style: &[u8]) -> Vec<u8> {
    let mut fixed = count.to_le_bytes().to_vec();
    fixed.extend_from_slice(channels);
    fixed.extend_from_slice(&[1, 0]); // native tool/input type
    let mut data = base();
    data.extend(frame(1, properties, fields, &fixed, style));
    data
}

fn compressed(stylus: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&10.0_f64.to_le_bytes());
    bytes.extend_from_slice(&20.0_f64.to_le_bytes());
    bytes.extend_from_slice(&[0x90, 0x25, 0x48, 0x80, 0x20, 0, 0x40, 0]);
    bytes.extend_from_slice(&0.25_f32.to_le_bytes());
    bytes.extend_from_slice(&[0, 2, 0, 0x81]);
    bytes.extend_from_slice(&1000_i32.to_le_bytes());
    bytes.extend_from_slice(&[5, 0, 0xff, 0xff]);
    if stylus {
        bytes.extend_from_slice(&0.5_f32.to_le_bytes());
        bytes.extend_from_slice(&[0, 4, 0, 0x82]);
        bytes.extend_from_slice(&(-1.0_f32).to_le_bytes());
        bytes.extend_from_slice(&[0, 0x82, 0, 1]);
    }
    bytes
}

fn single(payload: &[u8]) -> Vec<u8> {
    archive(&page(&[vec![object(1, payload, &[])]], 0, &[]))
}

#[test]
fn hidden_strokes_and_containers_keep_their_records_without_visible_content() {
    let visible = stroke(1, 3, &compressed(false), 0, &[]);
    let mut hidden = visible.clone();
    hidden[11] &= !(1 << 3);
    let visible_child = object(1, &visible, &[]);
    let hidden_child = object(1, &hidden, &[]);
    let raw = page(
        &[vec![
            hidden_child.clone(),
            object(4, &hidden, std::slice::from_ref(&visible_child)),
            object(4, &base(), &[hidden_child, visible_child]),
        ]],
        0,
        &[],
    );
    let bytes = archive(&raw);
    let parsed = sdocx::parse_bytes_detailed(&bytes).unwrap();
    assert_eq!(parsed.document.pages[0].strokes().count(), 1);
    let objects = &parsed.stored_pages[0].page.layers.layers[0].objects;
    assert_eq!(objects.len(), 3);
    assert_eq!(objects[0].payload(&raw).unwrap(), hidden);
    assert!(!objects[0].base_metadata(&raw).unwrap().visible);
    assert_eq!(objects[1].children.len(), 1);
    assert_eq!(objects[1].children[0].payload(&raw).unwrap(), visible);
    assert_eq!(objects[2].children.len(), 2);
    let semantic = &parsed.document.pages[0].objects;
    assert_eq!(semantic.len(), 1);
    assert_eq!(semantic[0].source_offset, Some(objects[2].payload_offset));
    let PageObjectContent::Container(children) = &semantic[0].content else {
        panic!("visible container boundary was lost");
    };
    assert_eq!(children.len(), 1);
    assert_eq!(
        children[0].source_offset,
        Some(objects[2].children[1].payload_offset)
    );
    assert!(matches!(children[0].content, PageObjectContent::Stroke(_)));
    assert_eq!(
        parsed
            .report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == sdocx::DiagnosticCode::UnsupportedObjectType)
            .count(),
        0
    );
    let options = ParseOptions {
        limits: ParseLimits {
            max_strokes_per_page: 3,
            ..ParseLimits::default()
        },
        ..Default::default()
    };
    assert!(matches!(
        sdocx::parse_bytes_with_options(&bytes, &options),
        Err(Error::LimitExceeded {
            resource: "strokes per page",
            limit: 3,
            actual: 4,
        })
    ));
}

#[test]
fn unknown_objects_do_not_infer_child_visibility_from_a_common_looking_payload() {
    let child = object(1, &stroke(1, 3, &compressed(false), 0, &[]), &[]);
    let mut hidden = base();
    hidden[11] = 0;
    let raw = page(&[vec![object(250, &hidden, &[child])]], 0, &[]);
    let parsed = sdocx::parse_bytes_detailed(&archive(&raw)).unwrap();
    assert_eq!(parsed.document.pages[0].strokes().count(), 1);
    assert!(
        parsed
            .report
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code == sdocx::DiagnosticCode::UnknownObjectType })
    );
}

#[test]
fn unreadable_base_metadata_still_reaches_the_supported_object_decoder() {
    for payload in [Vec::new(), vec![0; 32], frame(0, 0, 0, &[], &[])] {
        assert!(matches!(
            sdocx::parse_bytes(&single(&payload)),
            Err(Error::Format(_))
        ));
    }
}

#[test]
fn page_stroke_reuse_preserves_decoder_error_context_and_payload_offsets() {
    let valid = stroke(1, 3, &compressed(false), 0, &[]);
    let base_size = base().len();
    let mut truncated_tail = valid.clone();
    truncated_tail.push(0);
    let mut truncated_second_extension = valid.clone();
    truncated_second_extension.extend(frame(123, 0, 0, &[], &[]));
    let second_extension_offset = truncated_second_extension.len();
    truncated_second_extension.push(0);
    for (payload, offset, remaining) in [
        (Vec::new(), 0, 0),
        (base(), base_size, 0),
        (truncated_tail, valid.len(), 1),
        (truncated_second_extension, second_extension_offset, 1),
    ] {
        let raw = page(&[vec![object(1, &payload, &[])]], 0, &[]);
        let stored = sdocx::parse_stored_page_bytes(&raw).unwrap();
        let record = &stored.layers.layers[0].objects[0];
        let direct = record
            .decode_stroke(&raw, &ParseLimits::default())
            .unwrap_err();
        assert_eq!(
            direct.to_string(),
            format!(
                "format error: stroke object: truncated frame size at offset 0x{offset:x} (need 4 bytes, have {remaining})",
            )
        );
        let parsed = sdocx::parse_bytes(&archive(&raw)).unwrap_err();
        assert_eq!(
            parsed.to_string(),
            format!(
                "format error: page page: stroke at 0x{:x}: {}",
                record.payload_offset,
                direct.to_string().strip_prefix("format error: ").unwrap(),
            )
        );
    }
}

#[test]
fn hidden_malformed_strokes_skip_their_entire_subtree() {
    let mut hidden = base();
    hidden[11] &= !(1 << 3);
    let raw = page(&[vec![object(1, &hidden, &[object(1, &[], &[])])]], 0, &[]);
    let parsed = sdocx::parse_bytes_detailed(&archive(&raw)).unwrap();
    assert!(parsed.document.pages[0].objects.is_empty());
    assert_eq!(
        parsed.stored_pages[0].page.layers.layers[0].objects[0]
            .children
            .len(),
        1
    );
}

#[test]
fn malformed_child_precedes_parent_stroke_render_layer_resolution() {
    let mut parent = stroke(1, 3, &compressed(false), 0, &[]);
    parent[14..18].copy_from_slice(&(0x6000_u32 | (1 << 21)).to_le_bytes());
    let without_child = sdocx::parse_bytes(&single(&parent)).unwrap_err();
    assert!(without_child.to_string().contains("render layer ID"));
    let raw = page(&[vec![object(1, &parent, &[object(1, &[], &[])])]], 0, &[]);
    let stored = sdocx::parse_stored_page_bytes(&raw).unwrap();
    let child_offset = stored.layers.layers[0].objects[0].children[0].payload_offset;
    let error = sdocx::parse_bytes(&archive(&raw)).unwrap_err();
    assert!(error.to_string().contains(&format!(
        "stroke at 0x{child_offset:x}: stroke object: truncated frame size at offset 0x0"
    )));
}

#[test]
fn short_strokes_use_the_declared_count_and_property_selected_channels() {
    for properties in [0x25, 0x05, 0x65, 0x425] {
        let data = single(&stroke(properties, 3, &compressed(true), 0, &[]));
        let doc = sdocx::parse_bytes(&data).unwrap();
        let stroke = doc.pages[0].strokes().next().unwrap();
        assert_eq!(
            stroke.points,
            [
                Point { x: 10.0, y: 20.0 },
                Point { x: 310.5, y: 17.75 },
                Point { x: 311.5, y: 19.75 },
            ]
        );
        assert_eq!(stroke.pressures, [0.25, 0.375, 0.3125]);
        assert_eq!(stroke.timestamps, [1000, 1005, 66540]);
        assert_eq!(stroke.tilts, [0.5, 0.75, 0.625]);
        assert_eq!(stroke.orientations, [-1.0, -1.125, -1.0625]);
    }
}

#[test]
fn retains_every_layer_and_decodes_current_layer_children_without_scanning_unknown_payloads() {
    let payload = stroke(1, 3, &compressed(false), 0, &[]);
    let child = object(1, &payload, &[]);
    let tree = object(4, b"container payload", std::slice::from_ref(&child));
    // An unknown object's payload deliberately contains a valid-looking stroke.
    let unknown = object(250, &payload, &[]);
    let bytes = archive(&page(&[vec![unknown, tree], vec![child]], 0, &[]));
    let parsed = sdocx::parse_bytes_detailed(&bytes).unwrap();
    assert_eq!(parsed.stored_pages[0].page.layers.layers.len(), 2);
    assert_eq!(parsed.document.pages[0].strokes().count(), 1);
    assert_eq!(
        parsed.document.pages[0]
            .strokes()
            .next()
            .unwrap()
            .points
            .len(),
        3
    );
    assert!(
        parsed.document.pages[0]
            .strokes()
            .next()
            .unwrap()
            .tilts
            .is_empty()
    );
    assert!(
        parsed
            .report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == sdocx::DiagnosticCode::UnknownObjectType)
    );
}

#[test]
fn current_layer_index_selects_strokes_independently_of_layer_numbers() {
    let colors = [0xffff0000_u32, 0xff0000ff];
    let payloads =
        colors.map(|color| stroke(1, 3, &compressed(false), 1 << 2, &color.to_le_bytes()));
    let layers = payloads
        .each_ref()
        .map(|payload| vec![object(1, payload, &[])]);
    for current_layer_index in [0, 1] {
        let mut raw = page_with_current_layer(&layers, current_layer_index, 0, &[]);
        let stored = sdocx::parse_stored_page_bytes(&raw).unwrap();
        for (layer, number) in stored.layers.layers.iter().zip([91_u32, 37]) {
            let property_mask_offset = layer.header_offset + 8;
            let field_mask_offset =
                property_mask_offset + 1 + usize::from(raw[property_mask_offset]);
            let number_offset = field_mask_offset + 1 + usize::from(raw[field_mask_offset]);
            raw[number_offset..number_offset + 4].copy_from_slice(&number.to_le_bytes());
        }
        let parsed = sdocx::parse_bytes_detailed(&archive(&raw)).unwrap();
        let stored = &parsed.stored_pages[0].page.layers;
        assert_eq!(stored.current_layer_index, current_layer_index);
        assert_eq!(stored.layers[0].number, 91);
        assert_eq!(stored.layers[1].number, 37);
        for (layer, payload) in stored.layers.iter().zip(&payloads) {
            assert_eq!(layer.objects[0].payload(&raw).unwrap(), payload);
        }
        let strokes: Vec<_> = parsed.document.pages[0].strokes().collect();
        assert_eq!(strokes.len(), 1);
        let expected = [Color { r: 255, g: 0, b: 0 }, Color { r: 0, g: 0, b: 255 }];
        assert_eq!(
            strokes[0].color,
            Some(expected[usize::from(current_layer_index)])
        );
    }
}

#[test]
fn an_empty_current_layer_does_not_fall_back_to_another_layer() {
    let child = object(1, &stroke(1, 3, &compressed(false), 0, &[]), &[]);
    for layers in [[vec![], vec![child.clone()]], [vec![child], vec![]]] {
        let current_layer_index = u16::from(!layers[0].is_empty());
        let raw = page_with_current_layer(&layers, current_layer_index, 0, &[]);
        let parsed = sdocx::parse_bytes_detailed(&archive(&raw)).unwrap();
        assert!(parsed.document.pages[0].strokes().next().is_none());
        assert!(parsed.document.pages[0].elements().next().is_none());
        assert_eq!(parsed.stored_pages[0].page.layers.layers.len(), 2);
    }
}

#[test]
fn inactive_layer_payloads_are_retained_without_semantic_decoding() {
    let valid = stroke(1, 3, &compressed(false), 0, &[]);
    let layers = [
        vec![object(1, &valid, &[])],
        vec![object(4, &base(), &[object(1, b"invalid stroke", &[])])],
    ];
    let raw = page_with_current_layer(&layers, 0, 0, &[]);
    let parsed = sdocx::parse_bytes_detailed(&archive(&raw)).unwrap();
    assert_eq!(parsed.document.pages[0].strokes().count(), 1);
    assert!(
        parsed
            .report
            .diagnostics
            .iter()
            .all(|diagnostic| { diagnostic.code != sdocx::DiagnosticCode::UnsupportedObjectType })
    );
    let inactive = &parsed.stored_pages[0].page.layers.layers[1].objects[0].children[0];
    assert_eq!(inactive.payload(&raw).unwrap(), b"invalid stroke");
    assert!(matches!(
        sdocx::parse_bytes(&archive(&page_with_current_layer(&layers, 1, 0, &[]))),
        Err(Error::Format(_))
    ));
    let mut invalid_boundary = raw.clone();
    let size_offset = inactive.payload_offset - 4;
    invalid_boundary[size_offset..size_offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(sdocx::parse_bytes(&archive(&invalid_boundary)).is_err());
}

#[test]
fn supported_containers_and_unsupported_objects_keep_decoded_children() {
    let kinds = [
        0, 4, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 100,
    ];
    let payload = stroke(1, 3, &compressed(false), 0, &[]);
    let child = object(1, &payload, &[]);
    let parents = kinds
        .iter()
        .map(|kind| {
            // Formula now has a typed decoder; use its own empty payload
            // while retaining the ordinary stored child traversal witness.
            let formula = [base(), frame(11, 0, 0, &[], &[])].concat();
            let parent_payload = if *kind == 11 { &formula } else { &payload };
            object(*kind, parent_payload, std::slice::from_ref(&child))
        })
        .collect::<Vec<_>>();
    let page_bytes = page(
        &[
            parents,
            vec![object(250, &payload, std::slice::from_ref(&child))],
        ],
        0,
        &[],
    );
    let parsed = sdocx::parse_bytes_detailed(&archive(&page_bytes)).unwrap();
    assert_eq!(parsed.document.pages[0].strokes().count(), kinds.len());
    assert!(parsed.document.pages[0].elements().next().is_none());
    let warnings = parsed
        .report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == sdocx::DiagnosticCode::UnsupportedObjectType)
        .collect::<Vec<_>>();
    let unsupported_count = kinds
        .iter()
        .filter(|&&kind| !matches!(kind, 4 | 11))
        .count();
    assert_eq!(warnings.len(), unsupported_count);
    let stored = &parsed.stored_pages[0].page.layers.layers[0].objects;
    for ((kind, object), warning) in kinds
        .iter()
        .zip(stored)
        .filter(|(kind, _)| !matches!(**kind, 4 | 11))
        .zip(warnings)
    {
        assert_eq!(object.object_type.raw(), u32::from(*kind));
        assert_eq!(object.payload(&page_bytes).unwrap(), payload);
        assert_eq!(warning.archive_entry.as_deref(), Some("page.page"));
        assert!(warning.message.contains(&format!("type {kind}")));
        assert!(
            warning
                .message
                .contains(&format!("0x{:x}", object.payload_offset))
        );
    }
    assert_eq!(
        parsed
            .report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == sdocx::DiagnosticCode::UnknownObjectType)
            .count(),
        1
    );
}

#[test]
fn uncompressed_strokes_store_complete_arrays_in_channel_order() {
    for stylus in [false, true] {
        let mut channels = Vec::new();
        for value in [1.25_f64, 5.5, 12.75, 9.0] {
            channels.extend_from_slice(&value.to_le_bytes());
        }
        for value in [0.25_f32, 0.875] {
            channels.extend_from_slice(&value.to_le_bytes());
        }
        for value in [-100_i32, 60000] {
            channels.extend_from_slice(&value.to_le_bytes());
        }
        if stylus {
            for value in [0.5_f32, 0.75, -1.0, -0.5] {
                channels.extend_from_slice(&value.to_le_bytes());
            }
        }
        let bytes = single(&stroke(if stylus { 4 } else { 0 }, 2, &channels, 0, &[]));
        let doc = sdocx::parse_bytes(&bytes).unwrap();
        let stroke = doc.pages[0].strokes().next().unwrap();
        assert_eq!(
            stroke.points,
            [Point { x: 1.25, y: 5.5 }, Point { x: 12.75, y: 9.0 }]
        );
        assert_eq!(stroke.pressures, [0.25, 0.875]);
        assert_eq!(stroke.timestamps, [-100, 60000]);
        assert_eq!(stroke.tilts, if stylus { vec![0.5, 0.75] } else { vec![] });
        assert_eq!(
            stroke.orientations,
            if stylus { vec![-1.0, -0.5] } else { vec![] }
        );
    }
}

#[test]
fn style_masks_control_color_and_width_without_marker_searches() {
    let mut style = 7_u32.to_le_bytes().to_vec(); // pen string-table ID
    style.extend_from_slice(&0xff47a114_u32.to_le_bytes());
    style.extend_from_slice(&5.5_f32.to_le_bytes());
    // Unknown later field contains a false legacy color marker and size.
    style.extend_from_slice(&[3, 0, 1, 0, 0, 0, 255, 0, 0, 255]);
    style.extend_from_slice(&99.0_f32.to_le_bytes());
    let bytes = single(&stroke(1, 3, &compressed(false), (1 << 31) | 14, &style));
    let doc = sdocx::parse_bytes(&bytes).unwrap();
    let stroke = doc.pages[0].strokes().next().unwrap();
    assert_eq!(
        stroke.color,
        Some(Color {
            r: 0x47,
            g: 0xa1,
            b: 0x14
        })
    );
    assert_eq!(stroke.pen_width, 5.5);
    assert!(stroke.tilts.is_empty());
    assert!(stroke.orientations.is_empty());
}

#[test]
fn rejects_incomplete_or_non_finite_channels_instead_of_returning_partial_pages() {
    let good = compressed(true);
    for end in 0..good.len() {
        let bytes = single(&stroke(5, 3, &good[..end], 0, &[]));
        assert!(
            matches!(sdocx::parse_bytes(&bytes), Err(Error::Format(_))),
            "accepted {end} channel bytes"
        );
    }
    for offset in [0, 24, 40] {
        // first coordinate, pressure and tilt
        let mut channels = good.clone();
        if offset == 0 {
            channels[..8].copy_from_slice(&f64::INFINITY.to_le_bytes());
        } else {
            channels[offset..offset + 4].copy_from_slice(&f32::NAN.to_le_bytes());
        }
        assert!(sdocx::parse_bytes(&single(&stroke(5, 3, &channels, 0, &[]))).is_err());
    }
}

#[test]
fn applies_limits_to_declared_points_and_strokes_across_layers_and_children() {
    let bytes = single(&stroke(1, u16::MAX, &[], 0, &[]));
    let options = ParseOptions {
        limits: ParseLimits {
            max_points_per_stroke: 2,
            ..ParseLimits::default()
        },
        ..Default::default()
    };
    assert!(matches!(
        sdocx::parse_bytes_with_options(&bytes, &options),
        Err(Error::LimitExceeded {
            resource: "points per stroke",
            limit: 2,
            actual: 65535,
        })
    ));
    let child = object(1, &stroke(1, 3, &compressed(false), 0, &[]), &[]);
    let bytes = archive(&page(
        &[
            vec![object(4, &[], std::slice::from_ref(&child))],
            vec![child],
        ],
        0,
        &[],
    ));
    let options = ParseOptions {
        limits: ParseLimits {
            max_strokes_per_page: 1,
            ..ParseLimits::default()
        },
        ..Default::default()
    };
    assert!(matches!(
        sdocx::parse_bytes_with_options(&bytes, &options),
        Err(Error::LimitExceeded {
            resource: "strokes per page",
            limit: 1,
            actual: 2,
        })
    ));
}

#[test]
fn zero_point_strokes_have_no_channel_seed_values() {
    for properties in [0, 1, 4, 5] {
        let doc = sdocx::parse_bytes(&single(&stroke(properties, 0, &[], 0, &[]))).unwrap();
        assert!(doc.pages[0].strokes().next().unwrap().points.is_empty());
        assert!(doc.pages[0].strokes().next().unwrap().pressures.is_empty());
    }
}

#[test]
fn stored_objects_expose_shared_identity_and_placement_metadata() {
    let ordinary = stroke(1, 3, &compressed(false), 0, &[]);
    let mut payload = base_with_extensions(Some(-45.5), &[0xab, 0xcd], &[0xde, 0xad, 0xbe, 0xef]);
    payload.extend_from_slice(&ordinary[base().len()..]);
    let raw = page(&[vec![object(1, &payload, &[])]], 0, &[]);
    let parsed = sdocx::parse_bytes_detailed(&archive(&raw)).unwrap();
    let stored = &parsed.stored_pages[0].page.layers.layers[0].objects[0];
    let metadata = stored.base_metadata(&raw).unwrap();
    assert_eq!(metadata.uuid, "00000000-0000-0000-0000-000000000001");
    assert_eq!(metadata.modified_time_raw, 1234);
    assert_eq!(metadata.format_version, 5500);
    assert_eq!(
        metadata.bbox,
        parsed.document.pages[0].strokes().next().unwrap().bbox
    );
    assert_eq!(metadata.rotation_degrees, Some(-45.5));
    assert!(stored.base_metadata(&raw[..stored.payload_offset]).is_err());
    let direct = stored.decode_stroke(&raw, &ParseLimits::default()).unwrap();
    let archived = parsed.document.pages[0].strokes().next().unwrap();
    for stroke in [&direct, archived] {
        let retained = stroke
            .rendering
            .as_ref()
            .unwrap()
            .metadata
            .as_ref()
            .unwrap();
        assert_eq!(retained.uuid, metadata.uuid);
        assert_eq!(retained.modified_time_raw, metadata.modified_time_raw);
        assert_eq!(retained.replay_timestamp_raw, 0);
        assert_eq!(retained.resize_mode_raw, 0);
        assert_eq!(retained.rotation_degrees, Some(-45.5));
        assert_eq!(retained.property_mask, [1 << 3, 0]);
        assert_eq!(retained.field_mask, [1, 0x60, 0, 0]);
        assert_eq!(retained.fixed_trailing_data, [0xab, 0xcd]);
        assert_eq!(retained.flexible_trailing_data, [0xde, 0xad, 0xbe, 0xef]);
        assert!(retained.visible);
        #[cfg(feature = "serde")]
        assert_eq!(
            serde_json::to_value(retained).unwrap(),
            serde_json::to_value(&metadata).unwrap()
        );
    }
    #[cfg(feature = "serde")]
    {
        let rendering = archived.rendering.as_ref().unwrap();
        let mut json = serde_json::to_value(rendering).unwrap();
        let restored: sdocx::StrokeRendering = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(restored.metadata).unwrap(),
            serde_json::to_value(&rendering.metadata).unwrap()
        );
        json.as_object_mut().unwrap().remove("metadata");
        let historical: sdocx::StrokeRendering = serde_json::from_value(json).unwrap();
        assert!(historical.metadata.is_none());
        assert_eq!(historical.style, rendering.style);
        assert_eq!(historical.properties, rendering.properties);
    }
}

#[test]
fn page_properties_follow_masks_with_variable_headers() {
    let mut properties = Vec::new();
    for value in [10.0_f64, 20.0, 300.0, 400.0] {
        properties.extend_from_slice(&value.to_le_bytes());
    }
    properties.extend_from_slice(&0xfff5dddd_u32.to_le_bytes());
    properties.extend_from_slice(&10_u32.to_le_bytes());
    let bytes = archive(&page(&[vec![]], 1 | 32 | 512, &properties));
    let doc = sdocx::parse_bytes(&bytes).unwrap();
    let page = &doc.pages[0];
    assert_eq!(page.width, 1080);
    assert_eq!(page.content_bbox.x_max, 300.0);
    assert_eq!(
        page.background_color,
        Some(Color {
            r: 0xf5,
            g: 0xdd,
            b: 0xdd
        })
    );
    assert_eq!(page.template.unwrap().id, 10);
}

#[test]
fn malformed_frames_cannot_consume_a_sibling_or_return_a_partial_page() {
    let valid = stroke(5, 3, &compressed(true), 0, &[]);
    let base_size = base().len();
    let mut mutations = Vec::new();
    // Inflated frame size would reach the outer hash or the next object.
    let mut bytes = valid.clone();
    let size = u32::from_le_bytes(bytes[base_size..base_size + 4].try_into().unwrap());
    bytes[base_size..base_size + 4].copy_from_slice(&(size + 32).to_le_bytes());
    mutations.push(bytes);
    // Fixed base fields cannot borrow from its flexible block or stroke frame.
    let mut bytes = valid.clone();
    bytes[6..10].copy_from_slice(&18_u32.to_le_bytes());
    mutations.push(bytes);
    // A supported outer type must contain the corresponding typed frame.
    let mut bytes = valid.clone();
    bytes[base_size + 4..base_size + 6].copy_from_slice(&3_i16.to_le_bytes());
    mutations.push(bytes);
    // A declared style must have enough bytes inside the flexible block.
    mutations.push(stroke(5, 3, &compressed(true), 8, &[]));
    for invalid in mutations {
        let bytes = archive(&page(
            &[vec![
                object(1, &valid, &[]),
                object(1, &invalid, &[]),
                object(1, &valid, &[]),
            ]],
            0,
            &[],
        ));
        let error = sdocx::parse_bytes(&bytes).unwrap_err();
        assert!(matches!(error, Error::Format(_)));
        assert!(error.to_string().contains("page page: stroke at 0x"));
    }
}

#[test]
fn unknown_late_style_fields_do_not_invent_color_width_or_stylus_channels() {
    let style = [3, 0, 1, 0, 0, 0, 0xff, 0, 0, 0xff, 0, 0, 0x40, 0x40];
    let bytes = single(&stroke(1, 3, &compressed(false), 1 << 31, &style));
    let doc = sdocx::parse_bytes(&bytes).unwrap();
    let stroke = doc.pages[0].strokes().next().unwrap();
    assert_eq!(stroke.color, None);
    assert_eq!(stroke.pen_width, 0.8);
    assert!(stroke.tilts.is_empty());
}

#[test]
fn pdf_template_index_follows_the_declared_record_instead_of_page_size() {
    let mut properties = Vec::new();
    properties.extend_from_slice(&1_u16.to_le_bytes());
    properties.extend_from_slice(&7_u32.to_le_bytes()); // media ID
    properties.extend_from_slice(&3_u32.to_le_bytes()); // PDF page index
    for value in [0_u32, 0, 1080, 1527] {
        properties.extend_from_slice(&value.to_le_bytes());
    }
    let doc = sdocx::parse_bytes(&archive(&page(&[vec![]], 1 << 8, &properties))).unwrap();
    assert_eq!(
        doc.pages[0].template.unwrap().source,
        sdocx::PageTemplateSource::CustomPdf { page_index: 3 }
    );
}

#[test]
fn invalid_page_offsets_and_truncated_masks_are_errors() {
    let valid = page(&[vec![]], 0, &[]);
    for (offset, value) in [(0, 0), (0, u32::MAX), (4, 4), (4, u32::MAX)] {
        let mut bytes = valid.clone();
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        assert!(sdocx::parse_bytes(&archive(&bytes)).is_err());
    }
    for end in 0..16 {
        assert!(sdocx::parse_stored_page_bytes(&valid[..end]).is_err());
    }
}

#[test]
fn source_stroke_inspection_keeps_hidden_and_nested_identities() {
    let visible = stroke(0x21, 3, &compressed(false), 0, &[]);
    let mut hidden = visible.clone();
    hidden[11] &= !(1 << 3);
    let bytes = archive(&page(
        &[vec![
            object(99, &[1, 2, 3], &[]),
            object(1, &hidden, &[]),
            object(4, &base(), &[object(1, &visible, &[])]),
        ]],
        0,
        &[],
    ));
    let default = sdocx::parse_bytes_detailed(&bytes).unwrap();
    assert!(default.stored_pages[0].source_bytes.is_none());
    #[cfg(feature = "serde")]
    assert!(
        serde_json::to_value(&default.stored_pages[0])
            .unwrap()
            .get("source_bytes")
            .is_none()
    );
    let parsed = sdocx::parse_bytes_detailed_with_options(
        &bytes,
        &ParseOptions {
            retain_page_sources: true,
            ..Default::default()
        },
    )
    .unwrap();
    drop(bytes);
    let stored = &parsed.stored_pages[0];
    let raw = stored.source_bytes.as_deref().unwrap();
    let records = &stored.page.layers.layers[0].objects;
    assert_eq!(records[0].payload(raw).unwrap(), [1, 2, 3]);
    assert_eq!(records[1].payload(raw).unwrap(), hidden);
    assert!(!records[1].base_metadata(raw).unwrap().visible);
    assert_eq!(records[2].children[0].payload(raw).unwrap(), visible);
    let limits = ParseLimits::default();
    assert!(records[0].decode_stroke(raw, &limits).is_err());
    let hidden_stroke = records[1].decode_stroke(raw, &limits).unwrap();
    let child = &records[2].children[0];
    assert_ne!(records[1].payload_offset, child.payload_offset);
    assert_eq!(hidden_stroke.points.len(), 3);
    assert_eq!(
        child.decode_stroke(raw, &limits).unwrap().timestamps,
        parsed.document.pages[0]
            .strokes()
            .next()
            .unwrap()
            .timestamps
    );
    assert!(
        child
            .decode_stroke(&raw[..child.payload_offset], &limits)
            .is_err()
    );
    #[cfg(feature = "serde")]
    {
        let mut json = serde_json::to_value(stored).unwrap();
        let restored: sdocx::StoredArchivePage = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(restored.source_bytes.as_deref(), Some(raw));
        let restored_child = &restored.page.layers.layers[0].objects[2].children[0];
        assert_eq!(
            restored_child
                .decode_stroke(restored.source_bytes.as_deref().unwrap(), &limits)
                .unwrap()
                .timestamps,
            child.decode_stroke(raw, &limits).unwrap().timestamps,
        );
        json.as_object_mut().unwrap().remove("source_bytes");
        let restored: sdocx::StoredArchivePage = serde_json::from_value(json).unwrap();
        assert!(restored.source_bytes.is_none());
    }
}
