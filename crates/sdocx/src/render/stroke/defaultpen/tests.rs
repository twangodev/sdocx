use crate::render::tests::{
    document, inkpen_v1_stroke, page_with_uncolored_stroke, render_objects,
};
#[cfg(feature = "pdf")]
use crate::render::{self, render_layout_page_replay_svg};
use crate::render::{RenderColorMode, RenderOptions, render_document_svg};
use crate::{Color, Point, Stroke};
#[cfg(feature = "pdf")]
use crate::{Document, layout_document};

const DEFAULT_PEN: &str = "com.samsung.android.sdk.pen.pen.preload.DefaultPen";

fn defaultpen_stroke(points: &[(f64, f64)], argb: u32) -> Stroke {
    let mut stroke = inkpen_v1_stroke();
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.pen_name = Some(DEFAULT_PEN.into());
    rendering.properties.binary_added = true;
    rendering.style.color_argb = Some(argb);
    stroke.points = points.iter().map(|&(x, y)| Point { x, y }).collect();
    stroke.pressures = vec![1.; points.len()];
    stroke.timestamps = (0..points.len() as i64).collect();
    stroke.tilts = vec![0.; points.len()];
    stroke.orientations = vec![0.; points.len()];
    stroke.color = Some(Color {
        r: (argb >> 16) as u8,
        g: (argb >> 8) as u8,
        b: argb as u8,
    });
    stroke
}

fn circle_attribute(circle: roxmltree::Node<'_, '_>, attribute: &str) -> f32 {
    circle.attribute(attribute).unwrap().parse().unwrap()
}

fn assert_circle_geometry(circle: roxmltree::Node<'_, '_>, expected: [f32; 3], tolerance: f32) {
    for (attribute, expected) in ["cx", "cy", "r"].into_iter().zip(expected) {
        let actual = circle_attribute(circle, attribute);
        assert!(
            (actual - expected).abs() <= tolerance,
            "public SVG {attribute}={actual} differs from native callback {expected}"
        );
    }
}

#[cfg(feature = "pdf")]
fn pdf_page_content(source: &Document) -> Vec<u8> {
    let bytes =
        crate::render_document_pdf(source, &RenderOptions::default(), &Default::default()).unwrap();
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    pdf.get_page_content(*pdf.get_pages().values().next().unwrap())
        .unwrap()
}

#[test]
fn defaultpen_tool_four_uses_the_captured_tool_three_paint() {
    let mut stroke = inkpen_v1_stroke();
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.pen_name = Some(DEFAULT_PEN.into());
    rendering.tool_type_raw = 3;
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.clone().into()];
    let tool_three = document(page.clone());
    stroke.rendering.as_mut().unwrap().tool_type_raw = 4;
    page.objects = vec![stroke.into()];
    let tool_four = document(page);
    let options = RenderOptions::default();
    let svg_three = &render_document_svg(&tool_three, &options)[0].svg;
    let svg_four = &render_document_svg(&tool_four, &options)[0].svg;
    assert_eq!(svg_three, svg_four);
    assert!(svg_four.contains("<circle"));
    #[cfg(feature = "pdf")]
    assert_eq!(pdf_page_content(&tool_three), pdf_page_content(&tool_four));
}

#[test]
fn defaultpen_public_replay_keeps_each_native_instance_in_source_order() {
    let expected = [
        [0.0, 0.0, 5.5],
        [2.7201, 0.16342, 5.5],
        [5.73764, 0.64769, 5.5],
        [8.38836, 1.26762, 5.5],
        [11.24529, 2.09376, 5.5],
        [13.97509, 3.00731, 5.5],
        [16.61822, 3.98804, 5.5],
        [19.39953, 5.10695, 5.5],
        [22.04734, 6.2438, 5.5],
        [24.60039, 7.39803, 5.5],
        [27.25127, 8.65009, 5.5],
    ];
    let mut stroke = defaultpen_stroke(&[(0., 0.), (10., 0.), (20., 0.), (30., 10.)], 0x0033_6699);
    stroke.pressures = vec![0.25, 0.5, 0.75, 1.];
    stroke.timestamps = vec![10, 20, 30, 40];
    let rendered = render_objects(vec![stroke.into()], true);
    let xml = roxmltree::Document::parse(&rendered).unwrap();
    let circles = xml
        .descendants()
        .filter(|node| node.has_tag_name("circle"))
        .collect::<Vec<_>>();
    assert_eq!(circles.len(), expected.len());
    for (circle, expected) in circles.into_iter().zip(expected) {
        assert_eq!(circle.attribute("fill"), Some("#336699"));
        assert_eq!(circle.attribute("data-replay-part"), Some("4"));
        assert_circle_geometry(circle, expected, 0.000_051);
    }
    assert!(xml.descendants().any(
            |node| node.has_tag_name("g") && node.attribute("data-replay-stroke") == Some("0")
        ));
}

