//! TapePen V1 strips in saved page drawings.

mod pattern;
mod shape;

use super::{StrokeDispatch, StrokeRequest};
use crate::render::RenderTheme;
use crate::render::vector::{self, LineCap, Paint, Scene, Styled};
use crate::{BoundingBox, Color, PreparedStroke, Stroke, StrokeRendering};

pub(super) struct TapePlan<'a> {
    stroke: &'a Stroke,
    fill: TapeFill<'a>,
}

enum TapeFill<'a> {
    Solid(Color),
    Crosses(shape::Strip<'a>),
}

impl<'a> TapePlan<'a> {
    pub(super) fn prepare(stroke: &'a Stroke) -> Option<Self> {
        let saved = stroke.rendering.as_ref()?;
        if saved
            .metadata
            .as_ref()?
            .rotation_degrees
            .is_some_and(|v| v != 0.)
        {
            return None;
        }
        let fill = match saved.tool_type_raw {
            0 => TapeFill::Solid(saved_solid_color(stroke, saved)?),
            2 => TapeFill::Crosses(pattern::strip(stroke, saved)?),
            _ => return None,
        };
        Some(Self { stroke, fill })
    }

    #[cfg(feature = "pdf")]
    pub(super) fn solid_color(&self) -> Option<Color> {
        match self.fill {
            TapeFill::Solid(color) => Some(color),
            TapeFill::Crosses(_) => None,
        }
    }

    fn vector_paint(&self, theme: RenderTheme) -> Option<PreparedStroke<'a>> {
        let (color, bounds) = match &self.fill {
            TapeFill::Solid(color) => (
                theme.foreground(Some(*color)),
                horizontal_bounds(self.stroke)?,
            ),
            TapeFill::Crosses(strip) => (pattern::FIELD_COLOR.into(), strip.bounds),
        };
        Some(PreparedStroke::saved_polyline(self.stroke, color, bounds))
    }

    pub(super) fn render(&self, svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
        match &self.fill {
            TapeFill::Solid(_) => {
                let Some(paint) = self.vector_paint(request.page.theme) else {
                    return StrokeDispatch::Fallback;
                };
                svg.with_replay_stroke(request.replay_index, |svg, replay| {
                    svg.push(
                        vector::polyline(&paint.points, replay)
                            .fill(Paint::None)
                            .stroke(Paint::from_hex(&paint.color))
                            .stroke_width(paint.width)
                            .line_cap(LineCap::Butt),
                    );
                });
            }
            TapeFill::Crosses(strip) => {
                let Some(pattern) = pattern::prepare(strip, request.page.viewport[0]) else {
                    return StrokeDispatch::Fallback;
                };
                let budget = &request.page.budgets.tape_remaining_work;
                let Some(remaining) = budget
                    .get()
                    .checked_sub(pattern.work() + self.stroke.points.len())
                else {
                    return StrokeDispatch::Fallback;
                };
                let Some((path, stamps)) = strip.path(request.replay_index.is_some(), remaining)
                else {
                    budget.set(0);
                    return StrokeDispatch::Fallback;
                };
                budget.set(remaining - stamps);
                svg.with_replay_stroke(request.replay_index, |svg, _| {
                    pattern.render(svg, path.finish())
                });
            }
        }
        StrokeDispatch::Handled
    }

    pub(super) fn replay(
        &self,
        theme: RenderTheme,
        page_width: Option<u32>,
    ) -> Option<PreparedStroke<'a>> {
        // Without a viewport the SDK can report the nominal color and bounds.
        if let (TapeFill::Crosses(strip), Some(width)) = (&self.fill, page_width) {
            pattern::prepare(strip, width)?;
        }
        self.vector_paint(theme)
    }
}

fn saved_solid_color(stroke: &Stroke, saved: &StrokeRendering) -> Option<Color> {
    // Both captured variants retain pattern index 1 and scale 4. Only the
    // patterned strips have color type 2. Never paint those as a solid RGB.
    let flags = saved.properties;
    let style = &saved.style;
    let argb = style.color_argb?;
    let size = style.pen_size?;
    if flags.reveal_mode
        || flags.eraser
        || flags.replay_only
        || flags.alpha_lock
        || flags.generated
        || flags.rainbow_effect
        || flags.top_layer_pen
        || !matches!(style.color_type_raw, None | Some(0))
        || !matches!(style.line_type_raw, None | Some(0))
        || !matches!(style.stroke_type_raw, None | Some(0))
        || style.gradient_colors_argb.is_some()
        || style.first_unparsed_field.is_some()
        || !style.trailing_data.is_empty()
        || argb >> 24 != 0xff
        || stroke.color != Some(crate::theme::argb_rgb(argb))
        || !(0.4..=800.0).contains(&size)
        || style.fixed_width != Some(size)
        || stroke.pen_width != size
    {
        return None;
    }

    stroke.color
}

