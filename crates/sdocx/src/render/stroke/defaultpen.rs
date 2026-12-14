use super::StrokeRequest;
use crate::{DefaultPenOutputScale, PreparedStroke};

pub(super) fn apply_output_scale(request: StrokeRequest<'_>, paint: &mut PreparedStroke<'_>) {
    if !request.is_full_page() || paint.ordered_disk_replay.is_none() {
        return;
    }
    let (Some(profile), Some(radii)) = (
        request.page.options.defaultpen_output_scale,
        paint.dot_radii.as_mut(),
    ) else {
        return;
    };
    let scale = match profile {
        DefaultPenOutputScale::Half => 0.5,
        DefaultPenOutputScale::One => 1.0,
        DefaultPenOutputScale::Two => 2.0,
        DefaultPenOutputScale::Four => 4.0,
        DefaultPenOutputScale::Eight => 8.0,
    };
    for radius in radii {
        *radius = (*radius - 0.2 / scale).max(0.0);
    }
}

#[cfg(test)]
mod tests;
