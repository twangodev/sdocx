//! Page preparation and composition in presentation order.

use super::*;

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
        let theme = RenderTheme::resolve(page, &document.metadata, options.color_mode);
        let text_renderer = page_text_renderer(document, layout_page, options, fonts);
        observer(Progress::pending(ProgressStage::Preparing));
        let body_text =
            PreparedBodyText::new(document, layout_page, theme, &text_renderer, self, slice);
        let mut svg = render_page_contents_svg(
            request,
            &document.metadata,
            theme,
            &text_renderer,
            body_text.as_ref(),
            mode,
            options,
            observer,
        );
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
                background_diagnostics: page
                    .background
                    .pdf_paper
                    .as_ref()
                    .filter(|records| !records.is_empty())
                    .map(|records| {
                        vec![BackgroundDiagnostic::PdfPaperOmitted {
                            record_count: records.len(),
                        }]
                    })
                    .unwrap_or_default(),
            },
            svg,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn render_page_contents_svg(
    request: PageSceneRequest<'_>,
    metadata: &crate::DocumentMetadata,
    theme: RenderTheme,
    text_renderer: &TextRenderer<'_>,
    body_text: Option<&PreparedBodyText>,
    mode: PageRenderMode,
    options: &RenderOptions,
    observer: &mut dyn FnMut(Progress),
) -> Scene {
    let page = &request.layout_page().page;
    let slice = request.slice();
    let bg = color_hex(&theme.background());
    let vb_x = 0.0;
    let vb_y = f64::from(slice.map_or(0, PageSlice::y));
    let vb_w = page.width as f64;
    let vb_h = f64::from(slice.map_or(page.height, PageSlice::height));
    let svg_w = page.width;
    let svg_h = slice.map_or(page.height, PageSlice::height);

    let mut svg = Scene::new(
        Svg::new()
            .view_box(ViewBox::new(vb_x, vb_y, vb_w, vb_h, 1))
            .width(svg_w)
            .height(svg_h),
    );
    #[cfg(feature = "pdf")]
    if mode == PageRenderMode::RetainedPdf {
        svg.retain_native_paint();
    }
    let include_canvas = slice.is_none_or(PageSlice::include_canvas);
    if include_canvas {
        svg.push(
            Rectangle::new()
                .x(vb_x)
                .y(vb_y)
                .width(vb_w)
                .height(vb_h)
                .fill(Paint::from_hex(&bg)),
        );
    }

    if include_canvas
        && let Ok(Some(pattern)) = crate::model::page_background::template_pattern(page, metadata)
    {
        match pattern {
            crate::model::page_background::TemplatePattern::Dots(dots) => {
                render_dot_background(&mut svg, page, dots, theme)
            }
            crate::model::page_background::TemplatePattern::Lines(lines) => {
                render_line_background(&mut svg, page, lines, theme)
            }
        }
    }

    let mut scene_text_renderer = text_renderer.clone();
    scene_text_renderer.image_page_width = Some(page.width);
    let brush_policy = BrushPolicy::new(options);
    let composition = CompositionContext {
        page,
        media_assets: &metadata.media_assets,
        flow_page_padding: metadata.flow_page_padding,
        text_renderer: &scene_text_renderer,
        theme,
        replay: mode == PageRenderMode::Replay,
        body_text,
        brush_policy: &brush_policy,
        budgets: RenderBudgets::new(options),
        slice,
    };
    let total = page.composed_objects().count();
    let mut progress = WorkProgress::new(observer, ProgressStage::Rendering, total);
    render_pass(&mut svg, &composition, RenderPass::Base, &mut progress);
    if page
        .objects
        .iter()
        .any(|object| object.render_pass() == Some(RenderPass::Top))
    {
        let blend = if theme.is_dark() {
            Blend::Lighten
        } else {
            Blend::Darken
        };
        svg.scope(Group::new().blend(blend), |svg| {
            render_pass(svg, &composition, RenderPass::Top, &mut progress);
        });
    }
    render_pass(&mut svg, &composition, RenderPass::Masking, &mut progress);
    text_renderer.embed_fonts(&mut svg);
    svg
}

struct CompositionContext<'a> {
    page: &'a Page,
    media_assets: &'a [MediaAsset],
    flow_page_padding: Option<(u32, u32)>,
    text_renderer: &'a TextRenderer<'a>,
    theme: RenderTheme,
    replay: bool,
    body_text: Option<&'a PreparedBodyText>,
    brush_policy: &'a BrushPolicy<'a>,
    budgets: RenderBudgets,
    slice: Option<PageSlice>,
}

fn render_pass(
    svg: &mut Scene,
    context: &CompositionContext<'_>,
    pass: RenderPass,
    progress: &mut WorkProgress<'_>,
) {
    let mut calligraphy = crate::ink::calligraphy::CalligraphySession::new();
    let mut stroke_index = 0;
    for (object_index, object) in context.page.objects.iter().enumerate() {
        if let Some(selected) = object.render_pass() {
            if selected == pass {
                if pass == RenderPass::Base && object.standard_batch_boundary().is_some() {
                    calligraphy.reset();
                }
                if let Some(body) = context.body_text
                    && body.object_index == object_index
                {
                    body.paint(
                        svg,
                        context.page,
                        context.media_assets,
                        context.theme,
                        context.text_renderer,
                    );
                    progress.advance(1);
                } else {
                    render_object(
                        svg,
                        context,
                        object,
                        &mut stroke_index,
                        &mut calligraphy,
                        ObjectPlacement::Native,
                        progress,
                    );
                }
            } else {
                stroke_index += object.stroke_count();
            }
        }
    }
}

