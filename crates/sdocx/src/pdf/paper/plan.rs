//! Plan imported and continuation pages with the native SingleX queries.

use crate::PdfPaperRectangle;
use crate::render::ContinuousBodyQuerySnapshot;

use super::admission::{AdmittedSingleX, ImportedSourcePage, PdfPaperAdmissionError};
use super::source_pdf::ParsedPdf;
use super::{segments, selection};

/// A page in the measured SingleX output stream. The native query has already
/// selected its objects; `scene_height` covers the physical surface so selected
/// geometry can cross the query edge and be clipped by the final page box.
pub(super) struct SingleXOutputPage {
    pub(super) query_y: u32,
    pub(super) scene_height: u32,
    pub(super) physical_width: f64,
    pub(super) physical_height: f64,
    pub(super) imported_source: Option<ImportedSourcePage>,
    pub(super) selected_objects: Vec<usize>,
}

pub(super) struct SingleXPaperPlan {
    pub(super) parsed_sources: std::collections::BTreeMap<String, ParsedPdf>,
    pub(super) note_width: u32,
    pub(super) note_height: u32,
    pub(super) output_pages: Vec<SingleXOutputPage>,
}

pub(super) fn plan_admitted_singlex_pdf_paper(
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
                samsung_sheet_size([note_width_i32, slice.height]).ok_or_else(|| {
                    reject(
                        output_pages.len(),
                        "continuation surface dimensions overflow",
                    )
                })?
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

pub(super) fn samsung_sheet_size<T: TryInto<i32>>([width, height]: [T; 2]) -> Option<[f64; 2]> {
    const SHEET_WIDTH_PT: i32 = 600;
    let height = native_surface_height(
        SHEET_WIDTH_PT,
        height.try_into().ok()?,
        width.try_into().ok()?,
    )
    .ok()?;
    Some([f64::from(SHEET_WIDTH_PT), f64::from(height)])
}

/// Reproduce the measured SingleX integer AddPage height calculation. Query height and
/// physical output height remain separate because this truncating scale can undershoot.
pub(super) fn native_surface_height(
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
