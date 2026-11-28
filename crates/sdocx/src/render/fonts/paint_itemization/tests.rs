use super::super::paint_selection::{MAX_SELECTED_SCALARS, MAX_SOURCE_BYTES, MAX_SOURCE_UTF16};
use super::*;

#[test]
fn neutral_scripts_adopt_inside_the_requested_range_without_extension_intersection() {
    let chunks = |source: &str| {
        PaintItemization::new(source, 0..source.encode_utf16().count() as u32)
            .unwrap()
            .chunks()
            .iter()
            .map(|chunk| (chunk.source_range_utf16(), chunk.script()))
            .collect::<Vec<_>>()
    };
    assert_eq!(chunks("Α\u{363}A"), [(0..2, *b"Grek"), (2..3, *b"Latn")]);
    assert_eq!(
        chunks("Α\u{483}A"),
        [(0..1, *b"Grek"), (1..2, *b"Cyrl"), (2..3, *b"Latn")]
    );
    assert_eq!(
        chunks("A(Α)А"),
        [(0..2, *b"Latn"), (2..4, *b"Grek"), (4..5, *b"Cyrl")]
    );
    assert_eq!(chunks("(12)ΑA"), [(0..5, *b"Grek"), (5..6, *b"Latn")]);
    assert_eq!(chunks("\u{301}\u{327}"), [(0..2, COMMON)]);
    let partial = PaintItemization::new("A\u{301}\u{327}Α", 1..3).unwrap();
    assert_eq!(partial.chunks()[0].script(), COMMON);
    assert_eq!(partial.chunks()[0].pre_context(), "A");
    assert_eq!(partial.chunks()[0].post_context(), "Α");
}

#[test]
fn supplementary_scalars_keep_absolute_coordinates_and_capped_context() {
    let source = "123456😀AΑ🙂987654";
    let itemization = PaintItemization::new(source, 6..12).unwrap();
    let first = &itemization.chunks()[0];
    assert_eq!(first.source_range_utf16(), 6..9);
    assert_eq!(first.scalar_range(), 6..8);
    assert_eq!(first.byte_range(), 6..11);
    assert_eq!(first.pre_context(), "23456");
    assert_eq!(first.post_context(), "Α🙂987");
    let last = &itemization.chunks()[1];
    assert_eq!(last.source_range_utf16(), 9..12);
    assert_eq!(last.scalar_range(), 8..10);
    assert_eq!(last.byte_range(), 11..17);
    assert_eq!(last.pre_context(), "456😀A");
    assert_eq!(last.post_context(), "98765");
}

#[test]
fn invalid_ranges_and_budgets_fail_before_owned_source_or_index_allocation() {
    for range in [Range { start: 1, end: 0 }, 1..2, 0..1, 0..4] {
        assert_eq!(
            PaintItemization::new("😀A", range),
            Err(PaintItemizationError::InvalidRange)
        );
    }
    assert!(PaintItemization::new("", 0..0).unwrap().chunks().is_empty());
    assert!(
        PaintItemization::new("😀A", 2..2)
            .unwrap()
            .chunks()
            .is_empty()
    );
    for source in [
        "a".repeat(MAX_SOURCE_BYTES + 1),
        "a".repeat(MAX_SOURCE_UTF16 + 1),
        "😀".repeat(MAX_SOURCE_UTF16 / 2 + 1),
    ] {
        assert_eq!(
            PaintItemization::new(&source, 0..0),
            Err(PaintItemizationError::InputBudget)
        );
    }
    let source = "a".repeat(MAX_SOURCE_UTF16);
    let bounded = PaintItemization::new(&source, 0..MAX_SELECTED_SCALARS as u32).unwrap();
    assert_eq!(bounded.chunks()[0].infos().len(), MAX_SELECTED_SCALARS);
    assert_eq!(
        PaintItemization::new(&source, 0..MAX_SELECTED_SCALARS as u32 + 1),
        Err(PaintItemizationError::InputBudget)
    );

    let astral_tail = "a".repeat(MAX_SELECTED_SCALARS) + "😀";
    let end = MAX_SELECTED_SCALARS as u32;
    assert_eq!(
        PaintItemization::new(&astral_tail, 0..end + 1),
        Err(PaintItemizationError::InputBudget)
    );
    assert_eq!(
        PaintItemization::new(&astral_tail, 0..end + 3),
        Err(PaintItemizationError::InvalidRange)
    );
}

#[test]
fn boundary_scalar_is_queried_again_as_the_first_scalar_of_the_next_chunk() {
    let infos = [
        PaintSourceInfo {
            character: 'A',
            owner_utf16: 0,
        },
        PaintSourceInfo {
            character: 'Α',
            owner_utf16: 1,
        },
        PaintSourceInfo {
            character: 'А',
            owner_utf16: 2,
        },
    ];
    let mut queries = Vec::new();
    let chunks = script_ranges(&infos, |info, first_in_chunk| {
        let script = harfrust::script_for(info.character);
        queries.push((info.owner_utf16, script, first_in_chunk));
        script
    });
    assert_eq!(chunks.len(), 3);
    assert_eq!(
        queries,
        [
            (0, *b"Latn", true),
            (1, *b"Grek", false),
            (1, *b"Grek", true),
            (2, *b"Cyrl", false),
            (2, *b"Cyrl", true)
        ]
    );
}
