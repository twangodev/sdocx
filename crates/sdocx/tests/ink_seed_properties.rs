//! Strokes that reach native pen paths keep rendering when their samples change.
//!
//! `assets/ink-seeds.json.gz` holds one stroke for every distinct combination of
//! render options, page size and saved pen settings that the example tests send
//! through page rendering. Settings decide which native path a stroke takes, so
//! each case keeps a seed's settings and perturbs only its samples: the shape of
//! input a crafted document controls once it copies an admitted pen setting.
#![cfg(all(feature = "render", feature = "serde"))]

use std::io::Read;
use std::sync::OnceLock;

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::Index;
use sdocx::{Document, DocumentMetadata, Page, Point, RenderOptions, Stroke, render_page_svg};
use serde_json::json;

#[derive(serde::Deserialize)]
struct Seed {
    options: RenderOptions,
    width: u32,
    height: u32,
    stroke: Stroke,
}

fn seeds() -> &'static [Seed] {
    static SEEDS: OnceLock<Vec<Seed>> = OnceLock::new();
    SEEDS.get_or_init(|| {
        let mut json = Vec::new();
        flate2::read::GzDecoder::new(&include_bytes!("assets/ink-seeds.json.gz")[..])
            .read_to_end(&mut json)
            .expect("seed corpus decompresses");
        serde_json::from_slice(&json).expect("seed corpus matches the public stroke model")
    })
}

#[derive(Debug, Clone)]
enum Edit {
    Move { at: Index, dx: f64, dy: f64 },
    Scale(f64),
    Translate(f64, f64),
    Duplicate(Index),
    Remove(Index),
    Truncate(Index),
    Reverse,
    Pressure { at: Index, value: f64 },
    Time { at: Index, delta: i64 },
    Tilt { at: Index, value: f64 },
    Orientation { at: Index, value: f64 },
}

fn offset() -> impl Strategy<Value = f64> {
    prop_oneof![
        8 => -2.0..2.0,
        6 => -200.0..200.0,
        2 => prop_oneof![-1e7..-1e4, 1e4..1e7],
        1 => prop_oneof![Just(f64::NAN), Just(f64::INFINITY), Just(f64::NEG_INFINITY)],
    ]
}

fn edit() -> impl Strategy<Value = Edit> {
    let index = any::<Index>;
    prop_oneof![
        8 => (index(), offset(), offset()).prop_map(|(at, dx, dy)| Edit::Move { at, dx, dy }),
        2 => prop_oneof![Just(0.0), Just(-1.0), 1e-3..1e3, Just(1e6)].prop_map(Edit::Scale),
        2 => (offset(), offset()).prop_map(|(dx, dy)| Edit::Translate(dx, dy)),
        3 => index().prop_map(Edit::Duplicate),
        3 => index().prop_map(Edit::Remove),
        1 => index().prop_map(Edit::Truncate),
        1 => Just(Edit::Reverse),
        3 => (index(), prop_oneof![0.0..1.0, Just(0.0), Just(1.0), Just(1.5), Just(-0.5), Just(f64::NAN)])
            .prop_map(|(at, value)| Edit::Pressure { at, value }),
        2 => (index(), prop_oneof![-1000_i64..1000, Just(i64::MIN), Just(i64::MAX)])
            .prop_map(|(at, delta)| Edit::Time { at, delta }),
        1 => (index(), prop_oneof![-3.2..3.2, Just(f64::NAN)]).prop_map(|(at, value)| Edit::Tilt { at, value }),
        1 => (index(), prop_oneof![-6.4..6.4, Just(f64::NAN)])
            .prop_map(|(at, value)| Edit::Orientation { at, value }),
    ]
}

/// Applies `f` at the same position of every non-empty per-sample channel.
fn each_channel(stroke: &mut Stroke, f: impl Fn(&mut dyn SampleColumn)) {
    f(&mut stroke.points);
    f(&mut stroke.pressures);
    f(&mut stroke.timestamps);
    f(&mut stroke.tilts);
    f(&mut stroke.orientations);
}

trait SampleColumn {
    fn duplicate(&mut self, at: usize);
    fn remove_at(&mut self, at: usize);
    fn truncate_to(&mut self, len: usize);
    fn reverse_order(&mut self);
}

impl<T: Clone> SampleColumn for Vec<T> {
    fn duplicate(&mut self, at: usize) {
        if let Some(sample) = self.get(at).cloned() {
            self.insert(at, sample);
        }
    }
    fn remove_at(&mut self, at: usize) {
        if at < self.len() {
            self.remove(at);
        }
    }
    fn truncate_to(&mut self, len: usize) {
        self.truncate(len);
    }
    fn reverse_order(&mut self) {
        self.reverse();
    }
}

