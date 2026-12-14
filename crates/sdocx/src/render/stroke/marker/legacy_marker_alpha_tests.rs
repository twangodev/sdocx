use super::super::{ObjectPlacement, StrokeRenderer};
use super::legacy_marker_vector::{
    fixtures::{BEND, STRAIGHT, marker_stroke, native_frame_png},
    native_frame::native_rgba,
};
use crate::render::{
    RenderOptions, RenderTheme,
    vector::{Scene, Svg},
};

#[test]
fn legacy_marker_argb_alpha_survives_svg_and_pdf() {
    for (points, size, alpha, native, bounds) in [
        (
            &STRAIGHT,
            12.,
            128,
            native_frame_png!("straight"),
            (208, 39534, 179),
        ),
        (
            &BEND,
            12.,
            128,
            native_frame_png!("bend"),
            (248, 48983, 179),
        ),
        (
            &STRAIGHT,
            12.,
            64,
            native_frame_png!("alpha40"),
            (208, 24584, 115),
        ),
        (
            &STRAIGHT,
            12.,
            1,
            native_frame_png!("alpha01"),
            (180, 9828, 52),
        ),
        (
            &STRAIGHT,
            12.,
            200,
            native_frame_png!("alphac8"),
            (208, 56418, 251),
        ),
        (
            &STRAIGHT,
            2.,
            128,
            native_frame_png!("size2"),
            (10, 1850, 104),
        ),
        (
            &STRAIGHT,
            3.,
            128,
            native_frame_png!("size3"),
            (16, 2969, 128),
        ),
        (
            &STRAIGHT,
            6.,
            128,
            native_frame_png!("size6"),
            (53, 10367, 128),
        ),
        (
            &STRAIGHT,
            24.,
            128,
            native_frame_png!("size24"),
            (758, 144762, 181),
        ),
        (
            &STRAIGHT,
            48.,
            128,
            native_frame_png!("size48"),
            (1403, 298130, 180),
        ),
    ] {
        let mut stroke = marker_stroke(points, 2, size, alpha);
        stroke.pressures = [0.35_f32, 0.55, 0.75, 0.65].map(f64::from).to_vec();
        stroke.timestamps = vec![0, 8, 16, 24];
        stroke.tilts = [0.1_f32, 0.15, 0.2, 0.25].map(f64::from).to_vec();
        stroke.orientations = [0.0_f32, 0.2, 0.4, 0.6].map(f64::from).to_vec();
        let mut scene = Scene::new(Svg::new().width(1920).height(1080));
        let options = RenderOptions::default();
        let renderer =
            StrokeRenderer::new(RenderTheme::for_canvas(false), [1920, 1080], None, &options);
        renderer
            .budgets
            .simplebrush_remaining_stamps
            .set(usize::MAX);
        renderer.budgets.montblanc_remaining_patches.set(usize::MAX);
        renderer.render(
            &mut scene,
            &stroke,
            ObjectPlacement::Native,
            None,
            &mut crate::ink::calligraphy::CalligraphySession::new(),
        );
        let svg = scene.finish();
        let expected_alpha = f64::from(alpha) / 255.0;
        assert!(
            svg.contains(&format!("opacity=\"{expected_alpha}\"")),
            "{svg}"
        );
        let page = crate::RenderedPage::new(0, 1920, 1080, svg.clone());
        let pdf = crate::render_svg_pages_pdf(&[page], &crate::PdfOptions::default()).unwrap();
        let doc = lopdf::Document::load_mem(&pdf).unwrap();
        let has_alpha = doc
            .objects
            .values()
            .filter_map(|o| o.as_dict().ok())
            .any(|d| {
                [b"ca".as_slice(), b"CA".as_slice()].iter().any(|key| {
                    d.get(key)
                        .ok()
                        .and_then(|v| v.as_float().ok())
                        .is_some_and(|v| (f64::from(v) - expected_alpha).abs() < 0.00001)
                })
            });
        assert!(
            has_alpha,
            "points {points:?}, size {size}, alpha {alpha}: PDF has no expected alpha state"
        );
        let tree = resvg::usvg::Tree::from_str(&svg, &Default::default()).unwrap();
        let mut pix = resvg::tiny_skia::Pixmap::new(1920, 1080).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pix.as_mut(),
        );
        let expected = native_rgba(native, 1920, 1080);
        let mut n = 0;
        let mut sum = 0u64;
        let mut max = 0;
        for (a, b) in pix
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(expected.as_chunks::<4>().0)
        {
            if a != b {
                n += 1;
            }
            for i in 0..4 {
                let d = a[i].abs_diff(b[i]);
                sum += u64::from(d);
                max = max.max(d);
            }
        }
        let (max_different_pixels, max_absolute_sum, max_channel) = bounds;
        assert!(
            n <= max_different_pixels && sum <= max_absolute_sum && max <= max_channel,
            "points {points:?}, size {size}, alpha {alpha}: {n} pixels, sum {sum}, max {max}"
        );
    }
}
