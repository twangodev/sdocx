use std::io::Cursor;

use super::{ParsedPageRecord, media_archive_id, order_page_records, parse_from_reader};
use crate::{BoundingBox, Page};
use crate::{Error, ParseOptions};

fn page(uuid: &str) -> Page {
    Page {
        uuid: uuid.to_string(),
        width: 1,
        height: 1,
        content_bbox: BoundingBox::default(),
        background_color: None,
        template: None,
        background: Default::default(),
        objects: Vec::new(),
    }
}

#[test]
fn orders_pages_by_page_id_info_then_preserves_unlisted_order() {
    let ids = [
        "missing-before",
        "first",
        "missing-between",
        "second",
        "first",
    ]
    .map(str::to_owned);

    let records = [
        ("second", "second.page"),
        ("unlisted", "unlisted.page"),
        ("first", "first.page"),
        ("another-unlisted", "another-unlisted.page"),
    ]
    .into_iter()
    .map(|(uuid, archive_entry)| ParsedPageRecord {
        archive_entry,
        semantic: page(uuid),
        stored: Some(crate::StoredArchivePage {
            archive_entry: archive_entry.to_owned(),
            source_bytes: None,
            page: crate::StoredPage {
                integrity_offset: 0,
                header: crate::StoredPageHeader {
                    raw_layer_offset: 0,
                    property_offset: 0,
                    unknown_08: 0,
                    text_only_flag: 0,
                    unknown_0d: 0,
                    property_mask: 0,
                    orientation: 0,
                    width: 1,
                    height: 1,
                    offset_x: 0,
                    offset_y: 0,
                    uuid: uuid.to_owned(),
                    modified_time_raw: None,
                    format_version: None,
                    minimum_format_version: None,
                },
                layers: crate::StoredPageLayers {
                    current_layer_index: 0,
                    layers: Vec::new(),
                },
            },
        }),
    })
    .collect();
    let mut report = super::ParseWarnings::new(true);
    let ordered = order_page_records(records, &ids, &mut report);
    let report = report.into_report();

    assert_eq!(
        ordered
            .iter()
            .map(|record| {
                let stored = record.stored.as_ref().unwrap();
                (
                    record.semantic.uuid.as_str(),
                    stored.page.header.uuid.as_str(),
                    stored.archive_entry.as_str(),
                )
            })
            .collect::<Vec<_>>(),
        [
            ("first", "first", "first.page"),
            ("second", "second", "second.page"),
            ("unlisted", "unlisted", "unlisted.page"),
            (
                "another-unlisted",
                "another-unlisted",
                "another-unlisted.page"
            ),
        ]
    );
    use crate::DiagnosticCode::{MissingPageEntry, UnlistedPageEntry};
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|diagnostic| (
                diagnostic.code,
                diagnostic.archive_entry.as_deref(),
                diagnostic.message.as_str(),
            ))
            .collect::<Vec<_>>(),
        [
            (
                MissingPageEntry,
                Some("pageIdInfo.dat"),
                "page manifest references missing page missing-before"
            ),
            (
                MissingPageEntry,
                Some("pageIdInfo.dat"),
                "page manifest references missing page missing-between"
            ),
            (
                MissingPageEntry,
                Some("pageIdInfo.dat"),
                "page manifest references missing page first"
            ),
            (
                UnlistedPageEntry,
                Some("unlisted.page"),
                "page unlisted is not listed in pageIdInfo.dat"
            ),
            (
                UnlistedPageEntry,
                Some("another-unlisted.page"),
                "page another-unlisted is not listed in pageIdInfo.dat"
            ),
        ]
    );
}

#[test]
fn reports_protected_document_marker() {
    let bytes = b"encrypted payload Document for S-Pen SDK";
    let error = parse_from_reader(Cursor::new(bytes), &ParseOptions::default()).unwrap_err();

    assert!(matches!(error, Error::ProtectedDocument));
}

#[test]
fn preserves_numeric_media_resource_ids() {
    assert_eq!(
        media_archive_id("media/7@files_230820_133807_215.png"),
        Some(7)
    );
    assert_eq!(media_archive_id("media/image.png"), None);
}
