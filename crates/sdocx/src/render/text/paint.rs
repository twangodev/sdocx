use std::{cell::OnceCell, ops::Range};

use crate::fonts::{FontSynthesis, fontdb};
use unicode_bidi::{BidiClass, bidi_class};

use crate::render::vector::{
    Data, FontFamily, Group, Paint, Path, Rectangle, Scene, Styled, Text, TextAnchor, Transform,
    decimal,
};
use crate::render::{RenderTheme, push_text_span, render_flow_line, styled_tspan};
use crate::{ParagraphAlignment, PredefinedTextStyle};

use super::NativeTextVisualTransform;
#[cfg(feature = "pdf")]
use super::native_runs::{NativeBoundaryEntry, NativeRunBoundary, native_run_boundary};
use super::outline::{OutlineCache, OutlineSink, serialize, transformed};
use super::{StyledText, TextRenderer, TextStyle, WrappedLine};

mod native_plan_paint;
pub(in crate::render) use native_plan_paint::{NativePaintDispatcher, NativePaintTarget};

#[cfg(all(test, feature = "pdf"))]
mod identity_tests;

#[derive(Clone)]
struct PositionedSpan {
    source: Range<usize>,
    positions: Vec<f64>,
    offset_y: f64,
    style: TextStyle,
    font_face: Option<(fontdb::Weight, fontdb::Style)>,
    synthesis: FontSynthesis,
    positioned: bool,
    native_synthetic_italic: bool,
    native_flow_synthetic_italic: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SpanTextRole {
    Visible,
    NativeShear,
    OutlineCarrier,
}

struct OutlinedSpan {
    source: Range<usize>,
    // Emission consumes paths; source membership still owns manual decoration.
    paths: Option<Vec<Path>>,
}

impl PositionedSpan {
    fn admits_native_shear(&self) -> bool {
        self.native_synthetic_italic && self.synthesis.italic && self.offset_y == 0.0
    }
}

struct SvgOutlineSink(Data);

impl OutlineSink for SvgOutlineSink {
    fn move_to(&mut self, [x, y]: [f32; 2]) {
        self.0 = std::mem::take(&mut self.0).move_to((x, y));
    }

    fn line_to(&mut self, [x, y]: [f32; 2]) {
        self.0 = std::mem::take(&mut self.0).line_to((x, y));
    }

    fn quad_to(&mut self, [x1, y1]: [f32; 2], [x, y]: [f32; 2]) {
        self.0 = std::mem::take(&mut self.0).quadratic_curve_to((x1, y1, x, y));
    }

    fn cubic_to(&mut self, [x1, y1]: [f32; 2], [x2, y2]: [f32; 2], [x, y]: [f32; 2]) {
        self.0 = std::mem::take(&mut self.0).cubic_curve_to((x1, y1, x2, y2, x, y));
    }

