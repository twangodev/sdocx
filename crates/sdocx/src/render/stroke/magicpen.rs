use super::{StrokeDispatch, StrokeRequest};
use crate::render::{
    RenderTheme,
    vector::{BoundedContours, Group, Paint, Path, Rectangle, ReplayPath, Scene, Styled},
};
use crate::{PreparedStroke, Stroke};

pub(super) fn try_render(svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
    let StrokeRequest {
        page,
        stroke,
        replay_index,
    } = request;
    if page.viewport.contains(&0) {
        return StrokeDispatch::Fallback;
    }
    let Some(ink) = crate::ink::prepare_magicpen_v1_source(stroke) else {
        return StrokeDispatch::Fallback;
    };
    let Some(path) = magicpen_v1_vector_path(
        &ink,
        replay_index.is_some(),
        page.options
            .magicpen_output_scale
            .filter(|scale| matches!(scale, 1 | 2 | 4))
            .filter(|_| request.is_full_page())
            .unwrap_or(1),
    ) else {
        return StrokeDispatch::Fallback;
    };

    let color = page.theme.stroke_foreground(stroke, ink.argb);
    let opacity = f64::from((ink.argb >> 24) as u8) / 255.0;
    if page.options.magicpen_host_minimum_dot_grid
        && page.options.magicpen_output_scale == Some(1)
        && request.is_full_page()
        && let Some(cell) = magicpen_minimum_dot_cell(&ink.records, page.viewport)
    {
        if let MagicPenMinimumDot::Cell { x, y, alpha } = cell {
            svg.push(
                Rectangle::new()
                    .x(f64::from(x))
                    .y(f64::from(y))
                    .width(1.0)
                    .height(1.0)
                    .fill(Paint::from_hex(&color))
                    .fill_opacity(alpha * opacity),
            );
        }
        return StrokeDispatch::Handled;
    }
    svg.with_replay_stroke(replay_index, |svg, _| {
        let path = path.fill(Paint::from_hex(&color));
        if opacity == 1.0 {
            svg.push(path);
        } else {
            svg.push(Group::new().opacity(opacity).add(path));
        }
    });
    StrokeDispatch::Handled
}

pub(super) fn apply_page_replay(
    stroke: &Stroke,
    theme: RenderTheme,
    prepared: &mut PreparedStroke<'_>,
) {
    if let Some(ink) = crate::ink::prepare_magicpen_v1_source(stroke)
        && magicpen_v1_contours(&ink, 1, &mut BoundedContours::measure()).is_some()
    {
        let color = theme.stroke_foreground(stroke, ink.argb);
        let mut sample_ends = ink.sample_ends;
        if let Some(last) = sample_ends.last_mut() {
            *last = ink.points.len();
        }
        prepared.replace_geometry(crate::ink::PreparedGeometry::SampledDisks {
            points: ink.points,
            sample_ends,
            radii: ink.radii.into_iter().map(f64::from).collect(),
        });
        prepared.bounds = Some(ink.bounds);
        prepared.color = color;
        prepared.opacity = f64::from((ink.argb >> 24) as u8) / 255.0;
        prepared.top_layer = false;
        prepared.profile = Some("MagicPen");
        prepared.support = crate::InkSupport::Reconstructed;
    }
}

#[derive(Debug, PartialEq)]
enum MagicPenMinimumDot {
    Invisible,
    Cell { x: i32, y: i32, alpha: f64 },
}

