use std::sync::Arc;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, content::Content, dictionary};

use crate::{
    ArchiveResource, ArchiveResourceContent, ArchiveResourceError, DocumentMetadata, MediaManifest,
    MediaManifestEntry, PdfOptions, PdfPaperRecord, PdfPaperRectangle, RenderedPage,
};

use super::admission::{
    PdfPaperAdmissionError, prepare_pdf_paper_records, rich_text_is_benign_blank,
};
use super::assembly::{
    OutputPage, SourcePdf, assemble_output_pages, assemble_prepared_output_pages,
    can_preserve_source, form_number, struct_parent_tree, supported_source_catalog,
};
use super::overlay::{constrain_overlay_page_in_document, render_singlex_pdf_paper_plan};
use super::plan::{SingleXOutputPage, SingleXPaperPlan, native_surface_height};
use super::source_pdf::{
    ParsedPdf, content_items, contents_bytes, deref, imported_overlay_placement, inherited,
    obj_dict, page_geometry, page_rotation, page_user_unit, rect_value,
};

const SDK_OVERLAY_PDF_UNITS_PER_NOTE_UNIT_AT_96_DPI: f64 = 0.75;

/// Wrap a full-note overlay with an independent physical page box and clip. The scene
/// retains complete selected object paths; only the PDF page's physical surface clips ink.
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

fn transform_point(matrix: [f64; 6], point: [f64; 2]) -> [f64; 2] {
    [
        matrix[0] * point[0] + matrix[2] * point[1] + matrix[4],
        matrix[1] * point[0] + matrix[3] * point[1] + matrix[5],
    ]
}

fn assert_modern_pdf_serialization(doc: &Document) {
    assert_eq!(doc.version, "1.7");
    assert!(doc.objects.values().any(|object| matches!(
        object,
        Object::Stream(stream)
            if stream.dict.get(b"Type").and_then(Object::as_name).is_ok_and(|name| name == b"ObjStm")
    )), "final output should use compressed object streams");
    assert!(doc.objects.values().any(|object| matches!(
        object,
        Object::Stream(stream)
            if stream.dict.get(b"Type").and_then(Object::as_name).is_ok_and(|name| name == b"XRef")
    )), "final output should use a cross-reference stream");
}

fn blank_rich_text(text: &str) -> crate::RichTextBox {
    crate::RichTextBox {
        text_area_type: None,
        bbox: crate::BoundingBox::default(),
        rotation_degrees: None,
        text: text.to_owned(),
        color: None,
        highlight_color: None,
        underline: false,
        font_size: None,
        runs: Vec::new(),
        spans: Vec::new(),
        paragraphs: Vec::new(),
        object_spans: Vec::new(),
        text_sections: Vec::new(),
        margins: None,
        gravity: None,
    }
}

#[test]
fn blank_body_admission_is_limited_to_native_confirmed_empty_and_lf_controls() {
    assert!(rich_text_is_benign_blank(&blank_rich_text("")));
    assert!(rich_text_is_benign_blank(&blank_rich_text("\n\n")));

    for text in [" ", "\t", "\r", "\r\n", "\u{00a0}", "\u{fffc}"] {
        assert!(
            !rich_text_is_benign_blank(&blank_rich_text(text)),
            "unexpectedly admitted {text:?}"
        );
    }
}

#[test]
fn blank_body_admission_allows_only_nonpainting_known_attributes() {
    let mut text = blank_rich_text("\n");
    text.spans = vec![
        crate::RichTextSpan {
            kind: crate::RichTextSpanType::FontSize,
            start_utf16: 0,
            end_utf16: 1,
            interval_type: crate::SpanIntervalType::ClosedOpen,
            payload: 12.0_f32.to_le_bytes().to_vec(),
        },
        crate::RichTextSpan {
            kind: crate::RichTextSpanType::ForegroundColor,
            start_utf16: 0,
            end_utf16: 1,
            interval_type: crate::SpanIntervalType::ClosedOpen,
            payload: [0, 0, 0, 0xff].to_vec(),
        },
    ];
    text.paragraphs = vec![
        crate::RichTextParagraph {
            kind: crate::RichTextParagraphType::Alignment,
            start_paragraph: 0,
            end_paragraph: 1,
            payload: 0_u32.to_le_bytes().to_vec(),
        },
        crate::RichTextParagraph {
            kind: crate::RichTextParagraphType::ParsingState,
            start_paragraph: 0,
            end_paragraph: 1,
            payload: 1_u32.to_le_bytes().to_vec(),
        },
    ];
    text.color = Some(crate::Color {
        r: 37,
        g: 37,
        b: 37,
    });
    text.font_size = Some(17.0);
    text.margins = Some([16.0, 10.0, 16.0, 10.0]);
    text.gravity = Some(0);
    text.text_sections = vec![crate::RichTextSection {
        start_utf16: 0,
        length_utf16: 1,
    }];
    assert!(rich_text_is_benign_blank(&text));

    let mut bullet = text.clone();
    bullet.paragraphs.push(crate::RichTextParagraph {
        kind: crate::RichTextParagraphType::Bullet,
        start_paragraph: 0,
        end_paragraph: 1,
        payload: 1_u32.to_le_bytes().to_vec(),
    });
    assert!(!rich_text_is_benign_blank(&bullet));

    text.spans.push(crate::RichTextSpan {
        kind: crate::RichTextSpanType::Underline,
        start_utf16: 0,
        end_utf16: 1,
        interval_type: crate::SpanIntervalType::ClosedOpen,
        payload: vec![1, 0],
    });
    assert!(!rich_text_is_benign_blank(&text));
}

#[test]
fn blank_body_admission_rejects_unknown_geometry_or_malformed_known_attributes() {
    let mut text = blank_rich_text("");
    text.gravity = Some(1);
    assert!(!rich_text_is_benign_blank(&text));

    text.gravity = None;
    text.bbox.x_max = 1.0;
    assert!(!rich_text_is_benign_blank(&text));

    text = blank_rich_text("\n");
    text.text_sections = vec![crate::RichTextSection {
        start_utf16: 0,
        length_utf16: 2,
    }];
    assert!(!rich_text_is_benign_blank(&text));
    text.text_sections.clear();
    text.margins = Some([f32::NAN, 0.0, 0.0, 0.0]);
    assert!(!rich_text_is_benign_blank(&text));
    text.margins = None;
    text.spans.push(crate::RichTextSpan {
        kind: crate::RichTextSpanType::FontSize,
        start_utf16: 0,
        end_utf16: 1,
        interval_type: crate::SpanIntervalType::ClosedOpen,
        payload: f32::NAN.to_le_bytes().to_vec(),
    });
    assert!(!rich_text_is_benign_blank(&text));
}

fn source_pdf() -> Vec<u8> {
    let mut pdf = Document::with_version("1.7");
    let pages_id = pdf.new_object_id();
    let ocg_id = pdf.add_object(dictionary! {
        "Type" => "OCG", "Name" => "Hidden source layer",
    });
    let struct_id = pdf.add_object(dictionary! { "Type" => "StructTreeRoot", "K" => vec![] });
    let font_id = pdf.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let appearance_id = pdf.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form", "FormType" => 1,
            "BBox" => vec![0.into(), 0.into(), 20.into(), 12.into()],
            "Resources" => dictionary! {},
        },
        b"q 0 1 0 rg 0 0 20 12 re f Q".to_vec(),
    ));
    let stamp_id = pdf.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Stamp", "Rect" => vec![4.into(), 4.into(), 24.into(), 16.into()],
        "F" => 4, "AP" => dictionary! { "N" => appearance_id },
    });
    let shared_resources = dictionary! {
        "Font" => dictionary! { "F1" => font_id },
        "Properties" => dictionary! { "Layer" => ocg_id },
    };

    let first_content = pdf.add_object(Stream::new(
        Dictionary::new(),
        b"/OC /Layer BDC 0 0 1 rg 10 10 25 25 re f EMC\nBT /F1 10 Tf 10 60 Td (source one) Tj ET\n"
            .to_vec(),
    ));
    let first_id = pdf.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "Contents" => first_content,
        "CropBox" => vec![10.into(), 12.into(), 190.into(), 148.into()],
        "Rotate" => 90, "UserUnit" => 2,
        "Group" => dictionary! { "S" => "Transparency", "CS" => "DeviceCMYK", "I" => false, "K" => true },
        "Annots" => vec![stamp_id.into()], "StructParents" => 21,
    });

    let mut second_a = Stream::new(
        Dictionary::new(),
        b"0 0 1 rg 18 22 80 70 re f\nq 0 0 3 3 re W n 1 0 0 1 400 400 cm\n".to_vec(),
    );
    second_a.compress().unwrap();
    let second_a_id = pdf.add_object(second_a);
    let mut second_b = Stream::new(Dictionary::new(), b"q\n".to_vec());
    second_b.compress().unwrap();
    let second_b_id = pdf.add_object(second_b);
    let second_id = pdf.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id,
        "MediaBox" => vec![(-20).into(), (-10).into(), 180.into(), 140.into()],
        "CropBox" => vec![0.into(), 5.into(), 150.into(), 120.into()],
        "Rotate" => 90, "UserUnit" => 2,
        "Contents" => vec![second_a_id.into(), second_b_id.into()],
        "Annots" => vec![stamp_id.into()], "StructParents" => 22,
        "Group" => dictionary! { "S" => "Transparency", "CS" => "DeviceRGB", "I" => true },
    });
    let third_content = pdf.add_object(Stream::new(
        Dictionary::new(),
        b"0 0.5 0 rg 40 50 70 80 re f\nBT /F1 10 Tf 50 150 Td (source three) Tj ET\n".to_vec(),
    ));
    let crop_id = pdf.add_object(Object::Array(vec![
        10.into(),
        20.into(),
        210.into(),
        300.into(),
    ]));
    let third_id = pdf.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 240.into(), 320.into()],
        "CropBox" => crop_id, "Rotate" => 270, "UserUnit" => 1,
        "Contents" => third_content, "StructParents" => 23,
    });
    pdf.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => vec![first_id.into(), second_id.into(), third_id.into()],
            "Count" => 3, "MediaBox" => vec![0.into(), 0.into(), 240.into(), 320.into()],
            "Resources" => shared_resources,
        }),
    );
    let catalog_id = pdf.add_object(dictionary! {
        "Type" => "Catalog", "Pages" => pages_id,
        "OCProperties" => dictionary! {
            "OCGs" => vec![ocg_id.into()],
            "D" => dictionary! { "OFF" => vec![ocg_id.into()], "Order" => vec![ocg_id.into()] },
        },
        "StructTreeRoot" => struct_id, "MarkInfo" => dictionary! { "Marked" => true },
    });
    pdf.trailer.set("Root", catalog_id);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    bytes
}