#[cfg(feature = "pdf")]
#[test]
fn pdf_keeps_ordered_disks_that_overlap_the_page() {
    let stroke = defaultpen_stroke(&[(30., 32.), (30., -5000.), (30., 50.)], 0xff33_6699);
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.into()];
    let doc = document(page);
    let layout = layout_document(&doc);
    let options = RenderOptions::default();
    let scenes = render::DocumentTextCache::default().render_layout_page_scenes(
        &doc,
        &[&layout.pages[0]],
        &options,
        &crate::fonts::FontBook::default(),
        &mut |_| {},
    );
    let circles = |svg: &str| {
        roxmltree::Document::parse(svg)
            .unwrap()
            .descendants()
            .filter(|node| node.has_tag_name("circle"))
            .map(|node| ["cy", "r"].map(|attr| circle_attribute(node, attr)))
            .collect::<Vec<_>>()
    };
    let mut expected = circles(&render_document_svg(&doc, &options)[0].svg);
    assert!(expected.len() > 1000);
    expected.retain(|[y, radius]| y + radius > 0.);
    assert!(expected.iter().any(|[y, _]| *y < 0.));
    assert_eq!(circles(&scenes[0].page.svg), expected);
}

#[cfg(feature = "pdf")]
#[test]
fn defaultpen_scale_profile_matches_native_controls_and_preserves_replay() {
    assert!(RenderOptions::default().defaultpen_output_scale.is_none());
    use render::DefaultPenOutputScale::{Four, Two};
    for (tool, width, argb, points, profile, scale, native_png) in [
        (
            1,
            2.0,
            0xff336699,
            [(19.25, 18.75), (23.0, 21.0), (26.0, 16.0), (30.0, 22.0)],
            Two,
            2.0,
            include_bytes!("../../../../tests/fixtures/native/render_misc/defaultpen-curve-2.png")
                .as_slice(),
        ),
        (
            4,
            3.0,
            0x009550d2,
            [(19.75, 19.0), (22.0, 16.0), (26.0, 22.0), (31.0, 18.0)],
            Four,
            4.0,
            include_bytes!(
                "../../../../tests/fixtures/native/render_misc/defaultpen-tool4purple-4.png"
            )
            .as_slice(),
        ),
    ] {
        let mut stroke = defaultpen_stroke(&points, argb);
        stroke.pressures = vec![0.25, 0.5, 0.75, 1.0];
        stroke.timestamps = vec![10, 20, 30, 40];
        stroke.pen_width = width;
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.tool_type_raw = tool;
        rendering.properties.binary_added = false;
        rendering.style.pen_size = Some(width);
        let mut page = page_with_uncolored_stroke();
        page.width = 64;
        page.height = 32;
        page.objects = vec![stroke.into()];
        let document = document(page);
        let mut options = RenderOptions::default();
        let baseline = render_document_svg(&document, &options).remove(0);
        let layout = layout_document(&document);
        let replay = render_layout_page_replay_svg(&document, &layout, 0, &options).unwrap();
        options.defaultpen_output_scale = Some(profile);
        let candidate = render_document_svg(&document, &options).remove(0);
        let pdf = crate::render_document_pdf(&document, &options, &Default::default()).unwrap();
        assert_eq!(
            lopdf::Document::load_mem(&pdf).unwrap().get_pages().len(),
            1
        );
        assert_eq!(
            replay.svg,
            render_layout_page_replay_svg(&document, &layout, 0, &options)
                .unwrap()
                .svg
        );
        let mut reader = png::Decoder::new(std::io::Cursor::new(native_png))
            .read_info()
            .unwrap();
        let mut native = vec![0; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut native).unwrap();
        let w = (64.0 * scale) as usize;
        let h = (32.0 * scale) as usize;
        let native_width = frame.width as usize;
        assert_eq!((native_width, frame.height as usize), (2 * w, 2 * h));
        assert_eq!(frame.color_type, png::ColorType::Rgba);
        let measure = |svg: &str| {
            let tree = resvg::usvg::Tree::from_str(svg, &Default::default()).unwrap();
            let mut pixmap = resvg::tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(scale as f32, scale as f32),
                &mut pixmap.as_mut(),
            );
            let mut error = 0_u64;
            for y in 0..h {
                for x in 0..w {
                    let ni = (y * native_width + x) * 4;
                    let ai = (y * w + x) * 4;
                    let alpha = u32::from(native[ni + 3]);
                    for c in 0..3 {
                        let expected =
                            (u32::from(native[ni + c]) * alpha + 252 * (255 - alpha) + 127) / 255;
                        error += u64::from(pixmap.data()[ai + c].abs_diff(expected as u8));
                    }
                }
            }
            error
        };
        let before = measure(&baseline.svg);
        let after = measure(&candidate.svg);
        assert!(
            after < before,
            "tool {tool}, scale {scale}: candidate {after}, baseline {before}"
        );
    }
}

