mod marker2_scale;
mod marker3_scale;

#[cfg(feature = "pdf")]
pub(crate) mod legacy_marker_vector;

#[cfg(all(test, feature = "pdf"))]
mod legacy_marker_alpha_tests;
#[cfg(all(test, feature = "pdf"))]
mod marker2_guard_tests;
#[cfg(all(test, feature = "serde"))]
mod marker3;
#[cfg(test)]
mod tests;

use super::{StrokeDispatch, StrokeRequest};
use crate::PreparedStroke;
use crate::ink::PreparedGeometry;
use crate::render::{Marker3OutputScale, vector::Scene};

#[cfg(feature = "pdf")]
pub(super) fn try_render_full_page(svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
    let StrokeRequest { page, stroke, .. } = request;
    if let Some(profile) = page.options.legacy_marker_vector_profile
        && legacy_marker_vector::render(
            svg,
            stroke,
            page.theme,
            page.viewport,
            profile,
            &mut page.budgets.legacy_marker_budget.borrow_mut(),
        )
    {
        return StrokeDispatch::Handled;
    }
    StrokeDispatch::Fallback
}

pub(super) fn try_render_prepared(
    svg: &mut Scene,
    request: StrokeRequest<'_>,
    paint: &PreparedStroke<'_>,
) -> StrokeDispatch {
    let StrokeRequest {
        page,
        stroke,
        replay_index,
    } = request;
    if paint.profile == Some("Marker3")
        && paint
            .dot_radii
            .as_ref()
            .is_some_and(|radii| !radii.is_empty() && radii.iter().all(|&radius| radius == 0.0))
    {
        svg.empty_replay_stroke(replay_index);
        return StrokeDispatch::Handled;
    }
    if !request.is_full_page() {
        return StrokeDispatch::Fallback;
    }
    if page.options.marker2_output_scale == Some(2)
        && paint.profile == Some("Marker2")
        && stroke.points.len() >= 2
        && stroke
            .points
            .iter()
            .all(|p| p.x.is_finite() && p.y.is_finite() && p.x.abs() <= 256.0 && p.y.abs() <= 256.0)
        && stroke.rendering.as_ref().is_some_and(|r| {
            r.tool_type_raw == 2
                && r.advanced_settings.as_deref() == Some("")
                && r.properties.compressed
                && r.style.stroke_type_raw == Some(0)
        })
        && paint.dot_radii.as_ref().is_some_and(|r| {
            !r.is_empty()
                && (r.iter().all(|&radius| radius == 1.0) || r.iter().all(|&radius| radius == 1.5))
        })
        && marker2_scale::render(
            svg,
            paint,
            Marker3OutputScale::Two,
            &page.budgets.marker2_remaining_vertices,
        )
    {
        return StrokeDispatch::Handled;
    }
    let marker3_output_scale = page.options.marker3_output_scale;
    if matches!(paint.profile, Some("Marker3" | "StraightMarker"))
        && stroke.rendering.as_ref().is_some_and(|rendering| {
            // Stylus disks already represent the middle of the coverage
            // fringe. The scale profile expects the original outer radius.
            !rendering.properties.stylus_channels
                && (rendering.tool_type_raw == 2
                    || (rendering.tool_type_raw == 1
                        && matches!(
                            marker3_output_scale,
                            Some(
                                Marker3OutputScale::One
                                    | Marker3OutputScale::Two
                                    | Marker3OutputScale::Four
                            )
                        )))
                && matches!(
                    rendering.pen_name.as_deref(),
                    Some(
                        "com.samsung.android.sdk.pen.pen.preload.Marker3"
                            | "com.samsung.android.sdk.pen.pen.preload.StraightMarker"
                    )
                )
        })
        && let Some(profile) = marker3_output_scale
        && marker3_scale::render(svg, paint, profile)
    {
        return StrokeDispatch::Handled;
    }
    StrokeDispatch::Fallback
}

pub(super) fn apply_prepared_geometry(request: StrokeRequest<'_>, paint: &mut PreparedStroke<'_>) {
    let StrokeRequest {
        page,
        stroke,
        replay_index,
    } = request;
    if request.is_full_page()
        && matches!(page.options.marker4_v7_finger_output_scale, Some(1 | 2 | 4))
        && let Some(ink) = crate::ink::marker4::prepare_v7_finger_bounded(
            stroke,
            &page.budgets.marker4_v7_remaining_stamps,
        )
    {
        paint.replace_geometry(PreparedGeometry::RectangularStamps {
            points: ink.points,
            sample_ends: ink.sample_ends,
            stamp: ink.stamp,
        });
        paint.opacity = ink.opacity;
    }
    if replay_index.is_none()
        && let Some(profile) = page.options.legacy_marker_centerline_profile
        && let Some(points) = crate::ink::legacy_marker_mesh::prepare(
            stroke,
            [profile.screen_width, profile.screen_height],
        )
    {
        paint.replace_geometry(PreparedGeometry::UnindexedPolyline { points });
        if let Some((argb, size)) = stroke.rendering.as_ref().and_then(|r| {
            if matches!(r.advanced_settings.as_deref(), Some("" | "1;")) {
                Some((r.style.color_argb.unwrap_or(0xff00_0000), r.style.pen_size?))
            } else {
                None
            }
        }) {
            paint.width = f64::from(size.clamp(0.4, 800.0).trunc());
            paint.opacity = f64::from(argb >> 24) / 255.0;
            paint.color = page.theme.stroke_foreground(stroke, argb);
        }
    }
}
