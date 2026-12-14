use super::{defaultpen_stroke, float_stream_sha256, stroke};
use crate::ink::{
    InkRenderContext, InkSupport, defaultpen, prepare_stroke, prepare_stroke_for_context,
};
use crate::stroke_paint;

#[test]
fn defaultpen_redraw_returns_and_full_native_vectors_match_fixture() {
    let input = stroke(&[
        (0., 0.),
        (10., 0.),
        (20., 0.),
        (30., 10.),
        (40., 0.),
        (60., 20.),
    ]);
    let ink = defaultpen::saved_with_boundaries(&input.points, 10., 1, 0).unwrap();
    assert_eq!(ink.redraw_ends, [0, 0, 7, 7]);
    assert_eq!(ink.terminal_start, 7);
    assert_eq!(ink.points.len(), 22);
    assert_eq!(
        float_stream_sha256(ink.points.into_iter().flatten()),
        "f8e51cae6084037bb2e43610c395ed27d8cbbdc10fcb8621aa8ea37fd48bc728"
    );
}

#[test]
fn defaultpen_missing_public_color_keeps_native_geometry_and_theme_paint() {
    let mut stroke = defaultpen_stroke();
    let colored_stroke = stroke.clone();
    let colored =
        prepare_stroke_for_context(&colored_stroke, false, InkRenderContext::CanonicalPage);
    stroke.color = None;
    stroke.rendering.as_mut().unwrap().style.color_argb = None;
    for dark_mode in [false, true] {
        let ordinary_paint = stroke_paint(&stroke, dark_mode);
        let prepared =
            prepare_stroke_for_context(&stroke, dark_mode, InkRenderContext::CanonicalPage);
        assert_eq!(prepared.support, InkSupport::Reconstructed);
        assert_eq!(prepared.points, colored.points);
        assert_eq!(prepared.dot_radii, colored.dot_radii);
        assert_eq!(prepared.ordered_disk_replay, colored.ordered_disk_replay);
        assert_eq!(prepared.color, ordinary_paint.color);
        assert_eq!(prepared.opacity, 1.0);
    }
}

#[test]
fn defaultpen_admission_matches_native_default_size_tools_and_clamps() {
    for (tool, size, native_stream) in [
        (
            1,
            Some(0.),
            "8d28db7434b0129352ae9faf2e344db51af1b72d3a72cf92f7bdae2bd3b505db",
        ),
        (
            1,
            Some(0.1),
            "8d28db7434b0129352ae9faf2e344db51af1b72d3a72cf92f7bdae2bd3b505db",
        ),
        (
            1,
            Some(1000.),
            "82e2ce46cca29b3072db159500dba7f08c9b0fd2e3fb16e9933a9ab2b079c4b6",
        ),
        (
            1,
            Some(800.),
            "82e2ce46cca29b3072db159500dba7f08c9b0fd2e3fb16e9933a9ab2b079c4b6",
        ),
        (
            1,
            None,
            "8d28db7434b0129352ae9faf2e344db51af1b72d3a72cf92f7bdae2bd3b505db",
        ),
        (
            0,
            Some(10.),
            "a3196f40f93b27aa656049afd0b4f50297b5cd278ad3e38d31fd62224824cb92",
        ),
        (
            1,
            Some(10.),
            "671037a8ed962d44401b86915e7a6361cd185db1491eff9e571c53a5c29e2475",
        ),
        (
            2,
            Some(10.),
            "a3196f40f93b27aa656049afd0b4f50297b5cd278ad3e38d31fd62224824cb92",
        ),
        (
            3,
            Some(10.),
            "a3196f40f93b27aa656049afd0b4f50297b5cd278ad3e38d31fd62224824cb92",
        ),
    ] {
        let mut input = defaultpen_stroke();
        let rendering = input.rendering.as_mut().unwrap();
        rendering.tool_type_raw = tool;
        rendering.style.pen_size = size;
        let prepared = prepare_stroke_for_context(&input, false, InkRenderContext::CanonicalPage);
        assert!(prepared.ordered_disk_replay.is_some());
        let radii = prepared.dot_radii.as_ref().unwrap();
        assert_eq!(prepared.points.len(), radii.len());
        let stream = prepared
            .points
            .iter()
            .zip(radii)
            .flat_map(|(p, r)| [p.x as f32, p.y as f32, *r as f32]);
        assert_eq!(
            float_stream_sha256(stream),
            native_stream,
            "tool {tool}, size {size:?}"
        );
    }
    let mut unsupported = defaultpen_stroke();
    unsupported.rendering.as_mut().unwrap().tool_type_raw = 5;
    assert!(
        prepare_stroke_for_context(&unsupported, false, InkRenderContext::CanonicalPage)
            .ordered_disk_replay
            .is_none()
    );
}

