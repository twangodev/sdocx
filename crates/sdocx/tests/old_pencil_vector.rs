#![cfg(feature = "render")]

#[path = "support/old_pencil.rs"]
mod old_pencil;

use old_pencil::{
    ALTERNATE_ARGB, SAVED_ARGB, ZERO_ALPHA_ARGB, decode_stroke, payload_at_size,
    reflect_saved_payload_x, saved_payload, saved_point_deltas_mut, saved_stroke,
    set_saved_payload_color, set_saved_payload_constant_pressure, set_saved_payload_dot_delta, svg,
    white_page,
};
use sdocx::{Document, RenderOptions, Stroke, StrokeStyle};

const BLUE: [u8; 4] = [51, 102, 153, 255];
const BROWN: [u8; 4] = [76, 51, 26, 255];
const SLATE: [u8; 4] = [38, 64, 89, 255];
const TRANSPARENT: [u8; 4] = [0; 4];

#[derive(Clone, Copy)]
struct NativeFrame {
    background: [u8; 4],
    crop: Option<([usize; 2], &'static [u8])>,
}

impl NativeFrame {
    fn backdrop(background: [u8; 4]) -> Self {
        Self {
            background,
            crop: None,
        }
    }

    fn crop(background: [u8; 4], origin: [usize; 2], png: &'static [u8]) -> Self {
        Self {
            background,
            crop: Some((origin, png)),
        }
    }

    fn pixels(self) -> Vec<u8> {
        let mut scanline = [204u8, 38, 89, 255].repeat(16);
        scanline.extend(self.background.repeat(1904));
        let mut pixels = scanline.repeat(1080);
        if let Some(([x, y], png)) = self.crop {
            let mut reader = png::Decoder::new(std::io::Cursor::new(png))
                .read_info()
                .unwrap();
            let mut crop = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut crop).unwrap();
            assert_eq!(info.color_type, png::ColorType::Rgba);
            assert_eq!(info.bit_depth, png::BitDepth::Eight);
            let width = info.width as usize;
            assert!(x + width <= 1920 && y + info.height as usize <= 1080);
            for (row, source) in crop[..info.buffer_size()]
                .chunks_exact(width * 4)
                .enumerate()
            {
                let start = ((y + row) * 1920 + x) * 4;
                pixels[start..start + source.len()].copy_from_slice(source);
            }
        }
        pixels
    }
}

struct FrameDifference {
    painted_pixels: usize,
    differing_pixels: usize,
    total: [u64; 4],
    maximum: [u8; 4],
}

impl FrameDifference {
    fn rgb_error(&self) -> u64 {
        self.total[..3].iter().sum()
    }

    fn max_rgb_error(&self) -> u8 {
        *self.maximum[..3].iter().max().unwrap()
    }
}

fn compare_native(
    source: &str,
    start: &str,
    scale: usize,
    prior: &[u8],
    native: &[u8],
) -> FrameDifference {
    let body = &source[source.find(start).unwrap()..source.rfind("</svg>").unwrap()];
    let transported = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="1920" height="1080"><g transform="translate(0 1080) scale(1 -1) scale({scale})">{body}</g></svg>"#
    );
    let tree = resvg::usvg::Tree::from_str(&transported, &Default::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(1920, 1080).unwrap();
    pixmap.data_mut().copy_from_slice(prior);
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    assert_eq!(pixmap.data().len(), native.len());
    let mut difference = FrameDifference {
        painted_pixels: 0,
        differing_pixels: 0,
        total: [0; 4],
        maximum: [0; 4],
    };
    let row_bytes = pixmap.width() as usize * 4;
    for ((paint, reference), before) in pixmap
        .data()
        .chunks(row_bytes)
        .zip(native.chunks(row_bytes))
        .zip(prior.chunks(row_bytes))
    {
        if paint == before && reference == before {
            continue;
        }
        for ((actual, expected), background) in paint
            .as_chunks::<4>()
            .0
            .iter()
            .zip(reference.as_chunks::<4>().0)
            .zip(before.as_chunks::<4>().0)
        {
            difference.painted_pixels +=
                usize::from(actual != background || expected != background);
            difference.differing_pixels += usize::from(actual != expected);
            for i in 0..4 {
                let delta = actual[i].abs_diff(expected[i]);
                difference.total[i] += u64::from(delta);
                difference.maximum[i] = difference.maximum[i].max(delta);
            }
        }
    }
    difference
}

