use super::*;
use crate::fonts::FontBook;
use crate::render::RenderTheme;
use crate::render::embedded::PreparedObject;
use crate::render::text::{PageExclusions, TextContext, TextSettings, VerticalExclusion};
use crate::{
    BoundingBox, Color, Document, DocumentMetadata, Page, RichTextBox, RichTextObjectSpan,
    RichTextParagraph, RichTextParagraphType, RichTextTable,
};

fn bounds([x_min, y_min, x_max, y_max]: [f32; 4]) -> BoundingBox {
    BoundingBox {
        x_min: f64::from(x_min),
        y_min: f64::from(y_min),
        x_max: f64::from(x_max),
        y_max: f64::from(y_max),
    }
}

fn source_table() -> RichTextTable {
    let [left, top, right, bottom] = [0.0, 0.0, 160.0, 8.0];
    let width = (right - left) * 0.5;
    let height = (bottom - top) * 0.5;
    let mut table = crate::render::table::tests::grid(&[height; 2], &[width; 2]);
    table.bbox = bounds([left, top, right, bottom]);
    table.style.content_bbox = Some(table.bbox);
    for (slot, cell) in table
        .rows
        .iter_mut()
        .flat_map(|row| &mut row.cells)
        .enumerate()
    {
        let x = left + width * (slot % 2) as f32;
        let y = top + height * (slot / 2) as f32;
        cell.bbox = bounds([x, y, x + width, y + height]);
        cell.content.bbox = cell.bbox;
        cell.content.text = ["AV\nTo\nlast", "To", "A\u{301}B", "last"][slot].into();
        cell.content.font_size = Some(17.0);
        cell.content.color = Some(Color {
            r: 37,
            g: 37,
            b: 37,
        });
        cell.content.gravity = Some(1);
        cell.content.margins = None;
        cell.content.paragraphs.push(RichTextParagraph {
            kind: RichTextParagraphType::Alignment,
            start_paragraph: 0,
            end_paragraph: 1,
            payload: 2_u32.to_le_bytes().to_vec(),
        });
    }
    table
}

pub(in crate::render) fn caller_capture_source() -> RichTextBox {
    RichTextBox {
        text_area_type: None,
        bbox: bounds([0.0, 0.0, 400.0, 1000.0]),
        rotation_degrees: None,
        text: "\u{fffc}".into(),
        color: None,
        highlight_color: None,
        underline: false,
        font_size: None,
        runs: Vec::new(),
        spans: Vec::new(),
        paragraphs: Vec::new(),
        object_spans: vec![RichTextObjectSpan {
            object_type: crate::ObjectType::Table,
            object_data: Vec::new(),
            content: Some(RichTextObjectContent::Table(Box::new(source_table()))),
            text_index_utf16: 0,
            layout_option: ObjectSpanLayoutOption::Block,
            layout_constraint: ObjectSpanLayoutConstraint::OverPages,
        }],
        text_sections: Vec::new(),
        margins: None,
        gravity: None,
    }
}

fn renderer(fonts: &FontBook) -> TextRenderer<'_> {
    TextRenderer::new(
        TextSettings {
            scale: 1.0,
            font_size_delta: 0.0,
            ..Default::default()
        },
        fonts,
    )
}

fn frame(source: &RichTextBox) -> TextFrame<'_> {
    TextFrame {
        bbox: source.bbox,
        gravity: Some(0),
        exclusions: &[],
    }
}

fn layout(source: &RichTextBox, renderer: &TextRenderer<'_>) -> super::super::TextLayout {
    layout_in_context(source, renderer, LayoutContext::Capture)
}

fn layout_in_context(
    source: &RichTextBox,
    renderer: &TextRenderer<'_>,
    context: LayoutContext,
) -> super::super::TextLayout {
    let styled = StyledText::new(source, TextContext::Flow, renderer.settings);
    match context {
        LayoutContext::Flow => super::super::layout_flow_text(
            &styled,
            frame(source),
            RenderTheme::for_canvas(false),
            renderer,
        ),
        LayoutContext::Capture => super::super::layout_capture_text(
            &styled,
            frame(source),
            RenderTheme::for_canvas(false),
            renderer,
        ),
        LayoutContext::Frame => panic!("parent capture requires body context"),
    }
}

