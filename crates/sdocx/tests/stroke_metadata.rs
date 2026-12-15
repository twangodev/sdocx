mod support;

use sdocx::{Error, ObjectType, ParseLimits, StrokeMetadata};
use support::{archive, binary_records::frame_with_masks, object, page};

fn base(partials: Option<u16>) -> Vec<u8> {
    let mut fixed = 5500_u32.to_le_bytes().to_vec();
    fixed.extend(6_u16.to_le_bytes());
    fixed.extend(b"stroke");
    fixed.extend((-123_i64).to_le_bytes());
    for value in [0_f64, 0.0, 100.0, 200.0] {
        fixed.extend(value.to_le_bytes());
    }
    fixed.extend(7_i32.to_le_bytes());
    fixed.push(0);
    let mut flexible = 90_f32.to_le_bytes().to_vec();
    if let Some(count) = partials {
        flexible.extend(count.to_le_bytes());
        flexible.extend(vec![0x55; usize::from(count) * 16]);
    }
    frame_with_masks(
        0,
        &[8],
        &[if partials.is_some() { 3 } else { 1 }],
        &fixed,
        &flexible,
    )
}

fn payload(properties: &[u8], fields: &[u8], flexible: &[u8], partials: Option<u16>) -> Vec<u8> {
    [
        base(partials),
        frame_with_masks(1, properties, fields, &[0, 0, 0xff, 0xff], flexible),
    ]
    .concat()
}

fn inspect(payload: &[u8], limits: &ParseLimits) -> sdocx::Result<StrokeMetadata> {
    let raw = page(&[vec![object(1, payload, &[])]], 0, &[]);
    let parsed = sdocx::parse_stored_page_bytes(&raw)?;
    parsed.layers.layers[0].objects[0].stroke_metadata_with_limits(&raw, limits)
}

fn fields() -> Vec<(usize, Vec<u8>)> {
    vec![
        (0, (-101_i32).to_le_bytes().to_vec()),
        (1, 102_i32.to_le_bytes().to_vec()),
        (2, 0x12345678_u32.to_le_bytes().to_vec()),
        (3, 4.25_f32.to_le_bytes().to_vec()),
        (4, vec![255]),
        (5, vec![1, 2, 3, 4, 5, 6, 7, 8]),
        (7, (-1_i32).to_le_bytes().to_vec()),
        (8, 8.5_f32.to_le_bytes().to_vec()),
        (9, (-9_i32).to_le_bytes().to_vec()),
        (10, 1010_i32.to_le_bytes().to_vec()),
        (11, 11_i32.to_le_bytes().to_vec()),
        (12, 1200_i32.to_le_bytes().to_vec()),
        (13, 0.125_f32.to_le_bytes().to_vec()),
        (14, 14_u16.to_le_bytes().to_vec()),
        (15, (-15.5_f32).to_le_bytes().to_vec()),
        (16, 65535_u16.to_le_bytes().to_vec()),
        (17, 0.75_f32.to_le_bytes().to_vec()),
        (18, 1.25_f32.to_le_bytes().to_vec()),
        (19, (-19_i32).to_le_bytes().to_vec()),
        (20, 2.5_f32.to_le_bytes().to_vec()),
        (21, i32::MIN.to_le_bytes().to_vec()),
        (22, i32::MAX.to_le_bytes().to_vec()),
        (23, (-0.25_f32).to_le_bytes().to_vec()),
        (
            24,
            [
                2_u16.to_le_bytes().as_slice(),
                &0x00ff0000_u32.to_le_bytes(),
                &0x80ffffff_u32.to_le_bytes(),
            ]
            .concat(),
        ),
        (25, 255_u16.to_le_bytes().to_vec()),
    ]
}