#[test]
fn bounds_and_page_budget_fail_closed() {
    let mut foreign = saved_stroke(SAVED_ARGB);
    foreign.rendering.as_mut().unwrap().pen_name = Some("other".into());
    assert_pencil_fallback(&white_page(foreign), "unrelated pen name");
    let mut narrow = white_page(saved_stroke(SAVED_ARGB));
    narrow.pages[0].width = 1919;
    assert_pencil_fallback(&narrow, ("page width", narrow.pages[0].width));

    let mut opt = RenderOptions::default();
    opt.old_pencil_svg_profile = true;
    let plain = RenderOptions::default();
    for value in [f64::NAN, 1e38] {
        let mut bad = saved_stroke(SAVED_ARGB);
        bad.points[0].x = value;
        assert_pencil_fallback(&white_page(bad), ("point x", value));
    }
    let mut long = saved_stroke(SAVED_ARGB);
    long.points = vec![
        sdocx::Point { x: 1.0, y: 1.0 },
        sdocx::Point { x: 1919.0, y: 1.0 },
    ];
    long.pressures = vec![0.5; 2];
    long.timestamps = vec![0; 2];
    long.tilts = vec![0.0; 2];
    long.orientations = vec![0.0; 2];
    let d = white_page(long);
    assert_eq!(svg(&d, &opt), svg(&d, &plain));
    let mut d = white_page(saved_stroke(SAVED_ARGB));
    d.pages[0].objects = (0..17).map(|_| saved_stroke(SAVED_ARGB).into()).collect();
    let output = svg(&d, &opt);
    let one = svg(&white_page(saved_stroke(SAVED_ARGB)), &opt);
    let n = one.matches("shape-rendering=\"crispEdges\"").count();
    assert!(n > 0);
    assert_eq!(
        output.matches("shape-rendering=\"crispEdges\"").count(),
        16 * n
    );
}
#[test]
fn rejected_attempts_consume_source_budget() {
    let mut opt = RenderOptions::default();
    opt.old_pencil_svg_profile = true;
    let mut attempted = saved_stroke(SAVED_ARGB);
    let p = attempted.points[0];
    attempted.points = vec![p; 4096];
    attempted.pressures = vec![0.5; 4096];
    attempted.tilts = vec![0.0; 4096];
    attempted.orientations = vec![0.0; 4096];
    attempted.timestamps = vec![0; 4096];
    attempted.pressures[4095] = f64::NAN;
    let mut d = white_page(saved_stroke(SAVED_ARGB));
    d.pages[0].objects = vec![
        attempted.clone().into(),
        attempted.into(),
        saved_stroke(SAVED_ARGB).into(),
    ];
    assert!(!svg(&d, &opt).contains("crispEdges"));
}
#[test]
fn unrelated_large_stroke_does_not_consume_pencil_work_budget() {
    let mut other = saved_stroke(SAVED_ARGB);
    other.rendering.as_mut().unwrap().pen_name = Some("unrelated".into());
    let point = other.points[0];
    other.points = vec![point; 9000];
    other.pressures = vec![0.5; 9000];
    other.tilts = vec![0.0; 9000];
    other.orientations = vec![0.0; 9000];
    other.timestamps = vec![0; 9000];
    let mut d = white_page(saved_stroke(SAVED_ARGB));
    d.pages[0].objects = vec![other.into(), saved_stroke(SAVED_ARGB).into()];
    let mut opt = RenderOptions::default();
    opt.old_pencil_svg_profile = true;
    assert!(svg(&d, &opt).contains("crispEdges"));
}

#[test]
fn synthetic_serialized_alternate_color_tracks_native_frame() {
    let pre = NativeFrame::backdrop(BLUE).pixels();
    let expected = NativeFrame::crop(
        BLUE,
        [113, 848],
        include_bytes!(
            "fixtures/native/itest_pens/old_pencil/serialized-pencil-color-alt-post.png"
        ),
    );
    let source = profiled_svg(&white_page(saved_stroke(ALTERNATE_ARGB)));
    let difference = compare_native(&source, "<defs", 1, &pre, &expected.pixels());
    assert_eq!(
        (
            difference.painted_pixels,
            difference.rgb_error(),
            difference.max_rgb_error()
        ),
        (417, 598, 2)
    );
}

#[test]
fn synthetic_serialized_sizes_svg_track_native() {
    let cases = [
        (
            8.0,
            false,
            SAVED_ARGB,
            NativeFrame::crop(
                BLUE,
                [113, 848],
                include_bytes!("fixtures/native/itest_pens/old_pencil/serialized8-post.png"),
            ),
            (367, 384),
        ),
        (
            8.0,
            true,
            SAVED_ARGB,
            NativeFrame::crop(
                BLUE,
                [130, 848],
                include_bytes!("fixtures/native/itest_pens/old_pencil/serialized8-reflect-1.png"),
            ),
            (355, 411),
        ),
        (
            5.0,
            false,
            SAVED_ARGB,
            NativeFrame::crop(
                BROWN,
                [114, 849],
                include_bytes!("fixtures/native/itest_pens/old_pencil/serialized5-plain-1.png"),
            ),
            (224, 357),
        ),
        (
            5.0,
            true,
            ALTERNATE_ARGB,
            NativeFrame::crop(
                SLATE,
                [131, 849],
                include_bytes!("fixtures/native/itest_pens/old_pencil/serialized5-reflect-1.png"),
            ),
            (228, 295),
        ),
    ];
    let blue_prior = NativeFrame::backdrop(BLUE).pixels();
    for (size, reflected, argb, post, expected) in cases {
        let mut payload = payload_at_size(size);
        set_saved_payload_color(&mut payload, argb);
        if reflected {
            reflect_saved_payload_x(&mut payload);
        }
        let stroke = decode_stroke(&payload);
        assert_eq!(stroke.pen_width, size);
        let source = profiled_svg(&white_page(stroke));
        assert!(source.contains("crispEdges"));
        let backdrop;
        let prior = if post.background == BLUE {
            &blue_prior
        } else {
            backdrop = NativeFrame::backdrop(post.background).pixels();
            &backdrop
        };
        let difference = compare_native(&source, "<defs", 1, prior, &post.pixels());
        assert_eq!(
            (difference.painted_pixels, difference.rgb_error()),
            expected,
            "size {size}, reflected {reflected}"
        );
    }
}