fn sdk_overlay_pdf() -> Vec<u8> {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="150" height="115">
      <defs>
        <radialGradient id="shade"><stop offset="0" stop-color="#e02030" stop-opacity=".2"/><stop offset="1" stop-color="#2040e0" stop-opacity=".9"/></radialGradient>
        <mask id="fade"><circle cx="75" cy="55" r="48" fill="url(#shade)"/></mask>
      </defs>
      <rect x="10" y="10" width="130" height="90" fill="#eeeeee"/>
      <g mask="url(#fade)" opacity=".8"><circle cx="75" cy="55" r="48" fill="#40b070"/></g>
      <text x="8" y="110" font-family="sans-serif" font-size="10">SDK vector overlay</text>
    </svg>"##;
    let page = RenderedPage::new(0, 150, 115, svg);
    let options = PdfOptions::new(Arc::new(crate::pdf::fontdb::Database::new()));
    crate::pdf::render_svg_pages_pdf(&[page], &options).unwrap()
}

#[test]
fn graft_form_retains_large_integer_overlay_origin() {
    let mut overlay = Document::load_mem(&sdk_overlay_pdf()).unwrap();
    let page_id = overlay.get_pages()[&1];
    overlay.get_dictionary_mut(page_id).unwrap().set(
        "MediaBox",
        vec![
            16_777_217_i64.into(),
            0.into(),
            16_777_317_i64.into(),
            100.into(),
        ],
    );
    let mut bytes = Vec::new();
    overlay.save_to(&mut bytes).unwrap();
    let result = assemble_imported_page(
        &source_pdf(),
        1,
        &bytes,
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 100.0, 100.0],
    )
    .unwrap();
    let doc = Document::load_mem(&result).unwrap();
    let page = doc.get_dictionary(doc.get_pages()[&1]).unwrap();
    let resources = as_dict(&doc, page.get(b"Resources").unwrap());
    let xobjects = as_dict(&doc, resources.get(b"XObject").unwrap());
    let form = doc
        .get_object(
            xobjects
                .get(b"SDOCXOverlay")
                .unwrap()
                .as_reference()
                .unwrap(),
        )
        .unwrap()
        .as_stream()
        .unwrap();
    assert_eq!(
        form.dict.get(b"BBox").unwrap().as_array().unwrap()[0],
        Object::Integer(16_777_217)
    );
    assert_eq!(
        form.dict.get(b"Matrix").unwrap().as_array().unwrap()[4],
        Object::Integer(-16_777_217)
    );
}

#[test]
fn form_numbers_survive_pdf_serialization_and_reload() {
    let cases = [
        (16_777_217.0, Object::Integer(16_777_217)),
        (-16_777_217.0, Object::Integer(-16_777_217)),
        (
            ((1_u64 << 53) + 2) as f64,
            Object::Integer((1_i64 << 53) + 2),
        ),
        (i64::MIN as f64, Object::Integer(i64::MIN)),
        (0.5, Object::Real(0.5)),
        (1.0 / 3.0, Object::Real(1.0 / 3.0)),
    ];
    let values = cases
        .iter()
        .map(|(value, _)| form_number(*value).unwrap())
        .collect::<Vec<_>>();
    let mut doc = Document::with_version("1.7");
    let root = doc.add_object(dictionary! { "Values" => values });
    doc.trailer.set("Root", root);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    let reloaded = Document::load_mem(&bytes).unwrap();
    let stored = reloaded
        .get_dictionary(root)
        .unwrap()
        .get(b"Values")
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(stored.len(), cases.len());
    for (actual, (value, expected)) in stored.iter().zip(cases) {
        assert_eq!(*actual, expected, "Form coordinate {value}");
    }

    for value in [
        -(i64::MIN as f64),
        (i64::MIN as f64) * 2.0,
        f64::from(f32::from_bits(1)) / 2.0,
        f64::MAX,
    ] {
        assert!(
            form_number(value).is_err(),
            "accepted Form coordinate {value}"
        );
    }
}

#[test]
fn page_box_rejects_inexact_integer_coordinates() {
    let doc = Document::with_version("1.7");
    for (coordinate, exact) in [
        (-(1_i64 << 53) - 1, false),
        (-(1_i64 << 53), true),
        (1_i64 << 53, true),
        ((1_i64 << 53) + 1, false),
        ((1_i64 << 53) + 2, true),
        (i64::MIN, true),
        (i64::MAX, false),
    ] {
        let value = Object::Array(vec![coordinate.into(), 0.into(), 1.into(), 1.into()]);
        assert_eq!(
            rect_value(&doc, &value).is_ok(),
            exact,
            "coordinate {coordinate}"
        );
    }
}

#[test]
fn native_singlex_physical_surface_height_uses_checked_integer_truncation() {
    assert_eq!(native_surface_height(600, 1527, 1812).unwrap(), 505);
    assert!(native_surface_height(0, 1527, 1812).is_err());
    assert!(native_surface_height(600, 1527, 0).is_err());
    assert!(native_surface_height(i32::MAX, i32::MAX, 1).is_err());
}

#[test]
fn continuation_surface_clips_full_crossing_path_at_physical_bottom() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1812" height="15372" viewBox="0 0 1812 15372">
      <path d="M 100 3007 L 100 3025" fill="none" stroke="#111111" stroke-width="2"/>
    </svg>"##;
    let overlay = RenderedPage::new(0, 1812, 15372, svg);
    let options = PdfOptions::new(Arc::new(crate::pdf::fontdb::Database::new()));
    let full_note_pdf = crate::pdf::render_svg_pages_pdf(&[overlay], &options).unwrap();
    let original = Document::load_mem(&full_note_pdf).unwrap();
    let original_page = original.get_dictionary(original.get_pages()[&1]).unwrap();
    let geometry = page_geometry(&original, original_page).unwrap();
    assert_eq!(geometry.page_to_display, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    assert_eq!(geometry.crop, [0.0, 0.0, 1359.0, 11529.0]);
    assert_eq!(page_rotation(&original, original_page).unwrap(), 0);
    assert_eq!(page_user_unit(&original, original_page).unwrap(), 1.0);
    let original_content = contents_bytes(&original, original_page).unwrap();

    let wrapped = constrain_overlay_page(
        &full_note_pdf,
        1,
        1485,
        1812,
        15372,
        [600, 505],
        SDK_OVERLAY_PDF_UNITS_PER_NOTE_UNIT_AT_96_DPI,
    )
    .unwrap();
    let constrained = Document::load_mem(&wrapped).unwrap();
    let page_id = constrained.get_pages()[&1];
    let page = constrained.get_dictionary(page_id).unwrap();
    let geometry = page_geometry(&constrained, page).unwrap();
    assert_eq!(geometry.page_to_display, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    assert_eq!(geometry.crop, [0.0, 0.0, 600.0, 505.0]);
    assert_eq!(page_rotation(&constrained, page).unwrap(), 0);
    assert_eq!(page_user_unit(&constrained, page).unwrap(), 1.0);
    let wrapped_content = contents_bytes(&constrained, page).unwrap();
    assert!(
        wrapped_content
            .windows(original_content.len())
            .any(|window| window == original_content)
    );

    let scale = 600.0 / 1812.0;
    let query_scaled_height = scale * 1527.0;
    assert!(query_scaled_height > 505.0);
    let path_start = 505.0 - scale * (3007.0 - 1485.0);
    let path_end = 505.0 - scale * (3025.0 - 1485.0);
    assert!(path_start > 0.0 && path_end < 0.0);
    assert!(wrapped_content.starts_with(b"q 0 0 600 505 re W n"));
}

#[test]
fn imported_overlay_mapping_composes_crop_rotation_and_user_unit() {
    let source = Document::load_mem(&source_pdf()).unwrap();
    let page = source.get_dictionary(source.get_pages()[&1]).unwrap();
    let geometry = page_geometry(&source, page).unwrap();
    let source_to_display = geometry.page_to_display;
    let crop = geometry.crop;
    assert_eq!(geometry.crop, [10.0, 12.0, 190.0, 148.0]);
    assert_eq!(page_rotation(&source, page).unwrap(), 90);
    assert_eq!(page_user_unit(&source, page).unwrap(), 2.0);
    assert_eq!(source_to_display, [0.0, -2.0, 2.0, 0.0, -24.0, 380.0]);

    // This checks generic CropBox/Rotate/UserUnit affine composition only. Native
    // SingleX `GetPageSize` was observed to ignore UserUnit, so production must reject
    // or separately gate UserUnit != 1 until native source-page placement is pinned.
    let source_surface = [272.0, 360.0];
    assert_eq!(geometry.display_size, source_surface);
    let note_size = [1812.0, 15372.0];
    let overlay_to_source = imported_overlay_placement(
        &geometry,
        note_size,
        1485.0,
        SDK_OVERLAY_PDF_UNITS_PER_NOTE_UNIT_AT_96_DPI,
    )
    .unwrap();

    let scale = source_surface[0] / note_size[0];
    let expected_overlay_to_display = [
        scale / SDK_OVERLAY_PDF_UNITS_PER_NOTE_UNIT_AT_96_DPI,
        0.0,
        0.0,
        scale / SDK_OVERLAY_PDF_UNITS_PER_NOTE_UNIT_AT_96_DPI,
        0.0,
        source_surface[1] - scale * (note_size[1] - 1485.0),
    ];
    for point in [[0.0, 0.0], [13.25, 41.5], [1359.0, 11529.0]] {
        let source_user = transform_point(overlay_to_source, point);
        let displayed = transform_point(source_to_display, source_user);
        let expected = transform_point(expected_overlay_to_display, point);
        assert!(
            displayed
                .iter()
                .zip(expected)
                .all(|(actual, expected)| (actual - expected).abs() < 1e-9)
        );
    }
    let crop_corners = [
        [crop[0], crop[1]],
        [crop[0], crop[3]],
        [crop[2], crop[1]],
        [crop[2], crop[3]],
    ]
    .map(|point| transform_point(source_to_display, point));
    assert_eq!(
        crop_corners,
        [[0.0, 360.0], [272.0, 360.0], [0.0, 0.0], [272.0, 0.0]]
    );
}

fn sdk_retained_text_overlay_pdf() -> Vec<u8> {
    let document = crate::parse_bytes(include_bytes!(
        "../../../tests/fixtures/native_body_table.sdocx"
    ))
    .unwrap();
    let layout = crate::layout_document(&document);
    let mut database = crate::fonts::fontdb::Database::new();
    database.load_font_data(include_bytes!("../../../assets/fonts/Roboto-Regular.ttf").to_vec());
    database.set_sans_serif_family("Roboto");
    let fonts = crate::fonts::FontBook::new(Arc::new(database));
    crate::pdf::render_layout_pages_pdf_detailed_with_fonts(
        &document,
        &layout,
        &[0],
        &Default::default(),
        &Default::default(),
        &fonts,
    )
    .unwrap()
    .bytes
}

fn structure_root(doc: &Document) -> &Dictionary {
    let catalog = doc
        .get_dictionary(doc.trailer.get(b"Root").unwrap().as_reference().unwrap())
        .unwrap();
    doc.get_dictionary(
        catalog
            .get(b"StructTreeRoot")
            .unwrap()
            .as_reference()
            .unwrap(),
    )
    .unwrap()
}

fn retained_text_structure_ids(doc: &Document) -> (ObjectId, ObjectId, ObjectId) {
    let root = structure_root(doc);
    let document_id = root.get(b"K").unwrap().as_array().unwrap()[0]
        .as_reference()
        .unwrap();
    let document = doc.get_dictionary(document_id).unwrap();
    let spans = document.get(b"K").unwrap().as_array().unwrap();
    assert_eq!(spans.len(), 6);
    let span_id = spans[0].as_reference().unwrap();
    let parent_tree = as_dict(doc, root.get(b"ParentTree").unwrap());
    let parent_array_id = parent_tree.get(b"Nums").unwrap().as_array().unwrap()[1]
        .as_reference()
        .unwrap();
    (document_id, span_id, parent_array_id)
}

fn nested_indirect_mcr_overlay(mut doc: Document) -> Vec<u8> {
    let page_id = doc.get_pages()[&1];
    let (_, span_id, parent_array_id) = retained_text_structure_ids(&doc);
    let mcr_id = doc.add_object(dictionary! {
        "Type" => "MCR", "Pg" => page_id, "MCID" => 0,
    });
    let child_id = doc.add_object(dictionary! {
        "Type" => "StructElem", "S" => "Span", "P" => span_id,
        "Pg" => page_id, "K" => mcr_id,
    });
    doc.get_dictionary_mut(span_id).unwrap().set("K", child_id);
    doc.get_object_mut(parent_array_id)
        .unwrap()
        .as_array_mut()
        .unwrap()[0] = child_id.into();
    let mut output = Vec::new();
    doc.save_to(&mut output).unwrap();
    output
}

fn out_of_order_mcid_overlay(mut doc: Document, mcids: [i64; 6]) -> Vec<u8> {
    let (document_id, span_id, parent_array_id) = retained_text_structure_ids(&doc);
    doc.get_dictionary_mut(document_id)
        .unwrap()
        .set("K", span_id);
    doc.get_dictionary_mut(span_id).unwrap().set(
        "K",
        mcids.into_iter().map(Object::Integer).collect::<Vec<_>>(),
    );
    doc.get_object_mut(parent_array_id)
        .unwrap()
        .as_array_mut()
        .unwrap()
        .fill(span_id.into());
    let mut output = Vec::new();
    doc.save_to(&mut output).unwrap();
    output
}

fn collect_marked_content<'a>(
    doc: &'a Document,
    object: &'a Object,
    output: &mut Vec<&'a Object>,
    depth: usize,
) {
    assert!(depth < 128);
    match object {
        Object::Reference(id) => {
            collect_marked_content(doc, doc.get_object(*id).unwrap(), output, depth + 1);
        }
        Object::Array(items) => {
            for item in items {
                collect_marked_content(doc, item, output, depth + 1);
            }
        }
        Object::Dictionary(dict)
            if dict
                .get(b"Type")
                .and_then(Object::as_name)
                .is_ok_and(|name| name == b"MCR") =>
        {
            output.push(object);
        }
        Object::Dictionary(dict) => {
            if let Ok(kids) = dict.get(b"K") {
                collect_marked_content(doc, kids, output, depth + 1);
            }
        }
        Object::Integer(_) => output.push(object),
        _ => {}
    }
}

