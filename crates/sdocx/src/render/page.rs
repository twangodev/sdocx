//! Page preparation and composition in presentation order.

use super::body::{PreparedBodyText, page_text_renderer};
use super::stroke::{StrokePass, StrokeRenderer};
use super::text::{TextRenderer, render_placed_text, render_text_box};
use super::vector::{
    Blend, ColorValue, Data, Group, Image, LineCap, PageTemplate, Paint, Path, Rectangle, Scene,
    Styled, Transform, coordinate, decimal,
};
use super::{
    DocumentTextCache, GeometryDiagnostic, PageRenderMode, PageSceneRequest, PageSlice,
    RenderOptions, RenderTheme, RenderedPage, TextDiagnostic, TextDiagnosticKind, argb_rgb, fonts,
    images, placed, shapes,
};
use crate::model::{ObjectPlacement, composition::RenderPass, page_background};
use crate::progress::WorkProgress;
use crate::{
    Document, DocumentMetadata, Page, PageElement, PageObject, PageObjectContent, Progress,
    ProgressStage,
};

impl DocumentTextCache {
    pub(super) fn prepare_page(
        &mut self,
        document: &Document,
        request: PageSceneRequest<'_>,
        options: &RenderOptions,
        fonts: &fonts::FontBook,
        mode: PageRenderMode,
        observer: &mut dyn FnMut(Progress),
    ) -> (RenderedPage, Scene) {
        let layout_page = request.layout_page();
        let page = &layout_page.page;
        let slice = request.slice();
        observer(Progress::pending(ProgressStage::Preparing));
        let paper = self.prepare_pdf_background(page, &document.metadata, options, mode);
        let theme =
            RenderTheme::for_rendered_page(page, &document.metadata, options, &paper.diagnostics);
        let highlighter_blend = match (mode, options.color_mode) {
            #[cfg(feature = "pdf")]
            (PageRenderMode::RetainedPdf { .. }, crate::RenderColorMode::Auto) => Blend::Darken,
            _ if theme.is_dark() => Blend::Lighten,
            _ => Blend::Darken,
        };
        let mut text_renderer = page_text_renderer(document, layout_page, options, fonts);
        let body_text =
            PreparedBodyText::new(document, layout_page, theme, &text_renderer, self, slice);
        text_renderer.image_page_width = Some(page.width);
        let mut svg = PageComposition {
            page,
            metadata: &document.metadata,
            text_renderer: &text_renderer,
            body_text,
            theme,
            highlighter_blend,
            mode,
            slice,
            strokes: StrokeRenderer::new(theme, [page.width, page.height], slice, options),
            rotated_arc_sector_approximation: options.rotated_arc_sector_approximation,
        }
        .paint(paper.images, observer);
        (
            RenderedPage {
                source_page_index: layout_page.source_page_index,
                width: page.width,
                height: slice.map_or(page.height, PageSlice::height),
                svg: String::new(),
                text_diagnostics: text_renderer.diagnostics(),
                object_diagnostics: text_renderer.object_diagnostics(),
                geometry_diagnostics: svg.take_geometry_diagnostics(),
                paint_diagnostics: svg.take_paint_diagnostics(),
                background_diagnostics: paper.diagnostics,
            },
            svg,
        )
    }
}

struct PageComposition<'a> {
    page: &'a Page,
    metadata: &'a DocumentMetadata,
    text_renderer: &'a TextRenderer<'a>,
    body_text: Option<PreparedBodyText>,
    theme: RenderTheme,
    highlighter_blend: Blend,
    mode: PageRenderMode,
    slice: Option<PageSlice>,
    strokes: StrokeRenderer<'a>,
    rotated_arc_sector_approximation: bool,
}

