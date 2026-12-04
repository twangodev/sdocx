use super::super::super::{TextContext, TextDiagnosticKind, TextSettings};
use super::super::tests::{image, text};
use super::*;
use crate::fonts::FontBook;
use crate::{ObjectSpanLayoutOption, ParagraphAlignment};
const AV_WIDTHS: [u32; 2] = [1_093_001_871, 1_093_476_024];

fn supplied_entries(entries: &[(f32, usize)]) -> Vec<NativeWrapEntry> {
    entries
        .iter()
        .map(|&(advance, end)| NativeWrapEntry {
            advance,
            kind: NativeWrapKind::Ordinary,
            break_end_utf16: Some(end),
            metrics: NativeWrapMetrics {
                font_size: 17.125,
                height: 17.125,
            },
        })
        .collect()
}

#[test]
fn rtl_glyph_positions_follow_visual_order_and_keep_logical_owners() {
    let mut content = text("אבג");
    content.font_size = Some(17.125);
    let settings = TextSettings::resolved();
    let styled = StyledText::new(&content, TextContext::Flow, settings);
    let fonts = FontBook::default();
    let renderer = TextRenderer::new(settings, &fonts);
    let mut wrapper = ParagraphWrapper::new(
        &styled,
        0..3,
        30.0,
        RenderTheme::for_canvas(false),
        None,
        &renderer,
        ObjectMeasurementContext::Frame,
    )
    .unwrap();
    wrapper.native_slots = Some(NativeParagraphSlots {
        entries: NativeWrapEntries::new(supplied_entries(&[(10.0, 3), (12.0, 3), (8.0, 3)]), None)
            .unwrap(),
        origin_utf16: 0,
    });
    let line = wrapper
        .candidate(30.0, |_| panic!("unexpected inline object"))
        .unwrap()
        .unwrap();
    assert_eq!(line.source, 0..3);
    assert_eq!(line.advance, 30.0);
    assert_eq!(line.placements.len(), 3);
    for (index, placement) in line.placements.iter().enumerate() {
        let owner = placement.cluster.source.start;
        assert_eq!(
            line.text_position(index, true).unwrap().x,
            [20.0, 8.0, 0.0][owner]
        );
    }
}

#[test]
fn native_grouped_alignment_uses_block_width_instead_of_cursor_extent() {
    let content = text("ABC");
    let settings = TextSettings::resolved();
    let styled = StyledText::new(&content, TextContext::Flow, settings);
    let fonts = FontBook::default();
    let renderer = TextRenderer::new(settings, &fonts);
    let mut wrapper = ParagraphWrapper::new(
        &styled,
        0..3,
        16_777_220.0,
        RenderTheme::for_canvas(false),
        None,
        &renderer,
        ObjectMeasurementContext::Frame,
    )
    .unwrap();
    wrapper.native_slots = Some(NativeParagraphSlots {
        entries: NativeWrapEntries::new(
            supplied_entries(&[(16_777_216.0, 1), (1.0, 3), (1.0, 3)]),
            None,
        )
        .unwrap(),
        origin_utf16: 0,
    });
    let line = wrapper.candidate(16_777_220.0, |_| {}).unwrap().unwrap();
    let alignment_width = line.advance_for_paint(true).unwrap();
    assert_eq!(alignment_width, 16_777_218.0);
    for (alignment, expected) in [
        (ParagraphAlignment::Right, 2.0),
        (ParagraphAlignment::Center, 1.0),
    ] {
        assert_eq!(
            super::super::super::line_alignment_offset(
                alignment_width,
                16_777_220.0,
                Some(alignment)
            ),
            expected
        );
    }
    let LineGeometry::Positioned { advance, .. } = line.geometry else {
        panic!("missing positions")
    };
    assert_eq!(advance, 16_777_216.0);
}

#[test]
fn native_alignment_translates_the_block_then_seeds_the_entry_cursor() {
    let entry = NativeWrapEntry {
        advance: 30.17,
        kind: NativeWrapKind::Ordinary,
        break_end_utf16: Some(2),
        metrics: NativeWrapMetrics::default(),
    };
    let entries = vec![entry; 2];
    let block = select_native_block(
        &entries,
        0..2,
        NativeWrapWidths {
            available: 100.0,
            full: 100.0,
        },
    )
    .unwrap()
    .unwrap();
    let slots = NativeLineSlots {
        entries,
        visual_to_logical: vec![0, 1],
        cluster_slots: vec![0..1, 1..2],
        cluster_ranks: vec![0, 1],
        block,
    };
    let aligned = slots
        .aligned_positions(0.0, 100.0, Some(ParagraphAlignment::Center))
        .unwrap();
    let positions = aligned.positions;
    assert_eq!(positions[0].x, f64::from(f32::from_bits(1_100_915_672)));
    assert_eq!(positions[1].x, 50.0);
    let (relative, _) = slots.positions(0.0).unwrap();
    assert_ne!(positions[1].x, positions[0].x + relative[1].x);
}