#[test]
fn complete_native_style_keeps_signed_ids_argb_and_following_records_aligned() {
    let fields = fields();
    let mask = fields
        .iter()
        .fold(0_u32, |mask, (bit, _)| mask | (1 << bit));
    let flexible: Vec<_> = fields.into_iter().flat_map(|(_, bytes)| bytes).collect();
    let extension = frame_with_masks(99, &[], &[], &[], &[0xab, 0xcd]);
    let bytes = [
        payload(&[0x65], &mask.to_le_bytes(), &flexible, Some(2)),
        extension.clone(),
    ]
    .concat();
    let metadata = inspect(&bytes, &ParseLimits::default()).unwrap();
    assert_eq!(metadata.point_count, 0);
    assert_eq!(metadata.tool_type_raw, 65535);
    assert_eq!(metadata.base.uuid, "stroke");
    assert_eq!(metadata.base.rotation_degrees, Some(90.0));
    assert_eq!(metadata.property_mask, [0x65]);
    assert_eq!(metadata.field_mask, mask.to_le_bytes());
    assert_eq!(metadata.trailing_data, extension);
    let style = metadata.style;
    assert_eq!(style.legacy_pen_name_id, Some(-101));
    assert_eq!(style.advanced_pen_setting_id, Some(102));
    assert_eq!(style.color_argb, Some(0x12345678));
    assert_eq!(style.pen_size, Some(4.25));
    assert_eq!(style.field_4_raw, Some(255));
    assert_eq!(
        style.legacy_partial_rectangle_data,
        Some(vec![[1, 2, 3, 4], [5, 6, 7, 8]])
    );
    assert_eq!(style.pen_name_id, Some(-1));
    assert_eq!(style.fixed_width, Some(8.5));
    assert_eq!(style.size_level, Some(-9));
    assert_eq!(style.particle_density, Some(1010));
    assert_eq!(style.rendering_level, Some(11));
    assert_eq!(style.original_width, Some(1200));
    assert_eq!(style.initial_tolerance, Some(0.125));
    assert_eq!(style.line_type_raw, Some(14));
    assert_eq!(style.dash_offset, Some(-15.5));
    assert_eq!(style.stroke_type_raw, Some(65535));
    assert_eq!(style.pen_repeat_distance, Some(0.75));
    assert_eq!(style.particle_size, Some(1.25));
    assert_eq!(style.pattern_index, Some(-19));
    assert_eq!(style.pattern_scale, Some(2.5));
    assert_eq!(style.particle_level, Some(i32::MIN));
    assert_eq!(style.rainbow_distance, Some(i32::MAX));
    assert_eq!(style.rainbow_offset, Some(-0.25));
    assert_eq!(
        style.gradient_colors_argb,
        Some(vec![0x00ff0000, 0x80ffffff])
    );
    assert_eq!(style.color_type_raw, Some(255));
    assert_eq!(style.first_unparsed_field, None);
    assert!(style.trailing_data.is_empty());
}

#[test]
fn legacy_pen_names_remain_separate_from_modern_names_and_advanced_settings() {
    for (mask, ids, legacy_name, name, setting) in [
        (0x03, vec![41_i32, 13], Some(41), None, Some(13)),
        (0x82, vec![13, 77], None, Some(77), Some(13)),
        (0x81, vec![41, 77], Some(41), Some(77), None),
    ] {
        let flexible: Vec<_> = ids.into_iter().flat_map(i32::to_le_bytes).collect();
        let bytes = payload(&[], &[mask], &flexible, None);
        let style = inspect(&bytes, &ParseLimits::default()).unwrap().style;
        assert_eq!(style.legacy_pen_name_id, legacy_name);
        assert_eq!(style.pen_name_id, name);
        assert_eq!(style.advanced_pen_setting_id, setting);
    }
}

#[test]
fn native_property_bits_are_independent_and_future_mask_bytes_are_preserved() {
    let single_bits = (0..16).map(|bit| {
        let word = 1_u16 << bit;
        let width = if bit < 8 { 1 } else { 2 };
        (word.to_le_bytes()[..width].to_vec(), word)
    });
    let masks = single_bits.chain([
        (vec![], 0),
        (vec![0, 0x80, 0xff, 0xff, 0x80], 0),
        (vec![0xff, 0xff, 0, 0, 0x80], u16::MAX),
    ]);
    for (mask, word) in masks {
        let metadata = inspect(&payload(&mask, &[], &[], None), &ParseLimits::default()).unwrap();
        assert_eq!(metadata.property_mask, mask);
        let p = metadata.properties;
        assert_eq!(
            [
                p.compressed,
                p.replay_only,
                p.stylus_channels,
                p.eraser,
                p.fixed_width,
                p.millisecond_timestamps,
                p.top_layer_pen,
                p.alpha_lock,
                !p.binary_added,
                !p.generated,
                p.fixed_opacity,
                p.rainbow_effect,
                p.straighten,
                p.reveal_mode,
            ],
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14].map(|bit| word & (1 << bit) != 0),
            "mask {mask:02x?}"
        );
    }
}

