#[allow(dead_code)]
mod support;

use std::io::{Cursor, Write};

use sdocx::{
    DiagnosticCode, EndTagSource, Error, FormatVersion, ParseLimits, ParseOptions,
    parse_bytes_detailed, parse_bytes_detailed_with_options, parse_end_tag_bytes,
    parse_end_tag_bytes_with_limits,
};
use support::binary_records::utf16;

fn fields() -> Vec<Vec<u8>> {
    fields_with_core_times(-102, 101)
}

fn fields_with_core_times(created: i64, modified: i64) -> Vec<Vec<u8>> {
    let core = [
        5500_u32.to_le_bytes().to_vec(),
        utf16("N🖊"),
        modified.to_le_bytes().to_vec(),
        0x102_u32.to_le_bytes().to_vec(),
        utf16("cover.png"),
        1080_u32.to_le_bytes().to_vec(),
        1527.5_f32.to_le_bytes().to_vec(),
        utf16("Samsung Notes"),
        4_i32.to_le_bytes().to_vec(),
        4_i32.to_le_bytes().to_vec(),
        utf16("45.37"),
        4000_u32.to_le_bytes().to_vec(),
        created.to_le_bytes().to_vec(),
        (-1_i32).to_le_bytes().to_vec(),
        2_u16.to_le_bytes().to_vec(),
    ]
    .concat();
    let mut custom = 2_u32.to_le_bytes().to_vec();
    custom.extend("{}".encode_utf16().flat_map(|unit| unit.to_le_bytes()));
    vec![
        core,
        3_u16.to_le_bytes().to_vec(),
        utf16("owner"),
        [3_u32.to_le_bytes().as_slice(), &[0x81, 0x82, 0x83]].concat(),
        0_u32.to_le_bytes().to_vec(),
        [201_i64.to_le_bytes(), 202_i64.to_le_bytes()].concat(),
        301_i64.to_le_bytes().to_vec(),
        [
            utf16("Noto Sans"),
            (-1_i32).to_le_bytes().to_vec(),
            2_i32.to_le_bytes().to_vec(),
        ]
        .concat(),
        401_i64.to_le_bytes().to_vec(),
        2_i32.to_le_bytes().to_vec(),
        5400_i32.to_le_bytes().to_vec(),
        custom,
    ]
}

fn record(fields: &[Vec<u8>]) -> Vec<u8> {
    let mut payload = fields.concat();
    payload.extend(b"Document for S-Pen SDK");
    let mut bytes = (payload.len() as u16).to_le_bytes().to_vec();
    bytes.extend(payload);
    bytes
}

fn encryption_blob() -> Vec<u8> {
    let mut bytes = 4096_u32.to_le_bytes().to_vec();
    for data in [vec![0x51; 32], vec![0x61; 16], vec![0x71; 48]] {
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend(data);
    }
    bytes
}

fn fields_with_encryption(blob: &[u8]) -> Vec<Vec<u8>> {
    let mut groups = fields();
    groups[4] = [(blob.len() as u32).to_le_bytes().as_slice(), blob].concat();
    groups
}

fn archive(tag: &[u8]) -> Vec<u8> {
    archive_with_comment(Some(tag), Vec::new())
}

