//! Resolve imported PDF pages and validate the continuous canvas layout.

use lopdf::{Document, ObjectId};

use crate::render::ContinuousBodyQuerySnapshot;
use crate::{
    ArchiveResourceError, DocumentMetadata, DocumentOrientation, LayoutDocument, LayoutPage,
    PageMode, PdfPaperRecord, PdfPaperRectangle,
};

use super::PdfError;
use super::assembly::catalog_is_page_tree_only;
use super::scale::FixedAxisProfile;
use super::source_pdf::{PageGeometry, ParsedPdf, page_geometry};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(super) enum PdfPaperAdmissionError {
    #[error("unsupported PDF paper record {record_index}: {reason}")]
    UnsupportedSource {
        record_index: usize,
        record_count: usize,
        reason: &'static str,
    },
    #[error("unsupported SingleX PDF paper at output page {output_page_index}: {reason}")]
    UnsupportedTopology {
        output_page_index: usize,
        source_page_index: usize,
        record_count: usize,
        reason: &'static str,
    },
    #[error(
        "PDF paper record {record_index} refers to external PDF paper (-1000), which has no archive source"
    )]
    ExternalPdfUnavailable { record_index: usize },
    #[error("PDF paper record {record_index} has invalid negative media ID {media_id}")]
    NegativeBinding { record_index: usize, media_id: i32 },
    #[error("PDF paper record {record_index} media ID {media_id} could not be resolved: {source}")]
    Binding {
        record_index: usize,
        media_id: u32,
        #[source]
        source: ArchiveResourceError,
    },
    #[error(
        "PDF paper record {record_index} source {resource:?} exceeds the 1 GiB admission limit"
    )]
    SourceTooLarge {
        record_index: usize,
        resource: String,
    },
    #[error("PDF paper record {record_index} source {resource:?} is not a readable PDF: {message}")]
    InvalidPdf {
        record_index: usize,
        resource: String,
        message: String,
    },
    #[error("PDF paper record {record_index} source {resource:?} has no pages")]
    EmptyPdf {
        record_index: usize,
        resource: String,
    },
    #[error("PDF paper record {record_index} has negative source page index {page_index}")]
    NegativePageIndex {
        record_index: usize,
        page_index: i32,
    },
    #[error(
        "PDF paper record {record_index} source page index {page_index} is out of range for {resource:?} ({page_count} pages)"
    )]
    PageIndexOutOfRange {
        record_index: usize,
        resource: String,
        page_index: i32,
        page_count: usize,
    },
}

pub(super) struct PreparedPdfPaperRecord {
    pub(super) source_key: String,
    pub(super) source_page_index: i32,
    source_page_id: ObjectId,
    saved_rectangle: PdfPaperRectangle,
    pub(super) inferred: bool,
}

pub(super) struct PreparedPdfPaperRecords {
    pub(super) sources: std::collections::BTreeMap<String, ParsedPdf>,
    pub(super) records: Vec<PreparedPdfPaperRecord>,
}

impl PreparedPdfPaperRecord {
    pub(super) fn into_source_page(
        self,
        sources: &std::collections::BTreeMap<String, ParsedPdf>,
    ) -> Result<ImportedSourcePage, &'static str> {
        if self.inferred {
            return Err("PDF-paper media binding must be authoritative");
        }
        let source = sources
            .get(&self.source_key)
            .ok_or("resolved PDF-paper source is missing")?;
        let page = source
            .doc
            .get_dictionary(self.source_page_id)
            .map_err(|_| "source page dictionary is invalid")?;
        let geometry =
            page_geometry(&source.doc, page).map_err(|_| "source page geometry is unsupported")?;
        Ok(ImportedSourcePage {
            source_key: self.source_key,
            source_page_index: self.source_page_index,
            source_page_id: self.source_page_id,
            geometry,
        })
    }
}

impl PdfPaperAdmissionError {
    pub(super) fn index(&self) -> usize {
        use PdfPaperAdmissionError::*;
        match self {
            UnsupportedTopology {
                output_page_index, ..
            } => *output_page_index,
            UnsupportedSource { record_index, .. }
            | ExternalPdfUnavailable { record_index }
            | NegativeBinding { record_index, .. }
            | Binding { record_index, .. }
            | SourceTooLarge { record_index, .. }
            | InvalidPdf { record_index, .. }
            | EmptyPdf { record_index, .. }
            | NegativePageIndex { record_index, .. }
            | PageIndexOutOfRange { record_index, .. } => *record_index,
        }
    }
}

