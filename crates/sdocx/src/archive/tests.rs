use std::io::Cursor;

use super::{document_timestamp_ms, parse_from_reader};
use crate::{Error, ParseOptions};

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
