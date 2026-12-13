//! Retained PDF page lookup, inherited geometry, and content streams.

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId, content::Content};

pub(super) fn obj_dict<'a>(
    doc: &'a Document,
    object: &'a Object,
) -> Result<&'a Dictionary, String> {
    match object {
        Object::Reference(id) => doc
            .get_object(*id)
            .map_err(|e| e.to_string())?
            .as_dict()
            .map_err(|e| e.to_string()),
        Object::Dictionary(d) => Ok(d),
        _ => Err("expected dictionary or indirect reference".into()),
    }
}

pub(super) fn inherited<'a>(
    doc: &'a Document,
    page: &'a Dictionary,
    key: &[u8],
) -> Result<&'a Object, String> {
    inherited_optional(doc, page, key)?
        .ok_or_else(|| format!("missing inherited {:?}", String::from_utf8_lossy(key)))
}

pub(super) fn deref<'a>(doc: &'a Document, mut object: &'a Object) -> Result<&'a Object, String> {
    let mut seen = HashSet::<ObjectId>::new();
    for _ in 0..64 {
        match object {
            Object::Reference(id) => {
                if !seen.insert(*id) {
                    return Err("cycle in indirect object references".into());
                }
                object = doc.get_object(*id).map_err(|e| e.to_string())?;
            }
            _ => return Ok(object),
        }
    }
    Err("indirect object reference depth exceeds 64".into())
}

pub(super) fn inherited_optional<'a>(
    doc: &'a Document,
    mut page: &'a Dictionary,
    key: &[u8],
) -> Result<Option<&'a Object>, String> {
    let mut seen = HashSet::<ObjectId>::new();
    loop {
        if let Ok(value) = page.get(key) {
            return Ok(Some(value));
        }
        let Ok(parent) = page.get(b"Parent") else {
            return Ok(None);
        };
        let Object::Reference(parent_id) = parent else {
            return Err("page Parent must be an indirect reference".into());
        };
        if !seen.insert(*parent_id) {
            return Err("cycle in page Parent chain".into());
        }
        page = obj_dict(doc, parent)?;
    }
}

pub(super) fn rect_value(doc: &Document, value: &Object) -> Result<[f64; 4], String> {
    let arr = deref(doc, value)?.as_array().map_err(|e| e.to_string())?;
    if arr.len() != 4 {
        return Err("page box must have four coordinates".into());
    }
    let mut out = [0.0; 4];
    for (dst, value) in out.iter_mut().zip(arr) {
        let value = deref(doc, value)?;
        *dst = match value {
            Object::Integer(number) => {
                let magnitude = number.unsigned_abs();
                let discarded = (u64::BITS - magnitude.leading_zeros()).saturating_sub(53);
                if discarded > 0 && magnitude & ((1_u64 << discarded) - 1) != 0 {
                    return Err("page box integer cannot be represented exactly as f64".into());
                }
                *number as f64
            }
            Object::Real(number) => f64::from(*number),
            _ => return Err("page box coordinate must be a number".into()),
        };
    }
    if !out.iter().all(|value| value.is_finite()) {
        return Err("page box contains non-finite coordinates".into());
    }
    if out[0] > out[2] {
        out.swap(0, 2);
    }
    if out[1] > out[3] {
        out.swap(1, 3);
    }
    Ok(out)
}

pub(super) fn rect(doc: &Document, page: &Dictionary, key: &[u8]) -> Result<[f64; 4], String> {
    rect_value(doc, inherited(doc, page, key)?)
}

pub(super) fn page_rotation(doc: &Document, page: &Dictionary) -> Result<i64, String> {
    match inherited_optional(doc, page, b"Rotate")? {
        Some(value) => Ok(deref(doc, value)?
            .as_i64()
            .map_err(|e| e.to_string())?
            .rem_euclid(360)),
        None => Ok(0),
    }
}

pub(super) fn page_user_unit(doc: &Document, page: &Dictionary) -> Result<f64, String> {
    match page.get(b"UserUnit") {
        Ok(value) => {
            let value = deref(doc, value)?;
            value
                .as_float()
                .or_else(|_| value.as_i64().map(|n| n as f32))
                .map(|n| n as f64)
                .map_err(|e| e.to_string())
        }
        Err(_) => Ok(1.0),
    }
}

