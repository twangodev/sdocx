//! Approximate the saved Samsung Notes Pen on a canonical page. The explicit
//! InkPen2 host profile has its own stamp reconstruction and takes precedence.

use super::{StrokeDispatch, StrokeRequest};
use crate::ink::handwriting::{DashPattern, REFERENCE_SHORT_SIDE, SavedStylus};
use crate::ink::{PreparedGeometry, inkpen2};
use crate::render::RenderTheme;
use crate::render::vector::{self, LineCap, LineJoin, Paint, Scene, Styled};
use crate::{BoundingBox, PreparedStroke};

const STAMP_SPACING: f32 = 1.;
const MAX_STAMPS: usize = 32_768;
const MAX_STAMPS_PER_SAMPLE: usize = 8;
const MIN_DASH_STAMP_BUDGET: usize = 64;

pub(super) struct PenPlan<'a> {
    pub(super) paint: PreparedStroke<'a>,
    dash: Option<DashPattern>,
}

impl PenPlan<'_> {
    pub(super) fn render(self, svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
        let Self { paint, dash } = self;
        if paint.dot_radii.is_some() {
            super::render_page_stroke_paint(svg, &paint, request.replay_index, request.page.slice);
            return StrokeDispatch::Handled;
        }
        svg.with_replay_stroke(request.replay_index, |svg, replay| {
            let mut line = vector::polyline(&paint.points, replay)
                .fill(Paint::None)
                .stroke(Paint::from_hex(&paint.color))
                .stroke_width(paint.width)
                .line_cap(LineCap::Round)
                .line_join(LineJoin::Round);
            if let Some(pattern) = dash {
                line = line.stroke_dash(&[pattern.painted, pattern.period - pattern.painted], 0.0);
            }
            svg.push(line);
        });
        StrokeDispatch::Handled
    }
}

struct PenPath {
    bounds: BoundingBox,
    length: f64,
    dash: Option<DashPattern>,
}

fn path(saved: &SavedStylus<'_>) -> Option<PenPath> {
    let stroke = saved.stroke;
    let size = saved.size;
    let argb = saved.color_argb;
    let count = stroke.points.len();
    if argb >> 24 != 255
        || saved
            .fixed_width
            .is_some_and(|width| !(0.4..=800.).contains(&width))
        || !(0.4..=800.0).contains(&size)
        || !(2..=65_536).contains(&count)
        || stroke.timestamps.len() != count
        || [&stroke.pressures, &stroke.tilts, &stroke.orientations]
            .iter()
            .any(|v| v.len() != count || v.iter().any(|v| !v.is_finite()))
    {
        return None;
    }

    let dash = saved.dash_pattern([0.1, 2.]);

    // Bound the full path length including excursions off the page. A few
    // distant samples must not expand into an unbounded number of marks.
    let mut length = 0.;
    let mut previous = stroke.points[0];
    let mut bounds = BoundingBox {
        x_min: previous.x,
        y_min: previous.y,
        x_max: previous.x,
        y_max: previous.y,
    };
    for point in &stroke.points {
        if !(point.x as f32).is_finite() || !(point.y as f32).is_finite() {
            return None;
        }
        length += (point.x - previous.x).hypot(point.y - previous.y);
        previous = *point;
        bounds.x_min = bounds.x_min.min(point.x);
        bounds.y_min = bounds.y_min.min(point.y);
        bounds.x_max = bounds.x_max.max(point.x);
        bounds.y_max = bounds.y_max.max(point.y);
    }
    if dash
        .as_ref()
        .is_some_and(|pattern| length > 4096.0 * f64::from(pattern.period))
    {
        return None;
    }
    Some(PenPath {
        bounds,
        length,
        dash,
    })
}

