use std::collections::BTreeSet;

use crate::binary::Reader;
use crate::decode::{decode_stroke, decode_stroke_after_base};
use crate::error::{Error, Result, check_limit};
use crate::formula::FormulaResources;
use crate::image::{decode_image, decode_text_images};
use crate::media::MediaResolver;
use crate::note::parse_page_text_box;
use crate::object::read_bbox;
use crate::progress::WorkProgress;
use crate::report::{DiagnosticCode, ParseWarnings};
use crate::shape::{decode_line, decode_shape};
use crate::storage::{StoredObject, StoredPage};
use crate::types::{
    BoundingBox, Color, ObjectType, Page, PageElement, PageTemplate, PageTemplateSource,
    PdfPaperRecord, PdfPaperRectangle,
};
use crate::{ParseLimits, Progress, ProgressStage};

#[allow(clippy::too_many_arguments)] // Keeps parse context explicit at the page boundary.
pub(crate) fn parse_page(
    data: &[u8],
    stored: &StoredPage,
    limits: &ParseLimits,
    archive_entry: &str,
    report: &mut ParseWarnings,
    media: &MediaResolver,
    formula_resources: &FormulaResources<'_>,
    stroke_resources: &crate::StrokeResources,
    observer: &mut dyn FnMut(Progress),
) -> Result<(Page, BTreeSet<u32>)> {
    let header = &stored.header;
    let current_layer_index = usize::from(stored.layers.current_layer_index);
    let mut inventory = PageObjectInventory {
        stroke_count: 0,
        unknown_types: report.is_enabled().then(BTreeSet::new),
    };
    let mut current_layer_object_count = 0;
    for (index, layer) in stored.layers.layers.iter().enumerate() {
        let object_count = inventory.inspect_objects(&layer.objects, data, limits)?;
        if index == current_layer_index {
            current_layer_object_count = object_count;
        }
    }
    check_limit(
        "strokes per page",
        limits.max_strokes_per_page,
        inventory.stroke_count,
    )?;
    let current_layer = &stored.layers.layers[current_layer_index];
    let mut page = Page {
        uuid: header.uuid.clone(),
        width: header.width,
        height: header.height,
        content_bbox: BoundingBox::default(),
        background_color: None,
        template: None,
        background: Default::default(),
        objects: Vec::new(),
    };
    parse_page_properties(data, stored, &mut page)?;
    let mut decoder = PageDecoder {
        page_uuid: &page.uuid,
        media,
        limits,
        archive_entry,
        report,
        formula_resources,
        stroke_resources,
        progress: WorkProgress::new(observer, ProgressStage::Objects, current_layer_object_count),
    };
    page.objects = decoder.decode_objects(data, &current_layer.objects)?;
    Ok((page, inventory.unknown_types.unwrap_or_default()))
}

struct PageObjectInventory {
    stroke_count: usize,
    unknown_types: Option<BTreeSet<u32>>,
}

impl PageObjectInventory {
    fn inspect_objects(
        &mut self,
        objects: &[StoredObject],
        data: &[u8],
        limits: &ParseLimits,
    ) -> Result<usize> {
        let mut object_count = objects.len();
        for object in objects {
            match object.object_type {
                ObjectType::Stroke => self.stroke_count = self.stroke_count.saturating_add(1),
                ObjectType::Formula => {
                    let strokes = object.validate_formula_and_count_strokes(data, limits)?;
                    self.stroke_count = self.stroke_count.saturating_add(strokes);
                }
                ObjectType::Other(raw) => {
                    if let Some(types) = &mut self.unknown_types {
                        types.insert(raw);
                    }
                }
                _ => {}
            }
            object_count += self.inspect_objects(&object.children, data, limits)?;
        }
        Ok(object_count)
    }
}

fn count_objects(objects: &[StoredObject]) -> usize {
    objects
        .iter()
        .map(|object| 1 + count_objects(&object.children))
        .sum()
}

