use super::{Coverage, PixelBounds, WorkBudget};
use crate::decode::shape::{NativePathCommand as Command, visit_path};
use crate::{BoundingBox, Color, PageElement, ShapePaint, ShapeStyle};
use tiny_skia::{FillRule, Mask, Path, PathBuilder, Stroke, Transform};

const MAX_OUTLINE_COMMANDS: usize = 256;

pub(super) fn coverage(
    element: &PageElement,
    frame: PixelBounds,
    budget: &mut WorkBudget<'_>,
) -> Option<(Color, Coverage)> {
    let outline = SavedOutline::from_element(element)?;
    let color = solid_color(outline.style)?;
    let [left, top, right, bottom] = outline.bounds.f32_edges();
    let extent = [(right - left).ceil(), (bottom - top).ceil()];
    let [x, y] = [left.round(), top.round()];
    let crop = PixelBounds::from_rect([x, y, x + extent[0], y + extent[1]]);
    frame.offset(crop)?;
    let [width, height] = crop.dimensions()?;
    let area = width as usize * height as usize;
    budget.try_charge(outline.path.len())?;
    let path = outline.stroke()?;
    budget.try_charge(2 * area)?;
    let mut mask = Mask::new(width, height)?;
    mask.fill_path(
        &path,
        FillRule::Winding,
        true,
        Transform::from_translate(-left, -top),
    );
    let pixels = place_mask(&mask, [x - left, y - top]);
    Some((color, Coverage { crop, pixels }))
}

fn solid_color(style: &ShapeStyle) -> Option<Color> {
    let ShapePaint::Solid(argb) = style.paint else {
        return None;
    };
    (argb >> 24 == 255
        && style.width.is_finite()
        && style.width > 0.
        && style.compound == 0
        && style.dash == 0
        && style.cap == 0
        && style.join == 0
        && style.begin_arrow == [0; 2]
        && style.end_arrow == [0; 2])
        .then(|| crate::theme::argb_rgb(argb))
}

struct SavedOutline<'a> {
    bounds: BoundingBox,
    path: &'a [u8],
    style: &'a ShapeStyle,
    geometry: Geometry,
}

enum Geometry {
    Polygon,
    StraightLine,
}

impl<'a> SavedOutline<'a> {
    fn from_element(element: &'a PageElement) -> Option<Self> {
        let (metadata, path, style, geometry) = match element {
            PageElement::Shape(shape)
                if matches!(shape.fill, ShapePaint::None)
                    && shape.drawn_bbox == shape.metadata.bbox
                    && shape.geometry_bbox.is_finite_nonempty()
                    && shape.rotation_degrees == 0.
                    && !shape.horizontal_flip
                    && !shape.vertical_flip
                    && shape.pen_name_id.is_none()
                    && shape.pen_settings_id.is_none()
                    && shape.pen_data_field_3_raw.is_none()
                    && shape.text.as_ref().is_none_or(|t| {
                        t.text.is_empty() && t.object_spans.is_empty() && !t.has_supported_bullet(0)
                    }) =>
            {
                (
                    &shape.metadata,
                    &shape.path_data,
                    &shape.style,
                    Geometry::Polygon,
                )
            }
            PageElement::Line(line)
                if line.line_type == 0
                    && line.begin.iter().chain(&line.end).all(|p| p.is_finite())
                    && line.pen_name_id.is_none()
                    && line.pen_settings_id.is_none()
                    && line.legacy_pen_source.is_none() =>
            {
                (
                    &line.metadata,
                    &line.path_data,
                    &line.style,
                    Geometry::StraightLine,
                )
            }
            _ => return None,
        };
        let bounds = metadata.bbox;
        if metadata.rotation_degrees.unwrap_or(0.) != 0.
            || !bounds.is_finite_nonempty()
            || !bounds.f32_edges().iter().all(|edge| edge.abs() <= 1e6)
        {
            return None;
        }
        Some(Self {
            bounds,
            path,
            style,
            geometry,
        })
    }

    fn stroke(&self) -> Option<Path> {
        let count = u32::from_le_bytes(self.path.get(..4)?.try_into().ok()?) as usize;
        if count > MAX_OUTLINE_COMMANDS {
            return None;
        }
        let mut commands = Vec::with_capacity(count);
        let (consumed, basic) = visit_path(self.path, |c| commands.push(c)).ok()?;
        if !basic || consumed != self.path.len() {
            return None;
        }
        let mut builder = PathBuilder::new();
        match (&self.geometry, commands.as_slice()) {
            (Geometry::Polygon, [Command::Move(start), sides @ .., Command::Close])
                if sides.len() >= 2 =>
            {
                builder.move_to(start[0] as f32, start[1] as f32);
                for side in sides {
                    let Command::Line([x, y]) = *side else {
                        return None;
                    };
                    builder.line_to(x as f32, y as f32);
                }
                builder.close();
            }
            (Geometry::StraightLine, [Command::Move(start), Command::Line(end)]) => {
                builder.move_to(start[0] as f32, start[1] as f32);
                builder.line_to(end[0] as f32, end[1] as f32);
            }
            _ => return None,
        }
        let path = builder.finish()?;
        let [left, top, right, bottom] = self.bounds.f32_edges();
        let inside = |rect: tiny_skia::Rect| {
            rect.left() >= left - 0.5
                && rect.top() >= top - 0.5
                && rect.right() <= right + 0.5
                && rect.bottom() <= bottom + 0.5
        };
        if !inside(path.bounds()) {
            return None;
        }
        let stroke = Stroke {
            width: self.style.width,
            ..Stroke::default()
        };
        let outline = path.stroke(&stroke, 1.)?;
        inside(outline.compute_tight_bounds()?).then_some(outline)
    }
}

struct SubpixelShift {
    direction: i32,
    weight: u32,
}

impl SubpixelShift {
    fn new(distance: f32) -> Self {
        Self {
            direction: if distance < 0. { -1 } else { 1 },
            weight: (distance.abs() * 256.).round_ties_even() as u32,
        }
    }

    fn neighbor(&self, pixel: usize, size: usize) -> usize {
        (pixel as i32 + self.direction).clamp(0, size as i32 - 1) as usize
    }

    fn blend(&self, center: u32, neighbor: u32) -> u32 {
        center * (256 - self.weight) + neighbor * self.weight
    }
}

fn place_mask(mask: &Mask, offset: [f32; 2]) -> Vec<[u8; 4]> {
    let [horizontal, vertical] = offset.map(SubpixelShift::new);
    let width = mask.width() as usize;
    let height = mask.height() as usize;
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        let next_y = vertical.neighbor(y, height);
        for x in 0..width {
            let next_x = horizontal.neighbor(x, width);
            let row = |y: usize| {
                let data = &mask.data()[y * width..];
                horizontal.blend(u32::from(data[x]), u32::from(data[next_x]))
            };
            let alpha = (vertical.blend(row(y), row(next_y)) + 32768) >> 16;
            pixels.push([0, 0, 0, alpha as u8]);
        }
    }
    pixels
}

#[cfg(test)]
mod tests;
