#[path = "support/pdf_stroke.rs"]
mod pdf_stroke;
#[path = "support/mod.rs"]
mod support;

use lopdf::{
    Dictionary, Document as PdfDocument, Object, ObjectId, Stream, content::Content, dictionary,
};
use sdocx::{
    ArchiveResource, ArchiveResourceContent, BackgroundDiagnostic, BoundingBox, Document,
    ObjectSpanLayoutConstraint, ObjectSpanLayoutOption, PageElement, PdfError, PdfOptions,
    PdfPaperRectangle, RichTextBox, RichTextObjectSpan, RichTextParagraph, RichTextParagraphType,
    RichTextSpan, RichTextSpanType, SpanIntervalType, fonts::FontBook, parse_media_manifest_bytes,
    render_layout_pages_pdf_detailed_with_fonts,
};

use pdf_stroke::{content_has_stroke_segment, number, page_has_stroke_segment};
use support::binary_records::{self, frame_with_numeric_masks as frame};

const NOTE_WIDTH: u32 = 1812;
const NOTE_HEIGHT: u32 = 15_372;
const SEGMENT_HEIGHT: u32 = 1527;
const PDF_BINDING: u32 = 42;
const SOURCE_WIDTH: f32 = 726.204_3;
const SOURCE_HEIGHT: f32 = 595.440_06;
// The two uncompressed samples straddle the first 1485-unit source-page edge.
const CROSSING_STROKE: [[f64; 2]; 2] = [[100.0, 1460.0], [300.0, 1550.0]];

fn parsed_body_optional_size(text: &str, size: Option<f32>) -> RichTextBox {
    let units: Vec<_> = text.encode_utf16().collect();
    let mut common = (units.len() as u32).to_le_bytes().to_vec();
    common.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
    common.extend(u32::from(size.is_some()).to_le_bytes());
    if let Some(size) = size {
        common.extend(24_u16.to_le_bytes());
        for value in [3, 0, units.len() as u32, 1, size.to_bits(), 0] {
            common.extend(value.to_le_bytes());
        }
    }
    common.extend(0_u32.to_le_bytes());
    common.extend([0; 16]);
    common.push(0);
    common.extend(0_u16.to_le_bytes());
    common.extend([0; 8]);
    let fixed = [
        5500_u32.to_le_bytes().to_vec(),
        0_u16.to_le_bytes().to_vec(),
        0_i64.to_le_bytes().to_vec(),
        [0.0_f64; 4]
            .into_iter()
            .flat_map(f64::to_le_bytes)
            .collect(),
        vec![0; 5],
    ]
    .concat();
    let base = binary_records::frame(0, &[], &fixed, &[]);
    let body = binary_records::text_object(&base, true, &binary_records::sized(&common));
    let title = binary_records::text_object(&base, false, &[]);
    let mut note = [
        vec![0; 6],
        5500_u32.to_le_bytes().to_vec(),
        0_u16.to_le_bytes().to_vec(),
        0_u32.to_le_bytes().to_vec(),
        vec![0; 16],
        [500_u32, 1600, 0, 0, 4000]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect(),
        binary_records::sized(&title),
        binary_records::sized(&body),
    ]
    .concat();
    let length = note.len() as u32;
    note[..4].copy_from_slice(&length.to_le_bytes());
    sdocx::parse_note_bytes(&note).unwrap().body
}

fn media_manifest_entries(entries: &[(u32, &str)]) -> sdocx::MediaManifest {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&5500_u32.to_le_bytes());
    bytes.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (binding, file_name) in entries {
        let mut record = Vec::new();
        record.extend_from_slice(&binding.to_le_bytes());
        record.extend_from_slice(&(file_name.len() as u16).to_le_bytes());
        for unit in file_name.encode_utf16() {
            record.extend_from_slice(&unit.to_le_bytes());
        }
        record.extend_from_slice(&[0, 0]);
        record.extend_from_slice(&1_u16.to_le_bytes());
        record.extend_from_slice(&0_i64.to_le_bytes());
        record.push(0);
        bytes.extend_from_slice(&(record.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&record);
    }
    bytes.extend_from_slice(b"EOFX");
    parse_media_manifest_bytes(&bytes).expect("test manifest is valid")
}

fn media_manifest() -> sdocx::MediaManifest {
    media_manifest_entries(&[(PDF_BINDING, "paper.pdf")])
}

fn bbox(x0: f64, y0: f64, x1: f64, y1: f64) -> BoundingBox {
    BoundingBox {
        x_min: x0,
        y_min: y0,
        x_max: x1,
        y_max: y1,
    }
}

fn encoded_stroke(rotation_degrees: Option<f32>, generated: bool) -> Vec<u8> {
    let mut base = 5500_u32.to_le_bytes().to_vec();
    let uuid = "00000000-0000-0000-0000-000000000042";
    base.extend_from_slice(&(uuid.len() as u16).to_le_bytes());
    base.extend_from_slice(uuid.as_bytes());
    base.extend_from_slice(&1_i64.to_le_bytes());
    let mut channels: Vec<_> = CROSSING_STROKE
        .into_iter()
        .flatten()
        .flat_map(f64::to_le_bytes)
        .collect();
    base.extend_from_slice(&channels);
    base.extend_from_slice(&0_i32.to_le_bytes());
    base.push(0);
    let mut base_flexible = Vec::new();
    if let Some(rotation) = rotation_degrees {
        base_flexible.extend_from_slice(&rotation.to_le_bytes());
    }
    let base_frame = frame(
        0,
        1 << 3,
        0x6000 | u32::from(rotation_degrees.is_some()),
        &base,
        &base_flexible,
    );

    for value in [0.8_f32, 0.8] {
        channels.extend_from_slice(&value.to_le_bytes());
    }
    for value in [100_i32, 110] {
        channels.extend_from_slice(&value.to_le_bytes());
    }
    let mut fixed = 2_u16.to_le_bytes().to_vec();
    fixed.extend(channels);
    fixed.extend_from_slice(&[1, 0]);
    let mut style = 0xff20_6090_u32.to_le_bytes().to_vec();
    style.extend_from_slice(&8.0_f32.to_le_bytes());
    let property_mask = if generated { 0 } else { 1 << 10 };
    let stroke_frame = frame(1, property_mask, (1 << 2) | (1 << 3), &fixed, &style);
    [base_frame, stroke_frame].concat()
}

fn source_pdf_pages(rotate: i64, user_unit: i64, sizes: &[[f32; 2]]) -> Vec<u8> {
    let mut pdf = PdfDocument::with_version("1.7");
    let pages_id = pdf.new_object_id();
    let image_id = pdf.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 1,
            "Height" => 1, "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
        },
        vec![0x31, 0x62, 0x93],
    ));
    let content_id = pdf.add_object(Stream::new(
        Dictionary::new(),
        b"q 1 0 0 1 70 80 cm /Im0 Do Q\n0.1 0.2 0.8 RG 2 w 8 12 m 700 560 l S\n".to_vec(),
    ));
    let mut kids = Vec::new();
    for [width, height] in sizes {
        let page_id = pdf.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), f64::from(*width).into(), f64::from(*height).into()],
            "Rotate" => rotate, "UserUnit" => user_unit,
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image_id } },
            "Contents" => content_id,
        });
        kids.push(page_id.into());
    }
    pdf.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => kids, "Count" => sizes.len() as i64,
        }),
    );
    let root_id = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    pdf.trailer.set("Root", root_id);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    bytes
}

