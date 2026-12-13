use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::archive_tail::{ArchiveReader, ArchiveTail};
use crate::end_tag::{EndTagSource, StoredEndTag, parse_end_tag_bytes_with_limits};
use crate::error::{Error, Result, check_limit};
use crate::formula::FormulaResources;
use crate::image::decode_text_images;
use crate::integrity::IntegrityVerifier;
use crate::media::{
    MediaBindings, MediaResolver, media_archive_id, parse_media_manifest_bytes_with_limits,
};
use crate::note::{StoredNoteHeader, parse_note_bytes_with_limits};
use crate::page::parse_page;
use crate::report::{DiagnosticCode, ParseWarnings};
use crate::storage::{
    ParsedDocument, StoredArchivePage, parse_page_manifest_bytes_with_limits,
    parse_stored_page_bytes_with_limits,
};
use crate::types::{Document, DocumentMetadata, FormatVersion, MediaAsset, Page};
use crate::{ArchiveResource, ArchiveResourceContent};
use crate::{ParseLimits, ParseOptions, Progress, ProgressStage};

const PROTECTED_DOCUMENT_MARKER: &[u8] = b"Document for S-Pen SDK";

/// Parse a `.sdocx` ZIP archive from a reader.
pub fn parse_from_reader<R: Read + Seek>(reader: R, options: &ParseOptions) -> Result<Document> {
    parse_archive_from_reader(reader, options, ArchiveOutput::Document, &mut |_| {})
        .map(ParsedDocument::into_document)
}

/// Parse a `.sdocx` archive while retaining its physical page structure.
pub fn parse_detailed_from_reader<R: Read + Seek>(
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
        Err(error) => return Err(error.into()),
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

    let mut note = None;
    let mut stroke_resources = crate::StrokeResources::default();

    // Parse note.note (optional)
    if let Some(buf) = read_optional_entry(&mut archive, "note.note", &options.limits)? {
        let mut parsed_note = parse_note_bytes_with_limits(&buf, &options.limits)?;
        match parsed_note.metadata_with_limits(&buf, &options.limits) {
            Ok(extra) => {
                metadata.body_font_size_delta = extra.body_font_size_delta;
                if let Some(table) = extra.string_table {
                    stroke_resources = crate::StrokeResources::from_owned_table(table);
                }
            }
            Err(_) => stroke_resources = crate::StrokeResources::unresolved(),
        }
        apply_note_metadata(&parsed_note.header, &mut metadata);
        metadata.default_page_dimensions = parsed_note.default_page_dimensions();
        if let Some(verifier) = &mut integrity {
            verifier.verify_note(&buf, &parsed_note);
        }
        metadata.flow_dimensions = Some((parsed_note.header.width, parsed_note.header.height));
        metadata.flow_page_padding = Some((
            parsed_note.header.page_horizontal_padding,
            parsed_note.header.page_vertical_padding,
        ));
        parsed_note.source_bytes =
            (retain_inspection_data && options.retain_note_source).then_some(buf);
        note = Some(parsed_note);
    }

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

    (metadata.media_assets, metadata.archive_resources) =
        parse_media_resources(&mut archive, media_entries, &options.limits, observer)?;
    metadata.media_manifest = metadata
        .archive_resources
        .iter()
        .find(|resource| resource.name == "media/mediaInfo.dat")
        .and_then(|resource| resource.data(&metadata.media_assets))
        .map(|bytes| parse_media_manifest_bytes_with_limits(bytes, &options.limits))
        .transpose()?;
    // zip 9 indexes raw bytes. Reuse the decoded media paths, including legacy
    // names that cannot be looked up by their UTF-8 spelling.
    let media_names: HashSet<_> = metadata
        .archive_resources
        .iter()
        .map(|resource| resource.name.as_str())
        .collect();
    if media_names.len() != metadata.archive_resources.len() {
        return Err(Error::Format("ambiguous ZIP media name".into()));
    }
    let media = MediaResolver::new(
        MediaBindings::new(
            metadata.media_manifest.as_ref(),
            media_names.iter().copied(),
        ),
        &metadata.media_assets,
        move |name| media_names.contains(name),
    );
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
        let buf = read_zip_entry(archive.by_index(*zip_index)?, &options.limits)?;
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
                crate::page_background::template_pattern(&record.semantic, &metadata)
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

struct MediaArchiveEntry {
    name: String,
    zip_index: usize,
    archive_id: Option<u32>,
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
        let entry = archive.by_index(zip_index)?;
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

        let name = entry.name()?;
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
        Err(error) => Err(error.into()),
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
        let name = entry.name()?;
        return Err(Error::Format(format!(
            "archive entry {name}: decoded size {actual_size} differs from declared size {declared_size}"
        )));
    }
    Ok(data)
}

