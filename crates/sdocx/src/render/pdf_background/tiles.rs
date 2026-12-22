use super::raster::{MAX_PAGE_PIXELS, PlacedRaster, RasterRegion, destination};
use crate::{BoundingBox, PdfPaperRecord, render::Viewport};

const EDGE: u32 = 512;
const MAX_TILES: usize = 32;
const MAX_PLACEMENT_EDGE: u32 = 1 << 20;

/// Visible rectangle in pixels at the requested whole-page width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PdfViewport {
    page_width: u32,
    edges: [u32; 4],
}

impl PdfViewport {
    /// Supply the left, top, right and bottom edges relative to the note page.
    pub fn new(page_width: u32, edges: [u32; 4]) -> Option<Self> {
        let [left, top, right, bottom] = edges;
        (left < right && right <= page_width && top < bottom).then_some(Self { page_width, edges })
    }

    pub(super) fn tiles(
        self,
        width: u32,
        height: u32,
        records: &[PdfPaperRecord],
    ) -> Vec<PlacedRaster> {
        if width == 0 || height == 0 || records.is_empty() {
            return Vec::new();
        }
        let scale = f64::from(self.page_width) / f64::from(width);
        let [x_min, y_min, x_max, y_max] = self.edges.map(|edge| f64::from(edge) / scale);
        let visible = BoundingBox {
            x_min,
            y_min,
            x_max,
            y_max: y_max.min(f64::from(height)),
        };
        let viewport = Viewport::new(visible);
        let mut placements = Vec::new();
        for (index, record) in records.iter().enumerate() {
            if let Some(bounds) = destination(record.rectangle)
                && viewport.intersects(bounds)
            {
                placements.push((index, bounds));
                if placements.len() > MAX_TILES {
                    return Vec::new();
                }
            }
        }

        // Large displays and overlapping placements share one detail budget.
        // Keep the same visible area when reducing its resolution.
        let mut target = self.page_width;
        while target > 0 {
            let mut tiles = Vec::new();
            let mut remaining = MAX_PAGE_PIXELS;
            let scale = f64::from(target) / f64::from(width);
            let fits = placements.iter().all(|&(index, bounds)| {
                let grid = TileGrid::new(bounds, scale);
                grid.visit(visible, |region| {
                    let pixels = region.size.map(usize::from).into_iter().product::<usize>();
                    if pixels > remaining || tiles.len() >= MAX_TILES {
                        return false;
                    }
                    remaining -= pixels;
                    tiles.push(PlacedRaster {
                        placement: index,
                        region,
                        bbox: grid.position(region),
                    });
                    true
                })
            });
            if fits {
                return tiles;
            }
            target /= 2;
        }
        Vec::new()
    }
}

struct TileGrid {
    bounds: BoundingBox,
    size: [u32; 2],
}

impl TileGrid {
    fn new(bounds: BoundingBox, scale: f64) -> Self {
        let lengths = [bounds.x_max - bounds.x_min, bounds.y_max - bounds.y_min];
        let size = lengths.map(|len| ((len * scale).round() as u32).clamp(1, MAX_PLACEMENT_EDGE));
        Self { bounds, size }
    }

    fn visit(&self, visible: BoundingBox, mut add: impl FnMut(RasterRegion) -> bool) -> bool {
        let b = self.bounds;
        let v = visible;
        let [width, height] = self.size;
        let range = |start: f64, end: f64, low: f64, high: f64, pixels: u32| {
            let scale = f64::from(pixels) / (end - start);
            let first = ((low - start) * scale) as u32 / EDGE * EDGE;
            let limit = (((high - start) * scale).ceil() as u32).min(pixels);
            (first..limit).step_by(EDGE as usize)
        };
        let xs = range(b.x_min, b.x_max, v.x_min, v.x_max, width);
        let ys = range(b.y_min, b.y_max, v.y_min, v.y_max, height);
        for y in ys {
            for x in xs.clone() {
                // A shared pixel on either side keeps filtered image edges opaque.
                let origin = [x.saturating_sub(1), y.saturating_sub(1)];
                let size = [
                    ((x + EDGE + 1).min(width) - origin[0]) as u16,
                    ((y + EDGE + 1).min(height) - origin[1]) as u16,
                ];
                if !add(RasterRegion {
                    full_size: self.size,
                    origin,
                    size,
                }) {
                    return false;
                }
            }
        }
        true
    }

    fn position(&self, region: RasterRegion) -> BoundingBox {
        let b = self.bounds;
        let [w, h] = self.size.map(f64::from);
        let [x, y] = region.origin.map(f64::from);
        let [width, height] = region.size.map(f64::from);
        let map_x = |u| b.x_min + u / w * (b.x_max - b.x_min);
        let map_y = |v| b.y_min + v / h * (b.y_max - b.y_min);
        BoundingBox {
            x_min: map_x(x),
            y_min: map_y(y),
            x_max: map_x(x + width),
            y_max: map_y(y + height),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PdfPaperRectangle;

    fn sheet(top: i32) -> PdfPaperRecord {
        PdfPaperRecord {
            media_id: 1,
            page_index: 0,
            rectangle: PdfPaperRectangle::Integer([0, top, 1024, top + 1024]),
        }
    }

    #[test]
    fn viewports_reject_empty_bounds_and_clip_to_the_note() {
        for edges in [[0, 0, 0, 2], [1, 1, 2, 1], [0, 0, 1025, 1024]] {
            assert!(PdfViewport::new(1024, edges).is_none());
        }
        let viewport = PdfViewport::new(4096, [0, 4096, 4096, 8192]).unwrap();
        assert!(viewport.tiles(1024, 1024, &[sheet(1024)]).is_empty());
        assert!(viewport.tiles(0, 1024, &[sheet(0)]).is_empty());
        assert!(viewport.tiles(1024, 2048, &[]).is_empty());
    }

    #[test]
    fn panning_reuses_the_grid_and_skips_offscreen_placements() {
        let records = [sheet(0), sheet(1024)];
        let plan = |x| {
            PdfViewport::new(8192, [x, 8192, x + 800, 8704])
                .unwrap()
                .tiles(1024, 2048, &records)
        };
        let left = plan(0);
        let right = plan(512);
        assert_eq!(left.len(), 2);
        assert_eq!(right.len(), 2);
        assert_eq!(left[1].region, right[0].region);
        assert_eq!(left[1].placement, 1);
        assert_eq!(left[0].region.size, [513, 513]);
        assert_eq!(left[1].region.origin, [511, 0]);
        assert_eq!(left[0].bbox.y_min, 1024.);
        assert_eq!(left[0].bbox.x_max - left[1].bbox.x_min, 0.25);
        let last = plan(8192 - 800);
        assert_eq!(last.last().unwrap().bbox.x_max, 1024.);
    }

    #[test]
    fn extreme_views_are_bounded_even_with_overlapping_placements() {
        let full = PdfViewport::new(u32::MAX, [0, 0, u32::MAX, u32::MAX]).unwrap();
        let regions = full.tiles(1024, 1024, &[sheet(0); 2]);
        assert!(!regions.is_empty());
        assert!(regions.len() <= MAX_TILES);
        let pixels = regions
            .iter()
            .map(|r| {
                r.region
                    .size
                    .map(usize::from)
                    .into_iter()
                    .product::<usize>()
            })
            .sum::<usize>();
        assert!(pixels <= MAX_PAGE_PIXELS);
        assert_eq!(regions.last().unwrap().bbox.y_max, 1024.);
        assert!(
            full.tiles(1024, 1024, &[sheet(0); MAX_TILES + 1])
                .is_empty()
        );
    }
}