fn render_object(
    svg: &mut Scene,
    context: &CompositionContext<'_>,
    object: &PageObject,
    stroke_index: &mut usize,
    calligraphy_session: &mut crate::ink::calligraphy::CalligraphySession,
    placement: ObjectPlacement,
    progress: &mut WorkProgress<'_>,
) {
    let placement = placement.for_object(object);
    match object.content.leaf() {
        PageObjectContent::Stroke(stroke) => {
            let replay_index = context.replay.then_some(*stroke_index);
            let target = if placement == ObjectPlacement::Native {
                PageStrokeTarget::Canonical {
                    page_size: [context.page.width, context.page.height],
                    replay_index,
                    slice: context.slice,
                }
            } else {
                PageStrokeTarget::Compatibility { replay_index }
            };
            let handled = target.is_canonical_full_page()
                && try_render_full_page_stroke(svg, stroke, context) == StrokeDispatch::Handled;
            if !handled {
                render_stroke(
                    svg,
                    stroke,
                    context.theme,
                    target,
                    calligraphy_session,
                    context.brush_policy,
                    &context.budgets,
                );
            }
            *stroke_index += 1;
        }
        PageObjectContent::Element(element) => {
            render_element(svg, element, object.source_offset, context);
        }
        PageObjectContent::Container(children) => {
            for child in children {
                render_object(
                    svg,
                    context,
                    child,
                    stroke_index,
                    calligraphy_session,
                    placement,
                    progress,
                );
            }
        }
        PageObjectContent::Descendant(_) => unreachable!("leaf unwraps descendant content"),
    }
    progress.advance(1);
}

fn try_render_full_page_stroke(
    svg: &mut Scene,
    stroke: &Stroke,
    context: &CompositionContext<'_>,
) -> StrokeDispatch {
    if let Some(profile) = context.brush_policy.options.crayon2_grid_profile.as_ref()
        && [context.page.width, context.page.height] == [profile.width, profile.height]
        && stroke.color.is_some_and(|color| {
            let effective = context.theme.foreground_color(color);
            [effective.r, effective.g, effective.b]
                == [profile.rgba[0], profile.rgba[1], profile.rgba[2]]
                    .map(|v| (v * 255.).round() as u8)
        })
        && let (Ok(phase_x), Ok(phase_y)) = (
            profile.phase_x.as_slice().try_into(),
            profile.phase_y.as_slice().try_into(),
        )
    {
        let grid = crate::Crayon2HostGrid {
            phase_x,
            phase_y,
            point_atlas: &profile.point_atlas,
            background_texture: &profile.background_texture,
            width: profile.width,
            height: profile.height,
            clip_scale: profile.clip_scale,
            clip_translation: profile.clip_translation,
            background_scale: profile.background_scale,
            rgba: profile.rgba,
            background: None,
            max_samples: context.budgets.crayon2_grid_remaining.get(),
        };
        if let Ok((fragments, used)) = crate::ink::crayon2::sample_host_grid(stroke, &grid) {
            for fragment in fragments {
                let color = format!(
                    "#{:02x}{:02x}{:02x}",
                    fragment.rgb[0], fragment.rgb[1], fragment.rgb[2]
                );
                let bounds = BoundingBox {
                    x_min: f64::from(fragment.x),
                    y_min: f64::from(fragment.y),
                    x_max: f64::from(fragment.x + 1),
                    y_max: f64::from(fragment.y + 1),
                };
                svg.push(
                    rectangle(bounds, 0., 5)
                        .fill(Paint::from_hex(&color))
                        .fill_opacity(f64::from(fragment.alpha)),
                );
            }
            context
                .budgets
                .crayon2_grid_remaining
                .set(context.budgets.crayon2_grid_remaining.get() - used);
            return StrokeDispatch::Handled;
        }
    }
    #[cfg(feature = "pdf")]
    if context.brush_policy.options.old_pencil_pdf_profile
        && context.budgets.old_pencil_pdf_remaining_forms.get() > 0
        && [context.page.width, context.page.height] == [1920, 1080]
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
    if let Some(profile) = context.brush_policy.options.legacy_marker_vector_profile
        && legacy_marker_vector::render(
            svg,
            stroke,
            context.theme,
            [context.page.width, context.page.height],
            profile,
            &mut context.budgets.legacy_marker_budget.borrow_mut(),
        )
    {
        return StrokeDispatch::Handled;
    }
    if let Some(view) = context.brush_policy.options.inkpen2_half_grid_viewport
        && context
            .brush_policy
            .options
            .inkpen2_profile
            .is_some_and(|p| {
                matches!(
                    (p.screen_width, p.screen_height),
                    (1440, 2560) | (2560, 1440)
                )
            })
        && view.width.checked_mul(2) == Some(context.page.width)
        && view.height.checked_mul(2) == Some(context.page.height)
        && let Some(rendering) = stroke.rendering.as_ref()
        && rendering
            .style
            .color_argb
            .is_some_and(|argb| argb >> 24 == 255)
        && let Some(ink) = prepare_inkpen2_internal(
            stroke,
            context.brush_policy.options.inkpen2_profile,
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

fn render_line_background(
    svg: &mut Scene,
    page: &Page,
    lines: crate::model::page_background::LinePattern,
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
    dots: crate::model::page_background::DotPattern,
    theme: RenderTheme,
) {
    let crate::model::page_background::DotPattern {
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

fn render_element(
    svg: &mut Scene,
    element: &PageElement,
    source_offset: Option<usize>,
    context: &CompositionContext<'_>,
) {
    let CompositionContext {
        page,
        media_assets,
        flow_page_padding,
        text_renderer,
        theme,
        ..
    } = *context;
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
                context
                    .brush_policy
                    .options
                    .rotated_arc_sector_approximation,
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
