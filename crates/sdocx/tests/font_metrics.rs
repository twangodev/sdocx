#![cfg(feature = "render")]

use std::sync::Arc;

use sdocx::fonts::{FontBook, FontError, UnicodeBuffer, fontdb};
use sha2::{Digest, Sha256};

fn buffer(text: &str) -> UnicodeBuffer {
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    buffer
}

#[test]
fn resolved_faces_match_independent_font_tables_and_hashes() {
    let book = FontBook::default();
    for (weight, italic, digest, abc_advances) in [
        (
            400,
            false,
            "56a45233d29f11b4dfb86d248e921939d115778f87325e7ae8cc108383d6664d",
            [1336, 1275, 1333],
        ),
        (
            700,
            false,
            "61f89f8db49261c2f6106e8dccc35df7b2f7ed909020db40a3fc905e95f99334",
            [1378, 1307, 1340],
        ),
        (
            400,
            true,
            "fa0b17bb4aaac4a1b2ee149dd4ca3b55e97d3077aa6ba9bb02541b316e7c46ce",
            [1306, 1247, 1303],
        ),
        (
            700,
            true,
            "40083ed54338397cf49d2c49f59eddcd963a30fdb301813d4bd3abbb37a13d12",
            [1347, 1278, 1310],
        ),
    ] {
        let face = book.resolve("Roboto", weight == 700, italic).unwrap();
        assert_eq!(face.index, 0);
        assert_eq!(format!("{:x}", Sha256::digest(face.bytes())), digest);
        assert_eq!(face.metrics.units_per_em, 2048);
        assert_eq!(face.metrics.ascent, 2146);
        assert_eq!(face.metrics.descent, -555);
        assert_eq!(face.metrics.line_gap, 0);

        let abc = face.shape(buffer("ABC"), &[]).unwrap();
        assert_eq!(abc.metrics, face.metrics);
        assert_eq!(
            abc.glyphs
                .iter()
                .map(|g| (g.id, g.cluster, g.x_advance))
                .collect::<Vec<_>>(),
            [
                (38, 0, abc_advances[0]),
                (39, 1, abc_advances[1]),
                (40, 2, abc_advances[2])
            ],
            "Roboto {weight}, italic {italic}"
        );
        for text in ["A", "é", "\u{301}", "λ", "Я"] {
            assert!(
                !face.shape(buffer(text), &[]).unwrap().has_missing_glyphs(),
                "{text}"
            );
        }
        for text in ["中", "😀"] {
            assert!(
                face.shape(buffer(text), &[]).unwrap().has_missing_glyphs(),
                "{text}"
            );
        }
    }
}

#[test]
fn shaped_runs_keep_clusters_for_accents_ligatures_and_spaces() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    for (text, advance, glyphs) in [
        ("é", 1085, &[(2317, 0)][..]),
        (
            "office",
            5170,
            &[(84, 0), (75, 1), (1834, 2), (72, 4), (74, 5)],
        ),
        ("A  B", 3625, &[(38, 0), (5, 1), (5, 2), (39, 3)]),
    ] {
        let run = face.shape(buffer(text), &[]).unwrap();
        assert_eq!(
            run.glyphs
                .iter()
                .map(|g| (g.id, g.cluster))
                .collect::<Vec<_>>(),
            glyphs,
            "{text}"
        );
        assert_eq!(run.advance_x(), advance, "{text}");
    }
}

#[test]
fn caller_database_controls_which_faces_are_available() {
    let bold = FontBook::default().resolve("Roboto", true, false).unwrap();
    let mut database = fontdb::Database::new();
    database.load_font_data(bold.bytes().to_vec());
    let database = Arc::new(database);
    let custom = FontBook::new(database.clone());
    assert!(Arc::ptr_eq(&custom.database(), &database));
    let nearest = custom.resolve("Roboto", false, false).unwrap();
    assert_eq!(nearest.weight, fontdb::Weight::BOLD);
    assert_eq!(nearest.style, fontdb::Style::Normal);
    assert_eq!(nearest.bytes(), bold.bytes());
    assert!(matches!(
        custom.resolve("monospace", false, false),
        Err(FontError::MissingFont { .. })
    ));
}
