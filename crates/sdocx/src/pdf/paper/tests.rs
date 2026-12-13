#[test]
fn malformed_filter_is_not_treated_as_plain_content() {
    let stream = lopdf::Stream::new(
        lopdf::dictionary! { "Filter" => lopdf::Object::Integer(7) },
        b"q Q\n".to_vec(),
    );
    let page = lopdf::dictionary! { "Contents" => lopdf::Object::Stream(stream) };
    assert!(super::contents_bytes(&lopdf::Document::new(), &page).is_err());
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
        assert!(super::contents_bytes(&doc, &page).is_err());
    }
}

#[test]
fn nonhex_default_parameter_arrays_are_accepted() {
    use std::io::Write;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(b"q Q\n").unwrap();
    let compressed = encoder.finish().unwrap();
    for params in [
        lopdf::Object::Null,
        lopdf::Object::Dictionary(lopdf::dictionary! {}),
    ] {
        let dict = lopdf::dictionary! { "Filter" => lopdf::Object::Array(vec![lopdf::Object::Name(b"FlateDecode".to_vec())]), "DecodeParms" => lopdf::Object::Array(vec![params]) };
        let page = lopdf::dictionary! { "Contents" => lopdf::Object::Stream(lopdf::Stream::new(dict, compressed.clone())) };
        assert_eq!(
            super::contents_bytes(&lopdf::Document::new(), &page).unwrap(),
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
        super::contents_bytes(&lopdf::Document::new(), &page).unwrap_err(),
        "decoded page content exceeds 64 MiB"
    );
}

#[test]
fn paper_run_owners_follow_each_runs_actual_clip_and_ignore_empty_overlap() {
    let mut owners = super::PaperRunOwners::new();
    let first = (7, 10, 11);
    let second = (7, 11, 12);
    let repeated_line = (8, 12, 13);
    let fringe = (9, 13, 14);
    let tied = (10, 14, 15);
    for (page, clip) in [(0, (0.0, 10.0)), (1, (10.0, 20.0))] {
        super::consider_paper_run_owner(&mut owners, first, page, (8.0, 11.0), clip);
        super::consider_paper_run_owner(&mut owners, second, page, (9.0, 13.0), clip);
        super::consider_paper_run_owner(&mut owners, repeated_line, page, (12.0, 13.0), clip);
        super::consider_paper_run_owner(&mut owners, fringe, page, (20.0, 21.0), clip);
        super::consider_paper_run_owner(&mut owners, tied, page, (9.0, 11.0), clip);
    }
    assert_eq!(owners.get(&first).map(|owner| owner.page_index), Some(0));
    assert_eq!(owners.get(&second).map(|owner| owner.page_index), Some(1));
    assert_eq!(
        owners.get(&repeated_line).map(|owner| owner.page_index),
        Some(1)
    );
    assert!(!owners.contains_key(&fringe));
    assert_eq!(owners.get(&tied).map(|owner| owner.page_index), Some(0));
}
use super::*;
use crate::{
    ArchiveResource, ArchiveResourceContent, MediaManifest, MediaManifestEntry, PdfOptions,
    PdfPaperRectangle, RenderedPage,
};
use lopdf::{Object, dictionary};
use std::sync::Arc;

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
    super::super::render_svg_pages_pdf(&[page], &options).unwrap()
}

