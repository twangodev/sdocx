mod ellipse;

use super::{Coverage, PixelBounds, WorkBudget};
use crate::decode::shape::{NativePathCommand as Command, visit_path};
use crate::{BoundingBox, Color, NativeLine, NativeShape, PageElement, ShapePaint, ShapeStyle};
use tiny_skia::{FillRule, Mask, Path, PathBuilder, Stroke, Transform};

const MAX_OUTLINE_COMMANDS: usize = 256;

pub(super) fn coverage(
    element: &PageElement,
    frame: PixelBounds,
    budget: &mut WorkBudget<'_>,
) -> Option<(Color, Coverage)> {
    let outline = SavedOutline::from_element(element)?;
    let bounds @ [left, top, right, bottom] = outline.bounds.f32_edges();
    frame.offset(PixelBounds::from_rect(bounds))?;

    let [width, height] =
        PixelBounds::from_rect([0., 0., right - left, bottom - top]).dimensions()?;
    let [x, y] = [left, top].map(|v| (v - 0.5).ceil());
    let [_, _, frame_right, frame_bottom] = frame.edges();
    let crop = PixelBounds::from_rect([
        x,
        y,
        (x + width as f32).min(frame_right as f32),
        (y + height as f32).min(frame_bottom as f32),
    ]);
    let visible = crop.dimensions()?;
    let path = outline.stroke()?;
    const SUBROWS_PER_PIXEL: usize = 4;
    let edge_work = path
        .verbs()
        .len()
        .checked_mul(SUBROWS_PER_PIXEL * height as usize)?;
    let pixel_work = 2 * width as usize * height as usize;
    budget.try_charge(edge_work.checked_add(pixel_work)?)?;
    let mut mask = Mask::new(width, height)?;
    mask.fill_path(
        &path,
        FillRule::Winding,
        true,
        Transform::from_translate(-left, -top),
    );
    let pixels = place_mask(&mask, visible, [x - left, y - top]);
    pixels
        .iter()
        .any(|p| p[3] != 0)
        .then_some((outline.color, Coverage { crop, pixels }))
}

fn plain_outline_color(style: &ShapeStyle) -> Option<Color> {
    let ShapePaint::Solid(argb) = style.paint else {
        return None;
    };
    (argb >> 24 == 255
        && style.compound == 0
        && style.dash == 0
        && style.cap == 0
        && style.join == 0
        && style.begin_arrow == [0; 2]
        && style.end_arrow == [0; 2])
        .then(|| crate::theme::argb_rgb(argb))
}

fn is_unfilled_outline(shape: &NativeShape) -> bool {
    matches!(shape.fill, ShapePaint::None)
        && shape.drawn_bbox == shape.metadata.bbox
        && shape.geometry_bbox.is_nonempty_in_f64_and_finite_in_f32()
        && shape.rotation_degrees == 0.
        && !shape.horizontal_flip
        && !shape.vertical_flip
        && shape.pen_name_id.is_none()
        && shape.pen_settings_id.is_none()
        && shape.pen_data_field_3_raw.is_none()
        && shape.text.as_ref().is_none_or(|t| {
            t.text.is_empty() && t.object_spans.is_empty() && !t.has_supported_bullet(0)
        })
}

fn is_straight_line(line: &NativeLine) -> bool {
    line.line_type == 0
        && line.routing == 0
        && line.raw_setting == 0
        && line.begin.iter().chain(&line.end).all(|p| p.is_finite())
        && line.pen_name_id.is_none()
        && line.pen_settings_id.is_none()
        && line.legacy_pen_source.is_none()
}

fn read_commands(path: &[u8]) -> Option<Vec<Command>> {
    let count = u32::from_le_bytes(path.get(..4)?.try_into().ok()?) as usize;
    if count > MAX_OUTLINE_COMMANDS {
        return None;
    }
    let mut commands = Vec::with_capacity(count);
    let (bytes, basic) = visit_path(path, |c| commands.push(c)).ok()?;
    (basic && bytes == path.len()).then_some(commands)
}

struct SavedOutline {
    bounds: BoundingBox,
    color: Color,
    width: f32,
    geometry: Geometry,
    commands: Vec<Command>,
}

enum Geometry {
    Polygon,
    Ellipse,
    StraightLine,
}