#[test]
fn captured_native_slot_widths_keep_mark_zeros_after_supplementary_prefix() {
    let settings = TextSettings::resolved();
    let fonts = FontBook::default();
    for (source, size, captured) in [
        ("AV", 17.0, &AV_WIDTHS[..]),
        ("To", 17.125, &[1_091_978_813, 1_092_375_020]),
        ("AV", 23.0, &[1_096_838_636, 1_097_474_540]),
        ("x̧́y", 17.125, &[1_091_032_842, 0, 0, 1_090_634_383][..]),
    ] {
        for prefix in ["", "😀\n"] {
            let mut content = text(&format!("{prefix}{source}"));
            content.font_size = Some(size);
            let styled = StyledText::new(&content, TextContext::Flow, settings);
            let renderer = TextRenderer::new(settings, &fonts);
            let start = prefix.chars().count();
            let mut wrapper = ParagraphWrapper::new(
                &styled,
                start..styled.index.len(),
                f64::INFINITY,
                RenderTheme::for_canvas(false),
                None,
                &renderer,
                ObjectMeasurementContext::Frame,
            )
            .unwrap();
            let slots = wrapper
                .native_slots
                .as_ref()
                .expect("pinned default face uses native slots");
            assert_eq!(slots.origin_utf16, prefix.encode_utf16().count() as u32);
            assert_eq!(slots.entries.len(), captured.len());
            for (entry, expected) in slots.entries.iter().zip(captured) {
                assert_eq!(entry.advance.to_bits(), *expected, "{source} slot");
            }
            let origin_utf16 = slots.origin_utf16;
            let line = wrapper.candidate(f64::INFINITY, |_| {}).unwrap().unwrap();
            assert!(line.native_slots.is_some());
            assert_eq!(line.source, start..styled.index.len());
            let mut cursor = 0.0_f32;
            let mut expected_positions = Vec::new();
            for slot in captured {
                expected_positions.push(cursor);
                cursor += f32::from_bits(*slot);
            }
            for (index, placement) in line.placements.iter().enumerate() {
                let owner = styled
                    .index
                    .char_to_utf16(placement.cluster.source.start)
                    .unwrap()
                    - origin_utf16;
                assert_eq!(
                    line.text_position(index, true).unwrap().x,
                    f64::from(expected_positions[owner as usize]),
                    "{source} owner {owner}"
                );
            }
        }
    }
}

#[test]
fn default_native_exact_fit_uses_f32_budget_boundaries() {
    let exact = AV_WIDTHS.into_iter().map(f32::from_bits).sum::<f32>();
    let previous = f32::from_bits(exact.to_bits() - 1);
    let mut content = text("AV");
    content.font_size = Some(17.0);
    let settings = TextSettings::resolved();
    let styled = StyledText::new(&content, TextContext::Flow, settings);
    let fonts = FontBook::default();
    let renderer = TextRenderer::new(settings, &fonts);
    let mut wrapper = ParagraphWrapper::new(
        &styled,
        0..2,
        f64::from(exact),
        RenderTheme::for_canvas(false),
        None,
        &renderer,
        ObjectMeasurementContext::Frame,
    )
    .unwrap();
    assert_eq!(
        wrapper
            .candidate(f64::from(exact), |_| {})
            .unwrap()
            .unwrap()
            .source,
        0..2
    );
    assert_eq!(
        wrapper
            .candidate(f64::from(previous), |_| {})
            .unwrap()
            .unwrap()
            .source,
        0..1
    );
    let rounds_back = f64::from(exact) - (f64::from(exact) - f64::from(previous)) / 4.0;
    assert!(rounds_back < f64::from(exact));
    assert_eq!(
        wrapper
            .candidate(rounds_back, |_| {})
            .unwrap()
            .unwrap()
            .source,
        0..2
    );
}