#[test]
fn defaultpen_canonical_profile_keeps_ordered_native_disks_and_ignores_alpha() {
    let input = defaultpen_stroke();
    assert!(prepare_stroke(&input, false).ordered_disk_replay.is_none());
    let prepared = prepare_stroke_for_context(&input, false, InkRenderContext::CanonicalPage);
    assert_eq!(prepared.color, "#336699");
    assert_eq!(prepared.opacity, 1.0);
    assert_eq!(
        prepared.ordered_disk_replay.as_ref().unwrap().redraw_ends,
        vec![0, 0]
    );
    assert_eq!(
        prepared
            .ordered_disk_replay
            .as_ref()
            .unwrap()
            .terminal_start,
        0
    );
    assert_eq!(
        prepared.ordered_disk_replay.as_ref().unwrap().terminal_part,
        4
    );
    assert_eq!(prepared.dot_radii.as_ref().unwrap().len(), 11);
    assert!(
        prepared
            .dot_radii
            .as_ref()
            .unwrap()
            .iter()
            .all(|radius| *radius == 5.5)
    );
    assert_eq!(prepared.support, InkSupport::Reconstructed);

    let mut unsupported = input.clone();
    unsupported
        .rendering
        .as_mut()
        .unwrap()
        .properties
        .top_layer_pen = true;
    assert!(
        prepare_stroke_for_context(&unsupported, false, InkRenderContext::CanonicalPage)
            .ordered_disk_replay
            .is_none()
    );
    let mut unsupported = input.clone();
    unsupported
        .rendering
        .as_mut()
        .unwrap()
        .properties
        .compressed = false;
    assert!(
        prepare_stroke_for_context(&unsupported, false, InkRenderContext::CanonicalPage)
            .ordered_disk_replay
            .is_some()
    );
    for setting in [None, Some(""), Some("4;"), Some("nonsense")] {
        for tool in 1..=3 {
            for curve in [false, true] {
                let mut accepted = input.clone();
                let rendering = accepted.rendering.as_mut().unwrap();
                rendering.advanced_settings = setting.map(str::to_owned);
                rendering.tool_type_raw = tool;
                rendering.properties.compressed = curve;
                assert!(
                    prepare_stroke_for_context(&accepted, false, InkRenderContext::CanonicalPage)
                        .ordered_disk_replay
                        .is_some(),
                    "DefaultPen source profile: setting={setting:?}, tool={tool}, curve={curve}"
                );
            }
        }
    }
    for (source_size, expected_radius) in [(0.0, 1.5), (0.1, 1.5), (10.0, 5.5), (1000.0, 400.5)] {
        let mut source_sized = input.clone();
        source_sized.rendering.as_mut().unwrap().style.pen_size = Some(source_size);
        let prepared =
            prepare_stroke_for_context(&source_sized, false, InkRenderContext::CanonicalPage);
        assert!(prepared.ordered_disk_replay.is_some());
        assert!(
            prepared
                .dot_radii
                .as_ref()
                .unwrap()
                .iter()
                .all(|radius| *radius == expected_radius)
        );
    }
}
