//! Private source-preserving PDF paper grafting and SingleX planning support.

#[path = "paper/assembly/graph_import.rs"]
mod graph_import;
mod segments;
mod selection;
#[path = "paper/assembly/tagged_output.rs"]
mod tagged_output;

use graph_import::{GraphCloner, SourceImport};
use std::collections::{HashMap, HashSet};
use tagged_output::{TaggedOutput, TaggedOverlay};

use crate::render::ContinuousBodyQuerySnapshot;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, content::Content, dictionary};

use crate::{ArchiveResourceError, DocumentMetadata, PdfPaperRecord, PdfPaperRectangle};

fn obj_dict<'a>(doc: &'a Document, object: &'a Object) -> Result<&'a Dictionary, String> {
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

fn inherited<'a>(
    doc: &'a Document,
    page: &'a Dictionary,
    key: &[u8],
) -> Result<&'a Object, String> {
    inherited_optional(doc, page, key)?
        .ok_or_else(|| format!("missing inherited {:?}", String::from_utf8_lossy(key)))
}

fn deref<'a>(doc: &'a Document, mut object: &'a Object) -> Result<&'a Object, String> {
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

fn inherited_optional<'a>(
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

fn rect_value(doc: &Document, value: &Object) -> Result<[f64; 4], String> {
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

fn rect(doc: &Document, page: &Dictionary, key: &[u8]) -> Result<[f64; 4], String> {
    rect_value(doc, inherited(doc, page, key)?)
}

fn page_rotation(doc: &Document, page: &Dictionary) -> Result<i64, String> {
    match inherited_optional(doc, page, b"Rotate")? {
        Some(value) => Ok(deref(doc, value)?
            .as_i64()
            .map_err(|e| e.to_string())?
            .rem_euclid(360)),
        None => Ok(0),
    }
}

fn page_user_unit(doc: &Document, page: &Dictionary) -> Result<f64, String> {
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
struct PageGeometry {
    crop: [f64; 4],
    page_to_display: [f64; 6],
    display_size: [f64; 2],
    user_unit: f64,
}

fn page_geometry(doc: &Document, page: &Dictionary) -> Result<PageGeometry, String> {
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

fn contents_bytes(doc: &Document, page: &Dictionary) -> Result<Vec<u8>, String> {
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
fn source_graphics_state_depth(bytes: &[u8]) -> Result<usize, String> {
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

fn content_items(doc: &Document, object: &Object) -> Result<Vec<Object>, String> {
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

fn form_number(value: f64) -> Result<Object, String> {
    if value.fract() == 0.0 && value >= i64::MIN as f64 && value < -(i64::MIN as f64) {
        Ok(Object::Integer(value as i64))
    } else {
        let real = value as f32;
        if !real.is_finite() {
            return Err("overlay Form coordinate exceeds finite f32 range".into());
        }
        if value != 0.0 && real == 0.0 {
            return Err("overlay Form coordinate underflows f32 range".into());
        }
        if f64::from(real) < i64::MIN as f64 || f64::from(real) >= -(i64::MIN as f64) {
            return Err("overlay Form coordinate exceeds serializable integer range".into());
        }
        Ok(Object::Real(real))
    }
}

/// A source document admitted to the output assembler. `key` is the retained
/// resource identity from the note archive, not a guessed page relationship.
#[cfg(test)]
struct SourcePdf<'a> {
    key: &'a str,
    bytes: &'a [u8],
}

/// One output page. Imported pages carry explicit native-derived placement;
/// continuation pages contain the SDK-rendered note page only.
enum OutputPage<'a> {
    Imported {
        source_key: &'a str,
        source_page_index: i32,
        overlay_bytes: &'a [u8],
        overlay_page_number: u32,
        display_to_source: [f64; 6],
        clip: [f64; 4],
    },
    OverlayOnly {
        overlay_bytes: &'a [u8],
        overlay_page_number: u32,
    },
}

/// Keep ordered page numbers and the page boundaries used when cloning objects.
struct ParsedPdf {
    doc: Document,
    pages: std::collections::BTreeMap<u32, ObjectId>,
    page_ids: HashSet<ObjectId>,
}

impl ParsedPdf {
    fn new(doc: Document) -> Self {
        let pages = doc.get_pages();
        let page_ids = pages.values().copied().collect();
        Self {
            doc,
            pages,
            page_ids,
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(super) enum PdfPaperAdmissionError {
    #[error("unsupported SingleX PDF paper at output page {output_page_index}: {reason}")]
    UnsupportedTopology {
        output_page_index: usize,
        source_page_index: usize,
        record_count: usize,
        reason: &'static str,
    },
    #[error(
        "PDF paper record {record_index} refers to external PDF paper (-1000), which has no archive source"
    )]
    ExternalPdfUnavailable { record_index: usize },
    #[error("PDF paper record {record_index} has invalid negative media ID {media_id}")]
    NegativeBinding { record_index: usize, media_id: i32 },
    #[error("PDF paper record {record_index} media ID {media_id} could not be resolved: {source}")]
    Binding {
        record_index: usize,
        media_id: u32,
        #[source]
        source: ArchiveResourceError,
    },
    #[error(
        "PDF paper record {record_index} source {resource:?} exceeds the 1 GiB admission limit"
    )]
    SourceTooLarge {
        record_index: usize,
        resource: String,
    },
    #[error("PDF paper record {record_index} source {resource:?} is not a readable PDF: {message}")]
    InvalidPdf {
        record_index: usize,
        resource: String,
        message: String,
    },
    #[error("PDF paper record {record_index} source {resource:?} has no pages")]
    EmptyPdf {
        record_index: usize,
        resource: String,
    },
    #[error("PDF paper record {record_index} has negative source page index {page_index}")]
    NegativePageIndex {
        record_index: usize,
        page_index: i32,
    },
    #[error(
        "PDF paper record {record_index} source page index {page_index} is out of range for {resource:?} ({page_count} pages)"
    )]
    PageIndexOutOfRange {
        record_index: usize,
        resource: String,
        page_index: i32,
        page_count: usize,
    },
}

struct PreparedPdfPaperRecord {
    source_key: String,
    source_page_index: i32,
    source_page_id: ObjectId,
    saved_rectangle: PdfPaperRectangle,
    inferred: bool,
}

struct PreparedPdfPaperRecords {
    sources: std::collections::BTreeMap<String, ParsedPdf>,
    records: Vec<PreparedPdfPaperRecord>,
}

#[derive(Clone)]
struct ImportedSourcePage {
    source_key: String,
    source_page_index: i32,
    geometry: PageGeometry,
}

/// A page in the measured SingleX output stream. The native query has already
/// selected its objects; `scene_height` covers the physical surface so selected
/// geometry can cross the query edge and be clipped by the final page box.
struct SingleXOutputPage {
    query_y: u32,
    scene_height: u32,
    physical_width: f64,
    physical_height: f64,
    imported_source: Option<ImportedSourcePage>,
    selected_objects: Vec<usize>,
}

pub(super) struct SingleXPaperPlan {
    parsed_sources: std::collections::BTreeMap<String, ParsedPdf>,
    note_width: u32,
    note_height: u32,
    output_pages: Vec<SingleXOutputPage>,
}

impl PdfPaperAdmissionError {
    pub(super) fn to_pdf_error(&self) -> super::PdfError {
        let (output_page_index, source_page_index, record_count) = match self {
            Self::UnsupportedTopology {
                output_page_index,
                source_page_index,
                record_count,
                ..
            } => (*output_page_index, *source_page_index, *record_count),
            Self::ExternalPdfUnavailable { record_index }
            | Self::NegativeBinding { record_index, .. }
            | Self::Binding { record_index, .. }
            | Self::SourceTooLarge { record_index, .. }
            | Self::InvalidPdf { record_index, .. }
            | Self::EmptyPdf { record_index, .. }
            | Self::NegativePageIndex { record_index, .. }
            | Self::PageIndexOutOfRange { record_index, .. } => (*record_index, 0, 1),
        };
        super::PdfError::UnsupportedPdfPaper {
            output_page_index,
            source_page_index,
            record_count,
        }
    }
}

/// Plan the positive, source-preserving SingleX subset. The source PDF is parsed
/// here so admission and rendering use the same bound resource and page identity.
pub(super) fn plan_singlex_pdf_paper(
    document: &crate::Document,
    layout: &crate::LayoutDocument,
    page_indices: &[usize],
    fixed_axis_profile: Option<super::paper_scale::FixedAxisProfile>,
    body_query_snapshot: Option<&ContinuousBodyQuerySnapshot>,
) -> Result<Option<SingleXPaperPlan>, PdfPaperAdmissionError> {
    let Some(admitted) = admit_singlex_pdf_paper(
        document,
        layout,
        page_indices,
        fixed_axis_profile,
        body_query_snapshot,
    )?
    else {
        return Ok(None);
    };
    plan_admitted_singlex_pdf_paper(admitted).map(Some)
}

/// Source identities and saved objects admitted before native page segmentation.
/// Keeping the bound PDF documents here makes planning and rendering share the
/// same source graph, without repeating archive resolution.
struct AdmittedSingleX<'a> {
    records: Vec<AdmittedPaperRecord>,
    source_page_index: usize,
    source_strokes: Vec<(usize, &'a crate::Stroke)>,
    parsed_sources: std::collections::BTreeMap<String, ParsedPdf>,
    note_width: u32,
    note_height: u32,
    default_height_i32: i32,
    fixed_axis_profile: Option<super::paper_scale::FixedAxisProfile>,
    body_query_snapshot: Option<&'a ContinuousBodyQuerySnapshot>,
}

struct AdmittedPaperRecord {
    saved_rectangle: PdfPaperRectangle,
    source: ImportedSourcePage,
}

fn admit_singlex_pdf_paper<'a>(
    document: &crate::Document,
    layout: &'a crate::LayoutDocument,
    page_indices: &[usize],
    fixed_axis_profile: Option<super::paper_scale::FixedAxisProfile>,
    body_query_snapshot: Option<&'a ContinuousBodyQuerySnapshot>,
) -> Result<Option<AdmittedSingleX<'a>>, PdfPaperAdmissionError> {
    if page_indices.is_empty() {
        return Ok(None);
    }
    let selected = page_indices
        .first()
        .and_then(|index| layout.pages.get(*index))
        .ok_or(PdfPaperAdmissionError::UnsupportedTopology {
            output_page_index: 0,
            source_page_index: 0,
            record_count: 0,
            reason: "SingleX PDF paper requires a selected visible page",
        })?;
    let records = selected
        .page
        .background
        .pdf_paper
        .as_deref()
        .unwrap_or_default();
    if records.is_empty() {
        return Ok(None);
    }
    let record_count = records.len();
    let reject = |output_page_index, reason| PdfPaperAdmissionError::UnsupportedTopology {
        output_page_index,
        source_page_index: selected.source_page_index,
        record_count,
        reason,
    };

    if document.metadata.page_mode != Some(1)
        || document.metadata.orientation != Some(0)
        || document.pages.len() != 1
        || layout.pages.len() != 1
        || page_indices != [0]
        || selected.source_page_index != 0
    {
        return Err(reject(
            0,
            "unsupported page mode, orientation, or page selection",
        ));
    }
    // The renderer inserts a validated inspection TextBox into layout output
    // for the source-owned continuous body. It is metadata plumbing rather
    // than a saved page object; exclude only the node whose association with
    // the authoritative body has been checked by LayoutPage.
    let verified_body = selected.single_page_continuous_body(document);
    let inspection_object_index = verified_body
        .as_ref()
        .and_then(|_| selected.body_text_slice().map(|body| body.object_index));
    let body_requires_query = document
        .metadata
        .note_text
        .as_ref()
        .is_some_and(|text| !rich_text_is_benign_blank(text));
    let body_has_unowned_source =
        selected.body_text.is_some() && document.metadata.note_text.is_none();
    let body_query_axis_matches = document
        .metadata
        .flow_dimensions
        .is_some_and(|(flow_width, _)| flow_width == selected.page.width);
    let body_has_unsupported_content = body_has_unowned_source
        || (body_requires_query && (body_query_snapshot.is_none() || !body_query_axis_matches));
    if body_has_unsupported_content {
        return Err(reject(
            0,
            "visible continuous body text or inline objects are not supported by this PDF-paper route",
        ));
    }
    let native_default_color = |color: Option<crate::Color>| {
        color.is_none_or(|color| {
            color
                == (crate::Color {
                    r: 252,
                    g: 252,
                    b: 252,
                })
        })
    };
    let first_source_page = u32::try_from(records[0].page_index).ok();
    let supported_template = match selected.page.template {
        None => true,
        Some(crate::PageTemplate {
            source: crate::PageTemplateSource::CustomPdf { page_index },
            ..
        }) => first_source_page == Some(page_index),
        Some(_) => false,
    };
    if !native_default_color(document.metadata.background_color)
        || !native_default_color(selected.page.background_color)
        || document.metadata.dark_mode_compatibility == Some(true)
        || selected.page.background.template_uri.is_some()
        || selected.page.background.image_id.is_some()
        || selected
            .page
            .background
            .template_type
            .is_some_and(|kind| kind != 0)
        || !supported_template
    {
        return Err(reject(
            0,
            "only the native default page background and PDF template are supported",
        ));
    }
    let Some((note_width, note_height)) = document.metadata.page_dimensions else {
        return Err(reject(0, "native note dimensions are missing"));
    };
    let Some((_, default_height)) = document.metadata.default_page_dimensions else {
        return Err(reject(0, "native default page dimensions are missing"));
    };
    if note_width == 0 || note_height == 0 || default_height == 0 {
        return Err(reject(0, "native note dimensions must be positive"));
    }
    let [record_validation_width, record_validation_height] = fixed_axis_profile
        .map(|profile| profile.source_dimensions)
        .unwrap_or([note_width, note_height]);
    let default_height_i32 = i32::try_from(default_height)
        .map_err(|_| reject(0, "default page height exceeds native range"))?;
    let record_validation_width_i32 = i32::try_from(record_validation_width)
        .map_err(|_| reject(0, "source note width exceeds native range"))?;
    let record_validation_height_i32 = i32::try_from(record_validation_height)
        .map_err(|_| reject(0, "source note height exceeds native range"))?;
    let mut expected_y = 0_i32;
    for (record_index, record) in records.iter().enumerate() {
        let PdfPaperRectangle::Integer([0, top, right, bottom]) = record.rectangle else {
            return Err(reject(
                record_index,
                "PDF-paper records must use modern integer rectangles",
            ));
        };
        if top != expected_y
            || right != record_validation_width_i32
            || bottom <= top
            || bottom > record_validation_height_i32
        {
            return Err(reject(
                record_index,
                "PDF-paper records must be contiguous, top-aligned, full-width, and within the note",
            ));
        }
        if record.page_index < 0 {
            return Err(reject(
                record_index,
                "PDF-paper source page indexes must be nonnegative",
            ));
        }
        expected_y = bottom;
    }

    let PreparedPdfPaperRecords {
        sources: parsed_sources,
        records: prepared_records,
    } = prepare_pdf_paper_records(&document.metadata, records)?;
    for (record_index, record) in prepared_records.iter().enumerate() {
        if record.inferred {
            return Err(reject(
                record_index,
                "PDF-paper media binding must be authoritative",
            ));
        }
    }
    if parsed_sources.len() > 1 {
        for source in parsed_sources.values() {
            if !catalog_is_page_tree_only(&source.doc).unwrap_or(false) {
                return Err(reject(
                    0,
                    "multiple PDF-paper sources require page-tree-only catalogs",
                ));
            }
        }
    }
    let mut admitted_records = Vec::with_capacity(prepared_records.len());
    for (record_index, record) in prepared_records.into_iter().enumerate() {
        let source = parsed_sources
            .get(&record.source_key)
            .ok_or_else(|| reject(record_index, "resolved PDF-paper source is missing"))?;
        let source_page = source
            .doc
            .get_dictionary(record.source_page_id)
            .map_err(|_| reject(record_index, "source page dictionary is invalid"))?;
        let geometry = page_geometry(&source.doc, source_page)
            .map_err(|_| reject(record_index, "source page geometry is unsupported"))?;
        if geometry.user_unit != 1.0 {
            return Err(reject(
                record_index,
                "source pages with UserUnit other than 1 are not supported",
            ));
        }
        admitted_records.push(AdmittedPaperRecord {
            saved_rectangle: record.saved_rectangle,
            source: ImportedSourcePage {
                source_key: record.source_key,
                source_page_index: record.source_page_index,
                geometry,
            },
        });
    }

    let source_strokes = selected
        .page
        .objects
        .iter()
        .enumerate()
        .filter(|(index, _)| Some(*index) != inspection_object_index)
        .map(
            |(index, object)| match (&object.render_layer, &object.content) {
                (crate::ObjectRenderLayer::Base, crate::PageObjectContent::Stroke(stroke)) => {
                    Ok((index, stroke))
                }
                _ => Err(reject(
                    0,
                    "only root-level base-layer saved strokes are supported",
                )),
            },
        )
        .collect::<Result<Vec<_>, PdfPaperAdmissionError>>()?;
    for (_, stroke) in &source_strokes {
        let Some(rendering) = stroke.rendering.as_ref() else {
            return Err(reject(0, "saved stroke rendering metadata is required"));
        };
        // Native ObjectStroke selection uses geometry/pen size, independent
        // of IsGenerated; retain this serialized provenance bit while applying
        // the same supported-style gates as ordinary saved strokes.
        if rendering.properties.replay_only
            || rendering.properties.eraser
            || rendering.properties.rainbow_effect
            || rendering.properties.reveal_mode
        {
            return Err(reject(0, "non-ordinary stroke styles are not supported"));
        }
    }

    Ok(Some(AdmittedSingleX {
        records: admitted_records,
        source_page_index: selected.source_page_index,
        source_strokes,
        parsed_sources,
        note_width,
        note_height,
        default_height_i32,
        fixed_axis_profile,
        body_query_snapshot,
    }))
}

