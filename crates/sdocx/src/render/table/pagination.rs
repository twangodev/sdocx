use std::sync::Arc;

use super::{
    CellPosition, ObjectDiagnosticKind, PreparedTable, PreparedTableCell, RenderTheme,
    RichTextTable, TextLayout, TextRenderer, VerticalExclusion, native_add, native_f32_value,
    native_sub,
};
use crate::BoundingBox;

const CHANGE_EPSILON: f64 = 0.001_f32 as f64;
const FLOAT_EPSILON: f64 = f32::EPSILON as f64;

#[derive(Clone, Default)]
pub(super) struct BandList {
    rectangles: Option<Arc<[BoundingBox]>>,
}

/// One cell's projection of ordered padding into line and cursor constraints.
/// Global table bands remain separate because they certify page ownership.
pub(super) struct CellBandConstraints<'a> {
    pub padding_rectangles: Vec<&'a BoundingBox>,
    pub exclusions: Vec<VerticalExclusion>,
    pub height_limit: f32,
    pub width: i32,
}

impl CellBandConstraints<'_> {
    fn spans_width(rect: &BoundingBox, width: i32) -> bool {
        rect.x_min <= 0.0 && rect.x_max >= f64::from(width)
    }

    pub fn intersects_partial_band(&self, layout: &TextLayout) -> bool {
        self.padding_rectangles
            .iter()
            .filter(|rect| !Self::spans_width(rect, self.width))
            .any(|rect| {
                layout
                    .lines
                    .iter()
                    .any(|line| line.bottom > rect.y_min && line.top < rect.y_max)
            })
    }
}

fn padding_spacing_capacity(rectangles: &[&BoundingBox]) -> f32 {
    rectangles.get(1).map_or(f32::MAX, |second| {
        second.y_min as f32 - rectangles[0].y_max as f32
    })
}

impl BandList {
    pub fn new(rectangles: Vec<BoundingBox>) -> Result<Self, ObjectDiagnosticKind> {
        let rectangles = rectangles
            .into_iter()
            .map(|rect| {
                Ok(BoundingBox {
                    x_min: native_f32_value(rect.x_min)?,
                    y_min: native_f32_value(rect.y_min)?,
                    x_max: native_f32_value(rect.x_max)?,
                    y_max: native_f32_value(rect.y_max)?,
                })
            })
            .collect::<Result<Vec<_>, ObjectDiagnosticKind>>()?;
        if rectangles
            .iter()
            .any(|rect| rect.x_max < rect.x_min || rect.y_max < rect.y_min)
        {
            return Err(ObjectDiagnosticKind::InvalidBounds);
        }
        Ok(Self {
            rectangles: (!rectangles.is_empty()).then(|| Arc::from(rectangles)),
        })
    }

    pub fn rectangles(&self) -> &[BoundingBox] {
        self.rectangles.as_deref().unwrap_or_default()
    }

    pub fn padding_rectangles(&self) -> Vec<&BoundingBox> {
        let mut rectangles = self
            .rectangles()
            .iter()
            .filter(|rect| rect.x_min < rect.x_max && rect.y_min < rect.y_max)
            .collect::<Vec<_>>();
        rectangles.sort_by(|left, right| left.y_max.total_cmp(&right.y_max));
        rectangles
    }