fn effective_crop(doc: &Document, page: &Dictionary) -> Result<[f64; 4], String> {
    let media = rect(doc, page, b"MediaBox")?;
    let crop = match inherited_optional(doc, page, b"CropBox")? {
        Some(value) => rect_value(doc, value)?,
        None => media,
    };
    let r = [
        media[0].max(crop[0]),
        media[1].max(crop[1]),
        media[2].min(crop[2]),
        media[3].min(crop[3]),
    ];
    if r[2] <= r[0] || r[3] <= r[1] {
        return Err("empty effective page box".into());
    }
    Ok(r)
}

#[derive(Clone)]
pub(super) struct PageGeometry {
    pub(super) crop: [f64; 4],
    pub(super) page_to_display: [f64; 6],
    pub(super) display_size: [f64; 2],
    pub(super) user_unit: f64,
}

pub(super) fn page_geometry(doc: &Document, page: &Dictionary) -> Result<PageGeometry, String> {
    let crop @ [left, bottom, right, top] = effective_crop(doc, page)?;
    let unit = page_user_unit(doc, page)?;
    if !unit.is_finite() || unit <= 0.0 {
        return Err("invalid UserUnit".into());
    }
    let width = (right - left) * unit;
    let height = (top - bottom) * unit;
    let (page_to_display, display_size) = match page_rotation(doc, page)? {
        0 => (
            [unit, 0.0, 0.0, unit, -left * unit, -bottom * unit],
            [width, height],
        ),
        90 => (
            [0.0, -unit, unit, 0.0, -bottom * unit, right * unit],
            [height, width],
        ),
        180 => (
            [-unit, 0.0, 0.0, -unit, right * unit, top * unit],
            [width, height],
        ),
        270 => (
            [0.0, unit, -unit, 0.0, top * unit, -left * unit],
            [height, width],
        ),
        _ => return Err("non-quarter-turn page rotation is unsupported".into()),
    };
    Ok(PageGeometry {
        crop,
        page_to_display,
        display_size,
        user_unit: unit,
    })
}

