use crate::{BoundingBox, RichTextTable, TableBorder, TableEdgeStyle};

use super::ObjectDiagnosticKind;
use super::grid::{CellPosition, TableGrid};

const MAX_PAINT_SEGMENTS: usize = 1_048_576;
const DEFAULT_EDGE: TableEdgeStyle = TableEdgeStyle {
    color: 0xff000000,
    width: 1.0,
    start_radius: 0.0,
    end_radius: 0.0,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Edge {
    Left = 1,
    Top = 2,
    Right = 4,
    Bottom = 8,
}

impl Edge {
    const ALL: [Self; 4] = [Self::Left, Self::Top, Self::Right, Self::Bottom];

    fn style(self, border: &TableBorder) -> TableEdgeStyle {
        match self {
            Self::Left => border.left,
            Self::Top => border.top,
            Self::Right => border.right,
            Self::Bottom => border.bottom,
        }
    }

    pub fn width(self, border: Option<&TableBorder>) -> f64 {
        f64::from(
            border
                .map_or(DEFAULT_EDGE, |border| self.style(border))
                .width,
        )
    }

    fn endpoints(self, rect: [f32; 4], outer: bool) -> [f32; 4] {
        let [left, top, right, bottom] = rect;
        match (self, outer) {
            (Self::Left, true) => [left, bottom, left, top],
            (Self::Left, false) => [left, top, left, bottom],
            (Self::Top, _) => [left, top, right, top],
            (Self::Right, _) => [right, top, right, bottom],
            (Self::Bottom, true) => [right, bottom, left, bottom],
            (Self::Bottom, false) => [left, bottom, right, bottom],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct BorderPath {
    pub edge: Edge,
    pub style: TableEdgeStyle,
    pub endpoints: [f32; 4],
}

impl BorderPath {
    pub fn has_finite_endpoints(self) -> bool {
        self.endpoints.into_iter().all(f32::is_finite)
    }

    pub fn on_frame(self, frame: BoundingBox) -> Self {
        Self {
            endpoints: self.edge.endpoints(frame.f32_edges(), false),
            ..self
        }
    }

    pub fn paint_width(self) -> Option<f32> {
        (self.style.color != 0 && self.style.width != 0.0).then(|| self.style.width.max(1.0))
    }

    pub fn selected(
        self,
        position: CellPosition,
        shape: [usize; 2],
        outer: bool,
        gap: bool,
    ) -> bool {
        match self.edge {
            Edge::Left => !outer || position.column != 0,
            Edge::Top => !outer || position.row != 0,
            Edge::Right => !outer && position.column + 1 == shape[1],
            Edge::Bottom => gap || (!outer && position.row + 1 == shape[0]),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct OutlineStyle {
    pub color: u32,
    pub width: f32,
    pub rx: f32,
    pub ry: f32,
}

impl OutlineStyle {
    pub fn active(self) -> bool {
        self.color != 0 && self.width > 0.0
    }

    pub fn rounded(self) -> bool {
        self.rx > 0.0 && self.ry > 0.0
    }
}

pub(super) struct TableBorderGeometry<'a> {
    table: &'a RichTextTable,
    grid: &'a TableGrid,
    rect: [f32; 4],
    row_ends: Vec<f32>,
    column_ends: Vec<f32>,
    default_cell: Option<TableEdgeStyle>,
    default_outer: Option<TableEdgeStyle>,
}

impl<'a> TableBorderGeometry<'a> {
    pub fn new(
        table: &'a RichTextTable,
        grid: &'a TableGrid,
    ) -> Result<Self, ObjectDiagnosticKind> {
        Self::with_defaults(table, grid, Some(DEFAULT_EDGE), Some(DEFAULT_EDGE))
    }

    fn with_defaults(
        table: &'a RichTextTable,
        grid: &'a TableGrid,
        default_cell: Option<TableEdgeStyle>,
        default_outer: Option<TableEdgeStyle>,
    ) -> Result<Self, ObjectDiagnosticKind> {
        let rect = table.style.content_bbox.unwrap_or(table.bbox).f32_edges();
        if !rect.into_iter().all(f32::is_finite) || rect[2] < rect[0] || rect[3] < rect[1] {
            return Err(ObjectDiagnosticKind::InvalidBounds);
        }
        let row_ends = prefix_ends(rect[1], table.rows.iter().map(|row| row.height))?;
        let column_ends = prefix_ends(rect[0], table.column_widths.iter().copied())?;
        for border in table
            .style
            .border
            .iter()
            .chain(&table.style.default_cell_border)
            .chain(
                table
                    .rows
                    .iter()
                    .flat_map(|row| &row.cells)
                    .filter_map(|cell| cell.border.as_ref()),
            )
        {
            if Edge::ALL.into_iter().any(|edge| {
                let style = edge.style(border);
                ![style.width, style.start_radius, style.end_radius]
                    .into_iter()
                    .all(f32::is_finite)
            }) {
                return Err(ObjectDiagnosticKind::InvalidBounds);
            }
        }
        let mut segments = 0_usize;
        for &position in grid.visible_cells() {
            let owner = grid
                .frame_owner(position)
                .ok_or(ObjectDiagnosticKind::UnsupportedContent)?;
            let cell = &table.rows[owner.row].cells[owner.column];
            segments = segments
                .checked_add(2 * (cell.row_span as usize + cell.column_span as usize))
                .filter(|&segments| segments <= MAX_PAINT_SEGMENTS)
                .ok_or(ObjectDiagnosticKind::UnsupportedContent)?;
        }
        Ok(Self {
            table,
            grid,
            rect,
            row_ends,
            column_ends,
            default_cell,
            default_outer,
        })
    }

    pub fn cell_paths(&self, position: CellPosition) -> Vec<BorderPath> {
        let Some(owner) = self.grid.frame_owner(position) else {
            return Vec::new();
        };
        let cell = &self.table.rows[owner.row].cells[owner.column];
        let row_end = owner.row + cell.row_span as usize;
        let column_end = owner.column + cell.column_span as usize;
        let left = self.column_ends[owner.column] - self.table.column_widths[owner.column];
        let top = self.row_ends[owner.row] - self.table.rows[owner.row].height;
        let right = self.column_ends[column_end - 1];
        let bottom = self.row_ends[row_end - 1];
        let mut paths =
            Vec::with_capacity(2 * (cell.row_span as usize + cell.column_span as usize));
        for edge in Edge::ALL {
            match edge {
                Edge::Left | Edge::Right => {
                    let column = if edge == Edge::Left {
                        owner.column
                    } else {
                        column_end - 1
                    };
                    let x = if edge == Edge::Left { left } else { right };
                    for row in owner.row..row_end {
                        let start = self.row_ends[row] - self.table.rows[row].height;
                        let end = start + self.table.rows[row].height;
                        if let Some(style) = self.cell_style(CellPosition { row, column }, edge) {
                            paths.push(BorderPath {
                                edge,
                                style,
                                endpoints: [x, start, x, end],
                            });
                        }
                    }
                }
                Edge::Top | Edge::Bottom => {
                    let row = if edge == Edge::Top {
                        owner.row
                    } else {
                        row_end - 1
                    };
                    let y = if edge == Edge::Top { top } else { bottom };
                    for column in owner.column..column_end {
                        let start = self.column_ends[column] - self.table.column_widths[column];
                        let end = start + self.table.column_widths[column];
                        if let Some(style) = self.cell_style(CellPosition { row, column }, edge) {
                            paths.push(BorderPath {
                                edge,
                                style,
                                endpoints: [start, y, end, y],
                            });
                        }
                    }
                }
            }
        }
        paths
    }

    fn cell_style(&self, position: CellPosition, edge: Edge) -> Option<TableEdgeStyle> {
        self.table.rows[position.row].cells[position.column]
            .border
            .as_ref()
            .or(self.table.style.default_cell_border.as_ref())
            .map(|border| edge.style(border))
            .or(self.default_cell)
    }

    pub fn outer_paths(&self, frame: Option<BoundingBox>) -> Vec<BorderPath> {
        let rect = frame.map_or(self.rect, BoundingBox::f32_edges);
        Edge::ALL
            .into_iter()
            .filter_map(|edge| {
                let style = self
                    .table
                    .style
                    .border
                    .as_ref()
                    .map(|border| edge.style(border))
                    .or(self.default_outer)?;
                Some(BorderPath {
                    edge,
                    style,
                    endpoints: edge.endpoints(rect, true),
                })
            })
            .collect()
    }

    pub fn outline(&self) -> OutlineStyle {
        self.outline_at_scale(1.0)
    }

    fn outline_at_scale(&self, canvas_scale: f32) -> OutlineStyle {
        let mut result = OutlineStyle::default();
        for path in self.outer_paths(None) {
            let style = path.style;
            if style.color != 0 && style.width > 0.0 {
                result.color = style.color;
                result.width = result.width.max(style.width.max(1.0));
            }
            let radius = style.start_radius.max(style.end_radius);
            match path.edge {
                Edge::Left => result.ry = radius,
                Edge::Top => result.rx = radius,
                Edge::Right => result.ry = result.ry.max(radius),
                Edge::Bottom => result.rx = result.rx.max(radius),
            }
        }
        if result.width > 0.0 && result.width * canvas_scale < 1.0 {
            result.width = 1.0 / canvas_scale;
        }
        result
    }
}

fn prefix_ends(
    origin: f32,
    lengths: impl Iterator<Item = f32>,
) -> Result<Vec<f32>, ObjectDiagnosticKind> {
    super::axis_intervals(f64::from(origin), lengths)
        .map(|interval| interval.map(|[_, end]| end as f32))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TableRecordMetadata;
    use crate::render::table::tests::grid;
    fn border([left, top, right, bottom]: [TableEdgeStyle; 4]) -> TableBorder {
        TableBorder {
            left,
            top,
            right,
            bottom,
            metadata: TableRecordMetadata::default(),
        }
    }

    #[test]
    fn rounded_outline_uses_canvas_scale_to_select_its_paint_width() {
        let mut table = grid(&[10.0], &[20.0]);
        let styles =
            [(3.0, 5.0), (0.0, 0.0), (9.0, 8.0), (0.0, 0.0)].map(|(start_radius, end_radius)| {
                TableEdgeStyle {
                    color: 0xff102030,
                    width: 1.0,
                    start_radius,
                    end_radius,
                }
            });
        table.style.border = Some(border(styles));
        let topology = TableGrid::new(&table).unwrap();
        let geometry = TableBorderGeometry::new(&table, &topology).unwrap();
        let outline = geometry.outline_at_scale(0.5);
        assert_eq!(outline.color, 0xff102030);
        assert_eq!((outline.width, outline.rx, outline.ry), (2.0, 0.0, 9.0));
    }

    #[test]
    fn omitted_serialized_borders_retain_native_constructor_defaults() {
        let mut table = grid(&[10.0; 2], &[20.0; 2]);
        table.style.border = None;
        table.style.default_cell_border = None;
        let topology = TableGrid::new(&table).unwrap();
        let geometry = TableBorderGeometry::new(&table, &topology).unwrap();
        assert_eq!(geometry.outer_paths(None).len(), 4);
        assert_eq!(
            geometry.outline(),
            OutlineStyle {
                color: 0xff000000,
                width: 1.0,
                rx: 0.0,
                ry: 0.0
            }
        );
        assert!(
            geometry
                .cell_paths(CellPosition { row: 0, column: 0 })
                .iter()
                .all(|path| path.style == DEFAULT_EDGE)
        );
        assert!(
            geometry
                .cell_paths(CellPosition {
                    row: usize::MAX,
                    column: 0
                })
                .is_empty()
        );
        assert!(
            geometry
                .cell_paths(CellPosition { row: 0, column: 2 })
                .is_empty()
        );
    }

    #[test]
    fn nonfinite_geometry_and_styles_are_explicit_failures() {
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for field in 0..5 {
                let mut table = grid(&[10.0], &[20.0]);
                table.style.border = Some(border([DEFAULT_EDGE; 4]));
                match field {
                    0 => table.rows[0].height = invalid,
                    1 => table.column_widths[0] = invalid,
                    2 => table.style.border.as_mut().unwrap().left.width = invalid,
                    3 => table.style.border.as_mut().unwrap().top.start_radius = invalid,
                    _ => table.style.border.as_mut().unwrap().right.end_radius = invalid,
                }
                let topology = TableGrid::new(&table).unwrap();
                assert!(matches!(
                    TableBorderGeometry::new(&table, &topology),
                    Err(ObjectDiagnosticKind::InvalidBounds)
                ));
            }
        }
    }

    #[test]
    fn paint_work_is_bounded_after_frame_owner_propagation() {
        let mut table = grid(&[10.0], &[20.0; 2048]);
        table.rows[0].cells[0].column_span = 1024;
        table.rows[0].cells[1].column_span = 2047;
        let topology = TableGrid::new(&table).unwrap();
        assert_eq!(topology.visible_cells().len(), 1025);
        assert!(matches!(
            TableBorderGeometry::new(&table, &topology),
            Err(ObjectDiagnosticKind::UnsupportedContent)
        ));
    }

    #[test]
    fn model_style_retention_is_distinct_from_drawing_width_selection() {
        let mut table = grid(&[10.0], &[20.0]);
        table.style.border = Some(border(
            [TableEdgeStyle {
                color: 0,
                ..DEFAULT_EDGE
            }; 4],
        ));
        table.rows[0].cells[0].border = Some(border([
            TableEdgeStyle {
                width: 0.0,
                ..DEFAULT_EDGE
            },
            TableEdgeStyle {
                width: -5.0,
                ..DEFAULT_EDGE
            },
            TableEdgeStyle {
                color: 0x00123456,
                width: 0.25,
                ..DEFAULT_EDGE
            },
            TableEdgeStyle {
                width: 6.0,
                ..DEFAULT_EDGE
            },
        ]));
        let topology = TableGrid::new(&table).unwrap();
        let geometry = TableBorderGeometry::new(&table, &topology).unwrap();
        assert!(!geometry.outline().active());
        let paths = geometry.cell_paths(CellPosition { row: 0, column: 0 });
        assert_eq!(paths.len(), 4);
        assert_eq!(
            paths
                .iter()
                .map(|path| path.paint_width())
                .collect::<Vec<_>>(),
            [None, Some(1.0), Some(1.0), Some(6.0)]
        );
        assert_eq!(paths[2].style.color >> 24, 0);
    }

    #[test]
    fn signed_radius_maxima_do_not_manufacture_rounding() {
        let mut table = grid(&[10.0], &[20.0]);
        table.style.border = Some(border([
            TableEdgeStyle {
                start_radius: -4.0,
                end_radius: -8.0,
                ..DEFAULT_EDGE
            },
            TableEdgeStyle {
                start_radius: -3.0,
                end_radius: -7.0,
                ..DEFAULT_EDGE
            },
            TableEdgeStyle {
                start_radius: -9.0,
                end_radius: -2.0,
                ..DEFAULT_EDGE
            },
            TableEdgeStyle {
                start_radius: -6.0,
                end_radius: -1.0,
                ..DEFAULT_EDGE
            },
        ]));
        let topology = TableGrid::new(&table).unwrap();
        let outline = TableBorderGeometry::new(&table, &topology)
            .unwrap()
            .outline();
        assert_eq!([outline.rx, outline.ry], [-1.0, -2.0]);
        assert!(!outline.rounded());
        assert!(outline.active());
    }
}