pub(in crate::render) fn caller_capture_profile() -> (RichTextTable, super::super::TextLayout) {
    let source = caller_capture_source();
    let fonts = FontBook::default();
    let layout = layout_in_context(&source, &renderer(&fonts), LayoutContext::Flow);
    (source_table(), layout)
}

#[test]
fn captured_table_entry_preserves_bounds_and_subpixel_placement() {
    let fonts = FontBook::default();
    let renderer = renderer(&fonts);
    for (width, height, frame_height, constraint) in [
        (400.0, 1000.0, 1000.0, ObjectSpanLayoutConstraint::OverPages),
        (240.0, 600.0, 600.0, ObjectSpanLayoutConstraint::OverPages),
        (
            320.0,
            800.0,
            800.0,
            ObjectSpanLayoutConstraint::OverPagesOverlapPadding,
        ),
        (240.0, 600.0, 0.0, ObjectSpanLayoutConstraint::OverPages),
    ] {
        let mut source = caller_capture_source();
        source.bbox.x_max = width;
        source.bbox.y_max = height;
        source.object_spans[0].layout_constraint = constraint;
        let styled = StyledText::new(&source, TextContext::Flow, renderer.settings);
        for context in [LayoutContext::Flow, LayoutContext::Capture] {
            let mut frame = frame(&source);
            frame.bbox.y_max = frame_height;
            let layout = match context {
                LayoutContext::Flow => super::super::layout_flow_text(
                    &styled,
                    frame,
                    RenderTheme::for_canvas(false),
                    &renderer,
                ),
                LayoutContext::Capture => super::super::layout_capture_text(
                    &styled,
                    frame,
                    RenderTheme::for_canvas(false),
                    &renderer,
                ),
                LayoutContext::Frame => unreachable!(),
            };
            let entry = layout.native_object_entry.unwrap();
            assert_eq!(entry.advance, width as f32);
            assert_eq!(entry.height, 92.8);
            assert_eq!(entry.font_size, 17.0);
            assert_eq!(entry.position, [0.0, 92.801]);
            assert_eq!(entry.layout, [0.0, 0.0, 161.0, 98.751]);
            assert_eq!(entry.ink, [0.0, 0.0009994507, 161.0, 92.801]);
            assert_eq!(entry.text_bound(), entry.ink);
            let [line] = layout.lines.as_slice() else {
                panic!("expected one line")
            };
            let [object] = line.line.objects.as_slice() else {
                panic!("expected one object")
            };
            let Some(Ok(PreparedObject::Table(prepared))) = &object.prepared else {
                panic!("expected prepared table")
            };
            assert_eq!(
                [object.object.width as f32, object.object.height as f32],
                [161.0, 92.8]
            );
            assert_eq!(prepared.minimum_first_page_height().unwrap() as f32, 23.45);
        }
    }
}