fn document_with_records(
    paper: bool,
    rotation: Option<f32>,
    source_rotation: i64,
    user_unit: i64,
    generated: bool,
    saved_records: &[[i32; 6]],
    source_sizes: &[[f32; 2]],
) -> Document {
    let mut records = Vec::new();
    if paper {
        // The native default page color is opaque near-white, not the parser's
        // implicit ARGB zero value.
        records.extend_from_slice(&0xfffc_fcfc_u32.to_le_bytes());
        records.extend_from_slice(&(saved_records.len() as u16).to_le_bytes());
        for record in saved_records {
            for value in record {
                records.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    let object = support::object(1, &encoded_stroke(rotation, generated), &[]);
    if paper {
        records.extend_from_slice(&0_u32.to_le_bytes()); // template type follows PDF records
    }
    let field_mask = if paper {
        (1 << 5) | (1 << 8) | (1 << 9)
    } else {
        0
    };
    let raw_page = support::page(&[vec![object]], field_mask, &records);
    let mut document = sdocx::parse_bytes(&support::archive(&raw_page)).unwrap();
    assert!(matches!(
        document.pages[0].objects[0].content,
        sdocx::PageObjectContent::Stroke(ref stroke)
            if stroke
                .rendering
                .as_ref()
                .is_some_and(|rendering| rendering.properties.generated == generated)
    ));
    document.pages[0].width = NOTE_WIDTH;
    document.pages[0].height = NOTE_HEIGHT;
    document.metadata.page_mode = Some(1);
    document.metadata.default_page_dimensions = Some((1080, SEGMENT_HEIGHT));
    document.metadata.page_dimensions = Some((NOTE_WIDTH, NOTE_HEIGHT));
    document.metadata.flow_dimensions = Some((1080, 9162));
    document.metadata.flow_page_padding = Some((0, 0));
    document.metadata.orientation = Some(0);
    if paper {
        document.metadata.archive_resources = vec![ArchiveResource {
            name: "media/paper.pdf".into(),
            archive_id: None,
            content: ArchiveResourceContent::Opaque {
                data: source_pdf_pages(source_rotation, user_unit, source_sizes),
            },
        }];
        document.metadata.media_manifest = Some(media_manifest());
    }
    document
}

fn document_with_generated(
    paper: bool,
    rotation: Option<f32>,
    source_rotation: i64,
    user_unit: i64,
    generated: bool,
) -> Document {
    document_with_records(
        paper,
        rotation,
        source_rotation,
        user_unit,
        generated,
        &[[PDF_BINDING as i32, 0, 0, 0, NOTE_WIDTH as i32, 1485]],
        &[[SOURCE_WIDTH, SOURCE_HEIGHT]],
    )
}

fn document(paper: bool, rotation: Option<f32>, source_rotation: i64, user_unit: i64) -> Document {
    document_with_generated(paper, rotation, source_rotation, user_unit, false)
}

fn export(document: &Document, indices: &[usize], dpi: f32) -> Result<sdocx::PdfOutput, PdfError> {
    export_with_fixed_axis(document, indices, dpi, None)
}

fn document_with_encoded_pdf_content(encoded: &[u8], filter: Object) -> Document {
    document_with_encoded_pdf_content_params(encoded, filter, None)
}

fn document_with_encoded_pdf_content_params(
    encoded: &[u8],
    filter: Object,
    params: Option<Object>,
) -> Document {
    document_with_encoded_stream(encoded, |_| {
        let mut dict = dictionary! { "Filter" => filter };
        if let Some(params) = params {
            dict.set("DecodeParms", params);
        }
        dict
    })
}

fn document_with_encoded_stream(
    encoded: &[u8],
    headers: impl FnOnce(&mut PdfDocument) -> Dictionary,
) -> Document {
    document_with_source_page(0, |source, page_id| {
        let content_id = source.get_page_contents(page_id)[0];
        let stream = Stream::new(headers(source), encoded.to_vec());
        *source.get_object_mut(content_id).unwrap() = Object::Stream(stream);
    })
}

fn document_with_source_page(
    rotation: i64,
    edit: impl FnOnce(&mut PdfDocument, ObjectId),
) -> Document {
    let mut note = document(true, None, rotation, 1);
    let ArchiveResourceContent::Opaque { data } = &mut note.metadata.archive_resources[0].content
    else {
        panic!("expected source PDF");
    };
    let mut source = PdfDocument::load_mem(data).unwrap();
    let page_id = source.get_pages()[&1];
    edit(&mut source, page_id);
    data.clear();
    source.save_to(data).unwrap();
    note
}

fn imported_contents(pdf: &PdfDocument) -> impl Iterator<Item = &Stream> {
    pdf.get_page_contents(pdf.get_pages()[&1])
        .into_iter()
        .map(|id| pdf.get_object(id).unwrap().as_stream().unwrap())
}

fn preserves_source_stream(pdf: &PdfDocument, bytes: &[u8], filter: Option<&Object>) -> bool {
    imported_contents(pdf)
        .any(|stream| stream.content == bytes && stream.dict.get(b"Filter").ok() == filter)
}

fn ascii_hex(bytes: &[u8], spaced: bool, terminated: bool) -> Vec<u8> {
    let separator = if spaced { " \n" } else { "" };
    let mut encoded: String = bytes
        .iter()
        .map(|b| format!("{b:02X}{separator}"))
        .collect();
    if terminated {
        encoded.push('>');
    }
    encoded.into_bytes()
}

fn ascii_hex_flate(plain: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(plain).unwrap();
    ascii_hex(&encoder.finish().unwrap(), false, true)
}

fn ascii_hex_flate_filter() -> Object {
    Object::Array(vec![
        Object::Name(b"ASCIIHexDecode".to_vec()),
        Object::Name(b"FlateDecode".to_vec()),
    ])
}

#[track_caller]
fn assert_invalid_page_content(document: &Document) {
    assert!(matches!(
        export(document, &[0], 96.0),
        Err(PdfError::InvalidPageSize { page_index: 0 })
    ));
}

#[track_caller]
fn assert_preserved_content(document: &Document, encoded: &[u8], filter: &Object) {
    let result = export(document, &[0], 96.0).unwrap();
    let output = PdfDocument::load_mem(&result.bytes).unwrap();
    assert!(preserves_source_stream(&output, encoded, Some(filter)));
}

#[test]
fn imported_ascii_hex_rejects_invalid_digits_and_unsupported_or_broken_chains() {
    let unsupported_chain = Object::Array(vec![
        Object::Name(b"ASCIIHexDecode".to_vec()),
        Object::Name(b"UnsupportedDecode".to_vec()),
    ]);
    for (encoded, filter) in [
        (b"GG>".to_vec(), Object::Name(b"ASCIIHexDecode".to_vec())),
        (b"00>".to_vec(), ascii_hex_flate_filter()),
        (b"00>".to_vec(), unsupported_chain),
    ] {
        assert_invalid_page_content(&document_with_encoded_pdf_content(&encoded, filter));
    }
}

#[test]
fn imported_ascii85_flate_accepts_explicit_default_predictor() {
    let encoded = b"Gap9`#il$e!n75;~>";
    let filter = Object::Array(vec![
        Object::Name(b"ASCII85Decode".to_vec()),
        Object::Name(b"FlateDecode".to_vec()),
    ]);
    for (params_dict, valid) in [
        (
            dictionary! { "Predictor" => 1, "Colors" => 3, "Columns" => 12, "BitsPerComponent" => 8 },
            true,
        ),
        (dictionary! { "Predictor" => 2 }, false),
        (dictionary! { "Predictor" => 1, "Columns" => 0 }, false),
        (
            dictionary! { "Predictor" => 1, "BitsPerComponent" => 3 },
            false,
        ),
        (dictionary! { "Predictor" => 1, "Unknown" => 1 }, false),
    ] {
        let params = Object::Array(vec![Object::Null, Object::Dictionary(params_dict)]);
        let note = document_with_encoded_pdf_content_params(encoded, filter.clone(), Some(params));
        if valid {
            assert_preserved_content(&note, encoded, &filter);
        } else {
            assert_invalid_page_content(&note);
        }
    }
}

#[test]
fn imported_ascii85_lzw_accepts_default_early_change() {
    let encoded = br"J/gr\&6&c~>";
    let filter = Object::Array(vec![
        Object::Name(b"ASCII85Decode".to_vec()),
        Object::Name(b"LZWDecode".to_vec()),
    ]);
    assert_eq!(
        Stream::new(dictionary! { "Filter" => filter.clone() }, encoded.to_vec())
            .decompressed_content()
            .unwrap(),
        b"q Q\n"
    );
    for (early_change, valid) in [(1, true), (0, false)] {
        let params = Object::Array(vec![
            Object::Null,
            Object::Dictionary(dictionary! {
                "EarlyChange" => early_change, "Predictor" => 1, "Colors" => 3,
                "Columns" => 12, "BitsPerComponent" => 8
            }),
        ]);
        let note = document_with_encoded_pdf_content_params(encoded, filter.clone(), Some(params));
        if valid {
            assert_preserved_content(&note, encoded, &filter);
        } else {
            assert_invalid_page_content(&note);
        }
    }
}

#[test]
fn imported_indirect_ascii_hex_flate_filter_is_decoded_and_preserved() {
    for (plain, valid) in [(b"q Q\n".as_slice(), true), (b"Q\n".as_slice(), false)] {
        let encoded = ascii_hex_flate(plain);
        let note = document_with_encoded_stream(&encoded, |source| {
            let hex = source.add_object(Object::Name(b"ASCIIHexDecode".to_vec()));
            let flate = source.add_object(Object::Name(b"FlateDecode".to_vec()));
            let filter = source.add_object(Object::Array(vec![
                Object::Reference(hex),
                Object::Reference(flate),
            ]));
            dictionary! { "Filter" => filter }
        });
        if !valid {
            assert_invalid_page_content(&note);
            continue;
        }
        let result = export(&note, &[0], 96.0).unwrap();
        let output = PdfDocument::load_mem(&result.bytes).unwrap();
        assert!(imported_contents(&output).any(|stream| {
            stream.content == encoded
                && matches!(stream.dict.get(b"Filter"), Ok(Object::Reference(_)))
        }));
    }
}

#[test]
fn imported_ascii_hex_flate_accepts_default_predictor() {
    let encoded = ascii_hex_flate(b"q Q\n");
    let filter = ascii_hex_flate_filter();
    for predictor in [1, 2] {
        let params = Object::Array(vec![
            Object::Null,
            Object::Dictionary(dictionary! { "Predictor" => predictor }),
        ]);
        let note = document_with_encoded_pdf_content_params(&encoded, filter.clone(), Some(params));
        if predictor == 1 {
            assert_preserved_content(&note, &encoded, &filter);
        } else {
            assert_invalid_page_content(&note);
        }
    }
}

#[test]
fn imported_ascii_hex_flate_accepts_indirect_default_parameters() {
    let encoded = ascii_hex_flate(b"q Q\n");
    let note = document_with_encoded_stream(&encoded, |source| {
        let hex_params = source.add_object(Object::Dictionary(dictionary! {}));
        let predictor = source.add_object(Object::Integer(1));
        let flate_params = source.add_object(Object::Dictionary(
            dictionary! { "Predictor" => Object::Reference(predictor) },
        ));
        let params = source.add_object(Object::Array(vec![
            Object::Reference(hex_params),
            Object::Reference(flate_params),
        ]));
        dictionary! { "Filter" => ascii_hex_flate_filter(), "DecodeParms" => params }
    });
    assert_preserved_content(&note, &encoded, &ascii_hex_flate_filter());
}

fn export_with_fixed_axis(
    document: &Document,
    indices: &[usize],
    dpi: f32,
    fixed_axis_size: Option<u32>,
) -> Result<sdocx::PdfOutput, PdfError> {
    let mut options = PdfOptions::default();
    options.dpi = dpi;
    options.pdf_paper_fixed_axis_size = fixed_axis_size;
    export_with_options(document, indices, &options)
}

fn export_with_options(
    document: &Document,
    indices: &[usize],
    options: &PdfOptions,
) -> Result<sdocx::PdfOutput, PdfError> {
    let layout = sdocx::layout_document(document);
    render_layout_pages_pdf_detailed_with_fonts(
        document,
        &layout,
        indices,
        &Default::default(),
        options,
        &FontBook::default(),
    )
}

fn rich_text(text: &str, object_spans: Vec<RichTextObjectSpan>) -> RichTextBox {
    let length = text.encode_utf16().count() as u32;
    let paragraph_count = text.chars().filter(|character| *character == '\n').count() as u32 + 1;
    RichTextBox {
        text_area_type: None,
        bbox: BoundingBox::default(),
        rotation_degrees: None,
        text: text.to_owned(),
        color: None,
        highlight_color: None,
        underline: false,
        font_size: None,
        runs: Vec::new(),
        spans: vec![
            RichTextSpan {
                kind: RichTextSpanType::FontSize,
                start_utf16: 0,
                end_utf16: length,
                interval_type: SpanIntervalType::ClosedOpen,
                payload: 18.0_f32.to_le_bytes().to_vec(),
            },
            RichTextSpan {
                kind: RichTextSpanType::ForegroundColor,
                start_utf16: 0,
                end_utf16: length,
                interval_type: SpanIntervalType::ClosedOpen,
                payload: 0xff00_0000_u32.to_le_bytes().to_vec(),
            },
        ],
        paragraphs: vec![
            RichTextParagraph {
                kind: RichTextParagraphType::Alignment,
                start_paragraph: 0,
                end_paragraph: paragraph_count,
                payload: 0_u32.to_le_bytes().to_vec(),
            },
            RichTextParagraph {
                kind: RichTextParagraphType::ParsingState,
                start_paragraph: 0,
                end_paragraph: paragraph_count,
                payload: 1_u32.to_le_bytes().to_vec(),
            },
        ],
        object_spans,
        text_sections: Vec::new(),
        margins: None,
        gravity: None,
    }
}

fn page_box(pdf: &PdfDocument, page_number: u32) -> [f64; 4] {
    let id = pdf.get_pages()[&page_number];
    let values = pdf
        .get_dictionary(id)
        .unwrap()
        .get(b"MediaBox")
        .unwrap()
        .as_array()
        .unwrap();
    values
        .iter()
        .map(|value| {
            value
                .as_float()
                .map(f64::from)
                .or_else(|_| value.as_i64().map(|integer| integer as f64))
                .unwrap()
        })
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

fn resolve_dictionary_entry<'a>(
    pdf: &'a PdfDocument,
    dictionary: &'a Dictionary,
    key: &[u8],
) -> Option<&'a Dictionary> {
    let object = dictionary.get(key).ok()?;
    let (_, object) = pdf.dereference(object).ok()?;
    object.as_dict().ok()
}

fn invoked_xobjects<'a>(
    pdf: &'a PdfDocument,
    xobjects: &'a Dictionary,
    content: &'a Content,
    subtype: &'a [u8],
) -> impl Iterator<Item = &'a Stream> {
    content
        .operations
        .iter()
        .filter(|operation| operation.operator == "Do")
        .filter_map(move |operation| {
            let name = operation.operands.first()?.as_name().ok()?;
            let object = xobjects.get(name).ok()?;
            let (_, object) = pdf.dereference(object).ok()?;
            let stream = object.as_stream().ok()?;
            (stream.dict.get(b"Subtype").ok()?.as_name().ok()? == subtype).then_some(stream)
        })
}

fn page_invokes_xobject(
    pdf: &PdfDocument,
    page_number: u32,
    subtype: &[u8],
    matches: impl Fn(&Stream, &Dictionary) -> bool,
) -> bool {
    let Some(page_id) = pdf.get_pages().get(&page_number).copied() else {
        return false;
    };
    let Some(resources) = pdf
        .get_dictionary(page_id)
        .ok()
        .and_then(|page| resolve_dictionary_entry(pdf, page, b"Resources"))
    else {
        return false;
    };
    let Some(xobjects) = resolve_dictionary_entry(pdf, resources, b"XObject") else {
        return false;
    };
    let Ok(bytes) = pdf.get_page_content(page_id) else {
        return false;
    };
    let Ok(content) = Content::decode(&bytes) else {
        return false;
    };
    invoked_xobjects(pdf, xobjects, &content, subtype).any(|stream| matches(stream, resources))
}

fn page_references_image_size(
    pdf: &PdfDocument,
    page_number: u32,
    width: i64,
    height: i64,
) -> bool {
    page_invokes_xobject(pdf, page_number, b"Image", |image, _| {
        image.dict.get(b"Width").and_then(Object::as_i64).ok() == Some(width)
            && image.dict.get(b"Height").and_then(Object::as_i64).ok() == Some(height)
    })
}

fn form_has_stroke_segment(
    pdf: &PdfDocument,
    form: &lopdf::Stream,
    inherited_resources: &Dictionary,
    depth: usize,
    start: [f64; 2],
    end: [f64; 2],
    epsilon: f64,
) -> bool {
    if depth > 16 {
        return false;
    }
    let Ok(bytes) = form.decompressed_content() else {
        return false;
    };
    let Ok(content) = Content::decode(&bytes) else {
        return false;
    };
    if content_has_stroke_segment(&content, start, end, epsilon) {
        return true;
    }

    let resources =
        resolve_dictionary_entry(pdf, &form.dict, b"Resources").unwrap_or(inherited_resources);
    let Some(xobjects) = resolve_dictionary_entry(pdf, resources, b"XObject") else {
        return false;
    };
    invoked_xobjects(pdf, xobjects, &content, b"Form").any(|nested| {
        form_has_stroke_segment(pdf, nested, resources, depth + 1, start, end, epsilon)
    })
}

fn page_invokes_crossing_stroke_form(pdf: &PdfDocument, page_number: u32) -> bool {
    let [start, end] = CROSSING_STROKE;
    page_invokes_stroke_segment_form(pdf, page_number, start, end, 0.0)
}

fn page_invokes_stroke_segment_form(
    pdf: &PdfDocument,
    page_number: u32,
    start: [f64; 2],
    end: [f64; 2],
    epsilon: f64,
) -> bool {
    page_invokes_xobject(pdf, page_number, b"Form", |form, resources| {
        form_has_stroke_segment(pdf, form, resources, 0, start, end, epsilon)
    })
}

fn page_has_crossing_stroke(pdf: &PdfDocument, page_number: u32) -> bool {
    let [start, end] = CROSSING_STROKE;
    page_has_stroke_segment(pdf, page_number, start, end, 0.0)
        || page_invokes_crossing_stroke_form(pdf, page_number)
}

fn mixed_page_list() -> Document {
    let mut note = document_with_records(
        true,
        None,
        0,
        1,
        false,
        &[[
            PDF_BINDING as i32,
            0,
            0,
            0,
            NOTE_WIDTH as i32,
            NOTE_WIDTH as i32,
        ]],
        &[[612., 612.]],
    );
    note.metadata.page_mode = Some(0);
    note.metadata.page_dimensions = Some((NOTE_WIDTH, NOTE_WIDTH));
    note.metadata.flow_dimensions = Some((NOTE_WIDTH, NOTE_WIDTH * 2));
    note.pages[0].height = NOTE_WIDTH;
    let mut ordinary = note.pages[0].clone();
    ordinary.uuid = "ordinary".into();
    ordinary.template = None;
    ordinary.background = Default::default();
    note.pages.push(ordinary);
    note
}

#[test]
fn page_list_preserves_paper_size_and_ink_across_mixed_repeated_selections() {
    let note = mixed_page_list();
    for dpi in [72., 144.] {
        let selection = [1, 0, 0, 1];
        let output = export(&note, &selection, dpi).unwrap();
        let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
        assert_eq!(pdf.get_pages().len(), selection.len());
        assert_eq!(output.pages.len(), selection.len());
        for (i, report) in output.pages.iter().enumerate() {
            assert_eq!(report.page_index, selection[i]);
            assert_eq!(report.source_page_index, selection[i]);
            assert!(report.paper_page.is_none());
            assert!(report.background_diagnostics.is_empty());
            let number = (i + 1) as u32;
            if selection[i] == 0 {
                assert_eq!(page_box(&pdf, number), [0., 0., 612., 612.]);
                assert!(page_invokes_crossing_stroke_form(&pdf, number));
                assert!(page_references_image_size(&pdf, number, 1, 1));
            } else {
                let side = f64::from(NOTE_WIDTH) * 72. / f64::from(dpi);
                assert_eq!(page_box(&pdf, number), [0., 0., side, side]);
                assert!(page_has_crossing_stroke(&pdf, number));
                assert!(!page_references_image_size(&pdf, number, 1, 1));
            }
        }
    }
}

fn samsung_sized_pdf(note: &Document, selection: &[usize], dpi: f32) -> PdfDocument {
    let mut options = PdfOptions::default();
    options.samsung_page_size = true;
    options.dpi = dpi;
    let output = export_with_options(note, selection, &options).unwrap();
    PdfDocument::load_mem(&output.bytes).unwrap()
}

#[test]
fn samsung_sheet_size_follows_each_plain_page_even_in_mixed_selections() {
    let mut note = page_list_with_bitmap_ink();
    note.pages[1].objects = note.pages[0].objects.clone();
    for (width, height, expected) in [(1080, 1527, 848.), (1920, 1080, 337.), (1206, 1705, 848.)] {
        note.pages[1].width = width;
        note.pages[1].height = height;
        let single = samsung_sized_pdf(&note, &[1], 96.);
        let mixed = samsung_sized_pdf(&note, &[1, 0, 0, 1], 96.);
        let plain = [0., 0., 600., expected];
        let expected_matrix = bitmap_ink_matrix(600. / width as f32, expected as f32);
        for (pdf, page) in [(&single, 1), (&mixed, 1), (&mixed, 4)] {
            assert_eq!(page_box(pdf, page), plain);
            let bytes = pdf.get_page_content(pdf.get_pages()[&page]).unwrap();
            let content = Content::decode(&bytes).unwrap();
            assert!(
                places_image(&content, expected_matrix),
                "{width} × {height}, {content:?}"
            );
        }
        for page in [2, 3] {
            assert_eq!(page_box(&mixed, page), [0., 0., 612., 612.]);
            assert!(page_references_image_size(&mixed, page, 1, 1));
        }
    }
}

