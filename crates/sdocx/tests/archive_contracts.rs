use sdocx::DiagnosticCode;

#[allow(dead_code)]
mod support;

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
