//! Vector paint for reconstructed SimpleBrush circular samples.
//!
//! Each sample is already in the scene's coordinate system. The opaque disc
//! fades to zero over its outermost scene unit, matching the source-derived
//! radial-gradient approximation used by the native paint comparison.
use super::vector::{
    Circle, ColorValue, Definitions, Gradient, Group, Paint, RadialGradient, Scene, Stop, Styled,
};
use super::{
    PageStrokeOutput, RenderBudgets, RenderOptions, RenderTheme, SimpleBrushRenderProfile,
    StrokeDispatch,
};
use crate::Stroke;
pub(super) use crate::ink::simplebrush::Profile;
use crate::ink::simplebrush::prepare_native_stroke;

const MAX_STAMPS: usize = 32_768;
const MAX_ESTIMATED_MARKUP_BYTES: usize = 32 * 1024 * 1024;
const STAMP_MARKUP_BUDGET: usize = 1_024;
const MAX_COORDINATE: f64 = 10_000_000.0;

pub(super) fn resolve_profile(options: &RenderOptions) -> Option<Profile> {
    match (
        options.simplebrush_profile,
        options.simplebrush_two_pixels_per_page_unit,
    ) {
        (Some(SimpleBrushRenderProfile::HostV25), false) => Some(Profile::HostV25),
        (None, true) => Some(Profile::TwoPixelsPerPageUnit),
        _ => None,
    }
}

fn supports_two_pixels_per_page_unit(stroke: &Stroke) -> bool {
    let point_count = stroke.points.len();
    (2..=256).contains(&point_count)
        && stroke.rendering.as_ref().is_some_and(|rendering| {
            rendering
                .style
                .pen_size
                .is_some_and(|size| match rendering.tool_type_raw {
                    0 | 2 | 3 if point_count == 3 => (3.0..=32.0).contains(&size),
                    1 => (3..=32).contains(&point_count) && (8.0..=12.0).contains(&size),
                    0 if (4..=128).contains(&point_count) && size == 3.0 => true,
                    0 | 2 | 3 => (8.0..=20.0).contains(&size),
                    _ => false,
                })
        })
}

pub(super) fn try_render(
    scene: &mut Scene,
    stroke: &Stroke,
    theme: RenderTheme,
    viewport: [u32; 2],
    output: PageStrokeOutput,
    profile: Option<Profile>,
    budgets: &RenderBudgets,
) -> StrokeDispatch {
    let Some(profile) = profile else {
        return StrokeDispatch::Fallback;
    };
    if viewport.contains(&0) {
        return StrokeDispatch::Fallback;
    }
    let slice = match output {
        PageStrokeOutput::FullPage => None,
        PageStrokeOutput::Slice(slice) => Some(slice),
        // The stamps lack source-sample and terminal boundaries for replay.
        PageStrokeOutput::Replay { .. } => return StrokeDispatch::Fallback,
    };

    let (scale, remaining_stamps) = match profile {
        Profile::HostV25 => (1.0, &budgets.simplebrush_remaining_stamps),
        Profile::TwoPixelsPerPageUnit => {
            if slice.is_some() || !supports_two_pixels_per_page_unit(stroke) {
                return StrokeDispatch::Fallback;
            }
            let remaining_stamps = if stroke.points.len() > 128 {
                &budgets.simplebrush_long_remaining_stamps
            } else {
                &budgets.simplebrush_remaining_stamps
            };
            (2.0, remaining_stamps)
        }
    };
    let Ok(paint) = prepare_native_stroke(stroke, profile, remaining_stamps.get()) else {
        return StrokeDispatch::Fallback;
    };
    let page_y_range = slice.map(|slice| {
        let top = f64::from(slice.y());
        (top, top + f64::from(slice.height()))
    });
    if !render_at_scale(
        scene,
        &paint.samples,
        &theme.foreground(Some(paint.color)),
        scale,
        page_y_range,
    ) {
        return StrokeDispatch::Fallback;
    }

    remaining_stamps.set(remaining_stamps.get() - paint.samples.len());
    StrokeDispatch::Handled
}

/// Draw `[x, y, radius]` samples and return false without changing the scene
/// when their geometry, color, or estimated output exceeds the supported bounds.
#[cfg(test)]
pub(super) fn render(
    scene: &mut Scene,
    samples: &[[f32; 3]],
    color: &str,
    page_slice: Option<(f64, f64)>,
) -> bool {
    render_at_scale(scene, samples, color, 1.0, page_slice)
}

