//! Dispatch saved strokes in the same order for SVG, replay and retained PDF scenes.

mod crayon2;

use super::*;
use crate::PageObject;
use crate::ink::calligraphy::CalligraphySession;
use crate::model::ObjectPlacement;
/// One scene owns its pen profiles and shares its budgets across all paint passes.
pub(super) struct StrokeRenderer<'a> {
    theme: RenderTheme,
    viewport: [u32; 2],
    slice: Option<PageSlice>,
    options: &'a RenderOptions,
    simplebrush_profile: Option<simplebrush::Profile>,
    montblanc_mode: MontblancMode,
    pub(super) budgets: RenderBudgets,
}

impl<'a> StrokeRenderer<'a> {
    pub(super) fn new(
        theme: RenderTheme,
        viewport: [u32; 2],
        slice: Option<PageSlice>,
        options: &'a RenderOptions,
    ) -> Self {
        Self {
            theme,
            viewport,
            slice,
            options,
            simplebrush_profile: simplebrush::resolve_profile(options),
            montblanc_mode: MontblancMode::from_options(options),
            budgets: RenderBudgets::new(options),
        }
    }

    pub(super) fn begin_pass(&self, replay: bool) -> StrokePass<'_> {
        StrokePass {
            page: self,
            next_replay_index: replay.then_some(0),
            calligraphy: CalligraphySession::new(),
        }
    }

    pub(super) fn render(
        &self,
        svg: &mut Scene,
        stroke: &Stroke,
        placement: ObjectPlacement,
        replay_index: Option<usize>,
        calligraphy: &mut CalligraphySession,
    ) {
        let request = StrokeRequest {
            page: self,
            stroke,
            replay_index,
        };
        if placement == ObjectPlacement::Native
            && request.is_full_page()
            && request.try_render_full_page(svg) == StrokeDispatch::Handled
        {
            return;
        }
        if stroke.points.len() < 2 {
            return;
        }
        match placement {
            ObjectPlacement::Promoted => {
                let mut paint = crate::prepare_stroke(stroke, false);
                apply_context_stroke_theme(stroke, self.theme, &mut paint);
                render_page_stroke_paint(svg, &paint, replay_index, None);
            }
            ObjectPlacement::Native => request.render_native(svg, calligraphy),
        }
    }
}

/// The replay cursor follows stored order, even when a different pass paints a root.
pub(super) struct StrokePass<'a> {
    page: &'a StrokeRenderer<'a>,
    next_replay_index: Option<usize>,
    calligraphy: CalligraphySession,
}

impl StrokePass<'_> {
    pub(super) fn skip_object(&mut self, object: &PageObject) {
        if let Some(index) = &mut self.next_replay_index {
            *index += object.stroke_count();
        }
    }

    pub(super) fn finish_batch(&mut self) {
        self.calligraphy.reset();
    }

    pub(super) fn paint(&mut self, svg: &mut Scene, stroke: &Stroke, placement: ObjectPlacement) {
        self.page.render(
            svg,
            stroke,
            placement,
            self.next_replay_index,
            &mut self.calligraphy,
        );
        if let Some(index) = &mut self.next_replay_index {
            *index += 1;
        }
    }
}

#[derive(Clone, Copy)]
struct StrokeRequest<'a> {
    page: &'a StrokeRenderer<'a>,
    stroke: &'a Stroke,
    replay_index: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[must_use]
pub(super) enum StrokeDispatch {
    Handled,
    Fallback,
}

