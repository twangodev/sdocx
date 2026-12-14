use super::binary::Reader;
use super::frame::Frame;
use super::object::{ObjectBaseSource, read_bbox};
use super::shape::{NativePathCommand, read_shape_style, visit_path};
use crate::archive::MediaResolver;
use crate::report::ParseWarnings;
use crate::{
    BoundingBox, DiagnosticCode, ObjectSpanLayoutConstraint, ObjectSpanLayoutOption, ObjectType,
    PlacedImage, Result, RichTextBox, RichTextObjectContent, ShapePaint,
};

pub(crate) struct DecodedImage {
    pub(crate) image: PlacedImage,
    pub(crate) unsupported: Vec<&'static str>,
    visible: bool,
}

impl DecodedImage {
    pub(crate) fn resolve(
        mut self,
        media: &MediaResolver,
        archive_entry: &str,
        location: std::fmt::Arguments<'_>,
        report: &mut ParseWarnings,
    ) -> Option<PlacedImage> {
        if !self.visible {
            return None;
        }
        if !self.unsupported.is_empty() {
            report.warning(
                DiagnosticCode::UnsupportedImageFeature,
                Some(archive_entry),
                || {
                    format!(
                        "{location}: incomplete support for {}",
                        self.unsupported.join(", ")
                    )
                },
            );
        }
        match media.resolve(self.image.media_id) {
            Ok((index, inferred)) => {
                self.image.media_index = Some(index);
                if inferred {
                    report.warning(DiagnosticCode::InferredImageMediaReference, Some(archive_entry), || format!("{location}: media/mediaInfo.dat is absent; resolved media ID {} using a unique numeric filename prefix", self.image.media_id.unwrap()));
                }
            }
            Err(error) => report.warning(
                DiagnosticCode::UnresolvedImageMedia,
                Some(archive_entry),
                || format!("{location}: {error}"),
            ),
        }
        Some(self.image)
    }
}

pub(crate) fn decode_text_images(
    text: &mut RichTextBox,
    media: &MediaResolver,
    archive_entry: &str,
    report: &mut ParseWarnings,
) -> Result<()> {
    decode_text_images_in_context(
        text,
        media,
        archive_entry,
        report,
        TextImageContext::TopLevel,
    )
}

enum TextImageContext {
    TopLevel,
    Nested,
}