fn plan_admitted_singlex_pdf_paper(
    admitted: AdmittedSingleX<'_>,
) -> Result<SingleXPaperPlan, PdfPaperAdmissionError> {
    let AdmittedSingleX {
        records,
        source_page_index,
        source_strokes,
        parsed_sources,
        note_width,
        note_height,
        default_height_i32,
        fixed_axis_profile,
        body_query_snapshot,
    } = admitted;
    let reject = |output_page_index, reason| PdfPaperAdmissionError::UnsupportedTopology {
        output_page_index,
        source_page_index,
        record_count: records.len(),
        reason,
    };

    struct BodyQueries<'a> {
        snapshot: Option<&'a ContinuousBodyQuerySnapshot>,
    }
    impl segments::SegmentQueries for BodyQueries<'_> {
        fn body_cut(
            &self,
            band: [f32; 4],
        ) -> Result<segments::BodyCutObservation, segments::PlanError> {
            let Some(snapshot) = self.snapshot else {
                return Ok(segments::BodyCutObservation {
                    visible: false,
                    line_index: None,
                    line_count: 0,
                    line_rect: [0.0; 4],
                });
            };
            let observation: crate::render::BodyQueryObservation = snapshot.query(band);
            Ok(segments::BodyCutObservation {
                visible: observation.visible,
                line_index: observation
                    .line_index
                    .map(i32::try_from)
                    .transpose()
                    .map_err(|_| segments::PlanError::ArithmeticOverflow)?,
                line_count: i32::try_from(observation.line_count)
                    .map_err(|_| segments::PlanError::ArithmeticOverflow)?,
                line_rect: observation.line_rect,
            })
        }
    }
    let resolved = records
        .iter()
        .enumerate()
        .map(|(record_index, record)| {
            Ok(segments::ResolvedRecord {
                source_key: &record.source.source_key,
                page_index: record.source.source_page_index,
                rectangle: {
                    let rectangle = segments::RuntimeRect::from_saved(record.saved_rectangle)
                        .map_err(|_| {
                            reject(record_index, "PDF-paper record geometry is invalid")
                        })?;
                    match fixed_axis_profile {
                        Some(profile) => rectangle.scaled(profile.scale).map_err(|_| {
                            reject(record_index, "scaled PDF-paper record geometry is invalid")
                        })?,
                        None => rectangle,
                    }
                },
                source_record_index: record_index,
            })
        })
        .collect::<Result<Vec<_>, PdfPaperAdmissionError>>()?;
    let note_width_i32 =
        i32::try_from(note_width).map_err(|_| reject(0, "note width exceeds native range"))?;
    let note_height_i32 =
        i32::try_from(note_height).map_err(|_| reject(0, "note height exceeds native range"))?;
    let segments = segments::plan_segments(
        note_width_i32,
        note_height_i32,
        default_height_i32,
        &resolved,
        &BodyQueries {
            snapshot: body_query_snapshot,
        },
    )
    .map_err(|_| reject(0, "native page segmentation is unsupported"))?;

    let use_scaled_slices = fixed_axis_profile.is_some_and(|profile| profile.scale != 1.0);
    let mut output_pages = Vec::new();
    let mut imported_record_count = 0_usize;
    let mut ordinary_pages_started = false;
    for segment in segments {
        let imported = matches!(segment, segments::Segment::Imported(_));
        if imported && ordinary_pages_started {
            return Err(reject(
                output_pages.len(),
                "PDF-paper records must map one-to-one to an imported prefix segment",
            ));
        }
        if !imported {
            ordinary_pages_started = true;
        }
        for (record_index, slice) in segment.into_slices() {
            let imported_source = if let Some(record_index) = record_index {
                let Some(record) = records
                    .get(record_index)
                    .filter(|_| record_index == imported_record_count)
                else {
                    return Err(reject(
                        output_pages.len(),
                        "PDF-paper segment records are not in source order",
                    ));
                };
                let matches_slice = if use_scaled_slices {
                    resolved[record_index].rectangle.matches_native_slice(
                        slice.y,
                        slice.height,
                        default_height_i32,
                    )
                } else {
                    match record.saved_rectangle {
                        PdfPaperRectangle::Integer([0, top, _, bottom]) => {
                            slice.y == top && slice.height == bottom - top
                        }
                        _ => false,
                    }
                };
                if !matches_slice {
                    return Err(reject(
                        output_pages.len(),
                        "native imported slice does not match its saved PDF-paper rectangle",
                    ));
                }
                imported_record_count += 1;
                Some(record.source.clone())
            } else {
                None
            };
            let query = [
                0.0,
                slice.y as f32,
                note_width as f32,
                slice.y.checked_add(slice.height).ok_or_else(|| {
                    reject(
                        output_pages.len(),
                        "query band overflows native coordinates",
                    )
                })? as f32,
            ];
            let mut selected_objects = Vec::new();
            for (object_index, stroke) in &source_strokes {
                match selection::admit_stroke(stroke, query) {
                    selection::StrokeAdmission::Admit => selected_objects.push(*object_index),
                    selection::StrokeAdmission::Reject => {}
                    selection::StrokeAdmission::Unsupported(_) => {
                        return Err(reject(
                            output_pages.len(),
                            "stroke admission geometry is unsupported",
                        ));
                    }
                }
            }
            let [physical_width, physical_height] = if let Some(imported_source) = &imported_source
            {
                imported_source.geometry.display_size
            } else {
                let height =
                    native_surface_height(600, slice.height, note_width_i32).map_err(|_| {
                        reject(
                            output_pages.len(),
                            "continuation surface dimensions overflow",
                        )
                    })?;
                [600.0, f64::from(height)]
            };
            let note_scale = physical_width / f64::from(note_width);
            let scene_height_f64 = (physical_height / note_scale).ceil();
            if !scene_height_f64.is_finite()
                || scene_height_f64 <= 0.0
                || scene_height_f64 > f64::from(u32::MAX)
            {
                return Err(reject(
                    output_pages.len(),
                    "physical scene viewport is invalid",
                ));
            }
            let scene_height = scene_height_f64 as u32;
            if scene_height == 0 || slice.y < 0 || slice.height <= 0 || slice.y >= note_height_i32 {
                return Err(reject(
                    output_pages.len(),
                    "query slice is outside the note",
                ));
            }
            output_pages.push(SingleXOutputPage {
                query_y: slice.y as u32,
                scene_height,
                physical_width,
                physical_height,
                imported_source,
                selected_objects,
            });
        }
    }
    if imported_record_count != records.len() {
        return Err(reject(
            output_pages.len(),
            "native segmentation did not import every contiguous PDF-paper record",
        ));
    }
    if output_pages.is_empty() {
        return Err(reject(0, "native segmentation produced no output pages"));
    }

    Ok(SingleXPaperPlan {
        parsed_sources,
        note_width,
        note_height,
        output_pages,
    })
}