#[test]
fn samsung_sheet_size_rejects_empty_and_oversized_heights_at_the_output_index() {
    let mut note = mixed_page_list();
    let mut options = PdfOptions::default();
    options.samsung_page_size = true;
    for (width, height) in [(1080, 1), (10, 241), (1080, 4_000_000)] {
        note.pages[1].width = width;
        note.pages[1].height = height;
        assert!(matches!(
            export_with_options(&note, &[0, 0, 1], &options),
            Err(PdfError::InvalidPageSize { page_index: 2 })
        ));
    }
}

fn page_list_with_mismatched_paper() -> Document {
    let mut note = mixed_page_list();
    let mut shorter = note.pages[0].clone();
    shorter.uuid = "shorter".into();
    shorter.height -= 20;
    shorter.background.pdf_paper.as_mut().unwrap()[0].rectangle =
        PdfPaperRectangle::Integer([0, 0, shorter.width as i32, shorter.height as i32]);
    note.pages.push(shorter);
    note
}

#[test]
fn samsung_sheet_size_keeps_the_dpi_fallback_for_rasterized_imports() {
    let note = page_list_with_mismatched_paper();
    for (dpi, width, height) in [(96., 1359., 1344.), (144., 906., 896.)] {
        let mixed = samsung_sized_pdf(&note, &[2, 0, 1], dpi);
        let without_preserved_paper = samsung_sized_pdf(&note, &[2, 1], dpi);
        assert_eq!(page_box(&mixed, 2), [0., 0., 612., 612.]);
        for (pdf, plain) in [(&mixed, 3), (&without_preserved_paper, 2)] {
            assert_eq!(page_box(pdf, 1), [0., 0., width, height]);
            assert_eq!(page_box(pdf, plain), [0., 0., 600., 600.]);
        }
    }
}

fn page_list_with_bitmap_ink() -> Document {
    page_list_with_bitmap_stroke(29., 249.)
}

fn page_list_with_bitmap_stroke(top: f64, bottom: f64) -> Document {
    let mut note = mixed_page_list();
    let stroke = note.pages[0].strokes_mut().next().unwrap();
    stroke.bbox = bbox(945., top, 1047., bottom);
    stroke.points = vec![
        sdocx::Point { x: 945., y: top },
        sdocx::Point {
            x: 1047.,
            y: bottom,
        },
    ];
    stroke.pen_width = 4.;
    stroke.tilts = vec![0.; 2];
    stroke.orientations = vec![0.; 2];
    let saved = stroke.rendering.as_mut().unwrap();
    saved.metadata.as_mut().unwrap().bbox = stroke.bbox;
    saved.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.InkPen2".into());
    saved.advanced_settings = Some("9;".into());
    saved.tool_type_raw = 2;
    saved.properties.compressed = true;
    saved.properties.stylus_channels = true;
    saved.properties.millisecond_timestamps = true;
    saved.properties.binary_added = true;
    saved.style = sdocx::StrokeStyle::default();
    saved.style.pen_size = Some(4.);
    saved.style.particle_density = Some(1);
    note
}

fn bitmap_ink_matrix(scale: f32, sheet_height: f32) -> [f32; 6] {
    let [left, top, right, bottom] = [939., 23., 1053., 255.].map(|edge| edge * scale);
    [
        right - left,
        0.,
        0.,
        bottom - top,
        left,
        sheet_height - bottom,
    ]
}

fn form_places_bitmap_ink(pdf: &PdfDocument, page: u32, expected: [f32; 6]) -> bool {
    page_invokes_xobject(pdf, page, b"Form", |form, _| {
        let bytes = form
            .decompressed_content()
            .unwrap_or_else(|_| form.content.clone());
        places_image(&Content::decode(&bytes).unwrap(), expected)
    })
}

fn places_image(content: &Content, expected: [f32; 6]) -> bool {
    content.operations.windows(2).any(|pair| {
        pair[0].operator == "cm"
            && pair[1].operator == "Do"
            && pair[0]
                .operands
                .iter()
                .map(|v| number(v).unwrap() as f32)
                .eq(expected)
    })
}

#[test]
fn bitmap_ink_crossing_the_top_edge_keeps_the_saved_pdf_origin() {
    let note = page_list_with_bitmap_stroke(-90., 83.);
    let scale = 612.0_f32 / NOTE_WIDTH as f32;
    let [left, top, right, bottom] = [939., -96., 1053., 89.].map(|edge| edge * scale);
    let expected = [right - left, 0., 0., bottom - top, left, 612. - bottom];
    let output = export(&note, &[0], 96.).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    assert!(form_places_bitmap_ink(&pdf, 1, expected));
}

#[test]
fn fractional_sheet_scales_preserve_the_distance_between_rounded_ink_edges() {
    for (width, height) in [(1080, 1527), (1848, 2612), (1206, 1705)] {
        let mut note = page_list_with_bitmap_ink();
        let page = &mut note.pages[0];
        page.width = width;
        page.height = height;
        page.background.pdf_paper.as_mut().unwrap()[0].rectangle =
            PdfPaperRectangle::Integer([0, 0, width as i32, height as i32]);
        note.metadata.archive_resources[0].content = ArchiveResourceContent::Opaque {
            data: source_pdf_pages(0, 1, &[[600., 848.]]),
        };
        let expected = bitmap_ink_matrix(600. / width as f32, 848.);
        let output = export(&note, &[0], 96.).unwrap();
        let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
        assert!(
            form_places_bitmap_ink(&pdf, 1, expected),
            "{width} × {height}"
        );
    }
}

#[test]
fn bitmap_ink_applies_the_page_limit_to_the_imported_sheet_size() {
    let note = page_list_with_bitmap_ink();
    let output = export(&note, &[0], 4.).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    assert_eq!(page_box(&pdf, 1), [0., 0., 612., 612.]);
    assert!(matches!(
        export(&note, &[0, 1], 4.),
        Err(PdfError::InvalidPageSize { page_index: 1 })
    ));
}

#[test]
fn synthetic_bold_keeps_a_quarter_point_stroke_with_and_without_imported_sheet_ink() {
    let mut label = rich_text("W", Vec::new());
    label.bbox = bbox(50., 50., 450., 100.);
    label.spans.push(RichTextSpan {
        kind: RichTextSpanType::Bold,
        start_utf16: 0,
        end_utf16: 1,
        interval_type: SpanIntervalType::ClosedOpen,
        payload: 1_u16.to_le_bytes().to_vec(),
    });
    for with_ink in [false, true] {
        let mut note = page_list_with_bitmap_ink();
        if !with_ink {
            note.pages[0].objects.clear();
        }
        note.pages[0]
            .objects
            .push(PageElement::TextBox(label.clone()).into());
        for dpi in [96., 144.] {
            let output = export(&note, &[0], dpi).unwrap();
            let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
            let form = imported_text_form(&pdf);
            let mut widths = form.operations.iter().filter(|op| op.operator == "w");
            let width = number(&widths.next().unwrap().operands[0]).unwrap();
            assert!(widths.next().is_none());
            let points = width * 612. / f64::from(NOTE_WIDTH);
            assert!(
                (points - 0.25).abs() < 1e-6,
                "{points} pt at {dpi} DPI, ink {with_ink}"
            );
        }
    }
}

#[test]
fn bitmap_ink_scales_both_edges_once_on_imported_and_rotated_paper() {
    let mut note = page_list_with_bitmap_ink();
    let scale = 612.0_f32 / NOTE_WIDTH as f32;
    assert_ne!(bitmap_ink_matrix(scale, 612.)[0], 114. * scale);
    for (rotation, dpi, source_width) in [(0, 96., 612.), (90, 144., 612.25)] {
        let expected = bitmap_ink_matrix(scale, source_width);
        note.metadata.archive_resources[0].content = ArchiveResourceContent::Opaque {
            data: source_pdf_pages(rotation, 1, &[[source_width, 612.]]),
        };
        let output = export(&note, &[1, 0], dpi).unwrap();
        let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
        assert_eq!(page_box(&pdf, 2), [0., 0., f64::from(source_width), 612.]);
        assert!(page_has_crossing_stroke(&pdf, 1));
        assert!(form_places_bitmap_ink(&pdf, 2, expected));
    }
}

#[test]
fn page_list_reports_the_selected_sheet_with_missing_or_incompatible_paper() {
    let check = |change: fn(&mut sdocx::Page)| {
        let mut note = mixed_page_list();
        change(&mut note.pages[0]);
        assert!(export(&note, &[1], 96.).is_ok());
        assert!(matches!(
            export(&note, &[1, 1, 0], 96.),
            Err(PdfError::UnsupportedPdfPaper {
                output_page_index: 2,
                source_page_index: 0,
                record_count: 1
            })
        ));
    };
    check(|page| page.background.pdf_paper.as_mut().unwrap()[0].media_id = -1000);
    check(|page| page.background.pdf_paper.as_mut().unwrap()[0].media_id = 999);
    check(|page| page.background.rotation = Some(90));
    check(|page| {
        page.background.pdf_paper.as_mut().unwrap()[0].rectangle =
            PdfPaperRectangle::Integer([-200, 0, -10, 200])
    });
    check(|page| {
        page.background.pdf_paper.as_mut().unwrap()[0].rectangle =
            PdfPaperRectangle::Integer([0, 0, 100, 0])
    });
}

#[test]
fn page_list_rasterizes_only_the_mismatched_paper_and_keeps_vector_ink() {
    let note = page_list_with_mismatched_paper();
    let selected = [2, 0, 1, 2];
    let output = export(&note, &selected, 72.).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    assert_eq!(pdf.get_pages().len(), selected.len());
    for (index, page) in output.pages.iter().enumerate() {
        let number = index as u32 + 1;
        assert_eq!(page.page_index, selected[index]);
        assert!(page_has_crossing_stroke(&pdf, number));
        if page.page_index == 2 {
            assert_eq!(
                page.background_diagnostics,
                [BackgroundDiagnostic::PdfPaperRasterized { record_count: 1 }]
            );
            assert_eq!(page_box(&pdf, number), [0., 0., 1812., 1792.]);
            assert!(page_references_image_size(&pdf, number, 1812, 1792));
        } else {
            assert!(page.background_diagnostics.is_empty());
            assert_eq!(
                page_references_image_size(&pdf, number, 1, 1),
                page.page_index == 0
            );
        }
    }
}

#[test]
fn page_list_limits_repeated_selections_before_inspecting_placements() {
    let mut note = mixed_page_list();
    note.pages[0].background.rotation = Some(90);
    let mut selection = vec![0; 10_001];
    selection[0] = 1;
    assert!(matches!(
        export(&note, &selection, 96.),
        Err(PdfError::Conversion(reason)) if reason.contains("10,000 pages")
    ));
    selection.pop();
    assert!(matches!(
        export(&note, &selection, 96.),
        Err(PdfError::UnsupportedPdfPaper {
            output_page_index: 1,
            ..
        })
    ));
}

#[test]
fn page_list_requires_every_placement_before_exporting_an_inset_sheet() {
    let mut note = mixed_page_list();
    let records = note.pages[0].background.pdf_paper.as_mut().unwrap();
    records[0].rectangle = PdfPaperRectangle::Integer([0, 0, 450, 450]);
    let mut second = records[0];
    second.rectangle =
        PdfPaperRectangle::LegacyFloatBits([450., 450., 900., 900.].map(f32::to_bits));
    records.push(second);
    let output = export(&note, &[0], 96.).unwrap();
    assert_eq!(
        output.pages[0].background_diagnostics,
        [BackgroundDiagnostic::PdfPaperRasterized { record_count: 2 }]
    );
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    assert!(page_references_image_size(&pdf, 1, 450, 450));
    assert!(page_has_crossing_stroke(&pdf, 1));
    assert!(matches!(
        export_with_fixed_axis(&note, &[0], 96., Some(1080)),
        Err(PdfError::UnsupportedPdfPaper { .. })
    ));
    note.pages[0].background.pdf_paper.as_mut().unwrap()[1].rectangle =
        PdfPaperRectangle::LegacyFloatBits([f32::NAN.to_bits(); 4]);
    assert!(matches!(
        export(&note, &[1, 0], 96.),
        Err(PdfError::UnsupportedPdfPaper {
            output_page_index: 1,
            source_page_index: 0,
            record_count: 1
        })
    ));
}

#[test]
fn page_list_uses_the_saved_sheet_for_non_unit_pdf_coordinates() {
    let mut note = mixed_page_list();
    note.metadata.archive_resources[0].content = ArchiveResourceContent::Opaque {
        data: source_pdf_pages(90, 2, &[[612., 612.]]),
    };
    let output = export(&note, &[0], 144.).unwrap();
    let mut preview_options = sdocx::RenderOptions::default();
    preview_options.invert_pdf_paper = true;
    let mut pdf_options = PdfOptions::default();
    pdf_options.dpi = 144.;
    let from_inverted_view = render_layout_pages_pdf_detailed_with_fonts(
        &note,
        &sdocx::layout_document(&note),
        &[0],
        &preview_options,
        &pdf_options,
        &FontBook::default(),
    )
    .unwrap();
    assert_eq!(from_inverted_view.bytes, output.bytes);
    assert_eq!(
        output.pages[0].background_diagnostics,
        [BackgroundDiagnostic::PdfPaperRasterized { record_count: 1 }]
    );
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    assert_eq!(page_box(&pdf, 1), [0., 0., 906., 906.]);
    assert!(page_references_image_size(&pdf, 1, 1812, 1812));
    assert!(page_has_crossing_stroke(&pdf, 1));
}

fn append_independent_sheet(note: &mut Document, data: Vec<u8>) {
    let mut second = note.pages[0].clone();
    second.uuid = "second".into();
    second.background.pdf_paper.as_mut().unwrap()[0].media_id = 43;
    note.pages.push(second);
    note.metadata.media_manifest = Some(media_manifest_entries(&[
        (42, "paper.pdf"),
        (43, "second.pdf"),
    ]));
    note.metadata.archive_resources.push(ArchiveResource {
        name: "media/second.pdf".into(),
        archive_id: None,
        content: ArchiveResourceContent::Opaque { data },
    });
}

fn linked_page_list(link: impl FnOnce(&mut PdfDocument, ObjectId, ObjectId)) -> Document {
    let mut note = mixed_page_list();
    let mut source = PdfDocument::load_mem(&source_pdf_pages(0, 1, &[[612., 612.]; 3])).unwrap();
    let pages = source.get_pages();
    link(&mut source, pages[&1], pages[&2]);
    let mut data = Vec::new();
    source.save_to(&mut data).unwrap();
    note.metadata.archive_resources[0].content = ArchiveResourceContent::Opaque { data };
    note.pages[1].background = note.pages[0].background.clone();
    let record = &mut note.pages[1].background.pdf_paper.as_mut().unwrap()[0];
    record.page_index = 1;
    record.rectangle = PdfPaperRectangle::Integer([0, 0, 900, 900]);
    note
}

