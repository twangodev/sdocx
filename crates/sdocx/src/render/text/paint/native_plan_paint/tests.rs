use super::*;
use crate::BoundingBox;
use crate::fonts::FontBook;
use crate::render::text::native_paint_plan::test_support::cell_text;
use crate::render::text::{
    NativeCellTextConstraints, TextContext, TextFrame, TextSettings, layout_table_cell_text,
};
use crate::render::vector::{ClipPath, Definitions, Rectangle, Svg};
fn layout(
    styled: &StyledText<'_>,
    width: i32,
    origin: [f64; 2],
    renderer: &TextRenderer<'_>,
) -> TextLayout {
    let mut layout = layout_table_cell_text(
        styled,
        TextFrame {
            bbox: BoundingBox {
                x_min: 0.0,
                y_min: 0.0,
                x_max: f64::from(width),
                y_max: 1000.0,
            },
            gravity: Some(0),
            exclusions: &[],
        },
        NativeCellTextConstraints {
            width,
            height_limit: 1000.0,
        },
        RenderTheme::for_canvas(false),
        renderer,
    )
    .unwrap();
    layout.translate(origin[0], origin[1]);
    layout
}

#[test]
fn native_cell_clip_requests_report_only_certified_plan_failures_at_the_table_anchor() {
    let fonts = FontBook::default();
    let theme = RenderTheme::for_canvas(false);
    let settings = TextSettings::resolved();
    for (placement, expected) in [
        (
            Ok(NativeCellTextPlacement::Unknown),
            super::super::super::ObjectDiagnosticKind::UnsupportedCellClipping,
        ),
        (
            Err(NativeCellClipError),
            super::super::super::ObjectDiagnosticKind::InvalidBounds,
        ),
    ] {
        let renderer = TextRenderer::new(settings, &fonts);
        let source = cell_text("AV abc", 50.);
        let styled = StyledText::new(&source, TextContext::Flow, settings);
        let mut layout = layout(&styled, 0, [0.0, 0.0], &renderer);
        let mut scene = Scene::new(Svg::new());
        let conservative = scene.definition::<Clip>();
        scene.push(
            Definitions::new()
                .add(ClipPath::new(&conservative).add(Rectangle::new().width(1000).height(1000))),
        );
        let mut target = NativePaintTarget::new(false, None).with_cell(23, placement);
        target.conservative_clip = Some(conservative);
        let mut dispatcher = NativePaintDispatcher::new(
            &styled,
            &layout,
            theme,
            &renderer,
            &vec![true; layout.lines.len()],
            target,
        )
        .unwrap();
        let groups: Vec<_> = dispatcher.groups_by_line.values().flatten().collect();
        assert_eq!(groups.len(), 1);
        assert!(groups[0].clip.is_none());
        assert_eq!(groups[0].run.origin, [0.448_242_2, 50.]);
        for (index, line) in layout.lines.iter().enumerate() {
            dispatcher.paint_line(&mut scene, &styled, index, line, theme, &renderer);
        }
        let svg = scene.finish();
        let xml = roxmltree::Document::parse(&svg).unwrap();
        for text in xml.descendants().filter(|node| node.has_tag_name("text")) {
            assert!(
                text.ancestors()
                    .any(|node| node.attribute("clip-path").is_some())
            );
        }
        assert_eq!(
            renderer.object_diagnostics(),
            vec![super::super::super::ObjectDiagnostic {
                anchor_utf16: 23,
                kind: expected,
            }]
        );
        assert!(renderer.diagnostics().is_empty());
        #[cfg(feature = "pdf")]
        {
            let mut pdf_target = target;
            pdf_target.retain_text = true;
            let pdf_dispatcher = NativePaintDispatcher::new(
                &styled,
                &layout,
                theme,
                &renderer,
                &vec![true; layout.lines.len()],
                pdf_target,
            )
            .unwrap();
            for group in pdf_dispatcher.groups_by_line.into_values().flatten() {
                assert!(group.clip.is_none());
                let block = group.retained.unwrap();
                assert_eq!(
                    block.source.as_ref(),
                    styled
                        .index
                        .slice(group.run.source.characters().clone())
                        .unwrap()
                );
                assert_eq!(block.runs[0].glyphs.len(), group.run.glyphs.len());
                for (actual, cached) in block.runs[0].glyphs.iter().zip(&group.run.glyphs) {
                    assert_eq!(actual.glyph_id, cached.glyph_id);
                    assert_eq!(actual.origin, cached.origin.map(f64::from));
                }
            }
        }
        let before = renderer.object_diagnostics();
        let hidden = NativePaintDispatcher::new(
            &styled,
            &layout,
            theme,
            &renderer,
            &vec![false; layout.lines.len()],
            NativePaintTarget::new(false, None).with_cell(47, placement),
        )
        .unwrap();
        assert!(hidden.groups_by_line.is_empty());
        assert_eq!(renderer.object_diagnostics(), before);
        layout.native_frame = None;
        assert!(
            NativePaintDispatcher::new(
                &styled,
                &layout,
                theme,
                &renderer,
                &vec![true; layout.lines.len()],
                NativePaintTarget::new(false, None).with_cell(47, placement),
            )
            .is_none()
        );
        assert_eq!(renderer.object_diagnostics(), before);
    }

    let renderer = TextRenderer::new(settings, &fonts);
    let source = cell_text("\n", 17.);
    let styled = StyledText::new(&source, TextContext::Flow, settings);
    let layout = layout(&styled, 80, [0.0, 0.0], &renderer);
    let dispatcher = NativePaintDispatcher::new(
        &styled,
        &layout,
        theme,
        &renderer,
        &vec![true; layout.lines.len()],
        NativePaintTarget::new(false, None).with_cell(47, Ok(NativeCellTextPlacement::Unknown)),
    )
    .unwrap();
    assert!(dispatcher.groups_by_line.is_empty());
    assert!(renderer.object_diagnostics().is_empty());
}

