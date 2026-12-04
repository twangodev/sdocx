use super::super::paint_selection::{MAX_SELECTED_SCALARS, MAX_SOURCE_BYTES, MAX_SOURCE_UTF16};
use super::*;

#[test]
fn native_word_boundaries_distinguish_spacing_controls_and_cjk_units() {
    for (unit, previous, next) in [
        (0x0009, 0, 3),
        (0x0020, 2, 1),
        (0x00a0, 0, 3),
        (0x200a, 2, 1),
        (0x200b, 0, 3),
        (0x200e, 2, 1),
        (0x202e, 2, 1),
        (0x202f, 0, 3),
        (0x2069, 2, 1),
        (0x3000, 2, 1),
        (0x33ff, 0, 3),
        (0x3400, 1, 1),
        (0x9fff, 1, 1),
        (0xa000, 0, 3),
    ] {
        let units = [65, unit, 66];
        assert_eq!(previous_boundary(&units, 3), previous, "U+{unit:04X}");
        assert_eq!(next_boundary(&units, 0), next, "U+{unit:04X}");
    }
}

#[test]
fn native_windows_keep_paragraph_and_window_relative_utf16_offsets() {
    let paragraph = "A😀B 𝄞C";
    let windows = PaintContextWindows::new(paragraph, 1..7).unwrap();
    let expected = [
        ("A😀B", 0..4, 1..4, 1..4, 1..6, 1..3),
        (" ", 4..5, 4..5, 0..1, 6..7, 3..4),
        ("𝄞C", 5..8, 5..7, 0..2, 7..11, 4..5),
    ];
    assert_eq!(
        windows
            .windows()
            .iter()
            .map(PaintContextWindow::context_scalar_range)
            .collect::<Vec<_>>(),
        [0..3, 3..4, 4..6]
    );
    for (window, (source, context, selected, local, bytes, scalars)) in
        windows.windows().iter().zip(expected)
    {
        assert_eq!(window.source(), source);
        assert_eq!(window.context_range_utf16(), context);
        assert_eq!(window.selected_range_utf16(), selected);
        assert_eq!(window.selected_range_in_window_utf16(), local);
        assert_eq!(window.selected_byte_range(), bytes);
        assert_eq!(window.selected_scalar_range(), scalars);
    }
}

#[test]
fn ranges_are_checked_before_retaining_source() {
    for (start, end) in [(2, 1), (0, 5), (2, 3), (1, 2)] {
        assert_eq!(
            PaintContextWindows::new("A😀B", start..end),
            Err(PaintContextError::InvalidRange)
        );
    }
    let empty = PaintContextWindows::new("A😀B", 3..3).unwrap();
    assert_eq!(empty.source(), "A😀B");
    assert!(empty.windows().is_empty());
    assert!(
        PaintContextWindows::new("", 0..0)
            .unwrap()
            .windows()
            .is_empty()
    );
}

#[test]
fn source_selection_and_window_budgets_are_bounded() {
    assert_eq!(
        PaintContextWindows::new(&"A".repeat(MAX_SOURCE_BYTES + 1), 0..1),
        Err(PaintContextError::InputBudget)
    );
    assert_eq!(
        PaintContextWindows::new(&"😀".repeat(MAX_SOURCE_UTF16 / 2 + 1), 0..2),
        Err(PaintContextError::InputBudget)
    );
    assert_eq!(
        PaintContextWindows::new(
            &"A".repeat(MAX_SELECTED_SCALARS + 1),
            0..(MAX_SELECTED_SCALARS + 1) as u32
        ),
        Err(PaintContextError::InputBudget)
    );
    assert_eq!(
        PaintContextWindows::new(&" ".repeat(MAX_WINDOWS + 1), 0..(MAX_WINDOWS + 1) as u32),
        Err(PaintContextError::InputBudget)
    );
    assert_eq!(
        PaintContextWindows::new(&" ".repeat(MAX_WINDOWS), 0..MAX_WINDOWS as u32)
            .unwrap()
            .windows()
            .len(),
        MAX_WINDOWS
    );
}