#[test]
fn page_list_rasterizes_a_source_if_its_open_action_loses_the_target_page() {
    let mut note = linked_page_list(|pdf, _, target| {
        let action = pdf.add_object(dictionary! {
            "Type" => "Action", "S" => "GoTo",
            "D" => vec![target.into(), Object::Name(b"Fit".to_vec())],
        });
        pdf.catalog_mut().unwrap().set("OpenAction", action);
    });
    let output = export(&note, &[0, 1], 96.).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    assert!(!pdf.catalog().unwrap().has(b"OpenAction"));
    for (index, report) in output.pages.iter().enumerate() {
        assert_eq!(
            report.background_diagnostics,
            [BackgroundDiagnostic::PdfPaperRasterized { record_count: 1 }]
        );
        let side = [1812, 900][index];
        assert!(page_references_image_size(
            &pdf,
            index as u32 + 1,
            side,
            side
        ));
        assert!(page_has_crossing_stroke(&pdf, index as u32 + 1));
    }

    let mut full = note.pages[0].clone();
    full.uuid = "full-target".into();
    full.template = None;
    full.background.pdf_paper.as_mut().unwrap()[0].page_index = 1;
    note.pages.push(full);
    let output = export(&note, &[1, 2, 0, 2], 96.).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    let action = pdf
        .catalog()
        .unwrap()
        .get(b"OpenAction")
        .unwrap()
        .as_reference()
        .unwrap();
    let dest = pdf
        .get_dictionary(action)
        .unwrap()
        .get(b"D")
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(dest[0].as_reference().unwrap(), pdf.get_pages()[&2]);
    assert_eq!(
        output.pages[0].background_diagnostics,
        [BackgroundDiagnostic::PdfPaperRasterized { record_count: 1 }]
    );
    assert!(
        output.pages[1..]
            .iter()
            .all(|page| page.background_diagnostics.is_empty())
    );
}

#[test]
fn page_list_excludes_unmapped_named_destinations_before_comparing_catalogs() {
    let mut note = linked_page_list(|pdf, _, target| {
        let leaf = pdf.add_object(dictionary! {
            "Names" => vec![
                Object::string_literal("next"),
                dictionary! { "D" => vec![target.into(), Object::Name(b"Fit".to_vec())] }.into()
            ]
        });
        let tree = pdf.add_object(dictionary! { "Kids" => vec![leaf.into()] });
        pdf.catalog_mut()
            .unwrap()
            .set("Names", dictionary! { "Dests" => tree });
    });
    append_independent_sheet(&mut note, source_pdf_pages(0, 1, &[[612., 612.]]));
    let output = export(&note, &[0, 0, 1, 2], 96.).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    for page in &output.pages[..3] {
        assert_eq!(
            page.background_diagnostics,
            [BackgroundDiagnostic::PdfPaperRasterized { record_count: 1 }]
        );
    }
    assert!(output.pages[3].background_diagnostics.is_empty());
    assert!(page_references_image_size(&pdf, 4, 1, 1));
}

#[test]
fn page_list_handles_page_links_to_omitted_source_pages() {
    let note = linked_page_list(|pdf, first, target| {
        let link = pdf.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Link", "P" => first,
            "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
            "Dest" => vec![target.into(), Object::Name(b"Fit".to_vec())],
        });
        pdf.get_dictionary_mut(first)
            .unwrap()
            .set("Annots", vec![link.into()]);
    });
    let output = export(&note, &[0], 96.).unwrap();
    assert_eq!(
        output.pages[0].background_diagnostics,
        [BackgroundDiagnostic::PdfPaperRasterized { record_count: 1 }]
    );
}

#[test]
fn page_list_rasterizes_paper_with_page_labels_that_cannot_be_renumbered() {
    let note = linked_page_list(|pdf, _, _| {
        pdf.catalog_mut().unwrap().set(
            "PageLabels",
            dictionary! {
                "Nums" => vec![0.into(), dictionary! { "S" => "r" }.into()]
            },
        );
    });
    let output = export(&note, &[0], 96.).unwrap();
    assert_eq!(
        output.pages[0].background_diagnostics,
        [BackgroundDiagnostic::PdfPaperRasterized { record_count: 1 }]
    );
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    assert!(!pdf.catalog().unwrap().has(b"PageLabels"));
    assert!(page_references_image_size(&pdf, 1, 1812, 1812));
    assert!(page_has_crossing_stroke(&pdf, 1));
}

#[test]
fn page_list_keeps_the_largest_compatible_set_of_source_catalogs() {
    let mut note = mixed_page_list();
    let mut source = PdfDocument::load_mem(&source_pdf_pages(0, 1, &[[612., 612.]])).unwrap();
    source
        .catalog_mut()
        .unwrap()
        .set("PageMode", Object::Name(b"UseOutlines".to_vec()));
    let mut data = Vec::new();
    source.save_to(&mut data).unwrap();
    append_independent_sheet(&mut note, data);
    for selection in [[0, 2, 2], [2, 0, 0]] {
        let output = export(&note, &selection, 96.).unwrap();
        assert_eq!(
            output.pages[0].background_diagnostics,
            [BackgroundDiagnostic::PdfPaperRasterized { record_count: 1 }]
        );
        assert!(
            output.pages[1..]
                .iter()
                .all(|page| page.background_diagnostics.is_empty())
        );
        let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
        assert!(page_references_image_size(&pdf, 1, 1812, 1812));
        assert!(page_references_image_size(&pdf, 2, 1, 1));
        assert!(page_references_image_size(&pdf, 3, 1, 1));
    }
}

#[test]
fn public_pdf_paper_preserves_source_resources_and_ordinary_or_generated_crossing_strokes() {
    for generated in [false, true] {
        let note = document_with_generated(true, None, 0, 1, generated);
        assert_source_and_continuations(&note, generated);
    }
}

fn assert_source_and_continuations(document: &Document, generated: bool) {
    let layout = sdocx::layout_document(document);
    assert_eq!(layout.pages.len(), 1);
    let output = render_layout_pages_pdf_detailed_with_fonts(
        document,
        &layout,
        &[0],
        &Default::default(),
        &PdfOptions::default(),
        &FontBook::default(),
    )
    .unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    let pages = pdf.get_pages();
    assert_eq!(pages.len(), 11);
    assert_eq!(
        page_box(&pdf, 1),
        [0.0, 0.0, f64::from(SOURCE_WIDTH), f64::from(SOURCE_HEIGHT)]
    );
    for page_number in 2..=11 {
        assert_eq!(page_box(&pdf, page_number), [0.0, 0.0, 600.0, 505.0]);
    }
    assert_eq!(output.pages.len(), pages.len());
    for (index, report) in output.pages.iter().enumerate() {
        assert_eq!((report.page_index, report.source_page_index), (0, 0));
        assert_eq!(
            report.paper_page,
            Some(sdocx::PdfPaperPage { index, count: 11 })
        );
    }

    // The source's vector path and image invocation survive once on its imported
    // page; the repeated overlay strokes remain page-local vector content.
    let first_content = Content::decode(&pdf.get_page_content(pages[&1]).unwrap()).unwrap();
    assert_eq!(
        first_content
            .operations
            .iter()
            .filter(|op| op.operator == "S")
            .count(),
        1
    );
    assert_eq!(
        first_content
            .operations
            .iter()
            .filter(|op| {
                op.operator == "Do"
                    && op
                        .operands
                        .last()
                        .is_some_and(|object| object.as_name().is_ok_and(|name| name == b"Im0"))
            })
            .count(),
        1
    );
    let image_count = pdf
        .objects
        .values()
        .filter(|object| {
            object.as_stream().is_ok_and(|stream| {
                stream
                    .dict
                    .get(b"Subtype")
                    .is_ok_and(|subtype| subtype.as_name().is_ok_and(|name| name == b"Image"))
            })
        })
        .count();
    assert_eq!(image_count, 1);

    assert!(
        page_invokes_crossing_stroke_form(&pdf, 1),
        "generated={generated}: the imported page lost its crossing stroke"
    );
    assert!(
        page_has_crossing_stroke(&pdf, 2),
        "generated={generated}: the first continuation lost its crossing stroke"
    );
}

#[test]
fn public_pdf_paper_fixed_axis_profile_scales_note_geometry_but_not_source_pdf_boxes() {
    let document = document(true, None, 0, 1);
    let fixed_axis = export_with_fixed_axis(&document, &[0], 96.0, Some(1_080)).unwrap();
    let pdf = PdfDocument::load_mem(&fixed_axis.bytes).unwrap();
    assert_eq!(pdf.get_pages().len(), 7);
    assert_eq!(fixed_axis.pages.len(), 7);
    assert_eq!(
        page_box(&pdf, 1),
        [0.0, 0.0, f64::from(SOURCE_WIDTH), f64::from(SOURCE_HEIGHT)],
        "the imported source PDF remains in its physical page coordinates"
    );
    for page_number in 2..=7 {
        assert_eq!(page_box(&pdf, page_number), [0.0, 0.0, 600.0, 848.0]);
    }
    let scale = 1_080.0 / f64::from(NOTE_WIDTH);
    let [start, end] = CROSSING_STROKE.map(|point| point.map(|coordinate| coordinate * scale));
    assert!(page_invokes_stroke_segment_form(&pdf, 1, start, end, 0.01));
    assert!(page_has_stroke_segment(&pdf, 2, start, end, 0.01));
    assert!(matches!(
        export_with_fixed_axis(&document, &[0], 96.0, Some(31)),
        Err(PdfError::InvalidPdfPaperFixedAxisSize)
    ));
}

fn imported_text_form(pdf: &PdfDocument) -> Content {
    pdf.objects
        .values()
        .filter_map(|object| object.as_stream().ok())
        .filter(|stream| {
            stream
                .dict
                .get(b"Subtype")
                .is_ok_and(|kind| kind.as_name().is_ok_and(|name| name == b"Form"))
        })
        .filter_map(|stream| {
            Content::decode(
                &stream
                    .decompressed_content()
                    .unwrap_or_else(|_| stream.content.clone()),
            )
            .ok()
        })
        .find(|content| content.operations.iter().any(|op| op.operator == "BT"))
        .expect("imported text overlay Form")
}

#[test]
fn public_pdf_paper_accepts_density_one_certified_ascii_body() {
    let mut document = document(true, None, 0, 1);
    document.metadata.default_page_dimensions = Some((360, SEGMENT_HEIGHT));
    document.metadata.flow_dimensions = Some((NOTE_WIDTH, NOTE_HEIGHT));
    let mut body = rich_text("Visible note text", Vec::new());
    body.spans.clear();
    body.paragraphs.clear();
    document.metadata.note_text = Some(body);
    let original = document.metadata.note_text.clone();
    let svg_before = sdocx::render_layout_page_svg(
        &document,
        &sdocx::layout_document(&document),
        0,
        &Default::default(),
    )
    .unwrap()
    .svg;
    let output = export(&document, &[0], 96.0).unwrap();
    assert_eq!(document.metadata.note_text, original);
    let svg_after = sdocx::render_layout_page_svg(
        &document,
        &sdocx::layout_document(&document),
        0,
        &Default::default(),
    )
    .unwrap()
    .svg;
    assert_eq!(svg_before, svg_after);
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    let page_id = pdf.get_pages()[&1];
    let content = Content::decode(&pdf.get_page_content(page_id).unwrap()).unwrap();
    let commands = content
        .operations
        .iter()
        .filter(|op| op.operator == "Do")
        .collect::<Vec<_>>();
    assert!(
        commands.len() >= 2,
        "source image must precede overlay form"
    );
    assert_eq!(commands[0].operands[0].as_name().unwrap(), b"Im0");
    let overlay = imported_text_form(&pdf);
    let text = overlay
        .operations
        .iter()
        .position(|op| op.operator == "BT")
        .unwrap();
    let stroke = overlay
        .operations
        .iter()
        .position(|op| op.operator == "S")
        .unwrap();
    assert!(text < stroke);
    assert!(
        overlay.operations[..text]
            .iter()
            .any(|op| op.operator == "W")
    );
    let matrix = overlay
        .operations
        .iter()
        .find(|op| op.operator == "Tm")
        .unwrap();
    assert_eq!(number(&matrix.operands[4]).unwrap(), 0.0);
    assert_eq!(number(&matrix.operands[5]).unwrap(), 17.0);
    assert!(pdf.objects.values().any(|object| {
        object
            .as_stream()
            .is_ok_and(|stream| stream.content == [0x31, 0x62, 0x93])
    }));
}

#[test]
fn public_pdf_paper_rejects_visible_ascii_outside_density_certificate() {
    let mut document = document(true, None, 0, 1);
    document.metadata.default_page_dimensions = Some((1440, SEGMENT_HEIGHT));
    document.metadata.flow_dimensions = Some((NOTE_WIDTH, NOTE_HEIGHT));
    let mut body = rich_text("Visible note text", Vec::new());
    body.spans.clear();
    body.paragraphs.clear();
    document.metadata.note_text = Some(body);
    assert!(matches!(
        export(&document, &[0], 96.0),
        Err(PdfError::UnsupportedPdfPaper { .. })
    ));
}

#[test]
fn public_pdf_paper_density_three_requires_certified_indented_paragraphs() {
    for (text, indent, supported) in [
        ("Hello", 1_u32, true),
        ("Hello", 2, false),
        ("\nAV", 1, true),
        ("AV\n\nTo", 1, true),
        ("AV\n", 1, true),
        ("AV\nTo\nlast", 1, true),
        ("AV abc AV abc AV abc\nTo abc To abc To abc", 1, true),
        ("\n\n", 1, false),
        ("\nAV\nTo", 1, false),
    ] {
        let mut document = document(true, None, 0, 1);
        document.metadata.default_page_dimensions = Some((1080, SEGMENT_HEIGHT));
        document.metadata.flow_dimensions = Some((NOTE_WIDTH, NOTE_HEIGHT));
        let mut body = parsed_body_optional_size(text, None);
        body.paragraphs = vec![RichTextParagraph {
            kind: RichTextParagraphType::IndentLevel,
            start_paragraph: 0,
            end_paragraph: 1,
            payload: [1_u32.to_le_bytes(), indent.to_le_bytes()].concat(),
        }];
        document.metadata.note_text = Some(body);

        let result = export(&document, &[0], 96.0);
        if supported {
            let output =
                result.unwrap_or_else(|error| panic!("text={text:?}, indent={indent}: {error}"));
            let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
            assert!(
                page_invokes_xobject(&pdf, 1, b"Form", |stream, _| {
                    let bytes = stream.decompressed_content().unwrap();
                    Content::decode(&bytes).is_ok_and(|content| {
                        content.operations.iter().any(|op| op.operator == "BT")
                    })
                }),
                "text={text:?}, indent={indent}: missing visible body text in the imported overlay"
            );
        } else {
            assert!(
                matches!(result, Err(PdfError::UnsupportedPdfPaper { .. })),
                "text={text:?}, indent={indent}: expected UnsupportedPdfPaper"
            );
        }
    }
}

