//! Keep brush and graphite paint in small transparent images at the saved
//! page scale. Preview and replay share the same finished paint. Temporary
//! replay fragments have a separate budget so they cannot displace later ink.

mod crop;
#[cfg(feature = "pdf")]
mod standard_pdf;
#[cfg(feature = "pdf")]
pub(super) use standard_pdf::BitmapBatch;
#[cfg(test)]
mod tests;

use super::{StrokeDispatch, StrokeRequest};
use crate::ink::{
    brushpen,
    host_raster::LayerProjection,
    pencil2::{self, device_raster},
};
use crate::render::RenderTheme;
use crate::render::vector::{Group, Image, ReplayPart, Scene, Styled};
use crate::{Color, PreparedStroke};
use std::cell::Cell;
use std::ops::Range;

const MAX_PAGE_WORK: usize = 16 * 1024 * 1024;
const MAX_STROKE_WORK: usize = 4 * 1024 * 1024;
const MAX_REPLAY_FRAGMENTS: usize = 256;
// Account for PNG headers, base64 and SVG nodes even on very small replay dabs.
const IMAGE_COST: usize = 512;
const BRUSH_SAMPLE_COST: usize = 8;

pub(super) struct Budget {
    paint: Cell<usize>,
    replay: Cell<usize>,
    #[cfg(feature = "pdf")]
    pdf: Cell<usize>,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            paint: Cell::new(MAX_PAGE_WORK),
            replay: Cell::new(MAX_PAGE_WORK),
            #[cfg(feature = "pdf")]
            pdf: Cell::new(MAX_PAGE_WORK),
        }
    }
}

/// Work already spent on sampling or painting stays charged even if a
/// later tile fails and the stroke falls back to a cheaper representation.
pub(super) struct WorkBudget<'a> {
    page: &'a Cell<usize>,
    remaining: usize,
}

impl<'a> WorkBudget<'a> {
    pub(super) fn new(page: &'a Cell<usize>) -> Self {
        Self {
            page,
            remaining: page.get().min(MAX_STROKE_WORK),
        }
    }

    #[cfg(feature = "pdf")]
    pub(super) fn charge_path_length(&mut self, length: f64) -> Option<()> {
        self.try_charge(length.ceil() as usize)
    }

    fn try_charge(&mut self, work: usize) -> Option<()> {
        self.remaining = self.remaining.checked_sub(work)?;
        self.page.set(self.page.get() - work);
        Some(())
    }
}

struct Tile {
    x: f32,
    y: f32,
    width: u32,
    height: u32,
    png: Vec<u8>,
    visible: bool,
    part: Option<ReplayPart>,
}

impl Tile {
    fn image(self) -> Image {
        Image::embedded(&self.png, "image/png")
            .x(self.x)
            .y(self.y)
            .width(self.width)
            .height(self.height)
            .stretched()
            .pixelated()
            .replay_part(self.part)
    }

    fn draw(self, svg: &mut Scene) {
        svg.push(self.image());
    }
}

struct StrokeTiles {
    finished: Tile,
    fragments: Vec<Tile>,
}

impl StrokeTiles {
    fn draw(self, svg: &mut Scene) {
        if let Some(part) = self.finished.part
            && !self.fragments.is_empty()
        {
            svg.scope(Group::new().replay_until(part), |svg| {
                for fragment in self.fragments {
                    fragment.draw(svg);
                }
            });
        }
        self.finished.draw(svg);
    }
}

#[derive(Clone, Copy)]
enum Stamps<'a> {
    Pencil(&'a [[f32; 14]]),
    Brush(&'a [[f32; 11]]),
}

impl Stamps<'_> {
    fn slice(self, range: Range<usize>) -> Self {
        match self {
            Self::Pencil(r) => Self::Pencil(&r[range]),
            Self::Brush(r) => Self::Brush(&r[range]),
        }
    }
}

struct Coverage {
    crop: crop::PixelBounds,
    pixels: Vec<[u8; 4]>,
}