impl From<PdfPaperAdmissionError> for PdfError {
    fn from(error: PdfPaperAdmissionError) -> Self {
        let (source_page_index, record_count) = match error {
            PdfPaperAdmissionError::UnsupportedTopology {
                source_page_index,
                record_count,
                ..
            } => (source_page_index, record_count),
            PdfPaperAdmissionError::UnsupportedSource { record_count, .. } => (0, record_count),
            _ => (0, 1),
        };
        Self::UnsupportedPdfPaper {
            output_page_index: error.index(),
            source_page_index,
            record_count,
        }
    }
}

/// Source identities and saved objects admitted before native page segmentation.
/// Keeping the bound PDF documents here makes planning and rendering share the
/// same source graph, without repeating archive resolution.
pub(super) struct AdmittedSingleX<'a> {
    pub(super) records: Vec<AdmittedPaperRecord>,
    pub(super) source_page_index: usize,
    pub(super) source_strokes: Vec<(usize, &'a crate::Stroke)>,
    pub(super) parsed_sources: std::collections::BTreeMap<String, ParsedPdf>,
    pub(super) note_width: u32,
    pub(super) note_height: u32,
    pub(super) default_height_i32: i32,
    pub(super) fixed_axis_profile: Option<FixedAxisProfile>,
    pub(super) body_query_snapshot: Option<&'a ContinuousBodyQuerySnapshot>,
}

pub(super) struct AdmittedPaperRecord {
    pub(super) saved_rectangle: PdfPaperRectangle,
    pub(super) source: ImportedSourcePage,
}

#[derive(Clone)]
pub(super) struct ImportedSourcePage {
    pub(super) source_key: String,
    pub(super) source_page_index: i32,
    pub(super) source_page_id: ObjectId,
    pub(super) geometry: PageGeometry,
}

pub(super) fn paper_records(page: &LayoutPage) -> &[PdfPaperRecord] {
    page.page
        .background
        .pdf_paper
        .as_deref()
        .unwrap_or_default()
}

pub(super) fn select_singlex<'a>(
    document: &crate::Document,
    layout: &LayoutDocument,
    selected_pages: &[&'a LayoutPage],
) -> Result<Option<&'a LayoutPage>, PdfPaperAdmissionError> {
    let Some((output_page_index, selected)) = selected_pages
        .iter()
        .copied()
        .enumerate()
        .find(|(_, page)| !paper_records(page).is_empty())
    else {
        return Ok(None);
    };
    // The caller resolves and bounds-checks every selected visible index. A
    // single selection from a one-page layout therefore selects visible page 0.
    if document.metadata.page_mode() != Some(PageMode::ContinuousCanvas)
        || document.metadata.orientation() != Some(DocumentOrientation::Portrait)
        || document.pages.len() != 1
        || layout.pages.len() != 1
        || selected_pages.len() != 1
        || selected.source_page_index != 0
    {
        return Err(PdfPaperAdmissionError::UnsupportedTopology {
            output_page_index,
            source_page_index: selected.source_page_index,
            record_count: paper_records(selected).len(),
            reason: "unsupported page mode, orientation, or page selection",
        });
    }
    Ok(Some(selected))
}

