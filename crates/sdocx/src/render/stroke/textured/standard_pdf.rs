mod marker;
mod oblique;
mod outline;
mod tape;

use super::super::{StrokeRenderer, StrokeRequest, fountain, handwriting::HandwritingPlan, pen};
use super::{Coverage, MAX_STROKE_WORK, Tile, WorkBudget, coverage, crop::PixelBounds};
use crate::ink::{
    host_raster::{AxisRect, LayerProjection},
    host_rgba8, saved_pen_name,
};
use crate::model::composition::RenderPass;
use crate::render::vector::Scene;
use crate::{Color, PageElement, PageObject};

pub(in crate::render::stroke) struct BitmapBatch {
    pass: RenderPass,
    frame: PixelBounds,
    width: u32,
    height: u32,
    pixels: Vec<[u8; 4]>,
}

impl BitmapBatch {
    pub(in crate::render::stroke) fn new(objects: &[PageObject], pass: RenderPass) -> Option<Self> {
        let frame = PixelBounds::standard_batch(objects, pass)?;
        let [width, height] = frame.dimensions()?;
        let layer = Self {
            pass,
            frame,
            width,
            height,
            pixels: Vec::new(),
        };
        (layer.pixel_count() <= MAX_STROKE_WORK).then_some(layer)
    }

    fn pixel_count(&self) -> usize {
        self.width as usize * self.height as usize
    }

    fn allocation_cost(&self) -> usize {
        self.pixel_count() + super::IMAGE_COST
    }

    fn paint_budget<'a>(&self, page: &'a std::cell::Cell<usize>) -> Option<WorkBudget<'a>> {
        let mut budget = WorkBudget::new(page);
        if self.pixels.is_empty() {
            let after_allocation = page.get().checked_sub(self.allocation_cost())?;
            budget.remaining = budget.remaining.min(after_allocation);
        }
        Some(budget)
    }

    pub(in crate::render::stroke) fn add(&mut self, request: StrokeRequest<'_>) -> Option<()> {
        let page = &request.page.budgets.textures.pdf;
        let mut budget = self.paint_budget(page)?;
        let name = saved_pen_name(request.stroke)?;
        match (self.pass, name) {
            (RenderPass::Base, "Pencil2" | "BrushPen") => {
                let HandwritingPlan::Textured(plan) =
                    HandwritingPlan::prepare(request.stroke, request.page.theme)?
                else {
                    return None;
                };
                plan.with_texture(request.page.theme, &mut budget, |texture, budget| {
                    if *texture.sample_ends.last()? == 0 {
                        return Some(());
                    }
                    let ink = coverage(
                        texture.stamps,
                        texture.origin,
                        texture.color,
                        Some(self.frame),
                        budget,
                    )?;
                    self.composite_pixels(ink, page, |p| p)
                })
            }
            (RenderPass::Base, "InkPen2" | "FountainPen") => {
                budget.try_charge(request.stroke.points.len().checked_mul(8)?)?;
                let (color, records) = if name == "InkPen2" {
                    pen::standard_stamps(request, &mut budget)?
                } else {
                    fountain::standard_stamps(request, &mut budget)?
                };
                let mask = radial_coverage(&records, self.frame, &mut budget)?;
                self.composite(mask, color, page)
            }
            (RenderPass::Base, "ObliquePen") => {
                let (color, mask) = oblique::coverage(request, self.frame, &mut budget)?;
                self.composite(mask, color, page)
            }
            (RenderPass::Top, "Marker3" | "Marker4" | "StraightHighlighter") => {
                let (color, mask) = marker::coverage(request, self.frame, &mut budget)?;
                self.composite(mask, color, page)
            }
            (RenderPass::Masking, "TapePen") => {
                let ink = tape::paint(request, self.frame, &mut budget)?;
                self.composite_pixels(ink, page, |p| p)
            }
            _ => None,
        }
    }

    pub(in crate::render::stroke) fn add_outline(
        &mut self,
        element: &PageElement,
        renderer: &StrokeRenderer<'_>,
    ) -> Option<()> {
        if self.pass != RenderPass::Base {
            return None;
        }
        let page = &renderer.budgets.textures.pdf;
        let mut budget = self.paint_budget(page)?;
        let (color, mask) = outline::coverage(element, self.frame, &mut budget)?;
        self.composite(mask, renderer.theme.foreground_color(color), page)
    }

    fn composite(
        &mut self,
        mask: Coverage,
        color: Color,
        page: &std::cell::Cell<usize>,
    ) -> Option<()> {
        self.composite_pixels(mask, page, |src| {
            host_rgba8::premultiply([color.r, color.g, color.b, src[3]])
        })
    }

    fn composite_pixels(
        &mut self,
        mask: Coverage,
        page: &std::cell::Cell<usize>,
        source: impl Fn([u8; 4]) -> [u8; 4],
    ) -> Option<()> {
        let [left, top] = self.frame.offset(mask.crop)?;
        let [width, _] = mask.crop.dimensions()?;
        if self.pixels.is_empty() {
            let area = self.pixel_count();
            let remaining = page.get().checked_sub(self.allocation_cost())?;
            self.pixels.try_reserve_exact(area).ok()?;
            self.pixels.resize(area, [0; 4]);
            page.set(remaining);
        }
        for (y, row) in mask.pixels.chunks_exact(width as usize).enumerate() {
            let start = (top + y) * self.width as usize + left;
            for (dst, src) in self.pixels[start..start + row.len()].iter_mut().zip(row) {
                *dst = host_rgba8::over(*dst, source(*src));
            }
        }
        Some(())
    }

    pub(in crate::render::stroke) fn flush(&mut self, svg: &mut Scene) {
        let mut pixels = std::mem::take(&mut self.pixels);
        if pixels.iter().all(|p| p[3] == 0) {
            return;
        }
        for p in &mut pixels {
            *p = pdf_color(*p);
        }
        let png = match crate::ink_raster::encode_rgba8_png(
            self.width,
            self.height,
            pixels.as_flattened(),
        ) {
            Ok(bytes) => bytes,
            Err(error) => {
                svg.reject_native_paint(format!("failed to encode PDF ink layer: {error}"));
                return;
            }
        };
        let id = svg.native_ink().register_bitmap();
        let [x, y] = self.frame.origin();
        let tile = Tile {
            x,
            y,
            width: self.width,
            height: self.height,
            png,
            visible: true,
            part: None,
        };
        svg.push(tile.image().id(&id));
    }
}

