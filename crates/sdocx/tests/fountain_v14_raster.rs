#![cfg(feature = "render")]

use sdocx::{
    InkRasterCanvas, InkRasterContext, InkRasterError, InkRasterOrigin, InkRasterProfile, Stroke,
};
use sha2::{Digest, Sha256};

fn saved_stroke() -> Stroke {
    let document = sdocx::parse_bytes(include_bytes!(
        "fixtures/native/itest_pens/fountain-v14.sdocx"
    ))
    .unwrap();
    document.pages[0].strokes().nth(3).unwrap().clone()
}

#[derive(Clone, Copy)]
enum NativeCapture {
    Enhanced,
    Direct,
    Clipped,
}

impl NativeCapture {
    fn viewports(self, scale: u32) -> Vec<[i32; 2]> {
        let (cx, cy, right, bottom) = if scale == 1 {
            (889, 1403, 860, 1376)
        } else {
            (905, 1419, 892, 1408)
        };
        match self {
            Self::Enhanced => vec![[cx, cy]],
            Self::Direct => vec![[cx, cy], [924, 1440], [0, 0]],
            Self::Clipped => vec![
                [924, cy],
                [right, cy],
                [cx, 1440],
                [cx, bottom],
                [924, 1440],
                [right, 1440],
                [924, bottom],
                [right, bottom],
                [0, 0],
            ],
        }
    }

    fn colors(self) -> &'static [u32] {
        match self {
            Self::Clipped => &[0xff000000, 0x8044aaee],
            Self::Enhanced | Self::Direct => &[0xff000000, 0x8044aaee, 0x00c04020],
        }
    }

    fn profile(self, source_origin: [i32; 2], paint_argb: u32) -> InkRasterProfile {
        match self {
            Self::Direct => InkRasterProfile::FountainPenV14DirectHost {
                source_origin,
                paint_argb,
            },
            Self::Enhanced | Self::Clipped => InkRasterProfile::FountainPenV14Host {
                source_origin,
                paint_argb,
            },
        }
    }
}

fn assert_opaque_exports(canvas: &InkRasterCanvas) {
    let page = canvas.rendered_page(0).unwrap();
    let tree = resvg::usvg::Tree::from_str(&page.svg, &resvg::usvg::Options::default()).unwrap();
    let mut image = resvg::tiny_skia::Pixmap::new(64, 64).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut image.as_mut(),
    );
    assert_eq!(image.data(), canvas.pixels().as_flattened());
    canvas.to_png().unwrap();
    #[cfg(feature = "pdf")]
    {
        let mut options = sdocx::PdfOptions::default();
        options.dpi = 72.;
        sdocx::render_svg_pages_pdf(&[page], &options).unwrap();
        canvas.to_pdf(&options).unwrap();
    }
}

fn assert_native_frame_sequences(capture: NativeCapture, native_digests: [&str; 4]) {
    let stroke = saved_stroke();
    let checker = (0..64)
        .rev()
        .flat_map(|y| {
            (0..64).map(move |x| {
                if (x / 3 + y / 5) % 2 == 0 {
                    [220, 190, 160, 255]
                } else {
                    [64, 32, 96, 128]
                }
            })
        })
        .collect();
    let backgrounds = [vec![[0; 4]; 64 * 64], vec![[255; 4]; 64 * 64], checker];
    let projections = [
        (InkRasterOrigin::TopLeft, 1),
        (InkRasterOrigin::TopLeft, 2),
        (InkRasterOrigin::BottomLeft, 1),
        (InkRasterOrigin::BottomLeft, 2),
    ];
    for ((origin, scale), expected) in projections.into_iter().zip(native_digests) {
        let context = InkRasterContext {
            width: 64,
            height: 64,
            pixels_per_unit: scale,
            origin,
        };
        let mut digest = Sha256::new();
        for viewport in capture.viewports(scale) {
            for &color in capture.colors() {
                for prior in &backgrounds {
                    let mut canvas = InkRasterCanvas::from_pixels(context, prior.clone()).unwrap();
                    canvas
                        .paint(&stroke, capture.profile(viewport, color))
                        .unwrap();
                    if viewport == [0, 0]
                        || (color >> 24 == 0 && !matches!(capture, NativeCapture::Direct))
                    {
                        assert_eq!(canvas.pixels(), prior);
                    }
                    digest.update(canvas.pixels().as_flattened());
                    if canvas.pixels().iter().all(|p| p[3] == 255) {
                        assert_opaque_exports(&canvas);
                    }
                }
            }
        }
        assert_eq!(
            format!("{:x}", digest.finalize()),
            expected,
            "{origin:?} at {scale}x"
        );
    }
}

#[test]
fn unchanged_saved_stroke_matches_native_masks_rgb_and_public_exports() {
    assert_native_frame_sequences(
        NativeCapture::Enhanced,
        [
            "4091584b9d91d2d7e2758fcbff6d3b80f4794b3bddbd86e80cf62e2cdae6a984",
            "f7938e2424626811cf06518497200270bdd9b6065c18008d3e680f46a3853879",
            "f5d1feaf72dc7b1c7419d0a8afd2b9286a0931961d3d8270f57d854f26e797b8",
            "0a1b568c88c0ee63d1f22208a0d3b9b80d96ddc5ed745720f60cc80309fa5cb5",
        ],
    );
}