fn is_protected_document<R: Read + Seek>(reader: &mut R) -> std::io::Result<bool> {
    let len = reader.seek(SeekFrom::End(0))?;
    reader.seek(SeekFrom::Start(0))?;

    let mut magic = [0_u8; 4];
    let magic_len = reader.read(&mut magic)?;
    if magic_len >= 2 && &magic[..2] == b"PK" {
        reader.seek(SeekFrom::Start(0))?;
        return Ok(false);
    }

    let tail_len = len.min(4096);
    reader.seek(SeekFrom::Start(len.saturating_sub(tail_len)))?;
    let mut tail = Vec::new();
    reader.take(tail_len).read_to_end(&mut tail)?;
    reader.seek(SeekFrom::Start(0))?;

    Ok(tail
        .windows(PROTECTED_DOCUMENT_MARKER.len())
        .any(|window| window == PROTECTED_DOCUMENT_MARKER))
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

fn apply_end_tag_metadata(tag: &StoredEndTag, metadata: &mut DocumentMetadata) {
    metadata.page_mode = Some(tag.page_mode);
    metadata.orientation = tag.new_orientation;
    metadata.format_version = u16::try_from(tag.format_version).ok().map(FormatVersion);
    metadata.created_ms = Some(
        tag.display_timestamps
            .map_or(tag.created_time, |times| times.created_time),
    );
    metadata.modified_ms = Some(
        tag.display_timestamps
            .map_or(tag.modified_time, |times| times.modified_time),
    );
}

fn apply_note_metadata(header: &StoredNoteHeader, metadata: &mut DocumentMetadata) {
    if metadata.format_version.is_none() {
        metadata.format_version = u16::try_from(header.format_version)
            .ok()
            .filter(|version| *version != 0)
            .map(FormatVersion);
    }
    metadata.dark_mode_compatibility = Some(header.inverts_background_color());
    metadata.created_ms.get_or_insert(header.created_time_raw);
    metadata.modified_ms.get_or_insert(header.modified_time_raw);
}

fn parse_media_resources<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    mut entries: Vec<MediaArchiveEntry>,
    limits: &ParseLimits,
    observer: &mut dyn FnMut(Progress),
) -> Result<(Vec<MediaAsset>, Vec<ArchiveResource>)> {
    entries.sort_by(|left, right| {
        left.archive_id
            .map_or(u64::MAX, u64::from)
            .cmp(&right.archive_id.map_or(u64::MAX, u64::from))
            .then_with(|| left.name.cmp(&right.name))
    });

    let mut assets = Vec::new();
    let mut resources = Vec::with_capacity(entries.len());
    let mut progress =
        crate::progress::WorkProgress::new(observer, ProgressStage::Resources, entries.len());
    for MediaArchiveEntry {
        name,
        zip_index,
        archive_id,
    } in entries
    {
        let data = read_zip_entry(archive.by_index(zip_index)?, limits)?;
        let lower = name.to_ascii_lowercase();
        let mime_type = image_mime_type(&lower);
        let content = if let Some(mime_type) = mime_type {
            let media_index = assets.len();
            assets.push(MediaAsset {
                archive_id,
                name: name.clone(),
                mime_type: mime_type.to_owned(),
                data,
            });
            ArchiveResourceContent::MediaAsset { media_index }
        } else {
            ArchiveResourceContent::Opaque { data }
        };
        resources.push(ArchiveResource {
            name,
            archive_id,
            content,
        });
        progress.advance(1);
    }
    Ok((assets, resources))
}

fn image_mime_type(lower: &str) -> Option<&'static str> {
    if lower.ends_with(".png") {
        Some("image/png")
    } else if lower.ends_with(".webp") {
        Some("image/webp")
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        Some("image/jpeg")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{ParsedPageRecord, media_archive_id, order_page_records, parse_from_reader};
    use crate::types::{BoundingBox, Page};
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
}