fn archive_with_comment(tag: Option<&[u8]>, comment: Vec<u8>) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer.set_raw_comment(comment.into_boxed_slice()).unwrap();
    writer
        .start_file("page.page", zip::write::SimpleFileOptions::default())
        .unwrap();
    writer.write_all(&support::page(&[vec![]], 0, &[])).unwrap();
    if let Some(tag) = tag {
        writer
            .start_file("end_tag.bin", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(tag).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn decodes_variable_strings_and_distinct_raw_and_display_timestamps() {
    let bytes = record(&fields());
    let tag = parse_end_tag_bytes(&bytes).unwrap();
    assert_eq!(tag.format_version, 5500);
    assert_eq!(tag.note_id.as_deref(), Some("N🖊"));
    assert_eq!(tag.modified_time, 101);
    assert_eq!(tag.created_time, -102);
    assert_eq!(tag.property_flags, 0x102);
    assert_eq!(tag.cover_image.as_deref(), Some("cover.png"));
    assert_eq!((tag.note_width, tag.note_height), (1080, 1527.5));
    assert_eq!(tag.application_name.as_deref(), Some("Samsung Notes"));
    assert_eq!(
        (tag.application_major_version, tag.application_minor_version),
        (4, 4)
    );
    assert_eq!(tag.application_patch_name.as_deref(), Some("45.37"));
    assert_eq!(tag.minimum_format_version, 4000);
    assert_eq!((tag.last_viewed_page_index, tag.page_mode), (-1, 2));
    assert_eq!(tag.document_type, Some(3));
    assert_eq!(tag.owner_id.as_deref(), Some("owner"));
    assert_eq!(
        tag.reserved_data.as_deref(),
        Some([0x81, 0x82, 0x83].as_slice())
    );
    assert_eq!(tag.encryption_data.as_deref(), Some([].as_slice()));
    let display = tag.display_timestamps.unwrap();
    assert_eq!((display.created_time, display.modified_time), (201, 202));
    assert_eq!(tag.last_recognized_data_modified_time, Some(301));
    let style = tag.fixed_style.unwrap();
    assert_eq!(style.font.as_deref(), Some("Noto Sans"));
    assert_eq!((style.text_direction, style.background_theme), (-1, 2));
    assert_eq!(tag.server_checkpoint, Some(401));
    assert_eq!(tag.new_orientation, Some(2));
    assert_eq!(tag.minimum_unknown_version, Some(5400));
    assert_eq!(tag.application_custom_data.as_deref(), Some("{}"));
    assert!(tag.trailing_data.is_empty());

    let parsed = parse_bytes_detailed(&archive(&bytes)).unwrap();
    assert_eq!(parsed.document.metadata.created_ms, Some(201));
    assert_eq!(parsed.document.metadata.modified_ms, Some(202));
    assert_eq!(
        parsed.document.metadata.format_version,
        Some(FormatVersion::CURRENT)
    );
    assert_eq!(parsed.end_tag.unwrap().created_time, -102);
    assert_eq!(parsed.end_tag_source, Some(EndTagSource::ArchiveEntry));
}

#[test]
fn document_times_use_milliseconds_without_changing_the_stored_tag() {
    let mut groups = fields_with_core_times(1_797_962_400_123_456, 1_797_962_500_789_012);
    let parsed = parse_bytes_detailed(&archive(&record(&groups[..1]))).unwrap();
    assert_eq!(parsed.document.metadata.created_ms, Some(1_797_962_400_123));
    assert_eq!(
        parsed.document.metadata.modified_ms,
        Some(1_797_962_500_789)
    );
    let tag = parsed.end_tag.unwrap();
    assert_eq!(tag.created_time, 1_797_962_400_123_456);
    assert_eq!(tag.modified_time, 1_797_962_500_789_012);

    for (created, modified) in [
        (1_797_962_400_100_999_i64, 1_797_962_500_800_i64),
        (1_797_962_400_100, 1_797_962_500_800_001),
    ] {
        groups[5] = [created.to_le_bytes(), modified.to_le_bytes()].concat();
        let parsed = parse_bytes_detailed(&archive(&record(&groups))).unwrap();
        assert_eq!(parsed.document.metadata.created_ms, Some(1_797_962_400_100));
        assert_eq!(
            parsed.document.metadata.modified_ms,
            Some(1_797_962_500_800)
        );
        let display = parsed.end_tag.unwrap().display_timestamps.unwrap();
        assert_eq!(
            (display.created_time, display.modified_time),
            (created, modified)
        );
    }
}

#[test]
fn appended_tags_override_members_after_the_complete_zip_comment() {
    let inner = record(&fields());
    let mut outer = fields();
    outer[5] = [901_i64.to_le_bytes(), 902_i64.to_le_bytes()].concat();
    for comment in [Vec::new(), b"export PK\x05\x06 comment".to_vec()] {
        let mut bytes = archive_with_comment(Some(&inner), comment);
        bytes.extend(record(&outer));
        let parsed = parse_bytes_detailed(&bytes).unwrap();
        assert_eq!(parsed.document.metadata.created_ms, Some(901));
        assert_eq!(parsed.document.metadata.modified_ms, Some(902));
        assert_eq!(parsed.end_tag_source, Some(EndTagSource::Appended));
        assert!(
            !parsed
                .report
                .diagnostics
                .iter()
                .any(|d| d.code == DiagnosticCode::InvalidEndTag)
        );
    }
}

#[test]
fn appended_tags_work_without_a_member_and_cannot_supply_a_fake_zip_footer() {
    let mut groups = fields();
    let mut fake_footer = b"PK\x05\x06".to_vec();
    fake_footer.resize(22, 0);
    groups[3] = [
        (fake_footer.len() as u32).to_le_bytes().to_vec(),
        fake_footer,
    ]
    .concat();
    let mut bytes = archive_with_comment(None, Vec::new());
    bytes.extend(record(&groups));
    let parsed = parse_bytes_detailed(&bytes).unwrap();
    assert_eq!(parsed.document.pages.len(), 1);
    assert_eq!(parsed.end_tag_source, Some(EndTagSource::Appended));
    assert_eq!(parsed.document.metadata.modified_ms, Some(202));
}

#[test]
fn bounds_tail_search_for_maximum_zip_comment_and_record_lengths() {
    let mut groups = fields();
    let extra = usize::from(u16::MAX) + 2 - record(&groups).len();
    groups.push(vec![0x91; extra]);
    let mut bytes = archive_with_comment(None, vec![b'c'; usize::from(u16::MAX)]);
    bytes.extend(record(&groups));
    let parsed = parse_bytes_detailed(&bytes).unwrap();
    assert_eq!(parsed.end_tag_source, Some(EndTagSource::Appended));
    assert_eq!(parsed.end_tag.unwrap().trailing_data.len(), extra);
}

#[test]
fn malformed_appended_tags_report_their_source_and_fall_back_to_the_member() {
    let inner = record(&fields());
    let mut corruptions = Vec::new();
    let mut invalid_size = inner.clone();
    invalid_size[0] ^= 1;
    corruptions.push(invalid_size);
    let mut invalid_signature = inner.clone();
    *invalid_signature.last_mut().unwrap() = 0;
    corruptions.push(invalid_signature);
    let mut invalid_string = inner.clone();
    invalid_string[8..10].copy_from_slice(&0xdc00_u16.to_le_bytes());
    corruptions.push(invalid_string);
    for outer in corruptions {
        let mut bytes = archive(&inner);
        bytes.extend(outer);
        let parsed = parse_bytes_detailed(&bytes).unwrap();
        assert_eq!(parsed.end_tag_source, Some(EndTagSource::ArchiveEntry));
        assert_eq!(parsed.document.metadata.modified_ms, Some(202));
        let warning = parsed
            .report
            .diagnostics
            .iter()
            .find(|d| d.code == DiagnosticCode::InvalidEndTag)
            .unwrap();
        assert!(warning.archive_entry.is_none());
        assert!(warning.message.contains("Appended"));
    }
}

#[test]
fn signatures_in_zip_comments_are_not_appended_records() {
    let mut comment = b"PK\x05\x06".to_vec();
    comment.resize(22, 0);
    comment[8..12].fill(0xff);
    comment.extend(record(&fields()));
    let bytes = archive_with_comment(None, comment);
    let parsed = parse_bytes_detailed(&bytes).unwrap();
    assert!(parsed.end_tag.is_none());
    assert!(parsed.end_tag_source.is_none());
    assert_eq!(parsed.document.metadata.created_ms, None);
}

#[test]
fn appended_tags_preserve_zip64_directory_offsets() {
    let mut bytes = archive_with_comment(None, Vec::new());
    let footer_position = bytes.len() - 22;
    let mut footer = bytes.split_off(footer_position);
    let directory_size = u32::from_le_bytes(footer[12..16].try_into().unwrap());
    let directory_offset = u32::from_le_bytes(footer[16..20].try_into().unwrap());
    bytes.extend(b"PK\x06\x06");
    bytes.extend(44_u64.to_le_bytes());
    bytes.extend(45_u16.to_le_bytes());
    bytes.extend(45_u16.to_le_bytes());
    bytes.extend([0; 8]);
    for value in [1, 1, u64::from(directory_size), u64::from(directory_offset)] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(b"PK\x06\x07");
    bytes.extend(0_u32.to_le_bytes());
    bytes.extend((footer_position as u64).to_le_bytes());
    bytes.extend(1_u32.to_le_bytes());
    footer[8..20].fill(0xff);
    bytes.extend(footer);
    bytes.extend(record(&fields()));
    let parsed = parse_bytes_detailed(&bytes).unwrap();
    assert_eq!(parsed.document.pages.len(), 1);
    assert_eq!(parsed.end_tag_source, Some(EndTagSource::Appended));
}

#[test]
fn appended_tags_preserve_archives_with_a_preamble() {
    let mut bytes = b"archive preamble".to_vec();
    bytes.extend(archive_with_comment(None, Vec::new()));
    bytes.extend(record(&fields()));
    let parsed = parse_bytes_detailed(&bytes).unwrap();
    assert_eq!(parsed.document.pages.len(), 1);
    assert_eq!(parsed.end_tag_source, Some(EndTagSource::Appended));
}

#[test]
fn appended_metadata_obeys_limits_even_when_the_member_is_valid() {
    let inner = record(&fields());
    let mut outer = fields();
    outer[11] = (u32::MAX - 1).to_le_bytes().to_vec();
    let outer = record(&outer);
    let mut bytes = archive(&inner);
    bytes.extend_from_slice(&outer);
    for error in [
        parse_end_tag_bytes(&outer).unwrap_err(),
        parse_bytes_detailed(&bytes).unwrap_err(),
    ] {
        assert!(matches!(
            error,
            Error::LimitExceeded {
                resource: "text characters",
                actual: 4_294_967_294,
                ..
            }
        ));
    }
}

#[test]
fn decodes_bounded_encryption_appendices_and_retains_future_bytes() {
    let mut blob = encryption_blob();
    blob.extend([0xa1, 0xa2]);
    let tag = parse_end_tag_bytes(&record(&fields_with_encryption(&blob))).unwrap();
    let info = tag.encryption_info().unwrap().unwrap();
    assert_eq!(info.original_plaintext_size, 4096);
    assert_eq!(info.salt, vec![0x51; 32]);
    assert_eq!(info.initialization_vector, vec![0x61; 16]);
    assert_eq!(info.wrapped_key, vec![0x71; 48]);
    assert_eq!(info.trailing_data, [0xa1, 0xa2]);
    assert_eq!(tag.encryption_data.as_deref(), Some(blob.as_slice()));
    assert!(
        parse_end_tag_bytes(&record(&fields()))
            .unwrap()
            .encryption_info()
            .unwrap()
            .is_none()
    );
}

#[test]
fn encryption_lengths_cannot_consume_following_metadata_or_allocate_unbounded_data() {
    let blob = encryption_blob();
    for (length, field, offset) in [
        (3, "original plaintext size", 0),
        (7, "salt", 4),
        (39, "salt", 8),
        (43, "initialization vector", 40),
        (59, "initialization vector", 44),
        (63, "wrapped key", 60),
        (blob.len() - 1, "wrapped key", 64),
    ] {
        let tag = parse_end_tag_bytes(&record(&fields_with_encryption(&blob[..length]))).unwrap();
        let context = format!("end tag encryption: truncated {field} at offset 0x{offset:x}");
        assert!(
            matches!(tag.encryption_info(), Err(Error::Format(message)) if message.starts_with(&context)),
            "encryption blob length {length}"
        );
        assert_eq!(tag.display_timestamps.unwrap().modified_time, 202);
    }
    for offset in [4, 40, 60] {
        let mut invalid = blob.clone();
        invalid[offset..offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        let tag = parse_end_tag_bytes(&record(&fields_with_encryption(&invalid))).unwrap();
        assert!(tag.encryption_info().is_err());
    }
}

#[test]
fn recognizes_structured_protection_before_opening_zip_like_ciphertext() {
    let plain_archive = archive_with_comment(None, Vec::new());
    let copied_footer = &plain_archive[plain_archive.len() - 22..];
    for prefix in [b"PK\x03\x04", b"\x81\x82\x83\x84"] {
        let mut bytes = vec![0x80; 4096];
        bytes[..4].copy_from_slice(prefix);
        bytes.extend(copied_footer);
        bytes.extend(record(&fields_with_encryption(&encryption_blob())));
        assert!(matches!(
            parse_bytes_detailed(&bytes),
            Err(Error::ProtectedDocument)
        ));
    }
}

#[test]
fn archive_limits_run_after_appended_protection_and_before_member_protection() {
    let protected = record(&fields_with_encryption(&encryption_blob()));
    let mut options = ParseOptions {
        limits: ParseLimits {
            max_archive_entries: 0,
            ..ParseLimits::default()
        },
        ..ParseOptions::default()
    };

    let mut appended = archive(&record(&fields()));
    appended.extend_from_slice(&protected);
    assert!(matches!(
        parse_bytes_detailed_with_options(&appended, &options),
        Err(Error::ProtectedDocument)
    ));

    let member = archive(&protected);
    assert!(matches!(
        parse_bytes_detailed(&member),
        Err(Error::ProtectedDocument)
    ));
    options.limits.max_archive_entries = 1;
    for error in [
        parse_bytes_detailed_with_options(&member, &options).unwrap_err(),
        sdocx::parse_bytes_with_options(&member, &options).unwrap_err(),
    ] {
        assert!(matches!(
            error,
            Error::LimitExceeded {
                resource: "archive entry count",
                limit: 1,
                actual: 2,
            }
        ));
    }
}

#[test]
fn malformed_encryption_appendices_produce_end_tag_diagnostics() {
    let mut bytes = archive(&record(&fields()));
    bytes.extend(record(&fields_with_encryption(&[0xff; 8])));
    let parsed = parse_bytes_detailed(&bytes).unwrap();
    assert_eq!(parsed.end_tag_source, Some(EndTagSource::ArchiveEntry));
    let warning = parsed
        .report
        .diagnostics
        .iter()
        .find(|d| d.code == DiagnosticCode::InvalidEndTag)
        .unwrap();
    assert!(warning.message.contains("end tag encryption"));
    assert!(warning.message.contains("salt"));
}

#[test]
fn accepts_historical_extension_boundaries_and_rejects_partial_groups() {
    let groups = fields();
    for end in 1..=groups.len() {
        let tag = parse_end_tag_bytes(&record(&groups[..end])).unwrap();
        assert_eq!(tag.display_timestamps.is_some(), end > 5);
        assert_eq!(tag.fixed_style.is_some(), end > 7);
        assert_eq!(tag.application_custom_data.is_some(), end > 11);
        for length in 1..groups[end - 1].len() {
            let mut partial = groups[..end].to_vec();
            partial.last_mut().unwrap().truncate(length);
            assert!(
                parse_end_tag_bytes(&record(&partial)).is_err(),
                "group {end}, length {length}"
            );
        }
    }
    let parsed = parse_bytes_detailed(&archive(&record(&groups[..1]))).unwrap();
    assert_eq!(parsed.document.metadata.created_ms, Some(-102));
    assert_eq!(parsed.document.metadata.modified_ms, Some(101));
}

#[test]
fn retains_full_width_versions_and_unknown_extensions() {
    let mut groups = fields();
    groups[0][..4].copy_from_slice(&70000_u32.to_le_bytes());
    groups.push(vec![0x91, 0x92]);
    let bytes = record(&groups);
    let tag = parse_end_tag_bytes(&bytes).unwrap();
    assert_eq!(tag.format_version, 70000);
    assert_eq!(tag.trailing_data, [0x91, 0x92]);
    assert_eq!(
        parse_bytes_detailed(&archive(&bytes))
            .unwrap()
            .document
            .metadata
            .format_version,
        None
    );
}

#[test]
fn accepts_null_strings_without_consuming_the_next_field() {
    let mut groups = fields();
    groups[0].splice(4..12, u16::MAX.to_le_bytes());
    groups[2] = u16::MAX.to_le_bytes().to_vec();
    groups[7].splice(..20, u16::MAX.to_le_bytes());
    groups[11] = u32::MAX.to_le_bytes().to_vec();
    groups.push(vec![0x91, 0x92]);
    let limits = ParseLimits {
        max_text_characters: 20,
        ..ParseLimits::default()
    };
    let tag = parse_end_tag_bytes_with_limits(&record(&groups), &limits).unwrap();
    assert_eq!(tag.note_id, None);
    assert_eq!(tag.modified_time, 101);
    assert_eq!(tag.owner_id, None);
    let style = tag.fixed_style.unwrap();
    assert_eq!(style.font, None);
    assert_eq!(style.text_direction, -1);
    assert_eq!(tag.server_checkpoint, Some(401));
    assert_eq!(tag.application_custom_data, None);
    assert_eq!(tag.trailing_data, [0x91, 0x92]);
}

#[test]
fn rejects_invalid_size_signature_and_utf16() {
    let bytes = record(&fields());
    let incomplete_size = &bytes[..1];
    assert!(parse_end_tag_bytes(incomplete_size).is_err());
    let truncated_payload = &bytes[..bytes.len() - 1];
    assert!(parse_end_tag_bytes(truncated_payload).is_err());

    let mut invalid = bytes.clone();
    *invalid.last_mut().unwrap() = 0;
    assert!(parse_end_tag_bytes(&invalid).is_err());
    let mut invalid = bytes;
    invalid[8..10].copy_from_slice(&0xdc00_u16.to_le_bytes());
    assert!(matches!(
        parse_end_tag_bytes(&invalid),
        Err(Error::Format(message)) if message == "end tag: invalid UTF-16 in note ID"
    ));
}

#[test]
fn diagnoses_invalid_optional_members_without_inventing_metadata() {
    let parsed = parse_bytes_detailed(&archive(&[0; 200])).unwrap();
    assert!(parsed.end_tag.is_none());
    assert_eq!(parsed.document.metadata.created_ms, None);
    assert!(
        parsed
            .report
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::InvalidEndTag)
    );
}

#[test]
fn enforces_byte_and_text_limits_in_public_and_archive_parsers() {
    let bytes = record(&fields());
    let limits = ParseLimits {
        max_entry_size: 20,
        ..ParseLimits::default()
    };
    assert!(matches!(
        parse_end_tag_bytes_with_limits(&bytes, &limits),
        Err(Error::LimitExceeded {
            resource: "end tag size",
            ..
        })
    ));
    let limits = ParseLimits {
        max_text_characters: 2,
        ..ParseLimits::default()
    };
    assert!(matches!(
        parse_end_tag_bytes_with_limits(&bytes, &limits),
        Err(Error::LimitExceeded {
            resource: "text characters",
            ..
        })
    ));
    assert!(matches!(
        parse_bytes_detailed_with_options(
            &archive(&bytes),
            &ParseOptions {
                limits,
                ..Default::default()
            }
        ),
        Err(Error::LimitExceeded {
            resource: "text characters",
            ..
        })
    ));
}