fn rich_text_is_benign_blank(text: &crate::RichTextBox) -> bool {
    // Native controls establish empty and LF-only text as not visible. Spaces,
    // tabs, CR, and other Unicode whitespace are deliberately not generalized
    // from that result: they may still affect native line measurement/cuts.
    // Widget HasVisibleText scans source UTF-16, independent of foreground,
    // font size or margins. Its paragraph fallback additionally admits bullets;
    // keep paragraph kinds restricted to Alignment and ParsingState below.
    let utf16_len = text.text.encode_utf16().count();
    text.text.chars().all(|character| character == '\n')
        && text.object_spans.is_empty()
        && text.runs.is_empty()
        && text.text_area_type.is_none()
        && text.bbox == crate::BoundingBox::default()
        && text.rotation_degrees.is_none()
        && text.highlight_color.is_none()
        && !text.underline
        && text
            .font_size
            .is_none_or(|size| size.is_finite() && size > 0.0)
        && text.text_sections.iter().all(|section| {
            section.start_utf16 >= 0
                && section.length_utf16 >= 0
                && section
                    .start_utf16
                    .checked_add(section.length_utf16)
                    .and_then(|end| usize::try_from(end).ok())
                    .is_some_and(|end| end <= utf16_len)
        })
        && text.margins.is_none_or(|margins| {
            margins
                .iter()
                .all(|value| value.is_finite() && *value >= 0.0)
        })
        && text.gravity.is_none_or(|gravity| gravity == 0)
        && text.spans.iter().all(|span| match span.kind {
            crate::RichTextSpanType::FontSize => {
                matches!(span.payload.len(), 4 | 8)
                    && span
                        .font_size_value()
                        .is_some_and(|size| size.is_finite() && size > 0.0)
            }
            crate::RichTextSpanType::ForegroundColor => matches!(span.payload.len(), 4 | 8),
            _ => false,
        })
        && text.spans.iter().all(|span| {
            span.start_utf16 <= span.end_utf16
                && usize::try_from(span.end_utf16).is_ok_and(|end| end <= utf16_len)
        })
        && text
            .paragraphs
            .iter()
            .all(|paragraph| match paragraph.kind {
                crate::RichTextParagraphType::Alignment => {
                    matches!(
                        paragraph.alignment(),
                        Some(
                            crate::ParagraphAlignment::Left
                                | crate::ParagraphAlignment::Right
                                | crate::ParagraphAlignment::Center
                                | crate::ParagraphAlignment::Both
                        )
                    )
                }
                crate::RichTextParagraphType::ParsingState => paragraph.is_parsed().is_some(),
                _ => false,
            })
}

