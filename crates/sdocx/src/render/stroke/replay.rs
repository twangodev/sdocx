//! Prepare the geometry and sample boundaries consumed by page replay.

use super::{inkpen, inkpen2, magicpen, pencil3};
use crate::Stroke;
use crate::ink::{normalized_stroke_width, stroke_source_color};
use crate::render::{RenderOptions, RenderTheme};

/// Prepare replay geometry in the same one-source-unit-per-SVG-pixel context
/// used by canonical page exports. The context-free `prepare_stroke` keeps
/// its compatibility behavior.
pub fn prepare_stroke_for_page(stroke: &Stroke, dark_mode: bool) -> crate::PreparedStroke<'_> {
    if stroke.points.len() <= 1 {
        return empty_saved_stroke_paint(stroke, RenderTheme::for_canvas(dark_mode));
    }
    prepare_saved_replay(stroke, dark_mode)
}

fn prepare_saved_replay(stroke: &Stroke, dark_mode: bool) -> crate::PreparedStroke<'_> {
    let mut prepared = crate::ink::prepare_stroke_for_context(
        stroke,
        dark_mode,
        crate::ink::InkRenderContext::CanonicalPage,
    );
    let theme = RenderTheme::for_canvas(dark_mode);
    magicpen::apply_page_replay(stroke, theme, &mut prepared);
    inkpen::apply_page_replay(stroke, theme, &mut prepared);
    prepared
}

fn empty_saved_stroke_paint(stroke: &Stroke, theme: RenderTheme) -> crate::PreparedStroke<'_> {
    crate::PreparedStroke::empty_saved(
        stroke.points.len(),
        normalized_stroke_width(stroke.pen_width),
        theme.foreground(stroke_source_color(stroke)),
    )
}

/// Prepare replay metadata with a resolved theme, including explicit
/// InkPen or InkPen2 profiles. For Pencil3 profiles, use
/// [`prepare_stroke_for_viewport_with_theme`] with the actual rendered page size.
pub fn prepare_stroke_for_page_with_theme<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    options: &RenderOptions,
) -> crate::PreparedStroke<'a> {
    if stroke.points.len() <= 1 {
        return empty_saved_stroke_paint(stroke, theme);
    }
    inkpen::prepare_themed_replay(stroke, theme, options)
        .or_else(|| inkpen2::prepare_replay(stroke, theme, options))
        .unwrap_or_else(|| prepare_saved_replay(stroke, theme.is_dark()))
}

/// Prepare replay metadata for an actual rendered page viewport. This applies
/// the same canvas eligibility check as SVG/PDF rendering for Pencil3 profiles.
/// For transformed descendants with at least two points, use [`crate::prepare_stroke`]
/// to match the renderer's native-profile exclusion.
pub fn prepare_stroke_for_viewport_with_theme<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    options: &RenderOptions,
    viewport: [u32; 2],
) -> crate::PreparedStroke<'a> {
    if stroke.points.len() <= 1 {
        return empty_saved_stroke_paint(stroke, theme);
    }
    if let Some(prepared) = inkpen::prepare_empty_viewport_replay(stroke, theme, options, viewport)
    {
        return prepared;
    }
    pencil3::prepare_replay(stroke, theme, viewport, options.pencil3_profile)
        .unwrap_or_else(|| prepare_stroke_for_page_with_theme(stroke, theme, options))
}

#[cfg(test)]
mod tests;