#[test]
fn unchanged_prepared_geometry_cannot_certify_unsupported_parent_controls() {
    let fonts = FontBook::default();
    let source = caller_capture_source();
    let renderer = renderer(&fonts);
    let layout = layout(&source, &renderer);
    let certified = layout.native_object_entry.unwrap();
    type SourceChange = (&'static str, fn(&mut RichTextBox));
    let variants: [SourceChange; 8] = [
        ("inline", |source| {
            source.object_spans[0].layout_option = ObjectSpanLayoutOption::Inline
        }),
        ("font", |source| source.font_size = Some(18.0)),
        ("margins", |source| {
            source.margins = Some([1.0, 0.0, 0.0, 0.0])
        }),
        ("gravity", |source| source.gravity = Some(1)),
        ("foreground", |source| {
            source.color = Some(Color { r: 1, g: 2, b: 3 })
        }),
        ("highlight", |source| {
            source.highlight_color = Some(Color { r: 1, g: 2, b: 3 })
        }),
        ("underline", |source| source.underline = true),
        ("paragraph", |source| {
            source.paragraphs.push(RichTextParagraph {
                kind: RichTextParagraphType::Alignment,
                start_paragraph: 0,
                end_paragraph: 1,
                payload: 2_u32.to_le_bytes().to_vec(),
            })
        }),
    ];
    for (name, change) in variants {
        let mut changed = source.clone();
        change(&mut changed);
        assert_eq!(
            changed.object_spans[0].content,
            source.object_spans[0].content
        );
        let styled = StyledText::new(&changed, TextContext::Flow, renderer.settings);
        assert_eq!(
            native_object_entry_bounds(
                &styled,
                &frame(&source),
                &layout.lines,
                &renderer,
                LayoutContext::Capture
            ),
            None,
            "{name}"
        );
    }
    let styled = StyledText::new(&source, TextContext::Flow, renderer.settings);
    let mut moved = frame(&source);
    moved.bbox.x_min = 0.5;
    assert_eq!(
        native_object_entry_bounds(
            &styled,
            &moved,
            &layout.lines,
            &renderer,
            LayoutContext::Capture
        ),
        None
    );
    let exclusions = [VerticalExclusion::obstacle(2000.0, 2010.0)];
    let mut blocked = frame(&source);
    blocked.exclusions = &exclusions;
    assert_eq!(
        native_object_entry_bounds(
            &styled,
            &blocked,
            &layout.lines,
            &renderer,
            LayoutContext::Capture
        ),
        None
    );
    assert_eq!(layout.native_object_entry, Some(certified));
    for height in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -1.0,
        50.0,
        1000.0000001,
    ] {
        let mut unsupported = frame(&source);
        unsupported.bbox.y_max = height;
        assert_eq!(
            native_object_entry_bounds(
                &styled,
                &unsupported,
                &layout.lines,
                &renderer,
                LayoutContext::Capture,
            ),
            None,
            "height {height}",
        );
    }
}

#[test]
fn saved_negative_table_top_preserves_flow_continuation_and_withdraws_certificate() {
    let fonts = FontBook::default();
    let mut source = caller_capture_source();
    let Some(RichTextObjectContent::Table(table)) = &mut source.object_spans[0].content else {
        panic!("expected source table");
    };
    table.bbox.y_min -= 10.0;
    table.bbox.y_max -= 10.0;
    table.style.content_bbox = Some(table.bbox);
    for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
        cell.bbox.y_min -= 10.0;
        cell.bbox.y_max -= 10.0;
        cell.content.bbox = cell.bbox;
    }
    let original = source.clone();
    let renderer = renderer(&fonts);
    let layout = layout_in_context(&source, &renderer, LayoutContext::Flow);
    assert_eq!(layout.native_object_entry, None);
    let [line] = layout.lines.as_slice() else {
        panic!("expected one line")
    };
    let [object] = line.line.objects.as_slice() else {
        panic!("expected one object")
    };
    assert!(object.object.bounds.y_min < 0.0);
    assert_eq!(
        line.baseline,
        object.object.bounds.y_min + object.object.height
    );
    assert_eq!(source, original);
}

