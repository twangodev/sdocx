mod end_tag;
mod integrity;
mod media;
mod resource;
mod tail;

pub use end_tag::{
    EndTagDisplayTimestamps, EndTagEncryption, EndTagFixedStyle, EndTagSource, StoredEndTag,
    parse_end_tag_bytes, parse_end_tag_bytes_with_limits,
};
pub use integrity::{IntegrityCounts, IntegrityReport};
pub(crate) use media::MediaResolver;
pub use media::{
    MediaManifest, MediaManifestEntry, parse_media_manifest_bytes,
    parse_media_manifest_bytes_with_limits,
};
pub use resource::{
    ArchiveResource, ArchiveResourceContent, ArchiveResourceError, ArchiveResourceResolver,
    ResolvedArchiveResource,
};

use std::collections::{HashMap, VecDeque};
use std::io::{Cursor, Read, Seek};
use std::path::Path;

use self::integrity::IntegrityVerifier;
use self::media::media_archive_id;
use self::resource::{MediaArchiveEntry, read_media_resources};
use self::tail::{ArchiveReader, ArchiveTail, is_protected_document};
use crate::decode::{FormulaResources, decode_text_images, parse_page};
use crate::error::{ArchiveError, Error, Result, check_limit};
use crate::report::{DiagnosticCode, ParseWarnings};
use crate::{
    Document, DocumentMetadata, FormatVersion, Page, ParseLimits, ParseOptions, ParsedDocument,
    Progress, ProgressStage, StoredArchivePage, StoredNote, StoredNoteHeader,
    parse_note_bytes_with_limits, parse_page_manifest_bytes_with_limits,
    parse_stored_page_bytes_with_limits,
};

/// `TimeManager.INITIAL_TIME` from Samsung Notes 4.4.45.37, expressed in microseconds.
const DOCUMENT_TIMESTAMP_CUTOFF_US: i64 = 1_464_416_139_847_000;

/// Length of the ZIP portion, excluding Samsung's appended end tag.
pub fn archive_zip_length(bytes: &[u8]) -> Result<u64> {
    Ok(ArchiveTail::read(&mut Cursor::new(bytes))?.archive_length)
}

/// Parse a `.sdocx` ZIP archive from a reader.
pub(crate) fn parse_from_reader<R: Read + Seek>(
    reader: R,
    options: &ParseOptions,
) -> Result<Document> {
    parse_archive_from_reader(reader, options, ArchiveOutput::Document, &mut |_| {})
        .map(ParsedDocument::into_document)
}

/// Parse a `.sdocx` archive while retaining its physical page structure.
pub(crate) fn parse_detailed_from_reader<R: Read + Seek>(
    reader: R,
    options: &ParseOptions,
) -> Result<ParsedDocument> {
    parse_detailed_from_reader_with_progress(reader, options, &mut |_| {})
}

pub(crate) fn parse_detailed_from_reader_with_progress<R: Read + Seek>(
    reader: R,
    options: &ParseOptions,
    observer: &mut dyn FnMut(Progress),
) -> Result<ParsedDocument> {
    parse_archive_from_reader(reader, options, ArchiveOutput::DetailedDocument, observer)
}

enum ArchiveOutput {
    Document,
    DetailedDocument,
}

