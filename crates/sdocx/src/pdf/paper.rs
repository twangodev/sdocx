//! Private source-preserving PDF paper grafting and SingleX planning support.

mod assembly;
use assembly::*;
mod segments;
mod source_pdf;
use source_pdf::*;
mod selection;

use crate::render::ContinuousBodyQuerySnapshot;

#[cfg(test)]
use lopdf::content::Content;
use lopdf::{Dictionary, Document, ObjectId, Stream};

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

/// A page in the measured SingleX output stream. The native query has already
/// selected its objects; `scene_height` covers the physical surface so selected
/// geometry can cross the query edge and be clipped by the final page box.
struct SingleXOutputPage {
    query_y: u32,
    scene_height: u32,
    physical_width: f64,
    physical_height: f64,
    imported_source: Option<ImportedSourcePage>,
    selected_objects: Vec<usize>,
}

pub(super) struct SingleXPaperPlan {
    parsed_sources: std::collections::BTreeMap<String, ParsedPdf>,
    note_width: u32,
    note_height: u32,
    output_pages: Vec<SingleXOutputPage>,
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

fn plan_admitted_singlex_pdf_paper(
    admitted: AdmittedSingleX<'_>,
) -> Result<SingleXPaperPlan, PdfPaperAdmissionError> {
    let AdmittedSingleX {
        records,
        source_page_index,
        source_strokes,
        parsed_sources,
        note_width,
        note_height,
        default_height_i32,
        fixed_axis_profile,
        body_query_snapshot,
    } = admitted;
    let reject = |output_page_index, reason| PdfPaperAdmissionError::UnsupportedTopology {
        output_page_index,
        source_page_index,
        record_count: records.len(),
        reason,
    };

    struct BodyQueries<'a> {
        snapshot: Option<&'a ContinuousBodyQuerySnapshot>,
    }
    impl segments::SegmentQueries for BodyQueries<'_> {
        fn body_cut(
            &self,
            band: [f32; 4],
        ) -> Result<segments::BodyCutObservation, segments::PlanError> {
            let Some(snapshot) = self.snapshot else {
                return Ok(segments::BodyCutObservation {
                    visible: false,
                    line_index: None,
                    line_count: 0,
                    line_rect: [0.0; 4],
                });
            };
            let observation: crate::render::BodyQueryObservation = snapshot.query(band);
            Ok(segments::BodyCutObservation {
                visible: observation.visible,
                line_index: observation
                    .line_index
                    .map(i32::try_from)
                    .transpose()
                    .map_err(|_| segments::PlanError::ArithmeticOverflow)?,
                line_count: i32::try_from(observation.line_count)
                    .map_err(|_| segments::PlanError::ArithmeticOverflow)?,
                line_rect: observation.line_rect,
            })
        }
    }
    let resolved = records
        .iter()
        .enumerate()
        .map(|(record_index, record)| {
            Ok(segments::ResolvedRecord {
                source_key: &record.source.source_key,
                page_index: record.source.source_page_index,
                rectangle: {
                    let rectangle = segments::RuntimeRect::from_saved(record.saved_rectangle)
                        .map_err(|_| {
                            reject(record_index, "PDF-paper record geometry is invalid")
                        })?;
                    match fixed_axis_profile {
                        Some(profile) => rectangle.scaled(profile.scale).map_err(|_| {
                            reject(record_index, "scaled PDF-paper record geometry is invalid")
                        })?,
                        None => rectangle,
                    }
                },
                source_record_index: record_index,
            })
        })
        .collect::<Result<Vec<_>, PdfPaperAdmissionError>>()?;
    let note_width_i32 =
        i32::try_from(note_width).map_err(|_| reject(0, "note width exceeds native range"))?;
    let note_height_i32 =
        i32::try_from(note_height).map_err(|_| reject(0, "note height exceeds native range"))?;
    let segments = segments::plan_segments(
        note_width_i32,
        note_height_i32,
        default_height_i32,
        &resolved,
        &BodyQueries {
            snapshot: body_query_snapshot,
        },
    )
    .map_err(|_| reject(0, "native page segmentation is unsupported"))?;

    let use_scaled_slices = fixed_axis_profile.is_some_and(|profile| profile.scale != 1.0);
    let mut output_pages = Vec::new();
    let mut imported_record_count = 0_usize;
    let mut ordinary_pages_started = false;
    for segment in segments {
        let imported = matches!(segment, segments::Segment::Imported(_));
        if imported && ordinary_pages_started {
            return Err(reject(
                output_pages.len(),
                "PDF-paper records must map one-to-one to an imported prefix segment",
            ));
        }
        if !imported {
            ordinary_pages_started = true;
        }
        for (record_index, slice) in segment.into_slices() {
            let imported_source = if let Some(record_index) = record_index {
                let Some(record) = records
                    .get(record_index)
                    .filter(|_| record_index == imported_record_count)
                else {
                    return Err(reject(
                        output_pages.len(),
                        "PDF-paper segment records are not in source order",
                    ));
                };
                let matches_slice = if use_scaled_slices {
                    resolved[record_index].rectangle.matches_native_slice(
                        slice.y,
                        slice.height,
                        default_height_i32,
                    )
                } else {
                    match record.saved_rectangle {
                        PdfPaperRectangle::Integer([0, top, _, bottom]) => {
                            slice.y == top && slice.height == bottom - top
                        }
                        _ => false,
                    }
                };
                if !matches_slice {
                    return Err(reject(
                        output_pages.len(),
                        "native imported slice does not match its saved PDF-paper rectangle",
                    ));
                }
                imported_record_count += 1;
                Some(record.source.clone())
            } else {
                None
            };
            let query = [
                0.0,
                slice.y as f32,
                note_width as f32,
                slice.y.checked_add(slice.height).ok_or_else(|| {
                    reject(
                        output_pages.len(),
                        "query band overflows native coordinates",
                    )
                })? as f32,
            ];
            let mut selected_objects = Vec::new();
            for (object_index, stroke) in &source_strokes {
                match selection::admit_stroke(stroke, query) {
                    selection::StrokeAdmission::Admit => selected_objects.push(*object_index),
                    selection::StrokeAdmission::Reject => {}
                    selection::StrokeAdmission::Unsupported(_) => {
                        return Err(reject(
                            output_pages.len(),
                            "stroke admission geometry is unsupported",
                        ));
                    }
                }
            }
            let [physical_width, physical_height] = if let Some(imported_source) = &imported_source
            {
                imported_source.geometry.display_size
            } else {
                let height =
                    native_surface_height(600, slice.height, note_width_i32).map_err(|_| {
                        reject(
                            output_pages.len(),
                            "continuation surface dimensions overflow",
                        )
                    })?;
                [600.0, f64::from(height)]
            };
            let note_scale = physical_width / f64::from(note_width);
            let scene_height_f64 = (physical_height / note_scale).ceil();
            if !scene_height_f64.is_finite()
                || scene_height_f64 <= 0.0
                || scene_height_f64 > f64::from(u32::MAX)
            {
                return Err(reject(
                    output_pages.len(),
                    "physical scene viewport is invalid",
                ));
            }
            let scene_height = scene_height_f64 as u32;
            if scene_height == 0 || slice.y < 0 || slice.height <= 0 || slice.y >= note_height_i32 {
                return Err(reject(
                    output_pages.len(),
                    "query slice is outside the note",
                ));
            }
            output_pages.push(SingleXOutputPage {
                query_y: slice.y as u32,
                scene_height,
                physical_width,
                physical_height,
                imported_source,
                selected_objects,
            });
        }
    }
    if imported_record_count != records.len() {
        return Err(reject(
            output_pages.len(),
            "native segmentation did not import every contiguous PDF-paper record",
        ));
    }
    if output_pages.is_empty() {
        return Err(reject(0, "native segmentation produced no output pages"));
    }

    Ok(SingleXPaperPlan {
        parsed_sources,
        note_width,
        note_height,
        output_pages,
    })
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