impl StrokeRequest<'_> {
    fn is_full_page(self) -> bool {
        self.replay_index.is_none() && self.page.slice.is_none()
    }

    fn try_render_full_page(self, svg: &mut Scene) -> StrokeDispatch {
        use StrokeDispatch::Handled;
        if crayon2::try_render(svg, self) == Handled {
            return Handled;
        }
        let (context, stroke) = (self.page, self.stroke);
        #[cfg(feature = "pdf")]
        if context.options.old_pencil_pdf_profile
            && context.budgets.old_pencil_pdf_remaining_forms.get() > 0
            && context.viewport == [1920, 1080]
            && old_pencil::render_pdf(
                svg,
                stroke,
                context.theme,
                &context.budgets.old_pencil_remaining_stamps,
                &context.budgets.old_pencil_remaining_points,
            )
        {
            context
                .budgets
                .old_pencil_pdf_remaining_forms
                .set(context.budgets.old_pencil_pdf_remaining_forms.get() - 1);
            return StrokeDispatch::Handled;
        }
        #[cfg(feature = "pdf")]
        if let Some(profile) = context.options.legacy_marker_vector_profile
            && legacy_marker_vector::render(
                svg,
                stroke,
                context.theme,
                context.viewport,
                profile,
                &mut context.budgets.legacy_marker_budget.borrow_mut(),
            )
        {
            return StrokeDispatch::Handled;
        }
        if let Some(view) = context.options.inkpen2_half_grid_viewport
            && context.options.inkpen2_profile.is_some_and(|p| {
                matches!(
                    (p.screen_width, p.screen_height),
                    (1440, 2560) | (2560, 1440)
                )
            })
            && view.width.checked_mul(2) == Some(context.viewport[0])
            && view.height.checked_mul(2) == Some(context.viewport[1])
            && let Some(rendering) = stroke.rendering.as_ref()
            && rendering
                .style
                .color_argb
                .is_some_and(|argb| argb >> 24 == 255)
            && let Some(ink) = prepare_inkpen2_internal(
                stroke,
                context.options.inkpen2_profile,
                context.theme,
                Some(InkPen2V1OutputScale::Half),
                true,
            )
            && inkpen2_half_grid::render(svg, &ink, view, &context.budgets.inkpen2_half_grid_budget)
        {
            return StrokeDispatch::Handled;
        }
        StrokeDispatch::Fallback
    }
    fn render_native(self, svg: &mut Scene, calligraphy: &mut CalligraphySession) {
        let stroke = self.stroke;
        let theme = self.page.theme;
        let viewport = self.page.viewport;
        let replay_index = self.replay_index;
        let slice = self.page.slice;
        let full_page = self.is_full_page();
        let options = self.page.options;
        let budgets = &self.page.budgets;
        if try_render_fountain_profile(svg, stroke, theme, replay_index, slice, options)
            == StrokeDispatch::Handled
        {
            return;
        }
        if let Some(profile) = options.chinesebrush_profile
            && (options
                .chinesebrush_fwidth_output_profile
                .is_none_or(|output| {
                    output.pixels_per_page_unit.is_finite() && output.pixels_per_page_unit > 0.0
                }))
            && let Some(ink) =
                chinesebrush::prepare(stroke, profile, options.chinesebrush_fwidth_output_profile)
        {
            chinesebrush::render(svg, &ink, replay_index);
            return;
        }
        if options.old_pencil_svg_profile
            && full_page
            && viewport == [1920, 1080]
            && old_pencil::render(
                svg,
                stroke,
                theme,
                &budgets.old_pencil_remaining_stamps,
                &budgets.old_pencil_remaining_points,
            )
        {
            return;
        }
        if let Some(profile) = options.pencil3_profile
            && let Some(ink) = prepare_pencil3_v3(stroke, profile, theme, viewport)
        {
            let context = pencil3_paint_context(profile);
            let page_y_range = slice.map(|slice| {
                let top = f64::from(slice.y());
                (top, top + f64::from(slice.height()))
            });
            if pencil3::render_slice(svg, &ink, context, replay_index, page_y_range) {
                return;
            }
        }
        if let Some(profile) = options.airbrush_profile
            && airbrush::try_render(svg, stroke, theme, viewport, profile, replay_index)
        {
            return;
        }
        if full_page
            && try_render_montblanc_profile(
                svg,
                stroke,
                theme,
                viewport,
                self.page.montblanc_mode,
                &budgets.montblanc_remaining_patches,
            ) == StrokeDispatch::Handled
        {
            return;
        }
        // SimpleBrush stamps lack source-sample and terminal boundaries for replay.
        if replay_index.is_none()
            && simplebrush::try_render(
                svg,
                stroke,
                theme,
                viewport,
                slice,
                self.page.simplebrush_profile,
                budgets,
            ) == StrokeDispatch::Handled
        {
            return;
        }
        if replay_index.is_none()
            && let Some(scale) = options.inkpen2_v1_output_scale
            && let Some(ink) = prepare_inkpen2_v1(stroke, options.inkpen2_profile, theme, scale)
        {
            render_inkpen2_v9(svg, &ink, None);
            return;
        }
        if let Some(ink) = prepare_inkpen2_v9(stroke, options.inkpen2_profile, theme) {
            render_inkpen2_v9(svg, &ink, replay_index);
            return;
        }
        if viewport.iter().all(|dimension| *dimension > 0)
            && let Some(ink) = crate::ink::prepare_magicpen_v1_source(stroke)
            && let Some(path) = magicpen_v1_vector_path(
                &ink,
                replay_index.is_some(),
                options
                    .magicpen_output_scale
                    .filter(|scale| matches!(scale, 1 | 2 | 4))
                    .filter(|_| full_page)
                    .unwrap_or(1),
            )
        {
            let color = theme.stroke_foreground(stroke, ink.argb);
            let opacity = f64::from((ink.argb >> 24) as u8) / 255.0;
            if options.magicpen_host_minimum_dot_grid
                && options.magicpen_output_scale == Some(1)
                && full_page
                && let Some(cell) = magicpen_minimum_dot_cell(&ink.records, viewport)
            {
                if let MagicPenMinimumDot::Cell { x, y, alpha } = cell {
                    svg.push(
                        Rectangle::new()
                            .x(f64::from(x))
                            .y(f64::from(y))
                            .width(1.0)
                            .height(1.0)
                            .fill(Paint::from_hex(&color))
                            .fill_opacity(alpha * opacity),
                    );
                }
                return;
            }
            svg.with_replay_stroke(replay_index, |svg, _| {
                let path = path.fill(Paint::from_hex(&color));
                if opacity == 1.0 {
                    svg.push(path);
                } else {
                    svg.push(Group::new().opacity(opacity).add(path));
                }
            });
            return;
        }
        if viewport.iter().all(|dimension| *dimension > 0)
            && let Some((path, argb)) =
                page_inkpen_vector_path(stroke, options, replay_index.is_some())
        {
            let color = theme.stroke_foreground(stroke, argb);
            let opacity = f64::from((argb >> 24) as u8) / 255.0;
            svg.with_replay_stroke(replay_index, |svg, _| {
                let path = path.fill(Paint::from_hex(&color));
                svg.push(Group::new().opacity(opacity).add(path));
            });
            return;
        }
        match crate::ink::calligraphy::prepare_model_stroke(calligraphy, stroke) {
            crate::ink::calligraphy::CalligraphyAdmission::Mesh(mesh) => {
                let outcome = svg.with_replay_stroke(replay_index, |svg, replay| {
                    calligraphy::render_model(svg, &mesh, replay)
                });
                if outcome.is_ok() {
                    return;
                }
            }
            crate::ink::calligraphy::CalligraphyAdmission::NotCalligraphy
            | crate::ink::calligraphy::CalligraphyAdmission::Unsupported(_) => {}
        }
        let mut paint = if let Some(scale) = options.fountain_v16_output_scale() {
            prepare_context_stroke_with_fountain_v16_scale(stroke, theme, scale)
        } else {
            prepare_context_stroke_with_theme(stroke, theme)
        };
        if full_page
            && let Some(profile) = options.defaultpen_output_scale
            && paint.ordered_disk_replay.is_some()
            && let Some(radii) = paint.dot_radii.as_mut()
        {
            let scale = match profile {
                DefaultPenOutputScale::Half => 0.5,
                DefaultPenOutputScale::One => 1.0,
                DefaultPenOutputScale::Two => 2.0,
                DefaultPenOutputScale::Four => 4.0,
                DefaultPenOutputScale::Eight => 8.0,
            };
            for radius in radii {
                *radius = (*radius - 0.2 / scale).max(0.0);
            }
        }
        if paint.profile == Some("Marker3")
            && paint
                .dot_radii
                .as_ref()
                .is_some_and(|radii| !radii.is_empty() && radii.iter().all(|&radius| radius == 0.0))
        {
            return;
        }
        if full_page
            && try_render_marker_output_profile(svg, stroke, &paint, options, budgets)
                == StrokeDispatch::Handled
        {
            return;
        }
        if full_page
            && matches!(options.marker4_v7_finger_output_scale, Some(1 | 2 | 4))
            && let Some(ink) = crate::ink::marker4::prepare_v7_finger_bounded(
                stroke,
                &budgets.marker4_v7_remaining_stamps,
            )
        {
            paint.replace_geometry(crate::ink::PreparedGeometry::RectangularStamps {
                points: ink.points,
                sample_ends: ink.sample_ends,
                stamp: ink.stamp,
            });
            paint.opacity = ink.opacity;
        }
        if replay_index.is_none()
            && let Some(profile) = options.legacy_marker_centerline_profile
            && let Some(points) = crate::ink::legacy_marker_mesh::prepare(
                stroke,
                [profile.screen_width, profile.screen_height],
            )
        {
            paint.replace_geometry(crate::ink::PreparedGeometry::UnindexedPolyline { points });
            if let Some((argb, size)) = stroke.rendering.as_ref().and_then(|r| {
                if matches!(r.advanced_settings.as_deref(), Some("" | "1;")) {
                    Some((r.style.color_argb.unwrap_or(0xff00_0000), r.style.pen_size?))
                } else {
                    None
                }
            }) {
                paint.width = f64::from(size.clamp(0.4, 800.0).trunc());
                paint.opacity = f64::from(argb >> 24) / 255.0;
                paint.color = theme.stroke_foreground(stroke, argb);
            }
        }
        if paint.profile == Some("FountainPen")
            && paint.dot_directions.is_some()
            && let Some(profile) = options.fountain_v14_output_scale_profile
            && fountain::valid_v14_scale(profile.pixels_per_page_unit)
        {
            crate::ink::apply_fountain_v14_output_scale(
                &mut paint,
                stroke,
                profile.pixels_per_page_unit,
            );
        }
        render_page_stroke_paint(svg, &paint, self.replay_index, self.page.slice);
    }
}