fn export_density_three_parsed_body(text: &str, size: Option<f32>) -> PdfDocument {
    let mut document = document(true, None, 0, 1);
    document.metadata.default_page_dimensions = Some((1080, SEGMENT_HEIGHT));
    document.metadata.flow_dimensions = Some((NOTE_WIDTH, NOTE_HEIGHT));
    let body = parsed_body_optional_size(text, size);
    assert_eq!(body.font_size, size);
    assert_eq!(body.spans.len(), usize::from(size.is_some()));
    document.metadata.note_text = Some(body);
    PdfDocument::load_mem(&export(&document, &[0], 96.0).unwrap().bytes).unwrap()
}

fn text_baselines(content: &Content) -> impl Iterator<Item = f64> + '_ {
    content
        .operations
        .iter()
        .filter(|op| op.operator == "Tm")
        .map(|op| number(&op.operands[5]).unwrap())
}

fn pdf_paper_body_baselines(pdf: &PdfDocument) -> impl Iterator<Item = (u32, Vec<f64>)> + '_ {
    pdf.get_pages().into_iter().map(move |(page, id)| {
        let content = if page == 1 {
            imported_text_form(pdf)
        } else {
            Content::decode(&pdf.get_page_content(id).unwrap()).unwrap()
        };
        (page, text_baselines(&content).collect())
    })
}

fn assert_empty_paragraph_spacing(
    mut baselines: Vec<f64>,
    first: f64,
    step: f64,
    blank_step: f64,
    blank_gaps: usize,
) {
    baselines.sort_by(f64::total_cmp);
    assert!((baselines[0] - first).abs() < 0.02, "{baselines:?}");
    let mut observed_blank_gaps = 0;
    for gap in baselines.windows(2).map(|pair| pair[1] - pair[0]) {
        if (gap - blank_step).abs() < 0.02 {
            observed_blank_gaps += 1;
        } else {
            assert!((gap - step).abs() < 0.02, "{gap}");
        }
    }
    assert_eq!(observed_blank_gaps, blank_gaps);
}

#[test]
fn public_pdf_paper_density_three_accepts_parsed_font_span_empty_paragraph() {
    for (text, size, count, first, step, blank_gaps) in [
        (
            format!("\n{}B", "A\n".repeat(20)),
            50.0,
            21,
            352.5,
            202.5,
            0,
        ),
        (format!("{}\nB", "A\n".repeat(80)), 17.0, 81, 51.0, 68.85, 1),
    ] {
        let pdf = export_density_three_parsed_body(&text, Some(size));
        assert!(
            pdf.get_pages()
                .keys()
                .skip(1)
                .any(|&page| pdf.extract_text(&[page]).unwrap().contains('B'))
        );
        let baselines = pdf_paper_body_baselines(&pdf)
            .flat_map(|(_, lines)| lines)
            .collect::<Vec<_>>();
        assert_eq!(baselines.len(), count);
        assert_empty_paragraph_spacing(baselines, first, step, 2.0 * step, blank_gaps);
    }
}

#[test]
fn public_pdf_paper_rejects_space_only_body_line() {
    let mut document = document(true, None, 0, 1);
    document.metadata.default_page_dimensions = Some((360, SEGMENT_HEIGHT));
    document.metadata.flow_dimensions = Some((NOTE_WIDTH, NOTE_HEIGHT));
    let mut body = rich_text(" \nVisible", Vec::new());
    body.spans.clear();
    body.paragraphs.clear();
    document.metadata.note_text = Some(body);
    assert!(matches!(
        export(&document, &[0], 96.0),
        Err(PdfError::UnsupportedPdfPaper { .. })
    ));
}

#[test]
fn public_pdf_paper_places_ascii_body_across_source_page_boundary() {
    let mut document = document(true, None, 0, 1);
    document.metadata.default_page_dimensions = Some((360, SEGMENT_HEIGHT));
    document.metadata.flow_dimensions = Some((NOTE_WIDTH, NOTE_HEIGHT));
    let mut body = rich_text(&"A\n".repeat(160), Vec::new());
    body.spans.clear();
    body.paragraphs.clear();
    document.metadata.note_text = Some(body);
    let output = export(&document, &[0], 96.0).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    let pages = pdf.get_pages();
    let continuation = Content::decode(&pdf.get_page_content(pages[&2]).unwrap()).unwrap();
    let matrices = continuation
        .operations
        .iter()
        .filter(|op| op.operator == "Tm")
        .collect::<Vec<_>>();
    assert!(
        !matrices.is_empty(),
        "continuation must paint visible body text"
    );
    assert!(
        matrices
            .iter()
            .all(|op| number(&op.operands[5]).is_some_and(|y| (1485.0..3100.0).contains(&y)))
    );
    assert!(continuation.operations.iter().any(|op| op.operator == "W"));
    let next = Content::decode(&pdf.get_page_content(pages[&3]).unwrap()).unwrap();
    assert!(
        next.operations
            .iter()
            .any(|op| op.operator == "Tm" && number(&op.operands[5]).is_some_and(|y| y >= 3000.0))
    );
    assert!(next.operations.iter().any(|op| op.operator == "W"));
    let imported = imported_text_form(&pdf);
    // Each repeated source line must have exactly one extractable owner.
    let per_page = [&imported, &continuation, &next]
        .map(|content| text_baselines(content).collect::<Vec<_>>());
    let mut baselines = per_page.iter().flatten().copied().collect::<Vec<_>>();
    assert_eq!(
        baselines.len(),
        160,
        "each source line must be extractable once"
    );
    baselines.sort_by(f64::total_cmp);
    assert_eq!(baselines[0], 17.0);
    assert!(
        baselines
            .windows(2)
            .all(|pair| (pair[1] - pair[0] - 22.95).abs() < 0.01)
    );
    assert!(
        per_page
            .iter()
            .all(|page| page.windows(2).all(|pair| pair[0] < pair[1]))
    );
    assert!(pdf.objects.values().any(|object| {
        object
            .as_stream()
            .is_ok_and(|stream| stream.content == [0x31, 0x62, 0x93])
    }));
}

#[test]
fn public_pdf_paper_accepts_styled_blank_body_and_rejects_visible_inline_image_body() {
    let mut blank = document(true, None, 0, 1);
    let mut body = rich_text("\n".repeat(488).as_str(), Vec::new());
    // Native archive spans retain an eight-byte payload; the value occupies
    // its first four bytes, as decoded by RichTextSpan's typed accessors.
    for span in &mut body.spans {
        span.payload.extend_from_slice(&[0; 4]);
        span.interval_type = SpanIntervalType::ClosedClosed;
    }
    body.color = Some(sdocx::Color {
        r: 37,
        g: 37,
        b: 37,
    });
    body.font_size = Some(17.0);
    body.margins = Some([16.0, 10.0, 16.0, 10.0]);
    body.gravity = Some(0);
    body.text_sections = vec![sdocx::RichTextSection {
        start_utf16: 0,
        length_utf16: 488,
    }];
    blank.metadata.note_text = Some(body);
    let output = export(&blank, &[0], 96.0).unwrap();
    assert_eq!(
        PdfDocument::load_mem(&output.bytes)
            .unwrap()
            .get_pages()
            .len(),
        11
    );

    let mut image_body = document(true, None, 0, 1);
    image_body.metadata.note_text = Some(rich_text(
        "\u{fffc}",
        vec![RichTextObjectSpan {
            object_type: sdocx::ObjectType::Image,
            object_data: Vec::new(),
            content: None,
            text_index_utf16: 0,
            layout_option: ObjectSpanLayoutOption::Block,
            layout_constraint: ObjectSpanLayoutConstraint::Normal,
        }],
    ));
    assert!(matches!(
        export(&image_body, &[0], 96.0),
        Err(PdfError::UnsupportedPdfPaper { .. })
    ));
}

#[test]
#[cfg(feature = "serde")]
fn public_pdf_paper_keeps_resolved_image_bodies_and_the_source_pdf_resource() {
    for image_count in [1, 2] {
        let mut document = document(true, None, 0, 1);
        let anchor = 112;
        let mut body = rich_text(&format!("{}\u{fffc}\n\n\n", "\n".repeat(anchor)), vec![]);
        body.font_size = Some(17.0);
        body.margins = Some([16.0, 10.0, 16.0, 10.0]);
        body.gravity = Some(0);
        let placed_image: sdocx::PlacedImage = serde_json::from_value(serde_json::json!({
            "bbox": {
                "x_min": 48.0,
                "y_min": 5473.2021484375,
                "x_max": 567.48206,
                "y_max": 6154.563965,
            },
            "rotation_degrees": null,
            "media_id": 0,
            "media_index": 0,
            "crop_rect": null,
            "original_bbox": null,
            "border_media_id": null,
            "original_media_id": null,
        }))
        .unwrap();
        body.object_spans.push(RichTextObjectSpan {
            object_type: sdocx::ObjectType::Image,
            object_data: Vec::new(),
            content: Some(sdocx::RichTextObjectContent::Image(Box::new(placed_image))),
            text_index_utf16: anchor as i32,
            layout_option: ObjectSpanLayoutOption::Block,
            layout_constraint: ObjectSpanLayoutConstraint::Normal,
        });
        if image_count == 2 {
            let mut second = body.object_spans[0].clone();
            second.text_index_utf16 = body.text.encode_utf16().count() as i32;
            body.text.push('\u{fffc}');
            let Some(sdocx::RichTextObjectContent::Image(image)) = second.content.as_mut() else {
                panic!("test image span has image content");
            };
            image.bbox = bbox(24.0, 0.0, 44.0, 20.0);
            image.media_id = Some(1);
            image.media_index = Some(1);
            body.object_spans.push(second);
        }
        document.metadata.note_text = Some(body);
        document.metadata.media_assets = vec![sdocx::MediaAsset {
            name: "0.png".to_owned(),
            archive_id: Some(0),
            mime_type: "image/png".to_owned(),
            data: include_bytes!("assets/crop-quadrants.png").to_vec(),
        }];

        if image_count == 2 {
            let mut encoded = Vec::new();
            {
                let mut encoder = png::Encoder::new(&mut encoded, 2, 1);
                encoder.set_color(png::ColorType::Rgb);
                encoder.set_depth(png::BitDepth::Eight);
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(&[0, 0, 255, 0, 255, 0])
                    .unwrap();
            }
            document.metadata.media_assets.push(sdocx::MediaAsset {
                name: "1.png".to_owned(),
                archive_id: Some(1),
                mime_type: "image/png".to_owned(),
                data: encoded,
            });
        }

        let output = export_with_fixed_axis(&document, &[0], 96.0, Some(1_080)).unwrap();
        let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
        assert_eq!(pdf.get_pages().len(), 7);
        assert_eq!(output.pages.len(), 7);
        assert_eq!(
            page_box(&pdf, 1),
            [0.0, 0.0, f64::from(SOURCE_WIDTH), f64::from(SOURCE_HEIGHT)],
            "the retained source PDF keeps its original physical page box"
        );
        assert!(
            (2..=7).any(|page_number| page_references_image_size(&pdf, page_number, 4, 3)),
            "the resolved source PNG must be present in a rendered continuation page"
        );
        if image_count == 2 {
            assert!(
                (2..=7).any(|page_number| page_references_image_size(&pdf, page_number, 2, 1)),
                "the independently resolved second PNG must survive alongside the first"
            );
        }
        assert_eq!(
            document.metadata.media_assets[0].data,
            include_bytes!("assets/crop-quadrants.png"),
            "PDF export must leave the caller-owned PNG bytes intact"
        );
    }
}

#[test]
fn public_pdf_paper_route_rejects_unproven_objects_transforms_and_partial_selection() {
    assert!(matches!(
        export(&document(true, Some(15.0), 0, 1), &[0], 96.0),
        Err(PdfError::UnsupportedPdfPaper { .. })
    ));
    assert!(matches!(
        export(&document(true, None, 15, 1), &[0], 96.0),
        Err(PdfError::UnsupportedPdfPaper { .. })
    ));

    let mut with_image = document(true, None, 0, 1);
    with_image.pages[0].objects.push(
        PageElement::Image {
            bbox: bbox(10.0, 10.0, 50.0, 50.0),
            media_index: 0,
        }
        .into(),
    );
    assert!(matches!(
        export(&with_image, &[0], 96.0),
        Err(PdfError::UnsupportedPdfPaper { .. })
    ));

    // An incomplete visible-page selection cannot be interpreted as the full
    // document's expanded SingleX output topology.
    let document = document(true, None, 0, 1);
    let mut layout = sdocx::layout_document(&document);
    layout.pages.push(layout.pages[0].clone());
    let result = render_layout_pages_pdf_detailed_with_fonts(
        &document,
        &layout,
        &[0],
        &Default::default(),
        &PdfOptions::default(),
        &FontBook::default(),
    );
    assert!(matches!(result, Err(PdfError::UnsupportedPdfPaper { .. })));
}

#[test]
fn public_pdf_paper_requires_explicit_continuous_mode_and_portrait_orientation() {
    let mut note = document(true, None, 0, 1);
    for (page_mode, orientation) in [
        (None, Some(0)),
        (Some(99), Some(0)),
        (Some(1), None),
        (Some(1), Some(1)),
        (Some(1), Some(99)),
    ] {
        note.metadata.page_mode = page_mode;
        note.metadata.orientation = orientation;
        for fixed_axis_size in [None, Some(1_080)] {
            let error = export_with_fixed_axis(&note, &[0], 96.0, fixed_axis_size).unwrap_err();
            assert!(
                matches!(
                    error,
                    PdfError::UnsupportedPdfPaper {
                        output_page_index: 0,
                        source_page_index: 0,
                        record_count: 1,
                    }
                ),
                "mode={page_mode:?}, orientation={orientation:?}, fixed axis={fixed_axis_size:?}: {error:?}"
            );
        }
    }
}

