//! Prepare the geometry and sample boundaries consumed by page replay.

use super::{fountain, inkpen, inkpen2, magicpen, pen, pencil3, tape, textured};
use crate::ink::{normalized_stroke_width, stroke_source_color};
use crate::model::ObjectPlacement;
use crate::render::{RenderOptions, RenderTheme};
use crate::{Page, PageObject, Stroke};

/// A borrowed page stroke paired with its prepared replay geometry.
#[derive(Debug)]
#[non_exhaustive]
pub struct ReplayStroke<'a> {
    pub object: &'a PageObject,
    pub stroke: &'a Stroke,
    pub geometry: crate::PreparedStroke<'a>,
}

impl Page {
    /// Iterate in stored order, preparing geometry on demand for the default
    /// canvas without caller-selected render profiles. Each zero-based position
    /// matches the SVG `data-replay-stroke` index, even when a stroke draws
    /// nothing. Empty and singleton strokes have empty geometry. Promoted
    /// descendants with at least two points use compatibility preparation.
    pub fn replay_strokes(&self, dark_mode: bool) -> impl Iterator<Item = ReplayStroke<'_>> {
        self.stored_strokes()
            .map(move |(object, stroke, placement)| {
                let geometry = match placement {
                    ObjectPlacement::Promoted if stroke.points.len() >= 2 => {
                        crate::prepare_stroke(stroke, dark_mode)
                    }
                    _ => prepare_stroke_for_page(stroke, dark_mode),
                };
                ReplayStroke {
                    object,
                    stroke,
                    geometry,
                }
            })
    }
}

/// Prepare replay geometry in the same one-source-unit-per-SVG-pixel context
/// used by canonical page exports. The context-free `prepare_stroke` keeps
/// its compatibility behavior.
pub fn prepare_stroke_for_page(stroke: &Stroke, dark_mode: bool) -> crate::PreparedStroke<'_> {
    if stroke.points.len() <= 1 {
        return empty_saved_stroke_paint(stroke, RenderTheme::for_canvas(dark_mode));
    }
    let theme = RenderTheme::for_canvas(dark_mode);
    fountain::prepare_replay(stroke, theme, None)
        .or_else(|| pen::prepare_replay(stroke, theme))
        .or_else(|| textured::prepare_replay(stroke, theme))
        .or_else(|| tape::prepare_replay(stroke, theme, None))
        .unwrap_or_else(|| prepare_saved_replay(stroke, dark_mode))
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

/// Prepare replay metadata with a resolved theme, including Fountain output
/// scales and explicit InkPen or InkPen2 profiles. For Pencil3 profiles, use
/// [`prepare_stroke_for_viewport_with_theme`] with the actual rendered page size.
pub fn prepare_stroke_for_page_with_theme<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    options: &RenderOptions,
) -> crate::PreparedStroke<'a> {
    if stroke.points.len() <= 1 {
        return empty_saved_stroke_paint(stroke, theme);
    }
    prepare_themed_stroke(stroke, theme, options, None)
}

fn prepare_themed_stroke<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    options: &RenderOptions,
    page_width: Option<u32>,
) -> crate::PreparedStroke<'a> {
    fountain::prepare_replay(stroke, theme, Some(options))
        .or_else(|| inkpen::prepare_themed_replay(stroke, theme, options))
        .or_else(|| inkpen2::prepare_replay(stroke, theme, options))
        .or_else(|| pen::prepare_replay(stroke, theme))
        .or_else(|| textured::prepare_replay(stroke, theme))
        .or_else(|| tape::prepare_replay(stroke, theme, page_width))
        .unwrap_or_else(|| {
            let mut paint = prepare_saved_replay(stroke, theme.is_dark());
            // Inverted PDF paper preserves chromatic marker ink even though
            // its canvas is dark. Match the theme used by the page renderer.
            if paint.profile == Some("Marker3") && paint.sample_ends.is_some() {
                super::apply_context_stroke_theme(stroke, theme, &mut paint);
            }
            paint
        })
}

/// Prepare replay metadata for an actual rendered page viewport. This applies
/// the same canvas eligibility check as SVG/PDF rendering for Pencil3 profiles.
/// For transformed descendants with at least two points, use [`crate::prepare_stroke`]
/// to match the renderer's native-profile exclusion. [`Page::replay_strokes`]
/// handles descendants and the empty geometry of shorter strokes automatically.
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
        .unwrap_or_else(|| prepare_themed_stroke(stroke, theme, options, Some(viewport[0])))
}

#[cfg(test)]
mod tests;
