#[path = "pdf_objects.rs"]
mod pdf_objects;

#[path = "pdf_cid.rs"]
mod pdf_cid;

use super::pdf_operators::{self, compose, dictionary, matrix, number};
use lopdf::{Object, content::Content};
use pdf_cid::{descendant_font, visit_cids};
use rustybuzz::ttf_parser::{Face, GlyphId, OutlineBuilder};
use svgtypes::Transform;

#[derive(Default, Debug, PartialEq)]
pub(super) struct Outline(pub(super) Vec<(u8, Vec<u32>)>);

impl Outline {
    fn push(&mut self, kind: u8, coordinates: &[f32]) {
        self.0.push((
            kind,
            coordinates.iter().map(|value| value.to_bits()).collect(),
        ));
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.push(0, &[x, y]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.push(1, &[x, y]);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.push(2, &[x1, y1, x, y]);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.push(3, &[x1, y1, x2, y2, x, y]);
    }
    fn close(&mut self) {
        self.push(4, &[]);
    }
}

pub(super) fn outline(face: &Face<'_>, id: u16) -> Outline {
    let mut outline = Outline::default();
    face.outline_glyph(GlyphId(id), &mut outline).unwrap();
    outline
}

fn stream(pdf: &lopdf::Document, object: &Object) -> Vec<u8> {
    let stream = pdf.dereference(object).unwrap().1.as_stream().unwrap();
    stream
        .decompressed_content()
        .unwrap_or_else(|_| stream.content.clone())
}

fn cid_to_gid(pdf: &lopdf::Document, mapping: &Object) -> impl Fn(u16) -> GlyphId {
    let mapping = match mapping.as_name() {
        Ok(name) => {
            assert_eq!(name, b"Identity");
            None
        }
        Err(_) => Some(stream(pdf, mapping)),
    };
    move |cid| {
        let gid = mapping.as_ref().map_or(cid, |mapping| {
            let offset = usize::from(cid) * 2;
            u16::from_be_bytes(mapping[offset..offset + 2].try_into().unwrap())
        });
        GlyphId(gid)
    }
}

#[derive(Debug)]
pub(super) struct Glyph {
    pub(super) outline: Outline,
    pub(super) advance: u16,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) operation: usize,
    pub(super) clips: usize,
    pub(super) basis: [f64; 4],
}

pub(super) fn glyphs(bytes: &[u8]) -> Vec<Glyph> {
    glyphs_on_page(bytes, 1)
}

pub(super) fn glyphs_on_page(bytes: &[u8], page_number: u32) -> Vec<Glyph> {
    glyphs_at_dpi(bytes, page_number, 96.0)
}

pub(super) fn glyphs_at_dpi(bytes: &[u8], page_number: u32, dpi: f64) -> Vec<Glyph> {
    let pdf = lopdf::Document::load_mem(bytes).unwrap();
    let page_id = pdf.get_pages()[&page_number];
    let page = pdf.get_dictionary(page_id).unwrap();
    let height = number(&page.get(b"MediaBox").unwrap().as_array().unwrap()[3]);
    let scale = dpi / 72.0;
    let fonts = pdf.get_page_fonts(page_id).unwrap();
    let content = Content::decode(&pdf.get_page_content(page_id).unwrap()).unwrap();
    let mut result = Vec::new();
    let mut ctm = Transform::default();
    let mut stack = Vec::new();
    let mut tm = Transform::default();
    let mut font_name: &[u8] = &[];
    let mut font_size = 0.0;
    let mut cursor = 0.0;
    let mut clips = 0;
    for (operation_index, operation) in content.operations.iter().enumerate() {
        match operation.operator.as_str() {
            "q" => stack.push((ctm, clips)),
            "Q" => (ctm, clips) = stack.pop().unwrap(),
            "W" | "W*" => clips += 1,
            "cm" => ctm = compose(ctm, matrix(&operation.operands)),
            "Tm" => {
                tm = matrix(&operation.operands);
                cursor = 0.0;
            }
            "Tf" => {
                font_name = operation.operands[0].as_name().unwrap();
                font_size = number(&operation.operands[1]);
            }
            "Tj" | "TJ" => {
                let font = descendant_font(&pdf, fonts[font_name]);
                let descriptor = dictionary(&pdf, font.get(b"FontDescriptor").unwrap());
                let data = stream(&pdf, descriptor.get(b"FontFile2").unwrap());
                let face = Face::parse(&data, 0).unwrap();
                assert_eq!(face.units_per_em(), 2048);
                let glyph_id = cid_to_gid(&pdf, font.get(b"CIDToGIDMap").unwrap());
                let transform = compose(ctm, tm);
                let basis = [
                    transform.a * scale,
                    -transform.b * scale,
                    transform.c * scale,
                    -transform.d * scale,
                ];
                visit_cids(
                    &operation.operands,
                    font,
                    font_size,
                    &mut cursor,
                    |cid, offset| {
                        let gid = glyph_id(cid);
                        let mut shape = Outline::default();
                        if face.outline_glyph(gid, &mut shape).is_some() {
                            result.push(Glyph {
                                outline: shape,
                                advance: face.glyph_hor_advance(gid).unwrap(),
                                x: (transform.e + transform.a * offset) * scale,
                                y: (height - transform.f - transform.b * offset) * scale,
                                operation: operation_index,
                                clips,
                                basis,
                            });
                        }
                    },
                );
            }
            _ => {}
        }
    }
    assert!(!pdf_objects::has_image_stream(&pdf));
    result
}
