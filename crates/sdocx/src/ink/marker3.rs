//! Saved Marker3 V5 centerline stamps, measured against the pinned native
//! ObjectStroke redraw. The mask and composite shaders remain separate.
use super::path::{P, Quad};
use crate::{Point, Stroke};

const PEN: &str = "com.samsung.android.sdk.pen.pen.preload.Marker3";
const STRAIGHT_PEN: &str = "com.samsung.android.sdk.pen.pen.preload.StraightMarker";
const SPACING: f32 = 1.0;
const ALTERNATE_BELOW: f32 = 20.0;
const MAX_PAGE_STAMPS: usize = 65_536;

pub(crate) struct Ink {
    pub points: Vec<Point>,
    pub radii: Vec<f64>,
    /// Native redraw callback boundaries. Drawing does not select the Marker3
    /// V5 route for strokes with fewer than two source events; admitted streams
    /// therefore also delimit the captured replay prefixes.
    pub sample_ends: Vec<usize>,
    /// Source alpha is applied once to the compound stroke path.
    pub opacity: f64,
}

#[cfg(all(test, feature = "serde"))]
pub(crate) fn prepare(s: &Stroke) -> Option<Ink> {
    prepare_bounded(s, usize::MAX)
}

/// Saved V5 source geometry admitted for canonical-page rendering only.
pub(crate) fn prepare_for_page(s: &Stroke) -> Option<Ink> {
    let rendering = s.rendering.as_ref()?;
    let properties = &rendering.properties;
    let style = &rendering.style;
    let argb = style.color_argb?;
    if (rendering.tool_type_raw == 1
        && !style.pen_size.is_some_and(|size| (4.0..=9.0).contains(&size)))
        || !matches!(rendering.pen_name.as_deref(), Some(PEN | STRAIGHT_PEN))
        || !matches!(rendering.advanced_settings.as_deref(), Some("" | "5;"))
        || !matches!(rendering.tool_type_raw, 1..=3)
        || properties.replay_only
        || properties.stylus_channels
        || properties.eraser
        || properties.fixed_width
        || properties.millisecond_timestamps
        || properties.alpha_lock
        || properties.fixed_opacity
        || properties.rainbow_effect
        || properties.straighten
        || properties.generated
        || properties.reveal_mode
        || !matches!(style.stroke_type_raw, None | Some(0))
        || !matches!(style.line_type_raw, None | Some(0))
        || !matches!(style.color_type_raw, None | Some(0))
        // The captured Drawing caller rejects fewer than two source events
        // before selecting the Marker3 V5 drawable.
        || s.points.len() < 2
    {
        return None;
    }
    let mut ink = prepare_bounded(s, MAX_PAGE_STAMPS)?;
    ink.opacity = f64::from(((argb >> 24) as u8) as f32 / 255.0);
    Some(ink)
}