pub(super) fn admit_singlex_pdf_paper<'a>(
    document: &crate::Document,
    selected: &'a LayoutPage,
    fixed_axis_profile: Option<FixedAxisProfile>,
    body_query_snapshot: Option<&'a ContinuousBodyQuerySnapshot>,
) -> Result<AdmittedSingleX<'a>, PdfPaperAdmissionError> {
    let records = paper_records(selected);
    let record_count = records.len();
    let reject = |output_page_index, reason| PdfPaperAdmissionError::UnsupportedTopology {
        output_page_index,
        source_page_index: selected.source_page_index,
        record_count,
        reason,
    };

    // The renderer inserts a validated inspection TextBox into layout output
    // for the source-owned continuous body. It is metadata plumbing rather
    // than a saved page object; exclude only the node whose association with
    // the authoritative body has been checked by LayoutPage.
    let verified_body = selected.single_page_continuous_body(document);
    let inspection_object_index = verified_body
        .as_ref()
        .and_then(|_| selected.body_text_slice().map(|body| body.object_index));
    let body_requires_query = document
        .metadata
        .note_text
        .as_ref()
        .is_some_and(|text| !rich_text_is_benign_blank(text));
    let body_has_unowned_source =
        selected.body_text.is_some() && document.metadata.note_text.is_none();
    let body_query_axis_matches = document
        .metadata
        .flow_dimensions
        .is_some_and(|(flow_width, _)| flow_width == selected.page.width);
    let body_has_unsupported_content = body_has_unowned_source
        || (body_requires_query && (body_query_snapshot.is_none() || !body_query_axis_matches));
    if body_has_unsupported_content {
        return Err(reject(
            0,
            "visible continuous body text or inline objects are not supported by this PDF-paper route",
        ));
    }
    let native_default_color = |color: Option<crate::Color>| {
        color.is_none_or(|color| {
            color
                == (crate::Color {
                    r: 252,
                    g: 252,
                    b: 252,
                })
        })
    };
    let first_source_page = u32::try_from(records[0].page_index).ok();
    let supported_template = match selected.page.template {
        None => true,
        Some(crate::PageTemplate {
            source: crate::PageTemplateSource::CustomPdf { page_index },
            ..
        }) => first_source_page == Some(page_index),
        Some(_) => false,
    };
    if !native_default_color(document.metadata.background_color)
        || !native_default_color(selected.page.background_color)
        || document.metadata.dark_mode_compatibility == Some(true)
        || selected.page.background.template_uri.is_some()
        || selected.page.background.image_id.is_some()
        || selected
            .page
            .background
            .template_type
            .is_some_and(|kind| kind != 0)
        || !supported_template
    {
        return Err(reject(
            0,
            "only the native default page background and PDF template are supported",
        ));
    }
    let Some((note_width, note_height)) = document.metadata.page_dimensions else {
        return Err(reject(0, "native note dimensions are missing"));
    };
    let Some((_, default_height)) = document.metadata.default_page_dimensions else {
        return Err(reject(0, "native default page dimensions are missing"));
    };
    if note_width == 0 || note_height == 0 || default_height == 0 {
        return Err(reject(0, "native note dimensions must be positive"));
    }
    let [record_validation_width, record_validation_height] = fixed_axis_profile
        .map(|profile| profile.source_dimensions)
        .unwrap_or([note_width, note_height]);
    let default_height_i32 = i32::try_from(default_height)
        .map_err(|_| reject(0, "default page height exceeds native range"))?;
    let record_validation_width_i32 = i32::try_from(record_validation_width)
        .map_err(|_| reject(0, "source note width exceeds native range"))?;
    let record_validation_height_i32 = i32::try_from(record_validation_height)
        .map_err(|_| reject(0, "source note height exceeds native range"))?;
    let mut expected_y = 0_i32;
    for (record_index, record) in records.iter().enumerate() {
        let PdfPaperRectangle::Integer([0, top, right, bottom]) = record.rectangle else {
            return Err(reject(
                record_index,
                "PDF-paper records must use modern integer rectangles",
            ));
        };
        if top != expected_y
            || right != record_validation_width_i32
            || bottom <= top
            || bottom > record_validation_height_i32
        {
            return Err(reject(
                record_index,
                "PDF-paper records must be contiguous, top-aligned, full-width, and within the note",
            ));
        }
        if record.page_index < 0 {
            return Err(reject(
                record_index,
                "PDF-paper source page indexes must be nonnegative",
            ));
        }
        expected_y = bottom;
    }

    let AdmittedSources {
        parsed_sources,
        records: admitted_records,
    } = admit_sources(&document.metadata, records)?;
    let source_strokes = selected
        .page
        .objects
        .iter()
        .enumerate()
        .filter(|(index, _)| Some(*index) != inspection_object_index)
        .map(
            |(index, object)| match (&object.render_layer, &object.content) {
                (crate::ObjectRenderLayer::Base, crate::PageObjectContent::Stroke(stroke)) => {
                    Ok((index, stroke))
                }
                _ => Err(reject(
                    0,
                    "only root-level base-layer saved strokes are supported",
                )),
            },
        )
        .collect::<Result<Vec<_>, PdfPaperAdmissionError>>()?;
    for (_, stroke) in &source_strokes {
        let Some(rendering) = stroke.rendering.as_ref() else {
            return Err(reject(0, "saved stroke rendering metadata is required"));
        };
        // Native ObjectStroke selection uses geometry/pen size, independent
        // of IsGenerated; retain this serialized provenance bit while applying
        // the same supported-style gates as ordinary saved strokes.
        if rendering.properties.replay_only
            || rendering.properties.eraser
            || rendering.properties.rainbow_effect
            || rendering.properties.reveal_mode
        {
            return Err(reject(0, "non-ordinary stroke styles are not supported"));
        }
    }

    Ok(AdmittedSingleX {
        records: admitted_records,
        source_page_index: selected.source_page_index,
        source_strokes,
        parsed_sources,
        note_width,
        note_height,
        default_height_i32,
        fixed_axis_profile,
        body_query_snapshot,
    })
}

