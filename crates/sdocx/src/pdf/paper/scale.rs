//! Optional native fixed-axis normalization for the bounded PDF-paper route.

use std::borrow::Cow;

use crate::{BoundingBox, Document, LayoutPage, Page, Stroke};

use super::{PdfError, admission::paper_records};

#[derive(Clone, Copy)]
pub(super) struct FixedAxisProfile {
    pub(super) source_dimensions: [u32; 2],
    pub(super) scale: f32,
}

pub(super) struct NormalizedPaperInputs<'a> {
    pub(super) document: Cow<'a, Document>,
    pub(super) layout_page: Cow<'a, LayoutPage>,
    pub(super) profile: FixedAxisProfile,
}

pub(super) fn validate_fixed_axis_size(fixed_axis_size: u32) -> Result<(), PdfError> {
    if fixed_axis_size <= 31 || fixed_axis_size > i32::MAX as u32 {
        return Err(PdfError::InvalidPdfPaperFixedAxisSize);
    }
    Ok(())
}

pub(super) fn normalize_for_fixed_axis<'a>(
    document: &'a Document,
    selected: &'a LayoutPage,
    fixed_axis_size: u32,
) -> Result<NormalizedPaperInputs<'a>, PdfError> {
    let unsupported = || PdfError::UnsupportedPdfPaper {
        output_page_index: 0,
        source_page_index: selected.source_page_index,
        record_count: paper_records(selected).len(),
    };
    let (source_width, source_height) =
        document.metadata.page_dimensions.ok_or_else(unsupported)?;
    if source_width <= 31
        || source_height == 0
        || source_width > i32::MAX as u32
        || source_height > i32::MAX as u32
        || document.pages[0].width != source_width
        || document.pages[0].height != source_height
        || selected.page.width != source_width
        || selected.page.height != source_height
    {
        return Err(unsupported());
    }

    let scale = fixed_axis_size as f32 / source_width as f32;
    if !scale.is_finite() || scale <= 0.0 {
        return Err(unsupported());
    }
    let profile = FixedAxisProfile {
        source_dimensions: [source_width, source_height],
        scale,
    };
    if scale == 1.0 {
        return Ok(NormalizedPaperInputs {
            document: Cow::Borrowed(document),
            layout_page: Cow::Borrowed(selected),
            profile,
        });
    }
    let note_height =
        scaled_page_height(source_height, scale, fixed_axis_size).ok_or_else(unsupported)?;

    let mut normalized_document = document.clone();
    normalized_document.metadata.page_dimensions = Some((fixed_axis_size, note_height));
    normalize_page(
        &mut normalized_document.pages[0],
        fixed_axis_size,
        note_height,
        scale,
    )?;

    let mut normalized_layout_page = selected.clone();
    normalize_page(
        &mut normalized_layout_page.page,
        fixed_axis_size,
        note_height,
        scale,
    )?;

    Ok(NormalizedPaperInputs {
        document: Cow::Owned(normalized_document),
        layout_page: Cow::Owned(normalized_layout_page),
        profile,
    })
}

fn normalize_page(
    page: &mut Page,
    fixed_axis_size: u32,
    note_height: u32,
    scale: f32,
) -> Result<(), PdfError> {
    page.width = fixed_axis_size;
    page.height = note_height;
    page.content_bbox = scale_bbox(page.content_bbox, scale)?;
    for stroke in page.strokes_mut() {
        normalize_stroke(stroke, scale)?;
    }
    Ok(())
}

