//! Dispatch saved strokes in the same order for SVG, replay and retained PDF scenes.

mod airbrush;
mod calligraphy;
mod chinesebrush;
mod crayon2;
mod defaultpen;
pub(super) mod inkpen;
mod inkpen2;
mod magicpen;
pub(super) mod marker;
mod montblanc;
mod oblique;
mod old_pencil;
mod paint;
#[cfg(all(test, feature = "serde", feature = "pdf"))]
mod pencil2_tests;
mod pencil3;
mod replay;
mod simplebrush;

use crate::PageObject;
use crate::Stroke;
use crate::ink::calligraphy::CalligraphySession;
use crate::model::ObjectPlacement;
use crate::render::{PageSlice, RenderOptions, RenderTheme, fountain, vector::Scene};
use montblanc::MontblancMode;
use paint::{
    apply_context_stroke_theme, prepare_context_stroke_with_theme, render_page_stroke_paint,
    render_prepared_stroke_with_fallback,
};
pub use pencil3::Pencil3PaperSampler;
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
        #[cfg(feature = "pdf")]
        if old_pencil::try_render_pdf(svg, self) == Handled {
            return Handled;
        }
        #[cfg(feature = "pdf")]
        if marker::try_render_full_page(svg, self) == Handled {
            return Handled;
        }
        inkpen2::try_render_half_grid(svg, self)
    }
    fn render_native(self, svg: &mut Scene, calligraphy: &mut CalligraphySession) {
        let stroke = self.stroke;
        let theme = self.page.theme;
        let replay_index = self.replay_index;
        let slice = self.page.slice;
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
        if pencil3::try_render(svg, self) == StrokeDispatch::Handled {
            return;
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
        if inkpen2::try_render_vector(svg, self) == StrokeDispatch::Handled {
            return;
        }
        if magicpen::try_render(svg, self) == StrokeDispatch::Handled {
            return;
        }
        if inkpen::try_render(svg, self) == StrokeDispatch::Handled {
            return;
        }
        if calligraphy::try_render(svg, self, calligraphy) == StrokeDispatch::Handled {
            return;
        }
        let mut paint = paint::prepare_page_stroke(self.stroke, self.page.theme, self.page.options);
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
            simplebrush_remaining_stamps: Cell::new(32_768),
            simplebrush_long_remaining_stamps: Cell::new(4_096),
            montblanc_remaining_patches: Cell::new(32_768),
        }
    }
}

fn try_render_fountain_profile(
    svg: &mut Scene,
    stroke: &Stroke,
    theme: RenderTheme,
    replay_index: Option<usize>,
    slice: Option<PageSlice>,
    options: &RenderOptions,
) -> StrokeDispatch {
    let fountain_v17_rainbow_profile = options.fountain_v17_rainbow_profile.as_ref();
    let fountain_v17_output_scale_profile = options.fountain_v17_output_scale_profile;
    if stroke.rendering.as_ref().is_some_and(|rendering| {
        rendering.pen_name.as_deref() == Some("com.samsung.android.sdk.pen.pen.preload.FountainPen")
            && rendering.properties.rainbow_effect
    }) && let Some(profile) = fountain_v17_rainbow_profile
        && fountain_v17_output_scale_profile
            .is_none_or(|profile| valid_fountain_v17_output_scale(profile.pixels_per_page_unit))
    {
        let paint = crate::ink::prepare_stroke_for_context_with_fountain_v17_rainbow(
            stroke,
            crate::ink::InkRenderContext::CanonicalPage,
            &profile.palette_argb,
            profile.period,
            profile.initial_offset,
            fountain_v17_output_scale_profile.map(|profile| profile.pixels_per_page_unit),
        );
        if paint.fountain_v17_rgb.is_some() {
            render_fountain_profile_stroke(svg, stroke, &paint, theme, replay_index, slice);
            return StrokeDispatch::Handled;
        }
    }
    if fountain_v17_rainbow_profile.is_none()
        && stroke.rendering.as_ref().is_some_and(|rendering| {
            rendering.pen_name.as_deref()
                == Some("com.samsung.android.sdk.pen.pen.preload.FountainPen")
                && rendering.advanced_settings.as_deref() == Some("18;0;100;")
                && rendering.tool_type_raw == 2
                && !rendering.properties.fixed_width
                && rendering.properties.stylus_channels
                && rendering.properties.rainbow_effect
        })
    {
        let output_scale = options.fountain_v16_output_scale();
        let paint = prepare_fountain_v16_rainbow_ignored_with_theme(stroke, theme, output_scale);
        if paint.support == crate::ink::InkSupport::Reconstructed
            && paint.dot_radii.is_some()
            && paint.fountain_v17_rgb.is_none()
        {
            render_fountain_profile_stroke(svg, stroke, &paint, theme, replay_index, slice);
            return StrokeDispatch::Handled;
        }
    }
    StrokeDispatch::Fallback
}

fn render_fountain_profile_stroke(
    svg: &mut Scene,
    stroke: &Stroke,
    paint: &crate::PreparedStroke<'_>,
    theme: RenderTheme,
    replay_index: Option<usize>,
    slice: Option<PageSlice>,
) {
    svg.with_replay_stroke(replay_index, |svg, replay| {
        render_prepared_stroke_with_fallback(svg, paint, replay, slice, || {
            Some(prepare_context_stroke_with_theme(stroke, theme))
        });
    });
}

fn prepare_fountain_v16_rainbow_ignored_with_theme<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    output_scale: Option<f32>,
) -> crate::PreparedStroke<'a> {
    let mut paint = if let Some(output_scale) = output_scale {
        crate::ink::prepare_stroke_for_context_with_fountain_v16_rainbow_ignored_output_scale(
            stroke,
            crate::ink::InkRenderContext::CanonicalPage,
            output_scale,
        )
    } else {
        crate::ink::prepare_stroke_for_context_with_fountain_v16_rainbow_ignored(
            stroke,
            crate::ink::InkRenderContext::CanonicalPage,
        )
    };
    apply_context_stroke_theme(stroke, theme, &mut paint);
    paint
}

fn prepare_context_stroke_with_fountain_v16_scale<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    output_scale: f32,
) -> crate::PreparedStroke<'a> {
    let mut paint = crate::ink::prepare_stroke_for_context_with_fountain_v16_output_scale(
        stroke,
        crate::ink::InkRenderContext::CanonicalPage,
        output_scale,
    );
    apply_context_stroke_theme(stroke, theme, &mut paint);
    paint
}

fn valid_fountain_v17_output_scale(scale: f32) -> bool {
    if !scale.is_finite() || scale <= 0.0 {
        return false;
    }
    let inverse = 1.0_f32 / scale;
    inverse.is_finite() && inverse > 0.0
}
