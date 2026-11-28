use sdocx::{BoundingBox, RichTextBox, RichTextTable, RichTextTableCell, RichTextTableRow};

pub(crate) fn single_cell_table(
    bbox: BoundingBox,
    column_width: f32,
    row_height: f32,
    content: RichTextBox,
) -> RichTextTable {
    RichTextTable {
        style: serde_json::from_str(
            r#"{"heading_column_enabled":false,"heading_row_enabled":false,
                "max_height_enabled":false,"metadata":{"property_mask":[],
                "field_mask":[],"fixed_trailing_data":[],"flexible_trailing_data":[]}}"#,
        )
        .unwrap(),
        bbox,
        rotation_degrees: None,
        column_widths: vec![column_width],
        rows: vec![RichTextTableRow {
            max_height: None,
            min_height: None,
            metadata: Default::default(),
            index: 0,
            height: row_height,
            cells: vec![RichTextTableCell {
                border: None,
                metadata: Default::default(),
                column_index: 0,
                row_span: 1,
                column_span: 1,
                background_color: 0,
                has_own_background_color: false,
                bbox,
                editable: false,
                content,
            }],
        }],
    }
}