fn decode_text_images_in_context(
    text: &mut RichTextBox,
    media: &MediaResolver,
    archive_entry: &str,
    report: &mut ParseWarnings,
    context: TextImageContext,
) -> Result<()> {
    for span in &mut text.object_spans {
        if span.object_type == ObjectType::Image {
            let location = format_args!("embedded image at UTF-16 index {}", span.text_index_utf16);
            let mut decoded = decode_image(&span.object_data)?;
            if matches!(context, TextImageContext::Nested) {
                decoded
                    .unsupported
                    .push("image layout inside another embedded text object");
            }
            if span.layout_option != ObjectSpanLayoutOption::Block
                || span.layout_constraint != ObjectSpanLayoutConstraint::Normal
            {
                decoded
                    .unsupported
                    .push("inline, alternate-margin or cross-page image layout");
            }
            span.content = decoded
                .resolve(media, archive_entry, location, report)
                .map(Box::new)
                .map(RichTextObjectContent::Image);
        }
        match span.content.as_mut() {
            Some(RichTextObjectContent::Table(table)) => {
                for row in &mut table.rows {
                    for cell in &mut row.cells {
                        decode_text_images_in_context(
                            &mut cell.content,
                            media,
                            archive_entry,
                            report,
                            TextImageContext::Nested,
                        )?;
                    }
                }
            }
            Some(RichTextObjectContent::CodeBlock(code)) => {
                for text in code.title.iter_mut().chain(code.body.iter_mut()) {
                    decode_text_images_in_context(
                        text,
                        media,
                        archive_entry,
                        report,
                        TextImageContext::Nested,
                    )?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn decode_image(data: &[u8]) -> Result<DecodedImage> {
    let mut reader = Reader::new(data, "image object");
    let base = ObjectBaseSource::read(&mut reader)?;
    let placement = base.placement();
    let shape_base = Frame::read(&mut reader)?;
    shape_base.expect_kind(6)?;
    let shape = Frame::read(&mut reader)?;
    shape.expect_kind(7)?;
    let tail = Frame::read(&mut reader)?;
    tail.expect_kind(3)?;
    let mut unsupported = Vec::new();
    let outline_supported = read_image_outline(&shape_base, &mut unsupported)?;
    let mut fixed = Reader::new(shape.fixed, "image shape fixed data");
    let shape_type = fixed.read_u32("shape type")?;
    let geometry_bbox = read_bbox(&mut fixed)?;
    let shape_rotation = finite_f32(&mut fixed, "shape rotation")?;
    let path_size = fixed.read_u32("shape path size")? as usize;
    let path = fixed.read_bytes(path_size, "shape path")?;
    let rectangular_path = path.is_empty()
        || (is_placement_rectangle(
            path,
            placement.bbox,
            placement.rotation_degrees.unwrap_or(0.0),
        )? && matches_placement(geometry_bbox, placement.bbox));
    let point_count = usize::from(fixed.read_u8("control point count")?);
    fixed.skip(point_count * 16, "control points")?;
    let geometry_supported = !(shape_type != 4
        || (shape_rotation != 0.0
            && f64::from(shape_rotation) != placement.rotation_degrees.unwrap_or(0.0))
        || !rectangular_path
        || point_count != 0
        || fixed.remaining() != 0
        || shape.properties.has_other_bits(0));
    if !geometry_supported {
        unsupported.push("image shape geometry or properties");
    }
    let mut fields = Reader::new(shape.flexible, "image shape fields");
    if shape.fields.contains(0) {
        skip_sized(&mut fields, "image text common")?;
        unsupported.push("image text content");
    }
    if shape.fields.contains(1) {
        fields.read_u8("text area type")?;
    }
    if shape.fields.contains(2) {
        fields.read_i32("shape pen name ID")?;
    }
    let placement_supports_nine_patch =
        outline_supported && geometry_supported && !shape.fields.contains(0);
    let (media_id, nine_patch) = if shape.fields.contains(3) {
        unsupported.push("unknown field before the image fill");
        (None, None)
    } else {
        if shape.fields.contains(4) {
            fields.read_i32("shape pen settings ID")?;
        }
        if shape.fields.contains(5) {
            let size = fields.read_u32("fill size")? as usize;
            let kind = fields.read_u8("fill type")?;
            let fill = fields.read_bytes(size, "fill payload")?;
            if kind == 2 {
                parse_image_fill(fill, &mut unsupported)?
            } else {
                unsupported.push("non-image fill effect");
                (None, None)
            }
        } else {
            (None, None)
        }
    };
    let extra_shape_fields = shape.fields.has_other_bits(0x35) || fields.remaining() != 0;
    if extra_shape_fields {
        unsupported.push("additional shape fields");
    }
    let mut image = PlacedImage {
        bbox: placement.bbox,
        rotation_degrees: placement.rotation_degrees,
        media_id,
        media_index: None,
        fill_effect_transparency: 0.0,
        crop_rect: None,
        original_bbox: None,
        border_media_id: None,
        original_media_id: None,
        nine_patch: if placement_supports_nine_patch && !extra_shape_fields {
            nine_patch
        } else {
            None
        },
    };
    read_image_settings(&tail, &mut image, &mut unsupported)?;
    if Frame::skip_extensions(&mut reader)? {
        image.nine_patch = None;
        unsupported.push("additional image frames");
    }
    Ok(DecodedImage {
        image,
        unsupported,
        visible: base.is_visible(),
    })
}

fn read_image_settings(
    tail: &Frame<'_>,
    image: &mut PlacedImage,
    unsupported: &mut Vec<&'static str>,
) -> Result<()> {
    let mut fields = Reader::new(tail.flexible, "image settings");
    for bit in 0..=19 {
        if !tail.fields.contains(bit) {
            continue;
        }
        match bit {
            1 => image.crop_rect = Some(read_rect(&mut fields)?),
            3 => {
                fields.read_u32("border color")?;
            }
            4 => {
                finite_f32(&mut fields, "border width")?;
            }
            5 => {
                fields.read_u16("border type")?;
            }
            7 => image.fill_effect_transparency = finite_f32(&mut fields, "image transparency")?,
            9 => image.border_media_id = read_media_id(&mut fields)?,
            10 => {
                read_rect(&mut fields)?;
            }
            11 => {
                for _ in 0..4 {
                    finite_f32(&mut fields, "border widths")?;
                }
            }
            12 => {
                fields.read_u32("border nine-patch width")?;
            }
            17 => {
                image.original_bbox = Some(read_original_bbox(&mut fields)?);
            }
            18 => image.original_media_id = read_media_id(&mut fields)?,
            19 => {
                skip_sized(&mut fields, "image path")?;
                fields.skip(32, "image path rectangles")?;
            }
            _ => break,
        }
    }
    let settings_have_extensions =
        tail.properties.has_other_bits(0) || !tail.fixed.is_empty() || fields.remaining() != 0;
    let settings_support_nine_patch =
        !tail.fields.has_other_bits((1 << 1) | (1 << 7)) && !settings_have_extensions;
    if !settings_support_nine_patch {
        image.nine_patch = None;
    }
    let settings_supported = !tail.fields.has_other_bits((1 << 1) | (1 << 7) | (1 << 17))
        && !(image.crop_rect.is_some() && image.original_bbox.is_none())
        && !settings_have_extensions;
    if !settings_supported {
        unsupported.push("crop, border, original-image or extension settings");
    }
    Ok(())
}

fn read_image_outline(frame: &Frame<'_>, unsupported: &mut Vec<&'static str>) -> Result<bool> {
    let warning_count = unsupported.len();
    if frame.fixed.is_empty() {
        if frame.fields.has_other_bits(0)
            || frame.properties.has_other_bits(0)
            || !frame.flexible.is_empty()
        {
            unsupported.push("inherited shape settings");
        }
        return Ok(unsupported.len() == warning_count);
    }
    let style = read_shape_style(frame, unsupported)?;
    let invisible = match style.paint {
        ShapePaint::None => true,
        ShapePaint::Solid(argb) => argb >> 24 == 0,
        ShapePaint::Gradient | ShapePaint::Unsupported { .. } => false,
    };
    if style.width != 0.0 && !invisible {
        unsupported.push("image outlines");
    }
    Ok(unsupported.len() == warning_count)
}

fn matches_placement(a: BoundingBox, b: BoundingBox) -> bool {
    a.x_min == b.x_min && a.y_min == b.y_min && a.x_max == b.x_max && a.y_max == b.y_max
}

fn is_placement_rectangle(data: &[u8], bbox: BoundingBox, rotation: f64) -> Result<bool> {
    let mut points = [[0.0; 2]; 4];
    let mut commands = 0;
    let mut rectangular = true;
    let (consumed, supported) = visit_path(data, |command| {
        match (commands, command) {
            (0, NativePathCommand::Move(point)) | (1..=3, NativePathCommand::Line(point)) => {
                points[commands] = point;
            }
            (4, NativePathCommand::Close) => {}
            _ => rectangular = false,
        }
        commands += 1;
    })?;
    if !supported || !rectangular || commands != 5 || consumed != data.len() {
        return Ok(false);
    }
    let cx = (bbox.x_min + bbox.x_max) / 2.0;
    let cy = (bbox.y_min + bbox.y_max) / 2.0;
    let (sin, cos) = rotation.to_radians().sin_cos();
    let corners = [
        [bbox.x_min, bbox.y_min],
        [bbox.x_max, bbox.y_min],
        [bbox.x_max, bbox.y_max],
        [bbox.x_min, bbox.y_max],
    ];
    let coordinate_scale = corners
        .iter()
        .flatten()
        .fold(1.0_f64, |scale, value| scale.max(value.abs()));
    let tolerance = coordinate_scale * f64::from(f32::EPSILON) * 8.0;
    Ok(points.iter().zip(corners).all(|(point, [x, y])| {
        let expected = [
            cx + cos * (x - cx) - sin * (y - cy),
            cy + sin * (x - cx) + cos * (y - cy),
        ];
        point.iter().zip(expected).all(|(actual, expected)| {
            expected.is_finite() && (actual - expected).abs() <= tolerance
        })
    }))
}

type ParsedImageFill = (Option<u32>, Option<([i32; 4], i32)>);

fn parse_image_fill(data: &[u8], unsupported: &mut Vec<&'static str>) -> Result<ParsedImageFill> {
    if data.len() > 62 {
        unsupported.push("alternate or extended image-fill encoding");
        return Ok((None, None));
    }
    let mut reader = Reader::new(data, "image fill");
    let fill_type = reader.read_u8("image fill mode")?;
    let media_id = read_media_id(&mut reader)?;
    let mut settings = [0.0; 9];
    for value in &mut settings {
        *value = finite_f32(&mut reader, "image fill settings")?;
    }
    let rotatable = reader.read_u8("fill rotatable flag")?;
    let nine_patch = read_rect(&mut reader)?;
    let width = reader.read_i32("nine-patch width")?;
    let unsupported_transform = fill_type != 0
        || settings[..6].iter().any(|value| *value != 0.0)
        || settings[6..8].iter().any(|value| *value != 100.0)
        || settings[8] != 0.0
        || rotatable != 0;
    let [left, top, right, bottom] = nine_patch;
    let active_nine_patch = left < right && top < bottom;
    if unsupported_transform || active_nine_patch {
        unsupported.push("image fill transforms, tiling, transparency or nine-patch");
    }
    Ok((
        media_id,
        (!unsupported_transform && active_nine_patch).then_some((nine_patch, width)),
    ))
}

fn read_media_id(reader: &mut Reader<'_>) -> Result<Option<u32>> {
    let id = reader.read_i32("media bind ID")?;
    Ok(u32::try_from(id).ok())
}

fn read_rect(reader: &mut Reader<'_>) -> Result<[i32; 4]> {
    Ok([
        reader.read_i32("rectangle left")?,
        reader.read_i32("rectangle top")?,
        reader.read_i32("rectangle right")?,
        reader.read_i32("rectangle bottom")?,
    ])
}

/// Read field 17's integer-backed Rect representation from its f64 wire form.
/// Native converts to signed i64 toward zero, then keeps the low 32 bits.
fn read_original_bbox(reader: &mut Reader<'_>) -> Result<BoundingBox> {
    let mut bounds = read_bbox(reader)?;
    for value in [
        &mut bounds.x_min,
        &mut bounds.y_min,
        &mut bounds.x_max,
        &mut bounds.y_max,
    ] {
        *value = ((*value as i64) as i32) as f64;
    }
    Ok(bounds)
}

fn finite_f32(reader: &mut Reader<'_>, field: &'static str) -> Result<f32> {
    reader.read_finite_f32(field, || format!("image: non-finite {field}"))
}

fn skip_sized(reader: &mut Reader<'_>, field: &'static str) -> Result<()> {
    let size = reader.read_u32(field)? as usize;
    reader.skip(size, field)
}

#[cfg(test)]
mod tests {
    use super::{Reader, read_original_bbox};

    #[test]
    fn original_bbox_rejects_nonfinite_coordinates() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let values = [0.0, value, 1.0, 1.0];
            let bytes: Vec<_> = values.into_iter().flat_map(f64::to_le_bytes).collect();
            assert!(read_original_bbox(&mut Reader::new(&bytes, "original rectangle")).is_err());
        }
    }
}