struct PageDecoder<'a, 'doc, 'p> {
    page_uuid: &'a str,
    media: &'a MediaResolver,
    limits: &'a ParseLimits,
    archive_entry: &'a str,
    report: &'a mut ParseWarnings,
    formula_resources: &'a FormulaResources<'doc>,
    stroke_resources: &'a crate::StrokeResources,
    progress: WorkProgress<'p>,
}

impl PageDecoder<'_, '_, '_> {
    fn decode_formula_content(
        &mut self,
        data: &[u8],
        object: &StoredObject,
    ) -> Result<Option<crate::PageObjectContent>> {
        use crate::{ObjectRenderLayer, PageObject, PageObjectContent};
        let mut content = None;
        let mut formula =
            object
                .formula_for_page(data, self.limits)
                .map_err(|error| match error {
                    Error::Format(message) => Error::Format(format!(
                        "page {}: formula at 0x{:x}: {message}",
                        self.page_uuid, object.payload_offset
                    )),
                    error => error,
                })?;
        match formula.select_render_source(self.formula_resources, false, None) {
            crate::formula::FormulaRenderSelection::StrokeFallback => {
                content = Some(PageObjectContent::Container(
                    formula
                        .into_fallback_strokes()
                        .map(|formula_stroke| PageObject {
                            render_layer: ObjectRenderLayer::Base,
                            source_offset: Some(object.payload_offset),
                            content: PageObjectContent::Stroke(formula_stroke.stroke),
                        })
                        .collect(),
                ));
            }
            crate::formula::FormulaRenderSelection::Hidden => {}
            crate::formula::FormulaRenderSelection::ImageSelected {
                result_rect: Some(result_rect),
                ..
            } => {
                self.stroke_resources.resolve_formula(&mut formula);
                let bounds = crate::formula::bounds::formula_drawn_bounds(
                    &formula,
                    self.stroke_resources.is_complete(),
                );
                let media_id = formula
                    .latex_image_media_id
                    .and_then(|id| u32::try_from(id).ok());
                let resolved_media = media_id.and_then(|id| self.media.resolve(Some(id)).ok());
                let placement =
                    bounds
                        .zip(resolved_media)
                        .and_then(|([left, top, _, _], (media_index, _))| {
                            let rect = [
                                left + result_rect.x_min as f32,
                                top + result_rect.y_min as f32,
                                left + result_rect.x_max as f32,
                                top + result_rect.y_max as f32,
                            ];
                            rect.iter().all(|coord| coord.is_finite()).then_some((
                                media_index,
                                BoundingBox {
                                    x_min: f64::from(rect[0]),
                                    y_min: f64::from(rect[1]),
                                    x_max: f64::from(rect[2]),
                                    y_max: f64::from(rect[3]),
                                },
                            ))
                        });
                if let Some((media_index, bbox)) = placement {
                    content = Some(PageObjectContent::Element(PageElement::FormulaImage(
                        crate::PlacedImage {
                            bbox,
                            rotation_degrees: None,
                            media_id,
                            media_index: Some(media_index),
                            crop_rect: None,
                            original_bbox: None,
                            border_media_id: None,
                            original_media_id: None,
                            nine_patch: None,
                            fill_effect_transparency: 0.0,
                        },
                    )));
                } else {
                    self.report.warning(
                        DiagnosticCode::UnsupportedObjectType,
                        Some(self.archive_entry),
                        || format!("page {}: Formula at 0x{:x}: native bitmap selected but its page origin cannot be derived from resolved visible child bounds and result rectangle", self.page_uuid, object.payload_offset),
                    );
                }
            }
            crate::formula::FormulaRenderSelection::ImageSelected { .. }
            | crate::formula::FormulaRenderSelection::CachedImageSelected { .. }
            | crate::formula::FormulaRenderSelection::Unsupported(_) => {
                self.report.warning(
                    DiagnosticCode::UnsupportedObjectType,
                    Some(self.archive_entry),
                    || format!(
                        "page {}: Formula at 0x{:x}: image route or media decode is not available to the page renderer; source retained in stored page data when requested",
                        self.page_uuid, object.payload_offset
                    ),
                );
            }
        }
        Ok(content)
    }

    fn decode_objects(
        &mut self,
        data: &[u8],
        objects: &[StoredObject],
    ) -> Result<Vec<crate::PageObject>> {
        use crate::{ObjectRenderLayer, PageObject, PageObjectContent};
        let mut decoded_objects = Vec::with_capacity(objects.len());
        for object in objects {
            let payload = object
                .payload(data)
                .ok_or_else(|| Error::Format("object payload is outside its page".into()))?;
            let mut base_reader = Reader::new(payload, "object payload");
            let mut base = crate::object::ObjectBaseSource::read(&mut base_reader).ok();
            if !matches!(object.object_type, ObjectType::Other(_))
                && base.as_ref().is_some_and(|base| !base.is_visible())
            {
                self.progress.advance(1 + count_objects(&object.children));
                continue;
            }
            let mut content = None;
            if object.object_type == ObjectType::Stroke {
                let decoded = if let Some(base) = base.take() {
                    let frames = Reader::at(payload, base_reader.position(), "stroke object")?;
                    decode_stroke_after_base(base.into_owned(), frames, self.limits)
                } else {
                    decode_stroke(payload, self.limits)
                };
                let stroke = decoded.map_err(|error| match error {
                    Error::Format(message) => Error::Format(format!(
                        "page {}: stroke at 0x{:x}: {message}",
                        self.page_uuid, object.payload_offset
                    )),
                    error => error,
                })?;
                content = Some(PageObjectContent::Stroke(stroke));
            } else if object.object_type == ObjectType::TextBox {
                let mut decoded =
                    parse_page_text_box(payload, self.limits).map_err(|error| match error {
                        Error::Format(message) => Error::Format(format!(
                            "page {}: text box at 0x{:x}: {message}",
                            self.page_uuid, object.payload_offset
                        )),
                        error => error,
                    })?;
                decode_text_images(
                    &mut decoded.text_box,
                    self.media,
                    self.archive_entry,
                    self.report,
                )?;
                if !decoded.unsupported.is_empty() {
                    self.report.warning(
                        DiagnosticCode::UnsupportedTextBoxFeature,
                        Some(self.archive_entry),
                        || {
                            format!(
                                "page {}: text box at 0x{:x}: incomplete semantic support for {}",
                                self.page_uuid,
                                object.payload_offset,
                                decoded.unsupported.join(", ")
                            )
                        },
                    );
                }
                check_limit(
                    "objects per page",
                    self.limits.max_objects_per_page,
                    decoded_objects.len() + 1,
                )?;
                content = Some(PageObjectContent::Element(PageElement::TextBox(
                    decoded.text_box,
                )));
            } else if object.object_type == ObjectType::Image {
                let decoded = decode_image(payload).map_err(|error| match error {
                    Error::Format(message) => Error::Format(format!(
                        "page {}: image at 0x{:x}: {message}",
                        self.page_uuid, object.payload_offset
                    )),
                    error => error,
                })?;
                let location = format_args!(
                    "page {}: image at 0x{:x}",
                    self.page_uuid, object.payload_offset
                );
                if let Some(image) =
                    decoded.resolve(self.media, self.archive_entry, location, self.report)
                {
                    content = Some(PageObjectContent::Element(PageElement::PlacedImage(image)));
                }
            } else if matches!(object.object_type, ObjectType::Shape | ObjectType::Line) {
                let decoded = if object.object_type == ObjectType::Shape {
                    decode_shape(payload, self.limits)
                        .map(|decoded| (PageElement::Shape(decoded.value), decoded.unsupported))
                } else {
                    decode_line(payload)
                        .map(|decoded| (PageElement::Line(decoded.value), decoded.unsupported))
                };
                let (mut element, unsupported) = decoded.map_err(|error| match error {
                    Error::Format(message) => Error::Format(format!(
                        "page {}: {:?} at 0x{:x}: {message}",
                        self.page_uuid, object.object_type, object.payload_offset
                    )),
                    error => error,
                })?;
                if !unsupported.is_empty() {
                    self.report.warning(
                        DiagnosticCode::UnsupportedShapeFeature,
                        Some(self.archive_entry),
                        || {
                            format!(
                                "page {}: {:?} at 0x{:x}: incomplete support for {}",
                                self.page_uuid,
                                object.object_type,
                                object.payload_offset,
                                unsupported.join(", ")
                            )
                        },
                    );
                }
                if let PageElement::Shape(shape) = &mut element
                    && let Some(text) = &mut shape.text
                {
                    decode_text_images(text, self.media, self.archive_entry, self.report)?;
                }
                content = Some(PageObjectContent::Element(element));
            } else if object.object_type == ObjectType::Container {
                if base.is_none() {
                    self.report.warning(
                    DiagnosticCode::UnsupportedContainerFeature,
                    Some(self.archive_entry),
                    || format!("page {}: container at 0x{:x}: unreadable common metadata; retaining child order without verified parent visibility or render-layer selection", self.page_uuid, object.payload_offset),
                );
                }
                content = Some(PageObjectContent::Container(Vec::new()));
            } else if object.object_type == ObjectType::Formula {
                content = self.decode_formula_content(data, object)?;
            } else if !matches!(object.object_type, ObjectType::Other(_)) {
                self.report.warning(
                DiagnosticCode::UnsupportedObjectType,
                Some(self.archive_entry),
                || format!(
                    "page {}: {:?} (type {}) at 0x{:x}: payload retained without semantic decoding; child records are traversed separately",
                    self.page_uuid,
                    object.object_type,
                    object.object_type.raw(),
                    object.payload_offset
                ),
            );
            }
            let mut children = self.decode_objects(data, &object.children)?;
            if let Some(mut content) = content {
                if let PageObjectContent::Container(container) = &mut content {
                    container.append(&mut children);
                }
                let metadata_base =
                    base.as_ref()
                        .map(|base| base.flexible_source())
                        .or_else(|| {
                            Some(
                                content
                                    .as_stroke()?
                                    .rendering
                                    .as_ref()?
                                    .metadata
                                    .as_deref()?
                                    .flexible_source(),
                            )
                        });
                let render_layer = if let Some(base) = metadata_base
                    && base.declares_render_layer()
                {
                    let metadata = base.parse(self.limits)?;
                    metadata.render_layer().unwrap_or_else(|| {
                    self.report.warning(
                        DiagnosticCode::UnresolvedObjectRenderLayer,
                        Some(self.archive_entry),
                        || format!("page {}: object at 0x{:x}: declared render-layer field could not be decoded after unsupported common field {:?}", self.page_uuid, object.payload_offset, metadata.first_unparsed_field),
                    );
                    ObjectRenderLayer::Unresolved
                })
                } else {
                    ObjectRenderLayer::Base
                };
                decoded_objects.push(PageObject {
                    render_layer,
                    source_offset: Some(object.payload_offset),
                    content,
                });
            }
            if object.object_type != ObjectType::Container {
                decoded_objects.extend(children.into_iter().map(|mut child| {
                    child.content = PageObjectContent::Descendant(Box::new(child.content));
                    child
                }));
            } else {
                decoded_objects.extend(children);
            }
            self.progress.advance(1);
        }
        Ok(decoded_objects)
    }
}

