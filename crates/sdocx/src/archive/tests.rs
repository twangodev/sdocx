use std::io::Cursor;

use super::parse_from_reader;
use crate::{Error, ParseOptions};

#[test]
fn reports_protected_document_marker() {
    let bytes = b"encrypted payload Document for S-Pen SDK";
    let error = parse_from_reader(Cursor::new(bytes), &ParseOptions::default()).unwrap_err();

    assert!(matches!(error, Error::ProtectedDocument));
}
