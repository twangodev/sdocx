#![cfg(feature = "pdf")]

#[path = "support/old_pencil.rs"]
mod old_pencil;

use old_pencil::{
    ALTERNATE_ARGB, SAVED_ARGB, ZERO_ALPHA_ARGB, decode_stroke, payload_at_size,
    reflect_saved_payload_x, saved_stroke, set_saved_payload_color,
    set_saved_payload_constant_pressure, set_saved_payload_dot_delta, svg, white_page,
};
use sdocx::{PdfOptions, RenderOptions};
use sha2::{Digest, Sha256};

fn size12_stroke() -> sdocx::Stroke {
    decode_stroke(&payload_at_size(12.0))
}

fn stamp_forms(document: &lopdf::Document) -> impl Iterator<Item = (&lopdf::Stream, Vec<u8>)> {
    document
        .objects
        .values()
        .filter_map(|object| object.as_stream().ok())
        .filter_map(|stream| {
            let content = stream.decompressed_content().ok()?;
            content
                .windows(6)
                .any(|window| window == b"/T0 gs")
                .then_some((stream, content))
        })
}

fn stamp_order(content: &[u8]) -> Vec<usize> {
    std::str::from_utf8(content)
        .unwrap()
        .lines()
        .filter_map(|line| {
            line.split("/T")
                .nth(1)
                .and_then(|tile| tile.split_whitespace().next())
                .and_then(|tile| tile.parse().ok())
        })
        .collect()
}

fn verify_mask_graph(document: &lopdf::Document, root: &lopdf::Stream) -> Vec<lopdf::ObjectId> {
    let expected = [
        "3e46977cab92725d8b4b78d8492e23f73f5c9071799320544b9734e5477a6900",
        "d65fdc9aa1535c27dc1619514b92948e133924b720b67fc638c39420ea231f67",
        "3e85f3d635bc6e543e21b8a1d8bd334b774cc1587d97af7c2fc2d8772c7e8b85",
        "0c4a918dd8c665bfa5b335de3a6b63c611ac1e4d02b150c7b2770cd9bd5b5686",
        "0b3c70cda19d2ce5009bbb4ece8ec99c681c9f5b2b0ee0743cf9e0a478c7f892",
        "bf714853cc77b4316bc90d120d3008eee500ee6378963c66baf639ba3e931a02",
        "a32c2810b1cb965065c28876ebf72ba31023e2c011fe6a660ba2e577de0fb18b",
    ];
    let states = root
        .dict
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"ExtGState")
        .unwrap()
        .as_dict()
        .unwrap();
    expected
        .into_iter()
        .enumerate()
        .map(|(tile, hash)| {
            let state_id = states
                .get(format!("T{tile}").as_bytes())
                .unwrap()
                .as_reference()
                .unwrap();
            let state = document.get_object(state_id).unwrap().as_dict().unwrap();
            let soft_mask = state.get(b"SMask").unwrap().as_dict().unwrap();
            assert_eq!(
                soft_mask.get(b"S").unwrap().as_name().unwrap(),
                b"Luminosity"
            );
            let id = soft_mask.get(b"G").unwrap().as_reference().unwrap();
            let form = document.get_object(id).unwrap().as_stream().unwrap();
            assert_eq!(
                form.dict.get(b"Subtype").unwrap().as_name().unwrap(),
                b"Form"
            );
            let group = form.dict.get(b"Group").unwrap().as_dict().unwrap();
            assert_eq!(group.get(b"S").unwrap().as_name().unwrap(), b"Transparency");
            assert!(group.get(b"I").unwrap().as_bool().unwrap());
            assert_eq!(
                soft_mask.get(b"BC").unwrap().as_array().unwrap()[0]
                    .as_i64()
                    .unwrap(),
                0
            );
            let content = form.decompressed_content().unwrap();
            assert_eq!(
                format!("{:x}", Sha256::digest(&content)),
                hash,
                "tile {tile}"
            );
            assert!(content.starts_with(b"0 g 0 0 48 48 re f\n"));
            assert!(!content.windows(3).any(|w| w == b" gs"));
            id
        })
        .collect()
}