fn parse_page_properties(data: &[u8], stored: &StoredPage, page: &mut Page) -> Result<()> {
    let header = &stored.header;
    if header.flexible_data_offset() == 0 {
        return Ok(());
    }
    let bytes = data
        .get(header.flexible_data_offset() as usize..header.raw_layer_offset as usize)
        .ok_or_else(|| Error::Format("page flexible fields are outside the header".into()))?;
    let mut fields = Reader::new(bytes, "page flexible fields");
    let mut pdf_page_index = None;
    for bit in 0..=9 {
        if header.flexible_field_mask_bits() & (1 << bit) == 0 {
            continue;
        }
        match bit {
            0 => page.content_bbox = read_bbox(&mut fields)?,
            1 => {
                let count = fields.read_u16("tag count")?;
                for _ in 0..count {
                    fields.read_utf16_u16("tag")?;
                }
            }
            2 => {
                page.background.template_uri = Some(fields.read_utf16_u16("template URI")?);
            }
            3 => page.background.image_id = Some(fields.read_u32("background image ID")?),
            4 => page.background.image_mode = Some(fields.read_u32("background image mode")?),
            6 => page.background.width = Some(fields.read_u32("background width")?),
            7 => page.background.rotation = Some(fields.read_u32("background rotation")?),
            5 => {
                let argb = fields.read_u32("background color")?;
                page.background.color_argb = Some(argb);
                page.background_color = Some(Color {
                    r: (argb >> 16) as u8,
                    g: (argb >> 8) as u8,
                    b: argb as u8,
                });
            }
            8 => {
                let count = usize::from(fields.read_u16("PDF record count")?);
                let bytes = fields.read_bytes(count * 24, "PDF records")?;
                let mut records = Reader::new(bytes, "PDF records");
                let mut pdf_paper = Vec::with_capacity(count);
                for _ in 0..count {
                    let media_id = records.read_i32("PDF media ID")?;
                    let page_index = records.read_i32("PDF page index")?;
                    let raw: [u8; 16] = records
                        .read_bytes(16, "PDF rectangle")?
                        .try_into()
                        .expect("reader returned exactly 16 bytes");
                    let words = raw.as_chunks::<4>().0;
                    let rectangle = match header.format_version {
                        Some(2034..) => PdfPaperRectangle::Integer(std::array::from_fn(|index| {
                            i32::from_le_bytes(words[index])
                        })),
                        Some(_) => {
                            PdfPaperRectangle::LegacyFloatBits(std::array::from_fn(|index| {
                                u32::from_le_bytes(words[index])
                            }))
                        }
                        None => PdfPaperRectangle::Unspecified(raw),
                    };
                    pdf_paper.push(PdfPaperRecord {
                        media_id,
                        page_index,
                        rectangle,
                    });
                }
                pdf_page_index = pdf_paper.first().map(|record| record.page_index as u32);
                page.background.pdf_paper = Some(pdf_paper);
            }
            9 => {
                let id = fields.read_u32("template type")?;
                page.background.template_type = Some(id);
                if is_builtin_template_id(id) {
                    page.template = Some(PageTemplate {
                        id,
                        source: PageTemplateSource::BuiltIn,
                    });
                }
            }
            _ => unreachable!(),
        }
    }
    if let Some(page_index) = pdf_page_index {
        page.template = Some(PageTemplate {
            id: page_index,
            source: PageTemplateSource::CustomPdf { page_index },
        });
    }
    Ok(())
}

