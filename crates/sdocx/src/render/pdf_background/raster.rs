use std::{borrow::Cow, collections::VecDeque};

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

use super::{Image, RenderOptions};
use crate::{BoundingBox, DocumentMetadata, Page, PdfPaperRecord, PdfPaperRectangle};

const MAX_EDGE: u16 = 4096;
const MAX_PAGE_PIXELS: usize = 8 * 1024 * 1024;
const MAX_CACHED_PAGES: usize = 8;
const MAX_CACHED_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub(in crate::render) struct PdfBackgroundCache {
    source: Option<Pdf>,
    rasters: VecDeque<Raster>,
}

struct Raster {
    index: usize,
    size: [u16; 2],
    png: Vec<u8>,
}

impl PdfBackgroundCache {
    pub(super) fn render(
        &mut self,
        page: &Page,
        records: &[PdfPaperRecord],
        metadata: &DocumentMetadata,
        options: &RenderOptions,
    ) -> Vec<Image> {
        if page.width == 0 || page.height == 0 {
            return Vec::new();
        }
        let width = options.pdf_background_width.unwrap_or(page.width).max(1);
        let scale = f64::from(width) / f64::from(page.width);
        let pixel_budget = MAX_PAGE_PIXELS / records.len();
        let resolver = metadata.archive_resource_resolver();
        records
            .iter()
            .filter_map(|record| {
                let bbox = destination(record.rectangle)?;
                let size = raster_size(bbox, scale, pixel_budget);
                let index = usize::try_from(record.page_index).ok()?;
                let source = resolver
                    .resolve(u32::try_from(record.media_id).ok()?)
                    .ok()?;
                if source.inferred {
                    return None;
                }
                let png = self.page_png(source.data, index, size)?;
                Some(
                    Image::embedded(&png, "image/png")
                        .x(bbox.x_min)
                        .y(bbox.y_min)
                        .width(bbox.x_max - bbox.x_min)
                        .height(bbox.y_max - bbox.y_min)
                        .stretched(),
                )
            })
            .collect()
    }

    fn page_png(&mut self, bytes: &[u8], index: usize, size: [u16; 2]) -> Option<Cow<'_, [u8]>> {
        if self
            .source
            .as_ref()
            .is_none_or(|pdf| pdf.data().as_ref() != bytes)
        {
            self.rasters.clear();
            self.source = Pdf::new(bytes.to_vec()).ok();
        }
        let pdf = self.source.as_ref()?;
        if let Some(position) = self
            .rasters
            .iter()
            .position(|r| r.index == index && r.size == size)
        {
            let hit = self.rasters.remove(position)?;
            self.rasters.push_front(hit);
        } else {
            let png = rasterize(pdf, index, size)?;
            if png.len() > MAX_CACHED_BYTES {
                return Some(Cow::Owned(png));
            }
            let mut bytes = self.rasters.iter().map(|r| r.png.len()).sum::<usize>() + png.len();
            while self.rasters.len() >= MAX_CACHED_PAGES || bytes > MAX_CACHED_BYTES {
                bytes -= self.rasters.pop_back()?.png.len();
            }
            self.rasters.push_front(Raster { index, size, png });
        }
        Some(Cow::Borrowed(&self.rasters.front()?.png))
    }
}

fn destination(rectangle: PdfPaperRectangle) -> Option<BoundingBox> {
    let [x_min, y_min, x_max, y_max] = match rectangle {
        PdfPaperRectangle::Integer(edges) => edges.map(f64::from),
        PdfPaperRectangle::LegacyFloatBits(bits) => bits.map(f32::from_bits).map(f64::from),
        PdfPaperRectangle::Unspecified(_) => return None,
    };
    let bbox = BoundingBox {
        x_min,
        y_min,
        x_max,
        y_max,
    };
    bbox.is_nonempty_in_f64_and_finite_in_f32().then_some(bbox)
}

fn raster_size(bbox: BoundingBox, scale: f64, pixel_budget: usize) -> [u16; 2] {
    let width = bbox.x_max - bbox.x_min;
    let height = bbox.y_max - bbox.y_min;
    let scale = scale
        .min(f64::from(MAX_EDGE).min(pixel_budget as f64) / width.max(height))
        .min((pixel_budget as f64 / (width * height)).sqrt());
    [width, height].map(|length| ((length * scale) as u16).max(1))
}

fn rasterize(pdf: &Pdf, index: usize, [width, height]: [u16; 2]) -> Option<Vec<u8>> {
    let page = pdf.pages().get(index)?;
    let crop = page.intersected_crop_box();
    if [crop.width(), crop.height()]
        .iter()
        .any(|v| !v.is_finite() || *v <= 0.0)
    {
        return None;
    }
    let (source_width, source_height) = page.render_dimensions();
    let settings = PixmapSettings {
        x_scale: (f32::from(width) / source_width).next_up(),
        y_scale: (f32::from(height) / source_height).next_up(),
        bg_color: WHITE,
    };
    hayro::render(
        page,
        &RenderCache::new(),
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &settings,
    )
    .into_png()
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extreme_zoom_and_elongated_placements_obey_the_pixel_budget() {
        for budget in [128, MAX_PAGE_PIXELS / 2, MAX_PAGE_PIXELS] {
            for [width, height] in [[1080, 1397], [1, i32::MAX], [i32::MAX, 1]] {
                let bbox = destination(PdfPaperRectangle::Integer([0, 0, width, height])).unwrap();
                let size = raster_size(bbox, f64::from(u32::MAX), budget);
                assert!(
                    size.iter()
                        .all(|&dimension| (1..=MAX_EDGE).contains(&dimension))
                );
                assert!(size.map(usize::from).into_iter().product::<usize>() <= budget);
            }
        }
    }
}
