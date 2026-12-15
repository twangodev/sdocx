use sdocx::{
    BoundingBox, Color, Document, ObjectType, Page, ParseLimits, RenderOptions, StoredObject,
    Stroke, render_document_svg,
};

pub(super) const SAVED_ARGB: u32 = 0x8024a0d8;
pub(super) const ALTERNATE_ARGB: u32 = 0x40f130a0;
pub(super) const ZERO_ALPHA_ARGB: u32 = 0x0024a0d8;

const POINT_DELTAS: std::ops::Range<usize> = 173..985;

pub(super) fn saved_payload() -> Vec<u8> {
    include_bytes!("../fixtures/native/itest_pens/old_pencil/serialized-stroke.payload").to_vec()
}

// These offsets refer to the original saved layout. Apply edits before resizing the payload.
pub(super) fn payload_at_size(size: f32) -> Vec<u8> {
    let mut payload = saved_payload();
    for offset in [2631, 2639] {
        let field = &mut payload[offset..offset + 4];
        assert_eq!(&*field, &9.1168_f32.to_le_bytes());
        field.copy_from_slice(&size.to_le_bytes());
    }
    payload
}

pub(super) fn set_saved_payload_color(payload: &mut [u8], argb: u32) {
    const COLOR: std::ops::Range<usize> = 2627..2631;
    payload[COLOR].copy_from_slice(&argb.to_le_bytes());
}

pub(super) fn saved_point_deltas_mut(payload: &mut [u8]) -> impl Iterator<Item = &mut [u8; 4]> {
    payload[POINT_DELTAS].as_chunks_mut::<4>().0.iter_mut()
}

pub(super) fn reflect_saved_payload_x(payload: &mut [u8]) {
    for delta in saved_point_deltas_mut(payload) {
        delta[1] ^= 0x80;
    }
}

pub(super) fn set_saved_payload_dot_delta(payload: &mut [u8], x_delta: u16) {
    let deltas = &mut payload[POINT_DELTAS];
    deltas.fill(0);
    deltas[..2].copy_from_slice(&x_delta.to_le_bytes());
}

pub(super) fn set_saved_payload_constant_pressure(payload: &mut [u8], pressure: f32) {
    payload[985..989].copy_from_slice(&pressure.to_le_bytes());
    payload[989..1395].fill(0);
}

pub(super) fn saved_stroke(argb: u32) -> Stroke {
    let mut payload = saved_payload();
    set_saved_payload_color(&mut payload, argb);
    decode_stroke(&payload)
}

pub(super) fn decode_stroke(payload: &[u8]) -> Stroke {
    let object = StoredObject {
        object_type: ObjectType::Stroke,
        declared_size: (payload.len() + 32) as u32,
        payload_offset: 0,
        payload_size: payload.len(),
        integrity_trailer: [0; 32],
        children: vec![],
    };
    object
        .decode_stroke(payload, &ParseLimits::default())
        .unwrap()
}

pub(super) fn white_page(stroke: Stroke) -> Document {
    Document {
        pages: vec![Page {
            uuid: "test".into(),
            width: 1920,
            height: 1080,
            objects: vec![stroke.into()],
            background_color: Some(Color {
                r: 255,
                g: 255,
                b: 255,
            }),
            content_bbox: BoundingBox::default(),
            template: None,
            background: Default::default(),
        }],
        metadata: Default::default(),
    }
}

pub(super) fn svg(doc: &Document, opt: &RenderOptions) -> String {
    render_document_svg(doc, opt).remove(0).svg
}