pub(super) fn contents_bytes(doc: &Document, page: &Dictionary) -> Result<Vec<u8>, String> {
    fn append(
        doc: &Document,
        object: &Object,
        out: &mut Vec<u8>,
        depth: usize,
    ) -> Result<(), String> {
        if depth > 64 {
            return Err("page Contents nesting exceeds 64".into());
        }
        match object {
            Object::Reference(id) => append(
                doc,
                doc.get_object(*id).map_err(|e| e.to_string())?,
                out,
                depth + 1,
            ),
            Object::Array(items) => {
                for item in items {
                    append(doc, item, out, depth + 1)?;
                    out.push(b'\n');
                }
                Ok(())
            }
            Object::Stream(stream) => {
                let filters = match stream.dict.get(b"Filter") {
                    Err(_) => Vec::new(),
                    Ok(filter) => match deref(doc, filter)? {
                        Object::Name(name) => vec![name.as_slice()],
                        Object::Array(items) if items.is_empty() => {
                            return Err("empty stream Filter array".into());
                        }
                        Object::Array(items) => items
                            .iter()
                            .map(|item| {
                                deref(doc, item)?
                                    .as_name()
                                    .map_err(|e| format!("invalid stream Filter: {e}"))
                            })
                            .collect::<Result<Vec<_>, _>>()?,
                        _ => return Err("invalid stream Filter".into()),
                    },
                };
                if filters.first() == Some(&b"ASCIIHexDecode".as_slice()) {
                    // This ceiling applies to ASCIIHex streams and their Flate output;
                    // it is not a global limit on other page content filters.
                    const MAX_DECODED_CONTENT: usize = 64 * 1024 * 1024;
                    let mut decoded = Vec::new();
                    let mut high = None;
                    for &byte in &stream.content {
                        if byte == b'>' {
                            break;
                        }
                        if matches!(byte, 0 | 9 | 10 | 12 | 13 | 32) {
                            continue;
                        }
                        let digit = (byte as char)
                            .to_digit(16)
                            .ok_or("invalid ASCIIHexDecode content")?
                            as u8;
                        if let Some(first) = high.take() {
                            if decoded.len() == MAX_DECODED_CONTENT {
                                return Err("decoded page content exceeds 64 MiB".into());
                            }
                            decoded.push(first << 4 | digit);
                        } else {
                            high = Some(digit);
                        }
                    }
                    // Accept EOF without the end marker, as PDFium and MuPDF do.
                    if let Some(first) = high {
                        if decoded.len() == MAX_DECODED_CONTENT {
                            return Err("decoded page content exceeds 64 MiB".into());
                        }
                        decoded.push(first << 4);
                    }
                    match filters.as_slice() {
                        [_] => {
                            if out.len().saturating_add(decoded.len()) > MAX_DECODED_CONTENT {
                                return Err("decoded page content exceeds 64 MiB".into());
                            }
                            out.extend(decoded);
                        }
                        [_, b"FlateDecode"] => {
                            // Predictors and other parameters require their own decoding;
                            // reject them rather than interpreting the content incorrectly.
                            if let Ok(params) = stream.dict.get(b"DecodeParms") {
                                let params = deref(doc, params)?;
                                match params {
                                    Object::Null => {}
                                    Object::Array(items) if items.len() == 2 => {
                                        match deref(doc, &items[0])? {
                                            Object::Null => {}
                                            Object::Dictionary(dict) if dict.is_empty() => {}
                                            _ => {
                                                return Err(
                                                    "unsupported ASCIIHex DecodeParms".into()
                                                );
                                            }
                                        }
                                        match deref(doc, &items[1])? {
                                            Object::Null => {}
                                            Object::Dictionary(dict) => {
                                                if let Ok(predictor) = dict.get(b"Predictor")
                                                    && deref(doc, predictor)?.as_i64().ok()
                                                        != Some(1)
                                                {
                                                    return Err(
                                                        "unsupported Flate predictor".into()
                                                    );
                                                }
                                            }
                                            _ => return Err("unsupported Flate DecodeParms".into()),
                                        }
                                    }
                                    _ => {
                                        return Err("unsupported ASCIIHex/Flate DecodeParms".into());
                                    }
                                }
                            }
                            let mut decoder = flate2::Decompress::new(true);
                            let mut plain = Vec::new();
                            let mut buffer = [0u8; 8192];
                            loop {
                                let input_offset = decoder.total_in() as usize;
                                let previous_out = decoder.total_out();
                                let status = decoder
                                    .decompress(
                                        &decoded[input_offset..],
                                        &mut buffer,
                                        flate2::FlushDecompress::Finish,
                                    )
                                    .map_err(|e| e.to_string())?;
                                let produced = (decoder.total_out() - previous_out) as usize;
                                if out
                                    .len()
                                    .saturating_add(plain.len())
                                    .saturating_add(produced)
                                    > MAX_DECODED_CONTENT
                                {
                                    return Err("decoded page content exceeds 64 MiB".into());
                                }
                                plain.extend_from_slice(&buffer[..produced]);
                                if status == flate2::Status::StreamEnd {
                                    break;
                                }
                                if produced == 0 && decoder.total_in() as usize == input_offset {
                                    return Err("incomplete FlateDecode content".into());
                                }
                            }
                            out.extend(plain);
                        }
                        _ => return Err("unsupported ASCIIHexDecode filter chain".into()),
                    }
                } else {
                    if !filters.is_empty() {
                        // lopdf cannot resolve indirect filters or per-filter parameters.
                        if stream.filters().is_err() {
                            return Err("unsupported indirect stream Filter".into());
                        }
                        if let Ok(params) = stream.dict.get(b"DecodeParms") {
                            match params {
                                Object::Null => {}
                                Object::Array(items)
                                    if items.len() == filters.len()
                                        && items.iter().zip(&filters).all(|(item, filter)| {
                                            match item {
                                                Object::Null => true,
                                                Object::Dictionary(dict) => {
                                                    dict.is_empty()
                                                        || (matches!(
                                                            *filter,
                                                            b"FlateDecode" | b"LZWDecode"
                                                        ) && dict.iter().all(|(key, value)| {
                                                            match (
                                                                key.as_slice(),
                                                                value.as_i64().ok(),
                                                            ) {
                                                                (b"Predictor", Some(1)) => true,
                                                                (b"EarlyChange", Some(1))
                                                                    if *filter == b"LZWDecode" =>
                                                                {
                                                                    true
                                                                }
                                                                (
                                                                    b"Colors" | b"Columns",
                                                                    Some(n),
                                                                ) => n > 0,
                                                                (
                                                                    b"BitsPerComponent",
                                                                    Some(1 | 2 | 4 | 8 | 16),
                                                                ) => true,
                                                                _ => false,
                                                            }
                                                        }))
                                                }
                                                _ => false,
                                            }
                                        }) => {}
                                Object::Dictionary(dict)
                                    if !dict.iter().any(|(_, value)| {
                                        matches!(value, Object::Reference(_))
                                    }) => {}
                                _ => return Err("unsupported stream DecodeParms".into()),
                            }
                        }
                    }
                    out.extend(stream.decompressed_content().map_err(|e| e.to_string())?);
                }
                Ok(())
            }
            other => Err(format!("unsupported page Contents object: {other:?}")),
        }
    }
    let mut out = Vec::new();
    if let Ok(contents) = page.get(b"Contents")
        && !matches!(deref(doc, contents)?, Object::Null)
    {
        append(doc, contents, &mut out, 0)?;
    }
    Ok(out)
}