struct PaperRunOwner {
    page_index: usize,
    overlap: f64,
}

type PaperRunOwners = std::collections::HashMap<(usize, usize, usize), PaperRunOwner>;

fn consider_paper_run_owner(
    owners: &mut PaperRunOwners,
    key: (usize, usize, usize),
    page_index: usize,
    ink: (f64, f64),
    clip: (f64, f64),
) {
    let overlap = (ink.1.min(clip.1) - ink.0.max(clip.0)).max(0.0);
    if overlap <= 0.0 {
        return;
    }
    let owner = owners.entry(key).or_insert(PaperRunOwner {
        page_index,
        overlap,
    });
    if overlap > owner.overlap {
        *owner = PaperRunOwner {
            page_index,
            overlap,
        };
    }
}

/// Render complete admitted objects into physical-covering per-page scenes, then
/// graft each scene once over its retained vector source page or continuation page.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_singlex_pdf_paper_plan(
    document: &crate::Document,
    layout: &crate::LayoutDocument,
    plan: SingleXPaperPlan,
    render_options: &crate::RenderOptions,
    pdf_options: &super::PdfOptions,
    fonts: &crate::fonts::FontBook,
    cache: &mut crate::render::DocumentTextCache,
    observer: &mut dyn FnMut(crate::Progress),
) -> Result<super::PdfOutput, super::PdfError> {
    if !pdf_options.dpi.is_finite() || pdf_options.dpi <= 0.0 {
        return Err(super::PdfError::InvalidDpi);
    }
    let source_layout = layout.pages.first().ok_or(super::PdfError::EmptyDocument)?;
    let mut scene_page = crate::LayoutPage {
        source_page_index: source_layout.source_page_index,
        page: crate::Page {
            uuid: source_layout.page.uuid.clone(),
            width: plan.note_width,
            height: plan.note_height,
            content_bbox: source_layout.page.content_bbox,
            background_color: source_layout.page.background_color,
            template: source_layout.page.template,
            background: source_layout.page.background.clone(),
            objects: Vec::new(),
        },
        body_text: source_layout.body_text.clone(),
    };
    scene_page.page.background.pdf_paper = None;
    let inspection_object_index = source_layout
        .single_page_continuous_body(document)
        .and_then(|_| {
            source_layout
                .body_text_slice()
                .map(|body| body.object_index)
        });
    // Each scene puts the validated inspection node first, regardless of its
    // position in the source layout. PreparedBodyText intercepts it and paints
    // the full source body into this slice.
    let mut body_text = scene_page.body_text.take();
    if let (Some(_), Some(body)) = (inspection_object_index, body_text.as_mut()) {
        body.object_index = 0;
    } else {
        body_text = None;
    }
    scene_page.body_text = body_text;
    let original_objects = &source_layout.page.objects;
    // PageSceneRequest borrows each page. Keep the page clones alive for the render call.
    let mut scene_pages = Vec::with_capacity(plan.output_pages.len());
    for output in &plan.output_pages {
        let mut page = scene_page.clone();
        page.page.objects = Vec::with_capacity(
            output.selected_objects.len() + usize::from(inspection_object_index.is_some()),
        );
        if let Some(index) = inspection_object_index {
            page.page.objects.push(original_objects[index].clone());
        }
        page.page.objects.extend(
            output
                .selected_objects
                .iter()
                .map(|index| original_objects[*index].clone()),
        );
        scene_pages.push(page);
    }
    let requests = plan
        .output_pages
        .iter()
        .zip(&scene_pages)
        .map(|(output, page)| {
            crate::render::PageSceneRequest::sliced(
                page,
                output.query_y,
                output.scene_height,
                false,
            )
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| super::PdfError::InvalidPageSize { page_index: 0 })?;
    let mut scenes = cache.render_layout_page_scene_requests(
        document,
        &requests,
        render_options,
        fonts,
        observer,
    );
    // The scene viewport rounds up to cover the physical page. Choose one
    // extraction owner per source line using the actual physical clip, while
    // retaining every intersecting scene's visible glyph outlines.
    let mut owners = PaperRunOwners::new();
    for (page_index, (scene, output)) in scenes.iter().zip(&plan.output_pages).enumerate() {
        let clip_top = f64::from(output.query_y);
        let clip_bottom =
            clip_top + output.physical_height * f64::from(plan.note_width) / output.physical_width;
        for (_, line) in scene.text.paper_lines() {
            consider_paper_run_owner(
                &mut owners,
                (
                    line.line_index,
                    line.source_char_start,
                    line.source_char_end,
                ),
                page_index,
                (line.top, line.bottom),
                (clip_top, clip_bottom),
            );
        }
    }
    for (page_index, scene) in scenes.iter_mut().enumerate() {
        let nonowners = scene
            .text
            .paper_lines()
            .filter_map(|(id, line)| {
                let owner = owners
                    .get(&(
                        line.line_index,
                        line.source_char_start,
                        line.source_char_end,
                    ))
                    .map(|owner| owner.page_index);
                (owner != Some(page_index)).then_some((id, owner.is_none()))
            })
            .collect::<Vec<_>>();
        for (id, outside_all_clips) in nonowners {
            if outside_all_clips && scene.text.omit_outside_paper_clip(id) {
                continue;
            }
            scene.text.set_visual_only(id);
        }
    }
    let overlay = super::GeneratedPdf::from_scenes(&scenes, pdf_options, observer)?;
    let pages = scenes
        .into_iter()
        .map(|scene| super::PdfPageDiagnostics::from_rendered_page(0, scene.page))
        .collect();
    let overlay_units = 72.0 / f64::from(pdf_options.dpi);
    let inputs = plan.validate_overlay(overlay, overlay_units)?;
    let assembled = assemble_validated_output_pages(inputs)
        .map_err(|_| super::PdfError::InvalidPageSize { page_index: 0 })?;
    Ok(super::PdfOutput::new(assembled, pages))
}

impl SingleXPaperPlan {
    fn validate_overlay(
        &self,
        overlay: super::GeneratedPdf,
        overlay_units: f64,
    ) -> Result<ValidatedAssemblyInputs<'_>, super::PdfError> {
        let constrained_overlay_bytes = self.constrain_overlay(overlay, overlay_units)?;
        let mut outputs = Vec::with_capacity(self.output_pages.len());
        for (index, output) in self.output_pages.iter().enumerate() {
            let overlay_page_number = u32::try_from(index + 1)
                .map_err(|_| super::PdfError::InvalidPageSize { page_index: index })?;
            if let Some(imported_source) = &output.imported_source {
                let display_to_source = imported_overlay_placement(
                    &imported_source.geometry,
                    [f64::from(self.note_width), f64::from(output.scene_height)],
                    0.0,
                    overlay_units,
                )
                .map_err(|_| super::PdfError::InvalidPageSize { page_index: index })?;
                outputs.push(OutputPage::Imported {
                    source_key: &imported_source.source_key,
                    source_page_index: imported_source.source_page_index,
                    overlay_bytes: &constrained_overlay_bytes,
                    overlay_page_number,
                    display_to_source,
                    clip: imported_source.geometry.crop,
                });
            } else {
                outputs.push(OutputPage::OverlayOnly {
                    overlay_bytes: &constrained_overlay_bytes,
                    overlay_page_number,
                });
            }
        }
        validate_assembly_inputs(&self.parsed_sources, &outputs)
            .map_err(|_| super::PdfError::InvalidPageSize { page_index: 0 })
    }

    fn constrain_overlay(
        &self,
        mut overlay: super::GeneratedPdf,
        overlay_units: f64,
    ) -> Result<Vec<u8>, super::PdfError> {
        let mut output_overlay = overlay
            .take_document()
            .map(ParsedPdf::new)
            .map_err(|_| super::PdfError::InvalidPageSize { page_index: 0 })?;
        for (index, output) in self.output_pages.iter().enumerate() {
            if output.imported_source.is_some() {
                continue;
            }
            let page_number = u32::try_from(index + 1)
                .map_err(|_| super::PdfError::InvalidPageSize { page_index: index })?;
            constrain_overlay_page_in_document(
                &mut output_overlay,
                page_number,
                0,
                i32::try_from(self.note_width)
                    .map_err(|_| super::PdfError::InvalidPageSize { page_index: index })?,
                i32::try_from(output.scene_height)
                    .map_err(|_| super::PdfError::InvalidPageSize { page_index: index })?,
                [output.physical_width as i32, output.physical_height as i32],
                overlay_units,
            )
            .map_err(|_| super::PdfError::InvalidPageSize { page_index: index })?;
        }
        overlay
            .serialize(output_overlay.doc)
            .map_err(|_| super::PdfError::InvalidPageSize { page_index: 0 })?;
        Ok(overlay.bytes)
    }
}