#[test]
fn public_pdf_paper_requires_one_selection_of_the_first_source_page() {
    let note = document(true, None, 0, 1);
    let mut layout = sdocx::layout_document(&note);
    let fonts = FontBook::default();
    let mut options = PdfOptions::from_font_book(&fonts);
    for fixed_axis_size in [None, Some(1_080)] {
        options.pdf_paper_fixed_axis_size = fixed_axis_size;
        let render = |layout: &sdocx::LayoutDocument, indices: &[usize]| {
            render_layout_pages_pdf_detailed_with_fonts(
                &note,
                layout,
                indices,
                &Default::default(),
                &options,
                &fonts,
            )
        };
        layout.pages[0].source_page_index = 0;
        let error = render(&layout, &[0, 1]).unwrap_err();
        assert!(
            matches!(error, PdfError::InvalidPageIndex { page_index: 1 }),
            "fixed axis={fixed_axis_size:?}: {error:?}"
        );

        for (indices, source_page_index) in [(&[0, 0][..], 0), (&[0][..], 1)] {
            layout.pages[0].source_page_index = source_page_index;
            let error = render(&layout, indices).unwrap_err();
            assert!(
                matches!(
                    error,
                    PdfError::UnsupportedPdfPaper {
                        output_page_index: 0,
                        source_page_index: actual_source_page_index,
                        record_count: 1,
                    } if actual_source_page_index == source_page_index
                ),
                "indices={indices:?}, source page={source_page_index}, fixed axis={fixed_axis_size:?}: {error:?}"
            );
        }
    }
}

#[test]
fn public_pdf_paper_reports_the_output_ordinal_of_a_later_selected_page() {
    let records = [
        [PDF_BINDING as i32, 0, 0, 0, NOTE_WIDTH as i32, 1485],
        [PDF_BINDING as i32, 1, 0, 1485, NOTE_WIDTH as i32, 3012],
    ];
    let sizes = [[SOURCE_WIDTH, SOURCE_HEIGHT], [640.0, 480.0]];
    let mut note = document_with_records(true, None, 0, 1, false, &records, &sizes);
    note.pages
        .insert(0, document(false, None, 0, 1).pages.remove(0));

    for fixed_axis_size in [None, Some(1_080)] {
        let ordinary = export_with_fixed_axis(&note, &[0], 96.0, fixed_axis_size).unwrap();
        assert_eq!(ordinary.pages, [sdocx::PdfPageDiagnostics::new(0, 0)]);
        let pdf = PdfDocument::load_mem(&ordinary.bytes).unwrap();
        assert_eq!(pdf.get_pages().len(), 1);

        let error =
            export_with_fixed_axis(&note, &[0, 0, 0, 1], 96.0, fixed_axis_size).unwrap_err();
        assert!(
            matches!(
                error,
                PdfError::UnsupportedPdfPaper {
                    output_page_index: 3,
                    source_page_index: 1,
                    record_count: 2,
                }
            ),
            "fixed axis={fixed_axis_size:?}: {error:?}"
        );
    }
}

#[test]
fn public_pdf_paper_preserves_non_annotation_dictionary_reference() {
    let document = document_with_source_page(0, |source, page_id| {
        let value = source.add_object(dictionary! { "Value" => 42 });
        let kind = source.add_object(Object::Name(b"Example".to_vec()));
        let payload = source.add_object(dictionary! {
            "Type" => kind, "Subtype" => "Custom",
            "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
            "P" => value,
        });
        let direct_payload = source.add_object(dictionary! {
            "Type" => "Example", "Subtype" => "Custom",
            "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
            "P" => value,
        });
        source
            .get_dictionary_mut(page_id)
            .unwrap()
            .set("Example", payload);
        source
            .get_dictionary_mut(page_id)
            .unwrap()
            .set("DirectExample", direct_payload);
    });

    let output = export(&document, &[0], 96.0).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    let page = pdf.get_dictionary(pdf.get_pages()[&1]).unwrap();
    for key in [b"Example".as_slice(), b"DirectExample"] {
        let payload = pdf
            .get_dictionary(page.get(key).unwrap().as_reference().unwrap())
            .unwrap();
        let value = pdf
            .get_dictionary(payload.get(b"P").unwrap().as_reference().unwrap())
            .unwrap();
        assert_eq!(value.get(b"Value").unwrap().as_i64().unwrap(), 42);
    }
}

#[test]
fn public_pdf_paper_resolves_annotation_types() {
    let document = document_with_source_page(0, |source, page| {
        let null = source.add_object(Object::Null);
        let annot = source.add_object(Object::Name(b"Annot".to_vec()));
        let mut ids = Vec::new();
        for kind in [
            Object::Null,
            Object::Reference(null),
            Object::Reference(annot),
        ] {
            ids.push(source.add_object(dictionary! {
                "Type" => kind, "Subtype" => "Text",
                "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
            }));
        }
        source.get_dictionary_mut(page).unwrap().set(
            "Annots",
            ids.into_iter().map(Object::Reference).collect::<Vec<_>>(),
        );
    });

    let output = export(&document, &[0], 96.0).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    let page = pdf.get_pages()[&1];
    let annots = pdf
        .get_dictionary(page)
        .unwrap()
        .get(b"Annots")
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(annots.len(), 3);
    for annot in annots {
        let annot = pdf.get_dictionary(annot.as_reference().unwrap()).unwrap();
        assert_eq!(annot.get(b"P").unwrap().as_reference().unwrap(), page);
    }
}

#[test]
fn public_pdf_paper_rejects_metadata_annotation_owned_by_unselected_page() {
    let mut document = document_with_records(
        true,
        None,
        0,
        1,
        false,
        &[[PDF_BINDING as i32, 0, 0, 0, NOTE_WIDTH as i32, 1485]],
        &[[SOURCE_WIDTH, SOURCE_HEIGHT], [640.0, 480.0]],
    );
    let resource = &document.metadata.archive_resources[0];
    let ArchiveResourceContent::Opaque { data } = &resource.content else {
        panic!("expected PDF resource")
    };
    let mut source = PdfDocument::load_mem(data).unwrap();
    let pages = source.get_pages();
    let annotation = source.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Text",
        "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
    });
    // The metadata references the annotation without an /Annots occurrence.
    let metadata = source.add_object(Stream::new(
        dictionary! { "Type" => "Metadata", "Subtype" => "XML", "LinkedAnnotation" => annotation },
        br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"/></x:xmpmeta>"#.to_vec(),
    ));
    source
        .get_dictionary_mut(pages[&1])
        .unwrap()
        .set("Metadata", metadata);

    let mut export_with_owner = |owner: ObjectId| {
        source
            .get_dictionary_mut(annotation)
            .unwrap()
            .set("P", owner);
        let mut data = Vec::new();
        source.save_to(&mut data).unwrap();
        document.metadata.archive_resources[0].content = ArchiveResourceContent::Opaque { data };
        export(&document, &[0], 96.0)
    };

    let output = export_with_owner(pages[&1]).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    let selected = pdf.get_pages()[&1];
    let page = pdf.get_dictionary(selected).unwrap();
    let metadata_id = page.get(b"Metadata").unwrap().as_reference().unwrap();
    let metadata = pdf.get_object(metadata_id).unwrap().as_stream().unwrap();
    let annotation_id = metadata
        .dict
        .get(b"LinkedAnnotation")
        .unwrap()
        .as_reference()
        .unwrap();
    let annotation = pdf.get_dictionary(annotation_id).unwrap();
    assert_eq!(
        annotation.get(b"P").unwrap().as_reference().unwrap(),
        selected
    );
    assert!(matches!(
        export_with_owner(pages[&2]),
        Err(PdfError::InvalidPageSize { page_index: 0 })
    ));
}

#[test]
fn public_pdf_paper_maps_contiguous_records_to_their_source_pages_and_physical_boxes() {
    let records = [
        [PDF_BINDING as i32, 0, 0, 0, NOTE_WIDTH as i32, 1485],
        [PDF_BINDING as i32, 1, 0, 1485, NOTE_WIDTH as i32, 3012],
        [PDF_BINDING as i32, 2, 0, 3012, NOTE_WIDTH as i32, 4539],
    ];
    let sizes = [
        [SOURCE_WIDTH, SOURCE_HEIGHT],
        [640.0, 480.0],
        [612.0, 792.0],
    ];
    let document = document_with_records(true, None, 0, 1, true, &records, &sizes);
    let output = export(&document, &[0], 96.0).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    assert_eq!(pdf.get_pages().len(), 11);
    assert_eq!(output.pages.len(), 11);
    for (index, [width, height]) in sizes.iter().enumerate() {
        assert_eq!(
            page_box(&pdf, index as u32 + 1),
            [0.0, 0.0, f64::from(*width), f64::from(*height)]
        );
    }
    assert_eq!(page_box(&pdf, 4), [0.0, 0.0, 600.0, 505.0]);
    assert!(page_invokes_crossing_stroke_form(&pdf, 1));
    assert!(page_invokes_crossing_stroke_form(&pdf, 2));

    // The first selected source page need not be page zero. Its physical box
    // also distinguishes the source index from an output ordinal.
    let offset_records = records.map(|mut record| {
        record[1] += 1;
        record
    });
    let offset_sizes = [[100.0, 200.0], sizes[0], sizes[1], sizes[2]];
    let offset_document =
        document_with_records(true, None, 0, 1, false, &offset_records, &offset_sizes);
    let offset_output = export(&offset_document, &[0], 96.0).unwrap();
    let offset_pdf = PdfDocument::load_mem(&offset_output.bytes).unwrap();
    assert_eq!(offset_pdf.get_pages().len(), 11);
    for (index, [width, height]) in sizes.iter().enumerate() {
        assert_eq!(
            page_box(&offset_pdf, index as u32 + 1),
            [0.0, 0.0, f64::from(*width), f64::from(*height)]
        );
    }
    assert!(page_invokes_crossing_stroke_form(&offset_pdf, 1));
    assert!(page_invokes_crossing_stroke_form(&offset_pdf, 2));

    for indices in [[0, 0, 2], [2, 1, 0], [2, 0, 2]] {
        let reordered = std::array::from_fn::<_, 3, _>(|index| {
            let mut record = records[index];
            record[1] = indices[index];
            record
        });
        let document = document_with_records(true, None, 0, 1, true, &reordered, &sizes);
        let output = export(&document, &[0], 96.0).unwrap();
        let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
        assert_eq!(pdf.get_pages().len(), 11);
        for (index, source_index) in indices.into_iter().enumerate() {
            let [width, height] = sizes[source_index as usize];
            assert_eq!(
                page_box(&pdf, index as u32 + 1),
                [0.0, 0.0, f64::from(width), f64::from(height)]
            );
        }
        assert!(page_invokes_crossing_stroke_form(&pdf, 1));
        assert!(page_invokes_crossing_stroke_form(&pdf, 2));
        let page_ids = pdf.get_pages();
        assert_ne!(page_ids[&1], page_ids[&2]);
        assert_ne!(page_ids[&1], page_ids[&3]);
    }
    let mut out_of_range = records;
    out_of_range[1][1] = 7;
    let invalid = document_with_records(true, None, 0, 1, true, &out_of_range, &sizes);
    assert!(matches!(
        export(&invalid, &[0], 96.0),
        Err(PdfError::UnsupportedPdfPaper { .. })
    ));
    let mut gap = records;
    gap[1][3] += 1;
    let invalid = document_with_records(true, None, 0, 1, true, &gap, &sizes);
    assert!(matches!(
        export(&invalid, &[0], 96.0),
        Err(PdfError::UnsupportedPdfPaper { .. })
    ));
}

#[test]
fn public_pdf_paper_keeps_large_integer_origin_in_overlay_commands() {
    let document = document_with_source_page(0, |source, page_id| {
        source.get_dictionary_mut(page_id).unwrap().set(
            "MediaBox",
            vec![
                16_777_217_i64.into(),
                0.into(),
                16_777_943_i64.into(),
                595.into(),
            ],
        );
        let content_id = source.add_object(Stream::new(
            Dictionary::new(),
            b"1 0 0 rg 16777317 100 100 100 re f\n".to_vec(),
        ));
        source
            .get_dictionary_mut(page_id)
            .unwrap()
            .set("Contents", content_id);
    });

    let output = export(&document, &[0], 96.0).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    let content = pdf.get_page_content(pdf.get_pages()[&1]).unwrap();
    let commands = String::from_utf8(content).unwrap();
    let overlay = commands
        .lines()
        .find(|line| line.contains("/SDOCXOverlay Do"))
        .unwrap();
    let tokens: Vec<_> = overlay.split_whitespace().collect();
    let re = tokens.iter().position(|token| *token == "re").unwrap();
    let clip: Vec<f64> = tokens[re - 4..re]
        .iter()
        .map(|token| token.parse().unwrap())
        .collect();
    assert_eq!(clip, [16_777_217.0, 0.0, 726.0, 595.0]);
    assert_eq!(&tokens[re + 1..re + 3], ["W", "n"]);
    let cm = tokens.iter().position(|token| *token == "cm").unwrap();
    let matrix: Vec<f64> = tokens[cm - 6..cm]
        .iter()
        .map(|token| token.parse().unwrap())
        .collect();
    assert_eq!(matrix[4], 16_777_217.0);
    assert_eq!(&tokens[cm + 1..cm + 3], ["/SDOCXOverlay", "Do"]);
}

#[test]
fn public_pdf_paper_preserves_reversed_inherited_boxes_and_uses_normalized_clip() {
    let mut document = document(true, None, 90, 1);
    let ArchiveResourceContent::Opaque { data } =
        &mut document.metadata.archive_resources[0].content
    else {
        panic!("test source PDF must be retained bytes");
    };
    let mut source = PdfDocument::load_mem(data).unwrap();
    let page_id = source.get_pages()[&1];
    let parent_id = source
        .get_dictionary(page_id)
        .unwrap()
        .get(b"Parent")
        .unwrap()
        .as_reference()
        .unwrap();
    let page = source.get_dictionary_mut(page_id).unwrap();
    page.remove(b"MediaBox");
    page.remove(b"CropBox");
    let coordinates = [570.into(), 35.5_f64.into(), 20.into(), 535.5_f64.into()]
        .map(|value: Object| Object::Reference(source.add_object(value)));
    let crop_id = source.add_object(Object::Array(coordinates.to_vec()));
    let parent = source.get_dictionary_mut(parent_id).unwrap();
    parent.set("MediaBox", vec![600.into(), 600.into(), 0.into(), 0.into()]);
    parent.set("CropBox", crop_id);
    let source_content = source.get_page_content(page_id).unwrap();
    let mut bytes = Vec::new();
    source.save_to(&mut bytes).unwrap();
    *data = bytes;

    let output = export(&document, &[0], 96.0).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    assert_eq!(pdf.get_pages().len(), 11);
    assert!(page_invokes_crossing_stroke_form(&pdf, 1));
    let page = pdf.get_dictionary(pdf.get_pages()[&1]).unwrap();
    let crop = pdf
        .dereference(page.get(b"CropBox").unwrap())
        .unwrap()
        .1
        .as_array()
        .unwrap();
    assert_eq!(
        crop.iter()
            .map(|v| number(pdf.dereference(v).unwrap().1).unwrap())
            .collect::<Vec<_>>(),
        [570.0, 35.5, 20.0, 535.5]
    );
    let output_content = pdf.get_page_content(pdf.get_pages()[&1]).unwrap();
    assert!(
        output_content
            .windows(source_content.len())
            .any(|part| part == source_content)
    );
    let commands = Content::decode(&output_content).unwrap();
    let clip = commands
        .operations
        .iter()
        .rfind(|operation| operation.operator == "re")
        .expect("overlay clipping rectangle");
    assert_eq!(
        clip.operands
            .iter()
            .map(|v| number(v).unwrap())
            .collect::<Vec<_>>(),
        [20.0, 35.5, 550.0, 500.0]
    );
}

