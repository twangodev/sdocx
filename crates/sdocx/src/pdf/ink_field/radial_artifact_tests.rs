use super::*;

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

fn captured_radial_records(bytes: &[u8], scale: f32) -> Vec<PdfRadialRecord> {
    assert_eq!(bytes.len(), 25 * 9 * 4, "unexpected captured VBO size");
    let records = bytes
        .as_chunks::<36>()
        .0
        .iter()
        .map(|record| {
            let mut values = [0.0_f32; 9];
            for (index, value) in values.iter_mut().enumerate() {
                let start = index * 4;
                *value = f32::from_le_bytes(record[start..start + 4].try_into().unwrap());
            }
            values[0] *= scale;
            values[1] *= scale;
            values[2] *= scale;
            values[3] *= scale;
            values
        })
        .collect::<Vec<_>>();
    assert!(records.iter().flatten().all(|value| value.is_finite()));
    records
}

fn radial_bounds(records: &[PdfRadialRecord]) -> BoundingBox {
    let (x_min, y_min, x_max, y_max) = records.iter().fold(
        (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ),
        |(x_min, y_min, x_max, y_max), record| {
            let cx = f64::from(record[0]);
            let cy = f64::from(record[1]);
            let rx = f64::from(record[2]);
            let ry = f64::from(record[3]);
            (
                x_min.min(cx - rx),
                y_min.min(cy - ry),
                x_max.max(cx + rx),
                y_max.max(cy + ry),
            )
        },
    );
    BoundingBox {
        x_min: x_min - 0.001,
        y_min: y_min - 0.001,
        x_max: x_max + 0.001,
        y_max: y_max + 0.001,
    }
}

fn gl_up_records_to_svg_down(
    records: &[PdfRadialRecord],
    page_height: f32,
) -> Vec<PdfRadialRecord> {
    records
        .iter()
        .map(|record| {
            let mut converted = *record;
            converted[1] = page_height - record[1];
            converted
        })
        .collect()
}

#[test]
fn captured_gl_y_conversion_uses_full_page_height() {
    let records = [
        [12.0, 7.0, 2.0, 3.0, 0.1, 1.0, 0.2, 0.4, 0.6],
        [18.0, 13.0, 1.0, 2.0, 0.1, 1.0, 0.6, 0.4, 0.2],
    ];
    let local_bounds = radial_bounds(&records);
    assert_ne!(local_bounds.y_min + local_bounds.y_max, 96.0);
    let converted = gl_up_records_to_svg_down(&records, 96.0);
    assert_eq!(converted[0][1], 89.0);
    assert_eq!(converted[1][1], 83.0);
    assert_ne!(
        converted[0][1],
        (local_bounds.y_min + local_bounds.y_max) as f32 - 7.0
    );
    let converted_bounds = radial_bounds(&converted);
    assert!(converted_bounds.y_min > 80.0 && converted_bounds.y_max < 96.0);
}

#[test]
fn native_mask_page_to_field_matrix_handles_translated_asymmetric_bounds() {
    let bounds = BoundingBox {
        x_min: 11.125,
        y_min: 68.25,
        x_max: 24.875,
        y_max: 83.75,
    };
    let [a, b, c, d, e, f] = native_mask_image_to_field_matrix(bounds).unwrap();
    assert_ne!(e, 0.0);
    assert_ne!(f, 0.0);
    for (page_x, page_y_down) in [(13.5, 70.25), (18.75, 76.5), (22.25, 81.125)] {
        // PDF image coordinates have their origin at the lower left;
        // captured source records use page y-down coordinates.
        let image_x = page_x / 128.0;
        let image_y = 1.0 - page_y_down / 96.0;
        let mapped_x = a * image_x + c * image_y + e;
        let mapped_y = b * image_x + d * image_y + f;
        let source_x = (page_x - bounds.x_min) / (bounds.x_max - bounds.x_min);
        let source_y = 1.0 - (page_y_down - bounds.y_min) / (bounds.y_max - bounds.y_min);
        assert!((mapped_x - source_x).abs() < 1e-12);
        assert!((mapped_y - source_y).abs() < 1e-12);
    }
}