#[test]
fn visible_source_projection_keeps_the_original_cached_run_clip() {
    let fonts = FontBook::default();
    let settings = TextSettings::resolved();
    let renderer = TextRenderer::new(settings, &fonts);
    let theme = RenderTheme::for_canvas(false);
    let source = cell_text("AV abc", 50.);
    let styled = StyledText::new(&source, TextContext::Flow, settings);
    let layout = layout(&styled, 40, [0.0, 0.0], &renderer);
    let plan = native_paint_plan(&styled, &layout, theme).unwrap();
    let context = super::super::super::native_cell_clip::NativeCellTextClipContext::new(
        [0.0, 0.0, 1000.0, 0.0],
        [7.0, 11.0],
    )
    .unwrap();
    let clips = plan
        .runs
        .iter()
        .map(|run| {
            Some(NativeRunClip::new(context.decide(run.layout.0).unwrap(), [3.125, 4.375]).unwrap())
        })
        .collect::<Vec<_>>();
    let visible = (0..layout.lines.len())
        .map(|index| index % 2 == 0)
        .collect::<Vec<_>>();
    let projected = project_groups(&plan, &styled, &layout, &visible, None, false, &clips).unwrap();
    assert!(!projected.is_empty());
    assert!(projected.len() < plan.runs.len());
    for ProjectedPaintRun { run, clip, .. } in projected {
        let original = plan
            .runs
            .iter()
            .position(|original| {
                original.source.characters().start <= run.source.characters().start
                    && run.source.characters().end <= original.source.characters().end
            })
            .unwrap();
        assert_eq!(clip, clips[original]);
    }
}

