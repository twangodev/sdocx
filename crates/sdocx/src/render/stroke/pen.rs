//! Approximate the saved Samsung Notes Pen on a canonical page. The explicit
//! InkPen2 host profile has its own stamp reconstruction and takes precedence.

use super::{StrokeDispatch, StrokeRequest};
use crate::ink::handwriting::{LineStyle, SavedTool};
use crate::ink::{PreparedGeometry, inkpen2};
use crate::render::RenderTheme;
use crate::render::vector::{self, LineCap, LineJoin, Paint, Scene, Styled};
use crate::{BoundingBox, PreparedStroke, Stroke};

const MAX_STAMPS: usize = 32_768;
const MAX_STAMPS_PER_SAMPLE: usize = 8;

struct DashPattern {
    painted_length: f32,
    gap_length: f32,
}

impl DashPattern {
    fn period(&self) -> f32 {
        self.painted_length + self.gap_length
    }
}

struct PenPlan<'a> {
    paint: PreparedStroke<'a>,
    dash: Option<DashPattern>,
}

pub(super) fn try_render(svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
    let Some(PenPlan { paint, dash }) = prepare(request.stroke, request.page.theme) else {
        return StrokeDispatch::Fallback;
    };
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
            line = line.stroke_dash(&[pattern.painted_length, pattern.gap_length], 0.0);
        }
        svg.push(line);
    });
    StrokeDispatch::Handled
}

pub(super) fn prepare_replay(stroke: &Stroke, theme: RenderTheme) -> Option<PreparedStroke<'_>> {
    prepare(stroke, theme).map(|plan| plan.paint)
}

fn prepare(stroke: &Stroke, theme: RenderTheme) -> Option<PenPlan<'_>> {
    let SavedTool::Pen(saved) = SavedTool::from_stroke(stroke)? else {
        return None;
    };
    let stroke = saved.stroke;
    let size = saved.size;
    let argb = saved.color_argb.unwrap_or(0xff00_0000);
    let count = stroke.points.len();
    if saved.fixed_opacity
        || !(0.4..=800.0).contains(&size)
        || !(2..=65_536).contains(&count)
        || stroke.timestamps.len() != count
        || [&stroke.pressures, &stroke.tilts, &stroke.orientations]
            .iter()
            .any(|v| v.len() != count || v.iter().any(|v| !v.is_finite()))
    {
        return None;
    }

    // The worksheet's fixed-width lines repeat about every 5.25 and 2.125
    // diameters. Round caps complete each dot from a short positive dash.
    let dash = match saved.line {
        LineStyle::Solid => None,
        LineStyle::Dashed if saved.fixed_width => Some(DashPattern {
            painted_length: 2.625 * size,
            gap_length: 2.625 * size,
        }),
        LineStyle::Dotted if saved.fixed_width => Some(DashPattern {
            painted_length: 0.125 * size,
            gap_length: 2.0 * size,
        }),
        _ => return None,
    };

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
        .is_some_and(|pattern| length > 4096.0 * f64::from(pattern.period()))
    {
        return None;
    }
    // The saved diameter is also the fallback for very sparse samples or
    // strokes outside the calibrated speed model. Pressure does not scale it.
    let mut paint = super::prepare_context_stroke_with_theme(stroke, theme);
    paint.color = theme.stroke_foreground(stroke, argb);
    paint.width = f64::from(size);
    paint.segment_widths = None;
    let radius = paint.width / 2.0;
    paint.bounds = Some(BoundingBox {
        x_min: bounds.x_min - radius,
        y_min: bounds.y_min - radius,
        x_max: bounds.x_max + radius,
        y_max: bounds.y_max + radius,
    });
    let budget = (count * MAX_STAMPS_PER_SAMPLE).min(MAX_STAMPS);
    if !saved.fixed_width
        && size >= 2.
        && length < budget as f64
        && let Some(disks) = variable_disks(stroke, saved.tolerance, argb, budget)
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