pub(super) fn prepare(saved: SavedStylus<'_>, theme: RenderTheme) -> Option<PenPlan<'_>> {
    let PenPath {
        bounds,
        length,
        dash,
    } = path(&saved)?;
    let stroke = saved.stroke;
    let size = saved.fixed_width.unwrap_or(saved.size);
    let count = stroke.points.len();
    // The saved diameter is also the fallback for very sparse samples or
    // strokes outside the calibrated speed model. Pressure does not scale it.
    let radius = f64::from(size) / 2.0;
    let painted_bounds = BoundingBox {
        x_min: bounds.x_min - radius,
        y_min: bounds.y_min - radius,
        x_max: bounds.x_max + radius,
        y_max: bounds.y_max + radius,
    };
    let mut paint = PreparedStroke::saved_polyline(
        stroke,
        theme.stroke_foreground(stroke, saved.color_argb),
        painted_bounds,
    );
    paint.width = f64::from(size);
    let source_budget = (count * MAX_STAMPS_PER_SAMPLE).min(MAX_STAMPS);
    let may_be_tap = length < f64::from(saved.tolerance.max(2. * STAMP_SPACING));
    let stamp_budget = if size >= 1. && dash.is_some() {
        Some(source_budget.max(MIN_DASH_STAMP_BUDGET))
    } else if size >= 1. && saved.fixed_width.is_none() && length < source_budget as f64 {
        Some(source_budget)
    } else if may_be_tap {
        Some(1)
    } else {
        None
    };
    if let Some(limit) = stamp_budget
        && let Some(disks) = sampled_disks(&saved, dash, limit)
    {
        paint.replace_geometry(disks);
    } else if vector::polyline_is_point(bounds) {
        // A zero-length path has no dash interval and can disappear in PDF.
        // Reveal the cap when the tap finishes, even for repeated samples.
        let mut sample_ends = vec![0; count];
        sample_ends[count - 1] = 1;
        paint.replace_geometry(PreparedGeometry::SampledDisks {
            points: vec![stroke.points[0]],
            radii: vec![radius],
            sample_ends,
        });
    }
    Some(PenPlan { paint, dash })
}

fn sample(
    saved: &SavedStylus<'_>,
    dash: Option<DashPattern>,
    budget: usize,
) -> Option<inkpen2::Output> {
    let stroke = saved.stroke;
    if !stroke.timestamps.is_sorted() {
        return None;
    }
    let times: Vec<_> = stroke
        .timestamps
        .iter()
        .map(|&t| i32::try_from(t))
        .collect::<Result<_, _>>()
        .ok()?;
    let points: Vec<_> = stroke
        .points
        .iter()
        .map(|p| inkpen2::source_point(p.x as f32, p.y as f32))
        .collect();
    let pressures: Vec<_> = stroke.pressures.iter().map(|&p| p as f32).collect();
    let [_, red, green, blue] = saved.color_argb.to_be_bytes();
    inkpen2::redraw_bounded(
        inkpen2::Input {
            points: &points,
            times: &times,
            tools: &vec![2; points.len()],
            pressures: &pressures,
            rgb: [red, green, blue],
            rainbow: None,
            size: stroke.pen_width,
            curve_enabled: true,
            is_shape: stroke.rendering.as_ref()?.is_shape(),
            fixed_width: saved.fixed_width,
            dash,
            runtime: inkpen2::Runtime {
                inverse_scale: [1., 1.],
                spacing: STAMP_SPACING,
                tolerance: saved.tolerance,
                tool_threshold: 20.,
                resolution_min: REFERENCE_SHORT_SIDE,
                initial_alternation: false,
                initial_time: times[0],
            },
        },
        budget,
    )
}

#[cfg(feature = "pdf")]
pub(super) fn standard_stamps(
    request: StrokeRequest<'_>,
    budget: &mut super::textured::WorkBudget<'_>,
) -> Option<(crate::Color, Vec<[f32; 6]>)> {
    let stroke = request.stroke;
    if stroke.rendering.as_ref()?.advanced_settings.as_deref() != Some("9;")
        || request.page.options.inkpen2_profile.is_some()
    {
        return None;
    }
    let saved = SavedStylus::from_stroke(stroke)?;
    let path = path(&saved)?;
    if path.length >= MAX_STAMPS as f64 {
        return None;
    }
    budget.charge_path_length(path.length)?;
    let ink = sample(&saved, path.dash, MAX_STAMPS)?;
    let color = stroke
        .color
        .unwrap_or_else(|| crate::theme::argb_rgb(saved.color_argb));
    let stamps = ink
        .vertices
        .into_iter()
        .map(|[x, y, rx, ry, inner, coverage, ..]| [x, y, rx, ry, inner, coverage])
        .collect();
    Some((request.page.theme.foreground_color(color), stamps))
}

fn sampled_disks<'a>(
    saved: &SavedStylus<'a>,
    dash: Option<DashPattern>,
    budget: usize,
) -> Option<PreparedGeometry<'a>> {
    let stroke = saved.stroke;
    let output = sample(saved, dash, budget)?;
    const ANTIALIAS_FRINGE: f32 = 0.5;
    let full_extent = stroke.pen_width * 0.5 + ANTIALIAS_FRINGE;
    let full_width =
        |&[_, _, extent, _, _, coverage, ..]: &[f32; 9]| coverage == 1. && extent == full_extent;
    if dash.is_none() && output.vertices.len() > 1 && output.vertices.iter().all(full_width) {
        return None;
    }
    let mut sample_ends = output.sample_ends;
    *sample_ends.last_mut()? = output.terminal.end;
    let (points, radii) = output
        .vertices
        .into_iter()
        .map(|[x, y, extent, _, _, coverage, ..]| {
            let tip_radius = (extent - ANTIALIAS_FRINGE) * coverage;
            (
                crate::Point {
                    x: x.into(),
                    y: y.into(),
                },
                f64::from(tip_radius),
            )
        })
        .unzip();
    Some(PreparedGeometry::SampledDisks {
        points,
        radii,
        sample_ends,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::InkSupport;
    use crate::ink::test_strokes::{saved_pen, shape_metadata, stylus_sweep};
    use crate::render::tests::render_objects;
    use crate::render::{
        RenderOptions, prepare_stroke_for_page, prepare_stroke_for_page_with_theme,
    };

    #[test]
    fn fixed_and_variable_pen_use_saved_diameter_and_theme() {
        for fixed in [false, true] {
            let mut stroke = saved_pen(0);
            stroke.rendering.as_mut().unwrap().properties.fixed_width = fixed;
            let paint = prepare_stroke_for_page(&stroke, false);
            assert_eq!(paint.support, InkSupport::Approximate);
            assert_eq!(paint.color, "#000000");
            assert_eq!(paint.width, 4.0);
            assert!(paint.segment_widths.is_none());
            assert_eq!(paint.points.as_ref(), stroke.points.as_slice());
            assert_eq!(
                paint.bounds,
                Some(BoundingBox {
                    x_min: 8.0,
                    y_min: 18.0,
                    x_max: 92.0,
                    y_max: 22.0,
                })
            );
            let dark = prepare_stroke_for_page_with_theme(
                &stroke,
                RenderTheme::for_canvas(true),
                &RenderOptions::default(),
            );
            assert_eq!(dark.color, "#ffffff");
            assert_eq!(dark.width, paint.width);
            assert!(
                crate::prepare_stroke(&stroke, false)
                    .segment_widths
                    .is_some()
            );
        }
    }

    #[test]
    fn variable_pen_tapers_with_speed_and_replays_at_saved_events() {
        let mut stroke = saved_pen(0);
        stroke.points = (0..41)
            .map(|i| crate::Point {
                x: 10. + 2. * f64::from(i),
                y: 20.,
            })
            .collect();
        stroke.timestamps = (0..41).collect();
        stroke.pressures = vec![0.25; 41];
        stroke.tilts = vec![0.; 41];
        stroke.orientations = vec![0.; 41];
        let fast = prepare_stroke_for_page(&stroke, false);
        assert_eq!(fast.width, 4.);
        let radii = fast.dot_radii.unwrap();
        assert!(radii.last().unwrap() < radii.first().unwrap());
        let ends = fast.sample_ends.unwrap();
        assert_eq!(ends.len(), stroke.points.len());
        assert!(ends.is_sorted());
        assert_eq!(ends[0], 0);
        assert_eq!(ends.last(), Some(&radii.len()));
        let svg = render_objects(vec![stroke.clone().into()], true);
        let tree = roxmltree::Document::parse(&svg).unwrap();
        let lengths = tree
            .descendants()
            .find_map(|n| n.attribute("data-replay-lengths"))
            .unwrap();
        assert_eq!(lengths.split(',').count(), radii.len());
        stroke.pressures.fill(1.);
        assert_eq!(
            prepare_stroke_for_page(&stroke, false).dot_radii.unwrap(),
            radii
        );
        for t in &mut stroke.timestamps {
            *t *= 30;
        }
        let slow = prepare_stroke_for_page(&stroke, false);
        assert_eq!(slow.dot_radii.unwrap().last(), Some(&2.));
        stroke.rendering.as_mut().unwrap().properties.fixed_width = true;
        assert!(prepare_stroke_for_page(&stroke, false).dot_radii.is_none());
    }

    #[test]
    fn stationary_pen_taps_are_visible_at_the_final_sample() {
        for line in [1, 2, 0] {
            for movement in [0., 0.001] {
                let mut stroke = saved_pen(line);
                stroke.rendering.as_mut().unwrap().properties.fixed_width = true;
                stroke.points[1].x = stroke.points[0].x + movement;
                for replay in [false, true] {
                    let svg = render_objects(vec![stroke.clone().into()], replay);
                    let pixels = crate::render::tests::rasterize_svg(&svg);
                    assert!(pixels.pixel(10, 20).unwrap().red() < 10, "{svg}");
                    assert!(pixels.pixel(13, 20).unwrap().red() > 240);
                }
                let paint = prepare_stroke_for_page(&stroke, false);
                assert_eq!(paint.sample_ends.unwrap(), [0, 1]);
                assert_eq!(paint.dot_radii.unwrap(), [2.]);
            }
        }
    }

    #[test]
    fn only_fixed_width_pen_shapes_keep_moves_below_tolerance() {
        for line in [0, 1, 2] {
            for (fixed_width, shape, expected_x) in [
                (false, false, 10.),
                (false, true, 10.),
                (true, false, 10.),
                (true, true, 11.5),
            ] {
                let mut stroke = saved_pen(line);
                stroke.points[1].x = 11.5;
                stroke.timestamps[1] = 104;
                let saved = stroke.rendering.as_mut().unwrap();
                saved.properties.fixed_width = fixed_width;
                saved.style.initial_tolerance = Some(2.);
                saved.style.size_level = Some(21);
                if shape {
                    saved.metadata = Some(shape_metadata(stroke.bbox));
                }
                let paint = prepare_stroke_for_page(&stroke, false);
                let expected_radius = if fixed_width { 2. } else { 0.909_090_9_f32 };
                assert_eq!(paint.sample_ends.unwrap(), [0, 1]);
                assert_eq!(paint.dot_radii.unwrap(), [f64::from(expected_radius)]);
                assert_eq!(paint.points[0].x, expected_x);
            }
        }
    }

    #[test]
    fn closed_pen_lines_keep_their_intermediate_points() {
        let mut stroke = saved_pen(2);
        stroke.points.push(stroke.points[0]);
        stroke.pressures.push(0.5);
        stroke.timestamps.push(120);
        stroke.tilts.push(0.);
        stroke.orientations.push(0.);
        let paint = prepare_stroke_for_page(&stroke, false);
        assert_eq!(paint.sample_ends.unwrap(), [0, 5, 15]);
        assert_eq!(paint.points[7].x as f32, 69.971_07);
        assert_eq!(paint.points[14].x as f32, 11.239_126);
    }

    #[test]
    fn pen_gaps_follow_the_saved_size_level_and_do_not_force_an_end_cap() {
        for (line, level, count, first_ends, last_x) in [
            (1, 20, 44, [0, 2, 7, 12, 12], 90.),
            (1, 21, 44, [0, 2, 7, 11, 11], 83.4),
            (1, 71, 46, [0, 2, 7, 10, 10], 89.744),
            (2, 21, 10, [0, 1, 1, 2, 2], 86.6),
        ] {
            let stroke = stylus_sweep(saved_pen(line), level);
            let paint = prepare_stroke_for_page(&stroke, false);
            assert_eq!(paint.points.len(), count);
            assert_eq!(paint.sample_ends.unwrap()[..5], first_ends);
            assert!(paint.dot_radii.unwrap().iter().all(|&r| r == 2.));
            assert!((paint.points.last().unwrap().x - last_x).abs() < 0.000_1);
        }
    }

    #[test]
    fn sparse_and_variable_broken_lines_keep_native_centers_and_widths() {
        let mut stroke = saved_pen(2);
        for offset in [None, Some(5.), Some(-5.)] {
            let saved = stroke.rendering.as_mut().unwrap();
            saved.style.fixed_width = Some(6.);
            saved.style.dash_offset = offset;
            let paint = prepare_stroke_for_page(&stroke, false);
            assert_eq!(paint.width, 6.);
            assert_eq!(paint.points.len(), 10);
            assert!((paint.points[0].x - 10.8997).abs() < 0.0001);
            assert!((paint.points[9].x - 86.728).abs() < 0.0001);
            assert_eq!(paint.dot_radii.unwrap(), [3.; 10]);
        }
        let mut stroke = stylus_sweep(saved_pen(2), 30);
        stroke.rendering.as_mut().unwrap().properties.fixed_width = false;
        let paint = prepare_stroke_for_page(&stroke, false);
        let radii = paint.dot_radii.unwrap();
        assert_eq!(radii.len(), 10);
        assert!((radii[0] - 1.8182).abs() < 0.0001);
        assert!((radii[9] - 1.6753).abs() < 0.0001);
        assert!((paint.points[9].x - 86.6).abs() < 0.0001);
    }

    #[test]
    fn sparse_dashes_spend_the_preview_budget_on_marks_instead_of_gaps() {
        let mut stroke = saved_pen(1);
        stroke.pen_width = 1.;
        let saved = stroke.rendering.as_mut().unwrap();
        saved.style.pen_size = Some(1.);
        saved.style.fixed_width = Some(1.);
        saved.style.size_level = Some(30);

        let paint = prepare_stroke_for_page(&stroke, false);
        assert_eq!(paint.dot_radii.unwrap(), [0.5; 46]);
        assert_eq!(paint.sample_ends.unwrap(), [0, 46]);
    }

    #[test]
    fn a_long_two_point_dash_keeps_the_full_polyline_when_the_stamp_budget_runs_out() {
        let mut stroke = saved_pen(1);
        stroke.points[1].x = 30_010.;
        let paint = prepare_stroke_for_page(&stroke, false);
        assert_eq!(paint.points.as_ref(), stroke.points.as_slice());
        assert!(paint.dot_radii.is_none());
        let svg = render_objects(vec![stroke.into()], true);
        let tree = roxmltree::Document::parse(&svg).unwrap();
        assert!(tree.descendants().any(|node| {
            node.has_tag_name("polyline") && node.has_attribute("stroke-dasharray")
        }));
    }

    #[test]
    fn subpixel_pen_taps_recover_the_tip_width_from_coverage() {
        for line in [0, 1, 2] {
            for (size, fixed_width, expected_radius) in [
                (0.4, false, 0.1_f32),
                (0.4, true, 0.2),
                (0.85, false, 0.193_181_81),
                (0.85, true, 0.425),
                (1., false, 0.227_272_72),
                (1., true, 0.5),
            ] {
                let mut stroke = saved_pen(line);
                stroke.pen_width = size;
                stroke.timestamps[1] = 104;
                let saved = stroke.rendering.as_mut().unwrap();
                saved.style.pen_size = Some(size);
                saved.style.fixed_width = Some(size);
                saved.style.size_level = Some(30);
                saved.properties.fixed_width = fixed_width;

                for end_x in [10., 10.1] {
                    stroke.points[1].x = end_x;
                    let paint = prepare_stroke_for_page(&stroke, false);
                    assert_eq!(paint.points.as_ref(), &stroke.points[..1]);
                    assert_eq!(paint.dot_radii.unwrap(), [f64::from(expected_radius)]);
                    assert_eq!(paint.sample_ends.unwrap(), [0, 1]);
                }
            }
        }
    }

    #[test]
    fn compact_lines_keep_round_caps_and_native_intervals_in_svg_replay() {
        for (line, intervals) in [(0, None), (1, Some([12., 12.])), (2, Some([0.4, 8.]))] {
            let mut stroke = saved_pen(line);
            let width = if line == 0 { 4. } else { 0.75 };
            stroke.rendering.as_mut().unwrap().style.fixed_width = Some(width);
            stroke.rendering.as_mut().unwrap().style.color_argb = Some(0xff12_3456);
            for replay in [false, true] {
                let svg = render_objects(vec![stroke.clone().into()], replay);
                let tree = roxmltree::Document::parse(&svg).unwrap();
                let path = tree
                    .descendants()
                    .find(|n| n.has_tag_name("polyline"))
                    .unwrap();
                assert_eq!(
                    path.attribute("stroke-width")
                        .unwrap()
                        .parse::<f32>()
                        .unwrap(),
                    width
                );
                assert_eq!(path.attribute("stroke"), Some("#123456"));
                assert_eq!(path.attribute("stroke-linecap"), Some("round"));
                assert_eq!(path.attribute("stroke-linejoin"), Some("round"));
                let dash = path.attribute("stroke-dasharray");
                if let Some(expected) = intervals {
                    let actual: Vec<f32> = dash
                        .unwrap()
                        .split_whitespace()
                        .map(|v| v.parse().unwrap())
                        .collect();
                    assert_eq!(actual.len(), 2);
                    for (value, expected) in actual.into_iter().zip(expected) {
                        assert!((value - expected).abs() < 1e-6);
                    }
                } else {
                    assert!(dash.is_none());
                }
                assert_eq!(path.has_attribute("data-replay-lengths"), replay);
            }
        }
    }

    #[test]
    fn other_profiles_and_unbounded_patterns_fall_back() {
        let theme = RenderTheme::for_canvas(false);
        let changes: &[fn(&mut crate::StrokeRendering)] = &[
            |s| s.advanced_settings = Some("1;".into()),
            |s| s.metadata = None,
            |s| s.properties.millisecond_timestamps = false,
            |s| s.properties.rainbow_effect = true,
            |s| s.style.line_type_raw = Some(3),
            |s| s.style.dash_offset = Some(f32::INFINITY),
            |s| s.style.color_argb = Some(0x8012_3456),
            |s| s.style.fixed_width = Some(-1.),
        ];
        for change in changes {
            let mut stroke = saved_pen(2);
            change(stroke.rendering.as_mut().unwrap());
            assert!(super::super::handwriting::prepare_replay(&stroke, theme, None).is_none());
        }
        let mut stroke = saved_pen(1);
        for x in [1e10, f64::INFINITY, f64::NAN] {
            stroke.points[1].x = x;
            assert!(super::super::handwriting::prepare_replay(&stroke, theme, None).is_none());
        }
    }
}
