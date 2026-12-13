//! Dispatch saved strokes in the same order for SVG, replay and retained PDF scenes.

mod airbrush;
mod calligraphy;
mod chinesebrush;
mod crayon2;
mod defaultpen;
pub(super) mod marker;
mod montblanc;
mod old_pencil;
#[cfg(all(test, feature = "serde", feature = "pdf"))]
mod pencil2_tests;
mod replay;
mod simplebrush;

use super::*;
use crate::PageObject;
use crate::ink::calligraphy::CalligraphySession;
use crate::model::ObjectPlacement;
use montblanc::MontblancMode;
pub use replay::{
    prepare_stroke_for_page, prepare_stroke_for_page_with_theme,
    prepare_stroke_for_viewport_with_theme,
};
use std::cell::Cell;
/// One scene owns its pen profiles and shares its budgets across all paint passes.
pub(super) struct StrokeRenderer<'a> {
    theme: RenderTheme,
    viewport: [u32; 2],
    slice: Option<PageSlice>,
    options: &'a RenderOptions,
    simplebrush_profile: Option<simplebrush::Profile>,
    montblanc_mode: MontblancMode,
    budgets: RenderBudgets,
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
        // Saved ObjectDrawing requires two source samples. A skipped stroke still
        // has a position in the debugger's stored-order timeline.
        if stroke.points.len() < 2 {
            svg.empty_replay_stroke(replay_index);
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
        if old_pencil::try_render_pdf(svg, self) == Handled {
            return Handled;
        }
        #[cfg(feature = "pdf")]
        if marker::try_render_full_page(svg, self) == Handled {
            return Handled;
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
        if try_render_fountain_profile(svg, stroke, theme, replay_index, slice, options)
            == StrokeDispatch::Handled
        {
            return;
        }
        if chinesebrush::try_render(svg, self) == StrokeDispatch::Handled {
            return;
        }
        if old_pencil::try_render(svg, self) == StrokeDispatch::Handled {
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
        if airbrush::try_render(svg, self) == StrokeDispatch::Handled {
            return;
        }
        if montblanc::try_render(svg, self) == StrokeDispatch::Handled {
            return;
        }
        if simplebrush::try_render(svg, self) == StrokeDispatch::Handled {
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
        if calligraphy::try_render(svg, self, calligraphy) == StrokeDispatch::Handled {
            return;
        }
        let mut paint = if let Some(scale) = options.fountain_v16_output_scale() {
            prepare_context_stroke_with_fountain_v16_scale(stroke, theme, scale)
        } else {
            prepare_context_stroke_with_theme(stroke, theme)
        };
        defaultpen::apply_output_scale(self, &mut paint);
        if marker::try_render_prepared(svg, self, &paint) == StrokeDispatch::Handled {
            return;
        }
        marker::apply_prepared_geometry(self, &mut paint);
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
struct RenderBudgets {
    inkpen2_half_grid_budget: Cell<inkpen2_half_grid::Budget>,
    marker2_remaining_vertices: Cell<usize>,
    crayon2_grid_remaining: Cell<u64>,
    #[cfg(feature = "pdf")]
    legacy_marker_budget: std::cell::RefCell<marker::legacy_marker_vector::SourcePageBudget>,
    // Shared across all passes in this composition; each scene gets its own budget.
    #[cfg(feature = "pdf")]
    old_pencil_pdf_remaining_forms: Cell<usize>,
    marker4_v7_remaining_stamps: Cell<usize>,
    old_pencil_remaining_stamps: Cell<usize>,
    old_pencil_remaining_points: Cell<usize>,
    simplebrush_remaining_stamps: Cell<usize>,
    simplebrush_long_remaining_stamps: Cell<usize>,
    montblanc_remaining_patches: Cell<usize>,
}

impl RenderBudgets {
    fn new(options: &RenderOptions) -> Self {
        Self {
            inkpen2_half_grid_budget: Cell::new({
                #[cfg(test)]
                {
                    let [generated_stamps, tested_fragments, retained_cells] = options
                        .inkpen2_half_grid_test_budget
                        .unwrap_or([32_768, 1_000_000, 100_000]);
                    inkpen2_half_grid::Budget {
                        generated_stamps,
                        tested_fragments,
                        retained_cells,
                    }
                }
                #[cfg(not(test))]
                {
                    inkpen2_half_grid::Budget {
                        generated_stamps: 32_768,
                        tested_fragments: 1_000_000,
                        retained_cells: 100_000,
                    }
                }
            }),
            marker2_remaining_vertices: Cell::new(65_536),
            crayon2_grid_remaining: Cell::new(
                options
                    .crayon2_grid_profile
                    .as_ref()
                    .map_or(0, |p| p.max_samples.min(100_000)),
            ),
            #[cfg(feature = "pdf")]
            legacy_marker_budget: std::cell::RefCell::new(
                marker::legacy_marker_vector::SourcePageBudget::default(),
            ),
            #[cfg(feature = "pdf")]
            old_pencil_pdf_remaining_forms: Cell::new(2),
            marker4_v7_remaining_stamps: Cell::new(32768),
            old_pencil_remaining_stamps: Cell::new(512),
            old_pencil_remaining_points: Cell::new(8192),
            simplebrush_remaining_stamps: Cell::new(32_768),
            simplebrush_long_remaining_stamps: Cell::new(4_096),
            montblanc_remaining_patches: Cell::new(32_768),
        }
    }
}