#[test]
fn every_style_field_is_bounded_before_the_following_frame_and_object_hash() {
    let next = frame_with_masks(100, &[], &[], &[0; 100], &[]);
    for (bit, field) in fields() {
        support::assert_rejects_truncated_field(bit, &field, |truncated| {
            let mut bytes = payload(&[], &(1_u32 << bit).to_le_bytes(), truncated, Some(2));
            bytes.extend_from_slice(&next);
            inspect(&bytes, &ParseLimits::default())
        });
    }
}

#[test]
fn unknown_fields_stop_without_shifting_later_known_styles() {
    for bit in [6, 26, 32, 39] {
        let mask = ((1_u64 << bit) | (1 << 2) | (1 << 25)).to_le_bytes();
        let mut flexible = 0_u32.to_le_bytes().to_vec();
        if bit > 25 {
            flexible.extend(23_u16.to_le_bytes());
        }
        let remainder = [0xaa, 0xbb, 0xcc, 0xdd];
        flexible.extend(remainder);
        let metadata = inspect(
            &payload(&[], &mask, &flexible, None),
            &ParseLimits::default(),
        )
        .unwrap();
        assert_eq!(metadata.style.color_argb, Some(0));
        assert_eq!(metadata.style.first_unparsed_field, Some(bit));
        assert_eq!(metadata.style.trailing_data, remainder);
        assert_eq!(
            metadata.style.color_type_raw,
            if bit > 25 { Some(23) } else { None }
        );
        assert_eq!(metadata.field_mask, mask);
    }
}

#[test]
fn absent_and_empty_lists_remain_distinct_and_partial_count_comes_from_base() {
    let absent = inspect(&payload(&[], &[], &[], None), &ParseLimits::default()).unwrap();
    assert_eq!(absent.style.gradient_colors_argb, None);
    assert_eq!(absent.style.legacy_partial_rectangle_data, None);
    for partials in [None, Some(0)] {
        let mask = (1_u32 << 5) | (1 << 7) | (1 << 24);
        let data = [77_i32.to_le_bytes().as_slice(), &[0, 0]].concat();
        let value = inspect(
            &payload(&[], &mask.to_le_bytes(), &data, partials),
            &ParseLimits::default(),
        )
        .unwrap();
        assert_eq!(value.style.legacy_partial_rectangle_data, Some(vec![]));
        assert_eq!(value.style.pen_name_id, Some(77));
        assert_eq!(value.style.gradient_colors_argb, Some(vec![]));
    }
    let mut malformed = base(Some(2));
    malformed.truncate(malformed.len() - 1);
    let size = malformed.len() as u32;
    malformed[..4].copy_from_slice(&size.to_le_bytes());
    malformed.extend(frame_with_masks(1, &[], &[32], &[0, 0, 1, 0], &[0; 8]));
    assert!(inspect(&malformed, &ParseLimits::default()).is_err());
}

#[test]
fn metadata_limits_apply_before_list_allocation_or_channel_access() {
    let mask = (1_u32 << 5) | (1 << 24);
    let data = [vec![0; 8], vec![2, 0], vec![0; 8]].concat();
    let bytes = payload(&[], &mask.to_le_bytes(), &data, Some(2));
    let mut limits = ParseLimits {
        max_object_metadata_entries: 4,
        ..ParseLimits::default()
    };
    inspect(&bytes, &limits).unwrap();
    limits.max_object_metadata_entries = 3;
    assert!(matches!(
        inspect(&bytes, &limits),
        Err(Error::LimitExceeded {
            resource: "stroke metadata entries",
            actual: 4,
            ..
        })
    ));
    limits.max_entry_size = bytes.len() as u64 - 1;
    assert!(matches!(
        inspect(&bytes, &limits),
        Err(Error::LimitExceeded {
            resource: "stroke payload size",
            ..
        })
    ));

    let bytes = [
        base(None),
        frame_with_masks(1, &[5], &[], &[0xff, 0xff, 1, 0], &[]),
    ]
    .concat();
    let limits = ParseLimits {
        max_points_per_stroke: 2,
        ..ParseLimits::default()
    };
    assert!(matches!(
        inspect(&bytes, &limits),
        Err(Error::LimitExceeded {
            resource: "points per stroke",
            actual: 65535,
            ..
        })
    ));
    let bytes = payload(&[], &(1_u32 << 24).to_le_bytes(), &[0xff, 0xff], None);
    assert!(matches!(
        inspect(&bytes, &ParseLimits::default()),
        Err(Error::LimitExceeded {
            resource: "stroke metadata entries",
            actual: 65535,
            ..
        })
    ));
}

