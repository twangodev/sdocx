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

#[derive(Clone, Copy, Debug)]
pub(crate) struct DashPattern {
    pub painted: f32,
    pub period: f32,
}

impl DashPattern {
    pub fn gap_step(self, distance: f32, traveled: f32, spacing: f32) -> Option<f32> {
        let phase = ((distance + traveled) - spacing) % self.period;
        (phase >= self.painted).then(|| (self.period - phase).max(0.01))
    }
}

/// Shared Pen, Pencil and Brush Pen inputs. Each tool further restricts the
/// supported line styles, width modes and opacity settings.
pub(crate) struct SavedStylus<'a> {
    pub stroke: &'a Stroke,
    pub size: f32,
    pub tolerance: f32,
    pub line: LineStyle,
    pub color_argb: u32,
    pub size_level: Option<i32>,
    pub fixed_width: Option<f32>,
    pub fixed_opacity: bool,
}

impl<'a> SavedStylus<'a> {
    pub fn dash_pattern(&self, dots: [f32; 2]) -> Option<DashPattern> {
        let [on, off] = match self.line {
            LineStyle::Solid => return None,
            LineStyle::Dashed => match self.size_level {
                Some(21..=70) => [2.6, 2.6],
                Some(71..=100) => [2.3, 2.3],
                _ => [3., 3.],
            },
            LineStyle::Dotted => dots,
        };
        let painted = on * self.size;
        Some(DashPattern {
            painted,
            period: off.mul_add(self.size, painted),
        })
    }

    pub(crate) fn from_stroke(stroke: &'a Stroke) -> Option<Self> {
        Self::from_layer(stroke, false)
    }

    #[cfg(feature = "pdf")]
    pub(crate) fn highlighter(stroke: &'a Stroke) -> Option<Self> {
        Self::from_layer(stroke, true)
    }

    fn from_layer(stroke: &'a Stroke, top: bool) -> Option<Self> {
        let saved = stroke.rendering.as_ref()?;
        let flags = saved.properties;
        let style = &saved.style;
        let size = style.pen_size?;
        let color_argb = style.color_argb.unwrap_or(0xff00_0000);
        let tolerance = style.initial_tolerance.unwrap_or(0.);
        let rotation = saved.metadata.as_ref()?.rotation_degrees.unwrap_or(0.);
        let rotated_shape = top
            && saved.tool_type_raw == 0
            && saved.advanced_settings.as_deref() == Some("8;")
            && rotation.is_finite()
            && saved.is_shape();
        if !(saved.tool_type_raw == 2 || (top && saved.tool_type_raw == 0))
            || (rotation != 0. && !rotated_shape)
            || !flags.compressed
            || !flags.stylus_channels
            || !flags.millisecond_timestamps
            || !flags.binary_added
            || flags.generated
            || flags.replay_only
            || flags.eraser
            || flags.top_layer_pen != top
            || flags.alpha_lock
            || flags.rainbow_effect
            || flags.straighten
            || flags.reveal_mode
            || style.stroke_type_raw.unwrap_or_default() != 0
            || style.color_type_raw.unwrap_or_default() != 0
            || stroke.pen_width != size
            || !tolerance.is_finite()
            || tolerance < 0.
        {
            return None;
        }
        let pen_name = super::saved_pen_name(stroke);
        if let Some(offset) = style.dash_offset
            && (!offset.is_finite() || !matches!(pen_name, Some("InkPen2" | "Pencil2")))
        {
            return None;
        }
        if style
            .fixed_width
            .is_some_and(|width| !width.is_finite() || width < 0.)
        {
            return None;
        }
        let supported = StrokeStyle {
            pen_name_id: style.pen_name_id,
            advanced_pen_setting_id: style.advanced_pen_setting_id,
            pen_size: Some(size),
            color_argb: style.color_argb,
            fixed_width: style.fixed_width,
            dash_offset: style.dash_offset,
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
            color_argb,
            size_level: style.size_level,
            fixed_width: if flags.fixed_width && pen_name != Some("Pencil2") {
                Some(style.fixed_width?)
            } else {
                None
            },
            fixed_opacity: flags.fixed_opacity,
        })
    }
}