fn marked_content(doc: &Document) -> Vec<&Object> {
    let mut items = Vec::new();
    collect_marked_content(doc, structure_root(doc).get(b"K").unwrap(), &mut items, 0);
    items
}

fn sdk_noop_overlay_pdf() -> Vec<u8> {
    let page = RenderedPage::new(
        0,
        150,
        115,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="150" height="115"/>"#,
    );
    let options = PdfOptions::new(Arc::new(crate::pdf::fontdb::Database::new()));
    crate::pdf::render_svg_pages_pdf(&[page], &options).unwrap()
}

fn color_stroke(color: crate::Color, y: f64) -> crate::PageObject {
    crate::Stroke {
        rendering: None,
        bbox: crate::BoundingBox::default(),
        points: vec![crate::Point { x: 70.0, y }, crate::Point { x: 170.0, y }],
        pressures: Vec::new(),
        timestamps: Vec::new(),
        tilts: Vec::new(),
        orientations: Vec::new(),
        color: Some(color),
        pen_width: 18.0,
    }
    .into()
}

fn page_colors(bytes: &[u8], page_number: u32) -> Vec<[f32; 3]> {
    let pdf = Document::load_mem(bytes).unwrap();
    let page_id = pdf.get_pages()[&page_number];
    let content = pdf.get_page_content(page_id).unwrap();
    Content::decode(&content)
        .unwrap()
        .operations
        .into_iter()
        .filter_map(|operation| {
            if operation.operator != "rg" && operation.operator != "RG" {
                return None;
            }
            let rgb = operation
                .operands
                .iter()
                .map(|value| {
                    value
                        .as_float()
                        .or_else(|_| value.as_i64().map(|number| number as f32))
                })
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            (rgb.len() == 3).then(|| [rgb[0], rgb[1], rgb[2]])
        })
        .collect()
}

fn page_actual_texts(bytes: &[u8], page_number: u32) -> Vec<Vec<u8>> {
    let pdf = Document::load_mem(bytes).unwrap();
    let page_id = pdf.get_pages()[&page_number];
    let content = pdf.get_page_content(page_id).unwrap();
    Content::decode(&content)
        .unwrap()
        .operations
        .into_iter()
        .filter_map(|operation| {
            if operation.operator != "BDC" {
                return None;
            }
            operation
                .operands
                .get(1)?
                .as_dict()
                .ok()?
                .get(b"ActualText")
                .ok()?
                .as_str()
                .ok()
                .map(<[u8]>::to_vec)
        })
        .collect()
}

fn color_index(colors: &[[f32; 3]], expected: [f32; 3]) -> Option<usize> {
    colors.iter().position(|actual| {
        actual
            .iter()
            .zip(expected)
            .all(|(actual, expected)| (actual - expected).abs() < 0.01)
    })
}

#[test]
fn sliced_singlex_scenes_retain_validated_body_image_and_selected_stroke_order() {
    let page = crate::Page {
        uuid: "continuous-body".to_owned(),
        width: 1_812,
        height: 7_000,
        content_bbox: crate::BoundingBox::default(),
        background_color: None,
        template: None,
        background: Default::default(),
        objects: vec![
            color_stroke(crate::Color { r: 0, g: 0, b: 255 }, 100.0),
            color_stroke(crate::Color { r: 0, g: 255, b: 0 }, 5_500.0),
            color_stroke(
                crate::Color {
                    r: 255,
                    g: 255,
                    b: 0,
                },
                6_000.0,
            ),
        ],
    };
    let body = crate::RichTextBox {
        text_area_type: None,
        bbox: crate::BoundingBox {
            x_min: 10.0,
            y_min: 20.0,
            x_max: 95.0,
            y_max: 90.0,
        },
        rotation_degrees: None,
        text: format!("{}\u{fffc}tail", "\n".repeat(112)),
        color: Some(crate::Color { r: 0, g: 0, b: 0 }),
        highlight_color: None,
        underline: false,
        font_size: Some(12.0),
        runs: Vec::new(),
        spans: Vec::new(),
        paragraphs: Vec::new(),
        object_spans: vec![crate::RichTextObjectSpan {
            object_type: crate::ObjectType::Image,
            object_data: Vec::new(),
            content: Some(crate::RichTextObjectContent::Image(Box::new(
                crate::PlacedImage {
                    bbox: crate::BoundingBox {
                        x_min: 40.0,
                        y_min: 5_450.0,
                        x_max: 180.0,
                        y_max: 5_550.0,
                    },
                    rotation_degrees: None,
                    media_id: Some(7),
                    media_index: Some(0),
                    crop_rect: None,
                    original_bbox: None,
                    border_media_id: None,
                    original_media_id: None,
                    nine_patch: None,
                    fill_effect_transparency: 0.0,
                },
            ))),
            text_index_utf16: 112,
            layout_option: crate::ObjectSpanLayoutOption::Block,
            layout_constraint: crate::ObjectSpanLayoutConstraint::Normal,
        }],
        text_sections: vec![crate::RichTextSection {
            start_utf16: 0,
            length_utf16: 36,
        }],
        margins: None,
        gravity: None,
    };
    let document = crate::Document {
        pages: vec![page],
        metadata: crate::DocumentMetadata {
            page_mode: Some(1),
            orientation: Some(0),
            page_dimensions: Some((1_812, 7_000)),
            default_page_dimensions: Some((1_080, 1_527)),
            flow_dimensions: Some((1_080, 7_000)),
            note_text: Some(body),
            media_assets: vec![crate::MediaAsset {
                name: "0.svg".to_owned(),
                archive_id: Some(0),
                mime_type: "image/svg+xml".to_owned(),
                data: br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#ff0000"/></svg>"##.to_vec(),
            }],
            ..crate::DocumentMetadata::default()
        },
    };
    let mut layout = crate::layout_document(&document);
    let layout_page = &mut layout.pages[0];
    let generated_inspection_index = layout_page.body_text_slice().unwrap().object_index;
    layout_page.page.objects.swap(generated_inspection_index, 1);
    layout_page.body_text.as_mut().unwrap().object_index = 1;
    assert!(layout_page.single_page_continuous_body(&document).is_some());
    let inspection = layout_page.body_text_slice().unwrap().object_index;
    assert_eq!(inspection, 1);
    let selected_objects = (0..layout_page.page.objects.len())
        .filter(|index| *index != inspection)
        .collect::<Vec<_>>();
    assert_eq!(selected_objects.len(), 3);

    let plan = SingleXPaperPlan {
        parsed_sources: std::collections::BTreeMap::new(),
        note_width: 1_812,
        note_height: 7_000,
        output_pages: [(0, 5_000, 505.0), (5_000, 2_000, 202.0)]
            .into_iter()
            .map(
                |(query_y, scene_height, physical_height)| SingleXOutputPage {
                    query_y,
                    scene_height,
                    physical_width: 600.0,
                    physical_height,
                    imported_source: None,
                    selected_objects: selected_objects.clone(),
                },
            )
            .collect(),
    };
    let fonts = crate::fonts::FontBook::default();
    let mut cache = crate::render::DocumentTextCache::default();
    let output = render_singlex_pdf_paper_plan(
        &document,
        &layout.pages[0],
        plan,
        &crate::RenderOptions::default(),
        &PdfOptions::from_font_book(&fonts),
        &fonts,
        &mut cache,
        &mut |_| {},
    )
    .unwrap();

    let first_page = page_colors(&output.bytes, 1);
    let second_page = page_colors(&output.bytes, 2);
    let blue = [0.0, 0.0, 1.0];
    let green = [0.0, 1.0, 0.0];
    let yellow = [1.0, 1.0, 0.0];
    let red = [1.0, 0.0, 0.0];
    assert!(
        color_index(&first_page, blue).is_some(),
        "first selected stroke missing"
    );
    assert!(
        color_index(&first_page, red).is_none(),
        "later-slice body image leaked upward"
    );
    assert!(color_index(&first_page, green).is_none());
    assert!(
        color_index(&second_page, red).is_some(),
        "resolved body image missing from second slice"
    );
    let green_index = color_index(&second_page, green).expect("second selected stroke missing");
    let yellow_index = color_index(&second_page, yellow).expect("third selected stroke missing");
    assert!(
        green_index < yellow_index,
        "selected strokes changed source order"
    );
    assert!(
        color_index(&second_page, blue).is_none(),
        "first-slice stroke leaked downward"
    );
    assert!(
        page_actual_texts(&output.bytes, 2)
            .iter()
            .any(|source| source == b"tail"),
        "full-source body text beyond the inspection slice was omitted"
    );
    assert_eq!(output.pages.len(), 2);
}