fn render_at_scale(
    scene: &mut Scene,
    samples: &[[f32; 3]],
    color: &str,
    scale: f64,
    page_slice: Option<(f64, f64)>,
) -> bool {
    let Some(color) = ColorValue::from_hex(color) else {
        return false;
    };
    if page_slice
        .is_some_and(|(top, bottom)| !top.is_finite() || !bottom.is_finite() || top > bottom)
        || samples.is_empty()
        || samples.len() > MAX_STAMPS
        || samples
            .len()
            .checked_mul(STAMP_MARKUP_BUDGET)
            .is_none_or(|bytes| bytes > MAX_ESTIMATED_MARKUP_BYTES)
        || samples.iter().any(|&[x, y, radius]| {
            let (x, y, radius) = (f64::from(x), f64::from(y), f64::from(radius));
            !x.is_finite()
                || !y.is_finite()
                || !radius.is_finite()
                || radius <= 0.0
                || x.abs() + radius > MAX_COORDINATE
                || y.abs() + radius > MAX_COORDINATE
        })
    {
        return false;
    }

    let mut group = Group::new();
    let mut any = false;
    for &[x, y, radius] in samples {
        let (x, y, radius) = (f64::from(x), f64::from(y), f64::from(radius));
        // Keep touching discs as well: their antialiased fringe can contribute
        // at the slice boundary. The radius already includes the fade fringe.
        if page_slice.is_some_and(|(top, bottom)| y + radius < top || y - radius > bottom) {
            continue;
        }
        let inner = (radius - 1.0 / scale).max(0.0) / radius;
        let id = scene.definition::<Gradient>();
        let gradient = RadialGradient::new(&id)
            .cx(x)
            .cy(y)
            .r(radius)
            .add(Stop::new(0, color))
            .add(Stop::new(inner, color))
            .add(Stop::new(1, color).opacity(0));
        group = group.add(Definitions::new().add(gradient)).add(
            Circle::new()
                .cx(x)
                .cy(y)
                .r(radius)
                .fill(Paint::Gradient(id)),
        );
        any = true;
    }
    if any {
        scene.push(group);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::super::vector::Svg;
    use super::*;

    #[test]
    fn slice_keeps_intersecting_and_touching_discs() {
        let samples = [
            [0.0, 7.0, 2.0],
            [1.0, 8.0, 2.0],
            [2.0, 12.0, 3.0],
            [3.0, 22.0, 2.0],
            [4.0, 23.0, 2.0],
        ];
        let mut scene = Scene::new(Svg::new());
        assert!(render(&mut scene, &samples, "#000000", Some((10.0, 20.0))));
        let output = scene.finish();
        let xml = roxmltree::Document::parse(&output).unwrap();
        let circles: Vec<_> = xml
            .descendants()
            .filter(|n| n.has_tag_name("circle"))
            .collect();
        assert_eq!(circles.len(), 3);
        assert_eq!(
            circles
                .iter()
                .map(|n| n.attribute("cx").unwrap())
                .collect::<Vec<_>>(),
            ["1", "2", "3"]
        );
    }

    #[test]
    fn empty_slice_and_failed_preflight_leave_scene_untouched() {
        let empty = Scene::new(Svg::new()).finish();
        let mut scene = Scene::new(Svg::new());
        assert!(render(
            &mut scene,
            &[[0.0, 0.0, 1.0]],
            "#000000",
            Some((10.0, 20.0))
        ));
        assert_eq!(scene.finish(), empty);

        let mut scene = Scene::new(Svg::new());
        assert!(!render(
            &mut scene,
            &[[0.0, 15.0, 1.0], [0.0, f32::NAN, 1.0]],
            "#000000",
            Some((10.0, 20.0))
        ));
        assert_eq!(scene.finish(), empty);
    }

    #[test]
    fn no_slice_renders_all_discs() {
        let mut scene = Scene::new(Svg::new());
        assert!(render(
            &mut scene,
            &[[0.0, 0.0, 1.0], [0.0, 100.0, 1.0]],
            "#000000",
            None
        ));
        let output = scene.finish();
        let xml = roxmltree::Document::parse(&output).unwrap();
        assert_eq!(
            xml.descendants()
                .filter(|n| n.has_tag_name("circle"))
                .count(),
            2
        );
        assert_eq!(xml.descendants().filter(|n| n.has_tag_name("g")).count(), 1);
    }

    #[test]
    fn overlapping_strokes_match_individual_stamp_groups_under_opacity() {
        fn draw(baseline: bool, scale: f64) -> String {
            let mut scene = Scene::new(Svg::new().width(64).height(64));
            for samples in [
                [[15.25, 20.0, 5.0], [18.0, 20.5, 6.0], [20.5, 22.0, 4.5]],
                [[18.5, 19.0, 5.0], [21.0, 21.5, 6.0], [23.0, 23.0, 4.0]],
            ] {
                scene.scope(Group::new().opacity(0.5), |scene| {
                    if baseline {
                        let color = ColorValue::from_hex("#44aaee").unwrap();
                        for [x, y, radius] in samples {
                            let (x, y, radius) = (f64::from(x), f64::from(y), f64::from(radius));
                            let id = scene.definition::<Gradient>();
                            let gradient = RadialGradient::new(&id)
                                .cx(x)
                                .cy(y)
                                .r(radius)
                                .add(Stop::new(0, color))
                                .add(Stop::new((radius - 1.0 / scale).max(0.0) / radius, color))
                                .add(Stop::new(1, color).opacity(0));
                            scene.push(
                                Group::new().add(Definitions::new().add(gradient)).add(
                                    Circle::new()
                                        .cx(x)
                                        .cy(y)
                                        .r(radius)
                                        .fill(Paint::Gradient(id)),
                                ),
                            );
                        }
                    } else {
                        assert!(render_at_scale(scene, &samples, "#44aaee", scale, None));
                    }
                });
            }
            scene.finish()
        }

        fn pixels(svg: &str, output_scale: f32) -> Vec<u8> {
            let tree = resvg::usvg::Tree::from_str(svg, &Default::default()).unwrap();
            let mut pixmap = resvg::tiny_skia::Pixmap::new(128, 128).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(output_scale, output_scale),
                &mut pixmap.as_mut(),
            );
            pixmap.data().to_vec()
        }

        for scale in [1.0, 2.0] {
            assert_eq!(
                pixels(&draw(false, scale), scale as f32),
                pixels(&draw(true, scale), scale as f32)
            );
            #[cfg(feature = "pdf")]
            {
                let pdf = |svg| {
                    crate::render_svg_pages_pdf(
                        &[crate::RenderedPage::new(0, 64, 64, svg)],
                        &Default::default(),
                    )
                    .unwrap()
                };
                assert_eq!(pdf(draw(false, scale)), pdf(draw(true, scale)));
            }
        }
    }
}
