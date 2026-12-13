//! Paired scene transport controls for the fixed-resolution Pencil2 hypothesis.
use crate::ink::pencil2::device_raster;
use crate::render::{
    RenderOptions, RenderedPage, RenderedScene, render_document_svg,
    vector::{
        FinishedRetainedScene, Image, Paint, Rectangle, Scene, Styled, Svg, ViewBox, color_hex,
    },
};
use crate::{BoundingBox, Color, Document, Page, Stroke};

fn png(image: &[[u8; 4]]) -> Vec<u8> {
    let rgba: Vec<_> = image
        .iter()
        .flat_map(|&[r, g, b, a]| {
            let straight = |v: u8| {
                if a == 0 {
                    0
                } else {
                    ((u32::from(v) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
                }
            };
            [straight(r), straight(g), straight(b), a]
        })
        .collect();
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 192, 192);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&rgba)
            .unwrap();
    }
    bytes
}

fn scene(image: &[[u8; 4]], background: Option<Color>) -> RenderedScene {
    let mut scene = Scene::new(
        Svg::new()
            .width(192)
            .height(192)
            .view_box(ViewBox::unrounded(0., 0., 192., 192.)),
    );
    scene.retain_native_paint();
    if let Some(color) = background {
        scene.push(
            Rectangle::new()
                .width(192)
                .height(192)
                .fill(Paint::from_hex(&color_hex(&color))),
        );
    }
    scene.push(
        Image::embedded(&png(image), "image/png")
            .width(192)
            .height(192)
            .stretched()
            .pixelated(),
    );
    let FinishedRetainedScene {
        svg,
        text,
        ink,
        text_error,
    } = scene.finish_retained();
    RenderedScene {
        page: RenderedPage::new(0, 192, 192, svg),
        text,
        ink,
        text_error,
    }
}