/// Resolve saved PDF records in order and parse each bound source once.
fn prepare_pdf_paper_records(
    metadata: &DocumentMetadata,
    records: &[PdfPaperRecord],
) -> Result<PreparedPdfPaperRecords, PdfPaperAdmissionError> {
    let resolver = metadata.archive_resource_resolver();
    let mut sources = std::collections::BTreeMap::new();
    let mut prepared = Vec::with_capacity(records.len());
    for (record_index, record) in records.iter().enumerate() {
        if record.media_id == -1000 {
            return Err(PdfPaperAdmissionError::ExternalPdfUnavailable { record_index });
        }
        let media_id = u32::try_from(record.media_id).map_err(|_| {
            PdfPaperAdmissionError::NegativeBinding {
                record_index,
                media_id: record.media_id,
            }
        })?;
        let resolved =
            resolver
                .resolve(media_id)
                .map_err(|source| PdfPaperAdmissionError::Binding {
                    record_index,
                    media_id,
                    source,
                })?;
        let resource_name = resolved.resource.name.clone();
        if !sources.contains_key(&resource_name) {
            if resolved.data.len() > 1024 * 1024 * 1024 {
                return Err(PdfPaperAdmissionError::SourceTooLarge {
                    record_index,
                    resource: resource_name,
                });
            }
            let doc = Document::load_mem(resolved.data).map_err(|error| {
                PdfPaperAdmissionError::InvalidPdf {
                    record_index,
                    resource: resource_name.clone(),
                    message: error.to_string(),
                }
            })?;
            let source = ParsedPdf::new(doc);
            if source.pages.is_empty() {
                return Err(PdfPaperAdmissionError::EmptyPdf {
                    record_index,
                    resource: resource_name,
                });
            }
            sources.insert(resource_name.clone(), source);
        }
        if record.page_index < 0 {
            return Err(PdfPaperAdmissionError::NegativePageIndex {
                record_index,
                page_index: record.page_index,
            });
        }
        let source = sources
            .get(&resource_name)
            .expect("source inserted or already cached");
        let page_number = u32::try_from(record.page_index)
            .ok()
            .and_then(|index| index.checked_add(1));
        let Some(&source_page_id) = page_number.and_then(|number| source.pages.get(&number)) else {
            return Err(PdfPaperAdmissionError::PageIndexOutOfRange {
                record_index,
                resource: resource_name,
                page_index: record.page_index,
                page_count: source.pages.len(),
            });
        };
        prepared.push(PreparedPdfPaperRecord {
            source_key: resource_name,
            source_page_index: record.page_index,
            source_page_id,
            saved_rectangle: record.rectangle,
            inferred: resolved.inferred,
        });
    }
    Ok(PreparedPdfPaperRecords {
        sources,
        records: prepared,
    })
}

/// Assemble the exact output topology selected by the document-aware caller.
/// No fit, scale, page index, or clipping decision is inferred here.
#[cfg(test)]
fn assemble_output_pages(
    sources: &[SourcePdf<'_>],
    output_pages: &[OutputPage<'_>],
) -> Result<Vec<u8>, String> {
    let mut parsed = std::collections::BTreeMap::<String, ParsedPdf>::new();
    for source in sources {
        if parsed.contains_key(source.key) {
            return Err(format!("duplicate source PDF key {:?}", source.key));
        }
        parsed.insert(
            source.key.to_owned(),
            parse_source_pdf(source.key, source.bytes)?,
        );
    }
    assemble_prepared_output_pages(&parsed, output_pages)
}

#[cfg(test)]
fn parse_source_pdf(key: &str, bytes: &[u8]) -> Result<ParsedPdf, String> {
    if bytes.len() > 1024 * 1024 * 1024 {
        return Err(format!(
            "source PDF {key:?} exceeds the 1 GiB admission limit"
        ));
    }
    let source = Document::load_mem(bytes)
        .map(ParsedPdf::new)
        .map_err(|error| error.to_string())?;
    if source.pages.is_empty() {
        return Err(format!("source PDF {key:?} has no pages"));
    }
    Ok(source)
}

/// Resolved identities admitted before allocating any output graph objects.
struct ValidatedAssemblyInputs<'a> {
    overlays: Vec<ParsedPdf>,
    pages: Vec<ValidatedAssemblyPage<'a>>,
    selected_sources: HashMap<&'a str, &'a ParsedPdf>,
}

struct ValidatedAssemblyPage<'a> {
    overlay_index: usize,
    overlay_page_id: ObjectId,
    imported: Option<ValidatedImportedPage<'a>>,
}

struct ValidatedImportedPage<'a> {
    source_key: &'a str,
    source: &'a ParsedPdf,
    source_page_id: ObjectId,
    display_to_source: [f64; 6],
    clip: [f64; 4],
}

fn validate_assembly_inputs<'a>(
    parsed: &'a std::collections::BTreeMap<String, ParsedPdf>,
    output_pages: &[OutputPage<'_>],
) -> Result<ValidatedAssemblyInputs<'a>, String> {
    if output_pages.is_empty() {
        return Err("PDF paper output must contain at least one page".into());
    }
    if output_pages.len() > 10_000 {
        return Err("PDF paper output exceeds 10,000 pages".into());
    }
    let mut overlays = Vec::new();
    let mut pages = Vec::with_capacity(output_pages.len());
    let mut overlay_by_buffer = HashMap::<(usize, usize), usize>::new();
    let mut selected_sources = HashMap::new();
    for page in output_pages {
        let (bytes, number, imported) = match page {
            OutputPage::Imported {
                source_key,
                source_page_index,
                overlay_bytes,
                overlay_page_number,
                display_to_source,
                clip,
            } => {
                if !display_to_source.iter().all(|v| v.is_finite()) {
                    return Err("overlay placement matrix contains non-finite values".into());
                }
                if !clip.iter().all(|v| v.is_finite())
                    || !(clip[2] - clip[0]).is_finite()
                    || !(clip[3] - clip[1]).is_finite()
                    || clip[2] <= clip[0]
                    || clip[3] <= clip[1]
                {
                    return Err("overlay clip must have positive finite width and height".into());
                }
                let (source_key, source) = parsed
                    .get_key_value(*source_key)
                    .ok_or_else(|| format!("missing source PDF binding {:?}", source_key))?;
                let number = u32::try_from(*source_page_index)
                    .ok()
                    .and_then(|v| v.checked_add(1))
                    .ok_or("source page index must be a nonnegative 32-bit index")?;
                let Some(&source_page_id) = source.pages.get(&number) else {
                    return Err(format!(
                        "source page index {} is out of range for {:?}",
                        source_page_index, source_key
                    ));
                };
                selected_sources.insert(source_key.as_str(), source);
                (
                    overlay_bytes,
                    *overlay_page_number,
                    Some(ValidatedImportedPage {
                        source_key,
                        source,
                        source_page_id,
                        display_to_source: *display_to_source,
                        clip: *clip,
                    }),
                )
            }
            OutputPage::OverlayOnly {
                overlay_bytes,
                overlay_page_number,
            } => (overlay_bytes, *overlay_page_number, None),
        };
        if bytes.len() > 1024 * 1024 * 1024 {
            return Err("overlay PDF exceeds the 1 GiB admission limit".into());
        }
        let buffer_key = (bytes.as_ptr() as usize, bytes.len());
        let (overlay_index, first_use) = if let Some(index) = overlay_by_buffer.get(&buffer_key) {
            (*index, false)
        } else {
            let overlay = Document::load_mem(bytes)
                .map(ParsedPdf::new)
                .map_err(|e| e.to_string())?;
            let index = overlays.len();
            overlays.push(overlay);
            overlay_by_buffer.insert(buffer_key, index);
            (index, true)
        };
        let overlay = &overlays[overlay_index];
        let overlay_page_id = overlay
            .pages
            .get(&number)
            .copied()
            .ok_or_else(|| format!("overlay page number {number} is missing"))?;
        let overlay_page = overlay
            .doc
            .get_dictionary(overlay_page_id)
            .map_err(|e| e.to_string())?;
        if matches!(page, OutputPage::Imported { .. }) && overlay_page.has(b"Annots") {
            return Err(
                "overlay page annotations cannot be represented by the imported-page Form".into(),
            );
        }
        if first_use && !overlay_catalog_is_graftable(&overlay.doc)? {
            return Err(
                "overlay PDF has document-level context that cannot be retained by page grafting"
                    .into(),
            );
        }
        pages.push(ValidatedAssemblyPage {
            overlay_index,
            overlay_page_id,
            imported,
        });
    }
    // A single source catalog can be retained wholesale. Combining unrelated
    // catalogs would silently lose document-level rendering context (OCGs,
    // structure trees, output intents, AcroForm, etc.), so reject that case.
    if selected_sources.len() > 1 {
        for (key, source) in &selected_sources {
            if !catalog_is_page_tree_only(&source.doc)? {
                return Err(format!(
                    "cannot combine source PDF {:?}: document catalog has global context that cannot be merged safely",
                    key
                ));
            }
        }
    }

    Ok(ValidatedAssemblyInputs {
        overlays,
        pages,
        selected_sources,
    })
}

