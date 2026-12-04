use super::*;

#[test]
fn repeating_a_cell_rect_preserves_divergent_content_bounds() {
    let saved = [2.25, 3.5, 82.25, 43.5];
    let content = [-10.0, -20.0, 10.0, 5.0];
    let model = NativeCellModelState::new(saved, content).unwrap();
    let updated = model.with_saved_rect(saved).unwrap();
    assert_eq!(updated.saved_rect(), saved);
    assert_eq!(updated.content_rect(), content);
}

#[test]
fn feedback_rejects_nonfinite_and_staged_overflow_without_changing_source() {
    let original = NativeCellModelState::new([0.0, 0.0, 10.0, 10.0], [1.0, 2.0, 3.0, 4.0]).unwrap();
    assert!(NativeCellModelState::new([f32::NAN; 4], [0.0; 4]).is_err());
    assert!(
        original
            .apply_feedback([f32::INFINITY, 0.0], [0.0; 4])
            .is_err()
    );
    assert!(original.apply_feedback([0.0; 2], [f32::NAN; 4]).is_err());
    assert!(
        original
            .apply_feedback([f32::MAX; 2], [f32::MAX; 4])
            .is_err()
    );
    assert_eq!(original.saved_rect(), [0.0, 0.0, 10.0, 10.0]);
    assert_eq!(original.content_rect(), [1.0, 2.0, 3.0, 4.0]);
}

#[test]
fn table_rect_placement_reanchors_content_and_reports_native_dimension_rescaling() {
    let source =
        NativeTableModelState::new([0.0, 0.0, 20.0, 20.0], [2.0, 3.0, 12.0, 13.0]).unwrap();
    let update = source
        .set_rect(
            [100.0, 200.0, 140.0, 240.0],
            NativeTableContentFit::default(),
        )
        .unwrap();
    assert_eq!(update.model.raw_rect(), [100.0, 200.0, 110.0, 210.0]);
    assert_eq!(update.model.content_rect(), [100.0, 200.0, 110.0, 210.0]);
    assert_eq!(
        update.resize,
        Some(NativeTableContentResize {
            column_scale: 1.0,
            row_scale: 1.0,
        })
    );
    let small = NativeTableModelState::new([0.0, 0.0, 0.1, 0.1], [0.0, 0.0, 0.1, 0.1]).unwrap();
    let update = small
        .set_rect(
            [65536.0, 65536.0, 65537.0, 65537.0],
            NativeTableContentFit::default(),
        )
        .unwrap();
    assert_eq!(
        update.model.content_rect().map(f32::to_bits),
        [0x4780_0000, 0x4780_0000, 0x4780_000d, 0x4780_000d]
    );
    assert_eq!(update.model.raw_rect(), update.model.content_rect());
    assert_eq!(update.resize.unwrap().column_scale, 1.015625);
    assert_eq!(update.resize.unwrap().row_scale, 1.015625);
    let resize = update.resize.unwrap();
    assert!(!resize.preserves_column(0.05));
    assert!(!resize.preserves_row(0.05, f32::MAX));
    assert!(resize.preserves_column(0.0));
    assert!(resize.preserves_row(0.05, 0.05));
    assert!(!resize.preserves_row(f32::MAX, f32::MAX));
    assert_eq!(source.content_rect(), [2.0, 3.0, 12.0, 13.0]);
    assert_eq!(small.content_rect(), [0.0, 0.0, 0.1, 0.1]);
}

