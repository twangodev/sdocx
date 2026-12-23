//! Stroke colors and pressure-sensitive widths shared by inspection and rendering.

use crate::theme::{RenderTheme, argb_rgb};
use crate::{Color, Stroke, StrokeRendering, StrokeStyle};

// Pressure channel on v4.4.x files can be present but all-zero; treat as absent.
const PRESSURE_PRESENT_EPSILON: f64 = 0.01;

/// Shared paint values for SVG output and interactive stroke inspection.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct StrokePaint {
    pub color: String,
    pub width: f64,
    /// One width per point-to-point segment; absent for a constant-width polyline.
    pub segment_widths: Option<Vec<f64>>,
}

/// Common saved stylus profile on the Pen and Pencil worksheet. Fixed width,
/// fixed opacity and broken-line modes are admitted separately by each tool.
pub(crate) fn saved_handwriting<'a>(
    stroke: &'a Stroke,
    name: &str,
    version: &str,
) -> Option<&'a StrokeRendering> {
    let saved = stroke.rendering.as_ref()?;
    let flags = saved.properties;
    let style = &saved.style;
    let size = style.pen_size?;
    if saved.pen_name.as_deref() != Some(name)
        || saved.advanced_settings.as_deref() != Some(version)
        || saved.tool_type_raw != 2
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
        || !style
            .initial_tolerance
            .is_some_and(|v| v.is_finite() && v >= 0.)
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
    (*style == supported).then_some(saved)
}

pub(crate) fn stroke_source_color(stroke: &Stroke) -> Option<Color> {
    // Preserve an explicit public color; recover saved RGB for bounded profiles
    // supported by native paint controls or source-derived color forwarding.
    stroke.color.or_else(|| {
        chinesebrush_source_color(stroke)
            .or_else(|| super::saved_inkpen_argb(stroke).map(argb_rgb))
            .or_else(|| super::saved_legacy_marker_argb(stroke).map(argb_rgb))
            .or_else(|| super::saved_airbrush_argb(stroke).map(argb_rgb))
            .or_else(|| super::pencil_source::saved_pencil3_v3_argb(stroke).map(argb_rgb))
            .or_else(|| saved_textured_pen_argb(stroke).map(argb_rgb))
    })
}

/// Recover ObjectStroke's omitted-color default only for canonical parsed
/// ChineseBrush records. Public/generic strokes and unsupported profiles keep
/// the established theme fallback.
fn chinesebrush_source_color(stroke: &Stroke) -> Option<Color> {
    let rendering = stroke.rendering.as_ref()?;
    if rendering.metadata.is_none()
        || rendering.pen_name.as_deref()
            != Some("com.samsung.android.sdk.pen.pen.preload.ChineseBrush")
        || !matches!(
            rendering.advanced_settings.as_deref(),
            None | Some("0;" | "1;" | "2;" | "3;" | "4;")
        )
    {
        return None;
    }
    Some(argb_rgb(rendering.style.color_argb.unwrap_or(0xff00_0000)))
}

/// Recover explicit source RGB for the observed Pencil2 V14, ColoredPencil V4,
/// WaterColorBrush V1/V2 and SimpleBrush null-setting routes. SimpleBrush has
/// one native color control; other colors are inferred from the shader's RGB
/// input. Their native paint is still outside the generic vector renderer; this does not
/// transfer ARGB alpha to whole-stroke opacity.
fn saved_textured_pen_argb(stroke: &Stroke) -> Option<u32> {
    const PENCIL2: &str = "com.samsung.android.sdk.pen.pen.preload.Pencil2";
    const COLORED_PENCIL: &str = "com.samsung.android.sdk.pen.pen.preload.ColoredPencil";
    const WATERCOLOR: &str = "com.samsung.android.sdk.pen.pen.preload.WaterColorBrush";
    const SIMPLE_BRUSH: &str = "com.samsung.android.sdk.pen.pen.preload.Brush";

    let rendering = stroke.rendering.as_ref()?;
    let properties = &rendering.properties;
    if rendering.metadata.is_none()
        || rendering.tool_type_raw != 2
        || properties.replay_only
        || properties.eraser
        || properties.fixed_width
        || properties.top_layer_pen
        || properties.alpha_lock
        || properties.fixed_opacity
        || properties.rainbow_effect
        || properties.straighten
        || properties.reveal_mode
        || rendering
            .style
            .stroke_type_raw
            .is_some_and(|value| value != 0)
        || rendering
            .style
            .color_type_raw
            .is_some_and(|value| value != 0)
    {
        return None;
    }

    let observed_profile = matches!(
        (
            rendering.pen_name.as_deref(),
            rendering.advanced_settings.as_deref(),
        ),
        (Some(PENCIL2), Some("" | "14;"))
            | (Some(COLORED_PENCIL), Some("4;"))
            | (Some(WATERCOLOR), None | Some(""))
            | (Some(SIMPLE_BRUSH), None)
    );
    observed_profile
        .then_some(rendering.style.color_argb)
        .flatten()
}

/// Resolve paint for a default light or dark canvas, without document metadata.
pub fn stroke_paint(stroke: &Stroke, dark_mode: bool) -> StrokePaint {
    let width = normalized_stroke_width(stroke.pen_width);
    let pressure = stroke.pressures.len() >= stroke.points.len().saturating_sub(1)
        && stroke
            .pressures
            .iter()
            .any(|&p| p > PRESSURE_PRESENT_EPSILON);
    StrokePaint {
        color: RenderTheme::for_canvas(dark_mode).foreground(stroke_source_color(stroke)),
        width,
        segment_widths: pressure.then(|| {
            stroke
                .pressures
                .iter()
                .take(stroke.points.len().saturating_sub(1))
                .map(|pressure| width * (0.3 + 0.7 * pressure.clamp(0.05, 1.0)))
                .collect()
        }),
    }
}

pub(crate) fn normalized_stroke_width(pen_width: f32) -> f64 {
    let raw_width = pen_width as f64 / 2.5;
    if raw_width.is_finite() && raw_width > 0.0 {
        raw_width.clamp(0.4, 12.0)
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn normalizes_and_clamps_stroke_widths() {
        assert_eq!(super::normalized_stroke_width(f32::NAN), 1.0);
        assert_eq!(super::normalized_stroke_width(f32::INFINITY), 1.0);
        assert_eq!(super::normalized_stroke_width(0.0), 1.0);
        assert_eq!(super::normalized_stroke_width(-1.0), 1.0);
        assert_eq!(super::normalized_stroke_width(0.1), 0.4);
        assert_eq!(super::normalized_stroke_width(10_000.0), 12.0);
        assert_eq!(super::normalized_stroke_width(5.0), 2.0);
    }
}
