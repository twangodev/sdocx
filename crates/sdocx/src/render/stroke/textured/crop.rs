//! Convert packed stamp extents to a half-open crop in page pixels.

use super::Stamps;

const MAX_TILE_SIDE: u32 = 8192;

#[derive(Clone, Copy)]
pub(super) struct PixelBounds {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl PixelBounds {
    pub(super) fn ellipse(x: f32, y: f32, radius_x: f32, radius_y: f32) -> Self {
        Self::from_rect([x - radius_x, y - radius_y, x + radius_x, y + radius_y])
    }

    pub(super) fn from_rect([left, top, right, bottom]: [f32; 4]) -> Self {
        Self {
            left: left.floor() as i32,
            top: top.floor() as i32,
            right: right.ceil() as i32,
            bottom: bottom.ceil() as i32,
        }
    }

    pub(super) fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// Brush Pen derivatives use neighboring 2×2 pixel groups. Align all
    /// four edges outwards, including crops above or left of the page.
    pub(super) fn align_to_pixel_pairs(self) -> Option<Self> {
        Some(Self {
            left: self.left & !1,
            top: self.top & !1,
            right: self.right.checked_add(1)? & !1,
            bottom: self.bottom.checked_add(1)? & !1,
        })
    }

    pub(super) fn origin(self) -> [f32; 2] {
        [self.left as f32, self.top as f32]
    }

    pub(super) fn edges(self) -> [i32; 4] {
        [self.left, self.top, self.right, self.bottom]
    }

    pub(super) fn dimensions(self) -> Option<[u32; 2]> {
        let side = |start: i32, end: i32| {
            let length = u32::try_from(end.checked_sub(start)?).ok()?;
            (1..=MAX_TILE_SIDE).contains(&length).then_some(length)
        };
        Some([side(self.left, self.right)?, side(self.top, self.bottom)?])
    }
}

#[cfg(feature = "pdf")]
impl PixelBounds {
    pub(super) fn standard_batch(
        objects: &[crate::PageObject],
        pass: crate::model::composition::RenderPass,
    ) -> Option<Self> {
        use crate::model::composition::RenderPass;
        use crate::{PageElement, PageObjectContent};

        let mut frame: Option<Self> = None;
        for object in objects {
            if object.render_pass() != Some(pass) {
                continue;
            }
            if pass == RenderPass::Base && object.standard_batch_boundary().is_some() {
                break;
            }
            let rect = match &object.content {
                PageObjectContent::Stroke(stroke) => {
                    let saved = stroke.rendering.as_ref()?;
                    let rotation = saved.metadata.as_ref().and_then(|m| m.rotation_degrees);
                    crate::decode::stroke_drawn_rect(
                        stroke.bbox,
                        rotation,
                        Some(saved.pen_name.as_deref()?),
                        saved.style.pen_size?,
                    )?
                }
                PageObjectContent::Element(element) => {
                    let metadata = match element {
                        PageElement::Shape(shape) if shape.drawn_bbox == shape.metadata.bbox => {
                            &shape.metadata
                        }
                        PageElement::Line(line) => &line.metadata,
                        _ => return None,
                    };
                    let b = metadata.bbox;
                    if metadata.rotation_degrees.unwrap_or(0.) != 0. || !b.is_finite_nonempty() {
                        return None;
                    }
                    [b.x_min, b.y_min, b.x_max, b.y_max].map(|x| x as f32)
                }
                _ => return None,
            };
            let bounds = Self::from_rect(rect);
            frame = Some(frame.map_or(bounds, |prev| prev.union(bounds)));
        }
        frame
    }

    pub(super) fn offset(self, crop: Self) -> Option<[usize; 2]> {
        (self.union(crop).edges() == self.edges()).then(|| {
            [
                (crop.left - self.left) as usize,
                (crop.top - self.top) as usize,
            ]
        })
    }
}

impl Stamps<'_> {
    pub(super) fn crop(self) -> Option<PixelBounds> {
        match self {
            Self::Pencil(records) => records
                .iter()
                .map(|&[x, y, radius_x, radius_y, ..]| {
                    PixelBounds::ellipse(x, y, radius_x, radius_y)
                })
                .reduce(PixelBounds::union),
            Self::Brush(records) => records
                .iter()
                .map(|&[x, y, radius, ..]| PixelBounds::ellipse(x, y, radius, radius))
                .reduce(PixelBounds::union)?
                .align_to_pixel_pairs(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elliptical_and_round_stamps_keep_their_distinct_extents() {
        let mut pencil = [0.; 14];
        pencil[..4].copy_from_slice(&[-1.25, 4.5, 1.5, 3.0]);
        let crop = Stamps::Pencil(&[pencil]).crop().unwrap();
        assert_eq!(crop.edges(), [-3, 1, 1, 8]);
        assert_eq!(crop.dimensions(), Some([4, 7]));

        let mut brush = [0.; 11];
        brush[..3].copy_from_slice(&[-1.25, 4.5, 1.5]);
        let crop = Stamps::Brush(&[brush]).crop().unwrap();
        assert_eq!(crop.edges(), [-4, 2, 2, 6]);
        assert_eq!(crop.dimensions(), Some([6, 4]));
    }

    #[test]
    fn empty_and_oversized_crops_are_rejected_before_painting() {
        assert!(Stamps::Pencil(&[]).crop().is_none());
        let too_wide = PixelBounds::ellipse(0., 0., MAX_TILE_SIDE as f32, 1.);
        assert!(too_wide.dimensions().is_none());
        let extreme = PixelBounds::ellipse(0., 0., f32::MAX, 1.);
        assert!(extreme.dimensions().is_none());
        assert!(extreme.align_to_pixel_pairs().is_none());
    }
}
