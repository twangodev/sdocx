use super::shape::Strip;
use crate::ink::tapepen::PATTERN_SIDE;
use crate::render::vector::{
    ClipPath, Data, Definitions, Group, LineCap, Paint, Path, Rectangle, Scene, Styled, Transform,
};
use crate::{BoundingBox, Point, Stroke, StrokeRendering, StrokeStyle};
use std::ops::Range;

const MAX_CROSSES: usize = 2048;
pub(super) const FIELD_COLOR: &str = "#c8e9f1";
const CROSS_COLOR: &str = "#3f5480";

pub(super) fn strip<'a>(stroke: &'a Stroke, saved: &StrokeRendering) -> Option<Strip<'a>> {
    let flags = saved.properties;
    let style = &saved.style;
    if !flags.compressed
        || !flags.stylus_channels
        || !flags.millisecond_timestamps
        || !flags.binary_added
        || flags.fixed_width
        || flags.fixed_opacity
        || flags.replay_only
        || flags.eraser
        || flags.generated
        || flags.rainbow_effect
        || flags.top_layer_pen
        || flags.alpha_lock
        || flags.straighten
        || flags.reveal_mode
        || stroke.color.is_some()
        || style.line_type_raw.unwrap_or_default() != 0
        || style.stroke_type_raw.unwrap_or_default() != 0
    {
        return None;
    }
    // The solid strip on the second sheet retains the pattern index and scale.
    // Only color type 2 selects this motif. Do not guess at tints or extensions.
    let supported = StrokeStyle {
        pen_name_id: style.pen_name_id,
        advanced_pen_setting_id: style.advanced_pen_setting_id,
        pen_size: Some(stroke.pen_width),
        fixed_width: Some(stroke.pen_width),
        particle_density: Some(1),
        initial_tolerance: style.initial_tolerance,
        line_type_raw: style.line_type_raw,
        stroke_type_raw: style.stroke_type_raw,
        pattern_index: Some(1),
        pattern_scale: Some(4.),
        color_type_raw: Some(2),
        ..Default::default()
    };
    if *style != supported {
        return None;
    }
    Strip::new(stroke, style.initial_tolerance.unwrap_or_default())
}

pub(super) struct Pattern {
    bounds: BoundingBox,
    origin: Point,
    shadow_offset: [f64; 2],
    pitch: f64,
    columns: Range<i32>,
    rows: Range<i32>,
}

pub(super) fn prepare(strip: &Strip<'_>, page_width: u32) -> Option<Pattern> {
    let origin = strip.origin();
    let bounds = strip.bounds;
    if page_width == 0
        || ![bounds.x_min, bounds.x_max, bounds.y_min, bounds.y_max]
            .iter()
            .all(|v| v.abs() <= 1e6)
    {
        return None;
    }
    let pitch = PATTERN_SIDE as f64 / 8.;
    let axis = |start: f64, end: f64, origin: f64| {
        // Allow for staggered rows and rounded tips across the clip edge.
        let first = ((start - origin) / pitch).floor() as i32 - 1;
        let last = ((end - origin) / pitch).ceil() as i32 + 1;
        first..last
    };
    let columns = axis(bounds.x_min, bounds.x_max, origin.x);
    let rows = axis(bounds.y_min, bounds.y_max, origin.y);
    if columns.len().checked_mul(rows.len())? > MAX_CROSSES {
        return None;
    }
    Some(Pattern {
        bounds,
        origin,
        shadow_offset: strip.shadow_offset,
        pitch,
        columns,
        rows,
    })
}

impl Pattern {
    pub(super) fn work(&self) -> usize {
        self.columns.len() * self.rows.len()
    }

    pub(super) fn render(&self, svg: &mut Scene, clip_path: Path) {
        let clip = svg.definition();
        svg.push(Definitions::new().add(ClipPath::new(&clip).add(clip_path)));
        let bounds = self.bounds;
        let field = || {
            Rectangle::new()
                .x(bounds.x_min)
                .y(bounds.y_min)
                .width(bounds.x_max - bounds.x_min)
                .height(bounds.y_max - bounds.y_min)
        };
        let [dx, dy] = self.shadow_offset;
        svg.push(
            field()
                .transformed(Transform::translate_unrounded(dx, dy))
                .clipped(&clip)
                .fill(Paint::from_hex("#000000"))
                .fill_opacity(0.2),
        );
        svg.scope(Group::new().clipped(&clip), |svg| {
            svg.push(field().fill(Paint::from_hex(FIELD_COLOR)));
            let arm = self.pitch / 5.;
            let mut crosses = Data::new();
            for row in self.rows.clone() {
                let y = self.origin.y + (f64::from(row) + 0.5) * self.pitch;
                let stagger = if row % 2 == 0 { 0.5 } else { 0. };
                for column in self.columns.clone() {
                    let x = self.origin.x + (f64::from(column) + stagger) * self.pitch;
                    crosses = crosses
                        .move_to((x - arm, y))
                        .line_to((x + arm, y))
                        .move_to((x, y - arm))
                        .line_to((x, y + arm));
                }
            }
            svg.push(
                Path::new()
                    .data(crosses)
                    .fill(Paint::None)
                    .stroke(Paint::from_hex(CROSS_COLOR))
                    .stroke_width(self.pitch * (1.7 / 15.))
                    .line_cap(LineCap::Round),
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ink::test_strokes::saved_pen;

    #[test]
    fn terminal_nib_crops_the_field_without_shifting_the_pattern() {
        let mut stroke = saved_pen(0);
        stroke.pen_width = 54.;
        let origin = stroke.points[0];
        let lift = Point { x: 1070., y: 1890. };
        let near = Point { x: 11., y: 20. };
        for (points, tolerance) in [
            (vec![origin, lift], 0.),
            (vec![origin, near, lift], 2.),
            (vec![origin, near, lift], 0.),
        ] {
            stroke.points = points;
            let strip = Strip::new(&stroke, tolerance).unwrap();
            let pattern = prepare(&strip, 1080).unwrap();
            assert_eq!(pattern.origin, origin);
            assert_eq!(pattern.bounds.x_min, lift.x - 6.75);
            assert_eq!(pattern.bounds.y_min, lift.y - 27.);
            assert_eq!(pattern.columns, 30..33);
            assert_eq!(pattern.rows, 53..58);
            assert_eq!(strip.path(false, 1).unwrap().1, 1);
        }
    }

    #[test]
    fn pattern_spacing_uses_the_display_profile_across_different_page_widths() {
        let mut stroke = saved_pen(0);
        stroke.pen_width = 54.;
        let strip = Strip::new(&stroke, 2.).unwrap();
        for width in [1, 31, 320, 1080, 1920, 65_537] {
            let pattern = prepare(&strip, width).unwrap();
            assert_eq!(pattern.pitch, 33.75);
        }
    }
}
