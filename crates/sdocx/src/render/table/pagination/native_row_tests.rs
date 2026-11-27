use super::super::capture_provenance::CaptureProvenance;
use super::super::native_geometry_tests::HeightLimit;
use super::super::{CellPosition, TableGrid, initialize_rows, tests::grid};
use super::*;
use crate::ObjectSpanLayoutConstraint;
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
struct Capture {
    #[serde(flatten)]
    provenance: CaptureProvenance,
    update_rows_address: String,
    measured_height_address: String,
    measurement_inputs: String,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    height_limit: Option<HeightLimit>,
    heights: Vec<f32>,
    widths: Vec<f32>,
    spans: Vec<[u32; 2]>,
    frame_owners: Vec<usize>,
    minima: Vec<f32>,
    maxima: Vec<f32>,
    measured_heights: Vec<Option<f32>>,
    start: usize,
    pending_gaps: Vec<f32>,
    initial_frames: Vec<[f32; 4]>,
    frames: Vec<[f32; 4]>,
    cached_frames: Vec<[f32; 4]>,
    final_pending_gaps: Vec<f32>,
}

fn frame_bits(rows: &[super::super::PreparedTableRow]) -> Vec<[u32; 4]> {
    rows.iter()
        .flat_map(|row| &row.cells)
        .map(|cell| {
            let frame = cell.frame;
            [frame.x_min, frame.y_min, frame.x_max, frame.y_max]
                .map(|coordinate| (coordinate as f32).to_bits())
        })
        .collect()
}

#[test]
fn native_warm_row_sizing_uses_owner_measurements() {
    let bytes = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../conformance/table-warm-rows.json"
    ));
    assert_eq!(
        format!("{:x}", Sha256::digest(bytes)),
        "fc01a44d106fb82a4810c0ea78dff1411a28a7a41370387163055cdda9193c92"
    );
    let capture: Capture = serde_json::from_slice(bytes).unwrap();
    capture.provenance.assert_matches();
    assert_eq!(capture.update_rows_address, "0xaecf4");
    assert_eq!(capture.measured_height_address, "0xd3b78");
    assert_eq!(
        capture.measurement_inputs,
        "supplied cached heights or null layouts, not native text shaping"
    );
    assert_eq!(capture.cases.len(), 158);
    let mut cells = 0;
    for case in capture.cases {
        let mut source = grid(&case.heights, &case.widths);
        if let Some(limit) = &case.height_limit {
            limit.apply(&mut source);
        }
        let columns = case.widths.len();
        for (cell, span) in source
            .rows
            .iter_mut()
            .flat_map(|row| &mut row.cells)
            .zip(case.spans)
        {
            [cell.row_span, cell.column_span] = span;
        }
        for ((row, minimum), maximum) in source.rows.iter_mut().zip(case.minima).zip(case.maxima) {
            row.min_height = Some(minimum);
            row.max_height = Some(maximum);
        }
        let topology = TableGrid::new(&source).unwrap();
        let owners: Vec<_> = (0..source.rows.len() * columns)
            .map(|slot| {
                let owner = topology
                    .frame_owner(CellPosition {
                        row: slot / columns,
                        column: slot % columns,
                    })
                    .unwrap();
                owner.row * columns + owner.column
            })
            .collect();
        assert_eq!(owners, case.frame_owners, "{}, owners", case.name);
        let mut rows = initialize_rows(&source, 0.5).unwrap();
        assert_eq!(
            frame_bits(&rows),
            case.initial_frames
                .iter()
                .map(|frame| frame.map(f32::to_bits))
                .collect::<Vec<_>>(),
            "{}, initialization",
            case.name
        );
        for (cell, height) in rows
            .iter_mut()
            .flat_map(|row| &mut row.cells)
            .zip(case.measured_heights)
        {
            cell.metrics.measured_height = f64::from(height.unwrap_or(0.0));
        }
        assert_eq!(
            rows.len(),
            case.pending_gaps.len(),
            "{}: row gap inputs",
            case.name
        );
        for (row, &gap) in rows.iter_mut().zip(&case.pending_gaps) {
            row.pending_gap = f64::from(gap);
        }
        let mut plan = PreparedTable {
            callback_top: 0.0,
            content_bbox: BoundingBox::default(),
            topology,
            measured_bbox: BoundingBox {
                x_min: 0.0,
                y_min: 0.0,
                x_max: 0.0,
                y_max: 0.0,
            },
            rows,
            min_first_page_height: 0.0,
            constraint: ObjectSpanLayoutConstraint::OverPages,
            bands: BandList::default(),
            half_border: 0.5,
        };
        update_positions(&mut plan, case.start, &source).unwrap();
        let actual = frame_bits(&plan.rows);
        for expected in [case.frames, case.cached_frames] {
            assert_eq!(
                actual,
                expected
                    .iter()
                    .map(|frame| frame.map(f32::to_bits))
                    .collect::<Vec<_>>(),
                "{}, updated frames",
                case.name
            );
        }
        assert_eq!(
            plan.rows
                .into_iter()
                .map(|row| row.pending_gap)
                .map(|gap| (gap as f32).to_bits())
                .collect::<Vec<_>>(),
            case.final_pending_gaps
                .into_iter()
                .map(f32::to_bits)
                .collect::<Vec<_>>(),
            "{}, pending gaps",
            case.name
        );
        cells += actual.len();
    }
    assert_eq!(cells, 1285);
}