#[test]
#[cfg(feature = "serde")]
fn changed_stored_row_height_withdraws_cached_cell_clip_provenance() {
    use crate::RichTextObjectContent;
    use crate::fonts::FontBook;
    use crate::render::embedded::PreparedObject;
    use crate::render::table::{
        NativeTableDocumentSource, prepare_table_clone_drawing, table_drawn_bounds,
    };
    use crate::render::text::{StyledText, TextContext, TextFrame, TextRenderer, layout_flow_text};

    let mut source = crate::render::text::native_object_capture_source();
    let Some(RichTextObjectContent::Table(table)) = &mut source.object_spans[0].content else {
        panic!("expected source table")
    };
    table.bbox.y_max = f64::from(0.1_f32);
    table.style.content_bbox = Some(table.bbox);
    for (index, row) in table.rows.iter_mut().enumerate() {
        row.height = 0.05;
        for cell in &mut row.cells {
            cell.bbox.y_min = f64::from(0.05_f32 * index as f32);
            cell.bbox.y_max = f64::from(0.05_f32 * (index + 1) as f32);
            cell.content.bbox = cell.bbox;
        }
    }
    let original = source.clone();
    let fonts = FontBook::default();
    let renderer = TextRenderer::new(Default::default(), &fonts);
    let theme = crate::render::RenderTheme::for_canvas(false);
    let layout = layout_flow_text(
        &StyledText::new(&source, TextContext::Flow, renderer.settings),
        TextFrame {
            bbox: source.bbox,
            gravity: Some(0),
            exclusions: &[],
        },
        theme,
        &renderer,
    );
    let entry = layout.native_object_entry.unwrap();
    let Some(RichTextObjectContent::Table(table)) = &source.object_spans[0].content else {
        unreachable!()
    };
    let placement = NativeDocumentTablePlacement::from_entry(
        entry,
        [0.0; 2],
        table.bbox,
        table_drawn_bounds(table),
    )
    .unwrap();
    let update = NativeTableModelState::new(
        table.bbox.f32_edges(),
        table.style.content_bbox.unwrap().f32_edges(),
    )
    .unwrap()
    .set_rect(
        placement.parent_rect().f32_edges(),
        NativeTableContentFit::default(),
    )
    .unwrap();
    assert!(table.rows.iter().any(|row| {
        !update
            .resize
            .unwrap()
            .preserves_row(row.height, row.max_height.unwrap_or(f32::MAX))
    }));
    let Some(Ok(PreparedObject::Table(prepared))) = &layout.lines[0].line.objects[0].prepared
    else {
        panic!("expected actual prepared table")
    };
    let drawing = prepare_table_clone_drawing(
        table,
        source.object_spans[0].layout_constraint,
        BoundingBox::from_f32_edges(entry.text_bound()),
        theme,
        &renderer,
        Some(NativeTableDocumentSource::from_entry(entry, prepared)),
    )
    .unwrap()
    .unwrap();
    assert!(
        drawing
            .rows
            .iter()
            .flat_map(|row| &row.cells)
            .all(|cell| cell.native_text_placement().unwrap().transport().is_none())
    );
    let mut scene = crate::render::Scene::new(crate::render::Svg::new());
    #[cfg(feature = "pdf")]
    scene.retain_native_paint();
    crate::render::table::render_table(
        &mut scene,
        table,
        0,
        Some((&drawing).into()),
        0.0,
        &[],
        theme,
        &renderer,
        None,
    );
    #[cfg(feature = "pdf")]
    assert_eq!(scene.native_text().iter().count(), 6);
    let svg = scene.finish();
    let xml = roxmltree::Document::parse(&svg).unwrap();
    let groups = xml
        .descendants()
        .filter(|node| node.has_tag_name("text"))
        .collect::<Vec<_>>();
    assert_eq!(groups.len(), 6);
    for group in &groups {
        assert_eq!(
            group
                .ancestors()
                .filter_map(|node| node.attribute("clip-path"))
                .count(),
            1
        );
    }
    assert_eq!(
        groups
            .iter()
            .flat_map(|group| group.descendants())
            .filter(|node| node.is_text())
            .filter_map(|node| node.text())
            .collect::<String>(),
        "AVTolastToA\u{301}Blast"
    );
    assert_eq!(
        renderer.object_diagnostics(),
        [crate::render::ObjectDiagnostic {
            anchor_utf16: 0,
            kind: crate::render::ObjectDiagnosticKind::UnsupportedCellClipping,
        }]
    );
    assert!(!svg.contains("<image"));
    assert_eq!(source, original);
}