fn source_without_resources() -> Vec<u8> {
    let mut pdf = Document::with_version("1.7");
    let pages_id = pdf.new_object_id();
    let content_id = pdf.add_object(Stream::new(
        Dictionary::new(),
        b"0.2 0.4 0.8 rg 12 14 40 30 re f\n".to_vec(),
    ));
    let page_id = pdf.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 100.into(), 80.into()],
        "Contents" => content_id,
    });
    pdf.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => vec![page_id.into()], "Count" => 1,
        }),
    );
    let catalog_id = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    pdf.trailer.set("Root", catalog_id);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    bytes
}

fn source_with_catalog_destinations() -> Vec<u8> {
    let mut pdf = Document::load_mem(&source_pdf()).unwrap();
    let pages = pdf.get_pages();
    let first = pages[&1];
    let second = pages[&2];
    let first_leaf = pdf.add_object(dictionary! {
        "Names" => vec![
            Object::string_literal("first"),
            dictionary! {
                "D" => vec![first.into(), Object::Name(b"Fit".to_vec())],
            }
            .into(),
        ],
        "Limits" => vec![Object::string_literal("first"), Object::string_literal("first")],
    });
    let second_leaf = pdf.add_object(dictionary! {
        "Names" => vec![
            Object::string_literal("second"),
            dictionary! {
                "D" => vec![second.into(), Object::Name(b"Fit".to_vec())],
            }
            .into(),
        ],
        "Limits" => vec![Object::string_literal("second"), Object::string_literal("second")],
    });
    let dest_tree = pdf.add_object(dictionary! {
        "Kids" => vec![first_leaf.into(), second_leaf.into()],
        "Limits" => vec![Object::string_literal("first"), Object::string_literal("second")],
    });
    let open_action = pdf.add_object(dictionary! {
        "Type" => "Action", "S" => "GoTo",
        "D" => vec![second.into(), Object::Name(b"Fit".to_vec())],
    });
    let catalog = pdf.catalog_mut().unwrap();
    catalog.set("Names", dictionary! { "Dests" => dest_tree });
    catalog.set("OpenAction", open_action);
    catalog.set("PageMode", "UseOutlines");
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    bytes
}

fn imported_spec(source_page_index: i32, overlay_bytes: &[u8]) -> OutputPage<'_> {
    OutputPage::Imported {
        source_key: "paper",
        source_page_index,
        overlay_bytes,
        overlay_page_number: 1,
        display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        clip: [0.0, 0.0, 100.0, 80.0],
    }
}

fn assemble_imported_page(
    source_bytes: &[u8],
    source_page_index: i32,
    overlay_bytes: &[u8],
    display_to_source: [f64; 6],
    clip: [f64; 4],
) -> Result<Vec<u8>, String> {
    assemble_output_pages(
        &[SourcePdf {
            key: "paper",
            bytes: source_bytes,
        }],
        &[OutputPage::Imported {
            source_key: "paper",
            source_page_index,
            overlay_bytes,
            overlay_page_number: 1,
            display_to_source,
            clip,
        }],
    )
}

fn catalog_named_destination(doc: &Document, name: &[u8]) -> ObjectId {
    fn find(doc: &Document, node: &Object, name: &[u8]) -> Option<ObjectId> {
        let dict = obj_dict(doc, node).ok()?;
        if let Ok(items) = dict.get(b"Names") {
            let items = deref(doc, items).ok()?.as_array().ok()?;
            for pair in items.as_chunks::<2>().0 {
                if deref(doc, &pair[0]).ok()?.as_str().ok()? == name {
                    let value = deref(doc, &pair[1]).ok()?;
                    let destination = match value {
                        Object::Array(items) => items,
                        Object::Dictionary(dict) => {
                            deref(doc, dict.get(b"D").ok()?).ok()?.as_array().ok()?
                        }
                        _ => return None,
                    };
                    return destination.first()?.as_reference().ok();
                }
            }
        }
        if let Ok(kids) = dict.get(b"Kids") {
            for child in deref(doc, kids).ok()?.as_array().ok()? {
                if let Some(page) = find(doc, child, name) {
                    return Some(page);
                }
            }
        }
        None
    }
    let catalog = doc.catalog().unwrap();
    let names = catalog.get(b"Names").unwrap();
    let names = obj_dict(doc, names).unwrap();
    find(doc, names.get(b"Dests").unwrap(), name).expect("named destination")
}

fn archive_metadata(
    resources: &[(&str, Option<u32>, &[u8])],
    manifest: Option<&[(u32, &str)]>,
) -> DocumentMetadata {
    DocumentMetadata {
        archive_resources: resources
            .iter()
            .map(|(name, archive_id, data)| ArchiveResource {
                name: (*name).to_owned(),
                archive_id: *archive_id,
                content: ArchiveResourceContent::Opaque {
                    data: data.to_vec(),
                },
            })
            .collect(),
        media_manifest: manifest.map(|entries| MediaManifest {
            format_version: 5500,
            entries: entries
                .iter()
                .map(|(bind_id, file_name)| MediaManifestEntry {
                    bind_id: *bind_id,
                    file_name: (*file_name).to_owned(),
                    sha256: None,
                    reference_count: 1,
                    modified_time_raw: 0,
                    is_attached: false,
                    trailing_data: Vec::new(),
                })
                .collect(),
            trailing_data: Vec::new(),
        }),
        ..DocumentMetadata::default()
    }
}

fn pdf_paper_record(media_id: i32, page_index: i32) -> PdfPaperRecord {
    PdfPaperRecord {
        media_id,
        page_index,
        rectangle: PdfPaperRectangle::Integer([0, 0, 1, 1]),
    }
}

#[test]
fn paper_records_resolve_manifest_identity_and_cache_sources_in_record_order() {
    let bytes = source_pdf();
    let metadata = archive_metadata(
        &[("media/7@paper.pdf", Some(7), &bytes)],
        Some(&[(42, "7@paper.pdf")]),
    );
    let prepared = prepare_pdf_paper_records(
        &metadata,
        &[
            pdf_paper_record(42, 2),
            pdf_paper_record(42, 0),
            pdf_paper_record(42, 2),
        ],
    )
    .unwrap();
    assert_eq!(prepared.sources.len(), 1);
    assert!(prepared.sources.contains_key("media/7@paper.pdf"));
    assert_eq!(
        prepared
            .records
            .iter()
            .map(|record| (record.source_page_index, record.inferred))
            .collect::<Vec<_>>(),
        [(2, false), (0, false), (2, false)]
    );
    let overlay = sdk_noop_overlay_pdf();
    let first = &prepared.records[0];
    let output = assemble_prepared_output_pages(
        &prepared.sources,
        &[OutputPage::Imported {
            source_key: &first.source_key,
            source_page_index: first.source_page_index,
            overlay_bytes: &overlay,
            overlay_page_number: 1,
            display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            clip: [0.0, 0.0, 100.0, 80.0],
        }],
    )
    .unwrap();
    assert_eq!(Document::load_mem(&output).unwrap().get_pages().len(), 1);

    // Without a media manifest, the legacy numeric filename binding remains
    // usable and is explicitly marked as inferred.
    let legacy = archive_metadata(&[("media/7@paper.pdf", Some(7), &bytes)], None);
    let prepared = prepare_pdf_paper_records(&legacy, &[pdf_paper_record(7, 1)]).unwrap();
    assert_eq!(prepared.records[0].source_key, "media/7@paper.pdf");
    assert!(prepared.records[0].inferred);
}

