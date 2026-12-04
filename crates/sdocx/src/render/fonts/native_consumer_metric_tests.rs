use super::*;

#[test]
fn layout_entries_keep_native_marker_and_body_widths_at_consumer_sizes() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    for (text, size, glyphs, advances, entry_widths) in [
        (
            "1.",
            10.0,
            [22, 19],
            [143872, 67328],
            [0x40b3d70a, 0x402851ec],
        ),
        (
            "9.",
            17.0,
            [30, 19],
            [244480, 114432],
            [0x4118cccd, 0x408f0a3d],
        ),
        (
            "AB",
            10.0,
            [38, 39],
            [166912, 159488],
            [0x40d0a3d7, 0x40c75c29],
        ),
        (
            "AB",
            30.0,
            [38, 39],
            [501000, 478125],
            [0x419c9000, 0x41956a00],
        ),
    ] {
        let paint = PaintSpanProfile::new(size, 0)
            .unwrap()
            .metric_input()
            .unwrap();
        let items = PaintItemization::new(text, 0..2).unwrap();
        let piece = face
            .paint_shaper(paint)
            .unwrap()
            .shape_text(PaintTextRequest::new(
                &items,
                PaintShapeDirection::LeftToRight,
            ))
            .unwrap();
        let layout_glyphs: Vec<_> = piece
            .layout()
            .glyphs()
            .iter()
            .map(|g| (g.id, g.owner_utf16))
            .collect();
        assert_eq!(layout_glyphs, [(glyphs[0], 0), (glyphs[1], 1)]);
        let actual_advances: Vec<_> = piece
            .shaped_runs()
            .iter()
            .flat_map(|run| run.glyphs().iter().map(|g| g.x_advance))
            .collect();
        assert_eq!(actual_advances, advances);
        let widths: Vec<_> = piece
            .entry_geometry()
            .entries()
            .iter()
            .map(|entry| entry.advance().to_bits())
            .collect();
        assert_eq!(widths, entry_widths);
    }
}