#[test]
fn native_mask_pdf_rows_reverse_captured_gl_rows_once() {
    let gl_bottom_up = [1, 2, 3, 4, 5, 6];
    assert_eq!(reverse_r8_rows(&gl_bottom_up, 3, 2), [4, 5, 6, 1, 2, 3]);
}

fn reverse_r8_rows(samples: &[u8], width: usize, height: usize) -> Vec<u8> {
    assert_eq!(samples.len(), width * height);
    let mut output = Vec::with_capacity(samples.len());
    for row in (0..height).rev() {
        let start = row * width;
        output.extend_from_slice(&samples[start..start + width]);
    }
    output
}

fn radial_color_and_mask_resources(document: &Document) -> (&Dictionary, &Dictionary) {
    let mut fields = document
        .objects
        .values()
        .filter_map(|object| object.as_stream().ok())
        .filter_map(|stream| stream.dict.get(b"Resources").ok()?.as_dict().ok())
        .filter(|resources| {
            resources
                .get(b"Shading")
                .and_then(Object::as_dict)
                .is_ok_and(|shadings| shadings.has(b"C"))
        });
    let field = fields.next().expect("radial color Form");
    assert!(fields.next().is_none(), "expected one radial color Form");
    let states = field.get(b"ExtGState").unwrap().as_dict().unwrap();
    let state_id = states.get(b"GS").unwrap().as_reference().unwrap();
    let state = document.get_dictionary(state_id).unwrap();
    let mask = state.get(b"SMask").unwrap().as_dict().unwrap();
    assert_eq!(mask.get(b"S").unwrap().as_name().unwrap(), b"Luminosity");
    let form_id = mask.get(b"G").unwrap().as_reference().unwrap();
    let form = document.get_object(form_id).unwrap().as_stream().unwrap();
    assert_eq!(
        form.dict.get(b"Subtype").unwrap().as_name().unwrap(),
        b"Form"
    );
    let group = form.dict.get(b"Group").unwrap().as_dict().unwrap();
    assert_eq!(group.get(b"CS").unwrap().as_name().unwrap(), b"DeviceGray");
    (
        field,
        form.dict.get(b"Resources").unwrap().as_dict().unwrap(),
    )
}

fn shading_program(document: &Document, resources: &Dictionary, name: &[u8]) -> Vec<u8> {
    let shadings = resources.get(b"Shading").unwrap().as_dict().unwrap();
    let shading = document.get_dict_in_dict(shadings, name).unwrap();
    let function_id = shading.get(b"Function").unwrap().as_reference().unwrap();
    let function = document
        .get_object(function_id)
        .unwrap()
        .as_stream()
        .unwrap();
    assert_eq!(
        function
            .dict
            .get(b"FunctionType")
            .unwrap()
            .as_i64()
            .unwrap(),
        4
    );
    function.get_plain_content().unwrap()
}