    pub fn cell_constraints(&self, width: i32) -> CellBandConstraints<'_> {
        let padding_rectangles = self.padding_rectangles();
        let height_limit = padding_spacing_capacity(&padding_rectangles);
        let exclusions = padding_rectangles
            .iter()
            .filter(|rect| CellBandConstraints::spans_width(rect, width))
            .map(|rect| VerticalExclusion::obstacle(rect.y_min, rect.y_max))
            .collect();
        CellBandConstraints {
            padding_rectangles,
            exclusions,
            height_limit,
            width,
        }
    }

    fn for_row(&self, top: f64) -> Result<Self, ObjectDiagnosticKind> {
        Self::new(
            self.rectangles()
                .iter()
                .filter(|rect| rect.y_min >= top)
                .map(|rect| {
                    Ok(BoundingBox {
                        y_min: native_sub(rect.y_min, top)?,
                        y_max: native_sub(rect.y_max, top)?,
                        ..*rect
                    })
                })
                .collect::<Result<_, ObjectDiagnosticKind>>()?,
        )
    }

    fn same_native(&self, other: &Self) -> bool {
        if std::ptr::eq(self, other) {
            return true;
        }
        let left = self.rectangles();
        let right = other.rectangles();
        if left.len() != right.len() {
            return false;
        }
        let (Some(left), Some(right)) = (left.first(), right.first()) else {
            return false;
        };
        [
            left.x_min as f32 - right.x_min as f32,
            left.y_min as f32 - right.y_min as f32,
            left.x_max as f32 - right.x_max as f32,
            left.y_max as f32 - right.y_max as f32,
        ]
        .into_iter()
        .all(|delta| delta.abs() <= CHANGE_EPSILON as f32)
    }
}

pub(super) fn cold(
    plan: &mut PreparedTable,
    table: &RichTextTable,
    theme: RenderTheme,
    renderer: &TextRenderer<'_>,
) -> Result<(), ObjectDiagnosticKind> {
    let renderer = plan.cell_measurement_renderer(renderer);
    cold_from_row_using(plan, 0, |cell, position| {
        cell.measure(position, table, theme, &renderer)
    })
}

fn cold_from_row_using(
    plan: &mut PreparedTable,
    start: usize,
    mut measure: impl FnMut(&mut PreparedTableCell, CellPosition) -> Result<(), ObjectDiagnosticKind>,
) -> Result<(), ObjectDiagnosticKind> {
    for row_index in start..plan.rows.len() {
        let mut growth = 0.0_f64;
        let mut previous_top_bits = None;
        let mut row_bands = BandList::default();
        for (column, cell) in plan.rows[row_index].cells.iter_mut().enumerate() {
            let top_bits = cell.frame.y_min.to_bits();
            if previous_top_bits != Some(top_bits) {
                row_bands = plan.bands.for_row(cell.frame.y_min)?;
                previous_top_bits = Some(top_bits);
            }
            cell.bands = Some(row_bands.clone());
            measure(
                cell,
                CellPosition {
                    row: row_index,
                    column,
                },
            )?;
            let height = native_sub(cell.frame.y_max, cell.frame.y_min)?;
            growth = growth.max(native_sub(cell.metrics.measured_height, height)?);
        }
        if growth > 0.0 {
            extend_row(plan, row_index, growth)?;
            offset_from_row(plan, row_index + 1, growth)?;
        }
    }
    Ok(())
}

pub(super) fn warm(
    plan: &mut PreparedTable,
    table: &RichTextTable,
    theme: RenderTheme,
    renderer: &TextRenderer<'_>,
) -> Result<(), ObjectDiagnosticKind> {
    let renderer = plan.cell_measurement_renderer(renderer);
    warm_rows_using(plan, table, |plan, row_index| {
        layout_row_using(plan, row_index, table, &renderer, |cell, position| {
            cell.measure(position, table, theme, &renderer)
        })
        .map(|_| ())
    })
}

fn warm_rows_using(
    plan: &mut PreparedTable,
    table: &RichTextTable,
    mut layout: impl FnMut(&mut PreparedTable, usize) -> Result<(), ObjectDiagnosticKind>,
) -> Result<(), ObjectDiagnosticKind> {
    for row_index in 0..plan.rows.len() {
        layout(plan, row_index)?;
        update_positions(plan, row_index, table)?;
        compress_row(plan, row_index)?;
    }
    Ok(())
}

fn update_split(plan: &mut PreparedTable, row_index: usize) -> Result<bool, ObjectDiagnosticKind> {
    let (owner, first) = plan.frame_cell(super::CellPosition {
        row: row_index,
        column: 0,
    })?;
    let bands = plan.bands.for_row(first.frame.y_min)?;
    if first
        .bands
        .as_ref()
        .is_some_and(|cached| cached.same_native(&bands))
    {
        return Ok(false);
    }
    plan.rows[owner.row].cells[owner.column].bands = Some(bands.clone());
    for column in 1..plan.rows[row_index].cells.len() {
        let position = super::CellPosition {
            row: row_index,
            column,
        };
        if plan.topology.frame_owner(position) == Some(position) {
            plan.rows[row_index].cells[column].bands = Some(bands.clone());
        }
    }
    Ok(true)
}