fn horizontal_bounds(stroke: &Stroke) -> Option<BoundingBox> {
    // The exported straight strip spans the sample endpoints and the full
    // saved size. A normal stroked path would rotate the nib on diagonals.
    let first = stroke.points.first()?;
    let last = stroke.points.last()?;
    if !first.y.is_finite() || !first.x.is_finite() || first.x == last.x {
        return None;
    }
    let mut previous = first.x;
    for point in &stroke.points[1..] {
        if point.y != first.y
            || !point.x.is_finite()
            || (first.x < last.x && point.x < previous)
            || (first.x > last.x && point.x > previous)
        {
            return None;
        }
        previous = point.x;
    }

    let half_width = f64::from(stroke.pen_width) / 2.;
    Some(BoundingBox {
        x_min: first.x.min(last.x),
        x_max: first.x.max(last.x),
        y_min: first.y - half_width,
        y_max: first.y + half_width,
    })
}

#[cfg(test)]
mod tests {
    use super::super::handwriting::prepare_replay;
    use super::*;
    use crate::ink::test_strokes::saved_pen;
    const TAPE_PEN: &str = "com.samsung.android.sdk.pen.pen.preload.TapePen";
    use crate::render::tests::render_objects;
    use crate::render::{
        RenderOptions, prepare_stroke_for_page, prepare_stroke_for_page_with_theme,
    };
    use crate::{Point, StrokeStyle};

    fn solid_tape() -> Stroke {
        let mut stroke = saved_pen(0);
        let saved = stroke.rendering.as_mut().unwrap();
        saved.pen_name = Some(TAPE_PEN.into());
        saved.advanced_settings = Some("1;".into());
        saved.tool_type_raw = 0;
        saved.style = StrokeStyle {
            pen_size: Some(18.0),
            fixed_width: Some(18.0),
            color_argb: Some(0xffdb_f0e4),
            pattern_index: Some(1),
            pattern_scale: Some(4.0),
            ..StrokeStyle::default()
        };
        stroke.color = Some(crate::theme::argb_rgb(0xffdb_f0e4));
        stroke.pen_width = 18.0;
        stroke.points = [10.0, 25.0, 40.0].map(|x| Point { x, y: 20.0 }).into();
        stroke.pressures = vec![0.5; 3];
        stroke.tilts = vec![0.; 3];
        stroke.orientations = vec![0.; 3];
        stroke.timestamps = vec![0, 10, 20];
        stroke
    }

    #[test]
    fn crosses_are_clipped_to_the_saved_strip_and_reveal_with_its_samples() {
        let mut stroke = saved_pen(0);
        let saved = stroke.rendering.as_mut().unwrap();
        saved.pen_name = Some(TAPE_PEN.into());
        saved.advanced_settings = Some("1;".into());
        stroke.pen_width = 54.;
        saved.style.fixed_width = Some(54.);
        saved.style.pen_size = Some(54.);
        saved.style.color_type_raw = Some(2);
        saved.style.pattern_index = Some(1);
        saved.style.pattern_scale = Some(4.);
        saved.style.initial_tolerance = None;
        for replay in [false, true] {
            let svg = render_objects(vec![stroke.clone().into()], replay);
            let tree = roxmltree::Document::parse(&svg).unwrap();
            let clip = tree
                .descendants()
                .find(|n| {
                    n.has_tag_name("clipPath")
                        && n.children().any(|child| child.has_tag_name("path"))
                })
                .unwrap();
            let boundary = clip.children().find(|n| n.has_tag_name("path")).unwrap();
            assert_eq!(boundary.has_attribute("data-replay-lengths"), replay);
            assert_eq!(boundary.attribute("d").unwrap().matches('M').count(), 1);
            let shadow = tree
                .descendants()
                .find(|n| n.has_tag_name("rect") && n.attribute("fill-opacity") == Some("0.2"))
                .unwrap();
            let url = format!("url(#{})", clip.attribute("id").unwrap());
            assert_eq!(shadow.attribute("clip-path"), Some(url.as_str()));
            assert!(shadow.has_attribute("transform"));
            assert!(svg.contains("#c8e9f1") && svg.contains("#3f5480"));
        }
        let theme = RenderTheme::for_canvas(false);
        let plan = TapePlan::prepare(&stroke).unwrap();
        let metadata = plan.replay(theme, None).unwrap();
        assert_eq!(metadata.color, "#c8e9f1");
        assert_eq!(
            plan.replay(theme, Some(1080)).unwrap().bounds,
            metadata.bounds
        );
        assert!(plan.replay(theme, Some(0)).is_none());
        let mut oversized = stroke.clone();
        oversized.points.push(Point { x: 1070., y: 1890. });
        let paint = crate::prepare_stroke_for_viewport_with_theme(
            &oversized,
            theme,
            &RenderOptions::default(),
            [1080, 1920],
        );
        assert_ne!(paint.color, "#c8e9f1");
        stroke.rendering.as_mut().unwrap().style.pattern_index = Some(2);
        assert!(prepare_replay(&stroke, RenderTheme::for_canvas(false), None).is_none());
    }