#[test]
fn synthetic_serialized_unobserved_size_uses_fallback() {
    for size in [
        f32::from_bits(3.0_f32.to_bits() - 1),
        f32::from_bits(12.0_f32.to_bits() + 1),
        f32::NAN,
        -1.0,
    ] {
        let mut s = saved_stroke(SAVED_ARGB);
        s.pen_width = size;
        let style = &mut s.rendering.as_mut().unwrap().style;
        style.pen_size = Some(size);
        style.fixed_width = Some(size);
        let d = white_page(s);
        let plain = RenderOptions::default();
        let mut opt = plain.clone();
        opt.old_pencil_svg_profile = true;
        assert_eq!(svg(&d, &plain), svg(&d, &opt), "size {size:?}");
    }
}

fn stretch_saved_payload_x(payload: &mut [u8]) {
    for delta in saved_point_deltas_mut(payload) {
        let x = u16::from_le_bytes([delta[0], delta[1]]);
        let doubled = (x & 0x8000) | ((x & 0x7fff) * 2);
        delta[..2].copy_from_slice(&doubled.to_le_bytes());
    }
}

#[test]
fn serialized_interval_svg_tracks_native() {
    type Case = (
        f32,
        bool,
        bool,
        NativeFrame,
        NativeFrame,
        [(usize, u64, u8, u64, u8); 2],
    );
    let cases: [Case; 7] = [
        (
            3.0,
            false,
            false,
            NativeFrame::crop(
                BROWN,
                [115, 850],
                include_bytes!("fixtures/native/itest_pens/old_pencil/interval-3_plain-1.png"),
            ),
            NativeFrame::crop(
                BROWN,
                [230, 620],
                include_bytes!("fixtures/native/itest_pens/old_pencil/interval-3_plain-2.png"),
            ),
            [(131, 209, 2, 12528, 152), (533, 829, 2, 66555, 190)],
        ),
        (
            3.0,
            true,
            false,
            NativeFrame::crop(
                SLATE,
                [132, 850],
                include_bytes!("fixtures/native/itest_pens/old_pencil/interval-3_reflect-1.png"),
            ),
            NativeFrame::crop(
                SLATE,
                [264, 620],
                include_bytes!("fixtures/native/itest_pens/old_pencil/interval-3_reflect-2.png"),
            ),
            [(132, 171, 2, 15164, 197), (523, 679, 2, 59019, 196)],
        ),
        (
            12.0,
            false,
            false,
            NativeFrame::crop(
                BROWN,
                [112, 847],
                include_bytes!("fixtures/native/itest_pens/old_pencil/interval-12_plain-1.png"),
            ),
            NativeFrame::crop(
                BROWN,
                [224, 614],
                include_bytes!("fixtures/native/itest_pens/old_pencil/interval-12_plain-2.png"),
            ),
            [(545, 845, 2, 74342, 183), (2165, 3334, 2, 321060, 190)],
        ),
        (
            12.0,
            true,
            false,
            NativeFrame::crop(
                SLATE,
                [128, 847],
                include_bytes!("fixtures/native/itest_pens/old_pencil/interval-12_reflect-1.png"),
            ),
            NativeFrame::crop(
                SLATE,
                [257, 614],
                include_bytes!("fixtures/native/itest_pens/old_pencil/interval-12_reflect-2.png"),
            ),
            [(549, 771, 3, 64350, 203), (2171, 3116, 3, 253887, 203)],
        ),
        (
            4.25,
            false,
            false,
            NativeFrame::crop(
                BROWN,
                [115, 850],
                include_bytes!("fixtures/native/itest_pens/old_pencil/interval-4_25_plain-1.png"),
            ),
            NativeFrame::crop(
                BROWN,
                [229, 619],
                include_bytes!("fixtures/native/itest_pens/old_pencil/interval-4_25_plain-2.png"),
            ),
            [(195, 315, 10, 23624, 177), (765, 1221, 2, 107378, 189)],
        ),
        (
            7.25,
            false,
            true,
            NativeFrame::crop(
                BROWN,
                [114, 848],
                include_bytes!("fixtures/native/itest_pens/old_pencil/interval-7_25_flat-1.png"),
            ),
            NativeFrame::crop(
                BROWN,
                [227, 617],
                include_bytes!("fixtures/native/itest_pens/old_pencil/interval-7_25_flat-2.png"),
            ),
            [(333, 513, 2, 47185, 182), (1340, 2055, 3, 193584, 190)],
        ),
        (
            4.25,
            true,
            true,
            NativeFrame::crop(
                SLATE,
                [97, 850],
                include_bytes!("fixtures/native/itest_pens/old_pencil/stretched-1.png"),
            ),
            NativeFrame::crop(
                SLATE,
                [195, 619],
                include_bytes!("fixtures/native/itest_pens/old_pencil/stretched-2.png"),
            ),
            [(321, 420, 2, 34048, 202), (1292, 1672, 3, 142437, 203)],
        ),
    ];
    for (size, reflected, flat, post1, post2, metrics) in cases {
        let pre = NativeFrame::backdrop(post1.background).pixels();
        let mut payload = payload_at_size(size);
        if reflected {
            set_saved_payload_color(&mut payload, ALTERNATE_ARGB);
            if flat {
                stretch_saved_payload_x(&mut payload);
            } else {
                reflect_saved_payload_x(&mut payload);
            }
        }
        if flat {
            set_saved_payload_constant_pressure(&mut payload, 0.5);
        }
        let stroke = decode_stroke(&payload);
        assert_eq!(stroke.pen_width, size);
        let doc = white_page(stroke);
        let (profile_svg, fallback_svg) = pencil_svg_pair(&doc);
        for (index, post) in [post1, post2].into_iter().enumerate() {
            let native = post.pixels();
            let evaluate = |source: &str, start: &str| {
                let difference = compare_native(source, start, index + 1, &pre, &native);
                (
                    difference.painted_pixels,
                    difference.rgb_error(),
                    difference.max_rgb_error(),
                )
            };
            let profile = evaluate(&profile_svg, "<defs");
            let fallback = evaluate(&fallback_svg, "<line");
            let (union, error, max, baseline_error, baseline_max) = metrics[index];
            assert_eq!(profile, (union, error, max));
            assert_eq!((fallback.1, fallback.2), (baseline_error, baseline_max));
        }
        if reflected && flat {
            assert_stretched_transparent_frames(&profile_svg, &fallback_svg);
        }
    }
}