fn raster(svg: &str) -> Vec<[u8; 4]> {
    let tree = resvg::usvg::Tree::from_str(svg, &Default::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(192, 192).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    pixmap.data().as_chunks::<4>().0.to_vec()
}

fn assert_pdf_transport(scene: &RenderedScene) {
    let mut options = crate::PdfOptions::default();
    options.dpi = 72.;
    let direct = crate::pdf::render_native_scene_pdf_for_test(scene, &options).unwrap();
    let from_svg =
        crate::render_svg_pages_pdf(std::slice::from_ref(&scene.page), &options).unwrap();
    for bytes in [&direct, &from_svg] {
        let pdf = lopdf::Document::load_mem(bytes).unwrap();
        assert!(
            pdf.objects
                .values()
                .any(|object| object.as_stream().is_ok_and(|stream| {
                    stream
                        .dict
                        .get(b"Subtype")
                        .is_ok_and(|value| value.as_name().is_ok_and(|name| name == b"Image"))
                }))
        );
    }
}

fn native_colored_on_white() -> Vec<[u8; 4]> {
    let bytes =
        include_bytes!("../../../tests/fixtures/native/render_pens/pencil2-colored-white.png");
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let frame = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(
        (frame.width, frame.height, frame.color_type),
        (192, 192, png::ColorType::Rgba)
    );
    pixels.as_chunks::<4>().0.to_vec()
}

fn rgba_error(actual: &[[u8; 4]], expected: &[[u8; 4]]) -> u64 {
    assert_eq!(actual.len(), expected.len());
    actual
        .iter()
        .flatten()
        .zip(expected.iter().flatten())
        .map(|(&a, &b)| u64::from(a.abs_diff(b)))
        .sum()
}

#[test]
fn pencil2_colored_transport_preserves_native_white_composite() {
    let records = device_raster::records(include_bytes!(
        "../../../tests/fixtures/native/ink_pencils/colored.vbo"
    ));
    let expected = native_colored_on_white();
    let transparent = device_raster::render(&records, device_raster::Context::default()).unwrap();
    let white = Color {
        r: 255,
        g: 255,
        b: 255,
    };
    let composited = scene(&transparent, Some(white));
    assert!(rgba_error(&raster(&composited.page.svg), &expected) <= 68);
    assert_pdf_transport(&composited);

    let backdrop = vec![[255; 4]; 192 * 192];
    let opaque = device_raster::render_with_backdrop(
        &records,
        device_raster::Context::default(),
        Some(&backdrop),
    )
    .unwrap();
    let seeded = scene(&opaque, None);
    assert_eq!(rgba_error(&raster(&seeded.page.svg), &expected), 0);
    assert_pdf_transport(&seeded);
}

#[test]
fn pencil2_mixed_order_matches_native_transparent_and_paper_transport() {
    use sha2::{Digest, Sha256};
    let mut records = device_raster::records(include_bytes!(
        "../../../tests/fixtures/native/render_pens/pencil2-mixed-stamps.bin"
    ));
    let backdrop = vec![[64, 32, 96, 255]; 192 * 192];
    let digest = |pixels: &[[u8; 4]]| format!("{:x}", Sha256::digest(pixels.as_flattened()));
    for (reverse, transparent_digest, paper_digest, max_error) in [
        (
            false,
            "bd9671a70eba918fd32e638f012894958aba4546712518313814ea839df38d9d",
            "7f38c47ee1376ee3d68559b1fc8a34c485bd79563316b4cb61c3bbd551e80a7a",
            268,
        ),
        (
            true,
            "cec6def996569dd6eb2216bd33a7aa544e500834220d53493acfa1315d80f52e",
            "bc641f729350f31f769752f3b062369093e4bc39b631a721fa1daa1ddd78b149",
            255,
        ),
    ] {
        if reverse {
            records.reverse();
        }
        let transparent =
            device_raster::render(&records, device_raster::Context::default()).unwrap();
        let clear_scene = scene(&transparent, None);
        assert_eq!(digest(&raster(&clear_scene.page.svg)), transparent_digest);
        assert_pdf_transport(&clear_scene);
        let opaque = device_raster::render_with_backdrop(
            &records,
            device_raster::Context::default(),
            Some(&backdrop),
        )
        .unwrap();
        let seeded = scene(&opaque, None);
        let expected = raster(&seeded.page.svg);
        assert_eq!(digest(&expected), paper_digest);
        assert_pdf_transport(&seeded);
        let composited = scene(
            &transparent,
            Some(Color {
                r: 64,
                g: 32,
                b: 96,
            }),
        );
        assert!(rgba_error(&raster(&composited.page.svg), &expected) <= max_error);
    }
}

#[test]
fn pencil2_colored_generic_svg_and_direct_pdf_baseline() {
    let stroke = Stroke {
        points: vec![
            crate::Point { x: 0., y: 192. },
            crate::Point { x: 10., y: 192. },
            crate::Point { x: 20., y: 192. },
            crate::Point { x: 30., y: 182. },
        ],
        pressures: vec![0.5; 4],
        tilts: vec![0.; 4],
        orientations: vec![0.; 4],
        timestamps: vec![10, 20, 30, 40],
        color: Some(Color {
            r: 0x33,
            g: 0x66,
            b: 0x99,
        }),
        pen_width: 2.,
        rendering: Some(crate::StrokeRendering {
            metadata: None,
            pen_name: Some("com.samsung.android.sdk.pen.pen.preload.Pencil2".into()),
            advanced_settings: Some("14;".into()),
            tool_type_raw: 2,
            properties: crate::StrokeProperties {
                compressed: true,
                stylus_channels: true,
                replay_only: false,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: false,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            },
            style: crate::StrokeStyle {
                pen_size: Some(2.),
                color_argb: Some(0x80336699),
                size_level: Some(0),
                stroke_type_raw: Some(0),
                color_type_raw: Some(0),
                ..Default::default()
            },
        }),
        bbox: BoundingBox::default(),
    };
    let document = Document {
        pages: vec![Page {
            uuid: "pencil2".into(),
            width: 192,
            height: 192,
            objects: vec![stroke.into()],
            background_color: Some(Color {
                r: 255,
                g: 255,
                b: 255,
            }),
            content_bbox: BoundingBox::default(),
            template: None,
            background: Default::default(),
        }],
        metadata: Default::default(),
    };
    let options = RenderOptions::default();
    let rendered = render_document_svg(&document, &options).remove(0);
    let native = native_colored_on_white();
    let errors = rgba_error(&raster(&rendered.svg), &native);
    let baseline = 4_135;
    assert!(
        errors <= baseline,
        "generic colored white SVG/native error {errors:?} exceeds retained baseline {baseline}"
    );
    let mut pdf_options = crate::PdfOptions::default();
    pdf_options.dpi = 72.;
    let bytes = crate::render_document_pdf(&document, &options, &pdf_options).unwrap();
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    let page = pdf.get_pages()[&1];
    let ops = lopdf::content::Content::decode(&pdf.get_page_content(page).unwrap()).unwrap();
    assert!(
        ops.operations
            .iter()
            .any(|op| matches!(op.operator.as_str(), "S" | "f" | "f*" | "Do"))
    );
}