fn parse_archive_from_reader<R: Read + Seek>(
    mut reader: R,
    options: &ParseOptions,
    output: ArchiveOutput,
    observer: &mut dyn FnMut(Progress),
) -> Result<ParsedDocument> {
    observer(Progress::pending(ProgressStage::Archive));
    let protected_marker = is_protected_document(&mut reader)?;
    let tail = ArchiveTail::read(&mut reader)?;
    let retain_inspection_data = matches!(output, ArchiveOutput::DetailedDocument);
    let mut report = ParseWarnings::new(retain_inspection_data);
    let mut integrity = options
        .verify_integrity
        .then(|| IntegrityVerifier::new(retain_inspection_data));
    let appended_tag = parse_optional_end_tag(
        tail.end_tag.as_deref(),
        EndTagSource::Appended,
        &options.limits,
        &mut report,
    )?;
    let mut archive = match zip::ZipArchive::new(ArchiveReader::new(reader, tail.archive_length)?) {
        Ok(archive) => archive,
        Err(_) if protected_marker => return Err(Error::ProtectedDocument),
        Err(error) => return Err(ArchiveError(error).into()),
    };
    let ArchiveEntries {
        mut page_entries,
        media_entries,
    } = index_archive_entries(&mut archive, &options.limits)?;

    let selected_tag = match appended_tag {
        Some(tag) => Some(tag),
        None => parse_optional_end_tag(
            read_optional_entry(&mut archive, "end_tag.bin", &options.limits)?.as_deref(),
            EndTagSource::ArchiveEntry,
            &options.limits,
            &mut report,
        )?,
    };
    let mut metadata = DocumentMetadata::default();
    let (end_tag, end_tag_source) = match selected_tag {
        Some((tag, source)) => {
            apply_end_tag_metadata(&tag, &mut metadata);
            (Some(tag), Some(source))
        }
        None => (None, None),
    };

    let (mut note, stroke_resources) = read_note(
        &mut archive,
        &options.limits,
        retain_inspection_data && options.retain_note_source,
        &mut metadata,
        integrity.as_mut(),
    )?;

    // Parse pageIdInfo.dat (optional)
    let page_manifest =
        if let Some(buf) = read_optional_entry(&mut archive, "pageIdInfo.dat", &options.limits)? {
            let manifest = parse_page_manifest_bytes_with_limits(&buf, &options.limits)?;
            metadata.page_ids = manifest
                .entries
                .iter()
                .map(|entry| entry.page_id.clone())
                .collect();
            Some(manifest)
        } else {
            report.warning(
                DiagnosticCode::MissingPageManifest,
                None,
                || "pageIdInfo.dat is absent; using sorted archive entry names",
            );
            None
        };

    if page_entries.is_empty() {
        return Err(Error::Format("no .page files found in archive".into()));
    }
    check_limit("page count", options.limits.max_pages, page_entries.len())?;
    page_entries.sort();
    // Different raw names can decode to the same path. The debugger addresses
    // each stored page by its decoded name.
    if page_entries.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(Error::Format("ambiguous ZIP page name".into()));
    }

    let media = read_media_resources(
        &mut archive,
        media_entries,
        &options.limits,
        &mut metadata,
        observer,
    )?;
    if let Some(note) = &mut note {
        decode_text_images(&mut note.title, &media, "note.note", &mut report)?;
        decode_text_images(&mut note.body, &media, "note.note", &mut report)?;
    }
    if retain_inspection_data {
        if let Some(note) = &note {
            metadata.note_title = Some(note.title.clone());
            metadata.note_text = Some(note.body.clone());
        }
    } else if let Some(note) = note.take() {
        metadata.note_title = Some(note.title);
        metadata.note_text = Some(note.body);
    }

    let formula_resources = FormulaResources::new(&metadata);
    let mut page_records = Vec::with_capacity(page_entries.len());
    observer(Progress::new(
        ProgressStage::Pages,
        0,
        Some(page_entries.len()),
    ));
    for (page_index, (name, zip_index)) in page_entries.iter().enumerate() {
        let entry = archive.by_index(*zip_index).map_err(ArchiveError)?;
        let buf = read_zip_entry(entry, &options.limits)?;
        let stored_page = parse_stored_page_bytes_with_limits(&buf, &options.limits)?;
        if let Some(verifier) = &mut integrity {
            verifier.verify_page(&buf, &stored_page, name, &options.limits)?;
        }
        let (mut page, unknown_object_types) = parse_page(
            &buf,
            &stored_page,
            &options.limits,
            name,
            &mut report,
            &media,
            &formula_resources,
            &stroke_resources,
            observer,
        )?;

        for stroke in page.strokes_mut() {
            stroke_resources.resolve(stroke);
        }

        let file_id = Path::new(name)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(name);
        if file_id != stored_page.header.uuid {
            report.warning(DiagnosticCode::PageIdentifierMismatch, Some(name), || {
                format!(
                    "archive filename identifies page {file_id}, but its header identifies {}",
                    stored_page.header.uuid
                )
            });
        }
        if page.uuid != stored_page.header.uuid {
            return Err(Error::Format(format!(
                "{name}: semantic and physical page parsers disagree on the embedded UUID"
            )));
        }
        for raw in unknown_object_types {
            report.warning(DiagnosticCode::UnknownObjectType, Some(name), || {
                format!("retained unknown S Pen object type {raw}")
            });
        }

        page_records.push(ParsedPageRecord {
            semantic: page,
            archive_entry: name,
            stored: retain_inspection_data.then(|| StoredArchivePage {
                archive_entry: name.clone(),
                page: stored_page,
                source_bytes: options.retain_page_sources.then_some(buf),
            }),
        });
        observer(Progress::new(
            ProgressStage::Pages,
            page_index + 1,
            Some(page_entries.len()),
        ));
    }
    page_records = order_page_records(page_records, &metadata.page_ids, &mut report);
    if let Some(first) = page_records.first() {
        metadata.page_dimensions = Some((first.semantic.width, first.semantic.height));
        metadata.background_color = first.semantic.background_color;
    }
    let mut pages = Vec::with_capacity(page_records.len());
    let mut stored_pages = Vec::with_capacity(if retain_inspection_data {
        page_records.len()
    } else {
        0
    });
    for record in page_records {
        if report.is_enabled()
            && let Err(reason) =
                crate::model::page_background::template_pattern(&record.semantic, &metadata)
        {
            report.warning(
                DiagnosticCode::UnsupportedPageTemplate,
                Some(record.archive_entry),
                || format!("page {}: {reason}", record.semantic.uuid),
            );
        }
        pages.push(record.semantic);
        stored_pages.extend(record.stored);
    }
    let mut report = report.into_report();
    let integrity = integrity.map(|verifier| verifier.finish(page_manifest.as_ref(), &mut report));

    Ok(ParsedDocument {
        document: Document { pages, metadata },
        stored_pages,
        page_manifest,
        note,
        end_tag,
        end_tag_source,
        integrity,
        report,
    })
}

