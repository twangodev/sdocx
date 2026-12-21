//! Body-text preparation, cache invalidation, and page painting.

use std::cell::LazyCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use crate::layout::{same_text_source, stacked_page_height};
use crate::{
    BoundingBox, Document, DocumentOrientation, LayoutPage, MediaAsset, Page, PageMode, RichTextBox,
};

use super::fonts::{FontBook, NativeFontNameConfig, RegisteredFontSource, fontdb};
use super::options::RenderOptions;
use super::pdf_slice::PageSlice;
use super::table::TableExportPage;
use super::text::{self, StyledText, TextContext, TextRenderer, TextSettings, VisibleTextSources};
use super::text::{FLOW_HORIZONTAL_PADDING, is_preparation_issue, paint_text_layout_with_target};
use super::vector::{Clip, ClipPath, Definitions, Group, Rectangle, Scene, Styled, Transform};
use super::viewport::Viewport;
use crate::theme::RenderTheme;
use native_pages::NativeBodyPages;

mod native_pages;
#[cfg(feature = "pdf")]
mod query;

#[cfg(test)]
mod cache_tests;
#[cfg(all(test, feature = "pdf"))]
mod continuous_tests;
#[cfg(all(test, feature = "serde"))]
mod native_table_cache_tests;
#[cfg(all(test, feature = "serde"))]
mod native_table_clip_tests;
#[cfg(all(test, feature = "pdf"))]
mod slice_tests;

#[cfg(feature = "pdf")]
pub(crate) use query::{BodyQueryObservation, ContinuousBodyQuerySnapshot};

/// Reuses body-text measurement and imported PDF paper without retaining rendered SVG.
/// Source, fonts, options and page geometry changes automatically invalidate plans.
#[derive(Default)]
pub struct DocumentTextCache {
    #[cfg(feature = "pdf-render")]
    pub(super) pdf_backgrounds: super::pdf_background::PdfBackgroundCache,
    context: Option<BodyPreparationContext>,
    plans: Vec<(BodyPlanKey, Rc<PreparedBodyPlan>)>,
    #[cfg(feature = "pdf")]
    paper_body_query: bool,
}

#[derive(PartialEq, Eq)]
struct BodyPreparationMetrics {
    scale: u32,
    font_size_delta: u32,
    default_page_dimensions: Option<(u32, u32)>,
    orientation: Option<DocumentOrientation>,
    page_mode: Option<PageMode>,
    padding: Option<(u32, u32)>,
    native_object_page_obstacles: Option<text::NativeObjectPageObstacles>,
}

struct BodyPreparationContext {
    page_dimensions: Vec<(u32, u32)>,
    options: RenderOptions,
    source: Option<RichTextBox>,
    metrics: BodyPreparationMetrics,
    fonts: Arc<fontdb::Database>,
    native_names: Option<NativeFontNameConfig>,
    native_registry: Option<RegisteredFontSource>,
}

#[derive(PartialEq, Eq)]
struct BodyPlanKey {
    source_range: Range<usize>,
    first_page_index: usize,
    last_page_index: usize,
    detached: bool,
    theme: RenderTheme,
    #[cfg(feature = "pdf")]
    paper_body_query: bool,
}

const BODY_PLAN_CACHE_CAPACITY: usize = 2;

impl DocumentTextCache {
    #[cfg(feature = "pdf")]
    pub(crate) fn for_paper_export() -> Self {
        Self {
            paper_body_query: true,
            ..Self::default()
        }
    }
    /// Release retained body plans, font references, and PDF backgrounds.
    pub fn clear(&mut self) {
        self.context = None;
        self.plans.clear();
        #[cfg(feature = "pdf-render")]
        {
            self.pdf_backgrounds = Default::default();
        }
    }