#[test]
fn paper_record_binding_errors_keep_manifest_and_legacy_ambiguity_distinct() {
    let bytes = source_pdf();
    let duplicate_id = archive_metadata(
        &[("media/a.pdf", None, &bytes), ("media/b.pdf", None, &bytes)],
        Some(&[(42, "a.pdf"), (42, "b.pdf")]),
    );
    assert!(matches!(
        prepare_pdf_paper_records(&duplicate_id, &[pdf_paper_record(42, 0)]),
        Err(PdfPaperAdmissionError::Binding {
            record_index: 0,
            media_id: 42,
            source: ArchiveResourceError::AmbiguousBinding { id: 42 },
        })
    ));

    let missing = archive_metadata(&[], Some(&[(43, "missing.pdf")]));
    assert!(matches!(
        prepare_pdf_paper_records(&missing, &[pdf_paper_record(43, 0)]),
        Err(PdfPaperAdmissionError::Binding {
            source: ArchiveResourceError::MissingEntry { id: 43, .. },
            ..
        })
    ));

    let unbound = archive_metadata(
        &[("media/7@paper.pdf", Some(7), &bytes)],
        Some(&[(42, "7@paper.pdf")]),
    );
    assert!(matches!(
        prepare_pdf_paper_records(&unbound, &[pdf_paper_record(99, 0)]),
        Err(PdfPaperAdmissionError::Binding {
            source: ArchiveResourceError::UnboundId { id: 99 },
            ..
        })
    ));

    let duplicate_path = archive_metadata(
        &[
            ("media/7@paper.pdf", Some(7), &bytes),
            ("media/7@paper.pdf", Some(7), &bytes),
        ],
        None,
    );
    assert!(matches!(
        prepare_pdf_paper_records(&duplicate_path, &[pdf_paper_record(7, 0)]),
        Err(PdfPaperAdmissionError::Binding {
            source: ArchiveResourceError::AmbiguousEntry { .. },
            ..
        })
    ));

    let legacy_duplicate = archive_metadata(
        &[
            ("media/5@a.pdf", Some(5), &bytes),
            ("media/5@b.pdf", Some(5), &bytes),
        ],
        None,
    );
    assert!(matches!(
        prepare_pdf_paper_records(&legacy_duplicate, &[pdf_paper_record(5, 0)]),
        Err(PdfPaperAdmissionError::Binding {
            source: ArchiveResourceError::AmbiguousBinding { id: 5 },
            ..
        })
    ));
}

#[test]
fn paper_record_admission_rejects_external_negative_malformed_and_out_of_range_sources() {
    let bytes = source_pdf();
    let metadata = archive_metadata(
        &[("media/7@paper.pdf", Some(7), &bytes)],
        Some(&[(42, "7@paper.pdf")]),
    );
    assert!(matches!(
        prepare_pdf_paper_records(&metadata, &[pdf_paper_record(-1000, 0)]),
        Err(PdfPaperAdmissionError::ExternalPdfUnavailable { record_index: 0 })
    ));
    assert!(matches!(
        prepare_pdf_paper_records(&metadata, &[pdf_paper_record(-1, 0)]),
        Err(PdfPaperAdmissionError::NegativeBinding {
            record_index: 0,
            media_id: -1,
        })
    ));
    assert!(matches!(
        prepare_pdf_paper_records(&metadata, &[pdf_paper_record(42, -1)]),
        Err(PdfPaperAdmissionError::NegativePageIndex {
            record_index: 0,
            page_index: -1,
        })
    ));
    assert!(matches!(
        prepare_pdf_paper_records(&metadata, &[pdf_paper_record(42, 3)]),
        Err(PdfPaperAdmissionError::PageIndexOutOfRange {
            record_index: 0,
            page_index: 3,
            page_count: 3,
            ..
        })
    ));

    let malformed = archive_metadata(
        &[("media/7@paper.pdf", Some(7), b"not a PDF")],
        Some(&[(42, "7@paper.pdf")]),
    );
    assert!(matches!(
        prepare_pdf_paper_records(&malformed, &[pdf_paper_record(42, 0)]),
        Err(PdfPaperAdmissionError::InvalidPdf {
            record_index: 0,
            ..
        } | PdfPaperAdmissionError::EmptyPdf {
            record_index: 0,
            ..
        })
    ));
}

fn source_with_indirect_popup() -> Vec<u8> {
    let mut doc = Document::load_mem(&source_pdf()).unwrap();
    let page_id = doc.get_pages()[&2];
    let page = doc.get_dictionary(page_id).unwrap().clone();
    let annots = page.get(b"Annots").unwrap().as_array().unwrap().clone();
    let stamp_id = annots[0].as_reference().unwrap();
    let popup_id = doc.add_object(dictionary! {
        "Subtype" => "Popup", "Rect" => vec![24.into(), 4.into(), 44.into(), 24.into()],
        "Parent" => stamp_id,
    });
    let stamp = doc.get_object_mut(stamp_id).unwrap().as_dict_mut().unwrap();
    stamp.remove(b"Type");
    stamp.set("Popup", popup_id);
    let annots_id = doc.add_object(Object::Array(annots));
    doc.get_object_mut(page_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Annots", annots_id);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    bytes
}

fn as_dict(doc: &Document, object: &Object) -> Dictionary {
    match object {
        Object::Reference(id) => doc.get_object(*id).unwrap().as_dict().unwrap().clone(),
        Object::Dictionary(dict) => dict.clone(),
        _ => panic!("expected dictionary/reference, got {object:?}"),
    }
}

#[test]
fn malformed_parent_cycle_and_unmatched_page_restore_are_rejected() {
    let overlay = sdk_overlay_pdf();
    let mut cyclic = Document::load_mem(&source_pdf()).unwrap();
    let page_id = cyclic.get_pages()[&2];
    let parent_id = cyclic
        .get_dictionary(page_id)
        .unwrap()
        .get(b"Parent")
        .unwrap()
        .as_reference()
        .unwrap();
    cyclic
        .get_object_mut(page_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .remove(b"MediaBox");
    cyclic
        .get_object_mut(page_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .remove(b"CropBox");
    cyclic
        .get_object_mut(parent_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Parent", parent_id);
    let mut cyclic_bytes = Vec::new();
    cyclic.save_to(&mut cyclic_bytes).unwrap();
    assert!(
        assemble_imported_page(
            &cyclic_bytes,
            1,
            &overlay,
            [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 1.0]
        )
        .unwrap_err()
        .contains("cycle in page Parent chain")
    );

    let mut unbalanced = Document::load_mem(&source_pdf()).unwrap();
    let page_id = unbalanced.get_pages()[&2];
    let content_id = unbalanced.add_object(Stream::new(Dictionary::new(), b"Q\n".to_vec()));
    unbalanced
        .get_object_mut(page_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Contents", content_id);
    let mut unbalanced_bytes = Vec::new();
    unbalanced.save_to(&mut unbalanced_bytes).unwrap();
    assert!(
        assemble_imported_page(
            &unbalanced_bytes,
            1,
            &overlay,
            [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 1.0]
        )
        .unwrap_err()
        .contains("unmatched Q")
    );
}

#[test]
fn assembler_preserves_cross_page_annotation_edges_and_duplicate_ownership() {
    let mut doc = Document::load_mem(&source_pdf()).unwrap();
    let pages = doc.get_pages();
    let original = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Text", "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
    });
    let reply = doc.add_object(dictionary! {
        "Subtype" => "Text", "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
        "IRT" => original,
    });
    doc.get_dictionary_mut(original).unwrap().set("IRT", reply);
    let parent = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Text", "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
        "P" => pages[&1],
    });
    let popup = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Popup", "Rect" => vec![0.into(), 0.into(), 20.into(), 20.into()],
        "P" => pages[&3], "Parent" => parent,
    });
    doc.get_dictionary_mut(parent).unwrap().set("Popup", popup);
    doc.get_dictionary_mut(pages[&1])
        .unwrap()
        .set("Annots", vec![original.into(), parent.into()]);
    let replies = doc.add_object(vec![Object::Reference(reply)]);
    doc.get_dictionary_mut(pages[&2])
        .unwrap()
        .set("Annots", replies);
    doc.get_dictionary_mut(pages[&3])
        .unwrap()
        .set("Annots", vec![popup.into()]);

    let mut source = Vec::new();
    doc.save_to(&mut source).unwrap();
    let overlay = sdk_noop_overlay_pdf();
    let sources = [SourcePdf {
        key: "paper",
        bytes: &source,
    }];
    let specs = [1, 2, 0, 1, 2].map(|index| imported_spec(index, &overlay));
    let output = Document::load_mem(&assemble_output_pages(&sources, &specs).unwrap()).unwrap();
    let pages = output.get_pages();
    let annotation = |page: u32, index: usize| {
        let page = output.get_dictionary(pages[&page]).unwrap();
        deref(&output, page.get(b"Annots").unwrap())
            .unwrap()
            .as_array()
            .unwrap()[index]
            .as_reference()
            .unwrap()
    };
    let reference = |id, key: &[u8]| {
        output
            .get_dictionary(id)
            .unwrap()
            .get(key)
            .unwrap()
            .as_reference()
            .unwrap()
    };
    let original = annotation(3, 0);
    let parent = annotation(3, 1);
    for (edge, peer, canonical_page, duplicate_page) in [
        (b"IRT".as_slice(), original, 1, 4),
        (b"Parent", parent, 2, 5),
    ] {
        let canonical = annotation(canonical_page, 0);
        let duplicate = annotation(duplicate_page, 0);
        assert_ne!(canonical, duplicate);
        for (id, page) in [(canonical, canonical_page), (duplicate, duplicate_page)] {
            assert_eq!(reference(id, edge), peer);
            assert_eq!(reference(id, b"P"), pages[&page]);
        }
    }
    assert_eq!(reference(original, b"IRT"), annotation(1, 0));
    assert_eq!(reference(parent, b"Popup"), annotation(2, 0));
    for id in [original, parent] {
        assert_eq!(reference(id, b"P"), pages[&3]);
    }

    // Select each edge's source page alone so the two failures cannot mask each other.
    for (spec, edge) in specs[..2].iter().zip(["IRT", "Popup Parent"]) {
        let error = assemble_output_pages(&sources, std::slice::from_ref(spec)).unwrap_err();
        assert!(
            error.contains("annotation references an unselected page"),
            "{edge}: {error}"
        );
    }
}