    fn close(&mut self) {
        self.0 = std::mem::take(&mut self.0).close();
    }
}

fn native_visual_transform(skew_x: f32, baseline_y: f64) -> Option<Transform> {
    let metadata = NativeTextVisualTransform::new(skew_x, baseline_y)?;
    Some(Transform::matrix(metadata.forward(), 8, 8))
}

fn text_carrier(x: f64, baseline: f64) -> Text {
    Text::new("")
        .x(decimal(x, 2))
        .y(decimal(baseline, 2))
        .anchor(TextAnchor::Start)
        .family(FontFamily::Roboto)
        .preserve_space()
}

fn homogeneous_native_synthetic_italic(spans: &[PositionedSpan]) -> bool {
    !spans.is_empty() && spans.iter().all(PositionedSpan::admits_native_shear)
}

fn cluster_native_synthetic_italic(cluster: &super::measurement::MeasuredCluster) -> bool {
    cluster.run.native_flow_synthetic_italic
        && cluster.run.synthesis.italic
        && cluster.has_zero_glyph_owner_y_offsets()
}

fn has_positioned_mixed_native_synthetic_italic(spans: &[PositionedSpan]) -> bool {
    spans
        .iter()
        .any(|span| span.native_synthetic_italic && span.synthesis.italic)
        && spans
            .iter()
            .any(|span| !span.native_synthetic_italic || !span.synthesis.italic)
        && spans
            .iter()
            .all(|span| span.positioned && !span.positions.is_empty())
}

fn native_synthetic_italic_skew(spans: &[PositionedSpan]) -> Option<f32> {
    homogeneous_native_synthetic_italic(spans)
        .then(|| spans.first().map(|span| span.synthesis.skew_x()))
        .flatten()
}

fn outlined_synthetic_italic_span(
    span: &PositionedSpan,
    line: &WrappedLine,
    x: f64,
    baseline: f64,
    cache: &mut OutlineCache,
) -> Option<Vec<Path>> {
    if !span.native_flow_synthetic_italic
        || !span.synthesis.italic
        || span.offset_y != 0.0
        || span.style.bold
        || span.style.link_target.is_some()
        || span.synthesis.bold
    {
        return None;
    }
    let first = line
        .placements
        .partition_point(|placement| placement.cluster.source.end <= span.source.start);
    let last = line
        .placements
        .partition_point(|placement| placement.cluster.source.start < span.source.end);
    if first == last {
        return None;
    }
    let skew_x = span.synthesis.skew_x();
    let fill = Paint::from_hex(&span.style.color)?;
    if matches!(fill, Paint::None) {
        return None;
    }
    let mut glyph_origins = Vec::new();
    let mut requires_outline = false;
    for (index, placement) in line.placements.iter().enumerate().take(last).skip(first) {
        let cluster = &placement.cluster;
        if cluster.source.start < span.source.start
            || cluster.source.end > span.source.end
            || !cluster.run.native_flow_synthetic_italic
            || !cluster.run.synthesis.italic
            || cluster.run.variable
            || cluster.run.face.is_bitmap_font()
            || cluster.run.face.style != fontdb::Style::Normal
            || cluster.run.synthesis.skew_x() != skew_x
        {
            return None;
        }
        let position = line.text_position(index, true)?;
        let origin = [x + position.x + position.glyph_offset_x, baseline];
        let run = &cluster.run;
        let scale = run.style.font_size / f64::from(run.face.metrics.units_per_em);
        if !scale.is_finite() || scale <= 0.0 || !origin.into_iter().all(f64::is_finite) {
            return None;
        }
        let glyphs = run.glyphs.get(cluster.glyphs.clone())?;
        if glyphs.is_empty()
            || glyphs
                .iter()
                .any(|glyph| glyph.id == 0 || glyph.source.characters() != &cluster.source)
        {
            return None;
        }
        requires_outline |= glyphs.iter().any(|glyph| glyph.owner_offset[1] != 0.0);
        for glyph in glyphs {
            glyph_origins.push((
                &run.face,
                glyph.id,
                [
                    origin[0] + glyph.owner_offset[0],
                    origin[1] + glyph.owner_offset[1],
                ],
                scale,
            ));
        }
        if index + 1 < last && line.placements[index + 1].cluster.source.start != cluster.source.end
        {
            return None;
        }
    }
    if !requires_outline {
        return None;
    }
    let mut paths = Vec::with_capacity(glyph_origins.len());
    for (face, glyph_id, origin, scale) in glyph_origins {
        let outline = cache.get(face, glyph_id).ok()?;
        let outline = transformed(&outline, origin, scale, skew_x)?;
        if outline.is_empty() {
            continue;
        }
        let mut sink = SvgOutlineSink(Data::new());
        serialize(&outline, &mut sink);
        paths.push(Path::new().data(sink.0).fill(fill).aria_hidden());
    }
    (!paths.is_empty()).then_some(paths)
}

#[cfg(feature = "pdf")]
fn retained_visual_shear(
    placements: &[super::wrapping::PositionedCluster],
    baseline: f64,
) -> Option<NativeTextVisualTransform> {
    let first = placements.first()?;
    let skew_x = first.cluster.run.synthesis.skew_x();
    if !skew_x.is_finite() || skew_x == 0.0 || !first.cluster.run.synthesis.italic {
        return None;
    }
    let uniform = placements.iter().all(|placement| {
        placement.cluster.run.native_flow_synthetic_italic
            && placement.cluster.run.synthesis.italic
            && placement.cluster.run.synthesis.skew_x() == skew_x
            && cluster_native_synthetic_italic(&placement.cluster)
            && placement
                .cluster
                .retained_glyphs()
                .is_ok_and(|mut glyphs| glyphs.all(|glyph| glyph.offset_y == 0.0))
    });
    uniform.then(|| NativeTextVisualTransform::new(skew_x, baseline))?
}

#[allow(clippy::too_many_arguments)]
pub(in crate::render) fn render_measured_line(
    svg: &mut Scene,
    styled: &StyledText<'_>,
    line: &WrappedLine,
    left: f64,
    available_width: f64,
    baseline: f64,
    alignment: Option<ParagraphAlignment>,
    theme: RenderTheme,
    predefined: Option<PredefinedTextStyle>,
    renderer: &TextRenderer<'_>,
) {
    if line.source.is_empty() {
        return;
    }
    #[cfg(feature = "pdf")]
    if svg.retains_text() {
        if let Err(message) = render_retained_line(
            svg,
            styled,
            line,
            [left, available_width, baseline],
            alignment,
            theme,
            predefined,
            renderer,
        ) {
            svg.reject_native_text(message);
        }
        return;
    }
    let scoped_renderer = renderer.for_source(line.source.clone());
    let renderer = &scoped_renderer;
    if line.placements.is_empty() && line.objects.is_empty() {
        render_flow_line(
            svg,
            styled,
            line.source.clone(),
            left,
            left + available_width,
            baseline,
            alignment,
            theme,
            predefined,
            renderer,
        );
        return;
    }
    let x = left + super::line_alignment_offset(line.advance, available_width, alignment);
    if line.placements.is_empty()
        || line
            .objects
            .iter()
            .any(|object| matches!(object.prepared, Some(Err(_))))
    {
        render_text_fragments(svg, styled, line, x, baseline, theme, predefined, renderer);
        return;
    }
    let spans = positioned_spans(styled, line, x, baseline, theme, predefined, renderer);
    let Some(spans) = spans else {
        render_text_fragments(svg, styled, line, x, baseline, theme, predefined, renderer);
        return;
    };
    let visual_shear = native_synthetic_italic_skew(&spans)
        .and_then(|skew_x| native_visual_transform(skew_x, baseline));
    let mixed_native_synthetic_italic = has_positioned_mixed_native_synthetic_italic(&spans);
    let outline_order_is_explicit = spans.len() == 1
        || spans
            .iter()
            .all(|span| span.positioned && !span.positions.is_empty());
    let mut outline_cache = OutlineCache::default();
    let mut outlined_spans = if outline_order_is_explicit {
        spans
            .iter()
            .filter_map(|span| {
                outlined_synthetic_italic_span(span, line, x, baseline, &mut outline_cache).map(
                    |paths| OutlinedSpan {
                        source: span.source.clone(),
                        paths: Some(paths),
                    },
                )
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let text = text_carrier(x, baseline);
    let emit_span = |svg: &mut Scene, span: &PositionedSpan, role: SpanTextRole| {
        let Some(source) = styled.index.slice(span.source.clone()) else {
            return;
        };
        let mut style = span.style.clone();
        if span.positioned || role == SpanTextRole::OutlineCarrier {
            style.underline = false;
            style.strikethrough = false;
        }
        let mut node =
            styled_tspan(source, &style, styled.context()).y(decimal(baseline + span.offset_y, 5));
        if !span.positions.is_empty() {
            node = node.x_positions(&span.positions, 5);
        }
        if let Some((weight, face_style)) = span.font_face {
            node = node.font_face(weight, face_style);
        }
        if role == SpanTextRole::NativeShear && span.admits_native_shear() {
            node = node
                .font_synthesis(FontSynthesis {
                    italic: false,
                    ..span.synthesis
                })
                .font_style(fontdb::Style::Normal);
        } else {
            node = node.font_synthesis(span.synthesis);
        }
        if role == SpanTextRole::OutlineCarrier {
            node = node.fill_opacity(0.0);
        }
        push_text_span(svg, node, &style);
    };
    if !outlined_spans.is_empty() {
        for span in &spans {
            let paths = outlined_spans
                .iter_mut()
                .find(|outlined| outlined.source == span.source && outlined.paths.is_some())
                .and_then(|outlined| outlined.paths.take());
            if let Some(paths) = paths {
                svg.scope(Group::new(), |svg| {
                    svg.scope(text_carrier(x, baseline), |svg| {
                        emit_span(svg, span, SpanTextRole::OutlineCarrier);
                    });
                    for path in paths {
                        svg.push(path);
                    }
                });
            } else if span.admits_native_shear()
                && let Some(transform) = native_visual_transform(span.synthesis.skew_x(), baseline)
            {
                svg.scope(Group::new().transformed(transform), |svg| {
                    svg.scope(text_carrier(x, baseline), |svg| {
                        emit_span(svg, span, SpanTextRole::NativeShear);
                    });
                });
            } else {
                svg.scope(text_carrier(x, baseline), |svg| {
                    emit_span(svg, span, SpanTextRole::Visible);
                });
            }
        }
    } else if mixed_native_synthetic_italic {
        let mut start = 0;
        while start < spans.len() {
            let shear = spans[start].admits_native_shear();
            let mut end = start + 1;
            while end < spans.len() && spans[end].admits_native_shear() == shear {
                end += 1;
            }
            let emit_group_spans = |svg: &mut Scene| {
                for span in &spans[start..end] {
                    emit_span(svg, span, SpanTextRole::Visible);
                }
            };
            let text = text_carrier(x, baseline);
            if shear {
                let skew_x = spans[start].synthesis.skew_x();
                if let Some(transform) = native_visual_transform(skew_x, baseline) {
                    let emit_sheared_spans = |svg: &mut Scene| {
                        for span in &spans[start..end] {
                            emit_span(svg, span, SpanTextRole::NativeShear);
                        }
                    };
                    svg.scope(Group::new().transformed(transform), |svg| {
                        svg.scope(text, emit_sheared_spans)
                    });
                } else {
                    svg.scope(text, emit_group_spans);
                }
            } else {
                svg.scope(text, emit_group_spans);
            }
            start = end;
        }
    } else if let Some(transform) = visual_shear {
        let emit_spans = |svg: &mut Scene| {
            for span in &spans {
                emit_span(svg, span, SpanTextRole::NativeShear);
            }
        };
        svg.scope(Group::new().transformed(transform), |svg| {
            svg.scope(text, emit_spans)
        });
    } else {
        let emit_spans = |svg: &mut Scene| {
            for span in &spans {
                emit_span(svg, span, SpanTextRole::Visible);
            }
        };
        svg.scope(text, emit_spans);
    }
    for segment in spans
        .iter()
        .filter(|span| {
            span.positioned
                || outlined_spans
                    .iter()
                    .any(|outlined| outlined.source == span.source)
        })
        .flat_map(|span| styled.foreground_segments(span.source.clone()))
    {
        let style = styled.style_at(segment.start, theme, predefined);
        if !style.underline && !style.strikethrough {
            continue;
        }
        let first = line
            .placements
            .partition_point(|placement| placement.cluster.source.end <= segment.start);
        let last = line
            .placements
            .partition_point(|placement| placement.cluster.source.start < segment.end);
        if first == last {
            continue;
        }
        let intervals = line.placements[first..last].iter().map(|placement| {
            let start = x + placement.x;
            DecorationInterval {
                last_visual_rank: placement.visual_rank,
                start_x: start,
                end_x: start + placement.cluster.advance + placement.extra_advance,
            }
        });
        render_decoration_intervals(svg, &style, baseline, intervals);
    }
}

#[cfg(feature = "pdf")]
#[allow(clippy::too_many_arguments)]
fn render_retained_line(
    svg: &mut Scene,
    styled: &StyledText<'_>,
    line: &WrappedLine,
    frame: [f64; 3],
    alignment: Option<ParagraphAlignment>,
    theme: RenderTheme,
    predefined: Option<PredefinedTextStyle>,
    renderer: &TextRenderer<'_>,
) -> Result<(), String> {
    let advance = line
        .advance_for_paint(true)
        .ok_or_else(|| format!("unavailable canonical line geometry: {}", line.geometry))?;
    if line
        .objects
        .iter()
        .any(|object| matches!(object.prepared, Some(Err(_))))
    {
        return Err("rejected embedded object has no retained placeholder plan".into());
    }
    if line.placements.is_empty() {
        return if line.objects.is_empty() {
            Err("unmeasured text has no retained glyph plan".into())
        } else {
            Ok(())
        };
    }
    let [left, width, baseline] = frame;
    let x = left + super::line_alignment_offset(advance, width, alignment);
    for range in retained_text_ranges(line) {
        render_retained_fragment(
            svg,
            styled,
            line,
            range,
            [x, baseline],
            theme,
            predefined,
            renderer,
        )?;
    }
    render_retained_decorations(svg, styled, line, x, baseline, theme, predefined);
    Ok(())
}

#[cfg(feature = "pdf")]
fn retained_paint(
    style: &TextStyle,
    skew_x: f32,
) -> Result<super::native::NativeTextPaint, String> {
    let Some(crate::render::vector::ColorValue::Rgb(color)) =
        crate::render::vector::ColorValue::from_hex(&style.color)
    else {
        return Err("invalid retained text color".into());
    };
    Ok(super::native::NativeTextPaint {
        color,
        alpha: 255,
        bold: style.bold,
        skew_x,
    })
}

#[cfg(feature = "pdf")]
#[allow(clippy::too_many_arguments)]
fn render_retained_fragment(
    svg: &mut Scene,
    styled: &StyledText<'_>,
    line: &WrappedLine,
    range: Range<usize>,
    origin: [f64; 2],
    theme: RenderTheme,
    predefined: Option<PredefinedTextStyle>,
    renderer: &TextRenderer<'_>,
) -> Result<(), String> {
    use super::native::{NativeGlyph, NativeGlyphRun, NativeTextBlock};
    use std::sync::Arc;
    let [x, baseline] = origin;
    let first_cluster = line
        .placements
        .partition_point(|placement| placement.cluster.source.end <= range.start);
    let last_cluster = line
        .placements
        .partition_point(|placement| placement.cluster.source.start < range.end);
    let source_range = styled
        .index
        .source(range.clone())
        .ok_or("invalid retained line source")?;
    let source_start = range.start;
    let source: Arc<str> = styled
        .index
        .slice(range)
        .ok_or("invalid retained line source")?
        .into();
    let mut runs = Vec::new();
    let mut index = first_cluster;
    while index < last_cluster {
        let first = &line.placements[index];
        let measured = &first.cluster.run;
        let resolved = styled.resolved_style_at(first.cluster.source.start, theme, predefined);
        let style = &resolved.paint;
        renderer
            .for_source(first.cluster.source.clone())
            .report_resolution(style, styled.context());
        let paint = retained_paint(style, measured.synthesis.skew_x())?;
        let start_index = index;
        let mut clusters = Vec::new();
        while index < last_cluster
            && let Some(placement) = line.placements.get(index)
            && Arc::ptr_eq(&placement.cluster.run, measured)
        {
            if index > start_index {
                let next =
                    styled.resolved_style_at(placement.cluster.source.start, theme, predefined);
                if native_run_boundary(
                    NativeBoundaryEntry::from_span(&resolved.native_draw),
                    NativeBoundaryEntry::from_span(&next.native_draw),
                ) == NativeRunBoundary::Split
                    || retained_paint(&next.paint, measured.synthesis.skew_x())? != paint
                {
                    break;
                }
            }
            clusters.push((index, placement));
            index += 1;
        }
        clusters.sort_unstable_by_key(|(_, placement)| placement.cluster.glyphs.start);
        let mut glyphs = Vec::new();
        for (index, placement) in clusters {
            let position = line
                .text_position(index, true)
                .ok_or("missing canonical cluster position")?;
            for glyph in placement
                .cluster
                .retained_glyphs()
                .map_err(|error| error.to_string())?
            {
                if glyph.glyph_id == 0 {
                    renderer
                        .for_source(glyph.source.characters().clone())
                        .missing_glyphs(
                            &glyph.face.family,
                            styled
                                .index
                                .slice(glyph.source.characters().clone())
                                .unwrap_or(""),
                        );
                }
                glyphs.push(NativeGlyph {
                    glyph_id: glyph.glyph_id,
                    origin: [
                        x + position.x + position.glyph_offset_x + glyph.offset_x,
                        baseline + glyph.offset_y,
                    ],
                    advance: [glyph.advance_x, glyph.advance_y],
                    source: glyph
                        .source
                        .relative_to(&source_range)
                        .ok_or("retained glyph source is outside its text block")?,
                });
            }
        }
        runs.push(NativeGlyphRun {
            face: measured.face.clone(),
            font_size: measured.style.font_size,
            paint,
            glyphs,
            variable: measured.variable,
        });
    }
    let inkless = runs.iter().all(|run| {
        run.glyphs.iter().all(|glyph| {
            run.face
                .glyph_ink_bounds(glyph.glyph_id)
                .is_ok_and(|bounds| bounds.is_none())
        })
    });
    let native_text = svg.native_text().ok_or("scene does not retain text")?;
    let id = native_text
        .register_with_visual_transform(
            source_start,
            NativeTextBlock { source, runs },
            retained_visual_shear(&line.placements[first_cluster..last_cluster], baseline),
        )
        .map_err(|error| error.to_string())?;
    let visual_shear = native_text.visual_transform(id);
    let text = Text::new("")
        .native_id(id)
        .x(decimal(x, 5))
        .y(decimal(baseline, 5))
        .anchor(TextAnchor::Start)
        .family(FontFamily::Roboto)
        .preserve_space();
    let emit_spans = |svg: &mut Scene| {
        for (index, placement) in line
            .placements
            .iter()
            .enumerate()
            .take(last_cluster)
            .skip(first_cluster)
        {
            let (Some(position), Some(source)) = (
                line.text_position(index, true),
                styled.index.slice(placement.cluster.source.clone()),
            ) else {
                continue;
            };
            let style = styled.style_at(placement.cluster.source.start, theme, predefined);
            let mut style = renderer.output_style_with_face(&style, &placement.cluster.run.face);
            style.underline = false;
            style.strikethrough = false;
            let mut span = styled_tspan(source, &style, styled.context())
                .x_positions(&[x + position.x], 5)
                .font_face(
                    placement.cluster.run.face.weight,
                    placement.cluster.run.face.style,
                )
                .font_synthesis(placement.cluster.run.synthesis);
            if visual_shear.is_some()
                && placement.cluster.run.native_flow_synthetic_italic
                && placement.cluster.run.synthesis.italic
            {
                span = span.font_style(fontdb::Style::Normal);
            }
            push_text_span(svg, span, &style);
        }
        if inkless {
            let face = &line.placements[first_cluster].cluster.run.face;
            svg.push(
                crate::render::vector::TSpan::new(".")
                    .font_size(1)
                    .family(FontFamily::Named(&face.svg_family()))
                    .font_face(face.weight, face.style),
            );
        }
    };
    if let Some(transform) = visual_shear {
        let affine = Transform::matrix(transform.forward(), 8, 8);
        svg.scope(Group::new().transformed(affine), |svg| {
            svg.scope(text, emit_spans)
        });
    } else {
        svg.scope(text, emit_spans);
    }
    Ok(())
}

fn render_retained_decorations(
    svg: &mut Scene,
    styled: &StyledText<'_>,
    line: &WrappedLine,
    x: f64,
    baseline: f64,
    theme: RenderTheme,
    predefined: Option<PredefinedTextStyle>,
) {
    let mut index = 0;
    while let Some(first) = line.placements.get(index) {
        let style = styled.style_at(first.cluster.source.start, theme, predefined);
        if !style.underline && !style.strikethrough {
            index += 1;
            continue;
        }
        let run = &first.cluster.run;
        let start_index = index;
        let mut intervals = Vec::new();
        while let Some(placement) = line.placements.get(index) {
            let next = styled.style_at(placement.cluster.source.start, theme, predefined);
            if !same_decoration_style(&style, &next)
                || placement.cluster.run.face.id != run.face.id
                || placement.cluster.run.direction != run.direction
                || (index > start_index
                    && line.placements[index - 1].cluster.source.end
                        != placement.cluster.source.start)
            {
                break;
            }
            let Some(position) = line.text_position(index, true) else {
                index += 1;
                break;
            };
            let start = x + position.x;
            intervals.push(DecorationInterval {
                last_visual_rank: position.visual_rank,
                start_x: start,
                end_x: start + placement.cluster.advance + position.extra_advance,
            });
            index += 1;
        }
        render_decoration_intervals(svg, &style, baseline, intervals);
    }
}

fn same_decoration_style(left: &TextStyle, right: &TextStyle) -> bool {
    left.font_size == right.font_size
        && left.color == right.color
        && left.bold == right.bold
        && left.italic == right.italic
        && left.underline == right.underline
        && left.strikethrough == right.strikethrough
}

struct DecorationInterval {
    last_visual_rank: usize,
    start_x: f64,
    end_x: f64,
}

fn render_decoration_intervals(
    svg: &mut Scene,
    style: &TextStyle,
    baseline: f64,
    intervals: impl IntoIterator<Item = DecorationInterval>,
) {
    let mut intervals = intervals
        .into_iter()
        .filter(|interval| interval.end_x > interval.start_x)
        .collect::<Vec<_>>();
    intervals.sort_unstable_by_key(|interval| interval.last_visual_rank);
    let mut joined: Vec<DecorationInterval> = Vec::new();
    for interval in intervals {
        if let Some(previous) = joined.last_mut()
            && (interval.last_visual_rank == previous.last_visual_rank + 1
                || interval.start_x <= previous.end_x)
        {
            previous.last_visual_rank = interval.last_visual_rank;
            previous.start_x = previous.start_x.min(interval.start_x);
            previous.end_x = previous.end_x.max(interval.end_x);
        } else {
            joined.push(interval);
        }
    }
    let thickness = style.font_size * f64::from(1.0_f32 / 18.0);
    for offset in [
        style.underline.then_some(f64::from(1.0_f32 / 9.0)),
        style.strikethrough.then_some(f64::from(-2.0_f32 / 7.0)),
    ]
    .into_iter()
    .flatten()
    {
        for interval in &joined {
            svg.push(
                Rectangle::new()
                    .x(decimal(interval.start_x, 5))
                    .y(decimal(baseline + style.font_size * offset, 5))
                    .width(decimal((interval.end_x - interval.start_x).max(0.0), 5))
                    .height(decimal(thickness, 5))
                    .fill(Paint::from_hex(&style.color)),
            );
        }
    }
}

pub(in crate::render) fn text_ranges(line: &WrappedLine) -> Vec<Range<usize>> {
    let mut ranges = Vec::with_capacity(line.objects.len() + 1);
    let mut start = line.source.start;
    for object in &line.objects {
        if matches!(object.prepared, Some(Err(_))) {
            continue;
        }
        if start < object.object.source.start {
            ranges.push(start..object.object.source.start);
        }
        start = object.object.source.end;
    }
    if start < line.source.end {
        ranges.push(start..line.source.end);
    }
    ranges
}

#[cfg(feature = "pdf")]
fn retained_text_ranges(line: &WrappedLine) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    for range in text_ranges(line) {
        let first = line
            .placements
            .partition_point(|placement| placement.cluster.source.end <= range.start);
        let last = line
            .placements
            .partition_point(|placement| placement.cluster.source.start < range.end);
        if first == last {
            ranges.push(range);
            continue;
        }
        let synthetic_italic = |index: usize| {
            let placement = &line.placements[index];
            placement.cluster.run.native_flow_synthetic_italic
                && placement.cluster.run.synthesis.italic
                && placement
                    .cluster
                    .retained_glyphs()
                    .is_ok_and(|mut glyphs| glyphs.all(|glyph| glyph.offset_y == 0.0))
        };
        let mut start = range.start;
        let mut previous = synthetic_italic(first);
        for (index, placement) in line
            .placements
            .iter()
            .enumerate()
            .take(last)
            .skip(first + 1)
        {
            let current = synthetic_italic(index);
            if current != previous {
                let boundary = placement.cluster.source.start;
                if start < boundary {
                    ranges.push(start..boundary);
                }
                start = boundary;
                previous = current;
            }
        }
        if start < range.end {
            ranges.push(start..range.end);
        }
    }
    ranges
}

#[allow(clippy::too_many_arguments)]
fn render_text_fragments(
    svg: &mut Scene,
    styled: &StyledText<'_>,
    line: &WrappedLine,
    x: f64,
    baseline: f64,
    theme: RenderTheme,
    predefined: Option<PredefinedTextStyle>,
    renderer: &TextRenderer<'_>,
) {
    for range in text_ranges(line) {
        let first = line
            .placements
            .partition_point(|placement| placement.cluster.source.end <= range.start);
        let last = line
            .placements
            .partition_point(|placement| placement.cluster.source.start < range.end);
        let placements = &line.placements[first..last];
        let offset = placements.first().map_or_else(
            || {
                line.objects
                    .iter()
                    .rev()
                    .find(|object| object.object.source.end <= range.start)
                    .map_or(0.0, |object| {
                        object.x - object.object.left_margin + object.object.advance()
                    })
            },
            |placement| placement.x,
        );
        let advance = placements
            .iter()
            .map(|placement| placement.cluster.advance)
            .sum::<f64>();
        render_flow_line(
            svg,
            styled,
            range,
            x + offset,
            x + offset + advance,
            baseline,
            None,
            theme,
            predefined,
            renderer,
        );
    }
}

fn positioned_spans(
    styled: &StyledText<'_>,
    line: &WrappedLine,
    x: f64,
    baseline: f64,
    theme: RenderTheme,
    predefined: Option<PredefinedTextStyle>,
    renderer: &TextRenderer<'_>,
) -> Option<Vec<PositionedSpan>> {
    let contexts = if line.native_positioned {
        &[][..]
    } else {
        paragraph_bidi_contexts(styled, line.source.start)
    };
    let mut context_index = contexts.partition_point(|range| range.end <= line.source.start);
    let mut cluster_contexts = Vec::with_capacity(line.placements.len());
    let mut offsets = Vec::with_capacity(line.placements.len());
    if !x.is_finite() || !baseline.is_finite() {
        return None;
    }
    for placement in &line.placements {
        let cluster = &placement.cluster;
        let text = styled.index.slice(cluster.source.clone())?;
        while contexts
            .get(context_index)
            .is_some_and(|range| range.end <= cluster.source.start)
        {
            context_index += 1;
        }
        let context = contexts
            .get(context_index)
            .filter(|range| range.start < cluster.source.end)
            .map(|_| context_index);
        cluster_contexts.push(context);
        if cluster.run.glyphs[cluster.glyphs.clone()]
            .iter()
            .any(|glyph| glyph.id == 0)
        {
            renderer
                .for_source(cluster.source.clone())
                .missing_glyphs(&cluster.run.face.family, text);
            offsets.push(None);
            continue;
        }
        let offset = if line.native_positioned {
            cluster.native_paint_offset(text).ok().flatten()
        } else {
            context
                .is_none()
                .then(|| cluster.paint_offset(text).ok().flatten())
                .flatten()
        };
        if offset.is_none_or(|offset| {
            !(x + placement.x + offset.x).is_finite() || !(baseline + offset.y).is_finite()
        }) {
            renderer
                .for_source(cluster.source.clone())
                .glyph_positioning_unsupported(&cluster.run.face.family, text);
            offsets.push(None);
        } else {
            offsets.push(offset);
        }
    }
    let mut result = Vec::new();
    let mut index = 0;
    for segment in styled.foreground_segments(line.source.clone()) {
        let style = styled.style_at(segment.start, theme, predefined);
        while index < line.placements.len()
            && line.placements[index].cluster.source.start < segment.end
        {
            let first = &line.placements[index];
            let crosses_style = first.cluster.source.start < segment.start
                || first.cluster.source.end > segment.end;
            if crosses_style || offsets[index].is_none() {
                if crosses_style {
                    renderer
                        .for_source(first.cluster.source.clone())
                        .glyph_positioning_unsupported(
                            &first.cluster.run.face.family,
                            styled.index.slice(first.cluster.source.clone())?,
                        );
                }
                let mut source = first.cluster.source.clone();
                let origin = x + first.x;
                let run = &first.cluster.run;
                let mut native_synthetic_italic = cluster_native_synthetic_italic(&first.cluster);
                let context = cluster_contexts[index];
                index += 1;
                while let Some(next) = line.placements.get(index)
                    && offsets[index].is_none()
                    && (line.placements[index - 1].extra_advance == 0.0 || context.is_some())
                    && next.cluster.source.start == source.end
                    && next.cluster.run.face.id == run.face.id
                    && (next.cluster.run.direction == run.direction
                        || context.is_some() && cluster_contexts[index] == context)
                    && next.cluster.run.style.font_size == run.style.font_size
                    && next.cluster.run.coverage_fallback == run.coverage_fallback
                    && next.cluster.run.synthesis == run.synthesis
                    && next.cluster.run.native_flow_synthetic_italic
                        == run.native_flow_synthetic_italic
                {
                    native_synthetic_italic &= cluster_native_synthetic_italic(&next.cluster);
                    source.end = next.cluster.source.end;
                    index += 1;
                }
                for (part, source) in styled.foreground_segments(source).enumerate() {
                    let style = styled.style_at(source.start, theme, predefined);
                    renderer
                        .for_source(source.clone())
                        .report_resolution(&style, styled.context());
                    result.push(PositionedSpan {
                        source,
                        positions: if part == 0 { vec![origin] } else { Vec::new() },
                        offset_y: 0.0,
                        style: renderer.output_style_with_face(&style, &run.face),
                        font_face: run
                            .coverage_fallback
                            .then_some((run.face.weight, run.face.style)),
                        synthesis: run.synthesis,
                        positioned: false,
                        native_synthetic_italic,
                        native_flow_synthetic_italic: run.native_flow_synthetic_italic,
                    });
                }
                continue;
            }
            let offset_y = offsets[index]?.y;
            let mut source = first.cluster.source.clone();
            let mut positions = vec![x + first.x + offsets[index]?.x];
            let face = &first.cluster.run.face;
            let font_face = first
                .cluster
                .run
                .coverage_fallback
                .then_some((face.weight, face.style));
            let synthesis = first.cluster.run.synthesis;
            let native_synthetic_italic = cluster_native_synthetic_italic(&first.cluster);
            index += 1;
            if source.len() == 1 {
                while let Some(next) = line.placements.get(index)
                    && next.cluster.source.start == source.end
                    && next.cluster.source.end <= segment.end
                    && next.cluster.source.len() == 1
                    && next.cluster.run.face.id == face.id
                    && next.cluster.run.synthesis == synthesis
                    && next.cluster.run.native_flow_synthetic_italic
                        == first.cluster.run.native_flow_synthetic_italic
                    && cluster_native_synthetic_italic(&next.cluster) == native_synthetic_italic
                    && offsets[index].is_some()
                    && offsets[index]?.y == offset_y
                {
                    source.end = next.cluster.source.end;
                    positions.push(x + next.x + offsets[index]?.x);
                    index += 1;
                }
            }
            renderer
                .for_source(source.clone())
                .report_resolution(&style, styled.context());
            result.push(PositionedSpan {
                source,
                positions,
                offset_y,
                style: renderer.output_style_with_face(&style, face),
                font_face,
                synthesis,
                positioned: true,
                native_synthetic_italic,
                native_flow_synthetic_italic: first.cluster.run.native_flow_synthetic_italic,
            });
        }
    }
    Some(result)
}

struct ParagraphContexts {
    source: Range<usize>,
    contexts: OnceCell<Vec<Range<usize>>>,
}

pub(super) struct ParagraphBidiContexts {
    paragraphs: Vec<ParagraphContexts>,
}

impl ParagraphBidiContexts {
    pub fn new(index: &crate::text_index::TextIndex<'_>) -> Self {
        Self {
            paragraphs: index
                .native_paragraphs()
                .map(|paragraph| ParagraphContexts {
                    source: paragraph.content,
                    contexts: OnceCell::new(),
                })
                .collect(),
        }
    }

    fn at(&self, index: &crate::text_index::TextIndex<'_>, source_start: usize) -> &[Range<usize>] {
        let Some(paragraph) = index
            .paragraph_index(source_start)
            .and_then(|ordinal| self.paragraphs.get(ordinal as usize))
        else {
            return &[];
        };
        paragraph.contexts.get_or_init(|| {
            index
                .slice(paragraph.source.clone())
                .map(|text| bidi_contexts(text, paragraph.source.start))
                .unwrap_or_default()
        })
    }
}

pub(in crate::render) fn paragraph_bidi_contexts<'styled>(
    styled: &'styled StyledText<'_>,
    source_start: usize,
) -> &'styled [Range<usize>] {
    styled.bidi_contexts.at(&styled.index, source_start)
}

fn bidi_contexts(text: &str, source_start: usize) -> Vec<Range<usize>> {
    #[derive(PartialEq)]
    enum Context {
        Embedding,
        Isolate,
    }
    let mut contexts = Vec::new();
    let mut stack = Vec::new();
    let mut isolate_depth = 0;
    let mut start = source_start;
    let mut end = source_start;
    for (index, scalar) in text.chars().enumerate() {
        let index = source_start + index;
        end = index + 1;
        let class = bidi_class(scalar);
        match class {
            BidiClass::LRE
            | BidiClass::RLE
            | BidiClass::LRO
            | BidiClass::RLO
            | BidiClass::LRI
            | BidiClass::RLI
            | BidiClass::FSI => {
                if stack.is_empty() {
                    start = index;
                }
                let kind = if matches!(class, BidiClass::LRI | BidiClass::RLI | BidiClass::FSI) {
                    isolate_depth += 1;
                    Context::Isolate
                } else {
                    Context::Embedding
                };
                stack.push(kind);
            }
            BidiClass::PDF if stack.last() == Some(&Context::Embedding) => {
                stack.pop();
                if stack.is_empty() {
                    contexts.push(start..end);
                }
            }
            BidiClass::PDI if isolate_depth > 0 => {
                while stack.pop() != Some(Context::Isolate) {}
                isolate_depth -= 1;
                if stack.is_empty() {
                    contexts.push(start..end);
                }
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        contexts.push(start..end);
    }
    contexts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_index::TextIndex;

    fn synthetic_italic_span(offset_y: f64) -> PositionedSpan {
        PositionedSpan {
            source: 0..1,
            positions: vec![0.0],
            offset_y,
            style: TextStyle {
                font_size: 12.0,
                family: None,
                color: "#000000".into(),
                source_color: crate::Color::rgb(0, 0, 0),
                bold: false,
                italic: true,
                underline: false,
                strikethrough: false,
                link_target: None,
            },
            font_face: None,
            synthesis: FontSynthesis {
                bold: false,
                italic: true,
            },
            positioned: true,
            native_synthetic_italic: true,
            native_flow_synthetic_italic: true,
        }
    }

    #[test]
    fn svg_shear_admission_requires_uniform_native_italic_baseline() {
        assert!(homogeneous_native_synthetic_italic(&[
            synthetic_italic_span(0.0)
        ]));
        assert!(!homogeneous_native_synthetic_italic(&[]));
        assert!(!homogeneous_native_synthetic_italic(&[
            synthetic_italic_span(0.0),
            PositionedSpan {
                native_synthetic_italic: false,
                synthesis: FontSynthesis::default(),
                ..synthetic_italic_span(0.0)
            },
        ]));
        assert!(!homogeneous_native_synthetic_italic(&[
            synthetic_italic_span(1.0)
        ]));
        assert!(homogeneous_native_synthetic_italic(&[PositionedSpan {
            positioned: false,
            ..synthetic_italic_span(0.0)
        }]));
    }

    #[test]
    fn mixed_svg_shear_requires_explicit_fragment_positions() {
        let normal = PositionedSpan {
            native_synthetic_italic: false,
            synthesis: FontSynthesis::default(),
            style: TextStyle {
                italic: false,
                ..synthetic_italic_span(0.0).style
            },
            ..synthetic_italic_span(0.0)
        };
        let italic = synthetic_italic_span(0.0);
        assert!(has_positioned_mixed_native_synthetic_italic(&[
            normal.clone(),
            italic.clone(),
            normal.clone(),
        ]));
        assert!(!has_positioned_mixed_native_synthetic_italic(&[
            normal.clone(),
            PositionedSpan {
                positions: Vec::new(),
                positioned: false,
                ..italic
            },
            normal,
        ]));
    }

    #[test]
    fn paragraph_contexts_are_lazy_and_shared_across_wrapped_lines() {
        let text = "😀A\u{2067}אב\u{202a}XYZ\u{202c}ג\u{2069}Z\n\u{202e}ab😀\n\u{2066}A\u{2069}Z";
        let index = TextIndex::new(text);
        let cache = ParagraphBidiContexts::new(&index);
        assert!(
            cache
                .paragraphs
                .iter()
                .all(|paragraph| paragraph.contexts.get().is_none())
        );
        for paragraph in index.native_paragraphs() {
            let expected = bidi_contexts(
                index.slice(paragraph.content.clone()).unwrap(),
                paragraph.content.start,
            );
            let first = cache.at(&index, paragraph.content.start);
            assert_eq!(first, expected);
            for line_start in paragraph.content.clone() {
                let cached = cache.at(&index, line_start);
                assert_eq!(cached, first);
                assert_eq!(cached.as_ptr(), first.as_ptr());
            }
        }
        assert!(
            cache
                .paragraphs
                .iter()
                .all(|paragraph| paragraph.contexts.get().is_some())
        );
        assert!(cache.at(&index, index.len() + 1).is_empty());
    }

    #[test]
    fn long_fallback_paragraph_is_analyzed_once() {
        let text = "中".repeat(80_000);
        let index = TextIndex::new(&text);
        let cache = ParagraphBidiContexts::new(&index);
        for line_start in (0..index.len()).step_by(40) {
            assert!(cache.at(&index, line_start).is_empty());
            assert_eq!(
                cache
                    .paragraphs
                    .iter()
                    .filter(|paragraph| paragraph.contexts.get().is_some())
                    .count(),
                1
            );
        }
        assert_eq!(cache.paragraphs.len(), 1);
    }

    #[test]
    fn cached_context_ranges_preserve_unclosed_and_nested_controls() {
        for (text, expected) in [
            ("😀\u{2067}A\u{202a}B\u{2069}Z", Some(1..6)),
            ("A\u{202e}😀B", Some(1..4)),
            ("A\u{2067}B\u{202c}C", Some(1..5)),
            ("\u{2069}A\u{202c}Z", None),
        ] {
            let index = TextIndex::new(text);
            let cache = ParagraphBidiContexts::new(&index);
            let expected = expected.as_slice();
            assert_eq!(cache.at(&index, 0), expected);
            assert_eq!(cache.at(&index, index.len()), expected);
        }
    }
}