// See `migration/coverage/decisions/itpens-oldpencil-decisions.md` in the research archive
// for the separate MuPDF and PDFium pixel controls that historical replay ignores by default.
#[test]
fn direct_pdf_opt_in_is_independent_and_retains_stamp_order() {
    let plain = RenderOptions::default();
    let mut pdf = plain.clone();
    pdf.old_pencil_pdf_profile = true;
    let mut svgopt = plain.clone();
    svgopt.old_pencil_svg_profile = true;
    let d = white_page(saved_stroke(SAVED_ARGB));
    assert_eq!(svg(&d, &plain), svg(&d, &pdf));
    assert_eq!(
        sdocx::render_document_pdf(&d, &plain, &PdfOptions::default()).unwrap(),
        sdocx::render_document_pdf(&d, &svgopt, &PdfOptions::default()).unwrap()
    );
    let mut both = svgopt.clone();
    both.old_pencil_pdf_profile = true;
    let candidate = sdocx::render_document_pdf(&d, &pdf, &PdfOptions::default()).unwrap();
    assert_eq!(
        candidate,
        sdocx::render_document_pdf(&d, &both, &PdfOptions::default()).unwrap()
    );
    let parsed = lopdf::Document::load_mem(&candidate).unwrap();
    let forms: Vec<_> = parsed
        .objects
        .values()
        .filter_map(|v| v.as_stream().ok())
        .filter(|s| s.dict.get(b"Subtype").ok().and_then(|v| v.as_name().ok()) == Some(b"Form"))
        .collect();
    let tiles = forms
        .iter()
        .filter(|s| {
            s.dict
                .get(b"BBox")
                .ok()
                .and_then(|v| v.as_array().ok())
                .is_some_and(|v| {
                    v.len() == 4 && v[2].as_i64().ok() == Some(48) && v[3].as_i64().ok() == Some(48)
                })
        })
        .count();
    assert_eq!(tiles, 7);
    let tile = forms
        .iter()
        .find(|s| {
            s.dict
                .get(b"BBox")
                .ok()
                .and_then(|v| v.as_array().ok())
                .is_some_and(|v| v.len() == 4 && v[2].as_i64().ok() == Some(48))
        })
        .unwrap();
    let group = tile.dict.get(b"Group").unwrap().as_dict().unwrap();
    assert_eq!(group.get(b"S").unwrap().as_name().unwrap(), b"Transparency");
    assert!(group.get(b"I").unwrap().as_bool().unwrap());
    assert_eq!(group.get(b"CS").unwrap().as_name().unwrap(), b"DeviceGray");

    let mut roots = stamp_forms(&parsed);
    let (root, content) = roots.next().unwrap();
    assert!(roots.next().is_none());
    assert_eq!(
        root.dict.get(b"Subtype").unwrap().as_name().unwrap(),
        b"Form"
    );
    let _ = verify_mask_graph(&parsed, root);
    let root_states = root
        .dict
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"ExtGState")
        .unwrap()
        .as_dict()
        .unwrap();
    let root_state = parsed
        .get_object(root_states.get(b"T0").unwrap().as_reference().unwrap())
        .unwrap()
        .as_dict()
        .unwrap();
    assert!((root_state.get(b"ca").unwrap().as_f32().unwrap() - (128.0 / 255.0)).abs() < 0.000001);

    assert_eq!(
        stamp_order(&content),
        (0..31).map(|i| i % 7).collect::<Vec<_>>()
    );
    let mut d = white_page(saved_stroke(SAVED_ARGB));
    d.pages[0].objects = (0..3).map(|_| saved_stroke(SAVED_ARGB).into()).collect();
    let candidate = sdocx::render_document_pdf(&d, &pdf, &PdfOptions::default()).unwrap();
    let parsed = lopdf::Document::load_mem(&candidate).unwrap();
    let roots: Vec<_> = stamp_forms(&parsed).collect();
    assert_eq!(roots.len(), 2);
    let masks: std::collections::HashSet<_> = roots
        .into_iter()
        .flat_map(|(root, _)| verify_mask_graph(&parsed, root))
        .collect();
    assert_eq!(
        masks.len(),
        14,
        "each stroke retains its own seven renumbered tile masks"
    );

    let page_id = *parsed.get_pages().values().next().unwrap();
    let page_content = String::from_utf8(parsed.get_page_content(page_id).unwrap()).unwrap();
    assert!(
        page_content.lines().any(|line| line.trim() == "S"),
        "third stroke must remain visible as fallback"
    );

    let mut degenerate = saved_stroke(SAVED_ARGB);
    let point = degenerate.points[0];
    degenerate.points.fill(point);
    let d = white_page(degenerate);
    assert!(
        sdocx::render_document_pdf(&d, &plain, &PdfOptions::default()).unwrap()
            != sdocx::render_document_pdf(&d, &pdf, &PdfOptions::default()).unwrap(),
        "a multi-point stroke with no accepted moves uses the dot profile"
    );
}