impl PageComposition<'_> {
    fn paint(&self, paper: Vec<(usize, Image)>, observer: &mut dyn FnMut(Progress)) -> Scene {
        let mut svg = self.canvas();
        for (placement, image) in paper {
            svg.push(image);
            if self.mode == PageRenderMode::Preview {
                svg.reserve_paper_detail(placement);
            }
        }
        let total = self.page.composed_objects().count();
        let mut progress = WorkProgress::new(observer, ProgressStage::Rendering, total);
        self.paint_pass(&mut svg, RenderPass::Base, &mut progress);
        if self
            .page
            .objects
            .iter()
            .any(|object| object.render_pass() == Some(RenderPass::Top))
        {
            svg.scope(Group::new().blend(self.highlighter_blend), |svg| {
                self.paint_pass(svg, RenderPass::Top, &mut progress);
            });
        }
        self.paint_pass(&mut svg, RenderPass::Masking, &mut progress);
        self.text_renderer.embed_fonts(&mut svg);
        svg
    }

    fn canvas(&self) -> Scene {
        let width = self.page.width;
        let height = self.slice.map_or(self.page.height, PageSlice::height);
        let y = f64::from(self.slice.map_or(0, PageSlice::y));
        let mut svg = Scene::for_page(width, y, height);
        #[cfg(feature = "pdf")]
        if let PageRenderMode::RetainedPdf { preserve_paper } = self.mode {
            svg.retain_native_paint();
            if preserve_paper {
                return svg;
            }
        }
        if self.slice.is_some_and(|slice| !slice.include_canvas()) {
            return svg;
        }
        svg.push(
            Rectangle::new()
                .x(0.0)
                .y(y)
                .width(f64::from(width))
                .height(f64::from(height))
                .fill(Paint::Solid(ColorValue::Rgb(self.theme.background()))),
        );
        if let Ok(Some(pattern)) = page_background::template_pattern(self.page, self.metadata) {
            match pattern {
                page_background::TemplatePattern::Dots(dots) => {
                    render_dot_background(&mut svg, self.page, dots, self.theme)
                }
                page_background::TemplatePattern::Lines(lines) => {
                    render_line_background(&mut svg, self.page, lines, self.theme)
                }
            }
        }
        svg
    }

    fn paint_pass(&self, svg: &mut Scene, pass: RenderPass, progress: &mut WorkProgress<'_>) {
        let mut strokes = self.strokes.begin_pass(self.mode == PageRenderMode::Replay);
        #[cfg(feature = "pdf")]
        let bitmap_batches = self.slice.is_none() && svg.retains_native_paint();
        #[cfg(feature = "pdf")]
        if bitmap_batches {
            strokes.begin_pdf_batch(&self.page.objects, pass);
        }
        for (object_index, object) in self.page.objects.iter().enumerate() {
            let Some(selected) = object.render_pass() else {
                continue;
            };
            if selected != pass {
                strokes.skip_object(object);
                continue;
            }
            if pass == RenderPass::Base && object.standard_batch_boundary().is_some() {
                strokes.finish_batch(svg);
                #[cfg(feature = "pdf")]
                if bitmap_batches {
                    strokes.begin_pdf_batch(&self.page.objects[object_index + 1..], pass);
                }
            }
            if let Some(body) = &self.body_text
                && body.object_index == object_index
            {
                body.paint(
                    svg,
                    self.page,
                    &self.metadata.media_assets,
                    self.theme,
                    self.text_renderer,
                );
                progress.advance(1);
                continue;
            }
            self.paint_object(svg, object, ObjectPlacement::Native, &mut strokes, progress);
        }
        strokes.finish_batch(svg);
    }

    fn paint_object(
        &self,
        svg: &mut Scene,
        object: &PageObject,
        placement: ObjectPlacement,
        strokes: &mut StrokePass<'_>,
        progress: &mut WorkProgress<'_>,
    ) {
        let placement = placement.for_object(object);
        match object.content.leaf() {
            PageObjectContent::Stroke(stroke) => strokes.paint(svg, stroke, placement),
            #[cfg(feature = "pdf")]
            PageObjectContent::Element(element)
                if strokes.try_paint_pdf_outline(element, placement) => {}
            PageObjectContent::Element(element) => {
                #[cfg(feature = "pdf")]
                strokes.flush_pdf_ink(svg);
                self.paint_element(svg, element, object.source_offset)
            }
            PageObjectContent::Container(children) => {
                for child in children {
                    self.paint_object(svg, child, placement, strokes, progress);
                }
            }
            PageObjectContent::Descendant(_) => unreachable!("leaf unwraps descendant content"),
        }
        progress.advance(1);
    }

    fn paint_element(&self, svg: &mut Scene, element: &PageElement, source_offset: Option<usize>) {
        let Self {
            page,
            text_renderer,
            theme,
            metadata,
            ..
        } = *self;
        let media_assets = &metadata.media_assets;
        let flow_page_padding = metadata.flow_page_padding;
        match element {
            PageElement::Image { bbox, media_index } => {
                images::render_image(svg, *bbox, Some(*media_index), None, media_assets);
            }
            PageElement::PlacedImage(image) => {
                images::render_placed_image(svg, image, media_assets, Some(page.width))
            }
            // Native fill-effect transparency is defined only for type-3 images.
            PageElement::FormulaImage(image) => {
                images::render_placed_image_body(svg, image, media_assets)
            }
            PageElement::TextBox(text_box) => render_text_box(
                svg,
                text_box,
                page,
                media_assets,
                flow_page_padding,
                theme,
                text_renderer,
            ),
            PageElement::Shape(shape) => {
                if let Err(kind) = shapes::render_shape(
                    svg,
                    shape,
                    theme,
                    source_offset,
                    self.rotated_arc_sector_approximation,
                ) {
                    svg.report_geometry_issue(GeometryDiagnostic {
                        source_offset,
                        object_uuid: shape.metadata.uuid.clone(),
                        kind,
                    });
                }
                if let Some(text) = &shape.text {
                    let theme = match shape.fill {
                        crate::ShapePaint::Solid(argb) => theme.on_surface(
                            theme.foreground_color(argb_rgb(argb)),
                            f64::from((argb >> 24) as u8) / 255.0,
                        ),
                        _ => theme,
                    };
                    let frame = placed::PlacedTextFrame::for_shape(shape).unwrap_or_else(|issue| {
                        if !text.text.is_empty() {
                            let kind = match issue {
                                placed::ShapeTextFrameIssue::UnsupportedTemplate => {
                                    TextDiagnosticKind::UnsupportedTextFrame
                                }
                                placed::ShapeTextFrameIssue::InvalidGeometry => {
                                    TextDiagnosticKind::InvalidGeometry
                                }
                            };
                            text_renderer.report_geometry_issues(&[TextDiagnostic {
                                kind,
                                family: String::new(),
                                codepoints: Vec::new(),
                            }]);
                        }
                        placed::PlacedTextFrame::from_text_box(text)
                    });
                    render_placed_text(svg, text, frame, media_assets, theme, text_renderer);
                }
            }
            PageElement::Line(line) => {
                if let Err(kind) = shapes::render_line(svg, line, theme, source_offset) {
                    svg.report_geometry_issue(GeometryDiagnostic {
                        source_offset,
                        object_uuid: line.metadata.uuid.clone(),
                        kind,
                    });
                }
            }
        }
    }
}

