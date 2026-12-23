//! Saved Marker3 V5 centerline stamps, measured against the pinned native
//! ObjectStroke redraw. The mask and composite shaders remain separate.
use super::path::{P, Quad};
use crate::{Point, Stroke, StrokeRendering};

const PEN: &str = "com.samsung.android.sdk.pen.pen.preload.Marker3";
const STRAIGHT_PEN: &str = "com.samsung.android.sdk.pen.pen.preload.StraightMarker";
const SPACING: f32 = 1.0;
const ALTERNATE_BELOW: f32 = 20.0;
const MAX_INPUT_SAMPLES: usize = 100_000;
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

fn supports_page_samples(s: &Stroke, rendering: &StrokeRendering) -> bool {
    // The captured Drawing caller requires at least two source events.
    let [start, .., end] = s.points.as_slice() else {
        return false;
    };
    let properties = &rendering.properties;
    if !properties.stylus_channels && !properties.millisecond_timestamps {
        return matches!(rendering.tool_type_raw, 1..=3);
    }

    // The handwriting worksheet records V5 pen swipes with pressure, tilt
    // and orientation. Pressure varies along each swipe but the tip does not.
    let count = s.points.len();
    if rendering.pen_name.as_deref() != Some(PEN)
        || rendering.advanced_settings.as_deref() != Some("5;")
        || !properties.compressed
        || !properties.top_layer_pen
        || !properties.binary_added
        || s.pen_width < 1.
        || rendering.style.pen_size != Some(s.pen_width)
        || rendering.style.first_unparsed_field.is_some()
        || !rendering.style.trailing_data.is_empty()
        || !properties.stylus_channels
        || !properties.millisecond_timestamps
        || rendering.style.gradient_colors_argb.is_some()
        || count > MAX_INPUT_SAMPLES
        || s.timestamps.len() != count
        || [&s.pressures, &s.tilts, &s.orientations]
            .iter()
            .any(|values| values.len() != count || values.iter().any(|v| !v.is_finite()))
    {
        return false;
    }
    match rendering.tool_type_raw {
        2 => true,
        // The straight marker on the worksheet has tool 0, uniform pressure
        // and collinear coordinates, even though its straighten flag is clear.
        0 => {
            start != end
                && s.pressures.windows(2).all(|pair| pair[0] == pair[1])
                && s.points.iter().all(|p| {
                    (p.x - start.x) * (end.y - start.y) == (p.y - start.y) * (end.x - start.x)
                })
        }
        _ => false,
    }
}