#[test]
fn native_r8_mask_and_quantized_programs_preserve_pdf_transport() {
    use std::io::Read;

    let vbo = include_bytes!("../../../tests/fixtures/native/core_pdf/inkpen2-max-mask-stamps.vbo");
    assert_eq!(
        sha256_hex(vbo),
        "570044bb059690f865cfa6f4f99c8ba7801573144242ee0913654973b0d0e987"
    );
    for (scale, compressed, red_hash) in [
        (
            1,
            include_bytes!("../../../tests/fixtures/native/core_pdf/inkpen2-max-mask-1x.r8.zlib")
                .as_slice(),
            "7ff59dcffdd336788dc8d593cc53b7322b696b53ba40f0ab5d675289c0ed384d",
        ),
        (
            2,
            include_bytes!("../../../tests/fixtures/native/core_pdf/inkpen2-max-mask-2x.r8.zlib")
                .as_slice(),
            "dcaf44f051076e15fea37f9570e80d7d2f4cf4caeb25c4d6c92de7d8817f71b1",
        ),
        (
            4,
            include_bytes!("../../../tests/fixtures/native/core_pdf/inkpen2-max-mask-4x.r8.zlib")
                .as_slice(),
            "9f5d52cb075dfed666e1ca1f0c32bfff2d52c4688045e90fc877ff7aed8906e6",
        ),
    ] {
        let mut native_m = Vec::new();
        flate2::read::ZlibDecoder::new(compressed)
            .read_to_end(&mut native_m)
            .unwrap();
        assert_eq!(native_m.len(), 128 * 96);
        assert_eq!(sha256_hex(&native_m), red_hash);
        let pdf_mask = reverse_r8_rows(&native_m, 128, 96);
        assert_eq!(reverse_r8_rows(&pdf_mask, 128, 96), native_m);
        let records = gl_up_records_to_svg_down(&captured_radial_records(vbo, scale as f32), 96.0);
        let bounds = radial_bounds(&records);
        let bounds_array = [bounds.x_min, bounds.y_min, bounds.x_max, bounds.y_max];
        for alpha in [128_u8, 255] {
            let saved_alpha = f32::from(alpha) / 255.0;
            let baseline = radial::compile(
                &records,
                bounds_array,
                saved_alpha,
                PdfRadialCoverage::EnhancedMax,
            )
            .unwrap();
            let quantized = radial::compile_per_draw_rgba8_for_test(
                &records,
                bounds_array,
                saved_alpha,
                PdfRadialCoverage::EnhancedMax,
            )
            .unwrap();
            assert_eq!(baseline.mask, quantized.mask);
            let marker = 0x4950_5141_0000_0001;
            let field = PdfInkField::radial(
                marker,
                &records,
                saved_alpha,
                PdfRadialCoverage::EnhancedMax,
                bounds,
            );
            let fields = [field];
            let source = marker_pdf_with_bounds(marker, false, bounds, 128.0, 96.0, saved_alpha);
            let baseline_pdf = replace_markers(&source, &fields).unwrap();
            let quantized_pdf = replace_markers_per_draw_rgba8_for_test(&source, &fields).unwrap();
            let native_pdf = replace_markers_with_mask_for_test(
                &source,
                &fields,
                RadialMaskOverride::NativeGrayImage(pdf_mask.clone()),
            )
            .unwrap();
            let opaque_pdf =
                replace_markers_with_mask_for_test(&source, &fields, RadialMaskOverride::Opaque)
                    .unwrap();
            for (bytes, rgb_program, mask_program) in [
                (&baseline_pdf, &baseline.rgb, Some(baseline.mask.as_slice())),
                (
                    &quantized_pdf,
                    &quantized.rgb,
                    Some(quantized.mask.as_slice()),
                ),
                (&native_pdf, &baseline.rgb, None),
                (&opaque_pdf, &baseline.rgb, Some(b"{ 1 }".as_slice())),
            ] {
                let document = Document::load_mem(bytes).unwrap();
                assert_eq!(document.get_pages().len(), 1);
                let images: Vec<_> = document
                    .objects
                    .values()
                    .filter_map(|object| object.as_stream().ok())
                    .filter(|stream| {
                        stream
                            .dict
                            .get(b"Subtype")
                            .and_then(Object::as_name)
                            .is_ok_and(|name| name == b"Image")
                    })
                    .collect();
                let (color_resources, mask_resources) = radial_color_and_mask_resources(&document);
                assert_eq!(
                    shading_program(&document, color_resources, b"C"),
                    *rgb_program
                );
                if let Some(expected) = mask_program {
                    assert!(images.is_empty());
                    assert_eq!(shading_program(&document, mask_resources, b"M"), expected);
                } else {
                    assert_eq!(images.len(), 1);
                    let xobjects = mask_resources.get(b"XObject").unwrap().as_dict().unwrap();
                    let image_id = xobjects.get(b"M").unwrap().as_reference().unwrap();
                    let image = document.get_object(image_id).unwrap().as_stream().unwrap();
                    assert_eq!(image.dict.get(b"Width").unwrap().as_i64().unwrap(), 128);
                    assert_eq!(image.dict.get(b"Height").unwrap().as_i64().unwrap(), 96);
                    assert_eq!(
                        image.dict.get(b"ColorSpace").unwrap().as_name().unwrap(),
                        b"DeviceGray"
                    );
                    assert_eq!(
                        image
                            .dict
                            .get(b"BitsPerComponent")
                            .unwrap()
                            .as_i64()
                            .unwrap(),
                        8
                    );
                    let decoded = image.decompressed_content().unwrap();
                    assert_eq!(decoded, pdf_mask);
                }
            }
        }
    }
}