pub(super) struct AdmittedSources {
    pub(super) parsed_sources: std::collections::BTreeMap<String, ParsedPdf>,
    pub(super) records: Vec<AdmittedPaperRecord>,
}

pub(super) fn admit_sources(
    metadata: &DocumentMetadata,
    records: &[PdfPaperRecord],
) -> Result<AdmittedSources, PdfPaperAdmissionError> {
    let reject = |record_index, reason| PdfPaperAdmissionError::UnsupportedSource {
        record_index,
        record_count: records.len(),
        reason,
    };
    let PreparedPdfPaperRecords {
        sources: parsed_sources,
        records: prepared_records,
    } = prepare_pdf_paper_records(metadata, records)?;
    if parsed_sources.len() > 1 {
        for source in parsed_sources.values() {
            if !catalog_is_page_tree_only(&source.doc).unwrap_or(false) {
                return Err(reject(
                    0,
                    "multiple PDF-paper sources require page-tree-only catalogs",
                ));
            }
        }
    }
    let mut admitted_records = Vec::with_capacity(prepared_records.len());
    for (record_index, record) in prepared_records.into_iter().enumerate() {
        let saved_rectangle = record.saved_rectangle;
        let source = record
            .into_source_page(&parsed_sources)
            .map_err(|reason| reject(record_index, reason))?;
        if source.geometry.user_unit != 1.0 {
            return Err(reject(
                record_index,
                "source pages with UserUnit other than 1 are not supported",
            ));
        }
        admitted_records.push(AdmittedPaperRecord {
            saved_rectangle,
            source,
        });
    }

    Ok(AdmittedSources {
        parsed_sources,
        records: admitted_records,
    })
}

pub(super) fn rich_text_is_benign_blank(text: &crate::RichTextBox) -> bool {
    // Native controls establish empty and LF-only text as not visible. Spaces,
    // tabs, CR, and other Unicode whitespace are deliberately not generalized
    // from that result: they may still affect native line measurement/cuts.
    // Widget HasVisibleText scans source UTF-16, independent of foreground,
    // font size or margins. Its paragraph fallback additionally admits bullets;
    // keep paragraph kinds restricted to Alignment and ParsingState below.
    let utf16_len = text.text.encode_utf16().count();
    text.text.chars().all(|character| character == '\n')
        && text.object_spans.is_empty()
        && text.runs.is_empty()
        && text.text_area_type.is_none()
        && text.bbox == crate::BoundingBox::default()
        && text.rotation_degrees.is_none()
        && text.highlight_color.is_none()
        && !text.underline
        && text
            .font_size
            .is_none_or(|size| size.is_finite() && size > 0.0)
        && text.text_sections.iter().all(|section| {
            section.start_utf16 >= 0
                && section.length_utf16 >= 0
                && section
                    .start_utf16
                    .checked_add(section.length_utf16)
                    .and_then(|end| usize::try_from(end).ok())
                    .is_some_and(|end| end <= utf16_len)
        })
        && text.margins.is_none_or(|margins| {
            margins
                .iter()
                .all(|value| value.is_finite() && *value >= 0.0)
        })
        && text.gravity.is_none_or(|gravity| gravity == 0)
        && text.spans.iter().all(|span| match span.kind {
            crate::RichTextSpanType::FontSize => {
                matches!(span.payload.len(), 4 | 8)
                    && span
                        .font_size_value()
                        .is_some_and(|size| size.is_finite() && size > 0.0)
            }
            crate::RichTextSpanType::ForegroundColor => matches!(span.payload.len(), 4 | 8),
            _ => false,
        })
        && text.spans.iter().all(|span| {
            span.start_utf16 <= span.end_utf16
                && usize::try_from(span.end_utf16).is_ok_and(|end| end <= utf16_len)
        })
        && text
            .paragraphs
            .iter()
            .all(|paragraph| match paragraph.kind {
                crate::RichTextParagraphType::Alignment => {
                    matches!(
                        paragraph.alignment(),
                        Some(
                            crate::ParagraphAlignment::Left
                                | crate::ParagraphAlignment::Right
                                | crate::ParagraphAlignment::Center
                                | crate::ParagraphAlignment::Both
                        )
                    )
                }
                crate::RichTextParagraphType::ParsingState => paragraph.is_parsed().is_some(),
                _ => false,
            })
}

