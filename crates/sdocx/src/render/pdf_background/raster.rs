use std::{borrow::Cow, collections::VecDeque};

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

use super::{Image, RenderOptions};
use crate::{
    ArchiveResourceResolver, BoundingBox, DocumentMetadata, Page, PdfPaperRecord, PdfPaperRectangle,
};

const MAX_EDGE: u16 = 4096;
const MAX_PAGE_PIXELS: usize = 8 * 1024 * 1024;
const MAX_CACHED_PAGES: usize = 8;
const MAX_CACHED_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub(in crate::render) struct PdfBackgroundCache {
    source: Option<Pdf>,
    rasters: RasterCache,
}

#[derive(Default)]
struct RasterCache {
    pages: VecDeque<Raster>,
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
        if page.width == 0 || page.height == 0 || records.is_empty() {
            return Vec::new();
        }
        let width = options.pdf_background_width.unwrap_or(page.width).max(1);
        let scale = f64::from(width) / f64::from(page.width);
        let pixel_budget = MAX_PAGE_PIXELS / records.len();
        let viewport = crate::render::Viewport::for_page(page.width, 0.0, page.height);
        let resolver = metadata.archive_resource_resolver();
        let mut images = Vec::new();
        for placements in records.chunk_by(|a, b| a.media_id == b.media_id) {
            let Some((pdf, rasters)) = self.bind(&resolver, placements[0].media_id) else {
                continue;
            };
            let cache = RenderCache::new();
            images.extend(placements.iter().filter_map(|record| {
                let bbox = destination(record.rectangle)?;
                if !viewport.intersects(bbox) {
                    return None;
                }
                let size = raster_size(bbox, scale, pixel_budget);
                let index = usize::try_from(record.page_index).ok()?;
                let png =
                    rasters.get_or_render(index, size, || rasterize(pdf, &cache, index, size))?;
                Some(
                    Image::embedded(&png, "image/png")
                        .x(bbox.x_min)
                        .y(bbox.y_min)
                        .width(bbox.x_max - bbox.x_min)
                        .height(bbox.y_max - bbox.y_min)
                        .stretched(),
                )
            }));
        }
        images
    }

    fn bind(
        &mut self,
        resolver: &ArchiveResourceResolver<'_>,
        id: i32,
    ) -> Option<(&Pdf, &mut RasterCache)> {
        let resolved = resolver.resolve(u32::try_from(id).ok()?).ok()?;
        if resolved.inferred {
            return None;
        }
        let bytes = resolved.data;
        if self
            .source
            .as_ref()
            .is_none_or(|pdf| pdf.data().as_ref() != bytes)
        {
            self.rasters.pages.clear();
            self.source = Pdf::new(bytes.to_vec()).ok();
        }
        Some((self.source.as_ref()?, &mut self.rasters))
    }
}

impl RasterCache {
    fn get_or_render(
        &mut self,
        index: usize,
        size: [u16; 2],
        render: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Option<Cow<'_, [u8]>> {
        if let Some(position) = self
            .pages
            .iter()
            .position(|r| r.index == index && r.size == size)
        {
            let hit = self.pages.remove(position)?;
            self.pages.push_front(hit);
        } else {
            let png = render()?;
            if png.len() > MAX_CACHED_BYTES {
                return Some(Cow::Owned(png));
            }
            let mut bytes = self.pages.iter().map(|r| r.png.len()).sum::<usize>() + png.len();
            while self.pages.len() >= MAX_CACHED_PAGES || bytes > MAX_CACHED_BYTES {
                bytes -= self.pages.pop_back()?.png.len();
            }
            self.pages.push_front(Raster { index, size, png });
        }
        Some(Cow::Borrowed(&self.pages.front()?.png))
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

fn rasterize<'a>(
    pdf: &'a Pdf,
    cache: &RenderCache<'a>,
    index: usize,
    [width, height]: [u16; 2],
) -> Option<Vec<u8>> {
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
        cache,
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
    fn cache_hits_refresh_recency_and_sizes_have_distinct_entries() {
        let mut cache = RasterCache::default();
        for index in 0..MAX_CACHED_PAGES {
            cache
                .get_or_render(index, [10, 10], || Some(vec![index as u8]))
                .unwrap();
        }
        let hit = cache
            .get_or_render(0, [10, 10], || panic!("repainted cached page"))
            .unwrap();
        assert_eq!(&*hit, &[0]);
        cache.get_or_render(0, [20, 20], || Some(vec![9])).unwrap();
        assert_eq!(cache.pages.len(), MAX_CACHED_PAGES);
        assert!(!cache.pages.iter().any(|page| page.index == 1));
        assert_eq!(cache.pages[0].size, [20, 20]);
        assert_eq!(cache.pages[1].size, [10, 10]);
    }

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
