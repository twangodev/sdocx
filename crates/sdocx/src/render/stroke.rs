//! Dispatch saved strokes in the same order for SVG, replay and retained PDF scenes.

mod airbrush;
mod calligraphy;
mod chinesebrush;
mod crayon2;
mod defaultpen;
pub(super) mod fountain;
mod handwriting;
pub(super) mod inkpen;
mod inkpen2;
mod magicpen;
pub(super) mod marker;
mod montblanc;
mod oblique;
mod old_pencil;
mod paint;
mod pen;
mod pencil3;
mod replay;
mod simplebrush;
mod tape;
mod textured;

#[cfg(all(test, feature = "serde", feature = "pdf"))]
mod pencil2_tests;

use super::vector::Scene;
use super::{PageSlice, RenderOptions, RenderTheme};
use crate::ink::calligraphy::CalligraphySession;
use crate::model::ObjectPlacement;
use crate::{PageObject, Stroke};
use montblanc::MontblancMode;
use paint::{
    apply_context_stroke_theme, prepare_context_stroke_with_theme, render_page_stroke_paint,
    render_prepared_stroke_with_fallback,
};
pub use pencil3::Pencil3PaperSampler;
pub use replay::{
    ReplayStroke, prepare_stroke_for_page, prepare_stroke_for_page_with_theme,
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
            #[cfg(feature = "pdf")]
            bitmap: None,
            page: self,
            next_replay_index: replay.then_some(0),
            calligraphy: CalligraphySession::new(),
        }
    }

    fn render(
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
    #[cfg(feature = "pdf")]
    bitmap: Option<textured::BitmapBatch>,
}

impl StrokePass<'_> {
    #[cfg(feature = "pdf")]
    pub(super) fn begin_pdf_batch(
        &mut self,
        objects: &[PageObject],
        pass: crate::model::composition::RenderPass,
    ) {
        self.bitmap = textured::BitmapBatch::new(objects, pass);
    }

    #[cfg(feature = "pdf")]
    pub(super) fn try_paint_pdf_outline(
        &mut self,
        element: &crate::PageElement,
        placement: ObjectPlacement,
    ) -> bool {
        placement == ObjectPlacement::Native
            && self
                .bitmap
                .as_mut()
                .is_some_and(|batch| batch.add_outline(element, self.page).is_some())
    }

    #[cfg(feature = "pdf")]
    pub(super) fn flush_pdf_ink(&mut self, svg: &mut Scene) {
        if let Some(batch) = &mut self.bitmap {
            batch.flush(svg);
        }
    }

    pub(super) fn skip_object(&mut self, object: &PageObject) {
        if let Some(index) = &mut self.next_replay_index {
            *index += object.stroke_count();
        }
    }

    pub(super) fn finish_batch(&mut self, _svg: &mut Scene) {
        #[cfg(feature = "pdf")]
        {
            self.flush_pdf_ink(_svg);
            self.bitmap = None;
        }
        self.calligraphy.reset();
    }

    pub(super) fn paint(&mut self, svg: &mut Scene, stroke: &Stroke, placement: ObjectPlacement) {
        #[cfg(feature = "pdf")]
        if let Some(batch) = &mut self.bitmap {
            let request = StrokeRequest {
                page: self.page,
                stroke,
                replay_index: self.next_replay_index,
            };
            if placement == ObjectPlacement::Native && batch.add(request).is_some() {
                return;
            }
            batch.flush(svg);
        }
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
enum StrokeDispatch {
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
        #[cfg(feature = "pdf")]
        if old_pencil::try_render_pdf(svg, self) == Handled
            || marker::try_render_full_page(svg, self) == Handled
        {
            return Handled;
        }
        inkpen2::try_render_half_grid(svg, self)
    }

    fn render_native(self, svg: &mut Scene, calligraphy: &mut CalligraphySession) {
        use StrokeDispatch::Handled;
        if fountain::try_render_profile(svg, self) == Handled
            || chinesebrush::try_render(svg, self) == Handled
            || old_pencil::try_render(svg, self) == Handled
            || pencil3::try_render(svg, self) == Handled
            || airbrush::try_render(svg, self) == Handled
            || montblanc::try_render(svg, self) == Handled
            || simplebrush::try_render(svg, self) == Handled
            || inkpen2::try_render_vector(svg, self) == Handled
            || handwriting::try_render(svg, self) == Handled
            || magicpen::try_render(svg, self) == Handled
            || inkpen::try_render(svg, self) == Handled
            || calligraphy::try_render(svg, self, calligraphy) == Handled
        {
            return;
        }

        let mut paint = paint::prepare_page_stroke(self.stroke, self.page.theme, self.page.options);
        defaultpen::apply_output_scale(self, &mut paint);
        if marker::try_render_prepared(svg, self, &paint) == Handled {
            return;
        }
        marker::apply_prepared_geometry(self, &mut paint);
        fountain::apply_v14_scale(&mut paint, self.stroke, self.page.options);
        render_page_stroke_paint(svg, &paint, self.replay_index, self.page.slice);
    }
}

struct RenderBudgets {
    inkpen2_half_grid_budget: Cell<inkpen2::Budget>,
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
    textures: textured::Budget,
    tape_remaining_work: Cell<usize>,
    simplebrush_remaining_stamps: Cell<usize>,
    simplebrush_long_remaining_stamps: Cell<usize>,
    montblanc_remaining_patches: Cell<usize>,
}

impl RenderBudgets {
    fn new(options: &RenderOptions) -> Self {
        Self {
            inkpen2_half_grid_budget: Cell::new(inkpen2::Budget::new(options)),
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
            marker4_v7_remaining_stamps: Cell::new(32_768),
            old_pencil_remaining_stamps: Cell::new(512),
            old_pencil_remaining_points: Cell::new(8_192),
            textures: textured::Budget::default(),
            tape_remaining_work: Cell::new(32_768),
            simplebrush_remaining_stamps: Cell::new(32_768),
            simplebrush_long_remaining_stamps: Cell::new(4_096),
            montblanc_remaining_patches: Cell::new(32_768),
        }
    }
}