struct ParsedPageRecord<'a> {
    archive_entry: &'a str,
    semantic: Page,
    stored: Option<StoredArchivePage>,
}

fn order_page_records<'a>(
    mut records: Vec<ParsedPageRecord<'a>>,
    page_ids: &[String],
    report: &mut ParseWarnings,
) -> Vec<ParsedPageRecord<'a>> {
    let archive_ids = records.iter().map(|record| &record.semantic.uuid);
    let mut listed = page_ids.len();
    if archive_ids.take(listed).ne(page_ids) {
        let mut indexes_by_id: HashMap<String, VecDeque<usize>> = HashMap::new();
        for (index, record) in records.iter().enumerate() {
            indexes_by_id
                .entry(record.semantic.uuid.clone())
                .or_default()
                .push_back(index);
        }

        let mut remaining = records.into_iter().map(Some).collect::<Vec<_>>();
        let mut ordered = Vec::with_capacity(remaining.len());
        for page_id in page_ids {
            if let Some(index) = indexes_by_id.get_mut(page_id).and_then(VecDeque::pop_front) {
                ordered.extend(remaining[index].take());
            } else {
                report.warning(
                    DiagnosticCode::MissingPageEntry,
                    Some("pageIdInfo.dat"),
                    || format!("page manifest references missing page {page_id}"),
                );
            }
        }
        listed = ordered.len();
        ordered.extend(remaining.into_iter().flatten());
        records = ordered;
    }

    for record in &records[listed..] {
        report.warning(
            DiagnosticCode::UnlistedPageEntry,
            Some(record.archive_entry),
            || {
                format!(
                    "page {} is not listed in pageIdInfo.dat",
                    record.semantic.uuid
                )
            },
        );
    }
    records
}

struct ArchiveEntries {
    page_entries: Vec<(String, usize)>,
    media_entries: Vec<MediaArchiveEntry>,
}

fn index_archive_entries<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    limits: &ParseLimits,
) -> Result<ArchiveEntries> {
    check_limit(
        "archive entry count",
        limits.max_archive_entries,
        archive.len(),
    )?;

    let mut page_entries = Vec::new();
    let mut media_entries = Vec::new();
    let mut total_size = 0_u64;
    for zip_index in 0..archive.len() {
        let entry = archive.by_index(zip_index).map_err(ArchiveError)?;
        let size = entry.size();
        check_limit("archive entry size", limits.max_entry_size, size)?;
        total_size = total_size.checked_add(size).ok_or(Error::LimitExceeded {
            resource: "total uncompressed size",
            limit: limits.max_total_uncompressed_size,
            actual: u64::MAX,
        })?;
        check_limit(
            "total uncompressed size",
            limits.max_total_uncompressed_size,
            total_size,
        )?;

        let name = entry.name().map_err(ArchiveError)?;
        if name.ends_with(".page") {
            page_entries.push((name.to_string(), zip_index));
        }
        if name.starts_with("media/") && !entry.is_dir() {
            media_entries.push(MediaArchiveEntry {
                archive_id: media_archive_id(&name),
                name: name.into_owned(),
                zip_index,
            });
        }
    }
    Ok(ArchiveEntries {
        page_entries,
        media_entries,
    })
}

fn read_optional_entry<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
    limits: &ParseLimits,
) -> Result<Option<Vec<u8>>> {
    match archive.by_name(name) {
        Ok(entry) => read_zip_entry(entry, limits).map(Some),
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(error) => Err(ArchiveError(error).into()),
    }
}

