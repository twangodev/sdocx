use super::*;

#[test]
fn native_named_faces_keep_distinct_pair_advances_and_reject_skewed_composites() {
    let book = FontBook::default();
    let direction = PaintShapeDirection::LeftToRight;
    let pair = PaintItemization::new("AV", 0..2).unwrap();
    let marks =
        PaintItemization::new("x\u{327}\u{301}χ\u{327}\u{301}Х\u{327}\u{301}", 0..9).unwrap();
    for (name, pair_advance_bits) in [
        ("Roboto-Regular", 0x45046c80),
        ("Roboto-Bold", 0x4508f150),
        ("Roboto-Italic", 0x45015c80),
        ("Roboto-BoldItalic", 0x4505d150),
    ] {
        let name =
            NativeFontNameRequest::new(Some(name), Some("Roboto-Regular"), direction).unwrap();
        let resolved = book.resolve_native_name(&name).unwrap();
        let paint = PaintSpanProfile::new(17.0, 0)
            .unwrap()
            .metric_input()
            .unwrap();
        let piece = resolved
            .face()
            .paint_shaper(paint)
            .unwrap()
            .shape_text(PaintTextRequest::new(&pair, direction))
            .unwrap();
        assert_eq!(piece.layout().total_advance().to_bits(), pair_advance_bits);
        let skewed = PaintSpanProfile::new(17.125, 4)
            .unwrap()
            .metric_input()
            .unwrap();
        let result = resolved
            .face()
            .paint_shaper(skewed)
            .unwrap()
            .shape_text(PaintTextRequest::new(&marks, direction));
        assert!(matches!(
            result,
            Err(PaintPieceError::Shape(PaintShapeError::Metrics(
                PaintMetricError::UnsupportedComposite { glyph_id: 2578 }
            )))
        ));
    }
}