#[test]
fn valid_prepared_tables_with_uncertified_cell_sources_withdraw_parent_bounds() {
    let fonts = FontBook::default();
    for empty in [false, true] {
        let mut source = caller_capture_source();
        let Some(RichTextObjectContent::Table(table)) = &mut source.object_spans[0].content else {
            panic!("expected source table");
        };
        let cell = &mut table.rows[0].cells[0];
        if empty {
            cell.content.text.clear();
        } else {
            cell.content.font_size = Some(10.0);
        }
        let original = source.clone();
        let renderer = renderer(&fonts);
        for context in [LayoutContext::Flow, LayoutContext::Capture] {
            let layout = layout_in_context(&source, &renderer, context);
            assert_eq!(layout.native_object_entry, None, "empty cell {empty}");
            let [line] = layout.lines.as_slice() else {
                panic!("expected one parent line");
            };
            let [object] = line.line.objects.as_slice() else {
                panic!("expected one table object");
            };
            let Some(Ok(PreparedObject::Table(prepared))) = &object.prepared else {
                panic!("uncertified cell must retain valid table preparation");
            };
            assert!(prepared.measured_bbox.x_max > prepared.measured_bbox.x_min);
            assert!(prepared.measured_bbox.y_max > prepared.measured_bbox.y_min);
            let child = &prepared.rows[0].cells[0].layout;
            if empty {
                assert!(
                    child.lines.is_empty()
                        || child.lines.iter().any(|line| line.line.source.is_empty())
                );
            } else {
                assert!(!child.lines.is_empty());
                assert!(child.lines.iter().all(|line| line.line.font_size == 10.0));
                assert!(
                    child
                        .lines
                        .iter()
                        .any(|line| !line.line.placements.is_empty())
                );
                for placement in child.lines.iter().flat_map(|line| &line.line.placements) {
                    let entries = placement.cluster.run.native_entries.as_ref().unwrap();
                    let owner = entries.geometry().source_range_utf16().start;
                    assert!(entries.entry_facts_at_utf16(owner).is_none());
                }
            }
            assert_eq!(source, original);
        }
    }
}

#[test]
fn tiny_negative_saved_table_top_withdraws_capture_bounds() {
    let fonts = FontBook::default();
    let mut source = caller_capture_source();
    let Some(RichTextObjectContent::Table(table)) = &mut source.object_spans[0].content else {
        panic!("expected source table");
    };
    table.bbox.y_min = -f64::from(f32::EPSILON);
    let original = source.clone();
    let renderer = renderer(&fonts);
    let layout = layout(&source, &renderer);
    assert_eq!(layout.native_object_entry, None);
    let [line] = layout.lines.as_slice() else {
        panic!("expected one parent line");
    };
    let [object] = line.line.objects.as_slice() else {
        panic!("expected one table object");
    };
    assert!(matches!(
        object.prepared,
        Some(Ok(PreparedObject::Table(_)))
    ));
    assert_eq!(source, original);
}

#[test]
fn page_bands_and_nonzero_translation_withdraw_parent_entry_certificate() {
    let fonts = FontBook::default();
    let source = caller_capture_source();
    let renderer = renderer(&fonts);
    let mut layout = layout(&source, &renderer);
    let certified = layout.native_object_entry.unwrap();
    let page = Page {
        uuid: "parent-bands-control".into(),
        width: 400,
        height: 1000,
        content_bbox: BoundingBox::default(),
        background_color: None,
        template: None,
        background: Default::default(),
        objects: Vec::new(),
    };
    let document = Document {
        pages: vec![page],
        metadata: DocumentMetadata {
            page_mode: Some(0),
            default_page_dimensions: Some((400, 1000)),
            ..Default::default()
        },
    };
    let pages = PageExclusions::for_document(&document, renderer.settings).unwrap();
    let paginated = renderer.clone().with_page_exclusions(Some(pages));
    assert!(
        !paginated
            .table_split_rects(ObjectSpanLayoutConstraint::OverPages, 0.0)
            .is_empty()
    );
    let styled = StyledText::new(&source, TextContext::Flow, renderer.settings);
    assert_eq!(
        native_object_entry_bounds(
            &styled,
            &frame(&source),
            &layout.lines,
            &paginated,
            LayoutContext::Capture
        ),
        None
    );
    layout.translate(0.0, 0.0);
    assert_eq!(layout.native_object_entry, Some(certified));
    layout.translate(0.25, -0.5);
    assert_eq!(layout.native_object_entry, None);
    assert_eq!(
        layout.lines[0].baseline,
        f64::from(certified.position[1]) - 0.5
    );
}