fn assemble_annotated_page(doc: &mut Document, copies: usize) -> Result<Document, String> {
    let mut source = Vec::new();
    doc.save_to(&mut source).unwrap();
    let overlay = sdk_noop_overlay_pdf();
    let pages = (0..copies)
        .map(|_| OutputPage::Imported {
            source_key: "paper-a",
            source_page_index: 0,
            overlay_bytes: &overlay,
            overlay_page_number: 1,
            display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            clip: [0.0, 0.0, 100.0, 100.0],
        })
        .collect::<Vec<_>>();
    let bytes = assemble_output_pages(
        &[SourcePdf {
            key: "paper-a",
            bytes: &source,
        }],
        &pages,
    )?;
    Ok(Document::load_mem(&bytes).unwrap())
}

#[test]
fn assembler_preserves_annotation_aliases_cycles_and_shared_objects() {
    let mut doc = Document::load_mem(&source_pdf()).unwrap();
    let pages = doc.get_pages();
    let annotation = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Text", "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()] });
    let alias = doc.add_object(Object::Reference(annotation));
    doc.get_dictionary_mut(pages[&1])
        .unwrap()
        .set("Annots", vec![alias.into()]);
    let intermediary = doc.new_object_id();
    doc.objects.insert(
        intermediary,
        Object::Dictionary(dictionary! { "Self" => intermediary, "Annotation" => annotation }),
    );
    let shared = doc.add_object(dictionary! { "Value" => 42 });
    let catalog = doc.catalog_mut().unwrap();
    catalog.set("Metadata", intermediary);
    catalog.set("ViewerPreferences", intermediary);
    catalog.set("OutputIntents", shared);
    catalog.set("MarkInfo", shared);
    let output = assemble_annotated_page(&mut doc, 2).unwrap();
    let catalog = output.catalog().unwrap();
    let intermediate = catalog.get(b"Metadata").unwrap().as_reference().unwrap();
    assert_eq!(
        intermediate,
        catalog
            .get(b"ViewerPreferences")
            .unwrap()
            .as_reference()
            .unwrap()
    );
    let container = output.get_dictionary(intermediate).unwrap();
    assert_eq!(
        container.get(b"Self").unwrap().as_reference().unwrap(),
        intermediate
    );
    assert_eq!(
        catalog.get(b"OutputIntents").unwrap(),
        catalog.get(b"MarkInfo").unwrap()
    );
    let pages = output.get_pages();
    let annotation_id = |page| {
        let page = output.get_dictionary(pages[&page]).unwrap();
        let alias = page.get(b"Annots").unwrap().as_array().unwrap()[0]
            .as_reference()
            .unwrap();
        output.objects.get(&alias).unwrap().as_reference().unwrap()
    };
    assert_eq!(
        container
            .get(b"Annotation")
            .unwrap()
            .as_reference()
            .unwrap(),
        annotation_id(1)
    );
    assert_ne!(annotation_id(1), annotation_id(2));
}

#[test]
fn assembler_handles_annotation_array_aliases_and_reference_cycles() {
    let mut doc = Document::load_mem(&source_pdf()).unwrap();
    let pages = doc.get_pages();
    let source_page = pages[&1];
    let annotation = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Text", "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()] });
    let cycle_a = doc.new_object_id();
    let cycle_b = doc.new_object_id();
    doc.objects.insert(cycle_a, Object::Reference(cycle_b));
    doc.objects.insert(cycle_b, Object::Reference(cycle_a));
    let array = doc.add_object(vec![Object::Reference(annotation)]);
    let alias = doc.add_object(Object::Reference(array));
    doc.get_dictionary_mut(pages[&1])
        .unwrap()
        .set("Annots", alias);
    let output = assemble_annotated_page(&mut doc, 2).unwrap();
    let pages = output.get_pages();
    let array = |page| {
        let page = output.get_dictionary(pages[&page]).unwrap();
        let alias = page.get(b"Annots").unwrap().as_reference().unwrap();
        let array_id = output.objects[&alias].as_reference().unwrap();
        output.objects[&array_id].as_array().unwrap()
    };
    let first = array(1);
    let second = array(2);
    assert_ne!(first[0], second[0]);
    doc.get_dictionary_mut(source_page)
        .unwrap()
        .set("Annots", cycle_a);
    let error = assemble_annotated_page(&mut doc, 2).unwrap_err();
    assert!(error.contains("reference cycle"), "{error}");
}

#[test]
fn preservation_checks_annotation_ownership_and_stops_at_page_boundaries() {
    let mut source = ParsedPdf::new(Document::load_mem(&source_pdf()).unwrap());
    let first = source.pages[&1];
    let second = source.pages[&2];
    let selected = [first].into();
    let doc = &mut source.doc;
    let shared_stamp = doc
        .get_dictionary(first)
        .unwrap()
        .get(b"Annots")
        .unwrap()
        .as_array()
        .unwrap()[0]
        .as_reference()
        .unwrap();
    let metadata = doc.add_object(Stream::new(
        dictionary! { "Type" => "Metadata", "Subtype" => "XML", "LinkedAnnotation" => shared_stamp },
        Vec::new(),
    ));
    doc.catalog_mut().unwrap().set("Metadata", metadata);
    doc.get_dictionary_mut(shared_stamp)
        .unwrap()
        .set("Metadata", metadata);
    assert!(can_preserve_source(&source, &selected).unwrap());

    source
        .doc
        .get_dictionary_mut(first)
        .unwrap()
        .remove(b"Annots");
    assert!(!can_preserve_source(&source, &selected).unwrap());
    assert!(can_preserve_source(&source, &[first, second].into()).unwrap());
}

#[test]
fn assembler_rejects_catalog_annotation_from_unselected_page_without_owner_field() {
    let mut doc = Document::load_mem(&source_pdf()).unwrap();
    let pages = doc.get_pages();
    doc.get_dictionary_mut(pages[&1]).unwrap().remove(b"Annots");
    let annotation = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Text", "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()] });
    doc.get_dictionary_mut(pages[&2])
        .unwrap()
        .set("Annots", vec![annotation.into()]);
    doc.catalog_mut().unwrap().set("Metadata", annotation);
    let error = assemble_annotated_page(&mut doc, 1).unwrap_err();
    assert!(
        error.contains("annotation references an unselected page"),
        "{error}"
    );
}

#[test]
fn assembler_preserves_duplicate_page_graphs_and_scopes_sdk_vector_resources() {
    let source = source_with_indirect_popup();
    let overlay = sdk_overlay_pdf();
    let overlay_pdf = Document::load_mem(&overlay).unwrap();
    let overlay_page = overlay_pdf
        .get_dictionary(overlay_pdf.get_pages()[&1])
        .unwrap();
    let overlay_resources = as_dict(
        &overlay_pdf,
        inherited(&overlay_pdf, overlay_page, b"Resources").unwrap(),
    );
    let expected_resources = reachable_resource_kinds(&overlay_pdf, &overlay_resources);
    assert!(expected_resources.1 > 0, "SDK fixture needs vector shading");
    assert!(
        expected_resources.2 > 0,
        "SDK fixture needs opacity or mask resources"
    );
    assert_eq!(
        expected_resources.3, 0,
        "SDK fixture must remain vector-only"
    );
    let output = assemble_output_pages(
        &[SourcePdf {
            key: "paper-a",
            bytes: &source,
        }],
        &[1, 1].map(|source_page_index| OutputPage::Imported {
            source_key: "paper-a",
            source_page_index,
            overlay_bytes: &overlay,
            overlay_page_number: 1,
            display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            clip: [0.0, 5.0, 150.0, 120.0],
        }),
    )
    .unwrap();
    let before = Document::load_mem(&source).unwrap();
    let before_page_id = before.get_pages()[&2];
    let before_page = before.get_dictionary(before_page_id).unwrap();
    let before_content = contents_bytes(&before, before_page).unwrap();
    let before_streams = content_items(&before, before_page.get(b"Contents").unwrap())
        .unwrap()
        .into_iter()
        .map(|item| {
            before
                .get_object(item.as_reference().unwrap())
                .unwrap()
                .as_stream()
                .unwrap()
                .content
                .clone()
        })
        .collect::<Vec<_>>();
    let output = Document::load_mem(&output).unwrap();
    assert_modern_pdf_serialization(&output);
    let pages = output.get_pages();
    assert_eq!(
        pages.len(),
        2,
        "unselected source pages must not remain in the output tree"
    );
    let catalog = output.catalog().unwrap();
    assert!(catalog.has(b"StructTreeRoot"));
    let page_root = catalog.get(b"Pages").unwrap().as_reference().unwrap();
    let expected_ids = pages.values().copied().collect::<Vec<_>>();
    for (idx, page_id) in expected_ids.iter().copied().enumerate() {
        let page = output.get_dictionary(page_id).unwrap();
        assert_eq!(
            page.get(b"Parent").unwrap().as_reference().unwrap(),
            page_root
        );
        assert_eq!(page.get(b"Rotate").unwrap().as_i64().unwrap(), 90);
        assert_eq!(page.get(b"UserUnit").unwrap().as_i64().unwrap(), 2);
        assert_eq!(page.get(b"StructParents").unwrap().as_i64().unwrap(), 22);
        for key in [b"CropBox".as_slice(), b"MediaBox"] {
            assert_eq!(
                page.get(key).unwrap(),
                before_page.get(key).unwrap(),
                "page box changed"
            );
        }
        let contents = page.get(b"Contents").unwrap().as_array().unwrap();
        assert_eq!(contents.len(), before_streams.len() + 3);
        for (idx, expected) in before_streams.iter().enumerate() {
            let stream = output
                .get_object(contents[idx + 1].as_reference().unwrap())
                .unwrap()
                .as_stream()
                .unwrap();
            assert_eq!(
                &stream.content, expected,
                "source content bytes must be retained"
            );
        }
        let content = contents_bytes(&output, page).unwrap();
        assert!(
            content
                .windows(before_content.len())
                .any(|bytes| bytes == before_content)
        );
        let commands = Content::decode(&content).unwrap();
        assert!(commands.operations.iter().any(|operation| {
            operation.operator == "Do"
                && operation
                    .operands
                    .first()
                    .and_then(|object| object.as_name().ok())
                    == Some(b"SDOCXOverlay")
        }));
        let annots = deref(&output, page.get(b"Annots").unwrap())
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(annots.len(), 1);
        let annot = as_dict(&output, &annots[0]);
        assert_eq!(annot.get(b"Subtype").unwrap().as_name().unwrap(), b"Stamp");
        assert_eq!(annot.get(b"P").unwrap().as_reference().unwrap(), page_id);
        let popup_id = annot.get(b"Popup").unwrap().as_reference().unwrap();
        let popup = output.get_dictionary(popup_id).unwrap();
        assert_eq!(
            popup.get(b"Parent").unwrap().as_reference().unwrap(),
            annots[0].as_reference().unwrap()
        );
        let ap = as_dict(&output, annot.get(b"AP").unwrap());
        assert!(ap.has(b"N"));
        if idx == 0 {
            let group = as_dict(&output, page.get(b"Group").unwrap());
            assert_eq!(group.get(b"CS").unwrap().as_name().unwrap(), b"DeviceRGB");
        }
    }
    let annots0 = deref(
        &output,
        output
            .get_dictionary(expected_ids[0])
            .unwrap()
            .get(b"Annots")
            .unwrap(),
    )
    .unwrap()
    .as_array()
    .unwrap();
    let annots1 = deref(
        &output,
        output
            .get_dictionary(expected_ids[1])
            .unwrap()
            .get(b"Annots")
            .unwrap(),
    )
    .unwrap()
    .as_array()
    .unwrap();
    assert_ne!(
        annots0[0].as_reference().unwrap(),
        annots1[0].as_reference().unwrap(),
        "duplicate output pages need distinct page-bound annotation graphs"
    );

    // Source catalog OCG identity and the page resource's Properties entry
    // must resolve to the same cloned OCG, not two visually divergent copies.
    let catalog_oc = as_dict(&output, catalog.get(b"OCProperties").unwrap());
    let ocg = catalog_oc.get(b"OCGs").unwrap().as_array().unwrap()[0]
        .as_reference()
        .unwrap();
    let default_layer_config = as_dict(&output, catalog_oc.get(b"D").unwrap());
    assert_eq!(
        default_layer_config
            .get(b"OFF")
            .unwrap()
            .as_array()
            .unwrap(),
        &[Object::Reference(ocg)]
    );

    let page = output.get_dictionary(expected_ids[0]).unwrap();
    let resources = as_dict(&output, page.get(b"Resources").unwrap());
    let fonts = as_dict(&output, resources.get(b"Font").unwrap());
    assert!(
        fonts.has(b"F1"),
        "inherited source font resource must remain reachable"
    );
    let properties = as_dict(&output, resources.get(b"Properties").unwrap());
    assert_eq!(
        properties.get(b"Layer").unwrap().as_reference().unwrap(),
        ocg
    );

    let xobjects = as_dict(&output, resources.get(b"XObject").unwrap());
    let form = deref(&output, xobjects.get(b"SDOCXOverlay").unwrap())
        .unwrap()
        .as_stream()
        .unwrap();
    assert_eq!(
        form.dict.get(b"Subtype").unwrap().as_name().unwrap(),
        b"Form"
    );
    let form_resources = as_dict(&output, form.dict.get(b"Resources").unwrap());
    assert_eq!(
        reachable_resource_kinds(&output, &form_resources),
        expected_resources,
        "grafting must retain every resource reachable from the actual SDK overlay Form"
    );
}

