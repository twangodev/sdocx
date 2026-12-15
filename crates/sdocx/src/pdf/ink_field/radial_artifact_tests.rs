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

fn radial_color_and_mask_form(document: &Document) -> (&Dictionary, &Stream) {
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
    (field, form)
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

fn assert_calculator_mask_pdf(bytes: &[u8], rgb: &[u8], mask: &[u8]) {
    let document = Document::load_mem(bytes).unwrap();
    assert_eq!(document.get_pages().len(), 1);
    let (color_resources, mask_form) = radial_color_and_mask_form(&document);
    let mask_resources = mask_form.dict.get(b"Resources").unwrap().as_dict().unwrap();
    assert_eq!(image_count(&document), 0);
    assert_eq!(shading_program(&document, color_resources, b"C"), rgb);
    assert_eq!(shading_program(&document, mask_resources, b"M"), mask);
}

fn assert_native_mask_mapping(form: &Stream, bounds: BoundingBox) {
    let content = form.get_plain_content().unwrap();
    let operators: Vec<_> = std::str::from_utf8(&content)
        .unwrap()
        .split_whitespace()
        .collect();
    let [a, b, c, d, e, f, "cm", "/M", "Do"] = operators.as_slice() else {
        panic!("expected the native image to be mapped into the mask Form: {operators:?}");
    };
    let [a, b, c, d, e, f] = [a, b, c, d, e, f].map(|value| value.parse::<f64>().unwrap());
    let width = bounds.x_max - bounds.x_min;
    let height = bounds.y_max - bounds.y_min;
    for (field_x, field_y_down) in [(0.2, 0.3), (0.5, 0.5), (0.7, 0.8)] {
        let image_x = (bounds.x_min + field_x * width) / 128.0;
        let image_y = 1.0 - (bounds.y_min + field_y_down * height) / 96.0;
        assert!((a * image_x + c * image_y + e - field_x).abs() < 2e-9);
        assert!((b * image_x + d * image_y + f - (1.0 - field_y_down)).abs() < 2e-9);
    }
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
        // The native GL capture stores rows bottom-up, PDF stores them top-down.
        let mut pdf_mask = native_m;
        pdf_mask.as_chunks_mut::<128>().0.reverse();
        let records = gl_up_records_to_svg_down(&captured_radial_records(vbo, scale as f32), 96.0);
        let bounds = radial_bounds(&records);
        let bounds_array = [bounds.x_min, bounds.y_min, bounds.x_max, bounds.y_max];
        let saved_alpha = if scale == 2 { 1.0 } else { 128.0 / 255.0 };
        let mode = PdfRadialCoverage::EnhancedMax;
        let baseline = radial::compile(&records, bounds_array, saved_alpha, mode).unwrap();
        let marker = 0x4950_5141_0000_0001;
        let fields = [PdfInkField::radial(
            marker,
            &records,
            saved_alpha,
            mode,
            bounds,
        )];
        let source = marker_pdf_with_bounds(marker, bounds, 128.0, 96.0, saved_alpha);
        let native_pdf = replace_markers_with_mask_for_test(
            &source,
            &fields,
            RadialMaskOverride::NativeGrayImage(pdf_mask.clone()),
        )
        .unwrap();
        let document = Document::load_mem(&native_pdf).unwrap();
        assert_eq!(document.get_pages().len(), 1);
        assert_eq!(image_count(&document), 1);
        let (color_resources, mask_form) = radial_color_and_mask_form(&document);
        assert_eq!(
            shading_program(&document, color_resources, b"C"),
            baseline.rgb
        );
        let resources = mask_form.dict.get(b"Resources").unwrap().as_dict().unwrap();
        let xobjects = resources.get(b"XObject").unwrap().as_dict().unwrap();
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
        assert!(
            image.decompressed_content().unwrap() == pdf_mask,
            "PDF mask differs from native pixels at {scale}x, alpha {saved_alpha}"
        );
        assert_native_mask_mapping(mask_form, bounds);

        // These overrides use the same Form and resource graph at every scale.
        if scale == 1 {
            let quantized =
                radial::compile_per_draw_rgba8_for_test(&records, bounds_array, saved_alpha, mode)
                    .unwrap();
            assert_eq!(baseline.mask, quantized.mask);
            let baseline_pdf = replace_markers(&source, &fields).unwrap();
            assert_calculator_mask_pdf(&baseline_pdf, &baseline.rgb, &baseline.mask);
            let quantized_pdf = replace_markers_per_draw_rgba8_for_test(&source, &fields).unwrap();
            assert_calculator_mask_pdf(&quantized_pdf, &quantized.rgb, &quantized.mask);
            let opaque_pdf =
                replace_markers_with_mask_for_test(&source, &fields, RadialMaskOverride::Opaque)
                    .unwrap();
            assert_calculator_mask_pdf(&opaque_pdf, &baseline.rgb, b"{ 1 }");

            let direct_mode = PdfRadialCoverage::DirectSourceOver;
            let direct = radial::compile(&records, bounds_array, saved_alpha, direct_mode).unwrap();
            let direct_source = marker_pdf_with_bounds(marker, bounds, 128.0, 96.0, 1.0);
            let direct_field =
                PdfInkField::radial(marker, &records, saved_alpha, direct_mode, bounds);
            let direct_pdf = replace_markers(&direct_source, &[direct_field]).unwrap();
            assert_calculator_mask_pdf(&direct_pdf, &direct.rgb, &direct.mask);
        }
    }
}
