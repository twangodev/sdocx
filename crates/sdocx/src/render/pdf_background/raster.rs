use std::{borrow::Cow, collections::VecDeque};

use hayro::hayro_interpret::{InterpreterSettings, util::TransformExt};
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings};

use super::{Image, RenderOptions};
use crate::{
    ArchiveResourceResolver, BoundingBox, DocumentMetadata, Page, PdfPaperRecord, PdfPaperRectangle,
};

const MAX_EDGE: u16 = 4096;
pub(super) const MAX_PAGE_PIXELS: usize = 8 * 1024 * 1024;
const MAX_CACHED_PAGES: usize = 8;
const MAX_CACHED_REGIONS: usize = 40;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RasterRegion {
    pub full_size: [u32; 2],
    pub origin: [u32; 2],
    pub size: [u16; 2],
}

impl RasterRegion {
    fn whole(size: [u16; 2]) -> Self {
        Self {
            full_size: size.map(u32::from),
            origin: [0, 0],
            size,
        }
    }

    fn is_whole(self) -> bool {
        self.full_size == self.size.map(u32::from)
    }
}

pub(super) struct PlacedRaster {
    pub placement: usize,
    pub region: RasterRegion,
    pub bbox: BoundingBox,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RasterKey {
    index: usize,
    region: RasterRegion,
    inverted: bool,
}

struct Raster {
    key: RasterKey,
    png: Vec<u8>,
}

impl PdfBackgroundCache {
    pub(super) fn render(
        &mut self,
        page: &Page,
        records: &[PdfPaperRecord],
        metadata: &DocumentMetadata,
        options: &RenderOptions,
    ) -> Vec<(usize, Image)> {
        if page.width == 0 || page.height == 0 || records.is_empty() {
            return Vec::new();
        }
        let width = options.pdf_background_width.unwrap_or(page.width).max(1);
        let scale = f64::from(width) / f64::from(page.width);
        let pixel_budget = MAX_PAGE_PIXELS / records.len();
        let viewport = crate::render::Viewport::for_page(page.width, 0.0, page.height);
        let regions = records
            .iter()
            .enumerate()
            .filter_map(|(placement, record)| {
                let bbox = destination(record.rectangle)?;
                viewport.intersects(bbox).then(|| PlacedRaster {
                    placement,
                    bbox,
                    region: RasterRegion::whole(raster_size(bbox, scale, pixel_budget)),
                })
            })
            .collect::<Vec<_>>();
        self.render_regions(metadata, records, &regions, options.invert_pdf_paper)
    }

