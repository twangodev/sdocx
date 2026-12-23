use std::error::Error as _;

use sdocx::{ArchiveError, ArchiveErrorKind, DiagnosticCode, Error};

#[allow(dead_code)]
mod support;

// A derived From impl can expose a dependency even when the field is private.
static_assertions::assert_not_impl_any!(Error: From<zip::result::ZipError>);
static_assertions::assert_not_impl_any!(ArchiveError: From<zip::result::ZipError>);

#[test]
fn malformed_archive_preserves_the_reader_error_as_its_source() {
    let error = sdocx::parse_bytes(b"invalid archive").unwrap_err();
    let Error::Zip(archive) = &error else {
        panic!("expected an archive error, got {error:?}");
    };
    let archive: &ArchiveError = archive;
    assert_eq!(archive.kind(), ArchiveErrorKind::InvalidArchive);
    assert!(error.source().unwrap().is::<ArchiveError>());
    let cause = archive.source().unwrap();
    assert!(cause.is::<zip::result::ZipError>());
    assert_eq!(error.to_string(), format!("ZIP error: {cause}"));
}

#[test]
fn overstated_entry_size_reports_the_name_and_both_sizes() {
    let mut archive = support::archive(b"page");
    let directory = archive.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    // Keep both headers consistent and leave the actual payload and CRC intact.
    for offset in [22, directory + 24] {
        archive[offset..offset + 4].copy_from_slice(&5_u32.to_le_bytes());
    }
    assert!(matches!(
        sdocx::parse_bytes(&archive),
        Err(Error::Format(message))
            if message == "archive entry page.page: decoded size 4 differs from declared size 5"
    ));
}

#[test]
fn unsupported_entry_reports_the_compression_method() {
    let mut archive = support::archive(b"page");
    // Both the local header and the central directory name the same method.
    let directory = archive.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    for offset in [8, directory + 10] {
        archive[offset..offset + 2].copy_from_slice(&u16::MAX.to_le_bytes());
    }
    assert!(matches!(
        sdocx::parse_bytes(&archive),
        Err(Error::Zip(error)) if error.kind() == ArchiveErrorKind::UnsupportedCompression(u16::MAX)
    ));
}

#[test]
fn drawing_notes_do_not_require_a_title_or_flow_text() {
    let archive = support::archive(&support::page(&[vec![]], 0, &[]));
    let parsed = sdocx::parse_bytes_detailed_with_options(
        &archive,
        &sdocx::ParseOptions {
            retain_note_source: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(parsed.note.is_none());
    assert!(parsed.document.metadata.note_text.is_none());
    assert_eq!(parsed.document.pages.len(), 1);
    assert!(parsed.document.pages[0].objects.is_empty());
    assert_eq!(sdocx::layout_document(&parsed.document).pages.len(), 1);
    let diagnostics: Vec<_> = parsed
        .report
        .diagnostics
        .iter()
        .map(|event| event.code)
        .collect();
    assert_eq!(
        diagnostics,
        [
            DiagnosticCode::MissingPageManifest,
            DiagnosticCode::UnlistedPageEntry
        ]
    );
}