impl SavedOutline {
    fn from_element(element: &PageElement) -> Option<Self> {
        let (metadata, path, style, geometry) = match element {
            PageElement::Shape(shape) if is_unfilled_outline(shape) => (
                &shape.metadata,
                &shape.path_data,
                &shape.style,
                if shape.shape_type == 1 {
                    Geometry::Ellipse
                } else {
                    Geometry::Polygon
                },
            ),
            PageElement::Line(line) if is_straight_line(line) => (
                &line.metadata,
                &line.path_data,
                &line.style,
                Geometry::StraightLine,
            ),
            _ => return None,
        };
        let bounds = metadata.bbox;
        let [left, top, right, bottom] = bounds.f32_edges();
        if metadata.rotation_degrees.unwrap_or(0.) != 0.
            || !bounds.is_finite_nonempty()
            || !bounds.f32_edges().iter().all(|edge| edge.abs() <= 1e6)
            || !(style.width > 1. && style.width <= 2. * (right - left).max(bottom - top))
        {
            return None;
        }
        Some(Self {
            bounds,
            color: plain_outline_color(style)?,
            width: style.width,
            geometry,
            commands: read_commands(path)?,
        })
    }

    fn stroke(&self) -> Option<Path> {
        let centerline = self.geometry.centerline(&self.commands)?;
        if !self.contains(centerline.bounds()) {
            return None;
        }
        let outline = match self.geometry {
            Geometry::Ellipse => ellipse::stroke(&centerline, self.width)?,
            Geometry::StraightLine | Geometry::Polygon => {
                let stroke = Stroke {
                    width: self.width,
                    ..Stroke::default()
                };
                centerline.stroke(&stroke, 1.)?
            }
        };
        self.contains(outline.compute_tight_bounds()?)
            .then_some(outline)
    }

    fn contains(&self, rect: tiny_skia::Rect) -> bool {
        const SUBPIXEL: f32 = 1. / 64.;
        let [left, top, right, bottom] = self.bounds.f32_edges();
        rect.left() >= left - SUBPIXEL
            && rect.top() >= top - SUBPIXEL
            && rect.right() <= right + SUBPIXEL
            && rect.bottom() <= bottom + SUBPIXEL
    }
}

impl Geometry {
    fn centerline(&self, commands: &[Command]) -> Option<Path> {
        let [Command::Move([x, y]), rest @ ..] = commands else {
            return None;
        };
        let sides = match (self, rest) {
            (Self::Polygon, [sides @ .., Command::Close]) if sides.len() >= 2 => sides,
            (Self::Ellipse, [sides @ .., Command::Close]) if sides.len() >= 4 => sides,
            (Self::StraightLine, [Command::Line(_)]) => rest,
            _ => return None,
        };
        let mut builder = PathBuilder::new();
        builder.move_to(*x as f32, *y as f32);
        for side in sides {
            match (self, *side) {
                (Self::Ellipse, Command::Quadratic([[cx, cy], [x, y]])) => {
                    builder.quad_to(cx as f32, cy as f32, x as f32, y as f32);
                }
                (Self::Polygon | Self::StraightLine, Command::Line([x, y])) => {
                    builder.line_to(x as f32, y as f32);
                }
                _ => return None,
            }
        }
        if !matches!(self, Self::StraightLine) {
            builder.close();
        }
        builder.finish()
    }
}

struct SubpixelShift {
    direction: i32,
    weight: u32,
}

impl SubpixelShift {
    const SCALE: u32 = 256;
    const AREA: u32 = Self::SCALE * Self::SCALE;

    fn new(distance: f32) -> Self {
        Self {
            direction: if distance < 0. { -1 } else { 1 },
            weight: (distance.abs() * Self::SCALE as f32).round_ties_even() as u32,
        }
    }

    fn neighbor(&self, pixel: usize, size: usize) -> usize {
        (pixel as i32 + self.direction).clamp(0, size as i32 - 1) as usize
    }

    fn weighted_sum(&self, center: u32, neighbor: u32) -> u32 {
        center * (Self::SCALE - self.weight) + neighbor * self.weight
    }
}

fn place_mask(mask: &Mask, visible: [u32; 2], offset: [f32; 2]) -> Vec<[u8; 4]> {
    let [horizontal, vertical] = offset.map(SubpixelShift::new);
    let width = mask.width() as usize;
    let height = mask.height() as usize;
    let [columns, rows] = visible.map(|n| n as usize);
    let mut pixels = Vec::with_capacity(columns * rows);
    for y in 0..rows {
        let next_y = vertical.neighbor(y, height);
        for x in 0..columns {
            let next_x = horizontal.neighbor(x, width);
            let row = |y: usize| {
                let data = &mask.data()[y * width..];
                horizontal.weighted_sum(u32::from(data[x]), u32::from(data[next_x]))
            };
            let sum = vertical.weighted_sum(row(y), row(next_y));
            let alpha = (sum + SubpixelShift::AREA / 2) / SubpixelShift::AREA;
            pixels.push([0, 0, 0, alpha as u8]);
        }
    }
    pixels
}

#[cfg(test)]
mod tests;