fn first_split(
    plan: &PreparedTable,
    row: usize,
) -> Result<Option<BoundingBox>, ObjectDiagnosticKind> {
    let (_, cell) = plan.frame_cell(super::CellPosition { row, column: 0 })?;
    Ok(cell
        .bands
        .as_ref()
        .and_then(|bands| bands.rectangles().first())
        .copied())
}

fn layout_row_using(
    plan: &mut PreparedTable,
    row_index: usize,
    table: &RichTextTable,
    renderer: &TextRenderer<'_>,
    mut relayout: impl FnMut(&mut PreparedTableCell, CellPosition) -> Result<(), ObjectDiagnosticKind>,
) -> Result<bool, ObjectDiagnosticKind> {
    if update_split(plan, row_index)? {
        adjust_first_line(plan, row_index, table, renderer)?;
    } else {
        if row_index == 0 {
            return Ok(false);
        }
        let minimum = plan.first_line_minimum(row_index, table, renderer)?;
        let pending = plan.rows[row_index].pending_gap;
        if pending > CHANGE_EPSILON {
            let Some(previous) = first_split(plan, row_index - 1)? else {
                return Ok(false);
            };
            let previous_height = native_sub(previous.y_max, previous.y_min)?;
            if minimum > native_sub(pending, previous_height)? {
                return Ok(false);
            }
            plan.rows[row_index].pending_gap = 0.0;
            offset_from_row(plan, row_index, -pending)?;
            return Ok(true);
        }
        let Some(first) = first_split(plan, row_index)? else {
            return Ok(false);
        };
        if native_sub(minimum, first.y_min)? <= FLOAT_EPSILON {
            return Ok(false);
        }
        let displacement = first.y_max;
        offset_from_row(plan, row_index, displacement)?;
        plan.rows[row_index].pending_gap = displacement;
        update_split(plan, row_index)?;
    }
    for column_index in 0..plan.rows[row_index].cells.len() {
        let position = super::CellPosition {
            row: row_index,
            column: column_index,
        };
        if plan.topology.frame_owner(position) == Some(position) {
            relayout(&mut plan.rows[row_index].cells[column_index], position)?;
        }
    }
    Ok(true)
}

fn adjust_first_line(
    plan: &mut PreparedTable,
    row_index: usize,
    table: &RichTextTable,
    renderer: &TextRenderer<'_>,
) -> Result<(), ObjectDiagnosticKind> {
    if row_index == 0 || first_split(plan, row_index)?.is_none() {
        return Ok(());
    }
    let pending = plan.rows[row_index].pending_gap;
    if pending > CHANGE_EPSILON {
        plan.rows[row_index].pending_gap = 0.0;
        offset_from_row(plan, row_index, -pending)?;
        update_split(plan, row_index)?;
    }
    let Some(first) = first_split(plan, row_index)? else {
        return Ok(());
    };
    if native_sub(
        plan.first_line_minimum(row_index, table, renderer)?,
        first.y_min,
    )? > FLOAT_EPSILON
    {
        let displacement = first.y_max;
        offset_from_row(plan, row_index, displacement)?;
        plan.rows[row_index].pending_gap = displacement;
        update_split(plan, row_index)?;
    }
    Ok(())
}

fn update_positions(
    plan: &mut PreparedTable,
    start: usize,
    table: &RichTextTable,
) -> Result<(), ObjectDiagnosticKind> {
    for row_index in start..plan.rows.len() {
        let mut height = 0.0_f64;
        for column in 0..plan.rows[row_index].cells.len() {
            let (_, cell) = plan.frame_cell(super::CellPosition {
                row: row_index,
                column,
            })?;
            height = height.max(cell.metrics.measured_height);
        }
        if height < CHANGE_EPSILON {
            height = f64::from(table.rows[row_index].min_height.unwrap_or(0.0));
        }
        let difference = native_sub(height, plan.row_height(row_index)?)?;
        if difference.abs() > CHANGE_EPSILON {
            extend_row(plan, row_index, difference)?;
            offset_from_row(plan, row_index + 1, difference)?;
        }
    }
    Ok(())
}