fn normalize_stroke(stroke: &mut Stroke, scale: f32) -> Result<(), PdfError> {
    let scale_f64 = |value: f64| {
        let result = (value as f32) * scale;
        result.is_finite().then_some(f64::from(result))
    };
    stroke.bbox = scale_bbox(stroke.bbox, scale)?;
    for point in &mut stroke.points {
        point.x = scale_f64(point.x).ok_or(PdfError::InvalidPageSize { page_index: 0 })?;
        point.y = scale_f64(point.y).ok_or(PdfError::InvalidPageSize { page_index: 0 })?;
    }
    stroke.pen_width = scale_f32(stroke.pen_width, scale)?;
    if let Some(rendering) = &mut stroke.rendering {
        if let Some(metadata) = rendering.metadata.as_deref_mut() {
            metadata.bbox = scale_bbox(metadata.bbox, scale)?;
        }
        // Saved brush profiles compare both sizes even on variable-width strokes.
        let style = &mut rendering.style;
        for width in [&mut style.pen_size, &mut style.fixed_width]
            .into_iter()
            .flatten()
        {
            *width = scale_f32(*width, scale)?;
        }
    }
    Ok(())
}

fn scale_bbox(bbox: BoundingBox, scale: f32) -> Result<BoundingBox, PdfError> {
    let scale_coordinate = |value: f64| {
        let result = (value as f32) * scale;
        result.is_finite().then_some(f64::from(result))
    };
    Ok(BoundingBox {
        x_min: scale_coordinate(bbox.x_min).ok_or(PdfError::InvalidPageSize { page_index: 0 })?,
        y_min: scale_coordinate(bbox.y_min).ok_or(PdfError::InvalidPageSize { page_index: 0 })?,
        x_max: scale_coordinate(bbox.x_max).ok_or(PdfError::InvalidPageSize { page_index: 0 })?,
        y_max: scale_coordinate(bbox.y_max).ok_or(PdfError::InvalidPageSize { page_index: 0 })?,
    })
}

fn scale_f32(value: f32, scale: f32) -> Result<f32, PdfError> {
    let result = value * scale;
    result
        .is_finite()
        .then_some(result)
        .ok_or(PdfError::InvalidPageSize { page_index: 0 })
}