#[test]
fn page_boxes_accept_opposite_corners_in_either_order() {
    let mut doc = Document::load_mem(&source_pdf()).unwrap();
    let page_id = doc.get_pages()[&1];
    let parent_id = doc
        .get_dictionary(page_id)
        .unwrap()
        .get(b"Parent")
        .unwrap()
        .as_reference()
        .unwrap();
    let parent = doc.get_dictionary_mut(parent_id).unwrap();
    parent.set("MediaBox", vec![200.into(), 100.into(), 0.into(), 0.into()]);
    parent.set("CropBox", vec![180.into(), 10.into(), 10.into(), 90.into()]);
    let page = doc.get_dictionary_mut(page_id).unwrap();
    page.remove(b"MediaBox");
    page.remove(b"CropBox");
    page.set("Rotate", 90);
    page.set("UserUnit", 1);
    let page = doc.get_dictionary(page_id).unwrap();
    let geometry = page_geometry(&doc, page).unwrap();
    assert_eq!(geometry.crop, [10.0, 10.0, 180.0, 90.0]);
    assert_eq!(
        geometry.page_to_display,
        [0.0, -1.0, 1.0, 0.0, -10.0, 180.0]
    );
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
fn form_numbers_preserve_large_exact_integer_coordinates() {
    for value in [
        16_777_217.0,
        -16_777_217.0,
        ((1_u64 << 53) + 2) as f64,
        i64::MIN as f64,
    ] {
        assert_eq!(form_number(value).unwrap(), Object::Integer(value as i64));
    }
    assert_eq!(form_number(0.5).unwrap(), Object::Real(0.5));
    assert!(form_number(-(i64::MIN as f64)).is_err());
    assert!(form_number((i64::MIN as f64) * 2.0).is_err());
    assert_eq!(form_number(1.0 / 3.0).unwrap(), Object::Real(1.0 / 3.0));
    assert!(form_number(f64::from(f32::from_bits(1)) / 2.0).is_err());
    assert!(form_number(f64::MAX).is_err());
}

#[test]
fn form_numbers_survive_pdf_serialization_and_reload() {
    let values = [16_777_217.0, i64::MIN as f64, 0.5, 1.0 / 3.0];
    let mut doc = Document::with_version("1.7");
    let root = doc.add_object(dictionary! {
            "Values" => values.iter().map(|value| form_number(*value)).collect::<Result<Vec<_>, _>>().unwrap(),
        });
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
    assert_eq!(stored[0], Object::Integer(16_777_217));
    assert_eq!(stored[1], Object::Integer(i64::MIN));
    assert_eq!(stored[2], Object::Real(0.5));
    assert_eq!(stored[3], Object::Real(1.0 / 3.0));
}

#[test]
fn page_box_integer_coordinates_keep_precision_above_f32_range() {
    let doc = Document::with_version("1.7");
    let page = dictionary! {
        "MediaBox" => vec![16_777_217_i64.into(), 0.into(), 16_777_317_i64.into(), 200.into()],
    };
    let geometry = page_geometry(&doc, &page).unwrap();
    assert_eq!(geometry.crop, [16_777_217.0, 0.0, 16_777_317.0, 200.0]);
    assert_eq!(
        geometry.page_to_display,
        [1.0, 0.0, 0.0, 1.0, -16_777_217.0, 0.0]
    );
    let too_large = Object::Array(vec![
        0.into(),
        0.into(),
        ((1_i64 << 53) + 1).into(),
        1.into(),
    ]);
    assert!(rect_value(&doc, &too_large).is_err());
    for n in [-(1_i64 << 53), 1_i64 << 53] {
        let value = Object::Array(vec![n.into(), 0.into(), 1.into(), 1.into()]);
        assert!(rect_value(&doc, &value).is_ok());
    }
    for n in [(1_i64 << 53) + 2, i64::MIN] {
        let value = Object::Array(vec![n.into(), 0.into(), 1.into(), 1.into()]);
        assert!(rect_value(&doc, &value).is_ok());
    }
    for n in [-(1_i64 << 53) - 1, i64::MAX] {
        let value = Object::Array(vec![n.into(), 0.into(), 1.into(), 1.into()]);
        assert!(rect_value(&doc, &value).is_err());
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
    let full_note_pdf = super::super::render_svg_pages_pdf(&[overlay], &options).unwrap();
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
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/native_body_table.sdocx"
    );
    let document = crate::parse(path).unwrap();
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

fn nested_indirect_mcr_overlay(bytes: &[u8]) -> Vec<u8> {
    let mut doc = Document::load_mem(bytes).unwrap();
    let page_id = doc.get_pages()[&1];
    let catalog_id = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let catalog = doc.get_dictionary(catalog_id).unwrap().clone();
    let root_id = catalog
        .get(b"StructTreeRoot")
        .unwrap()
        .as_reference()
        .unwrap();
    let root = doc.get_dictionary(root_id).unwrap().clone();
    let document_id = root.get(b"K").unwrap().as_array().unwrap()[0]
        .as_reference()
        .unwrap();
    let document_elem = doc.get_dictionary(document_id).unwrap().clone();
    let span_id = document_elem.get(b"K").unwrap().as_array().unwrap()[0]
        .as_reference()
        .unwrap();
    let mcr_id = doc.add_object(dictionary! {
        "Type" => "MCR", "Pg" => page_id, "MCID" => 0,
    });
    let child_id = doc.add_object(dictionary! {
        "Type" => "StructElem", "S" => "Span", "P" => span_id,
        "Pg" => page_id, "K" => mcr_id,
    });
    doc.get_object_mut(span_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("K", child_id);
    let parent_tree = root.get(b"ParentTree").unwrap().as_dict().unwrap();
    let nums = parent_tree.get(b"Nums").unwrap().as_array().unwrap();
    let parent_array_id = nums[1].as_reference().unwrap();
    doc.get_object_mut(parent_array_id)
        .unwrap()
        .as_array_mut()
        .unwrap()[0] = child_id.into();
    let mut output = Vec::new();
    doc.save_to(&mut output).unwrap();
    output
}

fn collect_mcrs(doc: &Document, object: &Object, output: &mut Vec<Dictionary>, depth: usize) {
    assert!(depth < 128);
    match object {
        Object::Reference(id) => {
            collect_mcrs(doc, doc.get_object(*id).unwrap(), output, depth + 1);
        }
        Object::Array(items) => {
            for item in items {
                collect_mcrs(doc, item, output, depth + 1);
            }
        }
        Object::Dictionary(dict)
            if dict
                .get(b"Type")
                .and_then(Object::as_name)
                .is_ok_and(|n| n == b"MCR") =>
        {
            output.push(dict.clone());
        }
        Object::Dictionary(dict) => {
            if let Ok(kids) = dict.get(b"K") {
                collect_mcrs(doc, kids, output, depth + 1);
            }
        }
        _ => {}
    }
}

fn sdk_noop_overlay_pdf() -> Vec<u8> {
    let page = RenderedPage::new(
        0,
        150,
        115,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="150" height="115"/>"#,
    );
    let options = PdfOptions::new(Arc::new(crate::pdf::fontdb::Database::new()));
    super::super::render_svg_pages_pdf(&[page], &options).unwrap()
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
        &layout,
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
    let catalog_id = pdf.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let catalog = pdf
        .get_object_mut(catalog_id)
        .unwrap()
        .as_dict_mut()
        .unwrap();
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
    let catalog_id = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let catalog = doc.get_dictionary(catalog_id).unwrap();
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
fn graft_keeps_three_page_source_graph_and_scopes_real_sdk_vector_resources() {
    let source_bytes = source_pdf();
    let overlay_bytes = sdk_overlay_pdf();
    let source_before = Document::load_mem(&source_bytes).unwrap();
    let before_pages = source_before.get_pages();
    assert_eq!(before_pages.len(), 3);
    let before_page2 = source_before.get_dictionary(before_pages[&2]).unwrap();
    let before_sibling_contents = [1, 3].map(|number| {
        contents_bytes(
            &source_before,
            source_before.get_dictionary(before_pages[&number]).unwrap(),
        )
        .unwrap()
    });
    let original_stream_ids = before_page2
        .get(b"Contents")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|object| object.as_reference().unwrap())
        .collect::<Vec<_>>();
    let original_streams = original_stream_ids
        .iter()
        .map(|id| {
            source_before
                .get_object(*id)
                .unwrap()
                .as_stream()
                .unwrap()
                .decompressed_content()
                .unwrap()
        })
        .collect::<Vec<_>>();
    assert!(original_streams[0].windows(2).any(|window| window == b"q "));

    let overlay_before = Document::load_mem(&overlay_bytes).unwrap();
    assert_eq!(overlay_before.get_pages().len(), 1);
    let overlay_page = overlay_before
        .get_dictionary(overlay_before.get_pages()[&1])
        .unwrap();
    let overlay_resources = as_dict(
        &overlay_before,
        inherited(&overlay_before, overlay_page, b"Resources").unwrap(),
    );
    let expected_resources = reachable_resource_kinds(&overlay_before, &overlay_resources);
    assert!(
        expected_resources.1 > 0,
        "SDK overlay should exercise vector shading"
    );
    assert!(
        expected_resources.2 > 0,
        "SDK overlay should exercise opacity/mask resources"
    );
    assert_eq!(
        expected_resources.3, 0,
        "SDK test overlay should not rasterize"
    );

    // Insert the production Form into the original graph to check sibling and stream identities.
    // The assembler normally materializes inherited page resources when cloning the selected page.
    let mut page = before_page2.clone();
    page.set(
        "Resources",
        inherited(&source_before, &page, b"Resources")
            .unwrap()
            .clone(),
    );
    let mut output = source_before;
    let overlay = ParsedPdf::new(overlay_before);
    let matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let clip = [0.0, 5.0, 150.0, 120.0];
    add_overlay_form(
        &mut output,
        &mut page,
        &overlay,
        overlay.pages[&1],
        matrix,
        clip,
        None,
    )
    .unwrap();
    *output.get_dictionary_mut(before_pages[&2]).unwrap() = page;
    let mut bytes = Vec::new();
    output.save_to(&mut bytes).unwrap();
    let output = Document::load_mem(&bytes).unwrap();

    assemble_imported_page(&source_bytes, 1, &sdk_noop_overlay_pdf(), matrix, clip).unwrap();
    let pages = output.get_pages();
    assert_eq!(pages.len(), 3);

    // Untouched siblings still inherit resources and keep their page semantics.
    let page1 = output.get_dictionary(pages[&1]).unwrap();
    let page3 = output.get_dictionary(pages[&3]).unwrap();
    assert!(page1.get(b"Resources").is_err());
    assert!(page3.get(b"Resources").is_err());
    assert_eq!(page1.get(b"Rotate").unwrap().as_i64().unwrap(), 90);
    assert_eq!(page3.get(b"Rotate").unwrap().as_i64().unwrap(), 270);
    assert_eq!(page1.get(b"StructParents").unwrap().as_i64().unwrap(), 21);
    assert_eq!(page3.get(b"StructParents").unwrap().as_i64().unwrap(), 23);
    assert_eq!(
        contents_bytes(&output, page1).unwrap(),
        before_sibling_contents[0],
        "page 1 source content must remain byte-for-byte after decode"
    );
    assert_eq!(
        contents_bytes(&output, page3).unwrap(),
        before_sibling_contents[1],
        "page 3 source content must remain byte-for-byte after decode"
    );

    let page2 = output.get_dictionary(pages[&2]).unwrap();
    assert_eq!(
        page2
            .get(b"CropBox")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect::<Vec<_>>(),
        [0, 5, 150, 120]
    );
    assert_eq!(
        page2
            .get(b"MediaBox")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect::<Vec<_>>(),
        [-20, -10, 180, 140]
    );
    assert_eq!(page2.get(b"Rotate").unwrap().as_i64().unwrap(), 90);
    assert_eq!(page2.get(b"UserUnit").unwrap().as_i64().unwrap(), 2);
    assert_eq!(page2.get(b"StructParents").unwrap().as_i64().unwrap(), 22);
    let group = as_dict(&output, page2.get(b"Group").unwrap());
    assert_eq!(group.get(b"CS").unwrap().as_name().unwrap(), b"DeviceRGB");
    let annotations = page2.get(b"Annots").unwrap().as_array().unwrap();
    assert_eq!(annotations.len(), 1);
    let annotation = as_dict(&output, &annotations[0]);
    assert_eq!(
        annotation.get(b"Subtype").unwrap().as_name().unwrap(),
        b"Stamp"
    );
    let appearance = as_dict(&output, annotation.get(b"AP").unwrap());
    assert!(appearance.has(b"N"));

    let root = output.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let catalog = output.get_dictionary(root).unwrap();
    assert!(catalog.has(b"StructTreeRoot"));
    assert!(catalog.has(b"OCProperties"));
    let oc = as_dict(&output, catalog.get(b"OCProperties").unwrap());
    let default_config = as_dict(&output, oc.get(b"D").unwrap());
    assert_eq!(
        default_config
            .get(b"OFF")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // The original streams remain direct page content references, in order and byte-for-byte decoded.
    let content_items = page2.get(b"Contents").unwrap().as_array().unwrap();
    assert_eq!(content_items.len(), 5); // isolation q, source A, source B, balancing Qs, overlay command
    for (item, (id, expected)) in content_items[1..3]
        .iter()
        .zip(original_stream_ids.iter().zip(&original_streams))
    {
        let actual_id = item.as_reference().unwrap();
        assert_eq!(actual_id, *id);
        assert_eq!(
            output
                .get_object(actual_id)
                .unwrap()
                .as_stream()
                .unwrap()
                .decompressed_content()
                .unwrap(),
            *expected
        );
    }
    let tail = output
        .get_object(content_items[4].as_reference().unwrap())
        .unwrap()
        .as_stream()
        .unwrap();
    let tail = tail.decompressed_content().unwrap();
    assert!(
        tail.windows(b"SDOCXOverlay".len())
            .any(|w| w == b"SDOCXOverlay")
    );
    assert!(tail.windows(2).any(|w| w == b"cm"));

    // Page /f0 (Helvetica) does not capture the SDK Form's own resource names.
    let page_resources = as_dict(&output, page2.get(b"Resources").unwrap());
    let page_fonts = as_dict(&output, page_resources.get(b"Font").unwrap());
    assert!(page_fonts.has(b"F1"));
    let page_properties = as_dict(&output, page_resources.get(b"Properties").unwrap());
    assert!(page_properties.has(b"Layer"));
    let page_xobjects = as_dict(&output, page_resources.get(b"XObject").unwrap());
    let form_ref = page_xobjects
        .iter()
        .find_map(|(name, value)| {
            if name.starts_with(b"SDOCXOverlay") {
                value.as_reference().ok()
            } else {
                None
            }
        })
        .expect("scoped SDK overlay Form");
    let form = output.get_object(form_ref).unwrap().as_stream().unwrap();
    assert_eq!(
        form.dict.get(b"Subtype").unwrap().as_name().unwrap(),
        b"Form"
    );
    let form_resources = as_dict(&output, form.dict.get(b"Resources").unwrap());
    let (fonts, shadings, soft_masks, images) = reachable_resource_kinds(&output, &form_resources);
    assert_eq!(
        (fonts, shadings, soft_masks, images),
        expected_resources,
        "grafting must retain every resource reachable from the actual SDK overlay Form"
    );
    assert!(shadings > 0, "SDK vector shading must remain reachable");
    assert!(
        soft_masks > 0,
        "SDK opacity/mask resources must remain reachable"
    );
    assert_eq!(images, 0, "test overlay should remain vector-only");
}

#[test]
fn graft_accepts_null_page_contents() {
    for indirect in [false, true] {
        let mut source = Document::load_mem(&source_pdf()).unwrap();
        let page_id = source.get_pages()[&2];
        let contents = if indirect {
            Object::Reference(source.add_object(Object::Null))
        } else {
            Object::Null
        };
        source
            .get_dictionary_mut(page_id)
            .unwrap()
            .set("Contents", contents);
        let mut bytes = Vec::new();
        source.save_to(&mut bytes).unwrap();
        let output = assemble_imported_page(
            &bytes,
            1,
            &sdk_overlay_pdf(),
            [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 100.0, 100.0],
        )
        .unwrap();
        let output = Document::load_mem(&output).unwrap();
        assert!(
            !contents_bytes(
                &output,
                output.get_dictionary(output.get_pages()[&1]).unwrap()
            )
            .unwrap()
            .is_empty()
        );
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
fn assembler_preserves_cross_page_replies_and_duplicate_annotation_ownership() {
    let mut doc = Document::load_mem(&source_pdf()).unwrap();
    let pages = doc.get_pages();
    let first = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Text", "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()] });
    let second = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Text", "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()], "IRT" => first });
    doc.get_dictionary_mut(first).unwrap().set("IRT", second);
    doc.get_dictionary_mut(pages[&1])
        .unwrap()
        .set("Annots", vec![first.into()]);
    let array = doc.add_object(vec![Object::Reference(second)]);
    doc.get_dictionary_mut(pages[&2])
        .unwrap()
        .set("Annots", array);
    let mut source = Vec::new();
    doc.save_to(&mut source).unwrap();
    let overlay = sdk_noop_overlay_pdf();
    let specs = [1, 0, 1]
        .into_iter()
        .map(|source_page_index| OutputPage::Imported {
            source_key: "paper-a",
            source_page_index,
            overlay_bytes: &overlay,
            overlay_page_number: 1,
            display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            clip: [0.0, 0.0, 100.0, 100.0],
        })
        .collect::<Vec<_>>();
    let output = assemble_output_pages(
        &[SourcePdf {
            key: "paper-a",
            bytes: &source,
        }],
        &specs,
    )
    .unwrap();
    let output = Document::load_mem(&output).unwrap();
    let pages = output.get_pages();
    let annot = |page| {
        deref(
            &output,
            output
                .get_dictionary(pages[&page])
                .unwrap()
                .get(b"Annots")
                .unwrap(),
        )
        .unwrap()
        .as_array()
        .unwrap()[0]
            .as_reference()
            .unwrap()
    };
    let reply = |page| output.get_dictionary(annot(page)).unwrap();
    for page in [1, 3] {
        assert_eq!(
            reply(page).get(b"IRT").unwrap().as_reference().unwrap(),
            annot(2)
        );
        assert_eq!(
            reply(page).get(b"P").unwrap().as_reference().unwrap(),
            pages[&page]
        );
    }
    assert_eq!(
        reply(2).get(b"IRT").unwrap().as_reference().unwrap(),
        annot(1)
    );
    assert_ne!(annot(1), annot(3));
    assert_eq!(
        reply(2).get(b"P").unwrap().as_reference().unwrap(),
        pages[&2]
    );
    let error = assemble_output_pages(
        &[SourcePdf {
            key: "paper-a",
            bytes: &source,
        }],
        &specs[..1],
    )
    .unwrap_err();
    assert!(
        error.contains("annotation references an unselected page"),
        "{error}"
    );
}