/// All identities needed before cloning catalog or page graphs. Annotation
/// occurrence IDs remain distinct from canonical IDs used by cross-page links.
struct AssemblyIdentities<'a> {
    pages_root_id: ObjectId,
    output_page_ids: Vec<ObjectId>,
    tagged: TaggedOutput,
    source_imports: std::collections::BTreeMap<&'a str, SourceImport<'a>>,
}

fn reserve_assembly_identities<'a>(
    inputs: &ValidatedAssemblyInputs<'a>,
    output: &mut Document,
) -> Result<AssemblyIdentities<'a>, String> {
    let pages_root_id = output.new_object_id();
    let output_page_ids = (0..inputs.pages.len())
        .map(|_| output.new_object_id())
        .collect::<Vec<_>>();
    let mut tagged = TaggedOutput::new(output);
    if !inputs.selected_sources.is_empty() {
        // Only retained output needs to preserve existing keys alongside new ones.
        for page in &inputs.pages {
            let overlay = &inputs.overlays[page.overlay_index];
            tagged.reserve_page_keys(&overlay.doc, page.overlay_page_id)?;
            if let Some(imported) = &page.imported {
                tagged.reserve_page_keys(&imported.source.doc, imported.source_page_id)?;
            }
        }
    }

    let source_imports =
        graph_import::reserve_source_imports(&inputs.pages, &output_page_ids, output)?;

    Ok(AssemblyIdentities {
        pages_root_id,
        output_page_ids,
        tagged,
        source_imports,
    })
}