/// Guard the page caller from residual transforms/clips. Close unmatched q
/// operators at page end; reject unmatched Q because its semantics are invalid.
pub(super) fn source_graphics_state_depth(bytes: &[u8]) -> Result<usize, String> {
    let decoded =
        Content::decode(bytes).map_err(|e| format!("cannot parse source page content: {e}"))?;
    let mut depth = 0usize;
    for op in &decoded.operations {
        match op.operator.as_str() {
            "q" => {
                depth = depth
                    .checked_add(1)
                    .ok_or("graphics-state depth overflow")?
            }
            "Q" if depth == 0 => return Err("source page content has unmatched Q".into()),
            "Q" => depth -= 1,
            _ => {}
        }
    }
    Ok(depth)
}

pub(super) fn content_items(doc: &Document, object: &Object) -> Result<Vec<Object>, String> {
    fn flatten(doc: &Document, object: &Object, depth: usize) -> Result<Vec<Object>, String> {
        if depth > 64 {
            return Err("page Contents nesting exceeds 64".into());
        }
        match object {
            Object::Reference(id) => match doc.get_object(*id).map_err(|e| e.to_string())? {
                Object::Stream(_) => Ok(vec![Object::Reference(*id)]),
                Object::Array(items) => items.iter().try_fold(Vec::new(), |mut out, item| {
                    out.extend(flatten(doc, item, depth + 1)?);
                    Ok(out)
                }),
                _ => Err("Contents reference is not a stream or array".into()),
            },
            Object::Array(items) => items.iter().try_fold(Vec::new(), |mut out, item| {
                out.extend(flatten(doc, item, depth + 1)?);
                Ok(out)
            }),
            Object::Stream(_) => Err("page Contents stream must be indirect".into()),
            _ => Err("invalid page Contents object".into()),
        }
    }
    if matches!(deref(doc, object)?, Object::Null) {
        Ok(Vec::new())
    } else {
        flatten(doc, object, 0)
    }
}

/// Keep ordered page numbers and the page boundaries used when cloning objects.
pub(super) struct ParsedPdf {
    pub(super) doc: Document,
    pub(super) pages: std::collections::BTreeMap<u32, ObjectId>,
    pub(super) page_ids: HashSet<ObjectId>,
}

impl ParsedPdf {
    pub(super) fn new(doc: Document) -> Self {
        let pages = doc.get_pages();
        let page_ids = pages.values().copied().collect();
        Self {
            doc,
            pages,
            page_ids,
        }
    }
}

/// Map a full-note SDK overlay PDF page to one measured imported source surface.
pub(super) fn imported_overlay_placement(
    geometry: &PageGeometry,
    note_size: [f64; 2],
    note_offset: f64,
    overlay_pdf_units_per_note_unit: f64,
) -> Result<[f64; 6], String> {
    let overlay_to_display = note_canvas_to_physical_affine(
        note_size,
        note_offset,
        geometry.display_size,
        overlay_pdf_units_per_note_unit,
    )?;
    let display_to_source = compose_affine(
        invert_affine(geometry.page_to_display).ok_or("source display transform is singular")?,
        overlay_to_display,
    );
    if !display_to_source.iter().all(|value| value.is_finite()) {
        return Err("imported overlay matrix is non-finite".into());
    }
    Ok(display_to_source)
}

/// Convert full-note SDK PDF coordinates to one physical output surface while
/// preserving the native note offset and width-derived scale.
pub(super) fn note_canvas_to_physical_affine(
    note_size: [f64; 2],
    note_offset: f64,
    physical_surface: [f64; 2],
    overlay_pdf_units_per_note_unit: f64,
) -> Result<[f64; 6], String> {
    if !note_size
        .iter()
        .chain(physical_surface.iter())
        .chain(std::iter::once(&note_offset))
        .chain(std::iter::once(&overlay_pdf_units_per_note_unit))
        .all(|value| value.is_finite())
        || note_size.iter().any(|value| *value <= 0.0)
        || physical_surface.iter().any(|value| *value <= 0.0)
        || note_offset < 0.0
        || note_offset >= note_size[1]
        || overlay_pdf_units_per_note_unit <= 0.0
    {
        return Err("note and physical surface geometry must be finite and positive".into());
    }
    let scale = physical_surface[0] / note_size[0];
    let pdf_scale = scale / overlay_pdf_units_per_note_unit;
    let translation_y = physical_surface[1] - scale * (note_size[1] - note_offset);
    let matrix = [pdf_scale, 0.0, 0.0, pdf_scale, 0.0, translation_y];
    if matrix.iter().all(|value| value.is_finite()) {
        Ok(matrix)
    } else {
        Err("note-to-surface transform is non-finite".into())
    }
}