fn extend_row(
    plan: &mut PreparedTable,
    row_index: usize,
    displacement: f64,
) -> Result<(), ObjectDiagnosticKind> {
    for cell in &mut plan.rows[row_index].cells {
        cell.frame.y_max = native_add(cell.frame.y_max, displacement)?;
    }
    Ok(())
}

fn offset_from_row(
    plan: &mut PreparedTable,
    start: usize,
    displacement: f64,
) -> Result<(), ObjectDiagnosticKind> {
    let mut pending_actions = vec![(start, displacement)];
    while let Some((start, mut displacement)) = pending_actions.pop() {
        for row_index in start..plan.rows.len() {
            let pending = plan.rows[row_index].pending_gap;
            if pending >= FLOAT_EPSILON {
                if displacement < 0.0 {
                    plan.rows[row_index].pending_gap = 0.0;
                    pending_actions.push((row_index, displacement));
                    pending_actions.push((row_index, -pending));
                    break;
                }
                let remaining = native_sub(pending, displacement)?;
                plan.rows[row_index].pending_gap = remaining;
                if remaining > FLOAT_EPSILON {
                    break;
                }
                displacement = -remaining;
                plan.rows[row_index].pending_gap = 0.0;
            }
            for cell in &mut plan.rows[row_index].cells {
                let old_top = cell.frame.y_min;
                cell.frame.y_min = native_add(old_top, displacement)?;
                cell.frame.y_max = native_add(cell.frame.y_max, displacement)?;
                cell.layout.translate(0.0, cell.frame.y_min - old_top);
            }
        }
    }
    Ok(())
}

fn last_intersect_split(
    plan: &PreparedTable,
    row_index: usize,
) -> Result<Option<BoundingBox>, ObjectDiagnosticKind> {
    let height = plan.row_height(row_index)?;
    let mut selected = None;
    let (_, first) = plan.frame_cell(super::CellPosition {
        row: row_index,
        column: 0,
    })?;
    let Some(bands) = &first.bands else {
        return Ok(None);
    };
    for band in bands.rectangles() {
        if band.y_min > height {
            break;
        }
        selected = Some(*band);
    }
    Ok(selected)
}

fn row_bottom_offset(plan: &PreparedTable, row_index: usize) -> Result<f64, ObjectDiagnosticKind> {
    let Some(band) = last_intersect_split(plan, row_index)?
        .filter(|band| band.x_max > band.x_min && band.y_max > band.y_min)
    else {
        return Ok(0.0);
    };
    let mut last_bottom = 0.0_f64;
    for column in 0..plan.rows[row_index].cells.len() {
        let (_, cell) = plan.frame_cell(super::CellPosition {
            row: row_index,
            column,
        })?;
        if cell.metrics.first_line_height.is_some() {
            last_bottom = last_bottom.max(cell.metrics.last_line_bottom);
        }
    }
    if last_bottom < band.y_min {
        native_sub(
            native_sub(band.y_min, plan.row_height(row_index)?)?,
            plan.half_border,
        )
    } else {
        Ok(0.0)
    }
}

