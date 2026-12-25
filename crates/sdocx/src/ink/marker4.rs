//! Saved Marker4 V7/V8: midpoint sampling and a rounded rectangular tip.
use super::{
    RectStamp,
    path::{P, Quad},
};
use crate::{Point, Stroke};

pub(crate) struct Ink {
    pub points: Vec<Point>,
    pub sample_ends: Vec<usize>,
    pub stamp: RectStamp,
    pub opacity: f64,
}

/// Experimental host-controlled V7 finger geometry, not document dispatch.
pub(crate) fn prepare_v7_finger(s: &Stroke) -> Option<Ink> {
    let rendering = s.rendering.as_ref()?;
    if rendering.advanced_settings.as_deref() != Some("7;")
        || rendering.tool_type_raw != 0
        || rendering.properties.straighten
        || rendering.properties.fixed_width
        || s.points.is_empty()
        || s.points.len() > 100_000
        || s.pressures.len() != s.points.len()
        || s.timestamps.len() != s.points.len()
        || s.pressures.iter().any(|p| !p.is_finite())
        || (!s.tilts.is_empty() && s.tilts.len() != s.points.len())
        || (!s.orientations.is_empty() && s.orientations.len() != s.points.len())
        || s.tilts
            .iter()
            .chain(&s.orientations)
            .any(|v| !v.is_finite())
    {
        return None;
    }
    let size = rendering.style.pen_size?;
    if !size.is_finite() || size < 0. {
        return None;
    }
    // The captured finger adapter uses V8 sampling with a V7-specific tip.
    let mut ink = prepare_with_route(s, SamplingRoute::V7FingerHost)?;
    let radius = (size.clamp(0.4, 800.) * 0.5).max(1.);
    ink.stamp.width = f64::from(radius + 0.5) * 1.54;
    ink.stamp.height = f64::from(radius + 0.5) * 2.;
    Some(ink)
}

pub(crate) fn prepare_v7_finger_bounded(
    s: &Stroke,
    remaining: &std::cell::Cell<usize>,
) -> Option<Ink> {
    let rendering = s.rendering.as_ref()?;
    let argb = rendering.style.color_argb?;
    let color = s.color?;
    if color.r != (argb >> 16) as u8 || color.g != (argb >> 8) as u8 || color.b != argb as u8 {
        return None;
    }
    if !matches!(
        rendering.pen_name.as_deref(),
        Some(
            "com.samsung.android.sdk.pen.pen.preload.Marker4"
                | "com.samsung.android.sdk.pen.pen.preload.StraightHighlighter"
        )
    ) || !rendering
        .style
        .pen_size
        .is_some_and(|size| (4.0..=35.0).contains(&size))
        || rendering.properties.replay_only
        || rendering.properties.eraser
        || rendering.properties.alpha_lock
        || rendering.properties.fixed_opacity
        || rendering.properties.rainbow_effect
        || rendering.properties.straighten
        || rendering.properties.fixed_width
        || rendering.properties.reveal_mode
        || rendering.properties.generated
        || rendering.style.stroke_type_raw.is_some_and(|v| v != 0)
        || rendering.style.color_type_raw.is_some_and(|v| v != 0)
        || rendering.style.line_type_raw.is_some_and(|v| v != 0)
        || rendering.style.gradient_colors_argb.is_some()
        || s.points.len() > 1024
        || s.points
            .windows(2)
            .map(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y))
            .sum::<f64>()
            > 4000.
    {
        return None;
    }
    let ink = prepare_v7_finger(s)?;
    let left = remaining.get().checked_sub(ink.points.len())?;
    remaining.set(left);
    Some(ink)
}

#[derive(Clone, Copy)]
enum SamplingRoute {
    Saved,
    V7FingerHost,
}

pub(crate) fn prepare(s: &Stroke) -> Option<Ink> {
    prepare_with_route(s, SamplingRoute::Saved)
}

fn finger_tip_angle(first_tangent_radians: f32) -> f64 {
    const SAMPLES: usize = 10;
    let total: f32 = [first_tangent_radians; SAMPLES].into_iter().sum();
    f64::from(total / SAMPLES as f32)
}