fn coverage(
    stamps: Stamps<'_>,
    origin: [f32; 2],
    color: Color,
    layer: Option<crop::PixelBounds>,
    budget: &mut WorkBudget<'_>,
) -> Option<Coverage> {
    let crop = stamps.crop()?;
    let [x, y] = crop.origin();
    let [width, height] = crop.dimensions()?;
    let projection = match layer {
        Some(frame) => Some(LayerProjection::new(frame.edges(), crop.edges())?),
        None => None,
    };
    let pixels = match stamps {
        Stamps::Pencil(records) => {
            // Both offsets are in bottom-left framebuffer space. The grain
            // repeats every 75 page units from the stroke's first point.
            let context = device_raster::Context {
                frame: [width, height],
                scale: 1.,
                translation: [-x, y],
                grain_offset: [origin[0] - x, height as f32 + y - origin[1]],
                y_up: false,
            };
            let plan =
                device_raster::prepare_page(records, context, budget.remaining, projection).ok()?;
            budget.try_charge(plan.work())?;
            plan.render(None)?
        }
        Stamps::Brush(records) => {
            budget.try_charge(width as usize * height as usize)?;
            for &[_, _, radius, ..] in records {
                // Charge the full stamp rectangle, including the pixel fringe.
                let side = (2. * radius).ceil() as usize;
                let side = side.checked_add(2)?;
                budget.try_charge(side.checked_mul(side)?)?;
            }
            let rgb = [color.r, color.g, color.b].map(|v| f32::from(v) / 255.);
            brushpen::paint::paint_page(records, origin, crop.edges(), rgb, projection)?
        }
    };
    Some(Coverage { crop, pixels })
}

fn tile(
    stamps: Stamps<'_>,
    origin: [f32; 2],
    color: Color,
    part: Option<ReplayPart>,
    budget: &mut WorkBudget<'_>,
) -> Option<Tile> {
    budget.try_charge(IMAGE_COST)?;
    let Coverage { crop, mut pixels } = coverage(stamps, origin, color, None, budget)?;
    let [x, y] = crop.origin();
    let [width, height] = crop.dimensions()?;
    // Reuse only coverage. PNG stores straight color, while the raster uses
    // premultiplied bytes. All stamps in this profile have the same RGB.
    let mut visible = false;
    for pixel in &mut pixels {
        visible |= pixel[3] != 0;
        pixel[..3].copy_from_slice(&[color.r, color.g, color.b]);
    }
    let png = crate::ink_raster::encode_rgba8_png(width, height, pixels.as_flattened()).ok()?;
    Some(Tile {
        x,
        y,
        width,
        height,
        png,
        visible,
        part,
    })
}

struct Texture<'a> {
    stamps: Stamps<'a>,
    sample_ends: &'a [usize],
    origin: [f32; 2],
    color: Color,
}

impl Texture<'_> {
    fn draw(
        &self,
        svg: &mut Scene,
        request: StrokeRequest<'_>,
        paint: &mut WorkBudget<'_>,
    ) -> Option<()> {
        if *self.sample_ends.last()? != 0 {
            let replay = request
                .replay_index
                .map(|_| &request.page.budgets.textures.replay);
            let tiles = self.stage(paint, replay)?;
            if tiles.finished.visible {
                svg.with_replay_stroke(request.replay_index, |svg, _| tiles.draw(svg));
                return Some(());
            }
        }
        svg.empty_replay_stroke(request.replay_index);
        Some(())
    }

    fn stage(
        &self,
        paint: &mut WorkBudget<'_>,
        replay: Option<&Cell<usize>>,
    ) -> Option<StrokeTiles> {
        let mut finished = tile(self.stamps, self.origin, self.color, None, paint)?;
        let mut fragments = Vec::new();
        if finished.visible
            && let Some(page) = replay
        {
            // A trailing gap does not postpone the last visible mark.
            let total = *self.sample_ends.last()?;
            let last = self.sample_ends.partition_point(|&end| end < total);
            finished.part = Some(ReplayPart(last + 1));

            // Discard incomplete sequences. The finished image is still
            // revealed on the last contributing sample.
            let mut budget = WorkBudget::new(page);
            fragments = replay_frames(&self.sample_ends[..last])
                .map(|(part, stamps)| {
                    tile(
                        self.stamps.slice(stamps),
                        self.origin,
                        self.color,
                        Some(part),
                        &mut budget,
                    )
                })
                .collect::<Option<_>>()
                .unwrap_or_default();
        }
        Some(StrokeTiles {
            finished,
            fragments,
        })
    }
}

