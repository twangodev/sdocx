use super::{Direction, Feature, FontBook, UnicodeBuffer};

#[test]
fn latin_shaping_preserves_native_glyphs_and_utf16_clusters() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let features = [
        Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(b"liga"), 0, ..),
        Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(b"clig"), 0, ..),
    ];
    let cases = [
        (
            "office",
            Direction::LeftToRight,
            &[(84, 0), (75, 1), (75, 2), (78, 3), (72, 4), (74, 5)][..],
        ),
        (
            "A😀x\u{327}\u{301}B",
            Direction::LeftToRight,
            &[(38, 0), (0, 1), (93, 3), (472, 3), (434, 3), (39, 6)],
        ),
        ("AV", Direction::RightToLeft, &[(59, 1), (38, 0)]),
    ];
    for (source, direction, expected) in cases {
        let mut buffer = UnicodeBuffer::new();
        let mut owner = 0;
        for ch in source.chars() {
            buffer.add(ch, owner);
            owner += ch.len_utf16() as u32;
        }
        buffer.set_script(rustybuzz::script::LATIN);
        buffer.set_direction(direction);
        let shaped = face.shape(buffer, &features).unwrap();
        let actual: Vec<_> = shaped.glyphs.iter().map(|g| (g.id, g.cluster)).collect();
        assert_eq!(actual, expected, "{source}");
    }
}