#[test]
fn serialized_interval_inward_neighbors_are_admitted() {
    for size in [
        f32::from_bits(3.0_f32.to_bits() + 1),
        f32::from_bits(12.0_f32.to_bits() - 1),
    ] {
        let mut s = saved_stroke(SAVED_ARGB);
        s.pen_width = size;
        let style = &mut s.rendering.as_mut().unwrap().style;
        style.pen_size = Some(size);
        style.fixed_width = Some(size);
        let mut opt = RenderOptions::default();
        opt.old_pencil_svg_profile = true;
        assert!(svg(&white_page(s), &opt).contains("crispEdges"));
    }
}

fn assert_stretched_transparent_frames(profile_svg: &str, fallback_svg: &str) {
    let pre = NativeFrame::backdrop(TRANSPARENT).pixels();
    type Case = (NativeFrame, usize, [u64; 4], [u8; 4], [u64; 4], [u8; 4]);
    let cases: [Case; 2] = [
        (
            NativeFrame::crop(
                TRANSPARENT,
                [97, 850],
                include_bytes!("fixtures/native/itest_pens/old_pencil/stretched-transparent-1.png"),
            ),
            163,
            [71, 95, 99, 46],
            [2, 2, 2, 1],
            [28398, 5772, 18879, 30026],
            [240, 48, 160, 254],
        ),
        (
            NativeFrame::crop(
                TRANSPARENT,
                [195, 619],
                include_bytes!("fixtures/native/itest_pens/old_pencil/stretched-transparent-2.png"),
            ),
            630,
            [306, 384, 382, 233],
            [2, 2, 2, 2],
            [118498, 23752, 78738, 125419],
            [241, 48, 160, 255],
        ),
    ];
    for (index, (post, expected_diff, expected_sum, expected_max, baseline_sum, baseline_max)) in
        cases.into_iter().enumerate()
    {
        let native = post.pixels();
        let evaluate = |source: &str, start: &str| {
            let difference = compare_native(source, start, index + 1, &pre, &native);
            (
                difference.differing_pixels,
                difference.total,
                difference.maximum,
            )
        };
        assert_eq!(
            evaluate(profile_svg, "<defs"),
            (expected_diff, expected_sum, expected_max)
        );
        let fallback = evaluate(fallback_svg, "<line");
        assert_eq!((fallback.1, fallback.2), (baseline_sum, baseline_max));
    }
}

