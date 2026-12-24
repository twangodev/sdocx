//! One decision for saved page ink and replay metadata. Explicit host
//! profiles have already had the opportunity to handle the stroke.

use super::{StrokeDispatch, StrokeRequest, pen, tape, textured::TexturePlan};
use crate::ink::{brushpen, handwriting::SavedStylus, pencil2};
use crate::render::{RenderTheme, vector::Scene};
use crate::{PreparedStroke, Stroke};

pub(super) enum HandwritingPlan<'a> {
    Pen(pen::PenPlan<'a>),
    Textured(TexturePlan<'a>),
    Marker(PreparedStroke<'a>),
    Tape(tape::TapePlan<'a>),
}

impl<'a> HandwritingPlan<'a> {
    pub(super) fn prepare(stroke: &'a Stroke, theme: RenderTheme) -> Option<Self> {
        let saved = stroke.rendering.as_ref()?;
        let class = saved
            .pen_name
            .as_deref()?
            .strip_prefix("com.samsung.android.sdk.pen.pen.preload.")?;
        let settings = saved.advanced_settings.as_deref()?;
        let stylus = || SavedStylus::from_stroke(stroke);
        // Class and version form a pair. Unknown combinations fall through
        // to the existing renderer without trying another tool's sampler.
        match (class, settings) {
            ("InkPen2", "9;") => pen::prepare(stylus()?, theme).map(Self::Pen),
            ("Pencil2", "15;") => {
                let pencil = pencil2::plan_page(stylus()?)?;
                Some(Self::Textured(TexturePlan::Pencil(pencil)))
            }
            ("BrushPen", "10;") => {
                let brush = brushpen::plan_page(stylus()?)?;
                Some(Self::Textured(TexturePlan::Brush(brush)))
            }
            // Marker3 shares its geometry and opacity rules with the
            // canonical sampler. Explicit scale profiles are non-stylus only.
            ("Marker3", "5;") if saved.properties.stylus_channels => Some(Self::Marker(
                super::prepare_context_stroke_with_theme(stroke, theme),
            )),
            ("TapePen", "1;") => tape::TapePlan::prepare(stroke).map(Self::Tape),
            _ => None,
        }
    }
}

pub(super) fn try_render(svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
    let Some(plan) = HandwritingPlan::prepare(request.stroke, request.page.theme) else {
        return StrokeDispatch::Fallback;
    };
    match plan {
        HandwritingPlan::Pen(pen) => pen.render(svg, request),
        HandwritingPlan::Textured(texture) => texture.render(svg, request),
        HandwritingPlan::Marker(paint) => {
            super::render_page_stroke_paint(svg, &paint, request.replay_index, request.page.slice);
            StrokeDispatch::Handled
        }
        HandwritingPlan::Tape(tape) => tape.render(svg, request),
    }
}

/// Metadata describes one stroke in isolation. No textures are sampled and
/// no work is reserved against the page while inspecting it.
pub(super) fn prepare_replay(
    stroke: &Stroke,
    theme: RenderTheme,
    page_width: Option<u32>,
) -> Option<PreparedStroke<'_>> {
    match HandwritingPlan::prepare(stroke, theme)? {
        HandwritingPlan::Pen(pen) => Some(pen.paint),
        HandwritingPlan::Textured(texture) => Some(texture.replay(theme)),
        HandwritingPlan::Marker(paint) => Some(paint),
        HandwritingPlan::Tape(tape) => tape.replay(theme, page_width),
    }
}
