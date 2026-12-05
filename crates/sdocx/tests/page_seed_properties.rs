//! Pages keep rendering when any number in any element takes a boundary value.
//!
//! `assets/page-seeds.json.gz` holds one page for every distinct structure the
//! example tests render: element kinds, enum variants and string prefixes, with
//! numbers ignored. Each case rewrites a few numeric leaves of one seed, or
//! resizes one of its arrays, so every field of every element type meets the
//! values a crafted document can carry without a generator per element type.
#![cfg(all(feature = "render", feature = "serde"))]

use std::io::Read;
use std::sync::OnceLock;

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::Index;
use sdocx::{Document, DocumentMetadata, Page, RenderOptions, render_page_svg};
use serde_json::Value;

#[derive(serde::Deserialize)]
struct Seed {
    options: RenderOptions,
    metadata: DocumentMetadata,
    page: Page,
}

impl Seed {
    fn document(self) -> (RenderOptions, Document) {
        let document = Document {
            pages: vec![self.page],
            metadata: self.metadata,
        };
        (self.options, document)
    }
}

fn seeds() -> &'static [Value] {
    static SEEDS: OnceLock<Vec<Value>> = OnceLock::new();
    SEEDS.get_or_init(|| {
        let mut json = Vec::new();
        flate2::read::GzDecoder::new(&include_bytes!("assets/page-seeds.json.gz")[..])
            .read_to_end(&mut json)
            .expect("seed corpus decompresses");
        serde_json::from_slice(&json).expect("seed corpus is JSON")
    })
}

/// JSON pointers to every leaf `wanted` accepts, in document order.
fn pointers(value: &Value, wanted: fn(&Value) -> bool) -> Vec<String> {
    fn walk(value: &Value, path: &mut String, wanted: fn(&Value) -> bool, out: &mut Vec<String>) {
        if wanted(value) {
            out.push(path.clone());
        }
        let children: Box<dyn Iterator<Item = (String, &Value)>> = match value {
            Value::Object(map) => Box::new(
                map.iter()
                    .map(|(k, v)| (k.replace('~', "~0").replace('/', "~1"), v)),
            ),
            Value::Array(items) => {
                Box::new(items.iter().enumerate().map(|(i, v)| (i.to_string(), v)))
            }
            _ => return,
        };
        for (segment, child) in children {
            let len = path.len();
            path.push('/');
            path.push_str(&segment);
            walk(child, path, wanted, out);
            path.truncate(len);
        }
    }
    let mut out = Vec::new();
    walk(value, &mut String::new(), wanted, &mut out);
    out
}

/// Boundary values tried in turn until the field's type accepts one.
fn candidates(original: &Value) -> Vec<Value> {
    if let Some(x) = original.as_i64() {
        [
            0,
            1,
            -1,
            x.saturating_add(1),
            x.saturating_sub(1),
            x.saturating_mul(2),
            255,
            256,
            65_535,
            65_536,
            i64::from(i32::MAX),
            i64::from(i32::MIN),
            i64::from(u32::MAX),
            1 << 53,
            i64::MIN,
            i64::MAX,
        ]
        .map(Value::from)
        .into()
    } else {
        let x = original.as_f64().unwrap_or_default();
        [
            0.0,
            -1.0,
            0.5,
            1e-30,
            x * 1e6,
            -x,
            1e9,
            -1e9,
            f64::from(f32::MAX),
            1e300,
            -1e300,
        ]
        .map(Value::from)
        .into()
    }
}

#[derive(Debug, Clone)]
enum Edit {
    Number { leaf: Index, value: Index },
    RemoveItem(Index),
    DuplicateItem(Index),
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        8 => (any::<Index>(), any::<Index>()).prop_map(|(leaf, value)| Edit::Number { leaf, value }),
        1 => any::<Index>().prop_map(Edit::RemoveItem),
        1 => any::<Index>().prop_map(Edit::DuplicateItem),
    ]
}

