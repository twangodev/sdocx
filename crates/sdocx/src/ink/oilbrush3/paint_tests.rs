use crate::{InkRasterCanvas, InkRasterContext, InkRasterOrigin, Point};
use sha2::{Digest, Sha256};

const MASK: &[u8] = include_bytes!("../../../tests/fixtures/native/ink_brush/oilbrush3-mask.r8");
const DEPTH: &[u8] = include_bytes!("../../../tests/fixtures/native/ink_brush/oilbrush3-depth.r8");

fn canvas(background: [u8; 4]) -> InkRasterCanvas {
    InkRasterCanvas::new(
        InkRasterContext {
            width: 1920,
            height: 1080,
            pixels_per_unit: 1,
            origin: InkRasterOrigin::TopLeft,
        },
        background,
    )
    .unwrap()
}

#[test]
fn oilbrush3_public_canvas_rejections_preserve_pixels_and_budget() {
    let stroke = super::tests::saved_stroke();
    let mut canvas = canvas([0; 4]);
    let mut malformed = stroke.clone();
    malformed.pressures.pop();
    let mut oversized = stroke.clone();
    oversized.points.resize(4097, stroke.points[0]);
    let mut oversized_channel = stroke.clone();
    oversized_channel.pressures.resize(4097, 0.5);
    let mut out_of_page = stroke.clone();
    out_of_page.points[0].x = -1.0;
    let mut nonfinite = stroke.clone();
    nonfinite.points[0].y = f64::NAN;
    let mut long = stroke.clone();
    long.points[1].x = 1900.0;
    for rejected in [
        &malformed,
        &oversized,
        &oversized_channel,
        &out_of_page,
        &nonfinite,
        &long,
    ] {
        assert!(
            canvas
                .paint_oilbrush3_cold_host(rejected, MASK, DEPTH)
                .is_err()
        );
        assert!(canvas.pixels().iter().all(|pixel| *pixel == [0; 4]));
    }
    let mut wrong_mask = MASK.to_vec();
    wrong_mask[0] ^= 1;
    let mut wrong_depth = DEPTH.to_vec();
    wrong_depth[0] ^= 1;
    for _ in 0..31 {
        assert!(
            canvas
                .paint_oilbrush3_cold_host(&stroke, &wrong_mask, DEPTH)
                .is_err()
        );
    }
    assert!(
        canvas
            .paint_oilbrush3_cold_host(&stroke, MASK, &wrong_depth)
            .is_err()
    );
    assert!(canvas.pixels().iter().all(|pixel| *pixel == [0; 4]));
    canvas
        .paint_oilbrush3_cold_host(&stroke, MASK, DEPTH)
        .unwrap();
    assert!(canvas.pixels().iter().any(|pixel| *pixel != [0; 4]));
}

#[test]
fn cold_and_opaque_canvases_match_native_frames() {
    let saved = super::tests::saved_stroke();
    let mut fresh = saved.clone();
    fresh.points = [(600., 420.), (608., 429.), (619., 423.), (631., 436.)]
        .map(|(x, y)| Point { x, y })
        .to_vec();
    for (stroke, opaque, expected) in [
        (
            &saved,
            false,
            "455bdd8d33e73c5c06d36a37cfe4f8b151b837eafef8cbd76bfdcd39f4f41ed2",
        ),
        (
            &fresh,
            false,
            "90f7dd672ca5b9c48840e74299cbf159ea05279f68c57aa69586a690535ea94d",
        ),
        (
            &saved,
            true,
            "d006a678b4390d826e7f541be5ca3ccc5541fc659a5e17ee6548cf233a0f64f3",
        ),
        (
            &fresh,
            true,
            "49c0dd30df94340e23ea0a5d6a773e639b81bbce3b032b3f0dcbbda0b5a78ce0",
        ),
    ] {
        let mut page = canvas(if opaque { [41, 83, 127, 255] } else { [0; 4] });
        if opaque {
            page.paint_oilbrush3_opaque_host(stroke, MASK, DEPTH)
                .unwrap();
        } else {
            page.paint_oilbrush3_cold_host(stroke, MASK, DEPTH).unwrap();
        }
        let mut digest = Sha256::new();
        for row in page.pixels().rchunks_exact(1920) {
            digest.update(row.as_flattened());
        }
        assert_eq!(format!("{:x}", digest.finalize()), expected);
        let before = page.pixels().to_vec();
        let result = if opaque {
            page.paint_oilbrush3_opaque_host(stroke, MASK, DEPTH)
        } else {
            page.paint_oilbrush3_cold_host(stroke, MASK, DEPTH)
        };
        assert!(result.is_err());
        assert_eq!(page.pixels(), before);
        #[cfg(feature = "pdf")]
        {
            let svg = page.rendered_page(0).unwrap();
            if opaque {
                let tree = resvg::usvg::Tree::from_str(&svg.svg, &Default::default()).unwrap();
                let mut pix = resvg::tiny_skia::Pixmap::new(1920, 1080).unwrap();
                resvg::render(
                    &tree,
                    resvg::tiny_skia::Transform::identity(),
                    &mut pix.as_mut(),
                );
                assert_eq!(pix.data(), page.pixels().as_flattened());
            }
            let options = crate::PdfOptions::default();
            page.to_pdf(&options).unwrap();
            crate::render_svg_pages_pdf(&[svg], &options).unwrap();
        }
    }
}