#[test]
fn serialized_dots_and_threshold_svg_track_native() {
    type Case = (
        f32,
        u32,
        Option<f32>,
        u16,
        bool,
        NativeFrame,
        (usize, u64, u8),
        u64,
    );
    let cases: [Case; 8] = [
        (
            12.0,
            SAVED_ARGB,
            Some(0.0),
            2,
            false,
            NativeFrame::crop(
                BROWN,
                [130, 866],
                include_bytes!("fixtures/native/itest_pens/old_pencil/dot-12-visible-1.png"),
            ),
            (22, 27, 1),
            4012,
        ),
        (
            5.0,
            ALTERNATE_ARGB,
            Some(0.5),
            2,
            false,
            NativeFrame::crop(
                BROWN,
                [131, 867],
                include_bytes!("fixtures/native/itest_pens/old_pencil/dot-5-post.png"),
            ),
            (6, 10, 1),
            1151,
        ),
        (
            4.25,
            SAVED_ARGB,
            None,
            0,
            false,
            NativeFrame::crop(
                BROWN,
                [132, 868],
                include_bytes!("fixtures/native/itest_pens/old_pencil/dot-425-post.png"),
            ),
            (4, 5, 1),
            761,
        ),
        (
            8.0,
            ALTERNATE_ARGB,
            Some(0.5),
            2,
            false,
            NativeFrame::crop(
                BROWN,
                [130, 866],
                include_bytes!("fixtures/native/itest_pens/old_pencil/dot-8-post.png"),
            ),
            (22, 32, 1),
            2695,
        ),
        (
            3.0,
            0xff24a0d8,
            Some(1.0),
            2,
            false,
            NativeFrame::crop(
                BROWN,
                [132, 867],
                include_bytes!("fixtures/native/itest_pens/old_pencil/dot-3_full-post.png"),
            ),
            (4, 2, 1),
            1417,
        ),
        (
            12.0,
            ZERO_ALPHA_ARGB,
            Some(0.0),
            2,
            false,
            NativeFrame::backdrop(BROWN),
            (0, 0, 0),
            6212,
        ),
        (
            8.125,
            ALTERNATE_ARGB,
            Some(0.5),
            51,
            true,
            NativeFrame::crop(
                BROWN,
                [97, 977],
                include_bytes!(
                    "fixtures/native/itest_pens/old_pencil/dot-threshold_below-post.png"
                ),
            ),
            (27, 42, 1),
            3103,
        ),
        (
            8.125,
            ALTERNATE_ARGB,
            Some(0.5),
            52,
            true,
            NativeFrame::crop(
                BROWN,
                [97, 977],
                include_bytes!(
                    "fixtures/native/itest_pens/old_pencil/dot-threshold_exact-post.png"
                ),
            ),
            (35, 68, 2),
            3554,
        ),
    ];
    let pre = NativeFrame::backdrop(BROWN).pixels();
    for (size, argb, pressure, delta, origin100, post, expected, baseline) in cases {
        let mut payload = payload_at_size(size);
        set_saved_payload_color(&mut payload, argb);
        set_saved_payload_dot_delta(&mut payload, delta);
        if origin100 {
            payload[157..165].copy_from_slice(&100.0_f64.to_le_bytes());
            payload[165..173].copy_from_slice(&100.0_f64.to_le_bytes());
        }
        if let Some(p) = pressure {
            set_saved_payload_constant_pressure(&mut payload, p);
        }
        let stroke = decode_stroke(&payload);
        let d = white_page(stroke);
        let (profile, fallback) = pencil_svg_pair(&d);
        let native = post.pixels();
        let evaluate = |source: &str, start: &str| {
            let difference = compare_native(source, start, 1, &pre, &native);
            (
                difference.painted_pixels,
                difference.rgb_error(),
                difference.max_rgb_error(),
            )
        };
        assert_eq!(
            evaluate(&profile, "<defs"),
            expected,
            "size {size}, ARGB {argb:08x}, pressure {pressure:?}, delta {delta}"
        );
        let fallback_start = if fallback.contains("<line") {
            "<line"
        } else {
            "<polyline"
        };
        assert_eq!(evaluate(&fallback, fallback_start).1, baseline);
        if size == 8.0 {
            assert_eq!(d.pages[0].strokes().next().unwrap().points.len(), 204);
            assert_two_point_dot_matches_full_stroke(&payload, &profile);
        }
    }
}

#[test]
fn one_point_saved_stroke_keeps_vector_fallback() {
    let mut s = saved_stroke(SAVED_ARGB);
    s.points.truncate(1);
    s.pressures.truncate(1);
    s.timestamps.truncate(1);
    s.tilts.truncate(1);
    s.orientations.truncate(1);
    assert_pencil_fallback(&white_page(s), "single point");
}

fn assert_two_point_dot_matches_full_stroke(payload: &[u8], full_profile: &str) {
    let frame = &payload[137..];
    let mut short = frame[..18].to_vec();
    short.extend_from_slice(&2u16.to_le_bytes());
    for part in [
        &frame[20..40],
        &frame[848..854],
        &frame[1258..1264],
        &frame[1668..1674],
        &frame[2078..2084],
        &frame[2488..2490],
        &frame[2490..],
    ] {
        short.extend_from_slice(part);
    }
    short[6..10].copy_from_slice(&66u32.to_le_bytes());
    let len = short.len() as u32;
    short[..4].copy_from_slice(&len.to_le_bytes());
    let mut two_point_payload = payload[..137].to_vec();
    two_point_payload.extend_from_slice(&short);
    let two = decode_stroke(&two_point_payload);
    assert_eq!(two.points.len(), 2);
    assert!(profiled_svg(&white_page(two)) == full_profile);
}