    #[test]
    fn solid_tape_preserves_full_size_and_flat_ends_in_page_and_replay() {
        let stroke = solid_tape();
        for replay in [false, true] {
            let svg = render_objects(vec![stroke.clone().into()], replay);
            let tree = roxmltree::Document::parse(&svg).unwrap();
            let strip = tree
                .descendants()
                .find(|n| n.has_tag_name("polyline"))
                .unwrap();
            assert_eq!(strip.attribute("stroke"), Some("#dbf0e4"));
            assert_eq!(strip.attribute("stroke-width"), Some("18"));
            assert_eq!(strip.attribute("stroke-linecap"), Some("butt"));
            assert_eq!(
                strip
                    .attribute("data-replay-lengths")
                    .map(|s| s.split(',').count()),
                replay.then_some(3)
            );
        }
        let paint = prepare_stroke_for_page(&stroke, false);
        assert_eq!(paint.width, 18.0);
        assert_eq!(paint.opacity, 1.0);
        assert!(paint.segment_widths.is_none());
        assert_eq!(paint.points.as_ref(), stroke.points.as_slice());
        assert_eq!(
            paint.bounds,
            Some(BoundingBox {
                x_min: 10.0,
                x_max: 40.0,
                y_min: 11.0,
                y_max: 29.0
            })
        );
        assert!(
            crate::prepare_stroke(&stroke, false)
                .segment_widths
                .is_some()
        );
    }

    #[test]
    fn solid_tape_follows_the_resolved_theme_in_both_replay_paths() {
        let mut stroke = solid_tape();
        stroke.points.reverse();
        stroke.color = Some(crate::theme::argb_rgb(0xff00_0000));
        stroke.rendering.as_mut().unwrap().style.color_argb = Some(0xff00_0000);
        let theme = RenderTheme::for_canvas(true);
        let paint = prepare_stroke_for_page_with_theme(&stroke, theme, &RenderOptions::default());
        assert_eq!(paint.color, theme.foreground(stroke.color));
        assert_eq!(paint.color, prepare_stroke_for_page(&stroke, true).color);
        assert_eq!(paint.width, 18.0);
    }

    #[cfg(feature = "pdf")]
    #[test]
    fn pdf_paints_one_full_width_strip_with_flat_caps() {
        use crate::render::tests::{document, page_with_uncolored_stroke};

        let mut page = page_with_uncolored_stroke();
        page.objects = vec![solid_tape().into()];
        let bytes = crate::render_document_pdf(
            &document(page),
            &RenderOptions::default(),
            &crate::PdfOptions::default(),
        )
        .unwrap();
        let pdf = lopdf::Document::load_mem(&bytes).unwrap();
        let content = pdf.get_page_content(pdf.get_pages()[&1]).unwrap();
        let ops = lopdf::content::Content::decode(&content)
            .unwrap()
            .operations;
        let widths: Vec<_> = ops
            .iter()
            .filter(|op| op.operator == "w")
            .map(|op| op.operands[0].as_float().unwrap())
            .collect();
        assert_eq!(widths, [18.0]);
        assert!(ops.iter().any(|op| op.operator == "S"));
        assert!(
            ops.iter()
                .filter(|op| op.operator == "J")
                .all(|op| op.operands[0].as_i64().unwrap() == 0)
        );
    }

    #[test]
    fn unsupported_tape_keeps_the_existing_fallback() {
        let source = solid_tape();
        let changes: &[fn(&mut crate::StrokeRendering)] = &[
            |s| s.style.color_type_raw = Some(2),
            |s| s.style.color_argb = None,
            |s| s.style.color_argb = Some(0x80db_f0e4),
            |s| s.style.fixed_width = Some(12.0),
            |s| s.properties.reveal_mode = true,
            |s| s.style.first_unparsed_field = Some(11),
            |s| s.style.trailing_data.push(1),
            |s| s.metadata.as_mut().unwrap().rotation_degrees = Some(5.),
            |s| s.advanced_settings = Some("2;".into()),
            |s| s.metadata = None,
        ];
        for change in changes {
            let mut stroke = source.clone();
            change(stroke.rendering.as_mut().unwrap());
            assert!(prepare_replay(&stroke, RenderTheme::for_canvas(false), None).is_none());
        }
        let mut diagonal = source;
        diagonal.points[1].y += 1.0;
        assert!(prepare_replay(&diagonal, RenderTheme::for_canvas(false), None).is_none());
    }
}