fn render_line_background(
    svg: &mut Scene,
    page: &Page,
    lines: page_background::LinePattern,
    theme: RenderTheme,
) {
    let color = if theme.is_dark() {
        "#fafafa"
    } else {
        "#010102"
    };
    let opacity = if theme.is_dark() { 0.3 } else { 0.2 };
    let mut data = Data::new();
    for row in 0..lines.rows {
        let y = lines.first_y + f64::from(row) * lines.pitch_y;
        data = data
            .move_to((0, coordinate(y, 6)))
            .horizontal_line_to(page.width);
    }
    svg.push(
        Path::new()
            .template(PageTemplate::Lines)
            .data(data)
            .fill(Paint::None)
            .stroke(Paint::from_hex(color))
            .stroke_opacity(opacity)
            .stroke_width(decimal(lines.width, 6)),
    );
}

fn render_dot_background(
    svg: &mut Scene,
    page: &Page,
    dots: page_background::DotPattern,
    theme: RenderTheme,
) {
    let page_background::DotPattern {
        pitch_x,
        pitch_y,
        top,
        radius_x,
        radius_y,
        rows,
    } = dots;
    let color = if theme.is_dark() {
        "#fafafa"
    } else {
        "#010102"
    };
    let scale_y = radius_y / radius_x;
    // Samsung draws round, zero-length dashes. Explicit row subpaths avoid
    // fractional Svg pattern-tile rounding in raster exporters. Dash phase
    // restarts at x=0 for every row; the outer Svg clips the page boundaries.
    let mut data = Data::new();
    for row in 0..rows {
        let y = (top + radius_y + f64::from(row) * pitch_y) / scale_y;
        data = data
            .move_to((0, coordinate(y, 6)))
            .horizontal_line_to(page.width);
    }
    svg.push(
        Path::new()
            .template(PageTemplate::Dots)
            .data(data)
            .fill(Paint::None)
            .stroke(Paint::from_hex(color))
            .stroke_opacity(0.2)
            .stroke_width(decimal(2.0 * radius_x, 6))
            .line_cap(LineCap::Round)
            .dotted(decimal(pitch_x, 6))
            .transformed(Transform::scale(1., scale_y, 9)),
    );
}