#[test]
fn serialized_rapid_bend_svg_tracks_native() {
    let pre = NativeFrame::backdrop(BROWN).pixels();
    let mut payload = payload_at_size(12.0);
    set_saved_payload_color(&mut payload, 0xc0ee8811_u32);
    stretch_saved_payload_x(&mut payload);
    for delta in saved_point_deltas_mut(&mut payload).skip(100) {
        delta[3] ^= 0x80;
    }
    payload[985..989].copy_from_slice(&0.125_f32.to_le_bytes());
    for i in 0..203 {
        let value: u16 = if i % 2 == 0 { 3072 } else { 0x8c00 };
        payload[989 + 2 * i..991 + 2 * i].copy_from_slice(&value.to_le_bytes());
    }
    let document = white_page(decode_stroke(&payload));
    let (profile, fallback) = pencil_svg_pair(&document);
    type Case = (NativeFrame, usize, u64, u8, u64, u8);
    let cases: [Case; 2] = [
        (
            NativeFrame::crop(
                BROWN,
                [94, 859],
                include_bytes!("fixtures/native/itest_pens/old_pencil/rapid-bend-1.png"),
            ),
            751,
            1188,
            3,
            70608,
            162,
        ),
        (
            NativeFrame::crop(
                BROWN,
                [188, 639],
                include_bytes!("fixtures/native/itest_pens/old_pencil/rapid-bend-2.png"),
            ),
            3088,
            4738,
            3,
            288853,
            162,
        ),
    ];
    for (
        index,
        (post, expected_union, expected_error, expected_max, baseline_error, baseline_max),
    ) in cases.into_iter().enumerate()
    {
        let native = post.pixels();
        let evaluate = |source: &str, start: &str| {
            let difference = compare_native(source, start, index + 1, &pre, &native);
            (
                difference.painted_pixels,
                difference.rgb_error(),
                difference.max_rgb_error(),
            )
        };
        assert_eq!(
            evaluate(&profile, "<defs"),
            (expected_union, expected_error, expected_max)
        );
        let baseline = evaluate(&fallback, "<line");
        assert_eq!((baseline.1, baseline.2), (baseline_error, baseline_max));
    }
}

#[test]
fn resolved_synthetic_archive_svg_tracks_native() {
    let archive = sdocx::parse_bytes(include_bytes!(
        "fixtures/native/itest_pens/old_pencil/resolved-synthetic.sdocx"
    ))
    .unwrap();
    let strokes: Vec<_> = archive
        .pages
        .iter()
        .flat_map(|p| p.strokes())
        .filter(|s| {
            s.rendering.as_ref().is_some_and(|r| {
                r.pen_name.as_deref() == Some("com.samsung.android.sdk.pen.pen.preload.Pencil")
            })
        })
        .collect();
    assert_eq!(strokes.len(), 1);
    let stroke = strokes[0];
    assert_eq!(stroke.points.len(), 204);
    assert_eq!(
        stroke.rendering.as_ref().unwrap().style.color_argb,
        Some(0x8024a0d8)
    );
    let document = white_page(stroke.clone());
    let (profile, fallback) = pencil_svg_pair(&document);

    let prior = NativeFrame::backdrop(BLUE).pixels();
    for (scale, frame, painted, error, fallback_error, fallback_max) in [
        (
            1,
            NativeFrame::crop(
                BLUE,
                [113, 848],
                include_bytes!(
                    "fixtures/native/itest_pens/old_pencil/serialized-pencil-color-post.png"
                ),
            ),
            420,
            469,
            23166,
            60,
        ),
        (
            2,
            NativeFrame::crop(
                BLUE,
                [226, 616],
                include_bytes!("fixtures/native/itest_pens/old_pencil/resolved-2x.png"),
            ),
            1654,
            1856,
            96750,
            63,
        ),
    ] {
        let expected = frame.pixels();
        let pencil = compare_native(&profile, "<defs", scale, &prior, &expected);
        assert_eq!(
            (
                pencil.painted_pixels,
                pencil.rgb_error(),
                pencil.max_rgb_error()
            ),
            (painted, error, 2)
        );
        let ordinary = compare_native(&fallback, "<line", scale, &prior, &expected);
        assert_eq!(
            (ordinary.rgb_error(), ordinary.max_rgb_error()),
            (fallback_error, fallback_max)
        );
    }
}