#[test]
fn persisted_native_drawing_direct_paint_matches_public_canvas() {
    assert_native_frame_sequences(
        NativeCapture::Direct,
        [
            "8ac3d169288b4cfa3982a85bba813d5a2d342e08b9a1354ad1bbc4a5b72abbef",
            "2d8d9cbdeb3ae7c8ea96c1a2c0aabf99e4379c425e29be5eedfbe8f294c7817c",
            "340b9c24c21d8379b475033b9cc280112a1ee97f7412cdd37bd4359592417186",
            "971594c34d7ee76de0287dd89cdcf78136f5fe2d9fd4b46e772adf63d3be06a4",
        ],
    );
}

#[test]
fn viewport_edges_corners_and_outside_match_every_native_frame() {
    assert_native_frame_sequences(
        NativeCapture::Clipped,
        [
            "2427096f3061aa6321b3faa53cfeb0d15627c8a659193797f015e9aa5e2e8bd5",
            "a3559c87485f2f518b0f502bf84dfb946e0a6bbd1130f82dd2e462dc226aca76",
            "0fa269b1b1bad461eb4af33d0708c9db9b8b0e6234d425f81db8b47dbc4bb98a",
            "89287fbdf44a6a77bcb6444524e7efe0cf8af661cb59014167f560892e9d9257",
        ],
    );
}

#[test]
fn public_vector_scale_option_serializes_the_native_resampled_centers() {
    let stroke = saved_stroke();
    let document = sdocx::Document {
        pages: vec![sdocx::Page {
            uuid: "fountain-native-source".into(),
            width: 1024,
            height: 1536,
            content_bbox: stroke.bbox,
            background_color: None,
            template: None,
            background: Default::default(),
            objects: vec![stroke.into()],
        }],
        metadata: Default::default(),
    };
    for (scale, count, digest) in [
        (
            1,
            24,
            "dd58f812f8286890a28de3f60e0a330a19938dd9934b359dbff8e789495c9156",
        ),
        (
            2,
            49,
            "6d7576687eb61317f821576d3bcc68f1cf4883f7d452a6170a13c6b39b2dbb49",
        ),
    ] {
        let mut options = sdocx::RenderOptions::default();
        options.fountain_v14_output_scale_profile = Some(sdocx::FountainV14OutputScaleProfile {
            pixels_per_page_unit: scale as f32,
        });
        let page = sdocx::render_document_svg(&document, &options).remove(0);
        let xml = roxmltree::Document::parse(&page.svg).unwrap();
        let centers: Vec<_> = xml
            .descendants()
            .filter_map(|node| node.attribute("transform"))
            .filter_map(|text| {
                text.strip_prefix("matrix(")
                    .and_then(|v| v.strip_suffix(')'))
            })
            .filter_map(|text| {
                let values: Vec<f64> = text.split(',').map(|v| v.parse().unwrap()).collect();
                let [_, _, _, _, x, y] = values.as_slice() else {
                    return None;
                };
                ((*x > 900.) && (*y > 1400.)).then_some([*x, *y])
            })
            .collect();
        assert_eq!(centers.len(), count);
        let mut coordinates = Sha256::new();
        for [x, y] in centers {
            coordinates.update(x.to_le_bytes());
            coordinates.update(y.to_le_bytes());
        }
        assert_eq!(
            format!("{:x}", coordinates.finalize()),
            digest,
            "scale {scale}"
        );
    }
}

#[test]
fn unsupported_saved_settings_contexts_and_failed_submissions_are_atomic() {
    let stroke = saved_stroke();
    let context = InkRasterContext {
        width: 64,
        height: 64,
        pixels_per_unit: 1,
        origin: InkRasterOrigin::TopLeft,
    };
    let profile = NativeCapture::Enhanced.profile([889, 1403], 0xff000000);
    let mut canvas = InkRasterCanvas::new(context, [255; 4]).unwrap();
    let prior = canvas.pixels().to_vec();
    assert!(matches!(
        canvas.paint(
            &stroke,
            InkRasterProfile::FountainPenV14Host {
                source_origin: [i32::MIN, 0],
                paint_argb: 0xff000000,
            }
        ),
        Err(InkRasterError::InvalidContext)
    ));
    assert_eq!(canvas.pixels(), prior);
    let mut unsupported = stroke.clone();
    unsupported
        .rendering
        .as_mut()
        .unwrap()
        .properties
        .fixed_opacity = true;
    assert!(matches!(
        canvas.paint(&unsupported, profile),
        Err(InkRasterError::UnsupportedStroke(_))
    ));
    assert_eq!(canvas.pixels(), prior);
    let mut unsupported = stroke.clone();
    unsupported.rendering.as_mut().unwrap().style.dash_offset = Some(1.);
    assert!(matches!(
        canvas.paint(&unsupported, profile),
        Err(InkRasterError::UnsupportedStroke(_))
    ));
    assert_eq!(canvas.pixels(), prior);
    for _ in 0..256 {
        canvas.paint(&stroke, profile).unwrap();
    }
    let painted = canvas.pixels().to_vec();
    assert!(matches!(
        canvas.paint(&stroke, profile),
        Err(InkRasterError::WorkLimit)
    ));
    assert_eq!(canvas.pixels(), painted);
}