    pub(super) fn bind(&mut self, document: &Document, options: &RenderOptions, fonts: &FontBook) {
        let settings = TextSettings::from_document(&document.metadata);
        let metrics = BodyPreparationMetrics {
            scale: settings.scale.to_bits(),
            font_size_delta: settings.font_size_delta.to_bits(),
            default_page_dimensions: document.metadata.default_page_dimensions,
            orientation: document.metadata.orientation(),
            page_mode: document.metadata.page_mode(),
            padding: document.metadata.flow_page_padding,
            native_object_page_obstacles: text::NativeObjectPageObstacles::from_document(document),
        };
        let page_dimensions = document.pages.iter().map(|page| (page.width, page.height));
        let database = fonts.database();
        let native_registry = fonts.native_registry_identity();
        let compatible = self.context.as_ref().is_some_and(|context| {
            context.metrics == metrics
                && page_dimensions
                    .clone()
                    .eq(context.page_dimensions.iter().copied())
                && &context.options == options
                && Arc::ptr_eq(&context.fonts, &database)
                && context.native_names.as_ref() == fonts.native_name_config()
                && context.native_registry == native_registry
                && match (&context.source, &document.metadata.note_text) {
                    (Some(previous), Some(current)) => same_text_source(previous, current),
                    (None, None) => true,
                    _ => false,
                }
        });
        if !compatible {
            self.plans.clear();
            self.context = Some(BodyPreparationContext {
                page_dimensions: page_dimensions.collect(),
                options: options.clone(),
                source: document.metadata.note_text.clone(),
                metrics,
                fonts: database,
                native_names: fonts.native_name_config().cloned(),
                native_registry,
            });
        }
    }
}

pub(super) struct PreparedBodyText {
    plan: Rc<PreparedBodyPlan>,
    source_page_index: usize,
    pub(super) object_index: usize,
    page_top: f64,
    viewport: Viewport,
    #[cfg(feature = "pdf")]
    paper_body: bool,
}

struct PreparedBodyPlan {
    text: RichTextBox,
    layout: text::TextLayout,
    text_issues: Vec<text::SourceTextDiagnostic>,
    object_issues: Vec<text::SourceObjectDiagnostic>,
    exclusions: Option<text::PageExclusions>,
    native_pages: Result<NativeBodyPages, text::NativePageIndexUnavailable>,
    #[cfg(feature = "pdf")]
    native_query_layout: Option<text::NativePageLayout>,
}

enum BodyPlanSource<'a, Capture> {
    Whole(&'a RichTextBox),
    Capture(Capture),
}

impl PreparedBodyText {
    pub(super) fn new(
        document: &Document,
        page: &LayoutPage,
        theme: RenderTheme,
        renderer: &TextRenderer<'_>,
        cache: &mut DocumentTextCache,
        slice: Option<PageSlice>,
    ) -> Option<Self> {
        let body = page.body_text_slice()?;
        let full_body = page.single_page_continuous_body(document);
        let (source, source_range, first_page_index, last_page_index, detached) =
            if let Some(text) = full_body {
                let source_range = 0..text.text.chars().count();
                (BodyPlanSource::Whole(text), source_range, 0, 0, false)
            } else if let Some(window) = body.capture_window.as_ref() {
                (
                    BodyPlanSource::Capture(page.validated_body_capture(document)?),
                    window.source_range.clone(),
                    window.first_page_index,
                    window.requested_page_index,
                    window.first_page_index != 0
                        || document.metadata.note_text.as_ref().is_some_and(|source| {
                            window.saved_source_range != (0..source.text.chars().count())
                        }),
                )
            } else {
                let reflow = body.reflow.as_ref()?;
                (
                    BodyPlanSource::Whole(page.body_text_reflow_source(document)?),
                    reflow.source_range.clone(),
                    reflow.first_page_index,
                    document.pages.len().checked_sub(1)?,
                    false,
                )
            };
        let key = BodyPlanKey {
            source_range,
            first_page_index,
            last_page_index,
            detached,
            theme,
            #[cfg(feature = "pdf")]
            paper_body_query: cache.paper_body_query,
        };
        let plan = if let Some((_, plan)) = cache.plans.iter().find(|(stored, _)| *stored == key) {
            Rc::clone(plan)
        } else {
            let text = match source {
                BodyPlanSource::Whole(text) => text.clone(),
                BodyPlanSource::Capture(capture) => capture(),
            };
            let plan = Rc::new(PreparedBodyPlan::new(document, text, &key, renderer)?);
            if cache.plans.len() == BODY_PLAN_CACHE_CAPACITY {
                cache.plans.remove(0);
            }
            cache.plans.push((key, Rc::clone(&plan)));
            plan
        };
        let page_top =
            stacked_page_height(&document.pages[first_page_index..page.source_page_index]);
        // Keep native overshooting tail geometry in the root SVG/canvas, but
        // select body text only from this physical note page. Otherwise a
        // fallback plan without certified native line ownership can admit
        // next-page glyphs into this page's retained-text registry before the
        // physical-page clip hides their paint.
        let slice_y = slice.map_or(0, PageSlice::y);
        let text_end = slice.map_or(page.page.height, |slice| {
            slice
                .y()
                .saturating_add(slice.height())
                .min(page.page.height)
        });
        Some(Self {
            plan,
            source_page_index: page.source_page_index,
            object_index: body.object_index,
            page_top,
            #[cfg(feature = "pdf")]
            paper_body: cache.paper_body_query,
            viewport: Viewport::new(BoundingBox {
                x_min: 0.0,
                x_max: f64::from(page.page.width),
                y_min: page_top + f64::from(slice_y),
                y_max: page_top + f64::from(text_end),
            }),
        })
    }