#[test]
fn public_pdf_paper_imports_blank_pages_with_null_contents() {
    for indirect in [false, true] {
        let note = document_with_source_page(0, |source, page_id| {
            let contents = if indirect {
                Object::Reference(source.add_object(Object::Null))
            } else {
                Object::Null
            };
            source
                .get_dictionary_mut(page_id)
                .unwrap()
                .set("Contents", contents);
        });

        let output = export(&note, &[0], 96.0).unwrap();
        let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
        assert!(page_invokes_crossing_stroke_form(&pdf, 1));
        let page = pdf.get_dictionary(pdf.get_pages()[&1]).unwrap();
        let contents = page.get(b"Contents").unwrap().as_array().unwrap();
        let mut depth = 0;
        let mut found_overlay = false;
        for item in contents {
            let stream = pdf.dereference(item).unwrap().1.as_stream().unwrap();
            let content = Content::decode(&stream.decompressed_content().unwrap()).unwrap();
            for operation in content.operations {
                match operation.operator.as_str() {
                    "q" => depth += 1,
                    "Q" => {
                        depth -= 1;
                        assert!(depth >= 0);
                    }
                    "Do" => found_overlay = true,
                    _ => {}
                }
            }
        }
        assert_eq!(depth, 0);
        assert!(found_overlay);
    }
}

#[test]
fn public_pdf_paper_imports_multiple_page_tree_only_sources_in_record_order() {
    let records = [
        [PDF_BINDING as i32, 0, 0, 0, NOTE_WIDTH as i32, 1485],
        [43, 0, 0, 1485, NOTE_WIDTH as i32, 3012],
        [PDF_BINDING as i32, 0, 0, 3012, NOTE_WIDTH as i32, 4539],
    ];
    let mut document = document_with_records(
        true,
        None,
        0,
        1,
        true,
        &records,
        &[[SOURCE_WIDTH, SOURCE_HEIGHT]],
    );
    document.metadata.media_manifest = Some(media_manifest_entries(&[
        (PDF_BINDING, "paper.pdf"),
        (43, "other.pdf"),
    ]));
    document.metadata.archive_resources.push(ArchiveResource {
        name: "media/other.pdf".into(),
        archive_id: None,
        content: ArchiveResourceContent::Opaque {
            data: source_pdf_pages(0, 1, &[[400.0, 300.0]]),
        },
    });
    let output = export(&document, &[0], 96.0).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    assert_eq!(pdf.get_pages().len(), 11);
    assert_eq!(
        page_box(&pdf, 1),
        [0.0, 0.0, f64::from(SOURCE_WIDTH), f64::from(SOURCE_HEIGHT)]
    );
    assert_eq!(page_box(&pdf, 2), [0.0, 0.0, 400.0, 300.0]);
    assert_eq!(page_box(&pdf, 3), page_box(&pdf, 1));
    assert!(page_invokes_crossing_stroke_form(&pdf, 1));
    assert!(page_invokes_crossing_stroke_form(&pdf, 2));
    assert_ne!(pdf.get_pages()[&1], pdf.get_pages()[&3]);

    let ArchiveResourceContent::Opaque { data } =
        &mut document.metadata.archive_resources[1].content
    else {
        unreachable!()
    };
    let mut source = PdfDocument::load_mem(data).unwrap();
    let root = source.trailer.get(b"Root").unwrap().as_reference().unwrap();
    source
        .get_dictionary_mut(root)
        .unwrap()
        .set("PageMode", Object::Name(b"UseOutlines".to_vec()));
    let mut bytes = Vec::new();
    source.save_to(&mut bytes).unwrap();
    *data = bytes;
    assert!(matches!(
        export(&document, &[0], 96.0),
        Err(PdfError::UnsupportedPdfPaper { .. })
    ));
}

#[test]
fn public_pdf_paper_uses_native_crop_and_quarter_turn_placement() {
    // Native AddPages/body-writer controls establish these source-to-display
    // inverse matrices. Object rotations remain a separate unsupported case.
    let crop = [20.0_f64, 35.0, 570.0, 535.0];
    for rotation in [0, 90, 180, 270] {
        let document = document_with_source_page(rotation, |source, page_id| {
            source
                .get_dictionary_mut(page_id)
                .unwrap()
                .set("CropBox", crop.map(Object::from).to_vec());
        });
        for dpi in [72.0_f32, 144.0] {
            let output = export(&document, &[0], dpi).unwrap();
            let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
            assert_eq!(pdf.get_pages().len(), 11);
            let page_id = pdf.get_pages()[&1];
            let page = pdf.get_dictionary(page_id).unwrap();
            assert_eq!(page.get(b"Rotate").unwrap().as_i64().unwrap(), rotation);
            assert_eq!(
                page_box(&pdf, 1),
                [0.0, 0.0, f64::from(SOURCE_WIDTH), f64::from(SOURCE_HEIGHT)]
            );
            let saved_crop = page.get(b"CropBox").unwrap().as_array().unwrap();
            let values = saved_crop
                .iter()
                .map(|v| f64::from(v.as_float().unwrap()))
                .collect::<Vec<_>>();
            assert_eq!(values, crop);
            for page_number in 2..=11 {
                assert_eq!(
                    page_box(&pdf, page_number),
                    [0.0, 0.0, 600.0, 505.0],
                    "rotation={rotation}, dpi={dpi}, page={page_number}"
                );
            }
            assert!(page_invokes_crossing_stroke_form(&pdf, 1));

            let (width, height) = if rotation % 180 == 0 {
                (550.0, 500.0)
            } else {
                (500.0, 550.0)
            };
            let scale = width / f64::from(NOTE_WIDTH);
            let scene_height = (height / scale).ceil();
            let k = scale / (72.0 / f64::from(dpi));
            let dy = height - scale * scene_height;
            let expected = match rotation {
                0 => [k, 0.0, 0.0, k, crop[0], crop[1] + dy],
                90 => [0.0, k, -k, 0.0, crop[2] - dy, crop[1]],
                180 => [-k, 0.0, 0.0, -k, crop[2], crop[3] - dy],
                270 => [0.0, -k, k, 0.0, crop[0] + dy, crop[3]],
                _ => unreachable!(),
            };
            let content = Content::decode(&pdf.get_page_content(page_id).unwrap()).unwrap();
            let matrix = content
                .operations
                .iter()
                .rev()
                .find(|op| op.operator == "cm")
                .unwrap();
            assert_eq!(matrix.operands.len(), 6);
            for (actual, expected) in matrix.operands.iter().zip(expected) {
                let actual = actual.as_float().map(f64::from).unwrap();
                assert!(
                    (actual - expected).abs() < 0.0001,
                    "rotation={rotation} dpi={dpi}: actual={actual} expected={expected}"
                );
            }
        }
    }
}

#[test]
fn synthetic_pdf_paper_transports_page_graph() {
    let mut note = document(true, None, 0, 1);
    let ArchiveResourceContent::Opaque { data } = &mut note.metadata.archive_resources[0].content
    else {
        panic!("expected embedded PDF paper");
    };
    let mut source = PdfDocument::load_mem(data).unwrap();
    let page_id = source.get_pages()[&1];
    let first_stream = source.get_page_contents(page_id)[0];
    let first_bytes = source
        .get_object(first_stream)
        .unwrap()
        .as_stream()
        .unwrap()
        .content
        .clone();
    let mut odd_nibble_path = ascii_hex(b"0 0 m 1 1 l S\n", false, false);
    odd_nibble_path.extend_from_slice(b" 2>");
    let unterminated_path = ascii_hex(b"0 0 1 rg 30 30 300 300 re f\n", false, false);
    let second_stream = source.add_object(Stream::new(
        dictionary! { "Filter" => "ASCIIHexDecode" },
        odd_nibble_path.clone(),
    ));
    let third_stream = source.add_object(Stream::new(
        dictionary! { "Filter" => "ASCIIHexDecode" },
        unterminated_path.clone(),
    ));
    let group = source.add_object(dictionary! {
        "Type" => "Group", "S" => "Transparency", "CS" => "DeviceRGB", "I" => true,
    });
    let page = source.get_dictionary_mut(page_id).unwrap();
    page.set(
        "Contents",
        vec![
            Object::Reference(first_stream),
            Object::Reference(second_stream),
            Object::Reference(third_stream),
        ],
    );
    page.set("Group", group);
    data.clear();
    source.save_to(data).unwrap();

    let output = export(&note, &[0], 96.0).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    let imported = pdf.get_pages()[&1];
    let streams: Vec<_> = pdf
        .get_page_contents(imported)
        .into_iter()
        .map(|id| pdf.get_object(id).unwrap().as_stream().unwrap())
        .collect();
    let consecutive_source_streams = streams
        .windows(3)
        .find(|streams| streams[0].content == first_bytes)
        .expect("three imported source streams in order");
    for (stream, encoded) in consecutive_source_streams[1..]
        .iter()
        .zip([odd_nibble_path, unterminated_path])
    {
        assert_eq!(stream.content, encoded);
        assert_eq!(
            stream.dict.get(b"Filter").unwrap().as_name().unwrap(),
            b"ASCIIHexDecode"
        );
    }
    let group =
        resolve_dictionary_entry(&pdf, pdf.get_dictionary(imported).unwrap(), b"Group").unwrap();
    assert_eq!(group.get(b"S").unwrap().as_name().unwrap(), b"Transparency");
    assert_eq!(group.get(b"CS").unwrap().as_name().unwrap(), b"DeviceRGB");
    assert!(group.get(b"I").unwrap().as_bool().unwrap());
    assert!(page_invokes_xobject(&pdf, 1, b"Image", |stream, _| stream
        .content
        == [0x31, 0x62, 0x93]));
}

fn add_mixed_pen_strokes(document: &mut Document) {
    let mut fountain = document.pages[0].strokes().next().unwrap().clone();
    fountain.points = vec![
        sdocx::Point { x: 132.0, y: 211.0 },
        sdocx::Point { x: 128.0, y: 212.0 },
        sdocx::Point { x: 124.0, y: 220.0 },
    ];
    fountain.bbox = bbox(124.0, 211.0, 132.0, 220.0);
    fountain.pen_width = 1.0;
    fountain.pressures = vec![0.1, 0.5, 0.75];
    fountain.timestamps = vec![0, 2, 4];
    fountain.tilts = vec![0.52; 3];
    fountain.orientations = vec![-1.32; 3];
    let rendering = fountain.rendering.as_mut().unwrap();
    rendering.metadata.as_mut().unwrap().bbox = fountain.bbox;
    rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.FountainPen".into());
    rendering.advanced_settings = Some("18;0;100;".into());
    rendering.tool_type_raw = 2;
    rendering.properties.compressed = true;
    rendering.properties.stylus_channels = true;
    rendering.properties.binary_added = true;
    rendering.properties.millisecond_timestamps = true;
    rendering.style = Default::default();
    rendering.style.color_argb = Some(0x80000000);
    rendering.style.pen_size = Some(1.0);
    document.pages[0].objects.push(fountain.into());
    let mut airbrush = document.pages[0].strokes().next().unwrap().clone();
    airbrush.points = (0..5)
        .map(|i| sdocx::Point {
            x: 300.0 + f64::from(i) * 3.0,
            y: 300.0 + f64::from(i * i) * 0.5,
        })
        .collect();
    airbrush.pressures = vec![0.3; 5];
    airbrush.tilts = vec![0.12; 5];
    airbrush.orientations = vec![0.2; 5];
    airbrush.timestamps = vec![300, 315, 330, 345, 360];
    airbrush.pen_width = 3.144;
    airbrush.bbox = bbox(300.0, 300.0, 312.0, 308.0);
    let rendering = airbrush.rendering.as_mut().unwrap();
    rendering.metadata.as_mut().unwrap().bbox = airbrush.bbox;
    rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.AirBrushPen".into());
    rendering.advanced_settings = Some(String::new());
    rendering.tool_type_raw = 1;
    rendering.properties.compressed = true;
    rendering.properties.fixed_width = false;
    rendering.style.pen_size = Some(3.144);
    rendering.style.color_argb = Some(0xff44_aaee);
    rendering.style.stroke_type_raw = Some(0);
    rendering.style.color_type_raw = Some(0);
    document.pages[0].objects.push(airbrush.into());
    let mut ink = document.pages[0].strokes().next().unwrap().clone();
    ink.points = vec![
        sdocx::Point { x: 200.0, y: 250.0 },
        sdocx::Point { x: 208.0, y: 250.0 },
    ];
    ink.pressures = vec![0.25, 0.5];
    ink.timestamps = vec![100, 110];
    ink.tilts = vec![0.0; 2];
    ink.orientations = vec![0.0; 2];
    ink.bbox = bbox(200.0, 250.0, 208.0, 250.0);
    ink.pen_width = 4.0;
    let rendering = ink.rendering.as_mut().unwrap();
    rendering.metadata.as_mut().unwrap().bbox = ink.bbox;
    rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.InkPen2".into());
    rendering.advanced_settings = Some("9;".into());
    rendering.tool_type_raw = 2;
    rendering.properties.compressed = true;
    rendering.properties.stylus_channels = true;
    rendering.properties.binary_added = true;
    rendering.properties.millisecond_timestamps = false;
    rendering.properties.fixed_width = false;
    rendering.style = Default::default();
    rendering.style.color_argb = Some(0xff336699);
    rendering.style.pen_size = Some(4.0);
    rendering.style.initial_tolerance = Some(0.0);
    rendering.style.line_type_raw = Some(0);
    rendering.style.stroke_type_raw = Some(0);
    document.pages[0].objects.push(ink.into());
}

fn mixed_pen_options() -> sdocx::RenderOptions {
    let mut options = sdocx::RenderOptions::default();
    options.airbrush_profile = Some(sdocx::AirBrushRenderProfile::SavedV2);
    options.inkpen2_profile = Some(sdocx::InkPen2RenderProfile {
        screen_width: 1920,
        screen_height: 1080,
        enhanced_antialias: false,
    });
    options
}

