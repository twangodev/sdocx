//! Private source-preserving PDF paper grafting and SingleX planning support.

mod assembly;
use assembly::*;
mod overlay;
#[cfg(test)]
use overlay::constrain_overlay_page_in_document;
pub(super) use overlay::render_singlex_pdf_paper_plan;
mod plan;
use plan::*;
mod segments;
mod source_pdf;
use source_pdf::*;
mod selection;

use crate::render::ContinuousBodyQuerySnapshot;

#[cfg(test)]
use lopdf::content::Content;
#[cfg(test)]
use lopdf::{Dictionary, Stream};
use lopdf::{Document, ObjectId};

use crate::{ArchiveResourceError, DocumentMetadata, PdfPaperRecord, PdfPaperRectangle};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(super) enum PdfPaperAdmissionError {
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

struct PreparedPdfPaperRecord {
    source_key: String,
    source_page_index: i32,
    source_page_id: ObjectId,
    saved_rectangle: PdfPaperRectangle,
    inferred: bool,
}

struct PreparedPdfPaperRecords {
    sources: std::collections::BTreeMap<String, ParsedPdf>,
    records: Vec<PreparedPdfPaperRecord>,
}

#[derive(Clone)]
struct ImportedSourcePage {
    source_key: String,
    source_page_index: i32,
    geometry: PageGeometry,
}

impl PdfPaperAdmissionError {
    pub(super) fn to_pdf_error(&self) -> super::PdfError {
        let (output_page_index, source_page_index, record_count) = match self {
            Self::UnsupportedTopology {
                output_page_index,
                source_page_index,
                record_count,
                ..
            } => (*output_page_index, *source_page_index, *record_count),
            Self::ExternalPdfUnavailable { record_index }
            | Self::NegativeBinding { record_index, .. }
            | Self::Binding { record_index, .. }
            | Self::SourceTooLarge { record_index, .. }
            | Self::InvalidPdf { record_index, .. }
            | Self::EmptyPdf { record_index, .. }
            | Self::NegativePageIndex { record_index, .. }
            | Self::PageIndexOutOfRange { record_index, .. } => (*record_index, 0, 1),
        };
        super::PdfError::UnsupportedPdfPaper {
            output_page_index,
            source_page_index,
            record_count,
        }
    }
}

/// Plan the positive, source-preserving SingleX subset. The source PDF is parsed
/// here so admission and rendering use the same bound resource and page identity.
pub(super) fn plan_singlex_pdf_paper(
    document: &crate::Document,
    layout: &crate::LayoutDocument,
    page_indices: &[usize],
    fixed_axis_profile: Option<super::paper_scale::FixedAxisProfile>,
    body_query_snapshot: Option<&ContinuousBodyQuerySnapshot>,
) -> Result<Option<SingleXPaperPlan>, PdfPaperAdmissionError> {
    let Some(admitted) = admit_singlex_pdf_paper(
        document,
        layout,
        page_indices,
        fixed_axis_profile,
        body_query_snapshot,
    )?
    else {
        return Ok(None);
    };
    plan_admitted_singlex_pdf_paper(admitted).map(Some)
}

/// Source identities and saved objects admitted before native page segmentation.
/// Keeping the bound PDF documents here makes planning and rendering share the
/// same source graph, without repeating archive resolution.
struct AdmittedSingleX<'a> {
    records: Vec<AdmittedPaperRecord>,
    source_page_index: usize,
    source_strokes: Vec<(usize, &'a crate::Stroke)>,
    parsed_sources: std::collections::BTreeMap<String, ParsedPdf>,
    note_width: u32,
    note_height: u32,
    default_height_i32: i32,
    fixed_axis_profile: Option<super::paper_scale::FixedAxisProfile>,
    body_query_snapshot: Option<&'a ContinuousBodyQuerySnapshot>,
}

struct AdmittedPaperRecord {
    saved_rectangle: PdfPaperRectangle,
    source: ImportedSourcePage,
}

fn admit_singlex_pdf_paper<'a>(
    document: &crate::Document,
    layout: &'a crate::LayoutDocument,
    page_indices: &[usize],
    fixed_axis_profile: Option<super::paper_scale::FixedAxisProfile>,
    body_query_snapshot: Option<&'a ContinuousBodyQuerySnapshot>,
) -> Result<Option<AdmittedSingleX<'a>>, PdfPaperAdmissionError> {
    if page_indices.is_empty() {
        return Ok(None);
    }
    let selected = page_indices
        .first()
        .and_then(|index| layout.pages.get(*index))
        .ok_or(PdfPaperAdmissionError::UnsupportedTopology {
            output_page_index: 0,
            source_page_index: 0,
            record_count: 0,
            reason: "SingleX PDF paper requires a selected visible page",
        })?;
    let records = selected
        .page
        .background
        .pdf_paper
        .as_deref()
        .unwrap_or_default();
    if records.is_empty() {
        return Ok(None);
    }
    let record_count = records.len();
    let reject = |output_page_index, reason| PdfPaperAdmissionError::UnsupportedTopology {
        output_page_index,
        source_page_index: selected.source_page_index,
        record_count,
        reason,
    };

    if document.metadata.page_mode != Some(1)
        || document.metadata.orientation != Some(0)
        || document.pages.len() != 1
        || layout.pages.len() != 1
        || page_indices != [0]
        || selected.source_page_index != 0
    {
        return Err(reject(
            0,
            "unsupported page mode, orientation, or page selection",
        ));
    }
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

    let PreparedPdfPaperRecords {
        sources: parsed_sources,
        records: prepared_records,
    } = prepare_pdf_paper_records(&document.metadata, records)?;
    for (record_index, record) in prepared_records.iter().enumerate() {
        if record.inferred {
            return Err(reject(
                record_index,
                "PDF-paper media binding must be authoritative",
            ));
        }
    }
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
        let source = parsed_sources
            .get(&record.source_key)
            .ok_or_else(|| reject(record_index, "resolved PDF-paper source is missing"))?;
        let source_page = source
            .doc
            .get_dictionary(record.source_page_id)
            .map_err(|_| reject(record_index, "source page dictionary is invalid"))?;
        let geometry = page_geometry(&source.doc, source_page)
            .map_err(|_| reject(record_index, "source page geometry is unsupported"))?;
        if geometry.user_unit != 1.0 {
            return Err(reject(
                record_index,
                "source pages with UserUnit other than 1 are not supported",
            ));
        }
        admitted_records.push(AdmittedPaperRecord {
            saved_rectangle: record.saved_rectangle,
            source: ImportedSourcePage {
                source_key: record.source_key,
                source_page_index: record.source_page_index,
                geometry,
            },
        });
    }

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

    Ok(Some(AdmittedSingleX {
        records: admitted_records,
        source_page_index: selected.source_page_index,
        source_strokes,
        parsed_sources,
        note_width,
        note_height,
        default_height_i32,
        fixed_axis_profile,
        body_query_snapshot,
    }))
}