    pub(super) fn paint(
        &self,
        svg: &mut Scene,
        page: &Page,
        media_assets: &[MediaAsset],
        theme: RenderTheme,
        text_renderer: &TextRenderer<'_>,
    ) {
        let plan = &self.plan;
        let renderer = text_renderer
            .translated_paint(0.0, self.page_top)
            .with_page_exclusions(plan.exclusions.clone());
        let styled = StyledText::new(&plan.text, TextContext::Flow, renderer.settings);
        let native_lines = plan
            .native_pages
            .as_ref()
            .ok()
            .and_then(|pages| pages.lines(self.source_page_index));
        let sources = LazyCell::new(|| {
            VisibleTextSources::new(&styled, &plan.layout, self.viewport, theme, native_lines)
        });
        renderer.report_owned_object_issues(
            plan.object_issues
                .iter()
                .filter(|issue| sources.contains(issue.owner.as_ref(), false))
                .cloned(),
        );
        let clip = svg.definition::<Clip>();
        svg.push(
            Definitions::new().add(
                ClipPath::new(&clip).add(
                    Rectangle::new()
                        .x(0)
                        .y(0)
                        .width(page.width)
                        .height(page.height),
                ),
            ),
        );
        svg.scope(Group::new().flow().clipped(&clip), |svg| {
            svg.scope(
                Group::new().transformed(Transform::translate(0.0, -self.page_top, 5)),
                |svg| {
                    let mut target = text::NativePaintTarget::new(
                        svg.retains_native_paint(),
                        Some(self.viewport),
                    );
                    if let Some(lines) = native_lines {
                        target = target.with_native_lines(lines);
                    }
                    #[cfg(feature = "pdf")]
                    if self.paper_body {
                        target = target.with_paper_body();
                    }
                    paint_text_layout_with_target(
                        svg,
                        &styled,
                        &plan.layout,
                        media_assets,
                        theme,
                        &renderer,
                        target,
                    );
                },
            );
        });
        renderer.report_text_issues(plan.text_issues.iter().filter_map(|issue| {
            is_preparation_issue(&issue.diagnostic)
                .then(|| sources.project_issue(&styled, issue))
                .flatten()
        }));
    }
}