fn invert_affine(m: [f64; 6]) -> Option<[f64; 6]> {
    let det = m[0] * m[3] - m[1] * m[2];
    if !det.is_finite() || det == 0.0 {
        return None;
    }
    let a = m[3] / det;
    let b = -m[1] / det;
    let c = -m[2] / det;
    let d = m[0] / det;
    Some([a, b, c, d, -(a * m[4] + c * m[5]), -(b * m[4] + d * m[5])])
}

fn compose_affine(a: [f64; 6], b: [f64; 6]) -> [f64; 6] {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_filter_is_not_treated_as_plain_content() {
        let stream = lopdf::Stream::new(
            lopdf::dictionary! { "Filter" => lopdf::Object::Integer(7) },
            b"q Q\n".to_vec(),
        );
        let page = lopdf::dictionary! { "Contents" => lopdf::Object::Stream(stream) };
        assert!(contents_bytes(&lopdf::Document::new(), &page).is_err());
    }

    #[test]
    fn unsupported_filter_metadata_is_not_silently_ignored() {
        let mut doc = lopdf::Document::new();
        let filter = doc.add_object(lopdf::Object::Name(b"FlateDecode".to_vec()));
        let params = doc.add_object(lopdf::Object::Dictionary(lopdf::dictionary! {
            "Predictor" => 2
        }));
        let dictionaries = [
            lopdf::dictionary! { "Filter" => lopdf::Object::Array(vec![]) },
            lopdf::dictionary! { "Filter" => lopdf::Object::Reference(filter) },
            lopdf::dictionary! { "Filter" => "FlateDecode", "DecodeParms" => lopdf::Object::Reference(params) },
            lopdf::dictionary! { "Filter" => "FlateDecode", "DecodeParms" => lopdf::Object::Array(vec![lopdf::Object::Null, lopdf::Object::Null]) },
            lopdf::dictionary! { "Filter" => "FlateDecode", "DecodeParms" => lopdf::Object::Dictionary(lopdf::dictionary! { "Predictor" => lopdf::Object::Reference(params) }) },
        ];
        for dict in dictionaries {
            let page = lopdf::dictionary! { "Contents" => lopdf::Object::Stream(lopdf::Stream::new(dict, b"q Q\n".to_vec())) };
            assert!(contents_bytes(&doc, &page).is_err());
        }
    }

    #[test]
    fn nonhex_default_parameter_arrays_are_accepted() {
        use std::io::Write;
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(b"q Q\n").unwrap();
        let compressed = encoder.finish().unwrap();
        for params in [
            lopdf::Object::Null,
            lopdf::Object::Dictionary(lopdf::dictionary! {}),
        ] {
            let dict = lopdf::dictionary! { "Filter" => lopdf::Object::Array(vec![lopdf::Object::Name(b"FlateDecode".to_vec())]), "DecodeParms" => lopdf::Object::Array(vec![params]) };
            let page = lopdf::dictionary! { "Contents" => lopdf::Object::Stream(lopdf::Stream::new(dict, compressed.clone())) };
            assert_eq!(
                contents_bytes(&lopdf::Document::new(), &page).unwrap(),
                b"q Q\n"
            );
        }
    }

    #[test]
    fn ascii_hex_flate_expansion_is_bounded() {
        use std::io::Write;
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        for _ in 0..8192 {
            encoder.write_all(&[b' '; 8192]).unwrap();
        }
        encoder.write_all(b" ").unwrap();
        let encoded = format!(
            "{}>",
            encoder
                .finish()
                .unwrap()
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<String>()
        );
        let stream = lopdf::Stream::new(
            lopdf::dictionary! { "Filter" => lopdf::Object::Array(vec![lopdf::Object::Name(b"ASCIIHexDecode".to_vec()), lopdf::Object::Name(b"FlateDecode".to_vec())]) },
            encoded.into_bytes(),
        );
        let page = lopdf::dictionary! { "Contents" => lopdf::Object::Stream(stream) };
        assert_eq!(
            contents_bytes(&lopdf::Document::new(), &page).unwrap_err(),
            "decoded page content exceeds 64 MiB"
        );
    }
}