/// Applies each edit, keeping only those that leave a document of the public model.
fn mutate(seed: &Value, edits: &[Edit]) -> (RenderOptions, Document) {
    let mut current = seed.clone();
    for edit in edits {
        let attempts: Vec<Value> = match edit {
            Edit::Number { leaf, value } => {
                let leaves = pointers(&current, Value::is_number);
                let Some(pointer) = (!leaves.is_empty()).then(|| &leaves[leaf.index(leaves.len())])
                else {
                    continue;
                };
                let options = candidates(current.pointer(pointer).unwrap_or(&Value::Null));
                let start = value.index(options.len());
                options
                    .iter()
                    .cycle()
                    .skip(start)
                    .take(options.len())
                    .map(|candidate| {
                        let mut next = current.clone();
                        *next
                            .pointer_mut(pointer)
                            .expect("pointer came from this value") = candidate.clone();
                        next
                    })
                    .collect()
            }
            Edit::RemoveItem(which) | Edit::DuplicateItem(which) => {
                let arrays = pointers(&current, |v| v.as_array().is_some_and(|a| !a.is_empty()));
                let Some(pointer) =
                    (!arrays.is_empty()).then(|| &arrays[which.index(arrays.len())])
                else {
                    continue;
                };
                let mut next = current.clone();
                let items = next
                    .pointer_mut(pointer)
                    .and_then(Value::as_array_mut)
                    .expect("array pointer");
                let at = which.index(items.len());
                if matches!(edit, Edit::RemoveItem(_)) {
                    items.remove(at);
                } else {
                    items.insert(at, items[at].clone());
                }
                vec![next]
            }
        };
        if let Some(next) = attempts
            .into_iter()
            .find(|next| serde_json::from_value::<Seed>(next.clone()).is_ok())
        {
            current = next;
        }
    }
    serde_json::from_value::<Seed>(current)
        .expect("only accepted edits remain")
        .document()
}

fn case() -> impl Strategy<Value = (usize, Vec<Edit>)> {
    (any::<Index>(), vec(edit(), 1..5)).prop_map(|(seed, edits)| (seed.index(seeds().len()), edits))
}

/// Whether an attribute carries a non-finite number.
fn has_non_finite_number(svg: &roxmltree::Document<'_>) -> bool {
    svg.descendants()
        .flat_map(|node| node.attributes())
        .filter(|attribute| !attribute.name().contains("href") && attribute.name() != "id")
        .flat_map(|attribute| {
            attribute
                .value()
                .split(|c: char| !c.is_ascii_alphanumeric())
        })
        .any(|token| matches!(token, "NaN" | "inf" | "infinity" | "Infinity"))
}

#[test]
fn every_page_seed_belongs_to_the_public_model() {
    let rejected: Vec<usize> = (0..seeds().len())
        .filter(|&i| serde_json::from_value::<Seed>(seeds()[i].clone()).is_err())
        .collect();
    assert!(seeds().len() > 1000 && rejected.is_empty(), "{rejected:?}");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn pages_with_boundary_numbers_render_deterministic_finite_svg((index, edits) in case()) {
        let (options, document) = mutate(&seeds()[index], &edits);
        let render = || render_page_svg(&document, 0, &options).map(|page| page.svg);
        let rendered = render();
        if let Some(svg) = &rendered {
            let parsed = roxmltree::Document::parse(svg);
            prop_assert!(parsed.as_ref().is_ok_and(|svg| !has_non_finite_number(svg)), "{svg}");
        }
        prop_assert_eq!(render(), rendered);
    }
}

#[cfg(feature = "pdf")]
proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn pages_with_boundary_numbers_export_pdf_or_report_why((index, edits) in case()) {
        let (options, document) = mutate(&seeds()[index], &edits);
        if let Ok(bytes) = sdocx::render_document_pdf(&document, &options, &sdocx::PdfOptions::default()) {
            prop_assert!(lopdf::Document::load_mem(&bytes).is_ok());
        }
    }
}