#[test]
fn defaultpen_gradual_motion_and_threshold_equality_match_native_exports() {
    #[cfg(feature = "pdf")]
    let blank_pdf = {
        let mut blank = page_with_uncolored_stroke();
        blank.objects.clear();
        pdf_page_content(&document(blank))
    };
    for (points, count, samples) in [
        (
            [(0.0, 0.0), (1.0, 1.0), (2.0, 2.0), (3.0, 3.0), (4.0, 4.0)],
            3,
            &[
                (0, [0.0, 0.0, 5.5]),
                (1, [1.46991, 1.46991, 5.5]),
                (2, [2.70014, 2.70014, 5.5]),
            ][..],
        ),
        (
            [
                (0.0, 0.0),
                (10.0, 0.0),
                (60.0, 0.0),
                (100.0, 25.0),
                (110.0, 30.0),
            ],
            40,
            &[
                (0, [0.0, 0.0, 5.5]),
                (1, [2.6821, 0.0, 5.5]),
                (10, [28.93212, 0.0, 5.5]),
                (20, [57.31947, 4.23639, 5.5]),
                (30, [84.38062, 15.7637, 5.5]),
                (38, [104.655, 26.83704, 5.5]),
                (39, [107.30914, 28.39649, 5.5]),
            ][..],
        ),
    ] {
        let mut stroke = defaultpen_stroke(&points, 0x0033_6699);
        stroke.pressures.fill(0.5);
        let mut page = page_with_uncolored_stroke();
        page.objects = vec![stroke.into()];
        let source = document(page);
        let svg = render_document_svg(&source, &RenderOptions::default())
            .remove(0)
            .svg;
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let circles: Vec<_> = xml
            .descendants()
            .filter(|node| node.has_tag_name("circle"))
            .collect();
        assert_eq!(circles.len(), count);
        for &(index, expected) in samples {
            assert_circle_geometry(circles[index], expected, 0.0001);
        }
        #[cfg(feature = "pdf")]
        assert_ne!(pdf_page_content(&source), blank_pdf);
    }
}

#[test]
fn defaultpen_terminal_only_cases_replay_at_the_terminal_event() {
    // Both stored curve modes produce a single EndPen stamp in these captures.
    for (points, terminal_part) in [(&[(0., 0.), (10., 0.)][..], "2"), (&[(0., 0.); 4][..], "4")] {
        let mut stroke = defaultpen_stroke(points, 0xff00_0000);
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.advanced_settings = Some("anything".into());
        rendering.tool_type_raw = 2;

        let svg = render_objects(vec![stroke.into()], true);
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let mut circles = xml.descendants().filter(|node| node.has_tag_name("circle"));
        let circle = circles.next().expect("terminal event emits a native stamp");
        assert!(circles.next().is_none());
        assert_eq!(circle.attribute("data-replay-part"), Some(terminal_part));
        assert_eq!(
            (
                circle_attribute(circle, "cx"),
                circle_attribute(circle, "cy")
            ),
            (0.0, 0.0)
        );
    }
}

#[test]
fn defaultpen_keeps_theme_foreground_adaptation() {
    let mut stroke = defaultpen_stroke(&[(0., 0.), (10., 0.)], 0xff00_0000);
    stroke.timestamps = vec![0, 10];
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.clone().into()];
    let svg = render_document_svg(
        &document(page),
        &RenderOptions {
            color_mode: RenderColorMode::Dark,
            ..Default::default()
        },
    )[0]
    .svg
    .clone();
    assert!(svg.contains(r##"fill="#ffffff""##));

    // A caller-edited Stroke.color remains the public paint override even
    // when the native style ARGB retained its earlier RGB channels.
    stroke.color = Some(Color { r: 255, g: 0, b: 0 });
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![stroke.into()];
    let svg = render_document_svg(&document(page), &RenderOptions::default())[0]
        .svg
        .clone();
    assert!(svg.contains(r##"fill="#ff0000""##));
}
