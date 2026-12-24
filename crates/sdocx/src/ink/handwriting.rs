//! Common stylus fields for the saved Pen, Pencil and Brush Pen profiles.

use crate::{Stroke, StrokeStyle};

pub(crate) const REFERENCE_SHORT_SIDE: i32 = 1080;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineStyle {
    Solid,
    Dashed,
    Dotted,
}

impl LineStyle {
    fn decode(raw: Option<u16>) -> Option<Self> {
        match raw.unwrap_or_default() {
            0 => Some(Self::Solid),
            1 => Some(Self::Dashed),
            2 => Some(Self::Dotted),
            _ => None,
        }
    }
}

/// Shared Pen, Pencil and Brush Pen inputs. Each tool further restricts the
/// supported line styles, width modes and opacity settings.
pub(crate) struct SavedStylus<'a> {
    pub stroke: &'a Stroke,
    pub size: f32,
    pub tolerance: f32,
    pub line: LineStyle,
    pub color_argb: Option<u32>,
    pub size_level: Option<i32>,
    pub fixed_width: bool,
    pub fixed_opacity: bool,
}

impl<'a> SavedStylus<'a> {
    pub(crate) fn from_stroke(stroke: &'a Stroke) -> Option<Self> {
        let saved = stroke.rendering.as_ref()?;
        let flags = saved.properties;
        let style = &saved.style;
        let size = style.pen_size?;
        let tolerance = style.initial_tolerance?;
        if saved.tool_type_raw != 2
            || saved
                .metadata
                .as_ref()?
                .rotation_degrees
                .is_some_and(|v| v != 0.)
            || !flags.compressed
            || !flags.stylus_channels
            || !flags.millisecond_timestamps
            || !flags.binary_added
            || flags.generated
            || flags.replay_only
            || flags.eraser
            || flags.top_layer_pen
            || flags.alpha_lock
            || flags.rainbow_effect
            || flags.straighten
            || flags.reveal_mode
            || style.stroke_type_raw.unwrap_or_default() != 0
            || style.color_type_raw.unwrap_or_default() != 0
            || style.color_argb.is_some_and(|argb| argb >> 24 != 255)
            || stroke.pen_width != size
            || !tolerance.is_finite()
            || tolerance < 0.
        {
            return None;
        }
        // Do not silently drop pattern, gradient, dash offset or unknown fields.
        let supported = StrokeStyle {
            pen_name_id: style.pen_name_id,
            advanced_pen_setting_id: style.advanced_pen_setting_id,
            pen_size: Some(size),
            color_argb: style.color_argb,
            fixed_width: Some(size),
            size_level: style.size_level,
            initial_tolerance: style.initial_tolerance,
            particle_density: Some(1),
            line_type_raw: style.line_type_raw,
            stroke_type_raw: style.stroke_type_raw,
            color_type_raw: style.color_type_raw,
            ..Default::default()
        };
        if *style != supported {
            return None;
        }
        Some(Self {
            stroke,
            size,
            tolerance,
            line: LineStyle::decode(style.line_type_raw)?,
            color_argb: style.color_argb,
            size_level: style.size_level,
            fixed_width: flags.fixed_width,
            fixed_opacity: flags.fixed_opacity,
        })
    }
}
