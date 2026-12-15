use super::pdf_operators::{dictionary, number, text_operands};
use lopdf::{Dictionary, Document, Object};

pub(super) fn descendant_font<'a>(pdf: &'a Document, font: &'a Dictionary) -> &'a Dictionary {
    let descendants = font.get(b"DescendantFonts").unwrap().as_array().unwrap();
    dictionary(pdf, &descendants[0])
}

pub(super) fn visit_cids(
    operands: &[Object],
    font: &Dictionary,
    font_size: f64,
    cursor: &mut f64,
    mut visit: impl FnMut(u16, f64),
) {
    for operand in text_operands(operands) {
        if let Object::String(bytes, _) = operand {
            let (cids, remainder) = bytes.as_chunks::<2>();
            assert!(remainder.is_empty(), "incomplete two-byte CID");
            for cid in cids.iter().copied().map(u16::from_be_bytes) {
                visit(cid, *cursor);
                *cursor += cid_width(font, cid) * font_size / 1000.0;
            }
        } else {
            *cursor -= number(operand) * font_size / 1000.0;
        }
    }
}

fn cid_width(font: &Dictionary, cid: u16) -> f64 {
    if let Ok(widths) = font.get(b"W") {
        let widths = widths.as_array().unwrap();
        let mut index = 0;
        while index < widths.len() {
            let first = u16::try_from(widths[index].as_i64().unwrap()).unwrap();
            if let Ok(values) = widths[index + 1].as_array() {
                if let Some(value) = cid
                    .checked_sub(first)
                    .and_then(|index| values.get(usize::from(index)))
                {
                    return number(value);
                }
                index += 2;
            } else {
                let last = u16::try_from(widths[index + 1].as_i64().unwrap()).unwrap();
                if (first..=last).contains(&cid) {
                    return number(&widths[index + 2]);
                }
                index += 3;
            }
        }
    }
    font.get(b"DW").map_or(1000.0, number)
}