#[test]
fn table_rect_and_content_setters_apply_separate_inclusive_epsilon_gates() {
    let empty = NativeTableModelState::new([0.0; 4], [0.0; 4]).unwrap();
    let at_epsilon = empty
        .set_rect([0.01, 0.0, 0.01, 0.0], NativeTableContentFit::default())
        .unwrap();
    assert_eq!(at_epsilon.model, empty);
    assert!(at_epsilon.resize.is_none());
    let above = f32::from_bits(0.01_f32.to_bits() + 1);
    let outside = empty
        .set_rect([above, 0.0, above, 0.0], NativeTableContentFit::default())
        .unwrap();
    assert_eq!(outside.model.content_rect(), [above, 0.0, above, 0.0]);
    assert_eq!(
        outside.resize,
        Some(NativeTableContentResize {
            column_scale: 0.0,
            row_scale: 0.0,
        })
    );
    let original =
        NativeTableModelState::new([0.0, 0.0, 10.0, 10.0], [0.0, 0.0, 10.0, 10.0]).unwrap();
    let content_noop = original
        .set_rect([0.005, 0.0, 20.0, 10.0], NativeTableContentFit::default())
        .unwrap();
    assert_eq!(content_noop.model.raw_rect(), [0.005, 0.0, 10.005, 10.0]);
    assert_eq!(content_noop.model.content_rect(), original.content_rect());
    assert!(content_noop.resize.is_none());
    for requested in [[f32::NAN; 4], [2.0, 0.0, 1.0, 1.0]] {
        assert!(
            original
                .set_rect(requested, NativeTableContentFit::default())
                .is_err()
        );
    }
    let overflow =
        NativeTableModelState::new([0.0, 0.0, 1.0, 1.0], [-f32::MAX, 0.0, f32::MAX, 1.0]).unwrap();
    assert!(
        overflow
            .set_rect([1.0, 0.0, 2.0, 1.0], NativeTableContentFit::default())
            .is_err()
    );
    assert_eq!(original.raw_rect(), [0.0, 0.0, 10.0, 10.0]);
}

#[test]
#[cfg(feature = "serde")]
fn near_equal_document_bounds_withdraw_cell_feedback_provenance() {
    use crate::fonts::FontBook;
    use crate::render::embedded::PreparedObject;
    use crate::render::table::{
        NativeTableDocumentSource, prepare_table_clone_drawing, table_drawn_bounds,
    };
    use crate::render::text::{StyledText, TextContext, TextFrame, TextRenderer, layout_flow_text};
    use crate::{RichTextObjectContent, TableBorder, TableEdgeStyle};

    let mut source = crate::render::text::native_object_capture_source();
    let edge = TableEdgeStyle {
        color: 0xff000000,
        width: 0.0,
        start_radius: 0.0,
        end_radius: 0.0,
    };
    let border = TableBorder {
        left: edge,
        top: edge,
        right: edge,
        bottom: edge,
        metadata: Default::default(),
    };
    let Some(RichTextObjectContent::Table(table)) = &mut source.object_spans[0].content else {
        panic!("expected source table")
    };
    table.style.border = Some(border.clone());
    table.style.default_cell_border = Some(border);
    let fonts = FontBook::default();
    let renderer = TextRenderer::new(Default::default(), &fonts);
    let theme = crate::render::RenderTheme::for_canvas(false);
    let layout_source = |source: &crate::RichTextBox| {
        layout_flow_text(
            &StyledText::new(source, TextContext::Flow, renderer.settings),
            TextFrame {
                bbox: source.bbox,
                gravity: Some(0),
                exclusions: &[],
            },
            theme,
            &renderer,
        )
    };
    let measured = layout_source(&source).native_object_entry.unwrap().height;
    let Some(RichTextObjectContent::Table(table)) = &mut source.object_spans[0].content else {
        unreachable!()
    };
    table.bbox.y_max = f64::from(measured);
    table.style.content_bbox = Some(table.bbox);
    let original = source.clone();
    let layout = layout_source(&source);
    let entry = layout.native_object_entry.unwrap();
    let Some(RichTextObjectContent::Table(table)) = &source.object_spans[0].content else {
        unreachable!()
    };
    let parent = NativeDocumentTablePlacement::from_entry(
        entry,
        [0.0; 2],
        table.bbox,
        table_drawn_bounds(table),
    )
    .unwrap();
    let differences = std::array::from_fn::<_, 4, _>(|axis| {
        (parent.parent_rect().f32_edges()[axis] - table.bbox.f32_edges()[axis]).abs()
    });
    assert!(
        differences
            .into_iter()
            .all(|difference| difference <= 0.001_f32)
    );
    assert!(differences.into_iter().any(|difference| difference > 0.0));
    let Some(Ok(PreparedObject::Table(prepared))) = &layout.lines[0].line.objects[0].prepared
    else {
        panic!("expected actual prepared table")
    };
    let drawing = prepare_table_clone_drawing(
        table,
        source.object_spans[0].layout_constraint,
        BoundingBox::from_f32_edges(entry.text_bound()),
        theme,
        &renderer,
        Some(NativeTableDocumentSource::from_entry(entry, prepared)),
    )
    .unwrap()
    .unwrap();
    assert!(
        drawing
            .rows
            .iter()
            .flat_map(|row| &row.cells)
            .all(|cell| cell.native_text_placement().unwrap().transport().is_none())
    );
    assert_eq!(source, original);
}