/// Resolve saved PDF records in order and parse each bound source once.
pub(super) fn prepare_pdf_paper_records(
    metadata: &DocumentMetadata,
    records: &[PdfPaperRecord],
) -> Result<PreparedPdfPaperRecords, PdfPaperAdmissionError> {
    let resolver = metadata.archive_resource_resolver();
    let mut sources = std::collections::BTreeMap::new();
    let records = records
        .iter()
        .enumerate()
        .map(|(index, record)| prepare_pdf_paper_record(&resolver, &mut sources, index, record))
        .collect::<Result<_, _>>()?;
    Ok(PreparedPdfPaperRecords { sources, records })
}

pub(super) fn prepare_pdf_paper_record(
    resolver: &crate::ArchiveResourceResolver<'_>,
    sources: &mut std::collections::BTreeMap<String, ParsedPdf>,
    record_index: usize,
    record: &PdfPaperRecord,
) -> Result<PreparedPdfPaperRecord, PdfPaperAdmissionError> {
    if record.media_id == -1000 {
        return Err(PdfPaperAdmissionError::ExternalPdfUnavailable { record_index });
    }
    let media_id =
        u32::try_from(record.media_id).map_err(|_| PdfPaperAdmissionError::NegativeBinding {
            record_index,
            media_id: record.media_id,
        })?;
    let resolved =
        resolver
            .resolve(media_id)
            .map_err(|source| PdfPaperAdmissionError::Binding {
                record_index,
                media_id,
                source,
            })?;
    let resource_name = resolved.resource.name.clone();
    if !sources.contains_key(&resource_name) {
        if resolved.data.len() > 1024 * 1024 * 1024 {
            return Err(PdfPaperAdmissionError::SourceTooLarge {
                record_index,
                resource: resource_name,
            });
        }
        let doc = Document::load_mem(resolved.data).map_err(|error| {
            PdfPaperAdmissionError::InvalidPdf {
                record_index,
                resource: resource_name.clone(),
                message: error.to_string(),
            }
        })?;
        let source = ParsedPdf::new(doc);
        if source.pages.is_empty() {
            return Err(PdfPaperAdmissionError::EmptyPdf {
                record_index,
                resource: resource_name,
            });
        }
        sources.insert(resource_name.clone(), source);
    }
    if record.page_index < 0 {
        return Err(PdfPaperAdmissionError::NegativePageIndex {
            record_index,
            page_index: record.page_index,
        });
    }
    let source = sources
        .get(&resource_name)
        .expect("source inserted or already cached");
    let page_number = u32::try_from(record.page_index)
        .ok()
        .and_then(|index| index.checked_add(1));
    let Some(&source_page_id) = page_number.and_then(|number| source.pages.get(&number)) else {
        return Err(PdfPaperAdmissionError::PageIndexOutOfRange {
            record_index,
            resource: resource_name,
            page_index: record.page_index,
            page_count: source.pages.len(),
        });
    };
    Ok(PreparedPdfPaperRecord {
        source_key: resource_name,
        source_page_index: record.page_index,
        source_page_id,
        saved_rectangle: record.rectangle,
        inferred: resolved.inferred,
    })
}