fn pdf_color([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    if a == 0 {
        return [0; 4];
    }
    let straight = |v: u8| (u16::from(v.min(a)) * 255 / u16::from(a)) as u8;
    [straight(r), straight(g), straight(b), a]
}

fn radial_coverage(
    records: &[[f32; 6]],
    layer: PixelBounds,
    budget: &mut WorkBudget<'_>,
) -> Option<Coverage> {
    let crop = records
        .iter()
        .map(|&[x, y, rx, ry, ..]| PixelBounds::ellipse(x, y, rx, ry))
        .reduce(PixelBounds::union)?;
    let projection = LayerProjection::new(layer.edges(), crop.edges())?;
    let frame @ [width, height] = crop.dimensions()?;
    let area = width as usize * height as usize;
    budget.try_charge(area)?;
    let mut pixels = vec![[0; 4]; area];
    for &[x, y, rx, ry, inner, alpha] in records {
        let xs = [x - rx, x + rx].map(|p| projection.project(0, p));
        let ys = [y - ry, y + ry].map(|p| projection.project(1, p));
        let stamp = AxisRect::new(xs, ys, frame, [[0., 0., 1., 1.], [1., 0., 1., 0.]], false)?;
        let [x0, y0, x1, y1] = stamp.bounds();
        budget.try_charge(8 + (x1 - x0) * (y1 - y0))?;
        for py in y0..y1 {
            for px in x0..x1 {
                let Some([s, t]) = stamp.sample(px, py) else {
                    continue;
                };
                let dx = s - 0.5;
                let dy = t - 0.5;
                let distance = (dx * dx + dy * dy).sqrt();
                let opacity = if distance > inner {
                    alpha * (1. - (distance - inner) / (0.5 - inner))
                } else {
                    alpha
                };
                let dst = &mut pixels[py * width as usize + px][3];
                *dst = (*dst).max(host_rgba8::quantize(opacity));
            }
        }
    }
    Some(Coverage { crop, pixels })
}

#[cfg(test)]
mod tests;
