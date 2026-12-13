use super::{StrokeDispatch, StrokeRequest};
use crate::render::{
    RenderOptions, RenderTheme,
    vector::{Scene, color_hex},
};
use crate::{PreparedStroke, Stroke};

mod half_grid;
mod preparation;
mod vector;

pub(super) use half_grid::Budget;
use preparation::prepare_v9;

pub(super) fn try_render_half_grid(svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
    let stroke = request.stroke;
    let options = request.page.options;
    if let Some(view) = options.inkpen2_half_grid_viewport
        && view.width.checked_mul(2) == Some(request.page.viewport[0])
        && view.height.checked_mul(2) == Some(request.page.viewport[1])
        && let Some(rendering) = stroke.rendering.as_ref()
        && rendering
            .style
            .color_argb
            .is_some_and(|argb| argb >> 24 == 255)
        && let Some(ink) =
            preparation::prepare_v1_half_grid(stroke, options.inkpen2_profile, request.page.theme)
        && half_grid::render(
            svg,
            &ink,
            view,
            &request.page.budgets.inkpen2_half_grid_budget,
        )
    {
        return StrokeDispatch::Handled;
    }
    StrokeDispatch::Fallback
}

pub(super) fn try_render_vector(svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
    let StrokeRequest {
        page,
        stroke,
        replay_index,
    } = request;
    if replay_index.is_none()
        && let Some(scale) = page.options.inkpen2_v1_output_scale
        && let Some(ink) =
            preparation::prepare_v1_vector(stroke, page.options.inkpen2_profile, page.theme, scale)
    {
        vector::render(svg, &ink, None);
        return StrokeDispatch::Handled;
    }
    if let Some(ink) = prepare_v9(stroke, page.options.inkpen2_profile, page.theme) {
        vector::render(svg, &ink, replay_index);
        return StrokeDispatch::Handled;
    }
    StrokeDispatch::Fallback
}

pub(super) fn prepare_replay<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    options: &RenderOptions,
) -> Option<PreparedStroke<'a>> {
    let mut ink = prepare_v9(stroke, options.inkpen2_profile, theme)?;
    let mut prepared = super::prepare_stroke_for_page(stroke, theme.is_dark());
    prepared.bounds = Some(ink.bounds);
    prepared.color = color_hex(&ink.color);
    prepared.opacity = ink.opacity;
    // The stamp producer grows this buffer geometrically. Replay retains it.
    ink.records.shrink_to_fit();
    prepared.replace_geometry(crate::ink::PreparedGeometry::InkPen2V9(ink));
    prepared.profile = Some("InkPen2V9");
    prepared.support = crate::InkSupport::Reconstructed;
    Some(prepared)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod v1_tests;