#[test]
fn assembler_remaps_single_source_catalog_destinations_for_reordered_duplicates() {
    let source = source_with_catalog_destinations();
    let overlay = sdk_noop_overlay_pdf();
    let sources = [SourcePdf {
        key: "paper",
        bytes: &source,
    }];
    let pages = [1, 0, 1].map(|index| imported_spec(index, &overlay));
    let bytes = assemble_output_pages(&sources, &pages).unwrap();
    let output = Document::load_mem(&bytes).unwrap();
    let output_pages = output.get_pages();
    let output_page_ids = output_pages.values().copied().collect::<Vec<_>>();
    let catalog = output.catalog().unwrap();

    let action = obj_dict(&output, catalog.get(b"OpenAction").unwrap()).unwrap();
    assert_eq!(action.get(b"S").unwrap().as_name().unwrap(), b"GoTo");
    let open_destination = deref(&output, action.get(b"D").unwrap())
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(
        open_destination[0].as_reference().unwrap(),
        output_page_ids[0],
        "OpenAction targets the first output occurrence of its source page"
    );
    assert_eq!(
        catalog.get(b"PageMode").unwrap().as_name().unwrap(),
        b"UseOutlines"
    );
    assert_eq!(
        catalog_named_destination(&output, b"first"),
        output_page_ids[1]
    );
    assert_eq!(
        catalog_named_destination(&output, b"second"),
        output_page_ids[0],
        "named destinations also target the first output occurrence"
    );

    let error = assemble_output_pages(&sources, &[imported_spec(0, &overlay)]).unwrap_err();
    assert!(error.contains("unselected page"), "{error}");
}

#[test]
fn source_catalog_retains_inline_producer_but_rejects_other_info_entries() {
    let mut source = Document::load_mem(&source_without_resources()).unwrap();
    let mut info = dictionary! { "Producer" => Object::string_literal("MuPDF") };
    source.catalog_mut().unwrap().set("Info", info.clone());
    let mut bytes = Vec::new();
    source.save_to(&mut bytes).unwrap();
    let paper = SourcePdf {
        key: "paper",
        bytes: &bytes,
    };
    let overlay = sdk_noop_overlay_pdf();
    let out = assemble_output_pages(&[paper], &[imported_spec(0, &overlay)]).unwrap();
    let out = Document::load_mem(&out).unwrap();
    assert_eq!(
        out.catalog()
            .unwrap()
            .get(b"Info")
            .unwrap()
            .as_dict()
            .unwrap(),
        &info
    );

    let page = source.get_pages()[&1];
    info.set("Other", page);
    source.catalog_mut().unwrap().set("Info", info);
    assert!(supported_source_catalog(&source).is_err());
    source
        .catalog_mut()
        .unwrap()
        .set("Info", dictionary! { "Producer" => page });
    assert!(supported_source_catalog(&source).is_err());
}

#[test]
fn catalog_admission_rejects_unsupported_name_and_open_action_contexts() {
    let source = Document::load_mem(&source_with_catalog_destinations()).unwrap();
    let mut unsupported_names = source.clone();
    unsupported_names.catalog_mut().unwrap().set(
        "Names",
        dictionary! { "Dests" => Dictionary::new(), "JavaScript" => Dictionary::new() },
    );
    assert!(
        supported_source_catalog(&unsupported_names)
            .unwrap_err()
            .contains("unsupported name-tree context")
    );

    let with_open_action = |action: Dictionary| {
        let mut doc = source.clone();
        let id = doc.add_object(action);
        doc.catalog_mut().unwrap().set("OpenAction", id);
        doc
    };
    let external = with_open_action(dictionary! {
        "S" => "URI", "URI" => Object::string_literal("https://example.invalid/"),
    });
    assert!(
        supported_source_catalog(&external)
            .unwrap_err()
            .contains("unsupported action entries")
    );

    let named = with_open_action(dictionary! {
        "S" => "GoTo", "D" => Object::string_literal("first"),
    });
    supported_source_catalog(&named)
        .expect("named GoTo destinations are retained as name/string references");
}

#[test]
fn assembler_combines_multiple_sources_and_overlay_only_tail_in_requested_order() {
    let source_a = source_without_resources();
    let mut source_b_doc = Document::load_mem(&source_without_resources()).unwrap();
    let source_b_page = source_b_doc.get_pages()[&1];
    let source_b_content = source_b_doc
        .get_dictionary(source_b_page)
        .unwrap()
        .get(b"Contents")
        .unwrap()
        .as_reference()
        .unwrap();
    source_b_doc
        .get_object_mut(source_b_content)
        .unwrap()
        .as_stream_mut()
        .unwrap()
        .set_plain_content(b"1 0 0 rg 12 14 40 30 re f\n".to_vec());
    let mut source_b = Vec::new();
    source_b_doc.save_to(&mut source_b).unwrap();
    let overlay = sdk_noop_overlay_pdf();
    let output = assemble_output_pages(
        &[
            SourcePdf {
                key: "a",
                bytes: &source_a,
            },
            SourcePdf {
                key: "b",
                bytes: &source_b,
            },
        ],
        &[
            OutputPage::Imported {
                source_key: "b",
                source_page_index: 0,
                overlay_bytes: &overlay,
                overlay_page_number: 1,
                display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                clip: [0.0, 0.0, 100.0, 80.0],
            },
            OutputPage::Imported {
                source_key: "a",
                source_page_index: 0,
                overlay_bytes: &overlay,
                overlay_page_number: 1,
                display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                clip: [0.0, 0.0, 100.0, 80.0],
            },
            OutputPage::OverlayOnly {
                overlay_bytes: &overlay,
                overlay_page_number: 1,
            },
        ],
    )
    .unwrap();
    let output = Document::load_mem(&output).unwrap();
    let pages = output.get_pages();
    assert_eq!(pages.len(), 3);
    let page_ids = pages.values().copied().collect::<Vec<_>>();
    let imported0 = contents_bytes(&output, output.get_dictionary(page_ids[0]).unwrap()).unwrap();
    let imported1 = contents_bytes(&output, output.get_dictionary(page_ids[1]).unwrap()).unwrap();
    assert!(
        imported0
            .windows(b"1 0 0 rg".len())
            .any(|window| window == b"1 0 0 rg")
    );
    assert!(
        imported1
            .windows(b"0.2 0.4".len())
            .any(|window| window == b"0.2 0.4")
    );
    let tail_page = output.get_dictionary(page_ids[2]).unwrap();
    assert!(tail_page.get(b"Parent").is_ok());
    assert!(tail_page.get(b"Contents").is_ok());
    assert!(tail_page.get(b"Resources").is_ok());
}

#[test]
fn assembler_refuses_to_drop_unmergeable_catalog_context() {
    let source_with_ocg = source_pdf();
    let source_without_context = source_without_resources();
    let overlay = sdk_noop_overlay_pdf();
    let error = assemble_output_pages(
        &[
            SourcePdf {
                key: "a",
                bytes: &source_with_ocg,
            },
            SourcePdf {
                key: "b",
                bytes: &source_without_context,
            },
        ],
        &[
            OutputPage::Imported {
                source_key: "a",
                source_page_index: 1,
                overlay_bytes: &overlay,
                overlay_page_number: 1,
                display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                clip: [0.0, 5.0, 150.0, 120.0],
            },
            OutputPage::Imported {
                source_key: "b",
                source_page_index: 0,
                overlay_bytes: &overlay,
                overlay_page_number: 1,
                display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                clip: [0.0, 0.0, 100.0, 80.0],
            },
        ],
    )
    .unwrap_err();
    assert!(error.contains("global context"), "{error}");
}

