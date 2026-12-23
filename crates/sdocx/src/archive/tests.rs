use std::io::Cursor;

use super::{document_timestamp_ms, parse_from_reader, read_optional_entry};
use crate::{ArchiveError, ArchiveErrorKind, Error, ParseLimits, ParseOptions};

#[test]
fn archive_errors_distinguish_reader_failures() {
    use zip::result::ZipError;

    for (cause, kind) in [
        (
            ZipError::Io(std::io::Error::other("read failed")),
            ArchiveErrorKind::Io,
        ),
        (ZipError::FileNotFound, ArchiveErrorKind::MissingEntry),
        (ZipError::InvalidPassword, ArchiveErrorKind::InvalidPassword),
        (
            ZipError::UnsupportedArchive("multi-disk archive"),
            ArchiveErrorKind::UnsupportedArchive,
        ),
    ] {
        assert_eq!(ArchiveError(cause).kind(), kind);
    }
}

#[test]
fn optional_entry_distinguishes_absence_from_a_damaged_local_header() {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("note.note", zip::write::SimpleFileOptions::default())
        .unwrap();
    let mut bytes = writer.finish().unwrap().into_inner();
    // The central directory still lists the entry, but opening it must fail.
    bytes[0] = 0;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let limits = ParseLimits::default();
    assert!(
        read_optional_entry(&mut archive, "end_tag.bin", &limits)
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        read_optional_entry(&mut archive, "note.note", &limits),
        Err(Error::Zip(e)) if e.kind() == ArchiveErrorKind::InvalidArchive
    ));
}

#[test]
fn document_timestamps_follow_samsung_notes_sdk_time_cutoff() {
    let cutoff = 1_464_416_139_847_000;
    assert_eq!(document_timestamp_ms(cutoff - 1), cutoff - 1);
    assert_eq!(document_timestamp_ms(cutoff), 1_464_416_139_847);
    assert_eq!(document_timestamp_ms(cutoff + 999), 1_464_416_139_847);
    assert_eq!(document_timestamp_ms(i64::MAX), i64::MAX / 1_000);
}

#[test]
fn reports_protected_document_marker() {
    let bytes = b"encrypted payload Document for S-Pen SDK";
    let error = parse_from_reader(Cursor::new(bytes), &ParseOptions::default()).unwrap_err();

    assert!(matches!(error, Error::ProtectedDocument));
}
