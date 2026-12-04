use super::*;

#[test]
fn native_breaks_handle_rounded_budgets_whitespace_and_nonpositive_advances() {
    use NativeWrapKind::{Ordinary, Space, Tab};
    let word = [(10.0, Ordinary, 3), (12.0, Ordinary, 3), (8.0, Ordinary, 3)];
    let pending = [
        (10.0, Ordinary, 4),
        (2.0, Ordinary, 4),
        (9.0, Ordinary, 4),
        (9.0, Ordinary, 4),
    ];
    let mut gap = pending;
    gap[1].1 = Space;
    let mut tab = pending;
    tab[1].1 = Tab;
    let zero_tail = [
        (10.0, Ordinary, 4),
        (0.0, Ordinary, 4),
        (0.0, Ordinary, 4),
        (12.0, Ordinary, 4),
    ];
    let negative = [(10.0, Ordinary, 3), (-3.0, Ordinary, 3), (8.0, Ordinary, 3)];
    for (input, budget, end, width) in [
        (&word[..], 30.0_f32.next_down(), 1, 22.0),
        (&word, 30.0, 2, 30.0),
        (&word, 30.0_f32.next_up(), 2, 30.0),
        (&pending, 23.0, 2, 21.0),
        (&gap, 23.0, 1, 12.0),
        (&tab, 23.0, 1, 12.0),
        (&zero_tail, 10.0, 2, 10.0),
        (&zero_tail, 5.0, 0, 10.0),
        (&negative, 15.0, 2, 15.0),
    ] {
        let entries: Vec<_> = input
            .iter()
            .map(|&(advance, kind, end)| NativeWrapEntry {
                advance,
                kind,
                break_end_utf16: Some(end),
                metrics: NativeWrapMetrics::default(),
            })
            .collect();
        let block = select_native_block(
            &entries,
            0..entries.len(),
            NativeWrapWidths {
                available: budget,
                full: budget,
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            (block.range_utf16_inclusive, block.width),
            (0..=end, width),
            "{input:?} at {budget}"
        );
    }
}

#[test]
fn overflowing_word_restores_last_committed_break() {
    let entries = [(10.0, 2), (2.0, 2), (9.0, 4), (9.0, 4)].map(|(advance, end)| NativeWrapEntry {
        advance,
        kind: NativeWrapKind::Ordinary,
        break_end_utf16: Some(end),
        metrics: NativeWrapMetrics {
            font_size: 17.125,
            height: 17.125,
        },
    });
    let mut candidates = Vec::new();
    let mut commits = Vec::new();
    let block = select_with_operations(
        &entries,
        0..4,
        NativeWrapWidths {
            available: 23.0,
            full: 23.0,
        },
        |op| match op {
            NativeWrapOperation::Candidate {
                entry_utf16,
                candidate,
                ..
            } => candidates.push((entry_utf16, candidate)),
            NativeWrapOperation::Commit {
                entry_utf16,
                reason,
                committed_after,
                ..
            } => commits.push((entry_utf16, reason, committed_after)),
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(candidates, [(0, 10.0), (1, 12.0), (2, 21.0), (3, 30.0)]);
    assert_eq!(commits, [(1, NativeCommitReason::BreakEnd, 12.0)]);
    assert_eq!(block.range_utf16_inclusive, 0..=1);
    assert_eq!(block.width, 12.0);
}

#[test]
fn justified_space_and_tab_have_distinct_native_cursor_advances() {
    use NativeWrapKind::{Ordinary, Space, Tab};
    let entries =
        [(10.0, Ordinary), (2.0, Space), (3.0, Tab), (4.0, Ordinary)].map(|(advance, kind)| {
            NativeWrapEntry {
                advance,
                kind,
                break_end_utf16: Some(4),
                metrics: NativeWrapMetrics::default(),
            }
        });
    let block = select_native_block(
        &entries,
        0..4,
        NativeWrapWidths {
            available: 40.0,
            full: 40.0,
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(block.range_utf16_inclusive, 0..=3);
    let share = block.justification_share(40.0).unwrap();
    let mut cursor = NativeEntryCursor::new(0.0).unwrap();
    let left_edges = entries.map(|entry| {
        cursor
            .advance_justified(entry.advance, entry.kind, share)
            .unwrap()
            .left
    });
    assert_eq!(left_edges, [0.0, 10.0, 16.2, 36.0]);
    assert_eq!(cursor.x, 40.0);
}

#[test]
fn native_wrap_rejects_invalid_source_and_numeric_domains_without_mutating_cursor() {
    let entry = NativeWrapEntry {
        advance: 1.0,
        kind: NativeWrapKind::Ordinary,
        break_end_utf16: None,
        metrics: NativeWrapMetrics {
            font_size: 1.0,
            height: 1.0,
        },
    };
    let widths = NativeWrapWidths {
        available: 10.0,
        full: 10.0,
    };
    assert_eq!(
        select_native_block(&[entry], 0..0, widths),
        Err(NativeWrapError::InvalidRange)
    );
    assert_eq!(
        select_native_block(&[entry], 0..2, widths),
        Err(NativeWrapError::InvalidRange)
    );
    assert_eq!(
        select_native_block(
            &[NativeWrapEntry {
                advance: f32::NAN,
                ..entry
            }],
            0..1,
            widths
        ),
        Err(NativeWrapError::InvalidAdvance)
    );
    assert_eq!(
        select_native_block(
            &[NativeWrapEntry {
                break_end_utf16: Some(0),
                ..entry
            }],
            0..1,
            widths
        ),
        Err(NativeWrapError::InvalidBreakEnd)
    );
    assert_eq!(
        select_native_block(
            &[entry],
            0..1,
            NativeWrapWidths {
                available: f32::INFINITY,
                ..widths
            }
        ),
        Err(NativeWrapError::InvalidGeometry)
    );
    let mut cursor = NativeEntryCursor::new(f32::MAX).unwrap();
    assert_eq!(
        cursor.advance(f32::MAX),
        Err(NativeWrapError::NumericOverflow)
    );
    assert_eq!(cursor.x.to_bits(), f32::MAX.to_bits());
}