fn is_builtin_template_id(id: u32) -> bool {
    id != 0
}

#[cfg(test)]
mod provenance_tests {
    use super::*;
    use crate::{ObjectRenderLayer, PageObjectContent, ProgressStage, StoredObject};

    fn frame(kind: i16, properties: u8, fields: u32, fixed: &[u8], flexible: &[u8]) -> Vec<u8> {
        let offset = 17 + fixed.len();
        let mut bytes = ((offset + flexible.len()) as u32).to_le_bytes().to_vec();
        bytes.extend_from_slice(&kind.to_le_bytes());
        bytes.extend_from_slice(&(offset as u32).to_le_bytes());
        bytes.extend_from_slice(&[1, properties, 4]);
        bytes.extend_from_slice(&fields.to_le_bytes());
        bytes.extend_from_slice(fixed);
        bytes.extend_from_slice(flexible);
        bytes
    }

    fn native_image_payload() -> Vec<u8> {
        let mut base_fixed = 5500_u32.to_le_bytes().to_vec();
        base_fixed.extend_from_slice(&0_u16.to_le_bytes());
        base_fixed.extend_from_slice(&1234_i64.to_le_bytes());
        for value in [0.0_f64, 0.0, 20.0, 20.0] {
            base_fixed.extend_from_slice(&value.to_le_bytes());
        }
        base_fixed.extend_from_slice(&0_i32.to_le_bytes());
        base_fixed.push(0);
        let mut bytes = frame(0, 9, 1, &base_fixed, &0.0_f32.to_le_bytes());
        bytes.extend(frame(6, 0, 0, &[], &[]));
        let mut shape_fixed = 4_u32.to_le_bytes().to_vec();
        for value in [0.0_f64, 0.0, 20.0, 20.0] {
            shape_fixed.extend_from_slice(&value.to_le_bytes());
        }
        shape_fixed.extend_from_slice(&0.0_f32.to_le_bytes());
        shape_fixed.extend_from_slice(&0_u32.to_le_bytes());
        shape_fixed.push(0);
        bytes.extend(frame(7, 0, 0, &shape_fixed, &[]));
        bytes.extend(frame(3, 0, 0, &[], &[]));
        bytes
    }

