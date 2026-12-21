//! Render note slices and place their overlays on the physical output pages.

use lopdf::{Dictionary, Stream};

use super::admission::ImportedSourcePage;
use super::assembly::{
    OutputPage, ValidatedAssemblyInputs, assemble_validated_output_pages, validate_assembly_inputs,
};
use super::plan::SingleXPaperPlan;
use super::source_pdf::{
    ParsedPdf, contents_bytes, imported_overlay_placement, note_canvas_to_physical_affine,
    page_geometry,
};
use super::{GeneratedPdf, PdfError, PdfOptions, PdfOutput, PdfPageDiagnostics};
use crate::pdf::PdfPaperPage;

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
    source_layout: &crate::LayoutPage,
    plan: SingleXPaperPlan,
    render_options: &crate::RenderOptions,
    pdf_options: &PdfOptions,
    fonts: &crate::fonts::FontBook,
    cache: &mut crate::render::DocumentTextCache,
    observer: &mut dyn FnMut(crate::Progress),
) -> Result<PdfOutput, PdfError> {
    if !pdf_options.dpi.is_finite() || pdf_options.dpi <= 0.0 {
        return Err(PdfError::InvalidDpi);
    }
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
        .map_err(|_| PdfError::InvalidPageSize { page_index: 0 })?;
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
    let overlay = GeneratedPdf::from_scenes(&scenes, pdf_options, observer)?;
    let pages = scenes
        .into_iter()
        .enumerate()
        .map(|(index, scene)| {
            let mut report = PdfPageDiagnostics::from_rendered_page(0, scene.page);
            report.paper_page = Some(PdfPaperPage {
                index,
                count: plan.output_pages.len(),
            });
            report
        })
        .collect();
    let overlay_units = 72.0 / f64::from(pdf_options.dpi);
    let inputs = plan.validate_overlay(overlay, overlay_units)?;
    let assembled = assemble_validated_output_pages(inputs)
        .map_err(|_| PdfError::InvalidPageSize { page_index: 0 })?;
    Ok(PdfOutput::new(assembled, pages))
}

pub(super) fn output_page<'a>(
    page_index: usize,
    note_size: [u32; 2],
    source: Option<&'a ImportedSourcePage>,
    overlay_bytes: &'a [u8],
    overlay_units: f64,
) -> Result<OutputPage<'a>, PdfError> {
    let overlay_page_number =
        u32::try_from(page_index + 1).map_err(|_| PdfError::InvalidPageSize { page_index })?;
    let Some(source) = source else {
        return Ok(OutputPage::OverlayOnly {
            overlay_bytes,
            overlay_page_number,
        });
    };
    let display_to_source = imported_overlay_placement(
        &source.geometry,
        note_size.map(f64::from),
        0.0,
        overlay_units,
    )
    .map_err(|_| PdfError::InvalidPageSize { page_index })?;
    Ok(OutputPage::Imported {
        source_key: &source.source_key,
        source_page_index: source.source_page_index,
        overlay_bytes,
        overlay_page_number,
        display_to_source,
        clip: source.geometry.crop,
    })
}

impl SingleXPaperPlan {
    fn validate_overlay(
        &self,
        overlay: GeneratedPdf,
        overlay_units: f64,
    ) -> Result<ValidatedAssemblyInputs<'_>, PdfError> {
        let constrained_overlay_bytes = self.constrain_overlay(overlay, overlay_units)?;
        let outputs = self
            .output_pages
            .iter()
            .enumerate()
            .map(|(index, output)| {
                output_page(
                    index,
                    [self.note_width, output.scene_height],
                    output.imported_source.as_ref(),
                    &constrained_overlay_bytes,
                    overlay_units,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        validate_assembly_inputs(&self.parsed_sources, &outputs)
            .map_err(|_| PdfError::InvalidPageSize { page_index: 0 })
    }

    fn constrain_overlay(
        &self,
        mut overlay: GeneratedPdf,
        overlay_units: f64,
    ) -> Result<Vec<u8>, PdfError> {
        let mut output_overlay = overlay
            .take_document()
            .map(ParsedPdf::new)
            .map_err(|_| PdfError::InvalidPageSize { page_index: 0 })?;
        for (index, output) in self.output_pages.iter().enumerate() {
            if output.imported_source.is_some() {
                continue;
            }
            let page_number = u32::try_from(index + 1)
                .map_err(|_| PdfError::InvalidPageSize { page_index: index })?;
            constrain_overlay_page_in_document(
                &mut output_overlay,
                page_number,
                0,
                i32::try_from(self.note_width)
                    .map_err(|_| PdfError::InvalidPageSize { page_index: index })?,
                i32::try_from(output.scene_height)
                    .map_err(|_| PdfError::InvalidPageSize { page_index: index })?,
                [output.physical_width as i32, output.physical_height as i32],
                overlay_units,
            )
            .map_err(|_| PdfError::InvalidPageSize { page_index: index })?;
        }
        overlay
            .serialize(output_overlay.doc)
            .map_err(|_| PdfError::InvalidPageSize { page_index: 0 })?;
        Ok(overlay.bytes)
    }
}

pub(super) fn constrain_overlay_page_in_document(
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
mod tests {
    use super::*;

    #[test]
    fn paper_run_owners_follow_each_runs_actual_clip_and_ignore_empty_overlap() {
        let mut owners = PaperRunOwners::new();
        let first = (7, 10, 11);
        let second = (7, 11, 12);
        let repeated_line = (8, 12, 13);
        let fringe = (9, 13, 14);
        let tied = (10, 14, 15);
        for (page, clip) in [(0, (0.0, 10.0)), (1, (10.0, 20.0))] {
            consider_paper_run_owner(&mut owners, first, page, (8.0, 11.0), clip);
            consider_paper_run_owner(&mut owners, second, page, (9.0, 13.0), clip);
            consider_paper_run_owner(&mut owners, repeated_line, page, (12.0, 13.0), clip);
            consider_paper_run_owner(&mut owners, fringe, page, (20.0, 21.0), clip);
            consider_paper_run_owner(&mut owners, tied, page, (9.0, 11.0), clip);
        }
        assert_eq!(owners.get(&first).map(|owner| owner.page_index), Some(0));
        assert_eq!(owners.get(&second).map(|owner| owner.page_index), Some(1));
        assert_eq!(
            owners.get(&repeated_line).map(|owner| owner.page_index),
            Some(1)
        );
        assert!(!owners.contains_key(&fringe));
        assert_eq!(owners.get(&tied).map(|owner| owner.page_index), Some(0));
    }
}
