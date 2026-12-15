use std::collections::BTreeMap;
use std::ops::Range;

use super::TextSettings;
use crate::model::text_index::TextIndex;
use crate::{
    BoundingBox, ObjectSpanLayoutOption, RichTextBox, RichTextObjectContent, RichTextObjectSpan,
};

pub(in crate::render) struct TextObjectIndex<'a> {
    objects: Vec<TextObject<'a>>,
    issues: Vec<ObjectDiagnostic>,
}

pub(in crate::render) struct TextObject<'a> {
    pub source: Range<usize>,
    pub span_index: usize,
    pub span: &'a RichTextObjectSpan,
    pub bounds: BoundingBox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render) enum ObjectMeasurementContext {
    Frame,
    Body,
}

#[derive(Clone, Copy, Default)]
pub(in crate::render) enum ObjectPageOwnership {
    #[default]
    Unknown,
    Detached,
}

#[derive(Debug, Clone)]
pub(in crate::render) struct MeasuredObject {
    pub source: Range<usize>,
    pub span_index: usize,
    pub context: ObjectMeasurementContext,
    pub bounds: BoundingBox,
    pub width: f64,
    pub advance: f64,
    pub height: f64,
    pub inline: bool,
    pub left_margin: f64,
    pub top_margin: f64,
    pub bottom_margin: f64,
    pub minimum_first_page_height: Option<f64>,
}

impl MeasuredObject {
    pub fn width(&self) -> f64 {
        self.width
    }

    pub fn advance(&self) -> f64 {
        self.advance
    }

    pub fn callback_width_limit(
        &self,
        span: &RichTextObjectSpan,
        content_width: f64,
        ownership: ObjectPageOwnership,
    ) -> Result<Option<f64>, ObjectDiagnosticKind> {
        let (raw_width, maximum) = match span.content.as_ref() {
            Some(RichTextObjectContent::Table(table)) => (
                f64::from(table.bbox.x_max as f32 - table.bbox.x_min as f32),
                f64::from(table.style.max_width.unwrap_or(0.0)),
            ),
            Some(RichTextObjectContent::CodeBlock(code))
                if matches!(ownership, ObjectPageOwnership::Detached) =>
            {
                let metadata = span
                    .object_metadata()
                    .map_err(|_| ObjectDiagnosticKind::UnsupportedContent)?;
                let maximum = metadata
                    .map(|metadata| metadata.flexible_metadata())
                    .transpose()
                    .map_err(|_| ObjectDiagnosticKind::UnsupportedContent)?
                    .and_then(|metadata| metadata.max_size)
                    .map_or(0.0, |size| f64::from(size.width));
                (
                    f64::from(code.bbox.x_max as f32 - code.bbox.x_min as f32),
                    maximum,
                )
            }
            Some(RichTextObjectContent::CodeBlock(_)) => {
                return Err(ObjectDiagnosticKind::UnsupportedWidthLimitContext);
            }
            _ => return Ok(None),
        };
        let cap = if maximum > 0.0 {
            maximum
        } else {
            content_width
        };
        let drawn_width = self.bounds.x_max as f32 - self.bounds.x_min as f32;
        let width = f64::from(drawn_width * (cap as f32 / raw_width as f32));
        if raw_width > 0.0 && width > 0.0 && !width.is_nan() {
            Ok(Some(width))
        } else {
            Err(ObjectDiagnosticKind::InvalidBounds)
        }
    }
}