fn exponential_functions(pdf: &PdfDocument) -> Vec<&Dictionary> {
    pdf.objects
        .values()
        .filter_map(|object| object.as_dict().ok())
        .filter(|dict| dict.get(b"FunctionType").ok() == Some(&Object::Integer(2)))
        .collect()
}

fn assert_distinct_gradient_functions(functions: &[&Dictionary]) {
    assert!(!functions.is_empty(), "missing gradient functions");
    for (index, function) in functions.iter().enumerate() {
        assert!(
            !functions[..index].contains(function),
            "repeated gradient function {function:?}"
        );
    }
}

#[test]
fn airbrush_pdf_paper_keeps_source_and_native_ink() {
    let mut document = document(true, None, 0, 1);
    add_mixed_pen_strokes(&mut document);
    let layout = sdocx::layout_document(&document);
    let options = mixed_pen_options();
    let mut pdf_options = PdfOptions::default();
    pdf_options.pdf_paper_fixed_axis_size = Some(1080);
    let output = render_layout_pages_pdf_detailed_with_fonts(
        &document,
        &layout,
        &[0],
        &options,
        &pdf_options,
        &FontBook::default(),
    )
    .unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    assert_eq!(
        page_box(&pdf, 1),
        [0.0, 0.0, f64::from(SOURCE_WIDTH), f64::from(SOURCE_HEIGHT)]
    );
    let source = Content::decode(&pdf.get_page_content(pdf.get_pages()[&1]).unwrap()).unwrap();
    assert!(source.operations.iter().any(|op| {
        op.operator == "Do"
            && op
                .operands
                .last()
                .is_some_and(|o| o.as_name().ok() == Some(b"Im0"))
    }));
    assert!(source.operations.iter().any(|op| op.operator == "S"));
    assert!(
        pdf.objects
            .values()
            .any(|object| object.as_stream().is_ok_and(|stream| {
                stream
                    .dict
                    .get(b"Subtype")
                    .ok()
                    .and_then(|value| value.as_name().ok())
                    == Some(b"Image")
                    && stream
                        .decompressed_content()
                        .unwrap_or_else(|_| stream.content.clone())
                        == [0x31, 0x62, 0x93]
            }))
    );
    let functions = exponential_functions(&pdf);
    let mut fallback_options = options.clone();
    fallback_options.airbrush_profile = None;
    let fallback = render_layout_pages_pdf_detailed_with_fonts(
        &document,
        &layout,
        &[0],
        &fallback_options,
        &pdf_options,
        &FontBook::default(),
    )
    .unwrap();
    let fallback_pdf = PdfDocument::load_mem(&fallback.bytes).unwrap();
    let fallback_count = exponential_functions(&fallback_pdf).len();
    assert!(
        fallback_count > functions.len(),
        "AirBrush activates function reuse"
    );
    assert_distinct_gradient_functions(&functions);
}

#[test]
fn retained_text_airbrush_and_native_ink_export_together() {
    let mut document = document(false, None, 0, 1);
    document.metadata.page_mode = Some(0);
    document.pages[0].width = 600;
    document.pages[0].height = 600;
    add_mixed_pen_strokes(&mut document);
    let ink = document.pages[0]
        .strokes_mut()
        .last()
        .unwrap()
        .rendering
        .as_mut()
        .unwrap();
    ink.properties.rainbow_effect = true;
    ink.style.color_type_raw = Some(1);
    ink.style.gradient_colors_argb = Some(vec![0xff336699, 0xffcc8844]);
    ink.style.rainbow_distance = Some(100);
    ink.style.rainbow_offset = Some(0.0);
    let mut text = rich_text("Paper text", Vec::new());
    text.bbox = bbox(50.0, 50.0, 450.0, 100.0);
    document.pages[0]
        .objects
        .push(PageElement::TextBox(text).into());
    let options = mixed_pen_options();
    let bytes = sdocx::render_document_pdf(&document, &options, &PdfOptions::default()).unwrap();
    let pdf = PdfDocument::load_mem(&bytes).unwrap();
    assert_eq!(
        pdf.extract_text(&[1]).unwrap().replace(['\n', ' '], ""),
        "Papertext"
    );
    let type4 = pdf
        .objects
        .values()
        .filter(|o| {
            o.as_stream()
                .is_ok_and(|s| s.dict.get(b"FunctionType").ok() == Some(&Object::Integer(4)))
        })
        .count();
    assert!(
        type4 > 0,
        "per-stamp native ink must lower to calculator functions"
    );
    assert_distinct_gradient_functions(&exponential_functions(&pdf));
}

#[test]
fn public_pdf_paper_density_three_parsed_implicit_default_empty_paragraph() {
    let lines = "A\n".repeat(80);
    for (text, imported_count, second_count, first, blank_gaps) in [
        (format!("\n{lines}B"), 21, 23, 73.95, 0),
        (format!("{lines}\nB"), 22, 22, 51.0, 1),
        (format!("{lines}B\n"), 22, 22, 51.0, 0),
    ] {
        let pdf = export_density_three_parsed_body(&text, None);
        let pages = pdf.get_pages();
        let extracted: Vec<_> = pages
            .keys()
            .map(|&page| {
                let text = pdf.extract_text(&[page]).unwrap();
                [text.matches('A').count(), text.matches('B').count()]
            })
            .collect();
        assert_eq!(
            &extracted[..4],
            &[[0, 0], [second_count, 0], [23, 0], [13, 1]]
        );
        assert!(extracted[4..].iter().all(|counts| *counts == [0, 0]));

        let mut baselines = Vec::new();
        for (page, lines) in pdf_paper_body_baselines(&pdf) {
            let expected = match page {
                1 => imported_count,
                2 => second_count,
                3 => 23,
                4 => 14,
                _ => 0,
            };
            assert_eq!(lines.len(), expected, "page {page}");
            baselines.extend(lines);
        }
        assert_empty_paragraph_spacing(baselines, first, 68.85, 91.8, blank_gaps);
    }
}

#[test]
fn public_pdf_paper_long_indented_paragraphs_cross_pages() {
    let mut document = document(true, None, 0, 1);
    document.metadata.default_page_dimensions = Some((1080, SEGMENT_HEIGHT));
    document.metadata.flow_dimensions = Some((NOTE_WIDTH, NOTE_HEIGHT));
    let text = format!(
        "{}\n{}",
        "AV abc ".repeat(120).trim_end(),
        "To abc ".repeat(120).trim_end()
    );
    let mut body = parsed_body_optional_size(&text, None);
    body.paragraphs = vec![RichTextParagraph {
        kind: RichTextParagraphType::IndentLevel,
        start_paragraph: 0,
        end_paragraph: 1,
        payload: [1_u32.to_le_bytes(), 1_u32.to_le_bytes()].concat(),
    }];
    document.metadata.note_text = Some(body);
    let output = export(&document, &[0], 96.0).unwrap();
    let pdf = PdfDocument::load_mem(&output.bytes).unwrap();
    assert_eq!(pdf.extract_text(&[2]).unwrap().matches("To").count(), 15);
    let imported = imported_text_form(&pdf);
    let continuation =
        Content::decode(&pdf.get_page_content(pdf.get_pages()[&2]).unwrap()).unwrap();
    let page_baselines =
        [&imported, &continuation].map(|content| text_baselines(content).collect::<Vec<_>>());
    assert!(page_baselines.iter().all(|lines| !lines.is_empty()));
    let distinct = page_baselines.map(|mut lines| {
        lines.sort_by(f64::total_cmp);
        lines.dedup();
        lines
    });
    assert!(
        distinct[0]
            .iter()
            .all(|baseline| !distinct[1].contains(baseline))
    );
    assert_eq!(distinct.iter().map(Vec::len).sum::<usize>(), 24);
}

mod source_page_properties {
    use super::*;
    use proptest::prelude::*;

    fn number(value: f64, as_integer: bool) -> Object {
        if as_integer && value.fract() == 0.0 && value.abs() < 9e15 {
            Object::Integer(value as i64)
        } else {
            Object::Real(value as f32)
        }
    }

    fn ordered_box([x0, y0, x1, y1]: [f64; 4], order: usize, as_integer: bool) -> Object {
        let corners = [
            [x0, y0, x1, y1],
            [x1, y1, x0, y0],
            [x0, y1, x1, y0],
            [x1, y0, x0, y1],
        ];
        Object::Array(
            corners[order]
                .map(|value| number(value, as_integer))
                .to_vec(),
        )
    }

    fn supported_boxes() -> impl Strategy<Value = (Object, Option<Object>)> {
        let origin = prop_oneof![
            Just(0.0),
            (-500_i32..500).prop_map(f64::from),
            Just(16_777_216.0),
            Just(2_147_483_000.0),
            Just(-4_294_967_296.0),
        ];
        (
            origin.clone(),
            origin,
            0_usize..4,
            any::<bool>(),
            proptest::option::weighted(0.3, 0_usize..4),
        )
            .prop_map(|(x0, y0, order, as_integer, crop_order)| {
                let (x1, y1) = (x0 + f64::from(SOURCE_WIDTH), y0 + f64::from(SOURCE_HEIGHT));
                let media = ordered_box([x0, y0, x1, y1], order, as_integer);
                let crop = crop_order.map(|order| {
                    ordered_box([x0 - 64.0, y0 + 64.0, x1 - 64.0, y1], order, as_integer)
                });
                (media, crop)
            })
    }

    fn arbitrary_box() -> impl Strategy<Value = Object> {
        let coordinates = proptest::collection::vec(
            prop_oneof![
                (-2000_i64..2000).prop_map(Object::Integer),
                any::<f32>().prop_map(Object::Real),
                Just(Object::Null),
            ],
            0..6,
        );
        prop_oneof![
            9 => supported_boxes().prop_map(|(media, _)| media),
            1 => coordinates.prop_map(Object::Array),
        ]
    }

    fn ascii_hex_stream(bytes: Vec<u8>) -> Stream {
        Stream::new(dictionary! { "Filter" => "ASCIIHexDecode" }, bytes)
    }

    fn supported_contents() -> impl Strategy<Value = Option<Stream>> {
        let plain = b"0 0 1 rg 30 30 300 300 re f\n";
        prop_oneof![
            2 => Just(Some(Stream::new(Dictionary::new(), plain.to_vec()))),
            2 => (any::<bool>(), any::<bool>()).prop_map(|(spaced, terminated)| {
                Some(ascii_hex_stream(ascii_hex(plain, spaced, terminated)))
            }),
            1 => Just(None),
        ]
    }

    fn arbitrary_contents() -> impl Strategy<Value = Option<Stream>> {
        prop_oneof![
            10 => supported_contents(),
            1 => proptest::collection::vec(any::<u8>(), 0..40)
                .prop_map(|bytes| Some(ascii_hex_stream(bytes))),
        ]
    }

    #[derive(Debug)]
    struct SourcePage {
        media: Object,
        crop: Option<Object>,
        rotate: i64,
        contents: Option<Stream>,
    }

    impl SourcePage {
        fn note(&self, user_unit: Object) -> Document {
            document_with_source_page(0, |source, page_id| {
                let contents = self
                    .contents
                    .as_ref()
                    .map(|stream| source.add_object(stream.clone()));
                let page = source.get_dictionary_mut(page_id).unwrap();
                page.set("MediaBox", self.media.clone());
                if let Some(crop) = &self.crop {
                    page.set("CropBox", crop.clone());
                }
                page.set("Rotate", self.rotate);
                page.set("UserUnit", user_unit);
                page.set("Contents", contents.map_or(Object::Null, Object::Reference));
            })
        }

        fn assert_preserved(
            &self,
            note: &Document,
            output: &sdocx::PdfOutput,
        ) -> proptest::test_runner::TestCaseResult {
            let pdf = PdfDocument::load_mem(&output.bytes)?;
            let pages = pdf.get_pages();
            prop_assert_eq!(pages.len(), 11);
            prop_assert_eq!(output.pages.len(), pages.len());
            for (index, report) in output.pages.iter().enumerate() {
                prop_assert_eq!((report.page_index, report.source_page_index), (0, 0));
                prop_assert_eq!(
                    report.paper_page,
                    Some(sdocx::PdfPaperPage { index, count: 11 })
                );
            }

            let ArchiveResourceContent::Opaque { data } =
                &note.metadata.archive_resources[0].content
            else {
                panic!("expected source PDF");
            };
            let source = PdfDocument::load_mem(data)?;
            let saved = source.get_dictionary(source.get_pages()[&1])?;
            let imported = pdf.get_dictionary(pages[&1])?;
            for key in [b"MediaBox".as_slice(), b"CropBox", b"Rotate", b"UserUnit"] {
                prop_assert_eq!(imported.get(key).ok(), saved.get(key).ok());
            }
            if let Some(expected) = &self.contents {
                prop_assert!(preserves_source_stream(
                    &pdf,
                    &expected.content,
                    expected.dict.get(b"Filter").ok()
                ));
            }
            Ok(())
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn supported_source_pages_require_unit_scale(
            (media, crop) in supported_boxes(),
            rotate in proptest::sample::select(&[0_i64, 90, 180, 270][..]),
            contents in supported_contents(),
        ) {
            let page = SourcePage { media, crop, rotate, contents };
            let note = page.note(Object::Integer(1));
            let output = export(&note, &[0], 96.0)?;
            page.assert_preserved(&note, &output)?;

            let scaled = page.note(Object::Integer(2));
            prop_assert!(matches!(
                export(&scaled, &[0], 96.0),
                Err(PdfError::UnsupportedPdfPaper {
                    output_page_index: 0, source_page_index: 0, record_count: 1,
                })
            ), "a non-unit UserUnit must be rejected as unsupported PDF paper");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn arbitrary_source_pages_export_or_report_why(
            media in arbitrary_box(),
            crop in proptest::option::weighted(0.3, arbitrary_box()),
            rotate in prop_oneof![8 => Just(0_i64), 1 => Just(90), 1 => Just(180), 1 => Just(270), 1 => any::<i64>()],
            user_unit in prop_oneof![8 => Just(Object::Integer(1)), 1 => Just(Object::Real(2.0)), 1 => any::<f32>().prop_map(Object::Real)],
            contents in arbitrary_contents(),
        ) {
            let page = SourcePage { media, crop, rotate, contents };
            let note = page.note(user_unit);
            match export(&note, &[0], 96.0) {
                Ok(output) => page.assert_preserved(&note, &output)?,
                Err(PdfError::UnsupportedPdfPaper { output_page_index: 0, source_page_index: 0, record_count: 1 }
                    | PdfError::InvalidPageSize { page_index: 0 }) => {}
                Err(error) => prop_assert!(false, "unexpected error importing the first source page: {error}"),
            }
            prop_assert!(sdocx::render_page_svg(&note, 0, &sdocx::RenderOptions::default()).is_some());
        }
    }
}
