#![allow(
    dead_code,
    reason = "Each fixture uses a subset of the record encoders."
)]

pub fn fixed_frame(kind: i16, fixed: &[u8]) -> Vec<u8> {
    frame(kind, &[], fixed, &[])
}

pub fn frame(kind: i16, field_mask: &[u8], fixed: &[u8], flexible: &[u8]) -> Vec<u8> {
    frame_with_masks(kind, &[], field_mask, fixed, flexible)
}

pub fn frame_with_numeric_masks(
    kind: i16,
    properties: u16,
    fields: u32,
    fixed: &[u8],
    flexible: &[u8],
) -> Vec<u8> {
    frame_with_masks(
        kind,
        &properties.to_le_bytes(),
        &fields.to_le_bytes(),
        fixed,
        flexible,
    )
}

pub fn visible_object_frame(kind: i16, fields: &[u8], fixed: &[u8], flexible: &[u8]) -> Vec<u8> {
    let visible = u8::from(kind == 0) << 3;
    frame_with_masks(kind, &[visible], fields, fixed, flexible)
}

pub fn frame_with_masks(
    kind: i16,
    property_mask: &[u8],
    field_mask: &[u8],
    fixed: &[u8],
    flexible: &[u8],
) -> Vec<u8> {
    let flexible_offset = 12 + property_mask.len() + field_mask.len() + fixed.len();
    let size = flexible_offset + flexible.len();
    let mut bytes = Vec::with_capacity(size);
    bytes.extend((size as u32).to_le_bytes());
    bytes.extend(kind.to_le_bytes());
    bytes.extend((flexible_offset as u32).to_le_bytes());
    bytes.push(property_mask.len() as u8);
    bytes.extend(property_mask);
    bytes.push(field_mask.len() as u8);
    bytes.extend(field_mask);
    bytes.extend(fixed);
    bytes.extend(flexible);
    bytes
}

pub fn coordinate_bytes(values: &[f64]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub fn utf16(value: &str) -> Vec<u8> {
    let length = u16::try_from(value.encode_utf16().count()).unwrap();
    let mut bytes = length.to_le_bytes().to_vec();
    bytes.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
    bytes
}

pub fn sized(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().as_slice(), data].concat()
}

pub fn text_object(base: &[u8], common_present: bool, payload: &[u8]) -> Vec<u8> {
    [
        base.to_vec(),
        fixed_frame(6, &[]),
        frame(7, &[u8::from(common_present)], &[], payload),
    ]
    .concat()
}

pub fn single_cell_table(base: &[u8], content: &[u8], width: f32, height: f32) -> Vec<u8> {
    let mut cell = vec![0; 6];
    cell.extend([0_u32, 1, 1, 0].into_iter().flat_map(u32::to_le_bytes));
    cell.extend(
        [0.0_f64, 0.0, f64::from(width), f64::from(height)]
            .into_iter()
            .flat_map(f64::to_le_bytes),
    );
    cell.push(0);
    cell.extend(sized(content));
    let mut row = vec![0; 6];
    row.extend(height.to_le_bytes());
    row.extend([0_u32, 1].into_iter().flat_map(u32::to_le_bytes));
    row.extend(sized(&cell));
    let mut flexible = 1_u32.to_le_bytes().to_vec();
    flexible.extend(width.to_le_bytes());
    flexible.extend(1_u32.to_le_bytes());
    flexible.extend(sized(&row));
    [base.to_vec(), frame(22, &[12], &[], &flexible)].concat()
}