fn rich_text_is_benign_blank(text: &crate::RichTextBox) -> bool {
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
fn prepare_pdf_paper_records(
    metadata: &DocumentMetadata,
    records: &[PdfPaperRecord],
) -> Result<PreparedPdfPaperRecords, PdfPaperAdmissionError> {
    let resolver = metadata.archive_resource_resolver();
    let mut sources = std::collections::BTreeMap::new();
    let mut prepared = Vec::with_capacity(records.len());
    for (record_index, record) in records.iter().enumerate() {
        if record.media_id == -1000 {
            return Err(PdfPaperAdmissionError::ExternalPdfUnavailable { record_index });
        }
        let media_id = u32::try_from(record.media_id).map_err(|_| {
            PdfPaperAdmissionError::NegativeBinding {
                record_index,
                media_id: record.media_id,
            }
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
        prepared.push(PreparedPdfPaperRecord {
            source_key: resource_name,
            source_page_index: record.page_index,
            source_page_id,
            saved_rectangle: record.rectangle,
            inferred: resolved.inferred,
        });
    }
    Ok(PreparedPdfPaperRecords {
        sources,
        records: prepared,
    })
}

#[cfg(test)]
const SDK_OVERLAY_PDF_UNITS_PER_NOTE_UNIT_AT_96_DPI: f64 = 0.75;

/// Wrap a full-note overlay with an independent physical page box and clip. The scene
/// retains complete selected object paths; only the PDF page's physical surface clips ink.
#[cfg(test)]
fn constrain_overlay_page(
    bytes: &[u8],
    page_number: u32,
    query_offset: i32,
    note_width: i32,
    note_height: i32,
    physical_size: [i32; 2],
    overlay_pdf_units_per_note_unit: f64,
) -> Result<Vec<u8>, String> {
    let mut pdf = Document::load_mem(bytes)
        .map(ParsedPdf::new)
        .map_err(|error| error.to_string())?;
    constrain_overlay_page_in_document(
        &mut pdf,
        page_number,
        query_offset,
        note_width,
        note_height,
        physical_size,
        overlay_pdf_units_per_note_unit,
    )?;
    let mut output = Vec::new();
    pdf.doc
        .save_to(&mut output)
        .map_err(|error| error.to_string())?;
    Ok(output)
}

#[cfg(test)]
fn transform_point(matrix: [f64; 6], point: [f64; 2]) -> [f64; 2] {
    [
        matrix[0] * point[0] + matrix[2] * point[1] + matrix[4],
        matrix[1] * point[0] + matrix[3] * point[1] + matrix[5],
    ]
}

#[cfg(test)]
mod tests;