fn apply(stroke: &mut Stroke, edit: &Edit) {
    let len = stroke.points.len();
    let at = |index: &Index| (len > 0).then(|| index.index(len));
    match edit {
        Edit::Move { at: index, dx, dy } => {
            if let Some(i) = at(index) {
                stroke.points[i].x += dx;
                stroke.points[i].y += dy;
            }
        }
        Edit::Scale(factor) => {
            if let Some(&origin) = stroke.points.first() {
                for point in &mut stroke.points {
                    *point = Point::new(
                        origin.x + (point.x - origin.x) * factor,
                        origin.y + (point.y - origin.y) * factor,
                    );
                }
            }
        }
        Edit::Translate(dx, dy) => {
            for point in &mut stroke.points {
                *point = Point::new(point.x + dx, point.y + dy);
            }
        }
        Edit::Duplicate(index) => {
            if let Some(i) = at(index) {
                each_channel(stroke, |column| column.duplicate(i));
            }
        }
        Edit::Remove(index) => {
            if let Some(i) = at(index) {
                each_channel(stroke, |column| column.remove_at(i));
            }
        }
        Edit::Truncate(index) => {
            let keep = index.index(len + 1);
            each_channel(stroke, |column| column.truncate_to(keep));
        }
        Edit::Reverse => each_channel(stroke, |column| column.reverse_order()),
        Edit::Pressure { at: index, value } => {
            if let Some(sample) = stroke.pressures.get_mut(index.index(len.max(1))) {
                *sample = *value;
            }
        }
        Edit::Time { at: index, delta } => {
            if let Some(sample) = stroke.timestamps.get_mut(index.index(len.max(1))) {
                *sample = sample.saturating_add(*delta);
            }
        }
        Edit::Tilt { at: index, value } => {
            if let Some(sample) = stroke.tilts.get_mut(index.index(len.max(1))) {
                *sample = *value;
            }
        }
        Edit::Orientation { at: index, value } => {
            if let Some(sample) = stroke.orientations.get_mut(index.index(len.max(1))) {
                *sample = *value;
            }
        }
    }
}

/// A seed index and the edits to apply to its samples.
fn case() -> impl Strategy<Value = (usize, Vec<Edit>)> {
    (any::<Index>(), vec(edit(), 0..6))
        .prop_map(|(choice, edits)| (choice.index(seeds().len()), edits))
}

fn document(seed: &Seed, edits: &[Edit]) -> Document {
    let mut stroke = seed.stroke.clone();
    for edit in edits {
        apply(&mut stroke, edit);
    }
    Document {
        pages: vec![Page {
            uuid: "page".into(),
            width: seed.width,
            height: seed.height,
            objects: vec![stroke.into()],
            ..Page::default()
        }],
        metadata: DocumentMetadata::default(),
    }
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

/// The shrunk counterexample: an admitted InkPen2 V1 stroke whose terminal needs
/// more stamps than the native `int` count holds overflowed while counting them.
#[test]
fn inkpen2_terminal_beyond_native_stamp_count_renders() {
    let mut options = json!(RenderOptions::default());
    options["inkpen2_half_grid_viewport"] = json!({"width": 64, "height": 48});
    options["inkpen2_profile"] =
        json!({"enhanced_antialias": false, "screen_width": 1440, "screen_height": 2560});
    options["inkpen2_v1_output_scale"] = json!("One");
    let mut properties = json!(sdocx::StrokeProperties::default());
    for flag in ["binary_added", "compressed", "stylus_channels"] {
        properties[flag] = true.into();
    }
    let seed: Seed = serde_json::from_value(json!({
        "options": options,
        "width": 128,
        "height": 96,
        "stroke": {
            "rendering": {
                "pen_name": "com.samsung.android.sdk.pen.pen.preload.InkPen2",
                "tool_type_raw": 3,
                "properties": properties,
                "style": {"color_argb": 0xffff_0000_u32, "pen_size": 4.0, "initial_tolerance": 0.0,
                          "line_type_raw": 0, "stroke_type_raw": 0, "trailing_data": []},
            },
            "bbox": {"x_min": -100, "y_min": -100, "x_max": 200, "y_max": 200},
            "points": [{"x": 32, "y": 32}, {"x": 7.852_860_32e9, "y": 32}],
            "pressures": [0.2, 0.4],
            "timestamps": [0, 10],
            "tilts": [0, 0],
            "orientations": [0, 0],
            "color": null,
            "pen_width": 4,
        },
    }))
    .expect("seed literal matches the public model");
    let document = document(&seed, &[]);
    assert!(render_page_svg(&document, 0, &seed.options).is_some());
    #[cfg(feature = "pdf")]
    let _ = sdocx::render_document_pdf(&document, &seed.options, &sdocx::PdfOptions::default());
}

#[test]
fn every_seed_deserializes_into_a_renderable_page() {
    assert!(seeds().len() > 1000);
    assert!(seeds().iter().all(|seed| seed.width > 0 && seed.height > 0));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn perturbed_native_strokes_render_deterministic_finite_svg((index, edits) in case()) {
        let seed = &seeds()[index];
        let document = document(seed, &edits);
        let render = || render_page_svg(&document, 0, &seed.options).map(|page| page.svg);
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
    fn perturbed_native_strokes_export_pdf_or_report_why((index, edits) in case()) {
        let seed = &seeds()[index];
        let pdf = sdocx::render_document_pdf(&document(seed, &edits), &seed.options, &sdocx::PdfOptions::default());
        if let Ok(bytes) = pdf {
            prop_assert!(lopdf::Document::load_mem(&bytes).is_ok());
        }
    }
}