#[test]
fn full_source_svg_groups_follow_captured_cached_origins_and_combining_owners() {
    let fonts = FontBook::default();
    let settings = TextSettings::resolved();
    let theme = RenderTheme::for_canvas(false);
    struct ExpectedRun {
        range: [u64; 2],
        origin: [f64; 2],
        positions: &'static [f64],
    }
    for (name, size, width, expected) in [
        (
            "AV abc",
            50.0,
            0,
            &[ExpectedRun {
                range: [0, 5],
                origin: [0.4482421875, 50.0],
                positions: &[
                    0.4482421875,
                    30.94140625,
                    62.7529296875,
                    75.130859375,
                    102.328125,
                    130.3798828125,
                ],
            }][..],
        ),
        (
            "ÁB",
            17.0,
            0,
            &[ExpectedRun {
                range: [0, 2],
                origin: [0.16500091552734375, 17.0],
                positions: &[0.16500091552734375, 11.255001068115234],
            }][..],
        ),
        (
            "AV\nToTo",
            17.0,
            0,
            &[
                ExpectedRun {
                    range: [0, 1],
                    origin: [0.4060935974121094, 17.0],
                    positions: &[0.4060935974121094, 10.773905754089355],
                },
                ExpectedRun {
                    range: [3, 6],
                    origin: [0.0, 39.95000076293945],
                    positions: &[
                        0.0,
                        9.31820297241211,
                        19.018203735351562,
                        28.336406707763672,
                    ],
                },
            ][..],
        ),
        (
            "\nAV",
            17.0,
            80,
            &[ExpectedRun {
                range: [1, 2],
                origin: [0.0, 39.95000076293945],
                positions: &[0.0, 10.367812156677246],
            }][..],
        ),
    ] {
        let content = cell_text(name, size);
        let styled = StyledText::new(&content, TextContext::Flow, settings);
        let renderer = TextRenderer::new(settings, &fonts);
        let translation = [11.125, 23.375];
        let layout = layout(&styled, width, translation, &renderer);
        let mut dispatcher = NativePaintDispatcher::new(
            &styled,
            &layout,
            theme,
            &renderer,
            &vec![true; layout.lines.len()],
            NativePaintTarget::new(false, None),
        )
        .unwrap_or_else(|| panic!("capture {name} must reach the certified SVG writer"));
        assert_eq!(
            dispatcher.groups_by_line.values().flatten().count(),
            expected.len(),
            "{name}"
        );
        for (group, captured) in dispatcher.groups_by_line.values().flatten().zip(expected) {
            let source = group.run.source.utf16();
            assert_eq!(
                [u64::from(source.start), u64::from(source.end - 1)],
                captured.range,
                "{name} native run order"
            );
        }
        let mut scene = Scene::new(Svg::new());
        scene.text_source(|scene| {
            for (index, line) in layout.lines.iter().enumerate() {
                dispatcher.paint_line(scene, &styled, index, line, theme, &renderer);
            }
        });
        let svg = scene.finish();
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let groups = xml
            .descendants()
            .filter(|node| node.has_tag_name("text"))
            .collect::<Vec<_>>();
        assert_eq!(groups.len(), expected.len(), "{name}");
        for (group, captured) in groups.iter().zip(expected) {
            for (axis, shift) in ["x", "y"].into_iter().zip(translation) {
                let index = usize::from(axis == "y");
                let actual: f64 = group.attribute(axis).unwrap().parse().unwrap();
                let expected = captured.origin[index] + shift;
                assert_eq!(actual, expected, "{name} {axis}");
            }
            let spans = group
                .descendants()
                .filter(|node| node.has_tag_name("tspan"))
                .collect::<Vec<_>>();
            let positions = spans
                .iter()
                .flat_map(|span| span.attribute("x").unwrap().split_whitespace())
                .map(|position| position.parse::<f64>().unwrap())
                .collect::<Vec<_>>();
            let captured_positions = captured.positions;
            assert_eq!(positions.len(), captured_positions.len(), "{name}");
            for (actual, expected) in positions.into_iter().zip(captured_positions) {
                let expected = expected + translation[0];
                assert_eq!(actual, expected, "{name} glyph x");
            }
            for span in spans {
                let baseline: f64 = span.attribute("y").unwrap().parse().unwrap();
                let expected = captured.origin[1] + translation[1];
                assert_eq!(baseline, expected, "{name} glyph y");
                assert_eq!(span.attribute("fill"), Some("#252525"));
            }
        }
        let source = groups
            .iter()
            .flat_map(|group| {
                group
                    .descendants()
                    .filter(|node| node.has_tag_name("tspan"))
                    .filter_map(|node| node.text())
            })
            .collect::<String>();
        assert_eq!(source, content.text.replace('\n', ""), "{name}");
        assert!(
            renderer.diagnostics().is_empty(),
            "{name}: {:?}",
            renderer.diagnostics()
        );
    }
}