impl PreparedBodyPlan {
    fn new(
        document: &Document,
        text: RichTextBox,
        key: &BodyPlanKey,
        renderer: &TextRenderer<'_>,
    ) -> Option<Self> {
        let frame_width = document.pages[key.first_page_index..=key.last_page_index]
            .iter()
            .map(|page| page.width)
            .max()
            .map(f64::from)?;
        let exclusions = text::PageExclusions::for_range(
            document,
            key.first_page_index..=key.last_page_index,
            renderer.settings,
        );
        let planner = TextRenderer::new(renderer.settings, renderer.font_book())
            .with_point_marker_target(renderer.point_marker_target)
            .with_native_object_page_obstacles(text::NativeObjectPageObstacles::from_document(
                document,
            ))
            .with_object_page_ownership(if key.detached {
                text::ObjectPageOwnership::Detached
            } else {
                text::ObjectPageOwnership::Unknown
            })
            .with_page_exclusions(exclusions.clone());
        let bands = exclusions
            .as_ref()
            .map_or_else(Vec::new, text::PageExclusions::line_bands);
        let padding = document
            .metadata
            .flow_page_padding
            .map_or(FLOW_HORIZONTAL_PADDING, |(horizontal, _)| {
                f64::from(horizontal)
            });
        let styled = StyledText::new(&text, TextContext::Flow, renderer.settings);
        let frame = text::TextFrame {
            bbox: BoundingBox {
                x_min: padding,
                y_min: 0.0,
                x_max: frame_width - padding,
                y_max: 0.0,
            },
            gravity: None,
            exclusions: &bands,
        };
        let complete_source = !key.detached
            && matches!(
                document.metadata.page_mode(),
                None | Some(PageMode::PageList)
            )
            && document.metadata.note_text.as_ref().is_some_and(|source| {
                source.text_sections.is_empty() && same_text_source(source, &text)
            });
        #[cfg(feature = "pdf")]
        let paper_source = key.paper_body_query
            && !key.detached
            && document.metadata.page_mode() == Some(PageMode::ContinuousCanvas)
            && key.first_page_index == 0
            && key.last_page_index == 0
            && document.pages.len() == 1
            && document.metadata.note_text.as_ref().is_some_and(|source| {
                source.text_area_type.is_none()
                    && source.bbox == BoundingBox::default()
                    && source.rotation_degrees.is_none()
                    && same_text_source(source, &text)
            });
        #[cfg(feature = "pdf")]
        let mut native_query_layout = None;
        #[cfg(not(feature = "pdf"))]
        let paper_source = false;
        let (layout, native_page_layout) = if paper_source {
            let (native_layout, measured) =
                text::layout_native_paper_text(&styled, frame, key.theme, &planner);
            #[cfg(feature = "pdf")]
            if let Ok(measured) = measured {
                native_query_layout = Some(measured);
                (
                    native_layout,
                    Err(text::NativePageIndexUnavailable::OutsideCertificate),
                )
            } else {
                let fallback_frame = text::TextFrame {
                    bbox: BoundingBox {
                        x_min: padding,
                        y_min: 0.0,
                        x_max: frame_width - padding,
                        y_max: 0.0,
                    },
                    gravity: None,
                    exclusions: &bands,
                };
                let mut layout =
                    text::layout_capture_text(&styled, fallback_frame, key.theme, &planner);
                layout.native_object_entry = None;
                (
                    layout,
                    Err(text::NativePageIndexUnavailable::OutsideCertificate),
                )
            }
            #[cfg(not(feature = "pdf"))]
            {
                (native_layout, measured)
            }
        } else if complete_source {
            text::layout_native_page_text(&styled, frame, key.theme, &planner)
        } else {
            let mut layout = text::layout_capture_text(&styled, frame, key.theme, &planner);
            layout.native_object_entry = None;
            (
                layout,
                Err(text::NativePageIndexUnavailable::OutsideCertificate),
            )
        };
        let native_pages = native_page_layout.and_then(|page_layout| {
            NativeBodyPages::from_measured(
                document,
                key.first_page_index,
                key.last_page_index,
                &page_layout,
            )
        });
        Some(Self {
            text,
            layout,
            text_issues: planner.scoped_diagnostics(),
            object_issues: planner.scoped_object_diagnostics(),
            exclusions,
            native_pages,
            #[cfg(feature = "pdf")]
            native_query_layout,
        })
    }
}

pub(super) fn page_text_renderer<'a>(
    document: &Document,
    layout_page: &LayoutPage,
    options: &RenderOptions,
    fonts: &'a FontBook,
) -> TextRenderer<'a> {
    let settings = TextSettings::from_document(&document.metadata);
    TextRenderer::new(settings, fonts)
        .with_point_marker_target(options.point_marker_target)
        .with_native_object_page_obstacles(text::NativeObjectPageObstacles::from_document(document))
        .with_table_export_page(TableExportPage::for_page(
            &layout_page.page,
            &document.metadata,
        ))
        .with_page_exclusions(text::PageExclusions::for_page(
            document,
            layout_page.source_page_index,
            settings,
        ))
}
