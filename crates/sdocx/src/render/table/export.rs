use crate::{BoundingBox, DocumentMetadata, Page};

#[derive(Clone, Copy)]
pub(in crate::render) struct TableExportPage {
    body_bounds: [f32; 4],
    origin: [f64; 2],
}

impl TableExportPage {
    fn new(size: [i32; 2], margins: [f32; 2]) -> Self {
        Self {
            body_bounds: [0.0, margins[0], size[0] as f32, size[1] as f32 - margins[1]],
            origin: [0.0; 2],
        }
    }

    pub fn for_page(page: &Page, metadata: &DocumentMetadata) -> Option<Self> {
        let size = [
            i32::try_from(page.width).ok()?,
            i32::try_from(page.height).ok()?,
        ];
        let margins = if metadata.page_mode() == Some(crate::PageMode::PageList) {
            let stored = metadata
                .note_text
                .as_ref()
                .and_then(|text| text.margins)
                .unwrap_or([0.0; 4]);
            [stored[1], stored[3]].map(|margin| margin * metadata.document_density())
        } else {
            [0.0; 2]
        };
        margins
            .into_iter()
            .all(f32::is_finite)
            .then(|| Self::new(size, margins))
    }

    pub fn translated(mut self, dx: f64, dy: f64) -> Self {
        self.origin[0] += dx;
        self.origin[1] += dy;
        self
    }

    pub fn has_zero_origin(self) -> bool {
        self.origin == [0.0; 2]
    }

    pub fn artwork_bounds(self, measured: BoundingBox) -> BoundingBox {
        let local = [
            (measured.x_min - self.origin[0]) as f32,
            (measured.y_min - self.origin[1]) as f32,
            (measured.x_max - self.origin[0]) as f32,
            (measured.y_max - self.origin[1]) as f32,
        ];
        let mut bounds = self.body_bounds;
        if bounds[0] < local[2]
            && local[0] < bounds[2]
            && bounds[1] < local[3]
            && local[1] < bounds[3]
        {
            bounds = [
                bounds[0].max(local[0]),
                bounds[1].max(local[1]),
                bounds[2].min(local[2]),
                bounds[3].min(local[3]),
            ];
        }
        let bounds = expanded_bounds(bounds);
        BoundingBox {
            x_min: bounds.x_min + self.origin[0],
            y_min: bounds.y_min + self.origin[1],
            x_max: bounds.x_max + self.origin[0],
            y_max: bounds.y_max + self.origin[1],
        }
    }
}

pub(super) fn artwork_bounds(measured: BoundingBox, page: Option<TableExportPage>) -> BoundingBox {
    page.map_or_else(
        || {
            expanded_bounds(
                [
                    measured.x_min,
                    measured.y_min,
                    measured.x_max,
                    measured.y_max,
                ]
                .map(|value| value as f32),
            )
        },
        |page| page.artwork_bounds(measured),
    )
}

fn expanded_bounds([left, top, right, bottom]: [f32; 4]) -> BoundingBox {
    let [x_min, y_min, x_max, y_max] = [
        (left - 1.0).floor(),
        (top - 1.0).floor(),
        (right + 1.0).ceil(),
        (bottom + 1.0).ceil(),
    ]
    .map(f64::from);
    BoundingBox {
        x_min,
        y_min,
        x_max,
        y_max,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bounds([left, top, right, bottom]: [f32; 4]) -> BoundingBox {
        BoundingBox {
            x_min: f64::from(left),
            y_min: f64::from(top),
            x_max: f64::from(right),
            y_max: f64::from(bottom),
        }
    }

    #[test]
    fn page_crops_preserve_native_intersection_and_rounding() {
        for (page, margins, measured, expected) in [
            (
                [100, 200],
                [10.0, 20.0],
                [20.25, 30.75, 80.125, 100.875],
                [19.0, 29.0, 82.0, 102.0],
            ),
            (
                [100, 200],
                [10.0, 20.0],
                [-20.25, -30.75, 120.125, 220.875],
                [-1.0, 9.0, 101.0, 181.0],
            ),
            (
                [100, 200],
                [10.0, 20.0],
                [20.0, 180.0, 50.0, 240.0],
                [-1.0, 9.0, 101.0, 181.0],
            ),
            (
                [100, -200],
                [10.0, 20.0],
                [0.0, 0.0, 20000000.0, 20000000.0],
                [-1.0, 9.0, 101.0, -219.0],
            ),
        ] {
            assert_eq!(
                TableExportPage::new(page, margins).artwork_bounds(bounds(measured)),
                bounds(expected)
            );
        }
    }

    #[test]
    fn translated_page_crops_stay_in_the_active_paint_coordinates() {
        let page = TableExportPage::new([100, 200], [10.0, 20.0]).translated(-5.25, 200.0);
        assert_eq!(
            page.artwork_bounds(bounds([-20.25, 170.0, 120.0, 421.0])),
            bounds([-6.25, 209.0, 95.75, 381.0]),
        );
    }

    #[test]
    fn oversized_public_pages_use_the_measured_artwork_fallback() {
        let mut page = Page {
            uuid: String::new(),
            width: 100,
            height: 200,
            content_bbox: BoundingBox::default(),
            background_color: None,
            template: None,
            background: Default::default(),
            objects: Vec::new(),
        };
        let metadata = DocumentMetadata::default();
        let measured = bounds([10.5, 20.5, 30.5, 40.5]);
        let expected = bounds([9.0, 19.0, 32.0, 42.0]);
        for size in [[1 << 31, 200], [100, 1 << 31], [u32::MAX; 2]] {
            [page.width, page.height] = size;
            let export = TableExportPage::for_page(&page, &metadata);
            assert!(export.is_none(), "{size:?}");
            assert_eq!(artwork_bounds(measured, export), expected, "{size:?}");
        }
        [page.width, page.height] = [i32::MAX as u32; 2];
        assert!(TableExportPage::for_page(&page, &metadata).is_some());
    }
}