fn read_zip_entry<R: Read>(
    mut entry: zip::read::ZipFile<'_, R>,
    limits: &ParseLimits,
) -> Result<Vec<u8>> {
    let declared_size = entry.size();
    check_limit("archive entry size", limits.max_entry_size, declared_size)?;
    let mut data = Vec::new();
    entry
        .by_ref()
        .take(declared_size.saturating_add(1))
        .read_to_end(&mut data)?;
    let actual_size = u64::try_from(data.len()).unwrap_or(u64::MAX);
    check_limit("archive entry size", limits.max_entry_size, actual_size)?;
    if actual_size != declared_size {
        let name = entry.name().map_err(ArchiveError)?;
        return Err(Error::Format(format!(
            "archive entry {name}: decoded size {actual_size} differs from declared size {declared_size}"
        )));
    }
    Ok(data)
}

fn parse_optional_end_tag(
    data: Option<&[u8]>,
    source: EndTagSource,
    limits: &ParseLimits,
    report: &mut ParseWarnings,
) -> Result<Option<(StoredEndTag, EndTagSource)>> {
    let Some(data) = data else {
        return Ok(None);
    };
    let parsed = parse_end_tag_bytes_with_limits(data, limits).and_then(|tag| {
        if tag.encryption_info()?.is_some() {
            return Err(Error::ProtectedDocument);
        }
        Ok(tag)
    });
    match parsed {
        Ok(tag) => Ok(Some((tag, source))),
        Err(error @ (Error::LimitExceeded { .. } | Error::ProtectedDocument)) => Err(error),
        Err(error) => {
            report.warning(
                DiagnosticCode::InvalidEndTag,
                (source == EndTagSource::ArchiveEntry).then_some("end_tag.bin"),
                || format!("{source:?}: {error}"),
            );
            Ok(None)
        }
    }
}

/// Converts a stored creation or modification time to Unix milliseconds.
///
/// Like Samsung Notes' `TimeManager.convertSdkTimeToAppTime`, this treats values
/// at or above [the cutoff](DOCUMENT_TIMESTAMP_CUTOFF_US) as microseconds and
/// smaller values as milliseconds.
fn document_timestamp_ms(value: i64) -> i64 {
    if value < DOCUMENT_TIMESTAMP_CUTOFF_US {
        value
    } else {
        value / 1_000
    }
}

fn apply_end_tag_metadata(tag: &StoredEndTag, metadata: &mut DocumentMetadata) {
    metadata.page_mode = Some(tag.page_mode);
    metadata.orientation = tag.new_orientation;
    metadata.format_version = u16::try_from(tag.format_version).ok().map(FormatVersion);
    let (created, modified) = match tag.display_timestamps {
        Some(times) => (times.created_time, times.modified_time),
        None => (tag.created_time, tag.modified_time),
    };
    metadata.created_ms = Some(document_timestamp_ms(created));
    metadata.modified_ms = Some(document_timestamp_ms(modified));
}

fn read_note<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    limits: &ParseLimits,
    retain_source: bool,
    metadata: &mut DocumentMetadata,
    integrity: Option<&mut IntegrityVerifier>,
) -> Result<(Option<StoredNote>, crate::StrokeResources)> {
    let mut stroke_resources = crate::StrokeResources::default();
    let Some(buf) = read_optional_entry(archive, "note.note", limits)? else {
        return Ok((None, stroke_resources));
    };
    let mut note = parse_note_bytes_with_limits(&buf, limits)?;
    match note.metadata_with_limits(&buf, limits) {
        Ok(extra) => {
            metadata.body_font_size_delta = extra.body_font_size_delta;
            if let Some(table) = extra.string_table {
                stroke_resources = crate::StrokeResources::from_owned_table(table);
            }
        }
        Err(_) => stroke_resources = crate::StrokeResources::unresolved(),
    }
    apply_note_metadata(&note.header, metadata);
    metadata.default_page_dimensions = note.default_page_dimensions();
    if let Some(verifier) = integrity {
        verifier.verify_note(&buf, &note);
    }
    metadata.flow_dimensions = Some((note.header.width, note.header.height));
    metadata.flow_page_padding = Some((
        note.header.page_horizontal_padding,
        note.header.page_vertical_padding,
    ));
    note.source_bytes = retain_source.then_some(buf);
    Ok((Some(note), stroke_resources))
}

fn apply_note_metadata(header: &StoredNoteHeader, metadata: &mut DocumentMetadata) {
    if metadata.format_version.is_none() {
        metadata.format_version = u16::try_from(header.format_version)
            .ok()
            .filter(|version| *version != 0)
            .map(FormatVersion);
    }
    metadata.dark_mode_compatibility = Some(header.inverts_background_color());
    metadata
        .created_ms
        .get_or_insert_with(|| document_timestamp_ms(header.created_time_raw));
    metadata
        .modified_ms
        .get_or_insert_with(|| document_timestamp_ms(header.modified_time_raw));
}

#[cfg(test)]
mod tests;