#[test]
fn zero_alpha_pdf_profile_uses_transparent_stamp_states() {
    let mut options = RenderOptions::default();
    options.old_pencil_pdf_profile = true;
    let bytes = sdocx::render_document_pdf(
        &white_page(saved_stroke(ZERO_ALPHA_ARGB)),
        &options,
        &PdfOptions::default(),
    )
    .unwrap();
    let parsed = lopdf::Document::load_mem(&bytes).unwrap();
    let mut roots = stamp_forms(&parsed);
    let (root, _) = roots.next().unwrap();
    assert!(roots.next().is_none());
    let states = root
        .dict
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"ExtGState")
        .unwrap()
        .as_dict()
        .unwrap();
    for tile in 0..7 {
        let state = parsed
            .get_object(
                states
                    .get(format!("T{tile}").as_bytes())
                    .unwrap()
                    .as_reference()
                    .unwrap(),
            )
            .unwrap()
            .as_dict()
            .unwrap();
        assert_eq!(
            state.get(b"ca").unwrap().as_i64().unwrap(),
            0,
            "tile {tile}"
        );
    }
}

#[test]
fn serialized_subthreshold_dot_pdf_uses_one_native_stamp() {
    let mut payload = payload_at_size(8.0);
    set_saved_payload_color(&mut payload, ALTERNATE_ARGB);
    set_saved_payload_dot_delta(&mut payload, 2);
    set_saved_payload_constant_pressure(&mut payload, 0.5);
    let s = decode_stroke(&payload);
    let d = white_page(s);
    let mut opt = RenderOptions::default();
    opt.old_pencil_pdf_profile = true;
    let bytes = sdocx::render_document_pdf(&d, &opt, &PdfOptions::default()).unwrap();
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    let mut roots = stamp_forms(&pdf);
    let (root, content) = roots.next().unwrap();
    assert!(roots.next().is_none());
    let _ = verify_mask_graph(&pdf, root);
    assert_eq!(stamp_order(&content), [0]);
}

#[test]
fn size12_profile_is_exact_and_bounded() {
    let mut options = RenderOptions::default();
    options.old_pencil_pdf_profile = true;
    let document = white_page(size12_stroke());
    let fallback_bytes =
        sdocx::render_document_pdf(&document, &RenderOptions::default(), &PdfOptions::default())
            .unwrap();
    assert_ne!(
        sdocx::render_document_pdf(&document, &options, &PdfOptions::default()).unwrap(),
        fallback_bytes
    );
    let mut reflected = payload_at_size(5.0);
    set_saved_payload_color(&mut reflected, ALTERNATE_ARGB);
    reflect_saved_payload_x(&mut reflected);
    for payload in [
        payload_at_size(3.0),
        payload_at_size(5.0),
        reflected,
        payload_at_size(7.25),
        payload_at_size(12.0_f32.next_down()),
        payload_at_size(12.0_f32.next_up()),
    ] {
        let d = white_page(decode_stroke(&payload));
        assert_eq!(
            sdocx::render_document_pdf(&d, &options, &PdfOptions::default()).unwrap(),
            sdocx::render_document_pdf(&d, &RenderOptions::default(), &PdfOptions::default())
                .unwrap()
        );
    }
    let mut many = document.clone();
    many.pages[0].objects = vec![size12_stroke().into(); 3];
    let bytes = sdocx::render_document_pdf(&many, &options, &PdfOptions::default()).unwrap();
    let parsed = lopdf::Document::load_mem(&bytes).unwrap();
    let roots = stamp_forms(&parsed).count();
    assert_eq!(roots, 2);
    let page_id = *parsed.get_pages().values().next().unwrap();
    let operations = lopdf::content::Content::decode(&parsed.get_page_content(page_id).unwrap())
        .unwrap()
        .operations;
    let fallback = lopdf::Document::load_mem(&fallback_bytes).unwrap();
    let page_id = *fallback.get_pages().values().next().unwrap();
    let expected = lopdf::content::Content::decode(&fallback.get_page_content(page_id).unwrap())
        .unwrap()
        .operations;
    let last_path = |ops: &[lopdf::content::Operation]| {
        let end = ops.iter().rposition(|op| op.operator == "S").unwrap();
        let start = ops[..end]
            .iter()
            .rposition(|op| op.operator == "m")
            .unwrap();
        format!("{:?}", &ops[start..=end])
    };
    assert_eq!(
        last_path(&operations),
        last_path(&expected),
        "third stroke uses the same fallback path"
    );
    let mut rejected = size12_stroke();
    let neighbor = f32::from_bits(12.0_f32.to_bits() - 1);
    rejected.pen_width = neighbor;
    let style = &mut rejected.rendering.as_mut().unwrap().style;
    style.pen_size = Some(neighbor);
    style.fixed_width = Some(neighbor);
    let mut preceded = document.clone();
    preceded.pages[0].objects = vec![
        rejected.into(),
        size12_stroke().into(),
        size12_stroke().into(),
    ];
    let parsed = lopdf::Document::load_mem(
        &sdocx::render_document_pdf(&preceded, &options, &PdfOptions::default()).unwrap(),
    )
    .unwrap();
    let roots = stamp_forms(&parsed).count();
    assert_eq!(
        roots, 2,
        "rejected size does not consume the profile budget"
    );
}