    fn object(
        object_type: ObjectType,
        payload_size: usize,
        children: Vec<StoredObject>,
    ) -> StoredObject {
        StoredObject {
            object_type,
            declared_size: u32::try_from(payload_size + 32).unwrap(),
            payload_offset: 0,
            payload_size,
            integrity_trailer: [0; 32],
            children,
        }
    }

    fn decode(objects: &[StoredObject], data: &[u8]) -> Vec<crate::PageObject> {
        let media = MediaResolver::new(
            crate::media::MediaBindings::new(None, std::iter::empty()),
            &[],
            |_| false,
        );
        let limits = ParseLimits::default();
        let document_metadata = crate::DocumentMetadata::default();
        let formula_resources = FormulaResources::new(&document_metadata);
        let stroke_resources = crate::StrokeResources::default();
        let mut report = ParseWarnings::new(true);
        let mut observer = |_| {};
        let mut decoder = PageDecoder {
            page_uuid: "provenance-test",
            media: &media,
            limits: &limits,
            archive_entry: "page.page",
            report: &mut report,
            formula_resources: &formula_resources,
            stroke_resources: &stroke_resources,
            progress: WorkProgress::new(&mut observer, ProgressStage::Objects, 2),
        };
        decoder.decode_objects(data, objects).unwrap()
    }

    #[test]
    fn decoder_marks_promoted_image_as_descendant_while_root_keeps_boundary() {
        let payload = native_image_payload();
        let image = object(ObjectType::Image, payload.len(), Vec::new());
        let direct = decode(std::slice::from_ref(&image), &payload);
        assert!(matches!(
            direct[0].content,
            PageObjectContent::Element(PageElement::PlacedImage(_))
        ));
        assert_eq!(direct[0].render_layer, ObjectRenderLayer::Base);
        #[cfg(feature = "render")]
        assert_eq!(
            direct[0].standard_batch_boundary(),
            Some(crate::composition::StandardBatchBoundary::Image)
        );

        let parent = object(ObjectType::Other(250), 0, vec![image]);
        let promoted = decode(&[parent], &payload);
        assert!(matches!(
            promoted[0].content.leaf(),
            PageObjectContent::Element(PageElement::PlacedImage(_))
        ));
        assert!(matches!(
            promoted[0].content,
            PageObjectContent::Descendant(_)
        ));
        assert_eq!(promoted[0].render_layer, ObjectRenderLayer::Base);
        #[cfg(feature = "render")]
        assert_eq!(promoted[0].standard_batch_boundary(), None);
    }
}
