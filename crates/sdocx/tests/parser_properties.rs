//! Decode modified archive entries and run accepted documents through layout and rendering.

use proptest::prelude::*;
use std::fmt;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

fn collect_documents(dir: &Path, paths: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("cannot list {}: {error}", dir.display()));
    for entry in entries {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let path = entry.path();
        if kind.is_dir() {
            collect_documents(&path, paths);
        } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "sdocx") {
            paths.push(path);
        }
    }
}

struct Fixture {
    path: PathBuf,
    bytes: Vec<u8>,
    entries: Vec<(String, Vec<u8>)>,
}

static FIXTURES: LazyLock<Vec<Fixture>> = LazyLock::new(|| {
    let mut paths = Vec::new();
    let package =
        std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into());
    let tests = Path::new(&package).join("tests");
    collect_documents(&tests.join("fixtures"), &mut paths);
    collect_documents(&tests.join("assets"), &mut paths);
    assert!(!paths.is_empty(), "no checked-in .sdocx fixtures found");
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
            let mut archive =
                zip::ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap_or_else(|error| {
                    panic!("could not open {} as ZIP: {error}", path.display())
                });
            assert!(!archive.is_empty(), "{} is an empty ZIP", path.display());
            let entries = (0..archive.len())
                .map(|index| {
                    let mut entry = archive.by_index(index).unwrap();
                    let name = std::str::from_utf8(entry.name_raw())
                        .expect("fixture names are UTF-8")
                        .to_owned();
                    let mut data = Vec::new();
                    entry.read_to_end(&mut data).unwrap();
                    (name, data)
                })
                .collect();
            Fixture {
                path,
                bytes,
                entries,
            }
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

struct Corruption {
    fixture: &'static Fixture,
    entry: usize,
    mutations: Vec<Mutation>,
}

impl fmt::Debug for Corruption {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Corruption")
            .field("fixture", &self.fixture.path)
            .field("entry", &self.fixture.entries[self.entry].0)
            .field("mutations", &self.mutations)
            .finish()
    }
}

impl Corruption {
    fn mutated_data(&self) -> Vec<u8> {
        let mut data = self.fixture.entries[self.entry].1.clone();
        for mutation in &self.mutations {
            mutation.apply(&mut data);
        }
        data
    }
}

type Decoder = fn(&[u8]) -> sdocx::Result<()>;

fn decoder_for(name: &str) -> Option<Decoder> {
    match name {
        "note.note" => Some(|data| sdocx::parse_note_bytes(data).map(drop)),
        "pageIdInfo.dat" => Some(|data| sdocx::parse_page_manifest_bytes(data).map(drop)),
        "media/mediaInfo.dat" => Some(|data| sdocx::parse_media_manifest_bytes(data).map(drop)),
        "end_tag.bin" => Some(|data| sdocx::parse_end_tag_bytes(data).map(drop)),
        name if name.ends_with(".page") => {
            Some(|data| sdocx::parse_stored_page_bytes(data).map(drop))
        }
        _ => None,
    }
}

fn corruptions(include: impl Fn(&str) -> bool) -> impl Strategy<Value = Corruption> {
    let mut entries = Vec::new();
    for (document, fixture) in FIXTURES.iter().enumerate() {
        for (entry, (name, _)) in fixture.entries.iter().enumerate() {
            if include(name) {
                entries.push((document, entry));
            }
        }
    }
    (
        proptest::sample::select(entries),
        proptest::collection::vec(mutation(), 1..4),
    )
        .prop_map(|((document, entry), mutations)| Corruption {
            fixture: &FIXTURES[document],
            entry,
            mutations,
        })
}

fn zip_with_mutation(case: &Corruption) -> Vec<u8> {
    let mutated_data = case.mutated_data();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (index, (name, data)) in case.fixture.entries.iter().enumerate() {
        let bytes = if index == case.entry {
            mutated_data.as_slice()
        } else {
            data.as_slice()
        };
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn corrupt_entries_never_panic_their_decoders(
        case in corruptions(|name| decoder_for(name).is_some()),
    ) {
        let (name, _) = &case.fixture.entries[case.entry];
        let decode = decoder_for(name).expect("selected an entry with a standalone decoder");
        let _ = decode(&case.mutated_data());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn corrupt_documents_parse_lay_out_and_render_without_panicking(case in corruptions(|_| true)) {
        let archive = zip_with_mutation(&case);
        if let Ok(document) = sdocx::parse_bytes(&archive) {
            let layout = sdocx::layout_document(&document);
            #[cfg(feature = "render")]
            for page in 0..layout.pages.len() {
                let options = sdocx::RenderOptions::default();
                let rendered = sdocx::render_layout_page_svg(&document, &layout, page, &options);
                prop_assert!(rendered.is_some(), "could not render page {page} of {case:?}");
            }
            #[cfg(not(feature = "render"))]
            drop(layout);
        }
    }
}

#[test]
fn every_checked_in_document_still_parses() {
    for fixture in FIXTURES.iter() {
        for (name, data) in &fixture.entries {
            if let Some(decode) = decoder_for(name) {
                let _ = decode(data);
            }
        }
        sdocx::parse_bytes(&fixture.bytes)
            .unwrap_or_else(|error| panic!("could not parse {}: {error}", fixture.path.display()));
    }
}