impl TextObject<'_> {
    pub fn measured(
        &self,
        settings: TextSettings,
        context: ObjectMeasurementContext,
    ) -> MeasuredObject {
        let margin = match self.span.layout_option {
            ObjectSpanLayoutOption::BlockWithSmallMargin => settings.pixels(10.0),
            ObjectSpanLayoutOption::BlockWithMediumMargin => settings.pixels(20.0),
            _ => 0.0,
        };
        let inline = self.span.layout_option == ObjectSpanLayoutOption::Inline;
        let horizontal_margin = if inline && matches!(context, ObjectMeasurementContext::Body) {
            settings.pixels(4.0)
        } else {
            0.0
        };
        MeasuredObject {
            source: self.source.clone(),
            span_index: self.span_index,
            context,
            bounds: self.bounds,
            width: self.bounds.x_max - self.bounds.x_min,
            advance: self.bounds.x_max - self.bounds.x_min + 2.0 * horizontal_margin,
            height: self.bounds.y_max - self.bounds.y_min,
            inline,
            left_margin: horizontal_margin,
            top_margin: margin,
            bottom_margin: margin,
            minimum_first_page_height: (matches!(
                self.span.content.as_ref(),
                Some(RichTextObjectContent::Image(_))
            ) && self.span.layout_constraint.allows_page_spanning())
            .then_some(0.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ObjectDiagnosticKind {
    InvalidAnchor,
    NonReplacementAnchor,
    UnsupportedContent,
    InvalidBounds,
    MixedParagraphLayout,
    UnsupportedWidthLimitContext,
    UnsupportedCellClipping,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ObjectDiagnostic {
    pub anchor_utf16: i32,
    pub kind: ObjectDiagnosticKind,
}

impl<'a> TextObjectIndex<'a> {
    pub fn new(text: &'a RichTextBox, index: &TextIndex<'_>) -> Self {
        let mut selected = BTreeMap::new();
        let mut issues = Vec::new();
        for (span_index, span) in text.object_spans.iter().enumerate() {
            let source = u32::try_from(span.text_index_utf16)
                .ok()
                .and_then(|anchor| index.utf16_to_char(anchor))
                .filter(|&anchor| anchor < index.len());
            let Some(source) = source else {
                issues.push(ObjectDiagnostic {
                    anchor_utf16: span.text_index_utf16,
                    kind: ObjectDiagnosticKind::InvalidAnchor,
                });
                continue;
            };
            if index.slice(source..source + 1) != Some("\u{fffc}") {
                issues.push(ObjectDiagnostic {
                    anchor_utf16: span.text_index_utf16,
                    kind: ObjectDiagnosticKind::NonReplacementAnchor,
                });
                continue;
            }
            let validated = object_bounds(span)
                .and_then(|bounds| {
                    bounds
                        .is_nonempty_in_f64_and_finite_in_f32()
                        .then_some(bounds)
                        .ok_or(ObjectDiagnosticKind::InvalidBounds)
                })
                .map(|bounds| TextObject {
                    source: source..source + 1,
                    span_index,
                    span,
                    bounds,
                });
            let object = match validated {
                Ok(object) => Some(object),
                Err(kind) => {
                    issues.push(ObjectDiagnostic {
                        anchor_utf16: span.text_index_utf16,
                        kind,
                    });
                    None
                }
            };
            selected.insert(source, object);
        }
        Self {
            objects: selected.into_values().flatten().collect(),
            issues,
        }
    }

    pub fn in_range(&self, source: Range<usize>) -> &[TextObject<'a>] {
        let start = self
            .objects
            .partition_point(|object| object.source.start < source.start);
        let end = self
            .objects
            .partition_point(|object| object.source.start < source.end);
        &self.objects[start..end.max(start)]
    }

    pub fn issues(&self) -> &[ObjectDiagnostic] {
        &self.issues
    }
}

fn object_bounds(span: &RichTextObjectSpan) -> Result<BoundingBox, ObjectDiagnosticKind> {
    match span.content.as_ref() {
        Some(RichTextObjectContent::Image(image)) => {
            if !image.bbox.is_nonempty_in_f64_and_finite_in_f32() {
                return Err(ObjectDiagnosticKind::InvalidBounds);
            }
            Ok(crate::render::images::image_drawn_bbox(image))
        }
        Some(RichTextObjectContent::Table(table)) => {
            if !table.bbox.is_nonempty_in_f64_and_finite_in_f32() {
                return Err(ObjectDiagnosticKind::InvalidBounds);
            }
            Ok(crate::render::table::table_drawn_bounds(table))
        }
        Some(RichTextObjectContent::CodeBlock(code)) => Ok(code.bbox),
        None => Err(ObjectDiagnosticKind::UnsupportedContent),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ObjectSpanLayoutConstraint, ObjectSpanLayoutOption, ObjectType, PlacedImage};

    fn text(value: &str, object_spans: Vec<RichTextObjectSpan>) -> RichTextBox {
        RichTextBox {
            object_spans,
            ..crate::render::tests::plain_text(value)
        }
    }

    fn image(anchor: i32, width: f64) -> RichTextObjectSpan {
        RichTextObjectSpan {
            object_type: ObjectType::Image,
            object_data: Vec::new(),
            content: Some(RichTextObjectContent::Image(Box::new(PlacedImage {
                bbox: BoundingBox {
                    x_min: -10.0,
                    y_min: -20.0,
                    x_max: -10.0 + width,
                    y_max: 40.0,
                },
                rotation_degrees: None,
                media_id: None,
                media_index: None,
                crop_rect: None,
                original_bbox: None,
                border_media_id: None,
                original_media_id: None,
                nine_patch: None,
                fill_effect_transparency: 0.0,
            }))),
            text_index_utf16: anchor,
            layout_option: ObjectSpanLayoutOption::Inline,
            layout_constraint: ObjectSpanLayoutConstraint::Normal,
        }
    }

    #[test]
    fn anchors_resolve_utf16_to_scalars_without_consuming_adjacent_unicode() {
        let text = text("A😀\u{fffc}e\u{301}", vec![image(3, 30.0)]);
        let index = TextObjectIndex::new(&text, &TextIndex::new(&text.text));
        let objects = index.in_range(0..5);
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].source, 2..3);
        assert!(std::ptr::eq(objects[0].span, &text.object_spans[0]));
        let bounds = object_bounds(objects[0].span).unwrap();
        assert_eq!(bounds.x_max - bounds.x_min, 30.0);
        assert!(index.issues().is_empty());
        assert!(index.in_range(0..2).is_empty());
        assert_eq!(index.in_range(2..3).len(), 1);
        assert!(index.in_range(3..5).is_empty());
        assert!(index.in_range(2..2).is_empty());
        assert!(
            index
                .in_range(std::ops::Range { start: 4, end: 1 })
                .is_empty()
        );
    }

    #[test]
    fn invalid_and_nonreplacement_anchors_are_reported_without_objects() {
        let text = text(
            "A😀\u{fffc}B",
            [-1, 2, 5, 99, 0, 1, 4]
                .into_iter()
                .map(|anchor| image(anchor, 30.0))
                .collect(),
        );
        let index = TextObjectIndex::new(&text, &TextIndex::new(&text.text));
        assert!(index.in_range(0..4).is_empty());
        assert_eq!(
            index
                .issues()
                .iter()
                .map(|issue| (issue.anchor_utf16, issue.kind))
                .collect::<Vec<_>>(),
            vec![
                (-1, ObjectDiagnosticKind::InvalidAnchor),
                (2, ObjectDiagnosticKind::InvalidAnchor),
                (5, ObjectDiagnosticKind::InvalidAnchor),
                (99, ObjectDiagnosticKind::InvalidAnchor),
                (0, ObjectDiagnosticKind::NonReplacementAnchor),
                (1, ObjectDiagnosticKind::NonReplacementAnchor),
                (4, ObjectDiagnosticKind::NonReplacementAnchor),
            ]
        );
    }

    #[test]
    fn source_order_and_last_stored_duplicate_determine_selected_geometry() {
        let text = text(
            "\u{fffc}x\u{fffc}",
            vec![image(2, 20.0), image(0, 10.0), image(2, 50.0)],
        );
        let index = TextObjectIndex::new(&text, &TextIndex::new(&text.text));
        let objects = index.in_range(0..3);
        assert_eq!(
            objects
                .iter()
                .map(|object| object.source.clone())
                .collect::<Vec<_>>(),
            vec![0..1, 2..3]
        );
        assert!(std::ptr::eq(objects[0].span, &text.object_spans[1]));
        assert!(std::ptr::eq(objects[1].span, &text.object_spans[2]));
        assert_eq!(objects[0].span_index, 1);
        assert_eq!(objects[1].span_index, 2);
        assert_eq!(objects[1].bounds, object_bounds(objects[1].span).unwrap());
        let bounds = object_bounds(objects[1].span).unwrap();
        assert_eq!(bounds.x_max - bounds.x_min, 50.0);
    }

    #[test]
    fn layout_options_reserve_density_scaled_margins_without_resizing_the_object() {
        use ObjectSpanLayoutOption::*;
        for (option, inline, margin) in [
            (Inline, true, 0.0),
            (Block, false, 0.0),
            (BlockWithSmallMargin, false, 10.0),
            (BlockWithMediumMargin, false, 20.0),
            (Other(99), false, 0.0),
        ] {
            let mut span = image(3, 30.0);
            span.layout_option = option;
            let text = text("A😀\u{fffc}B", vec![span]);
            let index = TextObjectIndex::new(&text, &TextIndex::new(&text.text));
            let object = &index.in_range(2..3)[0];
            for (scale, font_size_delta) in [(1.0, 0.0), (3.0, -100.0), (3.0, 0.0), (3.0, 500.0)] {
                let settings = TextSettings {
                    scale,
                    font_size_delta,
                    ..Default::default()
                };
                let frame = object.measured(settings, ObjectMeasurementContext::Frame);
                assert_eq!(frame.source, 2..3);
                assert_eq!(frame.span_index, 0);
                assert_eq!(frame.inline, inline, "{option:?}");
                assert_eq!(frame.bounds, object.bounds);
                assert_eq!((frame.advance(), frame.height), (30.0, 60.0));
                assert_eq!(frame.left_margin, 0.0);
                let expected_margin = margin * f64::from(scale);
                assert_eq!(
                    (frame.top_margin, frame.bottom_margin),
                    (expected_margin, expected_margin),
                    "{option:?} at scale {scale}"
                );
            }
        }
    }

    #[test]
    fn only_inline_body_objects_reserve_horizontal_space() {
        use ObjectSpanLayoutOption::{Block, Inline};
        for (layout_option, left, advance) in [(Inline, 12.0, 54.0), (Block, 0.0, 30.0)] {
            let span = RichTextObjectSpan {
                layout_option,
                ..image(0, 30.0)
            };
            let text = text("\u{fffc}", vec![span]);
            let index = TextObjectIndex::new(&text, &TextIndex::new(&text.text));
            let object = &index.in_range(0..1)[0];
            let body = object.measured(
                TextSettings {
                    scale: 3.0,
                    font_size_delta: 500.0,
                    ..Default::default()
                },
                ObjectMeasurementContext::Body,
            );
            assert_eq!((body.left_margin, body.advance()), (left, advance));
            assert_eq!((body.top_margin, body.bottom_margin), (0.0, 0.0));
            assert_eq!((body.bounds, body.height), (object.bounds, 60.0));
        }
    }

    #[test]
    fn image_page_constraints_retain_the_native_zero_first_page_minimum() {
        for (constraint, expected) in [
            (ObjectSpanLayoutConstraint::Normal, None),
            (ObjectSpanLayoutConstraint::OverPages, Some(0.0)),
            (
                ObjectSpanLayoutConstraint::OverPagesOverlapPadding,
                Some(0.0),
            ),
            (ObjectSpanLayoutConstraint::Other(99), None),
        ] {
            let mut span = image(0, 30.0);
            span.layout_constraint = constraint;
            let text = text("\u{fffc}", vec![span]);
            let index = TextObjectIndex::new(&text, &TextIndex::new(&text.text));
            let measured = index.in_range(0..1)[0]
                .measured(TextSettings::default(), ObjectMeasurementContext::Frame);
            assert_eq!(measured.minimum_first_page_height, expected);
            assert_eq!(measured.height, 60.0);
        }
    }

    #[test]
    fn rotated_image_measurement_uses_drawn_bounds_around_the_stored_center() {
        let mut span = image(0, 20.0);
        if let Some(RichTextObjectContent::Image(image)) = span.content.as_mut() {
            image.rotation_degrees = Some(90.0);
        }
        let text = text("\u{fffc}", vec![span]);
        let index = TextObjectIndex::new(&text, &TextIndex::new(&text.text));
        let measured = index.in_range(0..1)[0].measured(
            TextSettings {
                scale: 3.0,
                font_size_delta: 0.0,
                ..Default::default()
            },
            ObjectMeasurementContext::Frame,
        );
        assert!((measured.bounds.x_max - measured.bounds.x_min - 60.0).abs() < 1e-10);
        assert!((measured.bounds.y_max - measured.bounds.y_min - 20.0).abs() < 1e-10);
        assert!((measured.height - 20.0).abs() < 1e-10);
        assert!(((measured.bounds.x_min + measured.bounds.x_max) / 2.0).abs() < 1e-10);
        assert!(((measured.bounds.y_min + measured.bounds.y_max) / 2.0 - 10.0).abs() < 1e-10);
    }

    fn assert_invalid_bounds(mut span: RichTextObjectSpan) {
        span.text_index_utf16 = 1;
        let text = text("A\u{fffc}B", vec![span]);
        let index = TextObjectIndex::new(&text, &TextIndex::new(&text.text));
        assert!(
            index.in_range(0..3).is_empty(),
            "unexpected bounds accepted for {:?}",
            text.object_spans[0].content
        );
        assert_eq!(
            index.issues(),
            &[ObjectDiagnostic {
                anchor_utf16: 1,
                kind: ObjectDiagnosticKind::InvalidBounds,
            }]
        );
    }

    fn image_with_bounds(bounds: BoundingBox, rotation: Option<f64>) -> RichTextObjectSpan {
        let mut span = image(0, 30.0);
        let Some(RichTextObjectContent::Image(image)) = &mut span.content else {
            unreachable!()
        };
        image.bbox = bounds;
        image.rotation_degrees = rotation;
        span
    }

    #[test]
    fn image_bounds_require_positive_extents_representable_at_native_precision() {
        let max = f64::from(f32::MAX);
        for [x_min, y_min, x_max, y_max] in [
            [0.0, 0.0, 0.0, 60.0],
            [0.0, 0.0, -1.0, 60.0],
            [0.0, 0.0, 30.0, 0.0],
            [0.0, 0.0, 30.0, -1.0],
            [f64::NAN, 0.0, 30.0, 60.0],
            [0.0, f64::NEG_INFINITY, 30.0, 60.0],
            [0.0, 0.0, f64::NAN, 60.0],
            [0.0, 0.0, f64::INFINITY, 60.0],
            [0.0, 0.0, 1e308, 60.0],
            [0.0, 0.0, 30.0, 1e308],
            [1e100, 0.0, 2e100, 60.0],
            [-max, 0.0, max, 60.0],
            [0.0, -max, 30.0, max],
            [-f64::MAX, 0.0, f64::MAX, 60.0],
            [0.0, -f64::MAX, 30.0, f64::MAX],
        ] {
            let bounds = BoundingBox {
                x_min,
                y_min,
                x_max,
                y_max,
            };
            assert_invalid_bounds(image_with_bounds(bounds, None));
        }
        let negative = BoundingBox {
            x_min: -40.0,
            y_min: -20.0,
            x_max: -10.0,
            y_max: -5.0,
        };
        let content = text("\u{fffc}", vec![image_with_bounds(negative, None)]);
        let index = TextObjectIndex::new(&content, &TextIndex::new(&content.text));
        assert_eq!(index.in_range(0..1)[0].bounds, negative);
    }

    #[test]
    fn rotated_images_require_valid_source_and_drawn_bounds() {
        let max = f64::from(f32::MAX);
        let square = BoundingBox {
            x_min: 0.0,
            y_min: 0.0,
            x_max: max,
            y_max: max,
        };
        assert!(square.is_nonempty_in_f64_and_finite_in_f32());
        assert_invalid_bounds(image_with_bounds(square, Some(45.0)));
        for (width, angle) in [
            (-20.0, 90.0),
            (0.0, 45.0),
            (20.0, f64::NAN),
            (20.0, f64::INFINITY),
            (20.0, f64::NEG_INFINITY),
        ] {
            let bounds = BoundingBox {
                x_min: 0.0,
                y_min: 0.0,
                x_max: width,
                y_max: 60.0,
            };
            assert_invalid_bounds(image_with_bounds(bounds, Some(angle)));
        }
    }

    #[test]
    fn empty_code_block_retains_double_precision_bounds() {
        let bounds = BoundingBox {
            x_min: 0.1234567890123456,
            y_min: 0.9876543210987654,
            x_max: 100.98765432109876,
            y_max: 60.123456789012344,
        };
        let mut code = image(0, 30.0);
        code.object_type = ObjectType::CodeBlock;
        code.content = Some(RichTextObjectContent::CodeBlock(Box::new(
            crate::RichTextCodeBlock {
                bbox: bounds,
                rotation_degrees: None,
                title: None,
                body: None,
            },
        )));
        let text = text("\u{fffc}", vec![code]);
        let index = TextObjectIndex::new(&text, &TextIndex::new(&text.text));
        let measured = index.in_range(0..1)[0].measured(
            TextSettings {
                scale: 1.0,
                font_size_delta: 0.0,
                ..Default::default()
            },
            ObjectMeasurementContext::Frame,
        );
        assert_eq!(measured.bounds, bounds);
        assert_ne!(measured.bounds.x_min, f64::from(bounds.x_min as f32));
        assert_ne!(measured.bounds.y_max, f64::from(bounds.y_max as f32));
        assert!(index.issues().is_empty());
    }

    #[test]
    fn unsupported_last_duplicate_does_not_resurrect_an_earlier_object() {
        let mut unsupported = image(0, 20.0);
        unsupported.content = None;
        let text = text("\u{fffc}", vec![image(0, 10.0), unsupported]);
        let index = TextObjectIndex::new(&text, &TextIndex::new(&text.text));
        assert!(index.in_range(0..1).is_empty());
        assert_eq!(
            index.issues()[0].kind,
            ObjectDiagnosticKind::UnsupportedContent
        );
    }

    fn table_object(anchor: i32, bounds: BoundingBox) -> RichTextObjectSpan {
        let mut table = image(anchor, 20.0);
        table.object_type = ObjectType::Table;
        table.content = Some(RichTextObjectContent::Table(Box::new(
            crate::RichTextTable {
                style: crate::TableStyle {
                    heading_column_enabled: false,
                    heading_row_enabled: false,
                    max_height_enabled: false,
                    min_column_width: None,
                    min_row_height: None,
                    content_bbox: Some(BoundingBox::default()),
                    border: None,
                    auto_fit: None,
                    min_column_widths: None,
                    max_column_widths: None,
                    max_height: None,
                    max_width: None,
                    default_cell_border: None,
                    heading_background_color: None,
                    default_cell_background_color: None,
                    metadata: crate::TableRecordMetadata::default(),
                },
                bbox: bounds,
                rotation_degrees: None,
                column_widths: Vec::new(),
                rows: Vec::new(),
            },
        )));
        table
    }

    #[test]
    fn table_width_limits_use_native_endpoint_rounding_and_allow_infinite_caps() {
        for (x_min, x_max, width, expected) in [
            (16_777_216.0, 16_777_219.0, 40.0, 40.0),
            (0.0, 1.0, f32::MAX, f64::INFINITY),
        ] {
            let mut span = table_object(
                0,
                BoundingBox {
                    x_min,
                    x_max,
                    y_min: 0.0,
                    y_max: 20.0,
                },
            );
            let Some(RichTextObjectContent::Table(table)) = &mut span.content else {
                unreachable!()
            };
            table.style.max_width = Some(width);
            let text = text("\u{fffc}", vec![span]);
            let index = TextObjectIndex::new(&text, &TextIndex::new(&text.text));
            let object = &index.in_range(0..1)[0];
            let measured = object.measured(TextSettings::default(), ObjectMeasurementContext::Body);
            assert_eq!(
                measured.callback_width_limit(object.span, 260.0, ObjectPageOwnership::Unknown),
                Ok(Some(expected)),
                "{x_min}..{x_max}"
            );
        }
    }

    #[test]
    fn table_border_expansion_uses_native_float_precision_and_rejects_invalid_originals() {
        let bounds = BoundingBox {
            x_min: 0.1234567890123456,
            y_min: 0.9876543210987654,
            x_max: 984.1234567890123,
            y_max: 216.98765432109877,
        };
        let content = text("\u{fffc}", vec![table_object(0, bounds)]);
        let index = TextObjectIndex::new(&content, &TextIndex::new(&content.text));
        let selected = &index.in_range(0..1)[0];
        assert!(index.issues().is_empty());
        assert_eq!(
            selected.bounds,
            BoundingBox {
                x_min: f64::from(bounds.x_min as f32 - 0.5),
                y_min: f64::from(bounds.y_min as f32 - 0.5),
                x_max: f64::from(bounds.x_max as f32 + 0.5),
                y_max: f64::from(bounds.y_max as f32 + 0.5),
            }
        );

        for invalid in [
            BoundingBox {
                x_max: bounds.x_min,
                ..bounds
            },
            BoundingBox {
                y_max: bounds.y_min - 0.25,
                ..bounds
            },
        ] {
            assert_invalid_bounds(table_object(1, invalid));
        }
    }

    #[test]
    fn expanded_table_bounds_are_checked_before_the_object_consumes_source() {
        let bounds = BoundingBox {
            x_min: 0.0,
            y_min: 0.0,
            x_max: f64::from(f32::MAX),
            y_max: 20.0,
        };
        let mut span = table_object(1, bounds);
        if let Some(RichTextObjectContent::Table(table)) = span.content.as_mut() {
            let edge = crate::TableEdgeStyle {
                color: 0,
                width: f32::MAX,
                start_radius: 0.0,
                end_radius: 0.0,
            };
            table.style.border = Some(crate::TableBorder {
                left: edge,
                top: edge,
                right: edge,
                bottom: edge,
                metadata: crate::TableRecordMetadata::default(),
            });
        }
        assert!(bounds.is_nonempty_in_f64_and_finite_in_f32());
        assert_invalid_bounds(span);
    }
}
