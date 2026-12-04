//! Corrupt archive entries are rejected or tolerated, never trusted.
//!
//! Parser fixes repeatedly bounded a declared count, length or offset that a
//! damaged file could inflate (7da4d63c, 47d93afc, 11216aff, 6dfa9817,
//! d1b63beb, 35a616d0, 93e37338, 504b0654). Mutating the entries of every
//! checked-in document checks that whole class: each entry decoder and the
//! full parse, layout and render pipeline must return instead of panicking.

use proptest::prelude::*;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::LazyLock;

const DOCUMENTS: &[&str] = &[
    "tests/fixtures/inspection_integers.sdocx",
    "tests/fixtures/native_body_table.sdocx",
    "tests/fixtures/native_body_table_explicit_font.sdocx",
    "tests/fixtures/native_cell_consecutive.sdocx",
    "tests/fixtures/source_retention.sdocx",
    "tests/assets/chinesebrush/synthetic_v3.sdocx",
    "tests/assets/legacy-marker/synthetic-serialized.sdocx",
    "../../conformance/old-pencil-counterexample/resolved-synthetic.sdocx",
];

type Archive = Vec<(String, Vec<u8>)>;

static ARCHIVES: LazyLock<Vec<Archive>> = LazyLock::new(|| {
    DOCUMENTS
        .iter()
        .map(|path| {
            let bytes = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap();
            let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
            (0..zip.len())
                .map(|index| {
                    let mut entry = zip.by_index(index).unwrap();
                    let mut data = Vec::new();
                    entry.read_to_end(&mut data).unwrap();
                    (entry.name().to_owned(), data)
                })
                .collect()
        })
        .collect()
});

#[derive(Debug, Clone)]
enum Mutation {
    Byte {
        at: usize,
        value: u8,
    },
    /// Overwrites a little-endian word, the shape of every count and length.
    Word {
        at: usize,
        value: u32,
    },
    Truncate {
        at: usize,
    },
    Insert {
        at: usize,
        bytes: Vec<u8>,
    },
    Remove {
        at: usize,
        len: usize,
    },
}

impl Mutation {
    fn apply(&self, data: &mut Vec<u8>) {
        let position = |at: usize| if data.is_empty() { 0 } else { at % data.len() };
        match self {
            Self::Byte { at, value } if !data.is_empty() => {
                let at = position(*at);
                data[at] = *value;
            }
            Self::Word { at, value } => {
                let at = position(*at);
                for (offset, byte) in value.to_le_bytes().into_iter().enumerate() {
                    if let Some(slot) = data.get_mut(at + offset) {
                        *slot = byte;
                    }
                }
            }
            Self::Truncate { at } => data.truncate(position(*at)),
            Self::Insert { at, bytes } => {
                let at = position(*at);
                data.splice(at..at, bytes.iter().copied());
            }
            Self::Remove { at, len } => {
                let at = position(*at);
                let end = (at + len).min(data.len());
                data.drain(at..end);
            }
            Self::Byte { .. } => {}
        }
    }
}

fn mutation() -> impl Strategy<Value = Mutation> {
    let word = prop_oneof![
        Just(0),
        Just(1),
        Just(u32::MAX),
        Just(i32::MAX as u32),
        Just(0x8000_0000),
        0_u32..4096,
        any::<u32>(),
    ];
    prop_oneof![
        3 => (any::<usize>(), any::<u8>()).prop_map(|(at, value)| Mutation::Byte { at, value }),
        3 => (any::<usize>(), word).prop_map(|(at, value)| Mutation::Word { at, value }),
        1 => any::<usize>().prop_map(|at| Mutation::Truncate { at }),
        1 => (any::<usize>(), proptest::collection::vec(any::<u8>(), 1..16))
            .prop_map(|(at, bytes)| Mutation::Insert { at, bytes }),
        1 => (any::<usize>(), 1_usize..16).prop_map(|(at, len)| Mutation::Remove { at, len }),
    ]
}

/// A document with one entry corrupted by a few mutations.
fn corrupted() -> impl Strategy<Value = (usize, usize, Vec<Mutation>)> {
    (
        any::<usize>(),
        any::<usize>(),
        proptest::collection::vec(mutation(), 1..4),
    )
}

fn corrupt(
    (document, entry, mutations): &(usize, usize, Vec<Mutation>),
) -> (Archive, String, Vec<u8>) {
    let mut archive = ARCHIVES[document % ARCHIVES.len()].clone();
    let entry = entry % archive.len();
    for mutation in mutations {
        mutation.apply(&mut archive[entry].1);
    }
    let (name, data) = archive[entry].clone();
    (archive, name, data)
}

fn decode_entry(name: &str, data: &[u8]) {
    let _ = match name {
        "note.note" => sdocx::parse_note_bytes(data).map(drop),
        "pageIdInfo.dat" => sdocx::parse_page_manifest_bytes(data).map(drop),
        "media/mediaInfo.dat" => sdocx::parse_media_manifest_bytes(data).map(drop),
        "end_tag.bin" => sdocx::parse_end_tag_bytes(data).map(drop),
        name if name.ends_with(".page") => sdocx::parse_stored_page_bytes(data).map(drop),
        _ => Ok(()),
    };
}

fn zip(archive: &Archive) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in archive {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn corrupt_entries_never_panic_their_decoders(case in corrupted()) {
        let (_, name, data) = corrupt(&case);
        decode_entry(&name, &data);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn corrupt_documents_parse_lay_out_and_render_without_panicking(case in corrupted()) {
        let (archive, _, _) = corrupt(&case);
        if let Ok(document) = sdocx::parse_bytes(&zip(&archive)) {
            let layout = sdocx::layout_document(&document);
            #[cfg(feature = "render")]
            for page in 0..layout.pages.len() {
                let options = sdocx::RenderOptions::default();
                let rendered = sdocx::render_layout_page_svg(&document, &layout, page, &options);
                prop_assert!(rendered.is_some());
            }
            #[cfg(not(feature = "render"))]
            drop(layout);
        }
    }
}

#[test]
fn every_checked_in_document_still_parses() {
    for archive in ARCHIVES.iter() {
        for (name, data) in archive {
            decode_entry(name, data);
        }
        sdocx::parse_bytes(&zip(archive)).unwrap();
    }
}
