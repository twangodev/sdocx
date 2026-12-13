use super::{StrokeDispatch, StrokeRequest};
use crate::ink::crayon2::sample_host_grid;
use crate::render::{
    rectangle,
    vector::{Paint, Scene, Styled},
};
use crate::{BoundingBox, Crayon2HostGrid};

pub(super) fn try_render(svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
    let stroke = request.stroke;
    if let Some(profile) = request.page.options.crayon2_grid_profile.as_ref()
        && request.page.viewport == [profile.width, profile.height]
        && stroke.color.is_some_and(|color| {
            let effective = request.page.theme.foreground_color(color);
            [effective.r, effective.g, effective.b]
                == [profile.rgba[0], profile.rgba[1], profile.rgba[2]]
                    .map(|v| (v * 255.).round() as u8)
        })
        && let (Ok(phase_x), Ok(phase_y)) = (
            profile.phase_x.as_slice().try_into(),
            profile.phase_y.as_slice().try_into(),
        )
    {
        let budget = &request.page.budgets.crayon2_grid_remaining;
        let grid = Crayon2HostGrid {
            phase_x,
            phase_y,
            point_atlas: &profile.point_atlas,
            background_texture: &profile.background_texture,
            width: profile.width,
            height: profile.height,
            clip_scale: profile.clip_scale,
            clip_translation: profile.clip_translation,
            background_scale: profile.background_scale,
            rgba: profile.rgba,
            background: None,
            max_samples: budget.get(),
        };
        if let Ok((fragments, used)) = sample_host_grid(stroke, &grid) {
            for fragment in fragments {
                let color = format!(
                    "#{:02x}{:02x}{:02x}",
                    fragment.rgb[0], fragment.rgb[1], fragment.rgb[2]
                );
                let bounds = BoundingBox {
                    x_min: f64::from(fragment.x),
                    y_min: f64::from(fragment.y),
                    x_max: f64::from(fragment.x + 1),
                    y_max: f64::from(fragment.y + 1),
                };
                svg.push(
                    rectangle(bounds, 0., 5)
                        .fill(Paint::from_hex(&color))
                        .fill_opacity(f64::from(fragment.alpha)),
                );
            }
            budget.set(budget.get() - used);
            return StrokeDispatch::Handled;
        }
    }
    StrokeDispatch::Fallback
}