#[test]
fn retained_text_tags_survive_page_and_form_grafts() {
    let overlay = sdk_retained_text_overlay_pdf();
    let sdk_document = Document::load_mem(&overlay).unwrap();
    let ordered_mcids = [0, 1, 2, 3, 4, 5];
    let out_of_order_mcids = [5, 0, 3, 1, 2, 4];
    let nested = nested_indirect_mcr_overlay(sdk_document.clone());
    let out_of_order = out_of_order_mcid_overlay(sdk_document, out_of_order_mcids);
    let source = source_without_resources();
    let grafts = [
        (&overlay, None),
        (&overlay, None),
        (&nested, None),
        (&out_of_order, Some(out_of_order_mcids)),
    ];
    let specs = grafts.map(|(bytes, _)| imported_spec(0, bytes));
    let output = assemble_output_pages(
        &[SourcePdf {
            key: "paper",
            bytes: &source,
        }],
        &specs,
    )
    .unwrap();
    let output = Document::load_mem(&output).unwrap();
    let pages = output.get_pages();
    assert_eq!(pages.len(), specs.len());
    let parent_tree = struct_parent_tree(&output).unwrap().unwrap();
    let mcrs = marked_content(&output);
    assert_eq!(mcrs.len(), specs.len() * ordered_mcids.len());
    let mcrs = mcrs
        .into_iter()
        .map(|item| item.as_dict().unwrap())
        .collect::<Vec<_>>();
    let mut form_ids = std::collections::HashSet::new();
    let mut structure_keys = std::collections::HashSet::new();
    for ((page_number, page_id), (_, prescribed_order)) in pages.into_iter().zip(grafts) {
        let page = output.get_dictionary(page_id).unwrap();
        let resources = as_dict(&output, page.get(b"Resources").unwrap());
        let xobjects = as_dict(&output, resources.get(b"XObject").unwrap());
        let form_id = xobjects
            .iter()
            .find(|(name, _)| name.starts_with(b"SDOCXOverlay"))
            .expect("imported SDK overlay Form")
            .1
            .as_reference()
            .unwrap();
        let form = output.get_object(form_id).unwrap().as_stream().unwrap();
        assert_eq!(
            form.dict.get(b"Subtype").unwrap().as_name().unwrap(),
            b"Form"
        );
        let key = form.dict.get(b"StructParents").unwrap().as_i64().unwrap();
        assert!(
            form_ids.insert(form_id),
            "shared overlay Form on page {page_number}"
        );
        assert!(
            structure_keys.insert(key),
            "shared ParentTree key on page {page_number}"
        );
        let parents = deref(&output, parent_tree[&key])
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(
            parents.len(),
            ordered_mcids.len(),
            "ParentTree slots on page {page_number}"
        );
        let mut mcids = mcrs
            .iter()
            .filter(|mcr| mcr.get(b"Stm").unwrap().as_reference().unwrap() == form_id)
            .map(|mcr| {
                assert_eq!(mcr.get(b"Pg").unwrap().as_reference().unwrap(), page_id);
                mcr.get(b"MCID").unwrap().as_i64().unwrap()
            })
            .collect::<Vec<_>>();
        assert!(parents.iter().all(|parent| parent.as_reference().is_ok()));
        if let Some(order) = prescribed_order {
            assert!(parents.iter().all(|parent| parent == &parents[0]));
            assert_eq!(mcids, order);
        } else {
            mcids.sort_unstable();
            assert_eq!(mcids, ordered_mcids);
        }
    }

    // A continuation graft keeps page-scoped integer MCIDs and its own ParentTree.
    let tail = assemble_output_pages(
        &[],
        &[OutputPage::OverlayOnly {
            overlay_bytes: &overlay,
            overlay_page_number: 1,
        }],
    )
    .unwrap();
    let tail = Document::load_mem(&tail).unwrap();
    assert_modern_pdf_serialization(&tail);
    let page = tail.get_dictionary(tail.get_pages()[&1]).unwrap();
    let key = page.get(b"StructParents").unwrap().as_i64().unwrap();
    let parent_tree = struct_parent_tree(&tail).unwrap().unwrap();
    assert_eq!(
        deref(&tail, parent_tree[&key])
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        ordered_mcids.len()
    );
    let mut mcids = marked_content(&tail)
        .into_iter()
        .map(|item| {
            item.as_i64()
                .expect("overlay-only K item must be a page MCID")
        })
        .collect::<Vec<_>>();
    mcids.sort_unstable();
    assert_eq!(mcids, ordered_mcids);
}

#[test]
fn malformed_resources_are_rejected() {
    let overlay = sdk_overlay_pdf();
    let mut malformed = Document::load_mem(&source_pdf()).unwrap();
    let page_id = malformed.get_pages()[&2];
    malformed
        .get_object_mut(page_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Resources", 17);
    let mut malformed_bytes = Vec::new();
    malformed.save_to(&mut malformed_bytes).unwrap();
    let error = assemble_imported_page(
        &malformed_bytes,
        1,
        &overlay,
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 100.0, 80.0],
    )
    .unwrap_err();
    assert!(error.contains("expected dictionary"), "{error}");
}

#[test]
fn overlay_clip_discards_unfinished_source_path() {
    for (source_content, expected) in [
        ("70 70 20 20 re W\n", vec!["W", "n", "Q", "n", "q"]),
        ("q 70 70 20 20 re W*\n", vec!["W*", "n", "Q", "Q", "n", "q"]),
    ] {
        let mut source = Document::load_mem(&source_without_resources()).unwrap();
        let page_id = source.get_pages()[&1];
        let content = source.add_object(Stream::new(
            Dictionary::new(),
            source_content.as_bytes().to_vec(),
        ));
        source
            .get_dictionary_mut(page_id)
            .unwrap()
            .set("Contents", content);
        let mut bytes = Vec::new();
        source.save_to(&mut bytes).unwrap();
        let overlay_bytes = sdk_overlay_pdf();
        let matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        let clip = [0.0, 0.0, 20.0, 20.0];

        let assembled = assemble_imported_page(&bytes, 0, &overlay_bytes, matrix, clip).unwrap();
        let assembled = Document::load_mem(&assembled).unwrap();
        let page = assembled.get_dictionary(assembled.get_pages()[&1]).unwrap();
        let resources = as_dict(&assembled, page.get(b"Resources").unwrap());
        let xobjects = as_dict(&assembled, resources.get(b"XObject").unwrap());
        assert!(xobjects.has(b"SDOCXOverlay"));
        let content = contents_bytes(&assembled, page).unwrap();
        let operators: Vec<_> = Content::decode(&content)
            .unwrap()
            .operations
            .into_iter()
            .map(|op| op.operator)
            .collect();
        let source_path = operators.iter().position(|op| op == "re").unwrap();
        assert_eq!(
            &operators[source_path + 1..source_path + 1 + expected.len()],
            expected
        );
    }
}

#[test]
fn invalid_explicit_placement_domains_are_rejected_before_overlay_parsing() {
    let source = source_without_resources();
    let overlay = b"not a PDF";
    for matrix in [
        [f64::NAN, 0.0, 0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, f64::INFINITY, 0.0, 0.0],
    ] {
        assert!(
            assemble_imported_page(&source, 0, overlay, matrix, [0.0, 0.0, 10.0, 10.0])
                .unwrap_err()
                .contains("matrix contains non-finite")
        );
    }
    for clip in [
        [0.0, 0.0, f64::INFINITY, 10.0],
        [0.0, 0.0, 0.0, 10.0],
        [2.0, 0.0, 1.0, 10.0],
        [-f64::MAX, 0.0, f64::MAX, 10.0],
    ] {
        assert!(
            assemble_imported_page(&source, 0, overlay, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], clip,)
                .unwrap_err()
                .contains("clip")
        );
    }
}

fn reachable_resource_kinds(doc: &Document, root: &Dictionary) -> (usize, usize, usize, usize) {
    let mut pending = vec![Object::Dictionary(root.clone())];
    let mut seen = std::collections::HashSet::<ObjectId>::new();
    let (mut fonts, mut shadings, mut soft_masks, mut images) = (0, 0, 0, 0);
    while let Some(object) = pending.pop() {
        let object = match object {
            Object::Reference(id) => {
                if !seen.insert(id) {
                    continue;
                }
                doc.get_object(id).unwrap().clone()
            }
            other => other,
        };
        match object {
            Object::Dictionary(dict) => {
                classify_dictionary(
                    &dict,
                    &mut fonts,
                    &mut shadings,
                    &mut soft_masks,
                    &mut images,
                );
                pending.extend(dict.into_iter().map(|(_, value)| value));
            }
            Object::Stream(stream) => {
                classify_dictionary(
                    &stream.dict,
                    &mut fonts,
                    &mut shadings,
                    &mut soft_masks,
                    &mut images,
                );
                pending.extend(stream.dict.into_iter().map(|(_, value)| value));
            }
            Object::Array(items) => pending.extend(items),
            _ => {}
        }
    }
    (fonts, shadings, soft_masks, images)
}

fn classify_dictionary(
    dict: &Dictionary,
    fonts: &mut usize,
    shadings: &mut usize,
    soft_masks: &mut usize,
    images: &mut usize,
) {
    if dict
        .get(b"Type")
        .and_then(Object::as_name)
        .is_ok_and(|n| n == b"Font")
        || dict.has(b"FontFile2")
        || dict.has(b"FontFile3")
    {
        *fonts += 1;
    }
    if dict.has(b"ShadingType") {
        *shadings += 1;
    }
    if dict.has(b"SMask")
        || dict
            .get(b"S")
            .and_then(Object::as_name)
            .is_ok_and(|n| n == b"Luminosity")
    {
        *soft_masks += 1;
    }
    if dict
        .get(b"Subtype")
        .and_then(Object::as_name)
        .is_ok_and(|n| n == b"Image")
    {
        *images += 1;
    }
}