fn size12_visible_dot() -> sdocx::Stroke {
    let mut payload = payload_at_size(12.0);
    set_saved_payload_dot_delta(&mut payload, 2);
    set_saved_payload_constant_pressure(&mut payload, 0.0);
    decode_stroke(&payload)
}

#[test]
fn size12_visible_dot_decoded_channels_match_native_getters() {
    let stroke = size12_visible_dot();
    let mut channels = Vec::new();
    for point in &stroke.points {
        channels.extend_from_slice(&(point.x as f32).to_le_bytes());
        channels.extend_from_slice(&(point.y as f32).to_le_bytes());
    }
    for value in &stroke.pressures {
        channels.extend_from_slice(&(*value as f32).to_le_bytes());
    }
    for value in &stroke.timestamps {
        channels.extend_from_slice(&(*value as i32).to_le_bytes());
    }
    for value in stroke.tilts.iter().chain(&stroke.orientations) {
        channels.extend_from_slice(&(*value as f32).to_le_bytes());
    }
    assert_eq!(
        format!("{:x}", Sha256::digest(&channels)),
        "949587d51f87dc662ab585ec0ebe1b6ff811ae986ffc83facb97cede5007db96"
    );
}

#[test]
fn size12_dot_falls_back_without_consuming_stamp_budget() {
    let dot = size12_visible_dot();
    let mut options = RenderOptions::default();
    options.old_pencil_pdf_profile = true;
    let document = white_page(dot.clone());
    assert_eq!(
        sdocx::render_document_pdf(&document, &options, &PdfOptions::default()).unwrap(),
        sdocx::render_document_pdf(&document, &RenderOptions::default(), &PdfOptions::default())
            .unwrap()
    );
    let mut many = document;
    many.pages[0].objects = vec![dot.into(), size12_stroke().into(), size12_stroke().into()];
    let parsed = lopdf::Document::load_mem(
        &sdocx::render_document_pdf(&many, &options, &PdfOptions::default()).unwrap(),
    )
    .unwrap();
    let roots = stamp_forms(&parsed).count();
    assert_eq!(roots, 2);
}

#[test]
fn edge_crossing_pdf_rejections_consume_point_work_budget() {
    let mut edge = size12_stroke();
    let min_x = edge
        .points
        .iter()
        .map(|p| p.x)
        .fold(f64::INFINITY, f64::min);
    for point in &mut edge.points {
        point.x -= min_x;
    }
    let edge_document = white_page(edge.clone());
    let plain_svg = svg(&edge_document, &RenderOptions::default());
    let mut svg_options = RenderOptions::default();
    svg_options.old_pencil_svg_profile = true;
    let profile_svg = svg(&edge_document, &svg_options);
    assert!(!plain_svg.contains("crispEdges"));
    assert!(
        profile_svg.contains("crispEdges"),
        "edge stroke must pass shared preparation"
    );
    let crossing_stamp = profile_svg
        .split("transform=\"matrix(")
        .skip(1)
        .any(|part| {
            let Some((matrix, rest)) = part.split_once(')') else {
                return false;
            };
            let values: Vec<_> = matrix
                .split(',')
                .filter_map(|value| value.parse::<f64>().ok())
                .collect();
            values.len() == 6
                && values[0] > 0.0
                && values[4] < 0.0
                && rest
                    .split_once("</g>")
                    .is_some_and(|(group, _)| group.contains("<use"))
        });
    assert!(
        crossing_stamp,
        "a sampled stamp must extend past the left page edge"
    );
    let valid = size12_stroke();
    assert_eq!(edge.points.len(), 204);
    let mut options = RenderOptions::default();
    options.old_pencil_pdf_profile = true;
    for (attempts, expected_roots) in [(39, 1), (40, 0)] {
        let mut document = white_page(valid.clone());
        document.pages[0].objects = vec![edge.clone().into(); attempts];
        document.pages[0].objects.push(valid.clone().into());
        let parsed = lopdf::Document::load_mem(
            &sdocx::render_document_pdf(&document, &options, &PdfOptions::default()).unwrap(),
        )
        .unwrap();
        let roots = stamp_forms(&parsed).count();
        assert_eq!(
            roots, expected_roots,
            "after {attempts} rejected edge strokes"
        );
    }
}