#[test]
fn serialized_positive_zero_rotation_is_admitted() {
    use sha2::Digest;
    let mut b = saved_payload();
    b[14] |= 1;
    b[..4].copy_from_slice(&141u32.to_le_bytes());
    for off in [157, 165] {
        let v = f64::from_le_bytes(b[off..off + 8].try_into().unwrap()) + 100.;
        b[off..off + 8].copy_from_slice(&v.to_le_bytes());
    }
    b.splice(105..105, 0.0f32.to_le_bytes());
    let s = decode_stroke(&b);
    assert_eq!(
        s.rendering
            .as_ref()
            .unwrap()
            .metadata
            .as_ref()
            .unwrap()
            .rotation_degrees
            .unwrap()
            .to_bits(),
        0
    );
    let bounds = &s
        .rendering
        .as_ref()
        .unwrap()
        .metadata
        .as_ref()
        .unwrap()
        .bbox;
    assert!(s.points[0].x > bounds.x_max && s.points[0].y > bounds.y_max);
    let mut channels = Vec::new();
    for point in &s.points {
        for value in [point.x, point.y] {
            channels.extend_from_slice(&(value as f32).to_le_bytes());
        }
    }
    for value in &s.pressures {
        channels.extend_from_slice(&(*value as f32).to_le_bytes());
    }
    for value in &s.timestamps {
        channels.extend_from_slice(&(*value as i32).to_le_bytes());
    }
    for value in s.tilts.iter().chain(&s.orientations) {
        channels.extend_from_slice(&(*value as f32).to_le_bytes());
    }
    assert_eq!(
        format!("{:x}", sha2::Sha256::digest(&channels)),
        "e9ec59bc4f60a7f969e46a3f7837df66358d167bfe6369fee00989ba87678655"
    );
    let d = white_page(s.clone());
    let plain = RenderOptions::default();
    let mut opt = plain.clone();
    opt.old_pencil_svg_profile = true;
    let profile = svg(&d, &opt);
    let fallback = svg(&d, &plain);
    assert!(profile.contains("crispEdges"));
    assert!(!fallback.contains("crispEdges"));
    let pre = NativeFrame::backdrop(BLUE).pixels();
    let native = NativeFrame::pixels(NativeFrame::crop(
        BLUE,
        [213, 748],
        include_bytes!("fixtures/native/itest_pens/old_pencil/rotation-pointshift-top.png"),
    ));
    let evaluate = |source: &str, start: &str| {
        let difference = compare_native(source, start, 1, &pre, &native);
        (
            difference.differing_pixels,
            difference.rgb_error(),
            difference.max_rgb_error(),
        )
    };
    assert_eq!(evaluate(&profile, "<defs"), (350, 469, 2));
    assert_eq!(evaluate(&fallback, "<line"), (421, 23166, 60));
    let mut no_rotation = s.clone();
    no_rotation
        .rendering
        .as_mut()
        .unwrap()
        .metadata
        .as_mut()
        .unwrap()
        .rotation_degrees = None;
    let no_rotation = white_page(no_rotation);
    assert_eq!(profile, svg(&no_rotation, &opt));
    #[cfg(feature = "pdf")]
    {
        let mut p = plain.clone();
        p.old_pencil_pdf_profile = true;
        let admitted = sdocx::render_document_pdf(&d, &p, &sdocx::PdfOptions::default()).unwrap();
        assert_ne!(
            admitted,
            sdocx::render_document_pdf(&d, &plain, &sdocx::PdfOptions::default()).unwrap()
        );
        assert_eq!(
            admitted,
            sdocx::render_document_pdf(&no_rotation, &p, &sdocx::PdfOptions::default()).unwrap()
        );
    }
    for angle in [-0.0, f64::from(f32::from_bits(1)), 30.0, f64::NAN] {
        let mut bad = s.clone();
        bad.rendering
            .as_mut()
            .unwrap()
            .metadata
            .as_mut()
            .unwrap()
            .rotation_degrees = Some(angle);
        assert_pencil_fallback(&white_page(bad), ("rotation", angle));
    }
}

fn profiled_svg(document: &Document) -> String {
    let mut options = RenderOptions::default();
    options.old_pencil_svg_profile = true;
    svg(document, &options)
}

fn pencil_svg_pair(document: &Document) -> (String, String) {
    let profile = profiled_svg(document);
    let fallback = svg(document, &RenderOptions::default());
    assert!(profile.contains("crispEdges"));
    assert!(!fallback.contains("crispEdges"));
    (profile, fallback)
}

#[cfg(feature = "pdf")]
fn profiled_pdf(document: &Document) -> Vec<u8> {
    let mut options = RenderOptions::default();
    options.old_pencil_pdf_profile = true;
    sdocx::render_document_pdf(document, &options, &sdocx::PdfOptions::default()).unwrap()
}

#[track_caller]
fn assert_pencil_fallback(document: &Document, input: impl std::fmt::Debug) {
    let plain = RenderOptions::default();
    assert!(
        profiled_svg(document) == svg(document, &plain),
        "expected SVG fallback for {input:?}"
    );
    #[cfg(feature = "pdf")]
    assert!(
        profiled_pdf(document)
            == sdocx::render_document_pdf(document, &plain, &sdocx::PdfOptions::default()).unwrap(),
        "expected PDF fallback for {input:?}"
    );
}

#[derive(Clone, Copy, Debug)]
enum PencilSetting {
    Tolerance(Option<f32>),
    Density(Option<i32>),
    FixedWidth(Option<f32>),
    StrokeType(u16),
}

