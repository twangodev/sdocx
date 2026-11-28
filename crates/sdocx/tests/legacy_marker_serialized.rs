use sha2::{Digest, Sha256};

#[cfg(feature = "pdf")]
#[path = "helpers/legacy_marker_render.rs"]
mod native;
#[cfg(feature = "pdf")]
const NATIVE_FRAME: &[u8] =
    include_bytes!("fixtures/native/itest_pens/legacy-marker/serialized-host.png");

#[test]
fn synthetic_marker_parser_matches_native_model_channels() {
    let bytes = include_bytes!("assets/legacy-marker/synthetic-serialized.sdocx");
    let doc = sdocx::parse_bytes(bytes).unwrap();
    assert_eq!(doc.pages.len(), 1);
    assert_eq!(doc.pages[0].objects.len(), 1);
    assert_eq!(doc.pages[0].strokes().count(), 1);
    let stroke = doc
        .pages
        .iter()
        .flat_map(|page| page.strokes())
        .find(|stroke| {
            stroke
                .rendering
                .as_ref()
                .and_then(|r| r.pen_name.as_deref())
                == Some("com.samsung.android.sdk.pen.pen.preload.Marker")
        })
        .unwrap();
    let rendering = stroke.rendering.as_ref().unwrap();
    assert_eq!(stroke.points.len(), 204);
    assert_eq!(rendering.advanced_settings, None);
    assert_eq!(rendering.style.color_argb, None);
    assert_eq!(rendering.tool_type_raw, 2);
    assert_eq!(stroke.pen_width.to_bits(), 0x4111_de6a);
    let points: Vec<u8> = stroke
        .points
        .iter()
        .flat_map(|p| [(p.x as f32).to_le_bytes(), (p.y as f32).to_le_bytes()])
        .flatten()
        .collect();
    let floats = |values: &[f64]| {
        values
            .iter()
            .flat_map(|value| (*value as f32).to_le_bytes())
            .collect::<Vec<u8>>()
    };
    let timestamps: Vec<u8> = stroke
        .timestamps
        .iter()
        .flat_map(|value| i32::try_from(*value).unwrap().to_le_bytes())
        .collect();
    for (channel, actual, expected) in [
        (
            "points",
            points,
            "45bce4b3399b64a0eaa121214fda0ed6aa4dbb8e8db888b1fc0d1f1a768fa5f4",
        ),
        (
            "pressure",
            floats(&stroke.pressures),
            "4039d46b4f7c86035b24b07d2bfe7bb11aa853009bdd18e2a7872ef5a9ad37f9",
        ),
        (
            "timestamps",
            timestamps,
            "c3a666ad17fb6230076b651dd27ebe61d321f97c9a337a9f4a769ca98401829a",
        ),
        (
            "tilt",
            floats(&stroke.tilts),
            "e56bb1cbfb7892cb63900be7f13027444ce6bf72801106d3ac805647315a18c6",
        ),
        (
            "orientation",
            floats(&stroke.orientations),
            "751141dbf512853aa7662510b8b5f4b9cbd53213b91eead31529113a0248ba0b",
        ),
    ] {
        assert_eq!(
            format!("{:x}", Sha256::digest(actual)),
            expected,
            "{channel}"
        );
    }
}

#[cfg(feature = "pdf")]
#[test]
fn serialized_marker_without_argb_uses_native_opaque_default_width() {
    let doc = sdocx::parse_bytes(include_bytes!(
        "assets/legacy-marker/synthetic-serialized.sdocx"
    ))
    .unwrap();
    let stroke = doc.pages[0].strokes().next().unwrap();
    assert_eq!(stroke.rendering.as_ref().unwrap().style.color_argb, None);
    let prepared = sdocx::prepare_stroke(stroke, false);
    assert_eq!(prepared.opacity, 1.0);
    assert_eq!(prepared.width, 9.0);
    assert!(prepared.segment_widths.is_none());
    let mut page = doc.pages[0].clone();
    page.width = 1920;
    page.height = 1080;
    page.template = None;
    page.background = Default::default();
    page.background_color = None;
    let isolated = sdocx::Document {
        pages: vec![page],
        metadata: sdocx::DocumentMetadata::default(),
    };
    let options = sdocx::RenderOptions::default();
    let svg = sdocx::render_document_svg(&isolated, &options);
    assert!(
        svg[0].svg.contains("stroke-width=\"9.00\""),
        "{}",
        svg[0].svg
    );
    assert!(svg[0].svg.contains("stroke=\"#000000\""));
    let rgb_error = native::white_rgb_error(&svg[0].svg, NATIVE_FRAME);
    assert!(
        rgb_error < 100_000,
        "resvg/native RGB absolute error: {rgb_error}"
    );
    let pdf =
        sdocx::render_document_pdf(&isolated, &options, &sdocx::PdfOptions::default()).unwrap();
    assert_eq!(
        lopdf::Document::load_mem(&pdf).unwrap().get_pages().len(),
        1
    );
}

#[cfg(feature = "pdf")]
#[test]
fn opt_in_marker_centerline_improves_serialized_host_control_and_preserves_replay() {
    let doc = sdocx::parse_bytes(include_bytes!(
        "assets/legacy-marker/synthetic-serialized.sdocx"
    ))
    .unwrap();
    let mut page = doc.pages[0].clone();
    page.width = 1920;
    page.height = 1080;
    page.template = None;
    page.background = Default::default();
    page.background_color = None;
    let isolated = sdocx::Document {
        pages: vec![page],
        metadata: sdocx::DocumentMetadata::default(),
    };
    let baseline = sdocx::RenderOptions::default();
    let mut profiled = baseline.clone();
    profiled.legacy_marker_centerline_profile = Some(sdocx::LegacyMarkerCenterlineProfile {
        screen_width: 1920,
        screen_height: 1080,
    });
    let old = sdocx::render_document_svg(&isolated, &baseline).remove(0);
    let new = sdocx::render_document_svg(&isolated, &profiled).remove(0);
    assert_ne!(old.svg, new.svg);
    let old_error = native::white_rgb_error(&old.svg, NATIVE_FRAME);
    let new_error = native::white_rgb_error(&new.svg, NATIVE_FRAME);
    assert!(
        new_error < old_error,
        "profile error {new_error}, fallback error {old_error}"
    );
    let pdf_options = sdocx::PdfOptions::default();
    let old_pdf = sdocx::render_document_pdf(&isolated, &baseline, &pdf_options).unwrap();
    let new_pdf = sdocx::render_document_pdf(&isolated, &profiled, &pdf_options).unwrap();
    assert_ne!(old_pdf, new_pdf);
    assert_eq!(
        lopdf::Document::load_mem(&new_pdf)
            .unwrap()
            .get_pages()
            .len(),
        1
    );
    let layout = sdocx::layout_document(&isolated);
    let old_replay =
        sdocx::render_layout_page_replay_svg(&isolated, &layout, 0, &baseline).unwrap();
    let new_replay =
        sdocx::render_layout_page_replay_svg(&isolated, &layout, 0, &profiled).unwrap();
    assert_eq!(old_replay.svg, new_replay.svg);
    profiled.legacy_marker_centerline_profile = Some(sdocx::LegacyMarkerCenterlineProfile {
        screen_width: 0,
        screen_height: 1080,
    });
    assert_eq!(
        sdocx::render_document_svg(&isolated, &profiled)[0].svg,
        old.svg
    );
}