#[test]
fn assembler_preserves_cross_page_popup_identity() {
    let mut doc = Document::load_mem(&source_pdf()).unwrap();
    let pages = doc.get_pages();
    let parent = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Text", "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()], "P" => pages[&1] });
    let popup = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Popup", "Rect" => vec![0.into(), 0.into(), 20.into(), 20.into()], "P" => pages[&2], "Parent" => parent });
    doc.get_dictionary_mut(parent).unwrap().set("Popup", popup);
    doc.get_dictionary_mut(pages[&1])
        .unwrap()
        .set("Annots", vec![parent.into()]);
    doc.get_dictionary_mut(pages[&2])
        .unwrap()
        .set("Annots", vec![popup.into()]);
    let mut source = Vec::new();
    doc.save_to(&mut source).unwrap();
    let overlay = sdk_noop_overlay_pdf();
    let specs = [1, 0, 1]
        .into_iter()
        .map(|source_page_index| OutputPage::Imported {
            source_key: "paper-a",
            source_page_index,
            overlay_bytes: &overlay,
            overlay_page_number: 1,
            display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            clip: [0.0, 0.0, 100.0, 100.0],
        })
        .collect::<Vec<_>>();
    let sources = [SourcePdf {
        key: "paper-a",
        bytes: &source,
    }];
    let output = Document::load_mem(&assemble_output_pages(&sources, &specs).unwrap()).unwrap();
    let pages = output.get_pages();
    let annot = |page| {
        deref(
            &output,
            output
                .get_dictionary(pages[&page])
                .unwrap()
                .get(b"Annots")
                .unwrap(),
        )
        .unwrap()
        .as_array()
        .unwrap()[0]
            .as_reference()
            .unwrap()
    };
    for page in [1, 3] {
        let popup = output.get_dictionary(annot(page)).unwrap();
        assert_eq!(
            popup.get(b"Parent").unwrap().as_reference().unwrap(),
            annot(2)
        );
        assert_eq!(
            popup.get(b"P").unwrap().as_reference().unwrap(),
            pages[&page]
        );
    }
    assert_ne!(annot(1), annot(3));
    let parent = output.get_dictionary(annot(2)).unwrap();
    assert_eq!(
        parent.get(b"Popup").unwrap().as_reference().unwrap(),
        annot(1)
    );
    assert_eq!(parent.get(b"P").unwrap().as_reference().unwrap(), pages[&2]);
    let error = assemble_output_pages(&sources, &specs[..1]).unwrap_err();
    assert!(
        error.contains("annotation references an unselected page"),
        "{error}"
    );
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
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let catalog = doc.get_dictionary_mut(root).unwrap();
    catalog.set("Metadata", intermediary);
    catalog.set("ViewerPreferences", intermediary);
    catalog.set("OutputIntents", shared);
    catalog.set("MarkInfo", shared);
    let mut source = Vec::new();
    doc.save_to(&mut source).unwrap();
    let overlay = sdk_noop_overlay_pdf();
    let specs = [0, 0].map(|source_page_index| OutputPage::Imported {
        source_key: "paper-a",
        source_page_index,
        overlay_bytes: &overlay,
        overlay_page_number: 1,
        display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        clip: [0.0, 0.0, 100.0, 100.0],
    });
    let bytes = assemble_output_pages(
        &[SourcePdf {
            key: "paper-a",
            bytes: &source,
        }],
        &specs,
    )
    .unwrap();
    let output = Document::load_mem(&bytes).unwrap();
    let root = output.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let catalog = output.get_dictionary(root).unwrap();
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
    let mut source = Vec::new();
    doc.save_to(&mut source).unwrap();
    let overlay = sdk_noop_overlay_pdf();
    let specs = [0, 0].map(|source_page_index| OutputPage::Imported {
        source_key: "paper-a",
        source_page_index,
        overlay_bytes: &overlay,
        overlay_page_number: 1,
        display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        clip: [0.0, 0.0, 100.0, 100.0],
    });
    let bytes = assemble_output_pages(
        &[SourcePdf {
            key: "paper-a",
            bytes: &source,
        }],
        &specs,
    )
    .unwrap();
    let output = Document::load_mem(&bytes).unwrap();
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
    let mut cyclic_source = Vec::new();
    doc.save_to(&mut cyclic_source).unwrap();
    let error = assemble_output_pages(
        &[SourcePdf {
            key: "paper-a",
            bytes: &cyclic_source,
        }],
        &specs,
    )
    .unwrap_err();
    assert!(error.contains("reference cycle"), "{error}");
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
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    doc.get_dictionary_mut(root)
        .unwrap()
        .set("Metadata", annotation);
    let mut source = Vec::new();
    doc.save_to(&mut source).unwrap();
    let overlay = sdk_noop_overlay_pdf();
    let specs = [OutputPage::Imported {
        source_key: "paper-a",
        source_page_index: 0,
        overlay_bytes: &overlay,
        overlay_page_number: 1,
        display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        clip: [0.0, 0.0, 100.0, 100.0],
    }];
    let error = assemble_output_pages(
        &[SourcePdf {
            key: "paper-a",
            bytes: &source,
        }],
        &specs,
    )
    .unwrap_err();
    assert!(
        error.contains("annotation references an unselected page"),
        "{error}"
    );
}