/// Group long sequences at saved sample boundaries. If a group ends in a
/// gap, reveal its stamps at the last sample that actually added ink.
fn replay_frames(events: &[usize]) -> impl Iterator<Item = (ReplayPart, Range<usize>)> {
    let stride = events.len().div_ceil(MAX_REPLAY_FRAGMENTS).max(1);
    let mut start = 0;
    events
        .chunks(stride)
        .enumerate()
        .filter_map(move |(frame, chunk)| {
            let end = *chunk.last()?;
            if end == start {
                return None;
            }
            let sample = frame * stride + chunk.partition_point(|&n| n < end) + 1;
            let stamps = start..end;
            start = end;
            Some((ReplayPart(sample), stamps))
        })
}

pub(super) enum TexturePlan<'a> {
    Pencil(pencil2::PagePlan<'a>),
    Brush(brushpen::PagePlan<'a>),
}

impl<'a> TexturePlan<'a> {
    fn with_texture(
        self,
        theme: RenderTheme,
        paint: &mut WorkBudget<'_>,
        draw: impl FnOnce(Texture<'_>, &mut WorkBudget<'_>) -> Option<()>,
    ) -> Option<()> {
        match self {
            Self::Pencil(plan) => {
                paint.try_charge(plan.sampling_work)?;
                let mut ink = plan.sample()?;
                let color = theme.foreground_color(ink.color);
                if color != ink.color {
                    let rgb = [color.r, color.g, color.b].map(|v| f32::from(v) / 255.);
                    for record in &mut ink.records {
                        record[11..14].copy_from_slice(&rgb);
                    }
                }
                draw(
                    Texture {
                        stamps: Stamps::Pencil(&ink.records),
                        sample_ends: &ink.sample_ends,
                        origin: ink.origin,
                        color,
                    },
                    paint,
                )
            }
            Self::Brush(plan) => {
                paint.try_charge(plan.stroke.points.len() * BRUSH_SAMPLE_COST)?;
                let limit =
                    (paint.remaining / BRUSH_SAMPLE_COST).min(brushpen::PagePlan::MAX_RECORDS);
                let color = theme.foreground_color(plan.color);
                let first = plan.stroke.points[0];
                let sampled = plan.sample(limit);
                let used = sampled.as_ref().map_or(limit, |ink| ink.records.len());
                paint.try_charge(used * BRUSH_SAMPLE_COST)?;
                let ink = sampled?;
                draw(
                    Texture {
                        stamps: Stamps::Brush(&ink.records),
                        sample_ends: &ink.sample_ends,
                        origin: [first.x as f32, first.y as f32],
                        color,
                    },
                    paint,
                )
            }
        }
    }

    pub(super) fn render(self, svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
        let mut paint = WorkBudget::new(&request.page.budgets.textures.paint);
        if paint.remaining < IMAGE_COST {
            return StrokeDispatch::Fallback;
        }
        let result = self.with_texture(request.page.theme, &mut paint, |texture, paint| {
            texture.draw(svg, request, paint)
        });
        if result.is_some() {
            StrokeDispatch::Handled
        } else {
            StrokeDispatch::Fallback
        }
    }

    pub(super) fn replay(&self, theme: RenderTheme) -> PreparedStroke<'a> {
        let (stroke, color, bounds) = match self {
            Self::Pencil(plan) => (plan.stroke, plan.color(), plan.bounds),
            Self::Brush(plan) => (plan.stroke, plan.color, plan.bounds),
        };
        PreparedStroke::saved_polyline(stroke, theme.foreground(Some(color)), bounds)
    }
}
