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
        assert_eq!(face.family, "Roboto");
        assert_eq!(face.weight.0, weight);
        assert_eq!(
            face.style,
            if italic {
                fontdb::Style::Italic
            } else {
                fontdb::Style::Normal
            }
        );
        assert_eq!(face.index, 0);
        assert_eq!(format!("{:x}", Sha256::digest(face.bytes())), digest);
        assert_eq!(face.metrics.units_per_em, 2048);
        assert_eq!(face.metrics.ascent, 2146);
        assert_eq!(face.metrics.descent, -555);
        assert_eq!(face.metrics.line_gap, 0);

        let abc = face.shape(buffer("ABC"), &[]).unwrap();
        assert_eq!(
            abc.glyphs.iter().map(|g| g.id).collect::<Vec<_>>(),
            [38, 39, 40]
        );
        assert_eq!(
            abc.glyphs.iter().map(|g| g.x_advance).collect::<Vec<_>>(),
            abc_advances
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
fn shaped_runs_match_independent_glyph_clusters_and_advances() {
    let book = FontBook::default();
    for (bold, italic, text, advance, glyphs, clusters) in [
        (false, false, "ABC", 3944, &[38, 39, 40][..], &[0, 1, 2][..]),
        (true, false, "ABC", 4025, &[38, 39, 40], &[0, 1, 2]),
        (false, true, "ABC", 3856, &[38, 39, 40], &[0, 1, 2]),
        (true, true, "ABC", 3935, &[38, 39, 40], &[0, 1, 2]),
        (false, false, "é", 1085, &[2317], &[0]),
        (false, false, "é", 1085, &[2317], &[0]),
        (
            false,
            false,
            "office",
            5170,
            &[84, 75, 1834, 72, 74],
            &[0, 1, 2, 4, 5],
        ),
        (false, false, "AV", 2552, &[38, 59], &[0, 1]),
        (false, false, "A  B", 3625, &[38, 5, 5, 39], &[0, 1, 2, 3]),
    ] {
        let face = book.resolve("Roboto", bold, italic).unwrap();
        let run = face.shape(buffer(text), &[]).unwrap();
        assert_eq!(run.metrics, face.metrics);
        assert!(!run.has_missing_glyphs());
        assert_eq!(
            run.glyphs.iter().map(|g| g.id).collect::<Vec<_>>(),
            glyphs,
            "{text}"
        );
        assert_eq!(
            run.glyphs.iter().map(|g| g.cluster).collect::<Vec<_>>(),
            clusters,
            "{text}"
        );
        assert_eq!(run.advance_x(), advance, "{text}");
    }
}

#[test]
fn font_books_share_defaults_and_preserve_caller_database_selection() {
    let first = FontBook::default();
    let second = FontBook::default();
    assert!(Arc::ptr_eq(&first.database(), &second.database()));
    assert_eq!(first.database().faces().count(), 8);
    let bold = first.resolve("Roboto", true, false).unwrap();
    let repeated = second.resolve("Roboto", true, false).unwrap();
    assert_eq!(bold.id, repeated.id);
    assert!(std::ptr::eq(bold.bytes(), repeated.bytes()));

    let mut database = fontdb::Database::new();
    database.load_font_data(bold.bytes().to_vec());
    let database = Arc::new(database);
    let custom = FontBook::new(database.clone());
    assert!(Arc::ptr_eq(&custom.database(), &database));
    assert_eq!(custom.database().faces().count(), 1);
    let nearest = custom.resolve("Roboto", false, false).unwrap();
    assert_eq!(nearest.weight, fontdb::Weight::BOLD);
    assert_eq!(nearest.style, fontdb::Style::Normal);
    assert_eq!(nearest.bytes(), bold.bytes());
    assert!(matches!(
        custom.resolve("monospace", false, false),
        Err(FontError::MissingFont { .. })
    ));
    assert!(matches!(
        FontBook::new(Arc::new(fontdb::Database::new())).resolve("Roboto", false, false),
        Err(FontError::MissingFont { .. })
    ));
}