#[cfg(test)]
fn assemble_prepared_output_pages(
    parsed: &std::collections::BTreeMap<String, ParsedPdf>,
    output_pages: &[OutputPage<'_>],
) -> Result<Vec<u8>, String> {
    assemble_validated_output_pages(validate_assembly_inputs(parsed, output_pages)?)
}

fn assemble_validated_output_pages(inputs: ValidatedAssemblyInputs<'_>) -> Result<Vec<u8>, String> {
    let mut output = assemble_page_graph(inputs)?;
    let mut bytes = Vec::new();
    output.save_modern(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn assemble_page_graph(inputs: ValidatedAssemblyInputs<'_>) -> Result<Document, String> {
    let mut output = Document::with_version("1.7");
    let AssemblyIdentities {
        pages_root_id,
        output_page_ids,
        mut tagged,
        mut source_imports,
    } = reserve_assembly_identities(&inputs, &mut output)?;

    // Clone the retained source catalog before page graphs so cycles and
    // references to selected pages can be remapped consistently.
    let retained_catalog_id =
        if let Some((&first_source_key, &source)) = inputs.selected_sources.iter().next() {
            let source_catalog = supported_source_catalog(&source.doc)?;
            let source_import = source_imports
                .get_mut(first_source_key)
                .expect("validated source has an import plan");
            let mut catalog = Dictionary::new();
            for (key, value) in source_catalog.iter() {
                if key == b"Type" || key == b"Pages" {
                    continue;
                }
                let mut cloner = source_import.cloner(&mut output, pages_root_id);
                catalog.set(key.clone(), cloner.clone_object(value, None)?);
            }
            catalog.set("Type", "Catalog");
            catalog.set("Pages", pages_root_id);
            Some(output.add_object(catalog))
        } else {
            None
        };

    let mut overlays: Vec<_> = inputs.overlays.iter().map(TaggedOverlay::new).collect();
    for (page, output_id) in inputs.pages.iter().zip(&output_page_ids) {
        let overlay = &mut overlays[page.overlay_index];
        let overlay_page_id = page.overlay_page_id;
        let page = match &page.imported {
            Some(imported) => {
                let source = imported.source;
                let page_dict = source
                    .doc
                    .get_dictionary(imported.source_page_id)
                    .map_err(|e| e.to_string())?;
                let tags = tagged.prepare_page(overlay, overlay_page_id)?;
                let mut cloner = source_imports
                    .get_mut(imported.source_key)
                    .expect("validated source has an import plan")
                    .cloner(&mut output, pages_root_id);
                let mut page = cloner.clone_page(page_dict, *output_id)?;
                drop(cloner);
                let form_id = add_overlay_form(
                    &mut output,
                    &mut page,
                    overlay.pdf,
                    overlay_page_id,
                    imported.display_to_source,
                    imported.clip,
                    tags.as_ref().map(|tags| tags.output_key),
                )?;
                if let Some(tags) = tags {
                    tagged.append_page(&mut output, tags, *output_id, Some(form_id))?;
                }
                page
            }
            None => {
                let overlay_page = overlay
                    .pdf
                    .doc
                    .get_dictionary(overlay_page_id)
                    .map_err(|e| e.to_string())?;
                let mut cloned_objects = std::collections::HashMap::new();
                let mut cloner = GraphCloner::new(
                    overlay.pdf,
                    &mut output,
                    None,
                    &mut cloned_objects,
                    pages_root_id,
                );
                let mut page = cloner.clone_page(overlay_page, *output_id)?;
                drop(cloner);
                if let Some(tags) = tagged.prepare_page(overlay, overlay_page_id)? {
                    page.set("StructParents", tags.output_key);
                    tagged.append_page(&mut output, tags, *output_id, None)?;
                }
                page
            }
        };
        output.objects.insert(*output_id, Object::Dictionary(page));
    }

    output.objects.insert(pages_root_id, Object::Dictionary(lopdf::dictionary! {
        "Type" => "Pages", "Kids" => output_page_ids.iter().copied().map(Object::Reference).collect::<Vec<_>>(),
        "Count" => output_page_ids.len() as i64,
    }));
    let catalog_id = retained_catalog_id.unwrap_or_else(|| {
        output.add_object(lopdf::dictionary! {"Type" => "Catalog", "Pages" => pages_root_id})
    });
    finish_page_graph(output, catalog_id, tagged)
}

fn finish_page_graph(
    mut output: Document,
    catalog_id: ObjectId,
    tagged: TaggedOutput,
) -> Result<Document, String> {
    if let Some((root_id, root)) = tagged.finish(&mut output) {
        output.objects.insert(root_id, Object::Dictionary(root));
        let catalog = output
            .get_object_mut(catalog_id)
            .map_err(|e| e.to_string())?
            .as_dict_mut()
            .map_err(|e| e.to_string())?;
        catalog.set("StructTreeRoot", root_id);
        catalog.set("MarkInfo", lopdf::dictionary! { "Marked" => true });
    }
    output.trailer.set("Root", catalog_id);
    if output.objects.len() > 2_000_000 {
        return Err("assembled PDF exceeds 2,000,000 reachable and structural objects".into());
    }
    Ok(output)
}

fn catalog_is_page_tree_only(doc: &Document) -> Result<bool, String> {
    let root = doc
        .trailer
        .get(b"Root")
        .map_err(|e| e.to_string())?
        .as_reference()
        .map_err(|e| e.to_string())?;
    let catalog = doc.get_dictionary(root).map_err(|e| e.to_string())?;
    Ok(catalog
        .iter()
        .all(|(key, _)| key == b"Type" || key == b"Pages" || key == b"Version"))
}

/// SDK-generated overlay PDFs carry a producer XMP metadata stream. It is
/// document-description metadata, not page paint; page grafting keeps all page
/// streams/resources and may omit this document-level record. Other catalog
/// entries can change painted output or carry page-indexed semantics.
fn overlay_catalog_is_graftable(doc: &Document) -> Result<bool, String> {
    let root = doc
        .trailer
        .get(b"Root")
        .map_err(|e| e.to_string())?
        .as_reference()
        .map_err(|e| e.to_string())?;
    let catalog = doc.get_dictionary(root).map_err(|e| e.to_string())?;
    for (key, value) in catalog.iter() {
        match key.as_slice() {
            b"Type" | b"Pages" | b"Version" | b"Metadata" => {}
            b"StructTreeRoot" => {
                tagged_output::reject_unsupported_structure_root(obj_dict(doc, value)?)?
            }
            b"MarkInfo" => {
                let mark = obj_dict(doc, value)?;
                if mark
                    .iter()
                    .any(|(key, _)| key != b"Marked" && key != b"Suspects")
                {
                    return Ok(false);
                }
            }
            _ => return Ok(false),
        }
    }
    Ok(true)
}

fn supported_source_catalog(doc: &Document) -> Result<&Dictionary, String> {
    let catalog = doc.catalog().map_err(|e| e.to_string())?;
    for (key, value) in catalog.iter() {
        match key.as_slice() {
            b"Type" | b"Pages" | b"Version" | b"OCProperties" | b"Metadata" | b"OutputIntents"
            | b"Lang" | b"ViewerPreferences" | b"MarkInfo" => {}
            b"Names" => validate_catalog_names(doc, value)?,
            b"OpenAction" => validate_catalog_open_action(doc, value)?,
            b"PageMode" => {
                if !matches!(deref(doc, value)?, Object::Name(_)) {
                    return Err("source PDF catalog /PageMode must be a name".into());
                }
            }
            b"StructTreeRoot" => {
                let structure = obj_dict(doc, value)?;
                let nonempty_k = match structure.get(b"K") {
                    Ok(k) => match deref(doc, k)?.as_array() {
                        Ok(items) => !items.is_empty(),
                        Err(_) => true,
                    },
                    Err(_) => false,
                };
                if structure.has(b"ParentTree")
                    || structure.has(b"RoleMap")
                    || structure.has(b"ClassMap")
                    || nonempty_k
                {
                    return Err(
                        "source PDF has a nonempty structure tree that cannot be remapped safely"
                            .into(),
                    );
                }
            }
            _ => {
                return Err(format!(
                    "source PDF catalog key {:?} has page/document semantics that cannot be retained safely",
                    String::from_utf8_lossy(key)
                ));
            }
        }
    }
    Ok(catalog)
}

/// The single-source catalog copier can safely retain the /Dests name tree:
/// GraphCloner remaps selected page references and rejects dangling ones.
/// Other name-tree contexts (JavaScript, embedded files, etc.) need their own
/// merge/remapping policy and remain explicit admission errors.
fn validate_catalog_names(doc: &Document, value: &Object) -> Result<(), String> {
    let names = obj_dict(doc, value)?;
    if names.iter().any(|(key, _)| key != b"Dests") {
        return Err("source PDF catalog /Names contains an unsupported name-tree context".into());
    }
    if let Ok(dests) = names.get(b"Dests") {
        validate_destination_name_tree(doc, dests, &mut HashSet::new(), 0)?;
    }
    Ok(())
}

fn validate_destination_name_tree(
    doc: &Document,
    object: &Object,
    seen: &mut HashSet<ObjectId>,
    depth: usize,
) -> Result<(), String> {
    if depth > 64 {
        return Err("source PDF destination name tree nesting exceeds 64".into());
    }
    if let Object::Reference(id) = object
        && !seen.insert(*id)
    {
        return Err("cycle or repeated node in source PDF destination name tree".into());
    }
    let node = deref(doc, object)?
        .as_dict()
        .map_err(|e| format!("source PDF destination name-tree node is not a dictionary: {e}"))?;
    if node
        .iter()
        .any(|(key, _)| key != b"Names" && key != b"Kids" && key != b"Limits")
    {
        return Err("source PDF destination name tree has unsupported node entries".into());
    }
    let names = node.get(b"Names").ok();
    let kids = node.get(b"Kids").ok();
    if names.is_some() == kids.is_some() {
        return Err(
            "source PDF destination name-tree node must have exactly one of /Names or /Kids".into(),
        );
    }
    if let Some(names) = names {
        let names = deref(doc, names)?
            .as_array()
            .map_err(|e| format!("source PDF destination name-tree /Names is not an array: {e}"))?;
        if names.len() % 2 != 0 {
            return Err("source PDF destination name-tree /Names has an odd item count".into());
        }
        for pair in names.as_chunks::<2>().0 {
            let name = &pair[0];
            if !matches!(deref(doc, name)?, Object::String(_, _) | Object::Name(_)) {
                return Err("source PDF destination name-tree key is not a string or name".into());
            }
            validate_destination_value(doc, &pair[1])?;
        }
    } else if let Some(kids) = kids {
        let kids = deref(doc, kids)?
            .as_array()
            .map_err(|e| format!("source PDF destination name-tree /Kids is not an array: {e}"))?;
        for child in kids {
            validate_destination_name_tree(doc, child, seen, depth + 1)?;
        }
    }
    if let Ok(limits) = node.get(b"Limits") {
        let limits = deref(doc, limits)?.as_array().map_err(|e| {
            format!("source PDF destination name-tree /Limits is not an array: {e}")
        })?;
        if limits.len() != 2
            || limits
                .iter()
                .any(|value| !matches!(deref(doc, value), Ok(Object::String(_, _))))
        {
            return Err("source PDF destination name-tree /Limits must contain two strings".into());
        }
    }
    Ok(())
}

fn validate_destination_value(doc: &Document, value: &Object) -> Result<(), String> {
    let destination = match deref(doc, value)? {
        Object::Array(items) => items,
        Object::Dictionary(dict) => {
            if dict.iter().any(|(key, _)| key != b"D") {
                return Err("source PDF destination dictionary has unsupported entries".into());
            }
            deref(
                doc,
                dict.get(b"D")
                    .map_err(|e| format!("source PDF destination dictionary has no /D: {e}"))?,
            )?
            .as_array()
            .map_err(|e| format!("source PDF destination dictionary /D is not an array: {e}"))?
        }
        _ => {
            return Err(
                "source PDF named destination is not an array or destination dictionary".into(),
            );
        }
    };
    if destination.is_empty() || !matches!(destination.first(), Some(Object::Reference(_))) {
        return Err("source PDF destination array must begin with a page reference".into());
    }
    Ok(())
}

fn validate_catalog_open_action(doc: &Document, value: &Object) -> Result<(), String> {
    let action = obj_dict(doc, value).map_err(|_| {
        "source PDF catalog /OpenAction must be a supported /GoTo action".to_owned()
    })?;
    if action
        .iter()
        .any(|(key, _)| key != b"Type" && key != b"S" && key != b"D")
    {
        return Err("source PDF catalog /OpenAction has unsupported action entries".into());
    }
    if let Some(action_type) = action.get(b"Type").ok()
        && deref(doc, action_type)?.as_name().ok() != Some(b"Action".as_slice())
    {
        return Err("source PDF catalog /OpenAction /Type must be /Action".into());
    }
    let action_kind = action
        .get(b"S")
        .map_err(|e| format!("source PDF catalog /OpenAction has no /S action type: {e}"))?;
    if deref(doc, action_kind)?.as_name().ok() != Some(b"GoTo".as_slice()) {
        return Err("source PDF catalog /OpenAction must use /S /GoTo".into());
    }
    let destination = action
        .get(b"D")
        .map_err(|e| format!("source PDF catalog /OpenAction has no /D destination: {e}"))?;
    match deref(doc, destination)? {
        Object::Array(items) if !items.is_empty() => {
            if !matches!(items.first(), Some(Object::Reference(_))) {
                return Err(
                    "source PDF /OpenAction GoTo destination must begin with a page reference"
                        .into(),
                );
            }
        }
        Object::Name(_) | Object::String(_, _) => {}
        _ => {
            return Err(
                "source PDF /OpenAction GoTo /D must be a destination array or name".into(),
            );
        }
    }
    Ok(())
}

fn add_overlay_form(
    target: &mut Document,
    page: &mut Dictionary,
    overlay_pdf: &ParsedPdf,
    overlay_page_id: ObjectId,
    display_to_source: [f64; 6],
    clip: [f64; 4],
    struct_parent_key: Option<i64>,
) -> Result<ObjectId, String> {
    let overlay = &overlay_pdf.doc;
    let overlay_page = overlay
        .get_dictionary(overlay_page_id)
        .map_err(|e| e.to_string())?;
    let geometry = page_geometry(overlay, overlay_page)?;
    let content = contents_bytes(overlay, overlay_page)?;
    let mut cloned_objects = std::collections::HashMap::new();
    let mut cloner = GraphCloner::new(overlay_pdf, target, None, &mut cloned_objects, (0, 0));
    let resources = match inherited_optional(overlay, overlay_page, b"Resources")? {
        Some(value) => cloner.clone_object(value, None)?,
        None => Object::Dictionary(Dictionary::new()),
    };
    let group = overlay_page
        .get(b"Group")
        .ok()
        .map(|v| cloner.clone_object(v, None))
        .transpose()?;
    drop(cloner);
    let mut form = Dictionary::new();
    form.set("Type", "XObject");
    form.set("Subtype", "Form");
    form.set("FormType", 1);
    form.set(
        "BBox",
        geometry
            .crop
            .iter()
            .map(|v| form_number(*v))
            .collect::<Result<Vec<_>, _>>()?,
    );
    form.set(
        "Matrix",
        geometry
            .page_to_display
            .iter()
            .map(|v| form_number(*v))
            .collect::<Result<Vec<_>, _>>()?,
    );
    form.set("Resources", resources);
    if let Some(key) = struct_parent_key {
        form.set("StructParents", key);
    }
    if let Some(group) = group {
        form.set("Group", group);
    }
    let form_id = target.add_object(Stream::new(form, content));
    let mut resources = match page.get(b"Resources") {
        Ok(value) => obj_dict(target, value)?.clone(),
        Err(_) => Dictionary::new(),
    };
    let mut xobjects = resources
        .get(b"XObject")
        .ok()
        .map(|v| obj_dict(target, v).cloned())
        .transpose()?
        .unwrap_or_default();
    let mut name = b"SDOCXOverlay".to_vec();
    let mut suffix = 0;
    while xobjects.has(&name) {
        suffix += 1;
        name = format!("SDOCXOverlay{suffix}").into_bytes();
    }
    xobjects.set(name.clone(), form_id);
    resources.set("XObject", xobjects);
    page.set("Resources", resources);
    let command = format!(
        "n q {} {} {} {} re W n {} {} {} {} {} {} cm /{} Do Q\n",
        clip[0],
        clip[1],
        clip[2] - clip[0],
        clip[3] - clip[1],
        display_to_source[0],
        display_to_source[1],
        display_to_source[2],
        display_to_source[3],
        display_to_source[4],
        display_to_source[5],
        String::from_utf8_lossy(&name),
    );
    let depth = source_graphics_state_depth(&contents_bytes(target, page)?)?;
    let original = match page.get(b"Contents") {
        Ok(contents) => content_items(target, contents)?,
        Err(_) => Vec::new(),
    };
    let prefix_id = target.add_object(Stream::new(Dictionary::new(), b"q\n".to_vec()));
    let mut balance = Vec::with_capacity((depth + 2) * 2);
    balance.extend_from_slice(b"n\n");
    for _ in 0..=depth {
        balance.extend_from_slice(b"Q\n");
    }
    let balance_id = target.add_object(Stream::new(Dictionary::new(), balance));
    let content_id = target.add_object(Stream::new(Dictionary::new(), command.into_bytes()));
    let mut contents = vec![prefix_id.into()];
    contents.extend(original);
    contents.push(balance_id.into());
    contents.push(content_id.into());
    page.set("Contents", contents);
    Ok(form_id)
}

#[cfg(test)]
const SDK_OVERLAY_PDF_UNITS_PER_NOTE_UNIT_AT_96_DPI: f64 = 0.75;

/// Reproduce the measured SingleX integer AddPage height calculation. Query height and
/// physical output height remain separate because this truncating scale can undershoot.
fn native_surface_height(
    output_width: i32,
    query_height: i32,
    note_width: i32,
) -> Result<i32, String> {
    if output_width <= 0 || query_height <= 0 || note_width <= 0 {
        return Err("native page dimensions must be positive".into());
    }
    let height = output_width
        .checked_mul(query_height)
        .ok_or("native output page height overflow")?
        / note_width;
    if height <= 0 {
        return Err("native output page height is empty".into());
    }
    Ok(height)
}

/// Map a full-note SDK overlay PDF page to one measured imported source surface.
fn imported_overlay_placement(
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
fn note_canvas_to_physical_affine(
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

/// Wrap a full-note overlay with an independent physical page box and clip. The scene
/// retains complete selected object paths; only the PDF page's physical surface clips ink.
#[cfg(test)]
fn constrain_overlay_page(
    bytes: &[u8],
    page_number: u32,
    query_offset: i32,
    note_width: i32,
    note_height: i32,
    physical_size: [i32; 2],
    overlay_pdf_units_per_note_unit: f64,
) -> Result<Vec<u8>, String> {
    let mut pdf = Document::load_mem(bytes)
        .map(ParsedPdf::new)
        .map_err(|error| error.to_string())?;
    constrain_overlay_page_in_document(
        &mut pdf,
        page_number,
        query_offset,
        note_width,
        note_height,
        physical_size,
        overlay_pdf_units_per_note_unit,
    )?;
    let mut output = Vec::new();
    pdf.doc
        .save_to(&mut output)
        .map_err(|error| error.to_string())?;
    Ok(output)
}

fn constrain_overlay_page_in_document(
    overlay: &mut ParsedPdf,
    page_number: u32,
    query_offset: i32,
    note_width: i32,
    note_height: i32,
    physical_size: [i32; 2],
    overlay_pdf_units_per_note_unit: f64,
) -> Result<(), String> {
    let [physical_width, physical_height] = physical_size;
    if query_offset < 0
        || note_width <= 0
        || note_height <= 0
        || physical_width <= 0
        || physical_height <= 0
        || query_offset >= note_height
    {
        return Err("note and physical surface dimensions must be positive".into());
    }
    // Constraining a page changes its geometry and contents, leaving the page tree intact.
    let page_id = *overlay
        .pages
        .get(&page_number)
        .ok_or("missing overlay page")?;
    let pdf = &mut overlay.doc;
    let page = pdf
        .get_dictionary(page_id)
        .map_err(|error| error.to_string())?
        .clone();
    let geometry = page_geometry(pdf, &page)?;
    if !overlay_pdf_units_per_note_unit.is_finite() || overlay_pdf_units_per_note_unit <= 0.0 {
        return Err("overlay PDF scale must be finite and positive".into());
    }
    let expected_crop = [
        0.0,
        0.0,
        f64::from(note_width) * overlay_pdf_units_per_note_unit,
        f64::from(note_height) * overlay_pdf_units_per_note_unit,
    ];
    if geometry.page_to_display != [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]
        || geometry
            .crop
            .iter()
            .zip(expected_crop)
            .any(|(actual, expected)| (actual - expected).abs() > 1e-6)
    {
        return Err("SDK overlay page must have an origin-zero, unrotated 96-DPI scene box".into());
    }
    let content = contents_bytes(pdf, &page)?;
    let [pdf_scale, _, _, _, _, translate_y] = note_canvas_to_physical_affine(
        [f64::from(note_width), f64::from(note_height)],
        f64::from(query_offset),
        [f64::from(physical_width), f64::from(physical_height)],
        overlay_pdf_units_per_note_unit,
    )?;
    let prefix = format!(
        "q 0 0 {physical_width} {physical_height} re W n {pdf_scale:.12} 0 0 {pdf_scale:.12} 0 {translate_y:.12} cm\n"
    );
    let prefix_id = pdf.add_object(Stream::new(Dictionary::new(), prefix.into_bytes()));
    let body_id = pdf.add_object(Stream::new(Dictionary::new(), content));
    let suffix_id = pdf.add_object(Stream::new(Dictionary::new(), b"Q\n".to_vec()));
    let dict = pdf
        .get_dictionary_mut(page_id)
        .map_err(|error| error.to_string())?;
    dict.set(
        "MediaBox",
        vec![
            0.into(),
            0.into(),
            physical_width.into(),
            physical_height.into(),
        ],
    );
    dict.set(
        "CropBox",
        vec![
            0.into(),
            0.into(),
            physical_width.into(),
            physical_height.into(),
        ],
    );
    dict.set("Rotate", 0);
    dict.set("UserUnit", 1);
    dict.set(
        "Contents",
        vec![prefix_id.into(), body_id.into(), suffix_id.into()],
    );
    Ok(())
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
fn transform_point(matrix: [f64; 6], point: [f64; 2]) -> [f64; 2] {
    [
        matrix[0] * point[0] + matrix[2] * point[1] + matrix[4],
        matrix[1] * point[0] + matrix[3] * point[1] + matrix[5],
    ]
}

#[cfg(test)]
mod tests;