/// Samsung's variable-width Pen uses a five-event speed history. On the
/// handwriting worksheet the V9 sampler reproduces the shading taper with
/// the saved tolerance, millisecond timestamps and a 1080-unit reference.
fn variable_disks(
    stroke: &Stroke,
    tolerance: f32,
    argb: u32,
    budget: usize,
) -> Option<PreparedGeometry<'_>> {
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
    let [_, red, green, blue] = argb.to_be_bytes();
    let output = inkpen2::redraw_bounded(
        inkpen2::Input {
            points: &points,
            times: &times,
            tools: &vec![2; points.len()],
            pressures: &pressures,
            rgb: [red, green, blue],
            rainbow: None,
            size: stroke.pen_width,
            curve_enabled: true,
            is_shape: false,
            runtime: inkpen2::Runtime {
                inverse_scale: [1., 1.],
                spacing: 1.,
                tolerance,
                tool_threshold: 20.,
                resolution_min: 1080,
                initial_alternation: false,
                initial_time: times[0],
            },
        },
        budget,
    )?;
    // Keep the cheaper polyline when the Pen never narrows. The sampled
    // extents include half a unit of antialiasing outside the tip.
    if output
        .vertices
        .iter()
        .all(|r| r[2] == stroke.pen_width * 0.5 + 0.5)
    {
        return None;
    }
    let mut sample_ends = output.sample_ends;
    *sample_ends.last_mut()? = output.terminal.end;
    let (points, radii) = output
        .vertices
        .into_iter()
        .map(|[x, y, radius, ..]| {
            (
                crate::Point {
                    x: x.into(),
                    y: y.into(),
                },
                f64::from(radius - 0.5),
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
    use super::super::saved_pen;
    use super::*;
    use crate::InkSupport;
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
    fn closed_pen_lines_keep_their_intermediate_points() {
        let mut stroke = saved_pen(2);
        stroke.points.push(stroke.points[0]);
        stroke.pressures.push(0.5);
        stroke.timestamps.push(120);
        stroke.tilts.push(0.);
        stroke.orientations.push(0.);
        let svg = render_objects(vec![stroke.into()], true);
        assert!(svg.contains("stroke-dasharray"));
        assert!(svg.contains("90.00 20.00"));
    }

    #[test]
    fn round_caps_and_dash_periods_survive_svg_replay() {
        for (line, intervals) in [(0, None), (1, Some("10.5 10.5")), (2, Some("0.5 8"))] {
            let mut stroke = saved_pen(line);
            stroke.rendering.as_mut().unwrap().style.color_argb = Some(0xff12_3456);
            for replay in [false, true] {
                let svg = render_objects(vec![stroke.clone().into()], replay);
                let tree = roxmltree::Document::parse(&svg).unwrap();
                let path = tree
                    .descendants()
                    .find(|n| n.has_tag_name("polyline"))
                    .unwrap();
                assert_eq!(path.attribute("stroke-width"), Some("4"));
                assert_eq!(path.attribute("stroke"), Some("#123456"));
                assert_eq!(path.attribute("stroke-linecap"), Some("round"));
                assert_eq!(path.attribute("stroke-linejoin"), Some("round"));
                assert_eq!(path.attribute("stroke-dasharray"), intervals);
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
            |s| s.properties.fixed_width = false,
            |s| s.style.line_type_raw = Some(3),
            |s| s.style.dash_offset = Some(1.0),
            |s| s.style.color_argb = Some(0x8012_3456),
            |s| s.style.fixed_width = Some(10.0),
        ];
        for change in changes {
            let mut stroke = saved_pen(2);
            change(stroke.rendering.as_mut().unwrap());
            assert!(prepare_replay(&stroke, theme).is_none());
        }
        let mut stroke = saved_pen(1);
        for x in [1e10, f64::INFINITY, f64::NAN] {
            stroke.points[1].x = x;
            assert!(prepare_replay(&stroke, theme).is_none());
        }
    }
}