/// Saved V5 source geometry admitted for canonical-page rendering only.
pub(crate) fn prepare_for_page(s: &Stroke) -> Option<Ink> {
    let rendering = s.rendering.as_ref()?;
    let properties = &rendering.properties;
    let style = &rendering.style;
    let argb = style.color_argb?;
    if (rendering.tool_type_raw == 1
        && !style
            .pen_size
            .is_some_and(|size| (4.0..=9.0).contains(&size)))
        || !matches!(rendering.pen_name.as_deref(), Some(PEN | STRAIGHT_PEN))
        || !matches!(rendering.advanced_settings.as_deref(), Some("" | "5;"))
        || properties.replay_only
        || properties.eraser
        || properties.fixed_width
        || properties.alpha_lock
        || properties.fixed_opacity
        || properties.rainbow_effect
        || properties.straighten
        || properties.generated
        || properties.reveal_mode
        || !matches!(style.stroke_type_raw, None | Some(0))
        || !matches!(style.line_type_raw, None | Some(0))
        || !matches!(style.color_type_raw, None | Some(0))
        || !supports_page_samples(s, rendering)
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
        || !matches!(r.tool_type_raw, 0..=3)
        || s.points.is_empty()
        || s.points.len() > MAX_INPUT_SAMPLES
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
    let radius = if size == 0.0 || r.properties.stylus_channels {
        // The saved stylus swipes have effective diameters 38 and 18 for
        // sizes 38.724 and 18. A single filled path uses the middle of the
        // one-unit coverage fringe rather than its outer edge.
        f64::from(size * 0.5)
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

    const TURN: &[[f64; 2]] = &[[0., 0.], [10., 0.], [20., 10.]];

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

    fn stylus_stroke(samples: &[[f64; 2]], width: f32, tool: u16) -> Stroke {
        let mut source = page_stroke(samples, width, tool);
        let rendering = source.rendering.as_mut().unwrap();
        rendering.properties.top_layer_pen = true;
        rendering.properties.stylus_channels = true;
        rendering.properties.millisecond_timestamps = true;
        rendering.style.color_argb = Some(0x7325_2525);
        source.pressures = vec![0.5; samples.len()];
        source.tilts = vec![0.7; samples.len()];
        source.orientations = vec![0.2; samples.len()];
        source.timestamps = (0..samples.len() as i64).collect();
        source
    }

    type RenderingEdit = fn(&mut StrokeRendering);

    fn assert_rejected_rendering_edits(source: &Stroke, edits: &[(&str, RenderingEdit)]) {
        for &(reason, edit) in edits {
            let mut rejected = source.clone();
            edit(rejected.rendering.as_mut().unwrap());
            assert!(prepare_for_page(&rejected).is_none(), "{reason}");
        }
    }

    #[test]
    fn captured_v5_positions_radii_and_replay_boundaries() {
        use crate::ink::{InkRenderContext::CanonicalPage, prepare_stroke_for_context};
        use sha2::{Digest, Sha256};
        let line: &[[f64; 2]] = &[[0., 0.], [6., 0.], [20., 0.]];
        let selectors = [
            (PEN, "5;", true),
            (PEN, "", false),
            (STRAIGHT_PEN, "5;", false),
            (STRAIGHT_PEN, "", true),
        ];
        for (samples, tools, ends, expected) in [
            (
                TURN,
                &[2][..],
                [1, 6, 25],
                "edbe3a084f107dbb7378c6f49dfa451616ef049b8f78c9deb5b8a08457d13ed5",
            ),
            (
                line,
                &[1][..],
                [1, 1, 22],
                "8e7589f8e1c3d6faff01120bf5d07b32dbc70c6cb21c8ef808500d35a3147168",
            ),
            (
                line,
                &[2, 3][..],
                [1, 4, 22],
                "d7d62bd2ac04c9caa80578a3690fe4db2155d751721615e62d3f2578c4ed30bd",
            ),
        ] {
            for &tool in tools {
                let mut source = page_stroke(samples, 8., tool);
                source.rendering.as_mut().unwrap().style.color_argb = Some(0x80336699);
                for (pen, setting, curve) in selectors {
                    let rendering = source.rendering.as_mut().unwrap();
                    rendering.pen_name = Some(pen.into());
                    rendering.advanced_settings = Some(setting.into());
                    rendering.properties.compressed = curve;
                    let page = prepare_stroke_for_context(&source, false, CanonicalPage);
                    let case = format!("{pen}, tool {tool}, setting {setting:?}, curve {curve}");
                    assert_eq!(page.support, crate::InkSupport::Reconstructed, "{case}");
                    assert_eq!(page.sample_ends.as_deref(), Some(ends.as_slice()), "{case}");
                    assert_eq!(page.opacity, f64::from(128.0_f32 / 255.), "{case}");
                    let radii = page.dot_radii.as_ref().expect("canonical Marker3 stamps");
                    assert_eq!(page.points.len(), radii.len(), "{case}");
                    let mut hash = Sha256::new();
                    for (point, radius) in page.points.iter().zip(radii) {
                        for word in [point.x as f32, point.y as f32, *radius as f32] {
                            hash.update(word.to_le_bytes());
                        }
                    }
                    assert_eq!(format!("{:x}", hash.finalize()), expected, "{case}");
                }
            }
        }
    }

    #[test]
    fn context_free_preview_keeps_marker3_and_straight_marker_approximate() {
        let mut source = page_stroke(TURN, 8., 2);
        for pen in [PEN, STRAIGHT_PEN] {
            source.rendering.as_mut().unwrap().pen_name = Some(pen.into());
            let preview = crate::ink::prepare_stroke(&source, false);
            assert_eq!(preview.support, crate::InkSupport::Approximate, "{pen}");
            assert!(preview.sample_ends.is_none(), "{pen}");
        }
    }

    #[test]
    fn saved_stylus_swipes_use_a_constant_tip_and_the_saved_opacity() {
        use crate::ink::{InkRenderContext::CanonicalPage, prepare_stroke_for_context};

        let mut swipe = stylus_stroke(TURN, 38.724, 2);
        swipe.pressures = vec![0.01, 0.25, 0.1];
        let mut line = stylus_stroke(&[[0., 0.], [6., 0.], [20., 0.]], 18., 0);
        line.rendering.as_mut().unwrap().style.initial_tolerance = None;
        for (source, radius, ends) in [(swipe, 19., [1, 6, 25]), (line, 9., [1, 4, 22])] {
            let page = prepare_stroke_for_context(&source, false, CanonicalPage);
            assert_eq!(page.support, crate::InkSupport::Approximate);
            assert_eq!(page.opacity, f64::from(115.0_f32 / 255.));
            assert_eq!(page.sample_ends.as_deref(), Some(ends.as_slice()));
            let radii = page.dot_radii.as_ref().unwrap();
            assert_eq!(radii.len(), page.points.len());
            assert!(radii.iter().all(|&r| r == radius));
            assert_eq!(page.points.first(), source.points.first());
            assert_eq!(page.points.last(), source.points.last());
        }
    }

    #[test]
    fn inverted_pdf_replay_preserves_chromatic_marker_ink() {
        let mut source = stylus_stroke(TURN, 18., 2);
        let argb = 0x7312_3456;
        source.rendering.as_mut().unwrap().style.color_argb = Some(argb);
        source.color = Some(crate::theme::argb_rgb(argb));
        let page = crate::Page {
            uuid: String::new(),
            width: 100,
            height: 100,
            content_bbox: BoundingBox::default(),
            background_color: None,
            template: None,
            background: crate::PageBackground {
                pdf_paper: Some(vec![crate::PdfPaperRecord {
                    media_id: 7,
                    page_index: 0,
                    rectangle: crate::PdfPaperRectangle::Integer([0, 0, 100, 100]),
                }]),
                ..Default::default()
            },
            objects: Vec::new(),
        };
        let options = crate::RenderOptions {
            invert_pdf_paper: true,
            ..Default::default()
        };
        let theme =
            crate::RenderTheme::for_rendered_page(&page, &Default::default(), &options, &[]);
        let replay = crate::prepare_stroke_for_page_with_theme(&source, theme, &options);
        let dark = crate::prepare_stroke_for_page(&source, true);
        assert!(theme.is_dark());
        assert_eq!(replay.color, "#123456");
        assert_ne!(dark.color, replay.color);
        assert!(replay.dot_radii.is_some());
        assert_eq!(replay.dot_radii, dark.dot_radii);
    }

    #[test]
    fn saved_stylus_route_requires_complete_samples_and_a_known_tool() {
        let mut source = stylus_stroke(TURN, 8., 2);
        assert_rejected_rendering_edits(
            &source,
            &[
                ("curved tool zero", |r| r.tool_type_raw = 0),
                ("finger", |r| r.tool_type_raw = 1),
                ("implicit version", |r| {
                    r.advanced_settings = Some("".into())
                }),
                ("other pen", |r| r.pen_name = Some(STRAIGHT_PEN.into())),
                ("uncompressed", |r| r.properties.compressed = false),
                ("mismatched size", |r| r.style.pen_size = Some(4.)),
                ("missing tilt flag", |r| {
                    r.properties.stylus_channels = false
                }),
                ("missing time flag", |r| {
                    r.properties.millisecond_timestamps = false
                }),
                ("underlay", |r| r.properties.top_layer_pen = false),
                ("gradient", |r| r.style.gradient_colors_argb = Some(vec![0])),
            ],
        );
        assert!(prepare_for_page(&stylus_stroke(TURN, 0.75, 2)).is_none());
        source.tilts[0] = f64::NAN;
        assert!(prepare_for_page(&source).is_none());
        source.tilts.clear();
        assert!(prepare_for_page(&source).is_none());

        let mut line = stylus_stroke(&[[0., 0.], [20., 0.]], 18., 0);
        line.pressures[0] = 0.1;
        assert!(prepare_for_page(&line).is_none());
        line.pressures[0] = 0.5;
        line.timestamps.clear();
        assert!(prepare_for_page(&line).is_none());
        assert!(prepare_for_page(&page_stroke(TURN, 8., 0)).is_none());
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
        assert_rejected_rendering_edits(
            &valid,
            &[
                ("eraser", |r| r.properties.eraser = true),
                ("missing version", |r| r.advanced_settings = None),
                ("tool 4", |r| r.tool_type_raw = 4),
                ("legacy Marker", |r| {
                    r.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Marker".into());
                }),
                ("fixed width", |r| r.properties.fixed_width = true),
                ("missing color", |r| r.style.color_argb = None),
            ],
        );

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
        assert_rejected_rendering_edits(
            &stroke,
            &[
                ("tool 1", |r| r.tool_type_raw = 1),
                ("missing version", |r| r.advanced_settings = None),
                ("version 4", |r| r.advanced_settings = Some("4;".into())),
                ("negative size", |r| r.style.pen_size = Some(-0.01)),
                ("nonfinite size", |r| r.style.pen_size = Some(f32::NAN)),
                ("eraser", |r| r.properties.eraser = true),
            ],
        );
    }
}
