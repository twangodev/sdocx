use super::{Group, Paint, Scene, Transform, V16Plan, inspect_retained_pdf, render, test_stroke};
use crate::render::vector::{ColorValue, FinishedRetainedScene, Rectangle, Styled, Svg, ViewBox};
use crate::{Point, Stroke};
use sha2::{Digest, Sha256};

const WIDTH: u32 = 128;
const HEIGHT: u32 = 96;
const BACKGROUND: [u8; 4] = [10, 20, 31, 102];

fn rainbow_stroke(reverse: bool) -> Stroke {
    let mut stroke = test_stroke();
    stroke.points = (0..20)
        .map(|i| Point {
            x: 10.0,
            y: f64::from(i * 5),
        })
        .collect();
    stroke.pressures = [0.0, 1.0, 0.2, 0.8].repeat(5);
    if reverse {
        stroke.points.reverse();
        stroke.pressures.reverse();
    }
    stroke.timestamps = (0..20).map(|i| i * 8).collect();
    stroke.tilts = vec![0.0; 20];
    stroke.pen_width = 0.6;
    let rendering = stroke.rendering.as_mut().unwrap();
    rendering.advanced_settings = Some("18;0;100;".into());
    rendering.properties.rainbow_effect = true;
    rendering.style.pen_size = Some(stroke.pen_width);
    rendering.style.initial_tolerance = Some(1.5);
    stroke
}

fn stamp_digest(plan: &V16Plan) -> String {
    let mut digest = Sha256::new();
    for stamp in &plan.stamps {
        let [red, green, blue] = stamp.gradient_key.rgb.unwrap();
        for word in [
            stamp.x.to_bits(),
            stamp.y.to_bits(),
            stamp.extent_x.to_bits(),
            stamp.extent_y.to_bits(),
            stamp.gradient_key.inner,
            stamp.gradient_key.alpha,
            red,
            green,
            blue,
        ] {
            digest.update(word.to_le_bytes());
        }
    }
    format!("{:x}", digest.finalize())
}

fn projected_scene(prepared: &crate::ink::PreparedStroke<'_>) -> crate::render::RenderedScene {
    let mut scene = Scene::new(
        Svg::new()
            .width(WIDTH)
            .height(HEIGHT)
            .view_box(ViewBox::new(
                0.0,
                0.0,
                f64::from(WIDTH),
                f64::from(HEIGHT),
                1,
            )),
    );
    scene.retain_native_paint();
    scene.push(
        Rectangle::new()
            .x(0)
            .y(0)
            .width(WIDTH)
            .height(HEIGHT)
            .fill(Paint::Solid(
                ColorValue::rgb_components(0.1, 0.2, 0.3).unwrap(),
            ))
            .fill_opacity(0.4),
    );
    let projection = Transform::matrix_unrounded([1.0, 0.0, 0.0, -1.0, 32.0, 64.0]);
    scene.scope(Group::new().transformed(projection), |svg| {
        assert!(render(svg, prepared, false, None));
    });
    let FinishedRetainedScene {
        svg,
        text,
        ink,
        text_error,
    } = scene.finish_retained();
    assert!(text_error.is_none());
    assert!(ink.is_empty());
    crate::render::RenderedScene {
        page: crate::RenderedPage::new(0, WIDTH, HEIGHT, svg),
        text,
        ink,
        text_error,
    }
}

fn compare_native_frame(svg: &str, ink_columns: &[u8; 2 * 65 * 4]) {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(WIDTH, HEIGHT).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    for (i, pixel) in pixmap.data().as_chunks::<4>().0.iter().enumerate() {
        let x = i % WIDTH as usize;
        let y = i / WIDTH as usize;
        if (41..43).contains(&x) && y < 65 {
            let expected = ink_columns.as_chunks::<4>().0[y * 2 + x - 41];
            assert_ne!(pixel, &BACKGROUND, "missing ink at ({x}, {y})");
            for (actual, expected) in pixel.iter().zip(expected) {
                assert!(
                    actual.abs_diff(expected) <= 8,
                    "RGBA mismatch at ({x}, {y})"
                );
            }
        } else {
            assert_eq!(pixel, &BACKGROUND, "unexpected ink at ({x}, {y})");
        }
    }
}

#[test]
fn captured_fountain_v17_partial_alpha_matches_mesa_goldens() {
    for (reverse, native_stamp_digest, native_ink_columns) in [
        (
            false,
            "ba4f13e59d439a99f252287f4a66c356ae32daca8bd86ea75ccd7a198715f119",
            include_bytes!(
                "../../../../tests/fixtures/native/render_brush/fountain-v17-forward-2x65.rgba"
            ),
        ),
        (
            true,
            "1913698cfc0861f0a994dbb7bc6b8453d7f27bcd3a8064f66b547a8a600d3d7c",
            include_bytes!(
                "../../../../tests/fixtures/native/render_brush/fountain-v17-reverse-2x65.rgba"
            ),
        ),
    ] {
        let stroke = rainbow_stroke(reverse);
        let prepared = crate::ink::prepare_stroke_for_context_with_fountain_v17_rainbow(
            &stroke,
            crate::ink::InkRenderContext::CanonicalPage,
            &[0xffff0000, 0xff00ff00, 0xff0000ff],
            3,
            2.5,
            Some(1.0),
        );
        let plan = V16Plan::prepare(&prepared).unwrap();
        assert_eq!(plan.stamps.len(), 117);
        assert_eq!(stamp_digest(&plan), native_stamp_digest);
        let scene = projected_scene(&prepared);
        compare_native_frame(&scene.page.svg, native_ink_columns);
        let (_, images, radial_shadings) = inspect_retained_pdf(&scene);
        assert_eq!(images, 0);
        assert!(radial_shadings > 0);
    }
}
