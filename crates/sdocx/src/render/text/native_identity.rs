use std::sync::Arc;

use crate::{Color, RichTextSpanType};

use super::{RenderTheme, TextMeasureStyle};

#[derive(Debug, Clone, PartialEq)]
pub(in crate::render) struct NativeDrawSpan {
    pub font_size: f32,
    pub foreground: u32,
    pub background: u32,
    pub composing_background: u32,
    pub style_bits: u8,
    pub family: Option<Arc<str>>,
    pub underline: u32,
    pub correction_foreground: u32,
    pub flags: u8,
    pub correction_foreground_enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render) enum NativeIdentityUnavailable {
    UnsupportedCorrection,
    MalformedSpan(RichTextSpanType),
    InvalidFontMetrics,
}

impl NativeDrawSpan {
    pub(super) fn is_hyperlink(&self) -> bool {
        self.flags & 1 != 0
    }

    pub(super) fn is_widget_object(&self) -> bool {
        self.flags & 2 != 0
    }

    pub(super) fn measurement_style(&self) -> TextMeasureStyle {
        TextMeasureStyle {
            font_size: self.font_size,
            foreground: self.foreground,
            family: self.family.clone(),
            style_bits: self.style_bits & 0xc3,
        }
    }
}

pub(super) fn mapped_argb(argb: u32, theme: RenderTheme) -> u32 {
    let mapped = theme.span_color(Color {
        r: (argb >> 16) as u8,
        g: (argb >> 8) as u8,
        b: argb as u8,
    });
    argb & 0xff00_0000 | u32::from(mapped.r) << 16 | u32::from(mapped.g) << 8 | u32::from(mapped.b)
}

#[cfg(test)]
mod tests {
    use super::super::{StyledText, TextContext, TextSettings, TextSpanProducer};
    use super::*;
    use crate::{
        BoundingBox, ObjectSpanLayoutConstraint, ObjectSpanLayoutOption, ObjectType, PlacedImage,
        RichTextObjectContent, RichTextObjectSpan, RichTextSpan, SpanIntervalType,
    };

    fn object_span() -> RichTextObjectSpan {
        RichTextObjectSpan {
            object_type: ObjectType::Image,
            object_data: Vec::new(),
            content: Some(RichTextObjectContent::Image(Box::new(PlacedImage {
                bbox: BoundingBox {
                    x_min: 0.0,
                    y_min: 0.0,
                    x_max: 30.0,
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
            text_index_utf16: 0,
            layout_option: ObjectSpanLayoutOption::Inline,
            layout_constraint: ObjectSpanLayoutConstraint::Normal,
        }
    }

    fn raw_span(kind: RichTextSpanType, payload: Vec<u8>) -> RichTextSpan {
        RichTextSpan {
            kind,
            start_utf16: 0,
            end_utf16: 1,
            interval_type: SpanIntervalType::ClosedOpen,
            payload,
        }
    }

    #[test]
    fn foreground_span_changes_only_the_native_color_within_its_range() {
        let mut content = super::super::tests::text_box();
        content.spans.push(raw_span(
            RichTextSpanType::ForegroundColor,
            0x8012_3456_u32.to_le_bytes().to_vec(),
        ));
        let styled = StyledText::new(&content, TextContext::Flow, TextSettings::default());
        let theme = RenderTheme::for_canvas(false);
        let colored = styled
            .resolved_style_at(0, theme, None)
            .native_draw
            .unwrap();
        let ordinary = styled
            .resolved_style_at(1, theme, None)
            .native_draw
            .unwrap();
        assert_eq!(
            ordinary,
            NativeDrawSpan {
                font_size: 17.0,
                foreground: 0xff26_2626,
                background: 0,
                composing_background: 0,
                style_bits: 0,
                family: None,
                underline: 0xff00_0000,
                correction_foreground: 0xff00_0000,
                flags: 0,
                correction_foreground_enabled: false,
            }
        );
        assert_eq!(
            colored,
            NativeDrawSpan {
                foreground: 0x8012_3456,
                ..ordinary
            }
        );
    }

    #[test]
    fn fractional_unclamped_native_defaults_keep_recovery_but_have_no_exact_identity() {
        let mut content = super::super::tests::text_box();
        let settings = TextSettings {
            font_size_delta: -16.75,
            ..Default::default()
        };
        let theme = RenderTheme::for_canvas(false);
        let styled = StyledText::new(&content, TextContext::Flow, settings);
        let recovered = styled.resolved_style_at(0, theme, None);
        assert_eq!(recovered.paint.font_size, 1.0);
        assert_eq!(recovered.measurement.font_size, 1.0);
        assert_eq!(
            recovered.native_draw,
            Err(NativeIdentityUnavailable::InvalidFontMetrics)
        );
        content.spans.push(raw_span(
            RichTextSpanType::FontSize,
            17.0_f32.to_le_bytes().to_vec(),
        ));
        let explicit = StyledText::new(&content, TextContext::Flow, settings)
            .resolved_style_at(0, theme, None);
        assert_eq!(explicit.native_draw.unwrap().font_size, 1.0);
    }

    #[test]
    fn unavailable_source_ranges_and_widget_object_guards_restore_identity() {
        let mut content = super::super::tests::text_box();
        content.text = "\u{fffc}A".into();
        content.object_spans.push(object_span());
        content.spans.push(raw_span(
            RichTextSpanType::ComposingBackgroundColor,
            Vec::new(),
        ));
        for producer in [TextSpanProducer::Widget, TextSpanProducer::Drawing] {
            let styled = StyledText::with_span_producer(
                &content,
                TextContext::Flow,
                TextSettings::default(),
                producer,
            );
            let first = styled
                .resolved_style_at(0, RenderTheme::for_canvas(false), None)
                .native_draw;
            assert_eq!(first.is_ok(), producer == TextSpanProducer::Widget);
            assert!(
                styled
                    .resolved_style_at(1, RenderTheme::for_canvas(false), None)
                    .native_draw
                    .is_ok()
            );
        }
        content.spans[0] = raw_span(RichTextSpanType::SpellCorrection, Vec::new());
        let styled = StyledText::new(&content, TextContext::Flow, TextSettings::default());
        assert_eq!(
            styled
                .resolved_style_at(0, RenderTheme::for_canvas(false), None)
                .native_draw,
            Err(NativeIdentityUnavailable::UnsupportedCorrection)
        );
        assert!(
            styled
                .resolved_style_at(1, RenderTheme::for_canvas(false), None)
                .native_draw
                .is_ok()
        );
        content.spans[0].end_utf16 = 0;
        let styled = StyledText::new(&content, TextContext::Flow, TextSettings::default());
        assert!(
            styled
                .resolved_style_at(0, RenderTheme::for_canvas(false), None)
                .native_draw
                .is_ok()
        );
    }
}
