//! Approximation of the saved TapePen V1 cross pattern on the handwriting
//! worksheet. The opaque field and its marks share the stroke's replay clip.

use super::TAPE_PEN;
use crate::render::vector::{
    ClipPath, Data, Definitions, Group, LineCap, Paint, Path, Rectangle, Scene, Styled,
};
use crate::{BoundingBox, Point, Stroke, StrokeStyle};
use std::ops::Range;

const MAX_CROSSES: usize = 2048;

pub(super) fn matches(stroke: &Stroke) -> bool {
    let Some(saved) = &stroke.rendering else {
        return false;
    };
    let flags = saved.properties;
    let style = &saved.style;
    if saved.pen_name.as_deref() != Some(TAPE_PEN)
        || saved.advanced_settings.as_deref() != Some("1;")
        || saved.tool_type_raw != 2
        || saved
            .metadata
            .as_ref()
            .is_none_or(|m| m.rotation_degrees.unwrap_or_default() != 0.)
        || !flags.compressed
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
        || !(1.0..=800.0).contains(&stroke.pen_width)
        || !style
            .initial_tolerance
            .is_some_and(|v| v.is_finite() && v >= 0.)
        || style.line_type_raw.unwrap_or_default() != 0
        || style.stroke_type_raw.unwrap_or_default() != 0
    {
        return false;
    }
    // The solid strip on the second sheet retains the pattern index and scale.
    // Only color type 2 selects this motif. Do not guess at tints or extensions.
    *style
        == StrokeStyle {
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
        }
}

pub(super) struct Pattern {
    bounds: BoundingBox,
    origin: Point,
    pitch: f64,
    columns: Range<i32>,
    rows: Range<i32>,
}

pub(super) fn prepare(stroke: &Stroke, page_width: u32, bounds: BoundingBox) -> Option<Pattern> {
    let origin = *stroke.points.first()?;
    if !matches(stroke)
        || !(32..=65_536).contains(&page_width)
        || ![
            bounds.x_min,
            bounds.x_max,
            bounds.y_min,
            bounds.y_max,
            origin.x,
            origin.y,
        ]
        .iter()
        .all(|v| v.abs() <= 1e6)
        || bounds.x_min >= bounds.x_max
        || bounds.y_min >= bounds.y_max
    {
        return None;
    }
    // The 1080-unit sheet has a 33.75-unit pitch on all three strips.
    // Treating the eight-column tile at scale 4 as a quarter of the page
    // width on other sheets is an extrapolation.
    let pitch = f64::from(page_width) / 32.;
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
        svg.scope(Group::new().clipped(&clip), |svg| {
            let bounds = self.bounds;
            svg.push(
                Rectangle::new()
                    .x(bounds.x_min)
                    .y(bounds.y_min)
                    .width(bounds.x_max - bounds.x_min)
                    .height(bounds.y_max - bounds.y_min)
                    .fill(Paint::from_hex("#c8e9f1")),
            );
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
                    .stroke(Paint::from_hex("#3f5480"))
                    .stroke_width(self.pitch * (1.7 / 15.))
                    .line_cap(LineCap::Round),
            );
        });
    }
}