#[test]
fn supplied_zero_surrogate_slots_preserve_source_and_diagnose_owner_cuts() {
    let content = text("A😀B");
    let settings = TextSettings::resolved();
    let styled = StyledText::new(&content, TextContext::Flow, settings);
    let fonts = FontBook::default();
    let renderer = TextRenderer::new(settings, &fonts);
    let mut wrapper = ParagraphWrapper::new(
        &styled,
        0..3,
        10.0,
        RenderTheme::for_canvas(false),
        None,
        &renderer,
        ObjectMeasurementContext::Frame,
    )
    .unwrap();
    wrapper.native_slots = Some(NativeParagraphSlots {
        entries: NativeWrapEntries::new(
            supplied_entries(&[(10.0, 4), (0.0, 4), (0.0, 4), (12.0, 4)]),
            None,
        )
        .unwrap(),
        origin_utf16: 0,
    });
    let line = wrapper.candidate(10.0, |_| {}).unwrap().unwrap();
    assert_eq!(line.source, 0..2);
    assert!(!line.unsupported_native_wrapping());
    assert_eq!(line.native_slots.as_ref().unwrap().entries.len(), 3);
    wrapper
        .native_slots
        .as_mut()
        .unwrap()
        .entries
        .update_advance(2, 2.0)
        .unwrap();
    let safe = wrapper.candidate(10.0, |_| {}).unwrap().unwrap();
    assert_eq!(safe.source, 0..1);
    assert!(safe.unsupported_native_wrapping());
    assert!(
        renderer
            .diagnostics()
            .iter()
            .any(|issue| issue.kind == TextDiagnosticKind::UnsupportedNativeWrapping)
    );
}

#[test]
fn narrowed_native_no_block_uses_diagnosed_policy_without_exhausting_source() {
    let content = text("ABC");
    let settings = TextSettings::resolved();
    let styled = StyledText::new(&content, TextContext::Flow, settings);
    let fonts = FontBook::default();
    let renderer = TextRenderer::new(settings, &fonts);
    let mut wrapper = ParagraphWrapper::new(
        &styled,
        0..3,
        30.0,
        RenderTheme::for_canvas(false),
        None,
        &renderer,
        ObjectMeasurementContext::Frame,
    )
    .unwrap();
    wrapper.native_slots = Some(NativeParagraphSlots {
        entries: NativeWrapEntries::new(supplied_entries(&[(10.0, 3), (12.0, 3), (8.0, 3)]), None)
            .unwrap(),
        origin_utf16: 0,
    });
    assert_eq!(
        wrapper
            .native_slots
            .as_ref()
            .unwrap()
            .select(&styled, 0..3, 5.0, 30.0)
            .unwrap(),
        None
    );
    let mut retained = Vec::new();
    while let Some(line) = wrapper.candidate(5.0, |_| {}).unwrap() {
        assert!(line.unsupported_native_wrapping());
        retained.push(line.source.clone());
        wrapper.commit(line.source.end);
    }
    assert_eq!(retained, [0..1, 1..2, 2..3]);
    assert!(
        renderer
            .diagnostics()
            .iter()
            .any(|issue| issue.kind == TextDiagnosticKind::UnsupportedNativeWrapping)
    );
}

#[test]
fn default_native_glyph_entries_use_native_mixed_numeric_stages() {
    let widths = AV_WIDTHS.map(f32::from_bits);
    let mut content = text("AV\u{fffc}AV");
    content.font_size = Some(17.0);
    content
        .object_spans
        .push(image(2, 20.0, ObjectSpanLayoutOption::Inline));
    let settings = TextSettings::resolved();
    let styled = StyledText::new(&content, TextContext::Flow, settings);
    let fonts = FontBook::default();
    let renderer = TextRenderer::new(settings, &fonts);
    let mut wrapper = ParagraphWrapper::new(
        &styled,
        0..5,
        1000.0,
        RenderTheme::for_canvas(false),
        None,
        &renderer,
        ObjectMeasurementContext::Frame,
    )
    .unwrap();
    assert!(wrapper.native_slots.is_none());
    let line = wrapper.candidate(1000.0, |_| {}).unwrap().unwrap();
    let prefix = widths[0] + widths[1];
    assert_eq!(line.objects[0].x, f64::from(prefix));
    assert_eq!(line.placements[2].x, f64::from(prefix + 20.0));
    let slots = NativeMixedSlots::new(&styled, 0..5, &wrapper.items, &wrapper.allowed)
        .unwrap()
        .unwrap();
    assert_eq!(line.advance, slots.block_width(&styled, 0..5).unwrap());
    assert!(
        line.placements
            .iter()
            .all(|placement| placement.cluster.run.native_entries.is_some())
    );
    assert!(line.native_slots.is_none());
    assert!(line.native_mixed.is_some());
}