fn magicpen_minimum_dot_cell(
    records: &[[u32; 3]],
    viewport: [u32; 2],
) -> Option<MagicPenMinimumDot> {
    let [record] = records else { return None };
    let [x, y, radius] = record.map(|word| f64::from(f32::from_bits(word)));
    if radius != 0.5
        || viewport[0] != viewport[1]
        || !(32..=256).contains(&viewport[0])
        || !viewport[1].is_multiple_of(2)
        || !x.is_finite()
        || !y.is_finite()
        || x < 2.0
        || y < 2.0
        || x + 2.0 >= f64::from(viewport[0])
        || y + 2.0 >= f64::from(viewport[1])
        || (x * 4.0).fract() != 0.0
        || (y * 4.0).fract() != 0.0
        || x > 200.5
        || y > 150.5
    {
        return None;
    }
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let distance = |px: i32, py: i32| (f64::from(px) + 0.5 - x).hypot(f64::from(py) + 0.5 - y);
    let remaining = radius - distance(ix, iy);
    if remaining <= 0.0 {
        return Some(MagicPenMinimumDot::Invisible);
    }
    let qx = ix.div_euclid(2) * 2;
    let qy = iy.div_euclid(2) * 2;
    let width = (distance(qx + 1, iy) - distance(qx, iy)).abs()
        + (distance(ix, qy + 1) - distance(ix, qy)).abs();
    let alpha = if width == 0.0 {
        1.0
    } else {
        (remaining / width).clamp(0.0, 1.0)
    };
    Some(MagicPenMinimumDot::Cell {
        x: ix,
        y: iy,
        alpha: (alpha * 255.0).round() / 255.0,
    })
}

#[cfg(test)]
#[test]
fn magicpen_minimum_dot_cell_is_bounded_to_captured_grid() {
    let record = |x: f32, y: f32, r: f32| [x.to_bits(), y.to_bits(), r.to_bits()];
    assert_eq!(
        magicpen_minimum_dot_cell(&[record(8.0, 8.0, 0.5)], [32, 32]),
        Some(MagicPenMinimumDot::Invisible)
    );
    assert!(matches!(
        magicpen_minimum_dot_cell(&[record(8.5, 8.5, 0.5)], [32, 32]),
        Some(MagicPenMinimumDot::Cell { x: 8, y: 8, .. })
    ));
    assert_eq!(
        magicpen_minimum_dot_cell(&[record(8.1, 8.5, 0.5)], [32, 32]),
        None
    );
    assert_eq!(
        magicpen_minimum_dot_cell(&[record(8.5, 8.5, 0.5)], [32, 31]),
        None
    );
    assert_eq!(
        magicpen_minimum_dot_cell(&[record(1.5, 8.5, 0.5)], [32, 32]),
        None
    );
    assert_eq!(
        magicpen_minimum_dot_cell(&[record(8.5, 8.5, 1.0)], [32, 32]),
        None
    );
    assert_eq!(
        magicpen_minimum_dot_cell(&[record(8.5, 8.5, 0.5); 2], [32, 32]),
        None
    );
}

fn magicpen_v1_vector_path(
    ink: &crate::ink::PreparedMagicPenV1,
    replay: bool,
    scale: u32,
) -> Option<Path> {
    let mut path = ReplayPath::default();
    magicpen_v1_contours(ink, scale, &mut path.bounded_contours(replay))?;
    Some(path.finish())
}

fn magicpen_v1_contours(
    ink: &crate::ink::PreparedMagicPenV1,
    scale: u32,
    contours: &mut BoundedContours<'_>,
) -> Option<()> {
    if ink.records.is_empty()
        || ink.records.len() > 65_536
        || ink.sample_ends.is_empty()
        || ink.sample_ends.len() > 100_000
        || ink.sample_ends.first() != Some(&0)
        || ink.sample_ends.windows(2).any(|pair| pair[0] > pair[1])
        || ink.sample_ends.iter().any(|&end| end > ink.records.len())
        || ink.terminal_range.start > ink.terminal_range.end
        || ink.terminal_range.end != ink.records.len()
        || ink
            .sample_ends
            .last()
            .is_none_or(|&end| end > ink.terminal_range.start && end != ink.terminal_range.end)
    {
        return None;
    }
    // ReplaySvg resolves saved samples through PreparedStroke::sample_ends,
    // then indexes these prefixes by emitted stamp count, not source event.
    let mut data = String::new();
    for record in &ink.records {
        crate::ink::write_magicpen_source_contour_path(
            std::slice::from_ref(record),
            scale,
            &mut data,
        )?;
        contours.append(&data)?;
    }
    Some(())
}

#[cfg(test)]
mod tests;
