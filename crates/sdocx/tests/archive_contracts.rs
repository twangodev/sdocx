use std::io::{Cursor, Write};

use sdocx::{DiagnosticCode, Error, ParseOptions};

#[allow(dead_code)]
mod support;

fn archive_with_entries(names: &[&str]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for name in names {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"test").unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn archive_entry_limit_is_configurable() {
    let options = ParseOptions {
        limits: sdocx::ParseLimits {
            max_archive_entries: 1,
            ..sdocx::ParseLimits::default()
        },
        ..Default::default()
    };

    let bytes = archive_with_entries(&["first.bin", "second.bin"]);
    let error = sdocx::parse_bytes_with_options(&bytes, &options).unwrap_err();

    assert!(matches!(
        error,
        Error::LimitExceeded {
            resource: "archive entry count",
            limit: 1,
            actual: 2,
        }
    ));
}

#[test]
fn drawing_notes_do_not_require_a_title_or_flow_text() {
    let archive = support::archive(&support::page(&[vec![]], 0, &[]));
    let parsed = sdocx::parse_bytes_detailed(&archive).unwrap();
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