fn prepare_bounded(s: &Stroke, max_stamps: usize) -> Option<Ink> {
    let r = s.rendering.as_ref()?;
    // Drawing forwards ObjectStroke::GetPenSize, not the decoder's
    // presentation width. Admit only the captured saved-size range here.
    let saved_size = r.style.pen_size?;
    // Saved ObjectStroke redraw loads this field, defaulting omitted metadata to zero.
    let reject_below = r.style.initial_tolerance.unwrap_or(0.0);
    if !matches!(r.pen_name.as_deref(), Some(PEN | STRAIGHT_PEN))
        // Drawing admits null settings to Marker3 V1; this V5 sampler is only
        // valid for the observed empty and explicit `5;` settings.
        || !matches!(r.advanced_settings.as_deref(), Some("" | "5;"))
        || r.properties.eraser
        || r.properties.rainbow_effect
        || r.properties.straighten
        || !matches!(r.tool_type_raw, 1..=3)
        || s.points.is_empty()
        || s.points.len() > 100_000
        || !reject_below.is_finite()
        || reject_below < 0.0
        || !saved_size.is_finite()
        || !(0.0..=800.0).contains(&saved_size)
        || s.points.iter().any(|p| {
            !p.x.is_finite() || !p.y.is_finite() || p.x.abs() > 1e7 || p.y.abs() > 1e7
        })
    {
        return None;
    }
    let total: f64 = s
        .points
        .windows(2)
        .map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y))
        .sum();
    if !total.is_finite() || total > 400_000. {
        return None;
    }

    let size = saved_size.trunc();
    // Captured RTV1 zero-width controls emit no coverage; intermediate sizes
    // extrapolate from the integer-width conversion.
    let radius = if size == 0.0 {
        0.0
    } else {
        f64::from(size.mul_add(0.5, 0.5))
    };
    let mut points = Vec::new();
    let mut sample_ends = vec![0; s.points.len().max(2)];
    let mut previous = P::from(s.points[0]);
    let mut midpoint = previous;
    let mut residual = SPACING;
    // Initial drawPoint sets the alternate flag before saved samples are read.
    let mut alternate = true;
    if max_stamps == 0 {
        return None;
    }
    points.push(s.points[0]);
    sample_ends[0] = 1;

    for (i, point) in s.points.iter().enumerate().skip(1) {
        let next = P::from(*point);
        let last = i + 1 == s.points.len();
        let distance = next.sub(previous).len();
        let draw = if distance < reject_below {
            false
        } else if last {
            // The captured endPen route samples the terminal segment even
            // when the tool-one alternation would skip a movement event.
            true
        } else if r.tool_type_raw == 1 && distance < ALTERNATE_BELOW {
            let old = alternate;
            alternate = !alternate;
            !old
        } else {
            alternate = true;
            true
        };
        if draw {
            // Saved redraw moves to the previous midpoint and uses the
            // previous sample as control. Intermediate edges end at their
            // midpoint; the final saved edge ends at the sample itself.
            let end = if last { next } else { previous.mid(next) };
            let q = Quad::new(midpoint, previous, end);
            let mut d = residual;
            while q.length > 0.0 && d <= q.length {
                if points.len() >= max_stamps {
                    return None;
                }
                let p = q.at(d);
                points.push(Point {
                    x: p.x as f64,
                    y: p.y as f64,
                });
                d += SPACING;
            }
            residual = d - q.length;
            midpoint = end;
            previous = next;
        }
        sample_ends[i] = points.len();
    }
    // endPen reads the terminal coordinates through native
    // MotionEvent.GetX/GetY and emits that endpoint as a point stamp.
    if points.len() >= max_stamps {
        return None;
    }
    points.push(*s.points.last()?);
    if let Some(end) = sample_ends.last_mut() {
        *end = points.len();
    }
    let radii = vec![radius; points.len()];
    Some(Ink {
        points,
        radii,
        sample_ends,
        opacity: 1.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoundingBox, StrokeProperties, StrokeRendering, StrokeStyle};
    fn stroke(samples: &[[f64; 2]], width: f32, tool: u16) -> Stroke {
        Stroke {
            rendering: Some(StrokeRendering {
                metadata: None,
                pen_name: Some(PEN.to_owned()),
                advanced_settings: Some("5;".into()),
                tool_type_raw: tool,
                properties: StrokeProperties {
                    compressed: false,
                    replay_only: false,
                    stylus_channels: false,
                    eraser: false,
                    fixed_width: false,
                    millisecond_timestamps: false,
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
                    color_argb: Some(0xff33_6699),
                    pen_size: Some(width),
                    initial_tolerance: Some(2.0),
                    ..StrokeStyle::default()
                },
            }),
            bbox: BoundingBox::default(),
            points: samples
                .iter()
                .map(|[x, y]| Point { x: *x, y: *y })
                .collect(),
            pressures: Vec::new(),
            timestamps: Vec::new(),
            tilts: Vec::new(),
            orientations: Vec::new(),
            color: None,
            pen_width: width,
        }
    }

    fn page_stroke(samples: &[[f64; 2]], width: f32, tool: u16) -> Stroke {
        let mut source = stroke(samples, width, tool);
        let properties = &mut source.rendering.as_mut().unwrap().properties;
        properties.compressed = true;
        properties.top_layer_pen = false;
        source
    }

    #[test]
    fn captured_v5_positions_radii_and_replay_boundaries() {
        use sha2::{Digest, Sha256};
        let turn: &[[f64; 2]] = &[[0., 0.], [10., 0.], [20., 10.]];
        let line: &[[f64; 2]] = &[[0., 0.], [6., 0.], [20., 0.]];
        for (samples, tool, ends, expected) in [
            (
                turn,
                2,
                [1, 6, 25],
                "edbe3a084f107dbb7378c6f49dfa451616ef049b8f78c9deb5b8a08457d13ed5",
            ),
            (
                line,
                1,
                [1, 1, 22],
                "8e7589f8e1c3d6faff01120bf5d07b32dbc70c6cb21c8ef808500d35a3147168",
            ),
            (
                line,
                2,
                [1, 4, 22],
                "d7d62bd2ac04c9caa80578a3690fe4db2155d751721615e62d3f2578c4ed30bd",
            ),
            (
                line,
                3,
                [1, 4, 22],
                "d7d62bd2ac04c9caa80578a3690fe4db2155d751721615e62d3f2578c4ed30bd",
            ),
        ] {
            for pen in [PEN, STRAIGHT_PEN] {
                for setting in ["", "5;"] {
                    for curve in [false, true] {
                        let mut source = page_stroke(samples, 8., tool);
                        let rendering = source.rendering.as_mut().unwrap();
                        rendering.pen_name = Some(pen.into());
                        rendering.advanced_settings = Some(setting.into());
                        rendering.properties.compressed = curve;
                        rendering.style.color_argb = Some(0x80336699);
                        let ink = prepare_for_page(&source).unwrap();
                        assert_eq!(ink.sample_ends, ends);
                        assert_eq!(ink.points.len(), ink.radii.len());
                        let mut hash = Sha256::new();
                        for (point, radius) in ink.points.iter().zip(&ink.radii) {
                            for word in [point.x as f32, point.y as f32, *radius as f32] {
                                hash.update(word.to_le_bytes());
                            }
                        }
                        assert_eq!(format!("{:x}", hash.finalize()), expected);
                        let page = crate::ink::prepare_stroke_for_context(
                            &source,
                            false,
                            crate::ink::InkRenderContext::CanonicalPage,
                        );
                        assert_eq!(page.support, crate::InkSupport::Reconstructed);
                        assert_eq!(page.sample_ends.as_deref(), Some(ends.as_slice()));
                        assert_eq!(page.opacity, f64::from(128.0_f32 / 255.));
                        let preview = crate::ink::prepare_stroke(&source, false);
                        assert_eq!(preview.support, crate::InkSupport::Approximate);
                        assert!(preview.sample_ends.is_none());
                    }
                }
            }
        }
    }

    #[test]
    fn model_tolerance_boundary_vectors_match_native_bits() {
        let alternated = [
            0x0, 0x3f7ffbf4, 0x3fe38c67, 0x4031c686, 0x407ffff4, 0x40800000,
        ];
        let continuous = [
            0x0, 0x3f7ffff4, 0x3fe38e37, 0x4031c71a, 0x407ffffc, 0x40800000,
        ];
        for tool in [1, 2] {
            let mut source = page_stroke(&[[0., 0.], [2., 0.], [4., 0.]], 9., tool);
            for tolerance in [0., 1., 2.0_f32.next_down(), 2., 2.0_f32.next_up()] {
                source.rendering.as_mut().unwrap().style.initial_tolerance = Some(tolerance);
                let ink = prepare_for_page(&source).unwrap();
                let xs: Vec<_> = ink.points.iter().map(|p| (p.x as f32).to_bits()).collect();
                let expected = if tool == 1 || tolerance > 2. {
                    alternated
                } else {
                    continuous
                };
                assert_eq!(xs, expected);
                assert!(ink.points.iter().all(|p| p.y == 0.));
            }
            for invalid in [-1., f32::INFINITY, f32::NAN] {
                source.rendering.as_mut().unwrap().style.initial_tolerance = Some(invalid);
                assert!(prepare_for_page(&source).is_none());
            }
        }
    }

    #[test]
    fn canonical_page_gate_rejects_unproven_marker3_inputs() {
        let mut finger = page_stroke(&[[0., 0.], [20., 0.]], 4., 1);
        for (size, admitted) in [(3.99, false), (4., true), (9., true), (9.01, false)] {
            finger.rendering.as_mut().unwrap().style.pen_size = Some(size);
            assert_eq!(prepare_for_page(&finger).is_some(), admitted);
        }
        let valid = page_stroke(&[[0., 0.], [20., 0.]], 8., 2);
        assert!(prepare_for_page(&valid).is_some());

        let mut rejected = valid.clone();
        rejected.rendering.as_mut().unwrap().properties.eraser = true;
        assert!(prepare_for_page(&rejected).is_none());

        let mut rejected = valid.clone();
        rejected.rendering.as_mut().unwrap().advanced_settings = None;
        assert!(prepare_for_page(&rejected).is_none());

        let mut rejected = valid.clone();
        rejected.rendering.as_mut().unwrap().tool_type_raw = 4;
        assert!(prepare_for_page(&rejected).is_none());

        let mut rejected = valid.clone();
        rejected.rendering.as_mut().unwrap().pen_name =
            Some("com.samsung.android.sdk.pen.pen.preload.Marker".to_owned());
        assert!(prepare_for_page(&rejected).is_none());

        let mut rejected = valid.clone();
        rejected.rendering.as_mut().unwrap().properties.fixed_width = true;
        assert!(prepare_for_page(&rejected).is_none());

        let mut rejected = valid.clone();
        rejected.rendering.as_mut().unwrap().style.color_argb = None;
        assert!(prepare_for_page(&rejected).is_none());

        let mut tap = valid;
        tap.points.truncate(1);
        assert!(prepare_for_page(&tap).is_none());
    }

    #[cfg(feature = "serde")]
    #[test]
    fn single_saved_sample_has_terminal_stamp_but_no_page_route() {
        let source = stroke(&[[3., 4.]], 4., 2);
        let ink = prepare(&source).unwrap();
        assert_eq!(ink.sample_ends, [1, 2]);
        assert_eq!(ink.points, [Point { x: 3., y: 4. }; 2]);
        assert_eq!(ink.radii, [2.5, 2.5]);
        assert!(prepare_for_page(&source).is_none());
    }

    #[test]
    fn canonical_page_sampler_stops_at_output_stamp_budget() {
        let source = page_stroke(&[[0., 0.], [70_000., 0.]], 8., 2);
        assert!(prepare_for_page(&source).is_none());
    }

    #[test]
    fn saved_size_controls_radius_independently_of_presentation_width() {
        let mut source = page_stroke(&[[0., 0.], [20., 0.]], 8., 2);
        source.pen_width = 1.07;
        for (size, radius) in [(0.4, 0.), (1., 1.), (1.9, 1.), (2., 1.5), (8., 4.5)] {
            source.rendering.as_mut().unwrap().style.pen_size = Some(size);
            let ink = prepare_for_page(&source).unwrap();
            assert!(!ink.radii.is_empty());
            assert!(ink.radii.iter().all(|r| *r == radius));
        }
        for size in [None, Some(f32::NAN), Some(-1.), Some(801.)] {
            source.rendering.as_mut().unwrap().style.pen_size = size;
            assert!(prepare_for_page(&source).is_none());
        }
    }

    #[test]
    fn zero_width_admission_keeps_existing_version_and_style_gates() {
        let mut stroke = page_stroke(&[[0., 0.], [20., 0.]], 0., 2);
        for tool in [2, 3] {
            stroke.rendering.as_mut().unwrap().tool_type_raw = tool;
            for setting in ["", "5;"] {
                stroke.rendering.as_mut().unwrap().advanced_settings = Some(setting.into());
                let paint = prepare_for_page(&stroke).unwrap();
                assert!(!paint.radii.is_empty() && paint.radii.iter().all(|radius| *radius == 0.0));
            }
        }
        for change in 0..6 {
            let mut rejected = stroke.clone();
            let rendering = rejected.rendering.as_mut().unwrap();
            match change {
                0 => rendering.tool_type_raw = 1,
                1 => rendering.advanced_settings = None,
                2 => rendering.advanced_settings = Some("4;".into()),
                3 => rendering.style.pen_size = Some(-0.01),
                4 => rendering.style.pen_size = Some(f32::NAN),
                _ => rendering.properties.eraser = true,
            }
            assert!(prepare_for_page(&rejected).is_none(), "gate {change}");
        }
    }
}