    pub(super) fn render_regions(
        &mut self,
        metadata: &DocumentMetadata,
        records: &[PdfPaperRecord],
        regions: &[PlacedRaster],
        inverted: bool,
    ) -> Vec<(usize, Image)> {
        let resolver = metadata.archive_resource_resolver();
        let media = |r: &PlacedRaster| records[r.placement].media_id;
        let mut images = Vec::new();
        for group in regions.chunk_by(|a, b| media(a) == media(b)) {
            let Some((pdf, rasters)) = self.bind(&resolver, media(&group[0])) else {
                continue;
            };
            let cache = RenderCache::new();
            images.extend(group.iter().filter_map(|r| {
                let index = usize::try_from(records[r.placement].page_index).ok()?;
                let key = RasterKey {
                    index,
                    region: r.region,
                    inverted,
                };
                let image = rasters.image(pdf, &cache, key, r.bbox)?;
                Some((r.placement, image))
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
    fn image<'a>(
        &mut self,
        pdf: &'a Pdf,
        cache: &RenderCache<'a>,
        key: RasterKey,
        bbox: BoundingBox,
    ) -> Option<Image> {
        let png = self.get_or_render(key, || rasterize(pdf, cache, key))?;
        Some(
            Image::embedded(&png, "image/png")
                .x(bbox.x_min)
                .y(bbox.y_min)
                .width(bbox.x_max - bbox.x_min)
                .height(bbox.y_max - bbox.y_min)
                .stretched(),
        )
    }

    fn get_or_render(
        &mut self,
        key: RasterKey,
        render: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Option<Cow<'_, [u8]>> {
        if let Some(position) = self.pages.iter().position(|r| r.key == key) {
            let hit = self.pages.remove(position)?;
            self.pages.push_front(hit);
        } else {
            let png = render()?;
            if png.len() > MAX_CACHED_BYTES {
                return Some(Cow::Owned(png));
            }
            let mut bytes = self.pages.iter().map(|r| r.png.len()).sum::<usize>() + png.len();
            while self.pages.len() >= MAX_CACHED_REGIONS
                || bytes > MAX_CACHED_BYTES
                || (key.region.is_whole()
                    && self
                        .pages
                        .iter()
                        .filter(|p| p.key.region.is_whole())
                        .count()
                        >= MAX_CACHED_PAGES)
            {
                bytes -= self.pages.pop_back()?.png.len();
            }
            self.pages.push_front(Raster { key, png });
        }
        Some(Cow::Borrowed(&self.pages.front()?.png))
    }
}

pub(super) fn destination(rectangle: PdfPaperRectangle) -> Option<BoundingBox> {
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

fn rasterize<'a>(pdf: &'a Pdf, cache: &RenderCache<'a>, key: RasterKey) -> Option<Vec<u8>> {
    let page = pdf.pages().get(key.index)?;
    let region = key.region;
    let crop = page.intersected_crop_box();
    if [crop.width(), crop.height()]
        .iter()
        .any(|v| !v.is_finite() || *v <= 0.0)
    {
        return None;
    }
    let (source_width, source_height) = page.render_dimensions();
    if ![source_width, source_height]
        .iter()
        .all(|v| v.is_finite() && *v > 0.0)
    {
        return None;
    }
    let [width, height] = region.size;
    let [x, y] = region.origin.map(f64::from);
    let [full_width, full_height] = region.full_size.map(f64::from);
    let transform = Affine::translate((-x, -y))
        * Affine::scale_non_uniform(
            full_width / f64::from(source_width),
            full_height / f64::from(source_height),
        )
        * page.initial_transform(true).to_kurbo();
    let mut context = RenderContext::new(width, height);
    hayro::render_into(
        page,
        cache,
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &mut context,
        transform,
    );
    context.flush();
    let mut pixmap = Pixmap::new(width, height);
    context.render_with(
        &mut pixmap,
        &mut Resources::default(),
        RasterizerSettings {
            target_init: TargetInit::Clear(WHITE),
            ..Default::default()
        },
    );
    if key.inverted {
        for pixel in pixmap.data_mut() {
            pixel.r = pixel.a.saturating_sub(pixel.r);
            pixel.g = pixel.a.saturating_sub(pixel.g);
            pixel.b = pixel.a.saturating_sub(pixel.b);
        }
    }
    pixmap.into_png().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn original(index: usize, region: RasterRegion) -> RasterKey {
        RasterKey {
            index,
            region,
            inverted: false,
        }
    }

    #[test]
    fn adjacent_regions_match_the_full_rotated_crop_pixel_for_pixel() {
        use pdf_writer::{Rect, Ref};
        for rotation in [0, 90, 180, 270] {
            let mut file = pdf_writer::Pdf::new();
            let [catalog, pages, page, stream] = [1, 2, 3, 4].map(Ref::new);
            file.catalog(catalog).pages(pages);
            file.pages(pages).kids([page]).count(1);
            file.page(page)
                .parent(pages)
                .media_box(Rect::new(0., 0., 160., 128.))
                .crop_box(Rect::new(4., 12., 132., 108.))
                .rotate(rotation)
                .contents(stream)
                .resources();
            file.stream(
                stream,
                b"1 0 0 rg 4 12 78 90 re f 0 0 1 rg 40 33 120 40 re f",
            );
            let pdf = Pdf::new(file.finish()).unwrap();
            let cache = RenderCache::new();
            let full = hayro::render(
                &pdf.pages()[0],
                &cache,
                &Default::default(),
                &Default::default(),
                &hayro::PixmapSettings {
                    x_scale: 2.,
                    y_scale: 2.,
                    bg_color: WHITE,
                },
            );
            let [w, h] = [full.width(), full.height()];
            let expected = resvg::tiny_skia::Pixmap::decode_png(&full.into_png().unwrap()).unwrap();
            for x in [0, w / 2] {
                for y in [0, h / 2] {
                    let region = RasterRegion {
                        full_size: [w, h].map(u32::from),
                        origin: [x, y].map(u32::from),
                        size: [w / 2, h / 2],
                    };
                    let png = rasterize(&pdf, &cache, original(0, region)).unwrap();
                    let tile = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
                    let rect = resvg::tiny_skia::IntRect::from_xywh(
                        i32::from(x),
                        i32::from(y),
                        tile.width(),
                        tile.height(),
                    )
                    .unwrap();
                    assert_eq!(
                        tile,
                        expected.clone_rect(rect).unwrap(),
                        "rotation {rotation}, origin {x}, {y}"
                    );
                }
            }
        }
    }

    #[test]
    fn cached_tiles_distinguish_zoom_and_position_and_refresh_on_pan() {
        let mut cache = RasterCache::default();
        let left = RasterRegion {
            origin: [0, 0],
            size: [512, 512],
            full_size: [8192, 4096],
        };
        let right = RasterRegion {
            origin: [512, 0],
            ..left
        };
        let zoomed = RasterRegion {
            full_size: [16384, 8192],
            ..left
        };
        for (n, region) in [left, right, zoomed].into_iter().enumerate() {
            let png = cache
                .get_or_render(original(0, region), || Some(vec![n as u8]))
                .unwrap();
            assert_eq!(&*png, &[n as u8]);
        }
        cache
            .get_or_render(original(0, left), || panic!("repainted a cached tile"))
            .unwrap();
        assert_eq!(cache.pages.front().unwrap().key.region, left);
        for index in 0..MAX_CACHED_REGIONS {
            cache
                .get_or_render(original(index, right), || Some(vec![0]))
                .unwrap();
        }
        assert_eq!(cache.pages.len(), MAX_CACHED_REGIONS);
    }

    #[test]
    fn cache_hits_refresh_recency_and_sizes_have_distinct_entries() {
        let mut cache = RasterCache::default();
        for index in 0..MAX_CACHED_PAGES {
            cache
                .get_or_render(original(index, RasterRegion::whole([10, 10])), || {
                    Some(vec![index as u8])
                })
                .unwrap();
        }
        let hit = cache
            .get_or_render(original(0, RasterRegion::whole([10, 10])), || {
                panic!("repainted cached page")
            })
            .unwrap();
        assert_eq!(&*hit, &[0]);
        cache
            .get_or_render(original(0, RasterRegion::whole([20, 20])), || Some(vec![9]))
            .unwrap();
        assert_eq!(cache.pages.len(), MAX_CACHED_PAGES);
        assert!(!cache.pages.iter().any(|page| page.key.index == 1));
        assert_eq!(cache.pages[0].key.region.size, [20, 20]);
        assert_eq!(cache.pages[1].key.region.size, [10, 10]);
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