#[cfg(feature = "pdf")]
#[test]
fn visible_source_projection_retains_cached_pdf_geometry_without_hidden_actual_text() {
    let content = cell_text("AV abc", 50.);
    let fonts = FontBook::default();
    let settings = TextSettings::resolved();
    let renderer = TextRenderer::new(settings, &fonts);
    let styled = StyledText::new(&content, TextContext::Flow, settings);
    let translation = [11.125, 23.375];
    let theme = RenderTheme::for_canvas(false);
    let layout = layout(&styled, 40, translation, &renderer);
    let mut visible = vec![false; layout.lines.len()];
    visible[1] = true;
    let mut dispatcher = NativePaintDispatcher::new(
        &styled,
        &layout,
        theme,
        &renderer,
        &visible,
        NativePaintTarget::new(true, None),
    )
    .unwrap();
    assert_eq!(dispatcher.groups_by_line.values().flatten().count(), 1);
    let mut scene = Scene::new(Svg::new());
    scene.retain_native_paint();
    scene.text_source(|scene| {
        dispatcher.paint_line(scene, &styled, 1, &layout.lines[1], theme, &renderer)
    });
    let blocks = scene
        .native_text()
        .iter()
        .map(|(_, block)| block)
        .collect::<Vec<_>>();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].source.as_ref(), "V");
    assert_eq!(blocks[0].runs.len(), 1);
    assert_eq!(blocks[0].runs[0].glyphs.len(), 1);
    let glyph = &blocks[0].runs[0].glyphs[0];
    assert_eq!(glyph.glyph_id, 59);
    assert_eq!(glyph.source.characters(), &(0..1));
    assert_eq!(glyph.source.utf16(), &(0..1));
    assert_eq!(
        glyph.origin,
        [4.09423828125 + translation[0], 117.5 + translation[1]]
    );
    assert!(scene.finish_retained().text_error.is_none());
    assert!(renderer.diagnostics().is_empty());
}

#[cfg(feature = "pdf")]
#[test]
fn stacked_marks_keep_captured_pdf_glyphs_with_an_explicit_svg_projection_fallback() {
    let fonts = FontBook::default();
    let settings = TextSettings::resolved();
    let theme = RenderTheme::for_canvas(false);
    for size in [17.0, 50.0] {
        let content = cell_text("A̅̇B", size);
        let styled = StyledText::new(&content, TextContext::Flow, settings);
        let renderer = TextRenderer::new(settings, &fonts);
        let layout = layout(&styled, 0, [0.0; 2], &renderer);
        let plan = native_paint_plan(&styled, &layout, theme).unwrap();
        assert_eq!(plan.runs.len(), 1);
        let visible = vec![true; layout.lines.len()];
        assert!(
            NativePaintDispatcher::new(
                &styled,
                &layout,
                theme,
                &renderer,
                &visible,
                NativePaintTarget::new(false, None)
            )
            .is_none()
        );
        assert_eq!(
            renderer.diagnostics(),
            [super::super::super::TextDiagnostic {
                kind: super::super::super::TextDiagnosticKind::UnsupportedGlyphPositioning,
                family: "native".into(),
                codepoints: vec![65, 66, 773, 775],
            }]
        );
        let renderer = TextRenderer::new(settings, &fonts);
        let mut dispatcher = NativePaintDispatcher::new(
            &styled,
            &layout,
            theme,
            &renderer,
            &visible,
            NativePaintTarget::new(true, None),
        )
        .unwrap();
        let mut scene = Scene::new(Svg::new());
        scene.retain_native_paint();
        scene.text_source(|scene| {
            dispatcher.paint_line(scene, &styled, 0, &layout.lines[0], theme, &renderer)
        });
        let registry = scene.native_text();
        let block = registry.iter().next().unwrap().1;
        assert_eq!(block.source.as_ref(), content.text);
        let glyphs = &block.runs[0].glyphs;
        assert_eq!(glyphs.len(), plan.runs[0].glyphs.len());
        for (actual, cached) in glyphs.iter().zip(&plan.runs[0].glyphs) {
            assert_eq!(actual.glyph_id, cached.glyph_id);
            assert_eq!(actual.origin, cached.origin.map(f64::from));
            assert_eq!(actual.source, cached.source);
        }
        if size == 17.0 {
            assert_eq!(glyphs.len(), 4);
            for (glyph, (id, x)) in glyphs.iter().zip([
                (38, 0.16500091552734375),
                (438, 10.607383728027344),
                (440, 10.607383728027344),
                (39, 11.255001068115234),
            ]) {
                assert_eq!(glyph.glyph_id, id);
                assert_eq!(glyph.origin, [x, 17.]);
            }
        }
        assert!(renderer.diagnostics().is_empty());
    }
}