impl PencilSetting {
    fn write(self, payload: &mut Vec<u8>) {
        let (offset, bit, value) = match self {
            Self::Tolerance(value) => (2647, 0x20, value.map(f32::to_le_bytes)),
            Self::Density(value) => (2643, 0x04, value.map(i32::to_le_bytes)),
            Self::FixedWidth(value) => (2639, 0x01, value.map(f32::to_le_bytes)),
            Self::StrokeType(value) => {
                assert_eq!(payload[153], 0);
                payload[153] |= 1;
                payload.extend_from_slice(&value.to_le_bytes());
                update_style_frame_size(payload);
                return;
            }
        };
        assert_ne!(payload[152] & bit, 0);
        if let Some(value) = value {
            payload[offset..offset + 4].copy_from_slice(&value);
        } else {
            payload[152] &= !bit;
            payload.drain(offset..offset + 4);
            update_style_frame_size(payload);
        }
    }

    fn apply(self, style: &mut StrokeStyle) {
        match self {
            Self::Tolerance(value) => style.initial_tolerance = value,
            Self::Density(value) => style.particle_density = value,
            Self::FixedWidth(value) => style.fixed_width = value,
            Self::StrokeType(value) => style.stroke_type_raw = Some(value),
        }
    }
}

fn update_style_frame_size(payload: &mut [u8]) {
    let frame = &mut payload[137..];
    let size = u32::try_from(frame.len()).unwrap();
    frame[..4].copy_from_slice(&size.to_le_bytes());
}

struct SavedPencil {
    payload: Vec<u8>,
    stroke: Stroke,
    svg: String,
    fallback_svg: String,
    #[cfg(feature = "pdf")]
    pdf: Vec<u8>,
}

impl SavedPencil {
    fn new() -> Self {
        let payload = saved_payload();
        let stroke = decode_stroke(&payload);
        let document = white_page(stroke.clone());
        let (svg, fallback_svg) = pencil_svg_pair(&document);
        Self {
            payload,
            stroke,
            svg,
            fallback_svg,
            #[cfg(feature = "pdf")]
            pdf: profiled_pdf(&document),
        }
    }

    fn style(&self) -> &StrokeStyle {
        &self.stroke.rendering.as_ref().unwrap().style
    }

    #[track_caller]
    fn variant(&self, setting: PencilSetting) -> Stroke {
        let mut bytes = self.payload.clone();
        setting.write(&mut bytes);
        let actual = decode_stroke(&bytes);
        let mut expected = self.style().clone();
        setting.apply(&mut expected);
        assert_eq!(actual.rendering.as_ref().unwrap().style, expected);
        assert_eq!(actual.points, self.stroke.points);
        assert_eq!(actual.pressures, self.stroke.pressures);
        assert_eq!(actual.timestamps, self.stroke.timestamps);
        assert_eq!(actual.tilts, self.stroke.tilts);
        assert_eq!(actual.orientations, self.stroke.orientations);
        actual
    }

    #[track_caller]
    fn assert_style_only_change(&self, setting: PencilSetting) {
        let document = white_page(self.variant(setting));
        assert!(
            profiled_svg(&document) == self.svg,
            "profiled SVG changed for {setting:?}"
        );
        assert!(
            svg(&document, &RenderOptions::default()) == self.fallback_svg,
            "default SVG changed for {setting:?}"
        );
        #[cfg(feature = "pdf")]
        assert!(
            profiled_pdf(&document) == self.pdf,
            "profiled PDF changed for {setting:?}"
        );
    }

    #[track_caller]
    fn assert_style_falls_back(&self, setting: PencilSetting) {
        let mut stroke = self.stroke.clone();
        setting.apply(&mut stroke.rendering.as_mut().unwrap().style);
        assert_pencil_fallback(&white_page(stroke), setting);
    }
}

#[test]
fn synthetic_serialized_pencil_style_variants_preserve_vector_output() {
    use PencilSetting::{Density, FixedWidth, StrokeType, Tolerance};

    let pencil = SavedPencil::new();
    assert_eq!(pencil.style().stroke_type_raw, None);
    for setting in [
        Tolerance(None),
        Tolerance(Some(0.0)),
        Tolerance(Some(0.5)),
        Tolerance(Some(100.0)),
        Density(None),
        Density(Some(0)),
        Density(Some(4)),
        Density(Some(8)),
        FixedWidth(None),
        FixedWidth(Some(0.0)),
        FixedWidth(Some(20.0)),
        StrokeType(0),
    ] {
        pencil.assert_style_only_change(setting);
    }

    for value in [
        0.0_f32.next_down(),
        100.0_f32.next_up(),
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ] {
        pencil.assert_style_falls_back(Tolerance(Some(value)));
    }
    for value in [-1, 9, i32::MIN, i32::MAX] {
        pencil.assert_style_falls_back(Density(Some(value)));
    }
    for value in [
        0.0_f32.next_down(),
        20.0_f32.next_up(),
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ] {
        pencil.assert_style_falls_back(FixedWidth(Some(value)));
    }

    let mut enabled = saved_payload();
    FixedWidth(Some(20.0)).write(&mut enabled);
    enabled[148] |= 0x10;
    let enabled = decode_stroke(&enabled);
    assert!(enabled.rendering.as_ref().unwrap().properties.fixed_width);
    assert_pencil_fallback(&white_page(enabled), "fixed width enabled");
    for setting in [StrokeType(1), StrokeType(u16::MAX)] {
        assert_pencil_fallback(&white_page(pencil.variant(setting)), setting);
    }
}