fn scaled_page_height(source_height: u32, scale: f32, fixed_axis_size: u32) -> Option<u32> {
    let scaled = source_height as f32 * scale;
    let scaled = if fixed_axis_size == 2256 {
        scaled.round()
    } else {
        scaled.trunc()
    };
    (scaled.is_finite() && scaled >= 1.0 && scaled < i32::MAX as f32).then_some(scaled as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LayoutDocument;
    use crate::{
        DocumentMetadata, ObjectMetadata, PageObject, PdfPaperRecord, PdfPaperRectangle,
        StrokeProperties, StrokeRendering, StrokeStyle,
    };

    fn bbox(x_min: f64, y_min: f64, x_max: f64, y_max: f64) -> BoundingBox {
        BoundingBox {
            x_min,
            y_min,
            x_max,
            y_max,
        }
    }

    fn object_metadata(bbox: BoundingBox) -> ObjectMetadata {
        ObjectMetadata {
            format_version: 0,
            uuid: "stroke".to_owned(),
            modified_time_raw: 0,
            bbox,
            replay_timestamp_raw: 0,
            resize_mode_raw: 0,
            rotatable: false,
            selectable: true,
            movable: true,
            visible: true,
            replayable: true,
            out_of_canvas_enabled: false,
            template: false,
            flip_enabled: false,
            float_drawn_rect: false,
            locked: false,
            removable: true,
            rotation_degrees: None,
            property_mask: Vec::new(),
            field_mask: Vec::new(),
            fixed_trailing_data: Vec::new(),
            flexible_trailing_data: Vec::new(),
        }
    }

    fn scaled_fixture() -> (Document, LayoutDocument) {
        let source_bbox = bbox(100.0, 200.0, 300.0, 400.0);
        let stroke = Stroke {
            rendering: Some(StrokeRendering {
                metadata: Some(Box::new(object_metadata(source_bbox))),
                pen_name: None,
                advanced_settings: None,
                tool_type_raw: 0,
                properties: StrokeProperties {
                    compressed: false,
                    replay_only: false,
                    stylus_channels: false,
                    eraser: false,
                    fixed_width: false,
                    millisecond_timestamps: false,
                    top_layer_pen: false,
                    alpha_lock: false,
                    binary_added: true,
                    generated: false,
                    fixed_opacity: false,
                    rainbow_effect: false,
                    straighten: false,
                    reveal_mode: false,
                },
                style: StrokeStyle {
                    pen_size: Some(8.0),
                    ..StrokeStyle::default()
                },
            }),
            bbox: source_bbox,
            points: vec![crate::Point {
                x: 101.25,
                y: 202.5,
            }],
            pressures: Vec::new(),
            timestamps: Vec::new(),
            tilts: Vec::new(),
            orientations: Vec::new(),
            color: None,
            pen_width: 12.0,
        };
        let mut page = Page {
            uuid: "page".to_owned(),
            width: 1_812,
            height: 15_372,
            content_bbox: source_bbox,
            background_color: None,
            template: None,
            background: Default::default(),
            objects: vec![PageObject::from(stroke)],
        };
        page.background.pdf_paper = Some(vec![PdfPaperRecord {
            media_id: 7,
            page_index: 0,
            rectangle: PdfPaperRectangle::Integer([0, 0, 1_812, 1_485]),
        }]);
        let document = Document {
            pages: vec![page.clone()],
            metadata: DocumentMetadata {
                page_mode: Some(1),
                orientation: Some(0),
                page_dimensions: Some((1_812, 15_372)),
                default_page_dimensions: Some((1_080, 1_527)),
                ..DocumentMetadata::default()
            },
        };
        let layout = LayoutDocument {
            pages: vec![crate::LayoutPage {
                source_page_index: 0,
                page,
                body_text: None,
            }],
            stored_page_count: 1,
            omitted_trailing_blank_page: false,
        };
        (document, layout)
    }

    #[test]
    fn fixed_axis_scaling_preserves_saved_brush_profiles() {
        let (mut document, mut layout) = scaled_fixture();
        let brush = crate::ink::brushpen::test_page_stroke();
        let diameter = brush.pen_width;
        for page in [&mut document.pages[0], &mut layout.pages[0].page] {
            page.objects.push(brush.clone().into());
        }
        for axis in [906, 3_624] {
            let inputs = normalize_for_fixed_axis(&document, &layout.pages[0], axis).unwrap();
            for page in [&inputs.document.pages[0], &inputs.layout_page.page] {
                let mut strokes = page.strokes();
                let ordinary = strokes.next().unwrap();
                assert_eq!(ordinary.rendering.as_ref().unwrap().style.fixed_width, None);
                let scaled = strokes.next().unwrap();
                assert_eq!(scaled.pen_width, diameter * inputs.profile.scale);
                assert_eq!(
                    scaled.rendering.as_ref().unwrap().style.fixed_width,
                    Some(scaled.pen_width)
                );
                assert_eq!(
                    crate::prepare_stroke_for_page(scaled, false).width,
                    f64::from(scaled.pen_width)
                );
            }
        }
        for page in [&document.pages[0], &layout.pages[0].page] {
            let original = page.strokes().nth(1).unwrap();
            assert_eq!(
                original.rendering.as_ref().unwrap().style.fixed_width,
                Some(diameter)
            );
        }
    }

    #[test]
    fn fixed_axis_profile_matches_native_f32_scale_and_preserves_source_records() {
        let (document, layout) = scaled_fixture();
        let normalized = normalize_for_fixed_axis(&document, &layout.pages[0], 1_080).unwrap();
        let scale = 1_080.0_f32 / 1_812.0_f32;
        assert_eq!(scale.to_bits(), 0x3f18_9531);
        assert_eq!(normalized.profile.scale.to_bits(), scale.to_bits());
        assert_eq!(normalized.profile.source_dimensions, [1_812, 15_372]);
        assert_eq!(
            normalized.document.metadata.page_dimensions.unwrap().0,
            1_080
        );
        assert_eq!(
            normalized.document.metadata.page_dimensions.unwrap().1,
            (15_372.0_f32 * scale).trunc() as u32
        );
        assert_eq!(
            normalized.document.metadata.default_page_dimensions,
            Some((1_080, 1_527))
        );
        assert_eq!(
            normalized.layout_page.page.background.pdf_paper,
            layout.pages[0].page.background.pdf_paper
        );
        let crate::PageObjectContent::Stroke(stroke) =
            &normalized.layout_page.page.objects[0].content
        else {
            panic!("fixture stroke")
        };
        assert_eq!(
            stroke.points[0].x.to_bits(),
            f64::from(101.25_f32 * scale).to_bits()
        );
        assert_eq!(
            stroke.points[0].y.to_bits(),
            f64::from(202.5_f32 * scale).to_bits()
        );
        assert_eq!(stroke.pen_width.to_bits(), (12.0_f32 * scale).to_bits());
        assert_eq!(
            stroke
                .rendering
                .as_ref()
                .unwrap()
                .style
                .pen_size
                .unwrap()
                .to_bits(),
            (8.0_f32 * scale).to_bits()
        );
        assert_eq!(
            stroke.bbox.x_min.to_bits(),
            f64::from(100.0_f32 * scale).to_bits()
        );
        assert_eq!(
            stroke
                .rendering
                .as_ref()
                .unwrap()
                .metadata
                .as_ref()
                .unwrap()
                .bbox
                .x_min
                .to_bits(),
            f64::from(100.0_f32 * scale).to_bits()
        );
        assert_eq!(document.metadata.page_dimensions, Some((1_812, 15_372)));
        let crate::PageObjectContent::Stroke(source_stroke) =
            &layout.pages[0].page.objects[0].content
        else {
            panic!("fixture stroke")
        };
        assert_eq!(source_stroke.points[0].x, 101.25);
        assert_eq!(source_stroke.pen_width, 12.0);
    }

    #[test]
    fn fixed_axis_profile_uses_native_2256_height_rounding_and_rejects_small_axes() {
        assert_eq!(scaled_page_height(4_509, 0.5, 2_256), Some(2_255));
        assert_eq!(scaled_page_height(4_509, 0.5, 2_255), Some(2_254));
        assert_eq!(scaled_page_height(2_147_483_648, 1.0, 2_256), None);
        assert!(matches!(
            validate_fixed_axis_size(31),
            Err(PdfError::InvalidPdfPaperFixedAxisSize)
        ));
    }

    #[test]
    fn exact_scale_preserves_f64_source_geometry_and_header_mismatch_is_rejected() {
        let (mut document, mut layout) = scaled_fixture();
        for page in [&mut document.pages[0], &mut layout.pages[0].page] {
            let crate::PageObjectContent::Stroke(stroke) = &mut page.objects[0].content else {
                panic!("fixture stroke")
            };
            stroke.points[0].x = 101.250_000_000_1;
            stroke.bbox.x_min = 100.000_000_000_1;
            stroke
                .rendering
                .as_mut()
                .unwrap()
                .metadata
                .as_deref_mut()
                .unwrap()
                .bbox
                .x_min = stroke.bbox.x_min;
        }
        let normalized = normalize_for_fixed_axis(&document, &layout.pages[0], 1_812).unwrap();
        assert!(std::ptr::eq(normalized.document.as_ref(), &document));
        assert!(std::ptr::eq(
            normalized.layout_page.as_ref(),
            &layout.pages[0]
        ));
        let crate::PageObjectContent::Stroke(stroke) =
            &normalized.layout_page.page.objects[0].content
        else {
            panic!("fixture stroke")
        };
        assert_eq!(
            stroke.points[0].x.to_bits(),
            101.250_000_000_1_f64.to_bits()
        );
        assert_eq!(stroke.bbox.x_min.to_bits(), 100.000_000_000_1_f64.to_bits());

        let mut mismatched = document;
        mismatched.pages[0].height -= 1;
        assert!(matches!(
            normalize_for_fixed_axis(&mismatched, &layout.pages[0], 1_080),
            Err(PdfError::UnsupportedPdfPaper { .. })
        ));
    }

    #[test]
    fn fixed_axis_scale_matches_captured_native_stroke_geometry() {
        let (mut document, mut layout) = scaled_fixture();
        let source_bbox = bbox(
            224.239_273_071_289_06,
            1_788.361_694_335_937_5,
            237.750_137_329_101_56,
            1_789.617_553_710_937_5,
        );
        for page in [&mut document.pages[0], &mut layout.pages[0].page] {
            let crate::PageObjectContent::Stroke(stroke) = &mut page.objects[0].content else {
                panic!("fixture stroke")
            };
            stroke.bbox = source_bbox;
            stroke
                .rendering
                .as_mut()
                .unwrap()
                .metadata
                .as_deref_mut()
                .unwrap()
                .bbox = source_bbox;
            stroke
                .rendering
                .as_mut()
                .unwrap()
                .metadata
                .as_deref_mut()
                .unwrap()
                .uuid = "7496fa0a".to_owned();
            stroke.points[0] = crate::Point {
                x: 227.512_313_842_773_44,
                y: 1_789.198_974_609_375,
            };
            stroke.pen_width = f32::from_bits(0x40ec302c);
            stroke.rendering.as_mut().unwrap().style.pen_size = Some(f32::from_bits(0x40ec302c));
        }
        let normalized = normalize_for_fixed_axis(&document, &layout.pages[0], 1_080).unwrap();
        let crate::PageObjectContent::Stroke(stroke) =
            &normalized.layout_page.page.objects[0].content
        else {
            panic!("fixture stroke")
        };
        let actual_bbox = [
            stroke.bbox.x_min as f32,
            stroke.bbox.y_min as f32,
            stroke.bbox.x_max as f32,
            stroke.bbox.y_max as f32,
        ];
        let expected_bbox = [
            f32::from_bits(0x4305a70d),
            f32::from_bits(0x44853d26),
            f32::from_bits(0x430db494),
            f32::from_bits(0x4485551a),
        ];
        assert_eq!(
            actual_bbox.map(f32::to_bits),
            expected_bbox.map(f32::to_bits)
        );
        let metadata_bbox = stroke
            .rendering
            .as_ref()
            .unwrap()
            .metadata
            .as_ref()
            .unwrap()
            .bbox;
        assert_eq!(
            [
                metadata_bbox.x_min as f32,
                metadata_bbox.y_min as f32,
                metadata_bbox.x_max as f32,
                metadata_bbox.y_max as f32,
            ]
            .map(f32::to_bits),
            expected_bbox.map(f32::to_bits)
        );
        assert_eq!(
            (stroke.points[0].x as f32).to_bits(),
            f32::from_bits(0x43079a76).to_bits()
        );
        assert_eq!(
            (stroke.points[0].y as f32).to_bits(),
            f32::from_bits(0x44854d1e).to_bits()
        );
        assert_eq!(
            stroke.pen_width.to_bits(),
            f32::from_bits(0x408cc63f).to_bits()
        );
        assert_eq!(
            stroke
                .rendering
                .as_ref()
                .unwrap()
                .style
                .pen_size
                .unwrap()
                .to_bits(),
            f32::from_bits(0x408cc63f).to_bits()
        );
    }

    #[test]
    fn identity_scale_keeps_large_saved_height_exact() {
        let (mut document, mut layout) = scaled_fixture();
        for page in [&mut document.pages[0], &mut layout.pages[0].page] {
            page.width = 1_812;
            page.height = 16_777_217;
        }
        document.metadata.page_dimensions = Some((1_812, 16_777_217));
        let normalized = normalize_for_fixed_axis(&document, &layout.pages[0], 1_812).unwrap();
        assert_eq!(
            normalized.document.metadata.page_dimensions,
            Some((1_812, 16_777_217))
        );
    }
}