fn prepare_with_route(s: &Stroke, route: SamplingRoute) -> Option<Ink> {
    let r = s.rendering.as_ref()?;
    // Drawing reads the saved Model style size, then Pen::SetSize clamps it.
    // The decoder's public width may carry a separate presentation default.
    let requested_size = r.style.pen_size.unwrap_or(0.0);
    if !requested_size.is_finite() || requested_size < 0.0 {
        return None;
    }
    let size = requested_size.clamp(0.4, 800.0);
    let tolerance = match route {
        SamplingRoute::Saved => r.style.initial_tolerance.unwrap_or(0.),
        SamplingRoute::V7FingerHost => 2.,
    };
    if !tolerance.is_finite() || tolerance < 0. {
        return None;
    }
    let v7 = matches!(route, SamplingRoute::Saved) && r.advanced_settings.as_deref() == Some("7;");
    if v7
        && (r.tool_type_raw != 2
            || r.properties.straighten
            || r.properties.fixed_width
            || s.pressures.len() != s.points.len()
            || s.timestamps.len() != s.points.len())
    {
        return None;
    }
    let settings_supported = match route {
        SamplingRoute::Saved => matches!(r.advanced_settings.as_deref(), Some("7;" | "8;")),
        SamplingRoute::V7FingerHost => r.advanced_settings.as_deref() == Some("7;"),
    };
    if !matches!(
        r.pen_name.as_deref(),
        Some(
            "com.samsung.android.sdk.pen.pen.preload.Marker4"
                | "com.samsung.android.sdk.pen.pen.preload.StraightHighlighter"
        )
    ) || !settings_supported
        || r.properties.eraser
        || r.properties.rainbow_effect
        || !matches!(r.tool_type_raw, 0 | 2)
        || s.points.is_empty()
        || s.points.len() > 100_000
        || s.points
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite() || p.x.abs() > 1e7 || p.y.abs() > 1e7)
        || s.points
            .windows(2)
            .map(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y))
            .sum::<f64>()
            > 400_000.
    {
        return None;
    }
    let is_shape = matches!(route, SamplingRoute::Saved) && r.is_shape();
    let mut previous = P::from(s.points[0]);
    let mut midpoint = previous;
    let mut residual = 1.;
    let mut alternate = true;
    let mut angle = None;
    let mut points = Vec::new();
    let mut sample_ends = vec![0; s.points.len()];
    for (i, &point) in s.points.iter().enumerate().skip(1) {
        let p = P::from(point);
        let last = i + 1 == s.points.len();
        let distance = p.sub(previous).len();
        if !last && !is_shape {
            if distance < tolerance {
                sample_ends[i] = points.len();
                continue;
            }
            if r.tool_type_raw == 0 && distance < 20. {
                alternate = !alternate;
                if !alternate {
                    sample_ends[i] = points.len();
                    continue;
                }
            } else {
                alternate = true;
            }
        }
        let end = if last { p } else { previous.mid(p) };
        let q = Quad::new(midpoint, previous, end);
        let mut d = residual;
        while q.length > 0. && d <= q.length {
            let at = q.at(d);
            if r.tool_type_raw == 0 && angle.is_none() {
                let direction = q.normalized_tangent(d);
                angle = Some(finger_tip_angle(direction.y.atan2(direction.x)));
            }
            points.push(Point {
                x: at.x as f64,
                y: at.y as f64,
            });
            d += 1.;
        }
        residual = d - q.length;
        midpoint = end;
        if last {
            // endPen emits the endpoint when samples were drawn, otherwise
            // the previous input provides the single-dot fallback.
            points.push(if points.is_empty() {
                Point {
                    x: previous.x as f64,
                    y: previous.y as f64,
                }
            } else {
                point
            });
        }
        previous = p;
        sample_ends[i] = points.len();
    }
    if s.points.len() == 1 {
        points.push(s.points[0]);
        sample_ends[0] = 1;
    }
    if v7 {
        let diameter = f64::from((size * 0.5).max(1.) + 0.5) * 2.;
        for p in &mut points {
            p.x = f64::from(p.x as f32);
            p.y = f64::from(p.y as f32);
        }
        return Some(Ink {
            points,
            sample_ends,
            stamp: RectStamp {
                width: 0.77 * diameter * 0.99,
                height: diameter * 0.99,
                angle: 0.,
            },
            opacity: r.style.color_argb.map_or(1., |c| f64::from(c >> 24) / 255.),
        });
    }
    let size = f64::from(size.trunc());
    // RTV4's static quad is centered on each saved AddPoint position; its
    // captured local bounds are x=±0.77*(size/2+0.5), y=±(size/2+0.5).
    // Its 200px mask covers [1,199] with elliptical corner radii 50.
    let angle = angle.unwrap_or(0.);
    Some(Ink {
        points,
        sample_ends,
        stamp: RectStamp {
            width: 0.77 * (size + 1.) * 0.99,
            height: size * 0.99,
            angle,
        },
        opacity: r.style.color_argb.map_or(1., |c| f64::from(c >> 24) / 255.),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoundingBox, Color, StrokeProperties, StrokeRendering, StrokeStyle};

    #[test]
    fn saved_highlighter_uses_the_model_color_default_only_with_object_metadata() {
        let mut s = stroke();
        s.color = None;
        s.rendering.as_mut().unwrap().style.color_argb = None;
        assert_eq!(crate::ink::stroke_source_color(&s), None);
        let base = crate::ink::test_strokes::object_metadata(s.bbox);
        s.rendering.as_mut().unwrap().metadata = Some(Box::new(base));
        assert_eq!(
            crate::ink::stroke_source_color(&s),
            Some(Color { r: 0, g: 0, b: 0 })
        );
    }

    fn stroke() -> Stroke {
        Stroke {
            rendering: Some(StrokeRendering {
                metadata: None,
                pen_name: Some("com.samsung.android.sdk.pen.pen.preload.Marker4".into()),
                advanced_settings: Some("7;".into()),
                tool_type_raw: 2,
                properties: StrokeProperties {
                    compressed: true,
                    replay_only: false,
                    stylus_channels: true,
                    eraser: false,
                    fixed_width: false,
                    millisecond_timestamps: true,
                    top_layer_pen: true,
                    alpha_lock: false,
                    binary_added: true,
                    generated: false,
                    fixed_opacity: false,
                    rainbow_effect: false,
                    straighten: false,
                    reveal_mode: false,
                },
                style: StrokeStyle {
                    color_argb: Some(0x803396ff),
                    pen_size: Some(9.1168),
                    ..Default::default()
                },
            }),
            bbox: BoundingBox::default(),
            points: Vec::new(),
            pressures: Vec::new(),
            timestamps: Vec::new(),
            tilts: Vec::new(),
            orientations: Vec::new(),
            color: Some(Color {
                r: 0x33,
                g: 0x96,
                b: 0xff,
            }),
            pen_width: 9.1168,
        }
    }

    fn turning_stroke(tool: u16, size: f32) -> Stroke {
        let mut stroke = stroke();
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.tool_type_raw = tool;
        rendering.style.pen_size = Some(size);
        stroke.points = [(20., 20.), (28., 20.), (30., 27.), (28., 35.), (20., 36.)]
            .map(|(x, y)| Point { x, y })
            .into();
        stroke.pressures = vec![0., 0.5, 1., 0., 0.5];
        stroke.tilts = vec![0., 0.25, 0.5, 0.75, 0.];
        stroke.timestamps = vec![0, 8, 16, 24, 32];
        stroke
    }

    fn assert_native_centers(actual: &[Point], expected: &[u8]) {
        let (coordinates, remainder) = expected.as_chunks::<8>();
        assert!(remainder.is_empty());
        assert_eq!(actual.len(), coordinates.len());
        for (index, (point, pair)) in actual.iter().zip(coordinates).enumerate() {
            let x = f64::from(f32::from_le_bytes(pair[..4].try_into().unwrap()));
            let y = f64::from(f32::from_le_bytes(pair[4..].try_into().unwrap()));
            assert!(
                (point.x - x).abs() < 1e-4,
                "stamp {index}: x {} vs {x}",
                point.x
            );
            assert!(
                (point.y - y).abs() < 1e-4,
                "stamp {index}: y {} vs {y}",
                point.y
            );
        }
    }

    #[test]
    fn saved_and_finger_routes_match_native_turns() {
        let saved = prepare(&turning_stroke(2, 0.4)).unwrap();
        assert_eq!(saved.sample_ends, [0, 4, 10, 18, 29]);
        assert_native_centers(
            &saved.points,
            include_bytes!("../../tests/fixtures/native/ink_markers/marker4-saved-turn.xy-f32le"),
        );
        assert_eq!(saved.stamp.angle, 0.);
        assert!((saved.stamp.width - 2.2869).abs() < 1e-4);
        assert!((saved.stamp.height - 2.97).abs() < 1e-4);

        let mut source = turning_stroke(0, 4.01);
        assert!(prepare(&source).is_none());
        let finger = prepare_v7_finger(&source).unwrap();
        assert_eq!(finger.sample_ends, [0, 0, 6, 6, 22]);
        assert_native_centers(
            &finger.points,
            include_bytes!("../../tests/fixtures/native/ink_markers/marker4-finger-turn.xy-f32le"),
        );
        assert!((finger.stamp.angle - 0.610725939).abs() < 1e-6);
        assert!((finger.stamp.width - 3.8577).abs() < 1e-4);
        assert!((finger.stamp.height - 5.01).abs() < 1e-4);
        source.rendering.as_mut().unwrap().advanced_settings = Some("8;".into());
        let v8 = prepare(&source).unwrap();
        assert_eq!(v8.points, finger.points);
        assert_eq!(v8.sample_ends, finger.sample_ends);
        assert_eq!(v8.stamp.angle, finger.stamp.angle);
    }

    fn unit_step_turn(version: &str, tool: u16) -> Stroke {
        let mut source = stroke();
        let rendering = source.rendering.as_mut().unwrap();
        rendering.advanced_settings = Some(version.into());
        rendering.tool_type_raw = tool;
        source.points = [(20., 20.), (21., 20.), (21., 21.), (21., 22.)]
            .map(|(x, y)| Point { x, y })
            .into();
        source.pressures = vec![0.25; 4];
        source.timestamps = vec![0, 4, 8, 12];
        source
    }

    #[test]
    fn saved_stylus_tolerance_never_skips_the_endpoint() {
        for version in ["7;", "8;"] {
            let mut source = unit_step_turn(version, 2);
            for (tolerance, ends, x, y) in [
                (None, [0, 0, 1, 3], 20.957_108_f32, 20.25_f32),
                (Some(1.), [0, 0, 1, 3], 20.957_108, 20.25),
                (Some(1.01), [0, 0, 0, 3], 20.668_085, 20.702_398),
                (Some(10.), [0, 0, 0, 3], 20.2, 20.4),
            ] {
                source.rendering.as_mut().unwrap().style.initial_tolerance = tolerance;
                let ink = prepare(&source).unwrap();
                assert_eq!(ink.sample_ends, ends);
                assert_eq!(ink.points[0].x, f64::from(x));
                assert_eq!(ink.points[0].y, f64::from(y));
                assert_eq!(ink.points.last(), source.points.last());
            }
        }
    }

    #[test]
    fn finger_tip_preserves_rounding_when_averaging_the_first_tangent() {
        assert_eq!(finger_tip_angle(1.107_148_8), f64::from(1.107_148_9_f32));
    }

    #[test]
    fn v8_finger_applies_saved_tolerance_before_alternating_short_moves() {
        let mut source = unit_step_turn("8;", 0);
        for (tolerance, angle) in [(1., 0.968_563_74), (1.01, 1.107_148_9)] {
            source.rendering.as_mut().unwrap().style.initial_tolerance = Some(tolerance);
            let ink = prepare(&source).unwrap();
            assert!((ink.stamp.angle - angle).abs() < 1e-6);
        }
    }

    #[test]
    fn saved_stylus_shapes_keep_turns_below_the_movement_threshold() {
        for version in ["7;", "8;"] {
            let mut source = unit_step_turn(version, 2);
            let expected = prepare(&source).unwrap();
            let rendering = source.rendering.as_mut().unwrap();
            rendering.style.initial_tolerance = Some(10.);
            rendering.metadata = Some(crate::ink::test_strokes::shape_metadata(source.bbox));
            let shape = prepare(&source).unwrap();
            assert_eq!(shape.points, expected.points);
            assert_eq!(shape.sample_ends, expected.sample_ends);
        }
    }

    #[test]
    fn v8_shape_bypasses_both_tolerance_and_finger_alternation() {
        let mut source = unit_step_turn("8;", 0);
        let rendering = source.rendering.as_mut().unwrap();
        rendering.style.initial_tolerance = Some(10.);
        rendering.metadata = Some(crate::ink::test_strokes::shape_metadata(source.bbox));
        let shape = prepare(&source).unwrap();
        assert_eq!(shape.sample_ends, [0, 0, 1, 3]);
        assert!((shape.stamp.angle - 1.178_096_8).abs() < 1e-6);
    }

    #[test]
    fn v7_finger_host_ignores_saved_tolerance_and_shape_overrides() {
        let mut source = turning_stroke(0, 4.01);
        let expected = prepare_v7_finger(&source).unwrap();
        source.rendering.as_mut().unwrap().style.initial_tolerance = Some(40.);
        let with_tolerance = prepare_v7_finger(&source).unwrap();
        source.rendering.as_mut().unwrap().metadata =
            Some(crate::ink::test_strokes::shape_metadata(source.bbox));
        let with_shape = prepare_v7_finger(&source).unwrap();
        for host in [with_tolerance, with_shape] {
            assert_eq!(host.sample_ends, expected.sample_ends);
            assert_eq!(host.points, expected.points);
            assert_eq!(host.stamp.angle, expected.stamp.angle);
        }
    }

    #[test]
    fn v7_finger_budget_is_atomic_and_bounded() {
        let stroke = turning_stroke(0, 4.01);
        let original_ink = prepare_v7_finger(&stroke).unwrap();
        let count = original_ink.points.len();
        assert!(count > 0);
        let remaining = std::cell::Cell::new(count - 1);
        assert!(prepare_v7_finger_bounded(&stroke, &remaining).is_none());
        assert_eq!(remaining.get(), count - 1);
        remaining.set(count);
        assert!(prepare_v7_finger_bounded(&stroke, &remaining).is_some());
        assert_eq!(remaining.get(), 0);
        let mut alias = stroke.clone();
        alias.rendering.as_mut().unwrap().pen_name =
            Some("com.samsung.android.sdk.pen.pen.preload.StraightHighlighter".into());
        remaining.set(count);
        let alias_ink = prepare_v7_finger_bounded(&alias, &remaining).unwrap();
        assert_eq!(alias_ink.points, original_ink.points);
        assert_eq!(alias_ink.sample_ends, original_ink.sample_ends);
        assert_eq!(remaining.get(), 0);
        remaining.set(0);
        assert!(prepare_v7_finger_bounded(&stroke, &remaining).is_none());
        assert_eq!(remaining.get(), 0);
        let mut too_many = stroke.clone();
        too_many.points.resize(1025, Point { x: 1., y: 1. });
        too_many.pressures.resize(1025, 0.5);
        too_many.tilts.resize(1025, 0.);
        too_many.timestamps.resize(1025, 0);
        remaining.set(usize::MAX);
        assert!(prepare_v7_finger_bounded(&too_many, &remaining).is_none());
        assert_eq!(remaining.get(), usize::MAX);
    }

    #[test]
    fn v7_finger_adapter_rejects_unsupported_inputs() {
        let mut valid = stroke();
        valid.rendering.as_mut().unwrap().tool_type_raw = 0;
        valid.rendering.as_mut().unwrap().style.pen_size = Some(9.5);
        valid.points.push(Point { x: 20., y: 20. });
        valid.pressures.push(0.5);
        valid.timestamps.push(0);
        assert!(prepare_v7_finger(&valid).is_some());
        macro_rules! rejected {
            ($change:expr) => {{
                let mut stroke = valid.clone();
                ($change)(&mut stroke);
                assert!(
                    prepare_v7_finger(&stroke).is_none(),
                    "{}",
                    stringify!($change)
                );
            }};
        }
        rejected!(|s: &mut Stroke| s.rendering.as_mut().unwrap().tool_type_raw = 2);
        rejected!(
            |s: &mut Stroke| s.rendering.as_mut().unwrap().advanced_settings = Some("8;".into())
        );
        rejected!(|s: &mut Stroke| s.rendering.as_mut().unwrap().pen_name = Some("other".into()));
        rejected!(|s: &mut Stroke| s.rendering.as_mut().unwrap().properties.straighten = true);
        rejected!(|s: &mut Stroke| s.rendering.as_mut().unwrap().properties.fixed_width = true);
        rejected!(|s: &mut Stroke| s.rendering.as_mut().unwrap().properties.eraser = true);
        rejected!(|s: &mut Stroke| s.rendering.as_mut().unwrap().properties.rainbow_effect = true);
        rejected!(|s: &mut Stroke| s.pressures.clear());
        rejected!(|s: &mut Stroke| s.timestamps.clear());
        rejected!(|s: &mut Stroke| s.pressures[0] = f64::NAN);
        rejected!(|s: &mut Stroke| s.tilts.push(f64::NAN));
        rejected!(|s: &mut Stroke| s.orientations.extend([0., 0.]));
        rejected!(|s: &mut Stroke| s.rendering.as_mut().unwrap().style.pen_size = None);
        rejected!(|s: &mut Stroke| s.rendering.as_mut().unwrap().style.pen_size = Some(-1.));
        rejected!(|s: &mut Stroke| s.rendering.as_mut().unwrap().style.pen_size = Some(f32::NAN));
        rejected!(|s: &mut Stroke| s.points.clear());
        rejected!(|s: &mut Stroke| s.points[0].x = f64::INFINITY);
    }

    #[test]
    fn v8_rotated_stamp_centers_remain_at_saved_addpoint_positions() {
        let mut stroke = stroke();
        stroke.points = vec![Point { x: 20., y: 20. }, Point { x: 20., y: 40. }];
        stroke.pressures = vec![0.5; 2];
        stroke.timestamps = vec![0, 10];
        let rendering = stroke.rendering.as_mut().unwrap();
        rendering.advanced_settings = Some("8;".into());
        rendering.tool_type_raw = 0;
        rendering.style.pen_size = Some(36.21);

        let actual = prepare(&stroke).unwrap();
        assert!((actual.stamp.angle - std::f64::consts::FRAC_PI_2).abs() < 1e-6);
        // The sampled quadratic controls the first Y; a rotated local-center
        // shift would incorrectly move every point's X away from 20.
        assert!(actual.points.first().unwrap().y > 20.);
        assert_eq!(actual.points.last(), Some(&Point { x: 20., y: 40. }));
        assert!(actual.points.iter().all(|point| point.x == 20.));
    }

    #[test]
    fn v8_thin_sizes_follow_native_host_boundaries() {
        let mut source = turning_stroke(2, 0.4);
        source.rendering.as_mut().unwrap().advanced_settings = Some("8;".into());
        for (size, height) in [
            (0.4, 0.),
            (0.99, 0.),
            (1., 0.99),
            (1.5, 0.99),
            (1.99, 0.99),
            (2., 1.98),
        ] {
            source.rendering.as_mut().unwrap().style.pen_size = Some(size);
            let ink = prepare(&source).unwrap();
            assert!((ink.stamp.height - height).abs() < 1e-6);
        }
    }

    #[test]
    fn saved_style_size_and_alias_match_native_caller_controls() {
        let mut stroke = stroke();
        stroke.points = vec![Point { x: 20., y: 20. }, Point { x: 40., y: 20. }];
        stroke.pressures = vec![0.5; 2];
        stroke.timestamps = vec![0, 10];
        stroke.pen_width = 99.; // Presentation width must not replace saved size.
        for (settings, controls) in [
            (
                "7;",
                [
                    (None, 2.97),
                    (Some(0.), 2.97),
                    (Some(0.1), 2.97),
                    (Some(2.), 2.97),
                    (Some(10.), 10.89),
                ],
            ),
            (
                "8;",
                [
                    (None, 0.),
                    (Some(0.), 0.),
                    (Some(0.1), 0.),
                    (Some(2.), 1.98),
                    (Some(10.), 9.9),
                ],
            ),
        ] {
            stroke.rendering.as_mut().unwrap().advanced_settings = Some(settings.into());
            for (size, height) in controls {
                let rendering = stroke.rendering.as_mut().unwrap();
                rendering.style.pen_size = size;
                rendering.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Marker4".into());
                let native = prepare(&stroke).unwrap();
                assert!(
                    (native.stamp.height - height).abs() < 1e-5,
                    "{settings} {size:?}"
                );
                stroke.rendering.as_mut().unwrap().pen_name =
                    Some("com.samsung.android.sdk.pen.pen.preload.StraightHighlighter".into());
                let alias = prepare(&stroke).unwrap();
                assert_eq!(alias.points, native.points);
                assert_eq!(alias.sample_ends, native.sample_ends);
                assert_eq!(alias.stamp.width, native.stamp.width);
                assert_eq!(alias.stamp.height, native.stamp.height);
                assert_eq!(alias.stamp.angle, native.stamp.angle);
                assert_eq!(alias.opacity, native.opacity);
            }
        }
    }

    #[test]
    fn v7_unverified_settings_and_missing_channels_use_fallback() {
        let mut stroke = stroke();
        stroke.points = vec![Point { x: 20., y: 20. }];
        stroke.pressures = vec![0.5];
        stroke.timestamps = vec![0];
        assert!(prepare(&stroke).is_some());
        for tool in [0, 1, 3] {
            stroke.rendering.as_mut().unwrap().tool_type_raw = tool;
            assert!(prepare(&stroke).is_none());
        }
        stroke.rendering.as_mut().unwrap().tool_type_raw = 2;
        stroke.rendering.as_mut().unwrap().properties.straighten = true;
        assert!(prepare(&stroke).is_none());
        stroke.rendering.as_mut().unwrap().properties.straighten = false;
        stroke.pressures.clear();
        assert!(prepare(&stroke).is_none());
    }
}