struct PaperRunOwner {
    page_index: usize,
    overlap: f64,
}

type PaperRunOwners = std::collections::HashMap<(usize, usize, usize), PaperRunOwner>;

fn consider_paper_run_owner(
    owners: &mut PaperRunOwners,
    key: (usize, usize, usize),
    page_index: usize,
    ink: (f64, f64),
    clip: (f64, f64),
) {
    let overlap = (ink.1.min(clip.1) - ink.0.max(clip.0)).max(0.0);
    if overlap <= 0.0 {
        return;
    }
    let owner = owners.entry(key).or_insert(PaperRunOwner {
        page_index,
        overlap,
    });
    if overlap > owner.overlap {
        *owner = PaperRunOwner {
            page_index,
            overlap,
        };
    }
}

/// Render complete admitted objects into physical-covering per-page scenes, then
/// graft each scene once over its retained vector source page or continuation page.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_singlex_pdf_paper_plan(
    document: &crate::Document,
    layout: &crate::LayoutDocument,
    plan: SingleXPaperPlan,
    render_options: &crate::RenderOptions,
    pdf_options: &super::PdfOptions,
    fonts: &crate::fonts::FontBook,
    cache: &mut crate::render::DocumentTextCache,
    observer: &mut dyn FnMut(crate::Progress),
) -> Result<super::PdfOutput, super::PdfError> {
    if !pdf_options.dpi.is_finite() || pdf_options.dpi <= 0.0 {
        return Err(super::PdfError::InvalidDpi);
    }
    let source_layout = layout.pages.first().ok_or(super::PdfError::EmptyDocument)?;
    let mut scene_page = crate::LayoutPage {
        source_page_index: source_layout.source_page_index,
        page: crate::Page {
            uuid: source_layout.page.uuid.clone(),
            width: plan.note_width,
            height: plan.note_height,
            content_bbox: source_layout.page.content_bbox,
            background_color: source_layout.page.background_color,
            template: source_layout.page.template,
            background: source_layout.page.background.clone(),
            objects: Vec::new(),
        },
        body_text: source_layout.body_text.clone(),
    };
    scene_page.page.background.pdf_paper = None;
    let inspection_object_index = source_layout
        .single_page_continuous_body(document)
        .and_then(|_| {
            source_layout
                .body_text_slice()
                .map(|body| body.object_index)
        });
    // Each scene puts the validated inspection node first, regardless of its
    // position in the source layout. PreparedBodyText intercepts it and paints
    // the full source body into this slice.
    let mut body_text = scene_page.body_text.take();
    if let (Some(_), Some(body)) = (inspection_object_index, body_text.as_mut()) {
        body.object_index = 0;
    } else {
        body_text = None;
    }
    scene_page.body_text = body_text;
    let original_objects = &source_layout.page.objects;
    // PageSceneRequest borrows each page. Keep the page clones alive for the render call.
    let mut scene_pages = Vec::with_capacity(plan.output_pages.len());
    for output in &plan.output_pages {
        let mut page = scene_page.clone();
        page.page.objects = Vec::with_capacity(
            output.selected_objects.len() + usize::from(inspection_object_index.is_some()),
        );
        if let Some(index) = inspection_object_index {
            page.page.objects.push(original_objects[index].clone());
        }
        page.page.objects.extend(
            output
                .selected_objects
                .iter()
                .map(|index| original_objects[*index].clone()),
        );
        scene_pages.push(page);
    }
    let requests = plan
        .output_pages
        .iter()
        .zip(&scene_pages)
        .map(|(output, page)| {
            crate::render::PageSceneRequest::sliced(
                page,
                output.query_y,
                output.scene_height,
                false,
            )
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| super::PdfError::InvalidPageSize { page_index: 0 })?;
    let mut scenes = cache.render_layout_page_scene_requests(
        document,
        &requests,
        render_options,
        fonts,
        observer,
    );
    // The scene viewport rounds up to cover the physical page. Choose one
    // extraction owner per source line using the actual physical clip, while
    // retaining every intersecting scene's visible glyph outlines.
    let mut owners = PaperRunOwners::new();
    for (page_index, (scene, output)) in scenes.iter().zip(&plan.output_pages).enumerate() {
        let clip_top = f64::from(output.query_y);
        let clip_bottom =
            clip_top + output.physical_height * f64::from(plan.note_width) / output.physical_width;
        for (_, line) in scene.text.paper_lines() {
            consider_paper_run_owner(
                &mut owners,
                (
                    line.line_index,
                    line.source_char_start,
                    line.source_char_end,
                ),
                page_index,
                (line.top, line.bottom),
                (clip_top, clip_bottom),
            );
        }
    }
    for (page_index, scene) in scenes.iter_mut().enumerate() {
        let nonowners = scene
            .text
            .paper_lines()
            .filter_map(|(id, line)| {
                let owner = owners
                    .get(&(
                        line.line_index,
                        line.source_char_start,
                        line.source_char_end,
                    ))
                    .map(|owner| owner.page_index);
                (owner != Some(page_index)).then_some((id, owner.is_none()))
            })
            .collect::<Vec<_>>();
        for (id, outside_all_clips) in nonowners {
            if outside_all_clips && scene.text.omit_outside_paper_clip(id) {
                continue;
            }
            scene.text.set_visual_only(id);
        }
    }
    let overlay = super::GeneratedPdf::from_scenes(&scenes, pdf_options, observer)?;
    let pages = scenes
        .into_iter()
        .map(|scene| super::PdfPageDiagnostics::from_rendered_page(0, scene.page))
        .collect();
    let overlay_units = 72.0 / f64::from(pdf_options.dpi);
    let inputs = plan.validate_overlay(overlay, overlay_units)?;
    let assembled = assemble_validated_output_pages(inputs)
        .map_err(|_| super::PdfError::InvalidPageSize { page_index: 0 })?;
    Ok(super::PdfOutput::new(assembled, pages))
}

impl SingleXPaperPlan {
    fn validate_overlay(
        &self,
        overlay: super::GeneratedPdf,
        overlay_units: f64,
    ) -> Result<ValidatedAssemblyInputs<'_>, super::PdfError> {
        let constrained_overlay_bytes = self.constrain_overlay(overlay, overlay_units)?;
        let mut outputs = Vec::with_capacity(self.output_pages.len());
        for (index, output) in self.output_pages.iter().enumerate() {
            let overlay_page_number = u32::try_from(index + 1)
                .map_err(|_| super::PdfError::InvalidPageSize { page_index: index })?;
            if let Some(imported_source) = &output.imported_source {
                let display_to_source = imported_overlay_placement(
                    &imported_source.geometry,
                    [f64::from(self.note_width), f64::from(output.scene_height)],
                    0.0,
                    overlay_units,
                )
                .map_err(|_| super::PdfError::InvalidPageSize { page_index: index })?;
                outputs.push(OutputPage::Imported {
                    source_key: &imported_source.source_key,
                    source_page_index: imported_source.source_page_index,
                    overlay_bytes: &constrained_overlay_bytes,
                    overlay_page_number,
                    display_to_source,
                    clip: imported_source.geometry.crop,
                });
            } else {
                outputs.push(OutputPage::OverlayOnly {
                    overlay_bytes: &constrained_overlay_bytes,
                    overlay_page_number,
                });
            }
        }
        validate_assembly_inputs(&self.parsed_sources, &outputs)
            .map_err(|_| super::PdfError::InvalidPageSize { page_index: 0 })
    }

    fn constrain_overlay(
        &self,
        mut overlay: super::GeneratedPdf,
        overlay_units: f64,
    ) -> Result<Vec<u8>, super::PdfError> {
        let mut output_overlay = overlay
            .take_document()
            .map(ParsedPdf::new)
            .map_err(|_| super::PdfError::InvalidPageSize { page_index: 0 })?;
        for (index, output) in self.output_pages.iter().enumerate() {
            if output.imported_source.is_some() {
                continue;
            }
            let page_number = u32::try_from(index + 1)
                .map_err(|_| super::PdfError::InvalidPageSize { page_index: index })?;
            constrain_overlay_page_in_document(
                &mut output_overlay,
                page_number,
                0,
                i32::try_from(self.note_width)
                    .map_err(|_| super::PdfError::InvalidPageSize { page_index: index })?,
                i32::try_from(output.scene_height)
                    .map_err(|_| super::PdfError::InvalidPageSize { page_index: index })?,
                [output.physical_width as i32, output.physical_height as i32],
                overlay_units,
            )
            .map_err(|_| super::PdfError::InvalidPageSize { page_index: index })?;
        }
        overlay
            .serialize(output_overlay.doc)
            .map_err(|_| super::PdfError::InvalidPageSize { page_index: 0 })?;
        Ok(overlay.bytes)
    }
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

/// Reproduce the measured SingleX integer AddPage height calculation. Query height and
/// physical output height remain separate because this truncating scale can undershoot.
fn native_surface_height(
    output_width: i32,
    query_height: i32,
    note_width: i32,
) -> Result<i32, String> {
    if output_width <= 0 || query_height <= 0 || note_width <= 0 {
        return Err("native page dimensions must be positive".into());
    }
    let height = output_width
        .checked_mul(query_height)
        .ok_or("native output page height overflow")?
        / note_width;
    if height <= 0 {
        return Err("native output page height is empty".into());
    }
    Ok(height)
}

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

fn constrain_overlay_page_in_document(
    overlay: &mut ParsedPdf,
    page_number: u32,
    query_offset: i32,
    note_width: i32,
    note_height: i32,
    physical_size: [i32; 2],
    overlay_pdf_units_per_note_unit: f64,
) -> Result<(), String> {
    let [physical_width, physical_height] = physical_size;
    if query_offset < 0
        || note_width <= 0
        || note_height <= 0
        || physical_width <= 0
        || physical_height <= 0
        || query_offset >= note_height
    {
        return Err("note and physical surface dimensions must be positive".into());
    }
    // Constraining a page changes its geometry and contents, leaving the page tree intact.
    let page_id = *overlay
        .pages
        .get(&page_number)
        .ok_or("missing overlay page")?;
    let pdf = &mut overlay.doc;
    let page = pdf
        .get_dictionary(page_id)
        .map_err(|error| error.to_string())?
        .clone();
    let geometry = page_geometry(pdf, &page)?;
    if !overlay_pdf_units_per_note_unit.is_finite() || overlay_pdf_units_per_note_unit <= 0.0 {
        return Err("overlay PDF scale must be finite and positive".into());
    }
    let expected_crop = [
        0.0,
        0.0,
        f64::from(note_width) * overlay_pdf_units_per_note_unit,
        f64::from(note_height) * overlay_pdf_units_per_note_unit,
    ];
    if geometry.page_to_display != [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]
        || geometry
            .crop
            .iter()
            .zip(expected_crop)
            .any(|(actual, expected)| (actual - expected).abs() > 1e-6)
    {
        return Err("SDK overlay page must have an origin-zero, unrotated 96-DPI scene box".into());
    }
    let content = contents_bytes(pdf, &page)?;
    let [pdf_scale, _, _, _, _, translate_y] = note_canvas_to_physical_affine(
        [f64::from(note_width), f64::from(note_height)],
        f64::from(query_offset),
        [f64::from(physical_width), f64::from(physical_height)],
        overlay_pdf_units_per_note_unit,
    )?;
    let prefix = format!(
        "q 0 0 {physical_width} {physical_height} re W n {pdf_scale:.12} 0 0 {pdf_scale:.12} 0 {translate_y:.12} cm\n"
    );
    let prefix_id = pdf.add_object(Stream::new(Dictionary::new(), prefix.into_bytes()));
    let body_id = pdf.add_object(Stream::new(Dictionary::new(), content));
    let suffix_id = pdf.add_object(Stream::new(Dictionary::new(), b"Q\n".to_vec()));
    let dict = pdf
        .get_dictionary_mut(page_id)
        .map_err(|error| error.to_string())?;
    dict.set(
        "MediaBox",
        vec![
            0.into(),
            0.into(),
            physical_width.into(),
            physical_height.into(),
        ],
    );
    dict.set(
        "CropBox",
        vec![
            0.into(),
            0.into(),
            physical_width.into(),
            physical_height.into(),
        ],
    );
    dict.set("Rotate", 0);
    dict.set("UserUnit", 1);
    dict.set(
        "Contents",
        vec![prefix_id.into(), body_id.into(), suffix_id.into()],
    );
    Ok(())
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