#[test]
fn nonfinite_style_values_are_rejected_by_explicit_inspection() {
    for (bit, expected) in [
        (3, "invalid stroke pen size"),
        (8, "non-finite stroke fixed width"),
        (13, "non-finite stroke initial tolerance"),
        (15, "non-finite stroke dash offset"),
        (17, "non-finite stroke pen repeat distance"),
        (18, "non-finite stroke particle size"),
        (20, "non-finite stroke pattern scale"),
        (23, "non-finite stroke rainbow offset"),
    ] {
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let bytes = payload(
                &[],
                &(1_u32 << bit).to_le_bytes(),
                &value.to_le_bytes(),
                None,
            );
            let error = inspect(&bytes, &ParseLimits::default()).unwrap_err();
            assert!(
                matches!(error, Error::Format(message) if message == expected),
                "bit {bit}"
            );
        }
    }
}

#[test]
fn metadata_rejects_wrong_types_missing_frames_and_out_of_page_payloads() {
    let bytes = payload(&[], &[], &[], None);
    let raw = page(&[vec![object(1, &bytes, &[])]], 0, &[]);
    let stored = sdocx::parse_stored_page_bytes(&raw).unwrap();
    let mut record = stored.layers.layers[0].objects[0].clone();
    record.stroke_metadata(&raw).unwrap();
    record.object_type = ObjectType::Formula;
    assert!(record.stroke_metadata(&raw).is_err());
    record.object_type = ObjectType::Stroke;
    assert!(
        record
            .stroke_metadata(&raw[..record.payload_offset])
            .is_err()
    );
    record.payload_offset = usize::MAX;
    assert!(record.stroke_metadata(&raw).is_err());
    assert!(inspect(&base(None), &ParseLimits::default()).is_err());
    assert!(
        inspect(
            &[base(None), frame_with_masks(2, &[], &[], &[0; 4], &[])].concat(),
            &ParseLimits::default()
        )
        .is_err()
    );
}

#[test]
fn metadata_and_visible_strokes_share_channel_boundaries_and_style_prefix() {
    for (properties, channels) in [
        (0_u8, vec![0; 2 * 24]),
        (4, vec![0; 2 * 32]),
        (1, vec![0; 16 + 4 + 2 * 6]),
        (5, vec![0; 16 + 4 + 4 * 6]),
    ] {
        let mut fixed = 2_u16.to_le_bytes().to_vec();
        fixed.extend(&channels);
        fixed.extend(3_u16.to_le_bytes());
        let style = [0x12456789_u32.to_le_bytes(), 2.5_f32.to_le_bytes()].concat();
        let bytes = [
            base(None),
            frame_with_masks(1, &[properties], &[12], &fixed, &style),
        ]
        .concat();
        let metadata = inspect(&bytes, &ParseLimits::default()).unwrap();
        let raw = page(&[vec![object(1, &bytes, &[])]], 0, &[]);
        let parsed = sdocx::parse_bytes(&archive(&raw)).unwrap();
        let stroke = parsed.pages[0].strokes().next().unwrap();
        assert_eq!(usize::from(metadata.point_count), stroke.points.len());
        assert_eq!(metadata.tool_type_raw, 3);
        assert_eq!(stroke.pen_width, metadata.style.pen_size.unwrap());
        assert_eq!(metadata.style.color_argb, Some(0x12456789));
        assert_eq!(
            stroke.color,
            Some(sdocx::Color {
                r: 0x45,
                g: 0x67,
                b: 0x89
            })
        );
        for missing in [1, 3] {
            let malformed = [
                base(None),
                frame_with_masks(
                    1,
                    &[properties],
                    &[12],
                    &fixed[..fixed.len() - missing],
                    &style,
                ),
            ]
            .concat();
            assert!(inspect(&malformed, &ParseLimits::default()).is_err());
        }
    }
}