fn compress_row(plan: &mut PreparedTable, row_index: usize) -> Result<(), ObjectDiagnosticKind> {
    let displacement = row_bottom_offset(plan, row_index)?;
    if displacement < 0.0 {
        extend_row(plan, row_index, displacement)?;
        offset_from_row(plan, row_index + 1, displacement)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{grid, prepared};
    use super::*;

    fn bands(values: &[(f64, f64)]) -> BandList {
        BandList::new(
            values
                .iter()
                .map(|&(top, bottom)| BoundingBox {
                    x_min: 0.0,
                    x_max: 1080.0,
                    y_min: top,
                    y_max: bottom,
                })
                .collect(),
        )
        .unwrap()
    }

    fn raw_plan(source: &RichTextTable) -> PreparedTable {
        PreparedTable {
            callback_top: 0.0,
            content_bbox: BoundingBox::default(),
            topology: super::super::TableGrid::new(source).unwrap(),
            rows: super::super::initialize_rows(source, 0.5).unwrap(),
            measured_bbox: BoundingBox::default(),
            min_first_page_height: 0.0,
            constraint: crate::ObjectSpanLayoutConstraint::OverPages,
            bands: BandList::default(),
            half_border: 0.5,
        }
    }

    #[test]
    fn cold_row_growth_preserves_a_subpixel_delta_after_a_skipped_row() {
        let source = grid(&[0.0, 0.0005], &[41.125]);
        let mut plan = raw_plan(&source);
        plan.rows[0].pending_gap = 10.125;
        plan.rows[1].pending_gap = 50.25;
        let mut visited = Vec::new();
        cold_from_row_using(&mut plan, 1, |cell, position| {
            visited.push(position);
            assert_eq!(cell.frame.f32_edges(), [0.5, 0.5, 41.625, 0.5005]);
            cell.metrics.measured_height = f64::from(0.001f32);
            Ok(())
        })
        .unwrap();
        assert_eq!(visited, [CellPosition { row: 1, column: 0 }]);
        assert_eq!(
            plan.rows[0].cells[0].frame.f32_edges(),
            [0.5, 0.5, 41.625, 0.5]
        );
        assert_eq!(
            plan.rows[1].cells[0].frame.f32_edges(),
            [0.5, 0.5, 41.625, 0.501]
        );
        assert_eq!(plan.rows[0].pending_gap, 10.125);
        assert_eq!(plan.rows[1].pending_gap, 50.25);
    }

    #[test]
    fn updating_only_the_second_band_keeps_the_previous_row_cache() {
        let source = grid(&[31.25, 67.75], &[41.125, 83.875, 126.625]);
        let mut plan = raw_plan(&source);
        plan.bands = bands(&[(40.0, 60.0), (150.0, 180.0)]);
        assert!(update_split(&mut plan, 0).unwrap());
        plan.bands = bands(&[(40.0, 60.0), (175.0, 180.0)]);
        assert!(!update_split(&mut plan, 0).unwrap());
        let expected = bands(&[(39.5, 59.5), (149.5, 179.5)]);
        for cell in &plan.rows[0].cells {
            assert_eq!(
                cell.bands.as_ref().unwrap().rectangles(),
                expected.rectangles()
            );
        }
        assert!(plan.rows[1].cells.iter().all(|cell| cell.bands.is_none()));
    }

    #[test]
    fn first_pair_of_nonempty_padding_bands_sets_cell_capacity() {
        let padding = bands(&[(60.0, 75.0), (10.0, 30.0), (100.0, 100.0), (80.0, 90.0)]);
        assert_eq!(padding.cell_constraints(100).height_limit, 30.0);
        assert_eq!(
            BandList::default().cell_constraints(100).height_limit,
            f32::MAX
        );
    }

    #[test]
    fn native_cache_compares_only_count_and_first_complete_rectangle() {
        let old = bands(&[(10.0, 30.0), (50.0, 70.0)]);
        assert!(old.same_native(&old));
        assert!(old.same_native(&bands(&[(10.0, 30.0), (60.0, 90.0)])));
        assert!(!old.same_native(&bands(&[(10.0, 30.0)])));
        let empty = BandList::default();
        assert!(empty.same_native(&empty));
        assert!(!empty.same_native(&empty.clone()));
        let mut wider = old.rectangles().to_vec();
        wider[0].x_max = 1081.0;
        assert!(!old.same_native(&BandList::new(wider).unwrap()));
        let zero = bands(&[(0.0, 30.0)]);
        assert!(zero.same_native(&bands(&[(CHANGE_EPSILON, 30.0)])));
        let beyond_epsilon = f64::from(f32::from_bits(0.001_f32.to_bits() + 1));
        assert!(!zero.same_native(&bands(&[(beyond_epsilon, 30.0)])));
    }

    #[test]
    fn cold_shares_bands_only_for_identical_cell_tops() {
        let mut plan = prepared(&grid(&[100.0], &[200.0; 3]));
        let top = plan.rows[0].cells[0].frame.y_min;
        let after_top = top.next_up();
        assert_eq!(after_top as f32, top as f32);
        plan.rows[0].cells[2].frame.y_min = after_top;
        plan.bands = bands(&[(top, top + 10.0)]);
        cold_from_row_using(&mut plan, 0, |_, _| Ok(())).unwrap();

        let [first, second, third] = plan.rows[0].cells.as_slice() else {
            panic!("expected three cells");
        };
        let first = first.bands.as_ref().unwrap().rectangles();
        let second = second.bands.as_ref().unwrap().rectangles();
        assert_eq!(first.len(), 1);
        assert!(std::ptr::eq(first, second));
        assert!(third.bands.as_ref().unwrap().rectangles().is_empty());
    }

    #[test]
    fn unchanged_first_band_preserves_stale_later_bands() {
        let source = grid(&[100.0], &[200.0]);
        let mut plan = prepared(&source);
        plan.rows[0].cells[0].bands = Some(bands(&[(10.0, 30.0), (50.0, 70.0)]));
        plan.bands = bands(&[(10.5, 30.5), (60.5, 90.5)]);
        assert!(!update_split(&mut plan, 0).unwrap());
        assert_eq!(
            plan.rows[0].cells[0].bands.as_ref().unwrap().rectangles()[1].y_min,
            50.0
        );
    }

    #[test]
    fn positive_offsets_consume_pending_gap_before_moving_frames() {
        for (offset, pending, shift) in [(20.0, 40.0, 0.0), (80.0, 0.0, 20.0)] {
            let mut plan = prepared(&grid(&[100.0; 2], &[200.0]));
            let top = plan.rows[0].cells[0].frame.y_min;
            plan.rows[0].pending_gap = 60.0;
            offset_from_row(&mut plan, 0, offset).unwrap();
            assert_eq!(plan.rows[0].pending_gap, pending);
            assert_eq!(plan.rows[0].cells[0].frame.y_min, top + shift);
            assert_eq!(plan.rows[1].cells[0].frame.y_min, top + 100.0 + shift);
        }
        let mut plan = prepared(&grid(&[100.0; 2], &[200.0]));
        plan.rows[0].pending_gap = 60.0;
        plan.rows[1].pending_gap = 30.0;
        offset_from_row(&mut plan, 0, 80.0).unwrap();
        assert_eq!(plan.rows[0].cells[0].frame.y_min, 20.5);
        assert_eq!(plan.rows[1].cells[0].frame.y_min, 100.5);
        assert_eq!(plan.rows[1].pending_gap, 10.0);
    }

    #[test]
    fn negative_offsets_remove_pending_gap_then_apply_original_shift() {
        let mut source = grid(&[100.0; 2], &[200.0]);
        source.rows[1].cells[0].content.text = "A".into();
        let mut plan = prepared(&source);
        let old_baseline = plan.rows[1].cells[0].layout.lines[0].baseline;
        plan.rows[0].pending_gap = 60.0;
        offset_from_row(&mut plan, 0, -10.0).unwrap();
        assert_eq!(plan.rows[0].pending_gap, 0.0);
        assert_eq!(plan.rows[0].cells[0].frame.y_min, -69.5);
        assert_eq!(plan.rows[1].cells[0].frame.y_min, 30.5);
        assert_eq!(
            plan.rows[1].cells[0].layout.lines[0].baseline,
            old_baseline - 70.0
        );
    }

    #[test]
    fn warm_rows_shrink_from_cached_children_before_later_rows_relayout() {
        let source = grid(&[100.0; 2], &[200.0]);
        let mut plan = prepared(&source);
        plan.rows[0].cells[0].metrics.measured_height = 40.0;
        plan.rows[1].cells[0].metrics.measured_height = 30.0;
        update_positions(&mut plan, 0, &source).unwrap();
        assert_eq!(plan.row_height(0).unwrap(), 40.0);
        assert_eq!(plan.row_height(1).unwrap(), 30.0);
        assert_eq!(plan.rows[1].cells[0].frame.y_min, 40.5);
        let mut minimum = source;
        minimum.rows[1].min_height = Some(12.0);
        plan.rows[1].cells[0].metrics.measured_height = 0.0;
        update_positions(&mut plan, 1, &minimum).unwrap();
        assert_eq!(plan.row_height(1).unwrap(), 12.0);
    }

    #[test]
    fn compression_uses_last_intersecting_band_and_excludes_bottom_margin() {
        for (last_bottom, expected_height) in [(50.0, 79.5), (80.0, 100.0)] {
            let mut plan = prepared(&grid(&[100.0; 2], &[200.0]));
            plan.rows[0].cells[0].bands = Some(bands(&[(80.0, 100.0), (120.0, 140.0)]));
            plan.rows[0].cells[0].metrics.last_line_bottom = last_bottom;
            plan.rows[0].cells[0].metrics.measured_height = 150.0;
            compress_row(&mut plan, 0).unwrap();
            assert_eq!(plan.row_height(0).unwrap(), expected_height);
            assert_eq!(plan.rows[1].cells[0].frame.y_min, expected_height + 0.5);
        }
    }

    #[test]
    fn first_line_relocation_applies_to_later_rows_only() {
        let source = grid(&[100.0; 2], &[200.0]);
        let mut plan = prepared(&source);
        for row in &mut plan.rows {
            row.cells[0].bands = Some(bands(&[(10.0, 30.0)]));
            row.cells[0].metrics.measured_height = 20.0;
        }
        plan.bands = bands(&[(110.5, 130.5)]);
        let fonts = crate::fonts::FontBook::default();
        let renderer =
            TextRenderer::new(super::super::super::text::TextSettings::default(), &fonts);
        adjust_first_line(&mut plan, 0, &source, &renderer).unwrap();
        assert_eq!(plan.rows[0].cells[0].frame.y_min, 0.5);
        adjust_first_line(&mut plan, 1, &source, &renderer).unwrap();
        assert_eq!(plan.rows[1].cells[0].frame.y_min, 130.5);
        assert_eq!(plan.rows[1].pending_gap, 30.0);
    }

    #[test]
    fn unchanged_row_removes_gap_only_when_minimum_fits_previous_band() {
        for (minimum, expected_top, expected_pending) in [(20.0, 60.5, 0.0), (21.0, 100.5, 40.0)] {
            let source = grid(&[100.0; 2], &[200.0]);
            let mut plan = prepared(&source);
            plan.rows[0].cells[0].bands = Some(bands(&[(10.0, 30.0)]));
            plan.rows[1].cells[0].bands = Some(bands(&[(10.0, 30.0)]));
            plan.rows[1].cells[0].metrics.measured_height = minimum;
            plan.rows[1].pending_gap = 40.0;
            plan.bands = bands(&[(110.5, 130.5)]);
            let fonts = crate::fonts::FontBook::default();
            let renderer =
                TextRenderer::new(super::super::super::text::TextSettings::default(), &fonts);
            layout_row_using(&mut plan, 1, &source, &renderer, |_, _| {
                panic!("an unchanged row keeps its measured cell layout")
            })
            .unwrap();
            assert_eq!(plan.rows[1].cells[0].frame.y_min, expected_top);
            assert_eq!(plan.rows[1].pending_gap, expected_pending);
            assert_eq!(
                plan.rows[1].cells[0].bands.as_ref().unwrap().rectangles()[0].y_min,
                10.0
            );
        }
    }

    #[test]
    fn zero_minimum_on_later_row_uses_first_table_row_height() {
        let source = grid(&[100.0, 80.0], &[200.0]);
        let mut plan = prepared(&source);
        plan.rows[0].cells[0].frame.y_max = 10.5;
        plan.rows[1].cells[0].metrics.measured_height = 0.0;
        let fonts = crate::fonts::FontBook::default();
        let renderer =
            TextRenderer::new(super::super::super::text::TextSettings::default(), &fonts);
        assert_eq!(
            plan.first_line_minimum(1, &source, &renderer).unwrap(),
            10.0
        );
    }
}