#[test]
fn assembler_keeps_only_selected_ordered_duplicates_and_page_graph() {
    let source = source_with_indirect_popup();
    let overlay = sdk_noop_overlay_pdf();
    let output = assemble_output_pages(
        &[SourcePdf {
            key: "paper-a",
            bytes: &source,
        }],
        &[
            OutputPage::Imported {
                source_key: "paper-a",
                source_page_index: 1,
                overlay_bytes: &overlay,
                overlay_page_number: 1,
                display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                clip: [0.0, 5.0, 150.0, 120.0],
            },
            OutputPage::Imported {
                source_key: "paper-a",
                source_page_index: 1,
                overlay_bytes: &overlay,
                overlay_page_number: 1,
                display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                clip: [0.0, 5.0, 150.0, 120.0],
            },
        ],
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
    let root = output.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let catalog = output.get_dictionary(root).unwrap();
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
        let contents = page.get(b"Contents").unwrap().as_array().unwrap();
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
        let annots = deref(&output, page.get(b"Annots").unwrap())
            .unwrap()
            .as_array()
            .unwrap();
        let annot = as_dict(&output, &annots[0]);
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
    let content0 =
        contents_bytes(&output, output.get_dictionary(expected_ids[0]).unwrap()).unwrap();
    assert!(
        content0
            .windows(before_content.len())
            .any(|window| window == before_content)
    );
    let content1 =
        contents_bytes(&output, output.get_dictionary(expected_ids[1]).unwrap()).unwrap();
    assert!(
        content1
            .windows(before_content.len())
            .any(|window| window == before_content)
    );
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
}

#[test]
fn assembler_remaps_single_source_catalog_destinations_for_reordered_duplicates() {
    let source = source_with_catalog_destinations();
    let overlay = sdk_noop_overlay_pdf();
    let output = assemble_output_pages(
        &[SourcePdf {
            key: "paper",
            bytes: &source,
        }],
        &[
            imported_spec(1, &overlay),
            imported_spec(0, &overlay),
            imported_spec(1, &overlay),
        ],
    )
    .unwrap();
    let output = Document::load_mem(&output).unwrap();
    let output_pages = output.get_pages();
    let output_page_ids = output_pages.values().copied().collect::<Vec<_>>();
    let catalog_id = output.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let catalog = output.get_dictionary(catalog_id).unwrap();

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
}

#[test]
fn assembler_rejects_catalog_references_to_unselected_pages() {
    let source = source_with_catalog_destinations();
    let overlay = sdk_noop_overlay_pdf();
    let error = assemble_output_pages(
        &[SourcePdf {
            key: "paper",
            bytes: &source,
        }],
        &[imported_spec(0, &overlay)],
    )
    .unwrap_err();
    assert!(error.contains("unselected page"), "{error}");
}

#[test]
fn catalog_admission_rejects_unsupported_name_and_open_action_contexts() {
    let source = source_with_catalog_destinations();
    let mut unsupported_names = Document::load_mem(&source).unwrap();
    let catalog_id = unsupported_names
        .trailer
        .get(b"Root")
        .unwrap()
        .as_reference()
        .unwrap();
    unsupported_names
        .get_object_mut(catalog_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set(
            "Names",
            dictionary! { "Dests" => Dictionary::new(), "JavaScript" => Dictionary::new() },
        );
    assert!(
        supported_source_catalog(&unsupported_names)
            .unwrap_err()
            .contains("unsupported name-tree context")
    );

    let mut unsupported_action = Document::load_mem(&source).unwrap();
    let catalog_id = unsupported_action
        .trailer
        .get(b"Root")
        .unwrap()
        .as_reference()
        .unwrap();
    let action_id = unsupported_action.add_object(dictionary! {
        "S" => "URI", "URI" => Object::string_literal("https://example.invalid/"),
    });
    unsupported_action
        .get_object_mut(catalog_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("OpenAction", action_id);
    assert!(
        supported_source_catalog(&unsupported_action)
            .unwrap_err()
            .contains("unsupported action entries")
    );

    let mut named_action = Document::load_mem(&source).unwrap();
    let catalog_id = named_action
        .trailer
        .get(b"Root")
        .unwrap()
        .as_reference()
        .unwrap();
    let action_id = named_action.add_object(dictionary! {
        "S" => "GoTo", "D" => Object::string_literal("first"),
    });
    named_action
        .get_object_mut(catalog_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("OpenAction", action_id);
    supported_source_catalog(&named_action)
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
fn actual_sdk_retained_text_tags_survive_page_and_form_grafts() {
    let overlay = sdk_retained_text_overlay_pdf();
    let source = source_without_resources();
    let output = assemble_output_pages(
        &[SourcePdf {
            key: "paper",
            bytes: &source,
        }],
        &[
            OutputPage::Imported {
                source_key: "paper",
                source_page_index: 0,
                overlay_bytes: &overlay,
                overlay_page_number: 1,
                display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                clip: [0.0, 0.0, 100.0, 80.0],
            },
            OutputPage::Imported {
                source_key: "paper",
                source_page_index: 0,
                overlay_bytes: &overlay,
                overlay_page_number: 1,
                display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                clip: [0.0, 0.0, 100.0, 80.0],
            },
        ],
    )
    .unwrap();
    let output = Document::load_mem(&output).unwrap();
    let pages = output.get_pages();
    assert_eq!(pages.len(), 2);
    let catalog_id = output.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let catalog = output.get_dictionary(catalog_id).unwrap();
    let root_id = catalog
        .get(b"StructTreeRoot")
        .unwrap()
        .as_reference()
        .unwrap();
    let root = output.get_dictionary(root_id).unwrap();
    let parent_tree = tagged_output::struct_parent_tree(&output).unwrap().unwrap();
    let mut form_ids = Vec::new();
    let mut structure_keys = Vec::new();
    let mut expected_mcids = Vec::new();
    for page_number in [1, 2] {
        let page_id = pages[&page_number];
        let page = output.get_dictionary(page_id).unwrap();
        let resources = as_dict(&output, page.get(b"Resources").unwrap());
        let xobjects = as_dict(&output, resources.get(b"XObject").unwrap());
        let form_id = xobjects
            .iter()
            .find_map(|(name, value)| {
                if name.starts_with(b"SDOCXOverlay") {
                    value.as_reference().ok()
                } else {
                    None
                }
            })
            .expect("imported SDK overlay Form");
        let form = output.get_object(form_id).unwrap().as_stream().unwrap();
        assert_eq!(
            form.dict.get(b"Subtype").unwrap().as_name().unwrap(),
            b"Form"
        );
        let key = form.dict.get(b"StructParents").unwrap().as_i64().unwrap();
        structure_keys.push(key);
        form_ids.push(form_id);
        let parent_array = deref(&output, parent_tree[&key])
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(parent_array.len(), 6);
        assert!(parent_array.iter().all(|item| item.as_reference().is_ok()));

        let mut mcrs = Vec::new();
        collect_mcrs(&output, root.get(b"K").unwrap(), &mut mcrs, 0);
        let matching = mcrs
            .iter()
            .filter(|mcr| {
                mcr.get(b"Stm")
                    .and_then(Object::as_reference)
                    .is_ok_and(|id| id == form_id)
            })
            .collect::<Vec<_>>();
        assert_eq!(matching.len(), 6);
        assert!(matching.iter().all(|mcr| {
            mcr.get(b"Pg")
                .and_then(Object::as_reference)
                .is_ok_and(|id| id == page_id)
        }));
        let mut ids = matching
            .iter()
            .map(|mcr| mcr.get(b"MCID").unwrap().as_i64().unwrap())
            .collect::<Vec<_>>();
        ids.sort_unstable();
        expected_mcids.push(ids);
    }
    assert_ne!(structure_keys[0], structure_keys[1]);
    assert_ne!(form_ids[0], form_ids[1]);
    assert_eq!(expected_mcids[0], (0..6).collect::<Vec<_>>());
    assert_eq!(expected_mcids[1], (0..6).collect::<Vec<_>>());

    // Overlay-only continuation pages keep page-scoped marked content and
    // its ParentTree binding rather than wrapping the page in a Form.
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
    let page_id = tail.get_pages()[&1];
    let page = tail.get_dictionary(page_id).unwrap();
    let key = page.get(b"StructParents").unwrap().as_i64().unwrap();
    let parent_tree = tagged_output::struct_parent_tree(&tail).unwrap().unwrap();
    let parent_array = deref(&tail, parent_tree[&key]).unwrap().as_array().unwrap();
    assert_eq!(parent_array.len(), 6);
    let mut mcrs = Vec::new();
    let root_id = tail
        .get_dictionary(tail.trailer.get(b"Root").unwrap().as_reference().unwrap())
        .unwrap()
        .get(b"StructTreeRoot")
        .unwrap()
        .as_reference()
        .unwrap();
    collect_mcrs(
        &tail,
        tail.get_dictionary(root_id).unwrap().get(b"K").unwrap(),
        &mut mcrs,
        0,
    );
    assert!(mcrs.is_empty(), "overlay-only K items remain page MCIDs");
    let root = tail.get_dictionary(root_id).unwrap();
    fn collect_mcids(doc: &Document, object: &Object, out: &mut Vec<i64>, depth: usize) {
        assert!(depth < 128);
        match object {
            Object::Reference(id) => {
                collect_mcids(doc, doc.get_object(*id).unwrap(), out, depth + 1)
            }
            Object::Array(items) => {
                for item in items {
                    collect_mcids(doc, item, out, depth + 1);
                }
            }
            Object::Dictionary(dict) => {
                if let Ok(k) = dict.get(b"K") {
                    collect_mcids(doc, k, out, depth + 1);
                }
            }
            Object::Integer(mcid) => out.push(*mcid),
            _ => {}
        }
    }
    let mut page_mcids = Vec::new();
    collect_mcids(&tail, root.get(b"K").unwrap(), &mut page_mcids, 0);
    page_mcids.sort_unstable();
    assert_eq!(page_mcids, (0..6).collect::<Vec<_>>());
}

#[test]
fn tagged_overlay_remaps_nested_mcr_and_preserves_out_of_order_parent_slots() {
    let source = source_without_resources();
    let nested = nested_indirect_mcr_overlay(&sdk_retained_text_overlay_pdf());
    let nested_output = assemble_output_pages(
        &[SourcePdf {
            key: "paper",
            bytes: &source,
        }],
        &[OutputPage::Imported {
            source_key: "paper",
            source_page_index: 0,
            overlay_bytes: &nested,
            overlay_page_number: 1,
            display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            clip: [0.0, 0.0, 100.0, 80.0],
        }],
    )
    .unwrap();
    let nested_output = Document::load_mem(&nested_output).unwrap();
    let page_id = nested_output.get_pages()[&1];
    let page = nested_output.get_dictionary(page_id).unwrap();
    let resources = as_dict(&nested_output, page.get(b"Resources").unwrap());
    let xobjects = as_dict(&nested_output, resources.get(b"XObject").unwrap());
    let form_id = xobjects
        .iter()
        .find_map(|(name, value)| {
            if name.starts_with(b"SDOCXOverlay") {
                value.as_reference().ok()
            } else {
                None
            }
        })
        .unwrap();
    let mut mcrs = Vec::new();
    let root_id = nested_output
        .get_dictionary(
            nested_output
                .trailer
                .get(b"Root")
                .unwrap()
                .as_reference()
                .unwrap(),
        )
        .unwrap()
        .get(b"StructTreeRoot")
        .unwrap()
        .as_reference()
        .unwrap();
    collect_mcrs(
        &nested_output,
        nested_output
            .get_dictionary(root_id)
            .unwrap()
            .get(b"K")
            .unwrap(),
        &mut mcrs,
        0,
    );
    assert_eq!(mcrs.len(), 6);
    assert!(mcrs.iter().all(|mcr| {
        mcr.get(b"Stm")
            .and_then(Object::as_reference)
            .is_ok_and(|id| id == form_id)
            && mcr
                .get(b"Pg")
                .and_then(Object::as_reference)
                .is_ok_and(|id| id == page_id)
    }));

    let mut out_of_order = Document::load_mem(&sdk_retained_text_overlay_pdf()).unwrap();
    let catalog_id = out_of_order
        .trailer
        .get(b"Root")
        .unwrap()
        .as_reference()
        .unwrap();
    let catalog = out_of_order.get_dictionary(catalog_id).unwrap().clone();
    let structure_root_id = catalog
        .get(b"StructTreeRoot")
        .unwrap()
        .as_reference()
        .unwrap();
    let structure_root = out_of_order
        .get_dictionary(structure_root_id)
        .unwrap()
        .clone();
    let document_id = structure_root.get(b"K").unwrap().as_array().unwrap()[0]
        .as_reference()
        .unwrap();
    let document_elem = out_of_order.get_dictionary(document_id).unwrap().clone();
    let spans = document_elem.get(b"K").unwrap().as_array().unwrap().clone();
    assert_eq!(spans.len(), 6);
    let first_span = spans[0].as_reference().unwrap();
    let parent_tree = as_dict(&out_of_order, structure_root.get(b"ParentTree").unwrap());
    let nums = parent_tree.get(b"Nums").unwrap().as_array().unwrap();
    let parent_array_id = nums[1].as_reference().unwrap();
    out_of_order
        .get_object_mut(document_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("K", first_span);
    out_of_order
        .get_object_mut(first_span)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set(
            "K",
            vec![5.into(), 0.into(), 3.into(), 1.into(), 2.into(), 4.into()],
        );
    out_of_order
        .get_object_mut(parent_array_id)
        .unwrap()
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .for_each(|parent| *parent = first_span.into());
    let mut out_of_order_bytes = Vec::new();
    out_of_order.save_to(&mut out_of_order_bytes).unwrap();

    let output = assemble_output_pages(
        &[SourcePdf {
            key: "paper",
            bytes: &source,
        }],
        &[OutputPage::Imported {
            source_key: "paper",
            source_page_index: 0,
            overlay_bytes: &out_of_order_bytes,
            overlay_page_number: 1,
            display_to_source: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            clip: [0.0, 0.0, 100.0, 80.0],
        }],
    )
    .unwrap();
    let output = Document::load_mem(&output).unwrap();
    let parent_tree = tagged_output::struct_parent_tree(&output).unwrap().unwrap();
    let page = output.get_dictionary(output.get_pages()[&1]).unwrap();
    let resources = as_dict(&output, page.get(b"Resources").unwrap());
    let xobjects = as_dict(&output, resources.get(b"XObject").unwrap());
    let form_id = xobjects
        .iter()
        .find_map(|(name, value)| {
            if name.starts_with(b"SDOCXOverlay") {
                value.as_reference().ok()
            } else {
                None
            }
        })
        .unwrap();
    let key = output
        .get_object(form_id)
        .unwrap()
        .as_stream()
        .unwrap()
        .dict
        .get(b"StructParents")
        .unwrap()
        .as_i64()
        .unwrap();
    let parents = deref(&output, parent_tree[&key])
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(parents.len(), 6, "out-of-order MCIDs must not shrink slots");
    let parent_span = parents[0].as_reference().unwrap();
    assert!(
        parents
            .iter()
            .all(|parent| parent.as_reference().unwrap() == parent_span)
    );
    let root_id = output
        .get_dictionary(output.trailer.get(b"Root").unwrap().as_reference().unwrap())
        .unwrap()
        .get(b"StructTreeRoot")
        .unwrap()
        .as_reference()
        .unwrap();
    let mut mcrs = Vec::new();
    collect_mcrs(
        &output,
        output.get_dictionary(root_id).unwrap().get(b"K").unwrap(),
        &mut mcrs,
        0,
    );
    assert_eq!(
        mcrs.iter()
            .map(|mcr| mcr.get(b"MCID").unwrap().as_i64().unwrap())
            .collect::<Vec<_>>(),
        [5, 0, 3, 1, 2, 4]
    );
}

#[test]
fn malformed_resources_fail_but_absent_resources_are_created_for_overlay() {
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

    // No Resources anywhere in the tree is valid; the overlay adds its own page resources.
    let without_resources = source_without_resources();
    let output = assemble_imported_page(
        &without_resources,
        0,
        &overlay,
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 100.0, 80.0],
    )
    .unwrap();
    let output = Document::load_mem(&output).unwrap();
    let page = output.get_dictionary(output.get_pages()[&1]).unwrap();
    let resources = as_dict(&output, page.get(b"Resources").unwrap());
    assert!(resources.get(b"XObject").is_ok());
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