#[cfg(feature = "serde")]
#[test]
fn semantic_strokes_preserve_rendering_settings_and_resolve_saved_references() {
    let mut fields = Vec::new();
    fields.extend(7_i32.to_le_bytes()); // legacy name
    fields.extend(8_i32.to_le_bytes()); // advanced settings
    fields.extend(0x80402010_u32.to_le_bytes());
    fields.extend(9_f32.to_le_bytes());
    fields.extend((-1_i32).to_le_bytes()); // modern sentinel uses legacy
    fields.extend(3_f32.to_le_bytes()); // fixed width
    let data = payload(&[0x10], &[0x8f, 1], &fields, None);
    let raw = page(&[vec![object(1, &data, &[])]], 0, &[]);
    let stored = sdocx::parse_stored_page_bytes(&raw).unwrap();
    let mut stroke = stored.layers.layers[0].objects[0]
        .decode_stroke(&raw, &ParseLimits::default())
        .unwrap();
    let table: sdocx::NoteStringTable = serde_json::from_value(serde_json::json!({
        "entries": [{"id":7,"text":"com.samsung.android.sdk.pen.pen.preload.FountainPen"},
                    {"id":8,"text":"18;0;100;"}], "trailing_data":[]
    }))
    .unwrap();
    let resources = sdocx::StrokeResources::new(&table);
    resources.resolve(&mut stroke);
    let rendering = stroke.rendering.as_ref().unwrap();
    assert_eq!(
        rendering.pen_name.as_deref(),
        Some("com.samsung.android.sdk.pen.pen.preload.FountainPen")
    );
    assert_eq!(rendering.advanced_settings.as_deref(), Some("18;0;100;"));
    assert!(rendering.properties.fixed_width);
    assert_eq!(rendering.style.fixed_width, Some(3.0));
    assert_eq!(rendering.style.color_argb, Some(0x80402010));
    // An unresolved modern ID must not silently select the legacy pen.
    stroke.rendering.as_mut().unwrap().style.pen_name_id = Some(99);
    resources.resolve(&mut stroke);
    assert!(stroke.rendering.as_ref().unwrap().pen_name.is_none());
}

#[cfg(feature = "serde")]
#[test]
fn document_json_round_trip_preserves_stroke_metadata_and_exact_timestamps() {
    let bytes = include_bytes!("fixtures/inspection_integers.sdocx");
    let parsed = sdocx::parse_bytes_detailed(bytes).unwrap();
    let serialized = serde_json::to_value(&parsed.document).unwrap();
    let timestamps = [
        42,
        9_007_199_254_740_991,
        -9_007_199_254_740_991,
        9_007_199_254_740_992,
        -9_007_199_254_740_992,
        i64::MAX,
        i64::MIN,
    ];

    let objects = serialized["pages"][0]["objects"].as_array().unwrap();
    assert_eq!(objects.len(), timestamps.len() * 2);
    for (object, timestamp) in objects.iter().step_by(2).zip(timestamps) {
        assert_eq!(
            object["content"]["Stroke"]["rendering"]["metadata"]["modified_time_raw"].as_i64(),
            Some(timestamp)
        );
    }
    let mut historical = objects[0]["content"]["Stroke"]["rendering"].clone();
    historical.as_object_mut().unwrap().remove("metadata");
    let historical: sdocx::StrokeRendering = serde_json::from_value(historical).unwrap();
    assert!(historical.metadata.is_none());

    let restored: sdocx::Document = serde_json::from_value(serialized).unwrap();
    assert_eq!(restored.pages[0].strokes().count(), timestamps.len());
    for (stroke, timestamp) in restored.pages[0].strokes().zip(timestamps) {
        let rendering = stroke.rendering.as_ref().unwrap();
        let metadata = rendering.metadata.as_deref().unwrap();
        assert_eq!(metadata.modified_time_raw, timestamp);
        assert_eq!(metadata.uuid, "stamp");
        assert_eq!(stroke.timestamps, [17]);
    }
}
