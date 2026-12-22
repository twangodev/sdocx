//! Exercise degenerate strokes using sampled pen profiles.

#[cfg(feature = "pdf")]
#[path = "../../tests/support/pdf_page.rs"]
mod pdf_page;
#[cfg(feature = "pdf")]
#[path = "../../tests/support/pdf_stroke.rs"]
mod pdf_stroke;

use super::{RenderOptions, render_document_svg};
use crate::{
    BoundingBox, Color, Document, DocumentMetadata, PEN_PROFILES, Page, Point, Stroke,
    StrokeProperties, StrokeRendering, StrokeStyle,
};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use proptest::test_runner::{RngSeed, TestRunner};

const PAGE: u32 = 64;

fn stroke_cases(count: u32) -> ProptestConfig {
    let mut config = ProptestConfig::with_cases(count);
    if config.rng_seed == RngSeed::Random {
        config.rng_seed = RngSeed::Fixed(TestRunner::default().rng().random());
    }
    // A timeout stops proptest before it can save a regression case.
    eprintln!("PROPTEST_RNG_SEED={}", config.rng_seed);
    config
}

/// Mostly on-page coordinates, plus any finite f32 a corrupt file can carry.
fn coordinate() -> impl Strategy<Value = f64> {
    prop_oneof![
        4 => Just(0.0),
        4 => Just(f64::from(PAGE) / 2.0),
        8 => (0..PAGE as i32).prop_map(f64::from),
        8 => 0.0..f64::from(PAGE),
        1 => any::<f32>().prop_map(f64::from),
        1 => prop_oneof![Just(f64::NAN), Just(f64::INFINITY), Just(f64::NEG_INFINITY)],
    ]
}

/// Points that often repeat their predecessor, so strokes can be stationary.
fn points(len: usize) -> impl Strategy<Value = Vec<Point>> {
    vec((coordinate(), coordinate(), any::<bool>()), len).prop_map(|samples| {
        let mut points: Vec<Point> = Vec::with_capacity(samples.len());
        for (x, y, repeat) in samples {
            let point = match points.last() {
                Some(&previous) if repeat => previous,
                _ => Point { x, y },
            };
            points.push(point);
        }
        points
    })
}

/// A per-point channel that is either absent or complete.
fn channel<T: std::fmt::Debug + Clone>(
    len: usize,
    sample: impl Strategy<Value = T>,
) -> impl Strategy<Value = Vec<T>> {
    prop_oneof![Just(Vec::new()), vec(sample, len)]
}

fn timestamps(len: usize) -> impl Strategy<Value = Vec<i64>> {
    channel(len, 0_i64..40).prop_map(|steps| {
        steps
            .iter()
            .scan(0, |time, step| {
                *time += step;
                Some(*time)
            })
            .collect()
    })
}

fn size() -> impl Strategy<Value = f32> {
    prop_oneof![
        2 => Just(0.0),
        2 => Just(-1.0),
        2 => Just(f32::MIN_POSITIVE),
        8 => 0.1_f32..200.0,
        1 => any::<f32>(),
        1 => prop_oneof![Just(f32::NAN), Just(f32::INFINITY), Just(f32::NEG_INFINITY)],
    ]
}

fn properties(fixed_width: bool, curve: bool) -> StrokeProperties {
    StrokeProperties {
        compressed: curve,
        replay_only: false,
        stylus_channels: true,
        eraser: false,
        fixed_width,
        millisecond_timestamps: false,
        top_layer_pen: false,
        alpha_lock: false,
        binary_added: false,
        generated: false,
        fixed_opacity: false,
        rainbow_effect: false,
        straighten: false,
        reveal_mode: false,
    }
}

fn rendering() -> impl Strategy<Value = Option<StrokeRendering>> {
    let pen = select(PEN_PROFILES)
        .prop_map(|pen| format!("com.samsung.android.sdk.pen.pen.preload.{}", pen.name));
    let style = (
        proptest::option::of(any::<u32>()),
        proptest::option::of(size()),
        proptest::option::of(0_i32..8),
    )
        .prop_map(
            |(color_argb, pen_size, advanced_pen_setting_id)| StrokeStyle {
                color_argb,
                pen_size,
                advanced_pen_setting_id,
                ..StrokeStyle::default()
            },
        );
    proptest::option::weighted(
        0.9,
        (
            pen,
            proptest::option::of(prop_oneof![Just(String::new()), "[0-9;=a-z]{0,12}"]),
            0_u16..4,
            any::<(bool, bool)>(),
            style,
        )
            .prop_map(
                |(pen_name, advanced_settings, tool_type_raw, (fixed, curve), style)| {
                    StrokeRendering {
                        metadata: None,
                        pen_name: Some(pen_name),
                        advanced_settings,
                        tool_type_raw,
                        properties: properties(fixed, curve),
                        style,
                    }
                },
            ),
    )
}

fn stroke() -> impl Strategy<Value = Stroke> {
    prop_oneof![0_usize..4, 4_usize..24].prop_flat_map(|len| {
        (
            points(len),
            channel(
                len,
                prop_oneof![Just(0.0), Just(1.0), 0.0..1.0, Just(f64::NAN)],
            ),
            timestamps(len),
            channel(len, -1.6..1.6),
            channel(len, -3.2..3.2),
            proptest::option::of(any::<(u8, u8, u8)>()),
            size(),
            rendering(),
        )
            .prop_map(
                |(points, pressures, timestamps, tilts, orientations, color, width, rendering)| {
                    Stroke {
                        rendering,
                        bbox: BoundingBox::default(),
                        points,
                        pressures,
                        timestamps,
                        tilts,
                        orientations,
                        color: color.map(|(r, g, b)| Color { r, g, b }),
                        pen_width: width,
                    }
                },
            )
    })
}

fn document(stroke: Stroke) -> Document {
    Document {
        pages: vec![Page {
            uuid: "page".into(),
            width: PAGE,
            height: PAGE,
            content_bbox: BoundingBox::default(),
            background_color: None,
            template: None,
            background: Default::default(),
            objects: vec![stroke.into()],
        }],
        metadata: DocumentMetadata::default(),
    }
}

fn svg(document: &Document) -> String {
    render_document_svg(document, &RenderOptions::default())
        .remove(0)
        .svg
}

#[cfg(feature = "pdf")]
fn bounded_stroke() -> impl Strategy<Value = Stroke> {
    (8.0_f64..24.0, 40.0_f64..56.0, 1.0_f32..5.0).prop_map(|(y_min, y_max, pen_width)| {
        let start = Point { x: 8.0, y: y_min };
        let end = Point { x: 56.0, y: y_max };
        Stroke {
            rendering: None,
            bbox: BoundingBox {
                x_min: start.x,
                y_min: start.y,
                x_max: end.x,
                y_max: end.y,
            },
            points: vec![start, end],
            pressures: vec![1.0; 2],
            timestamps: Vec::new(),
            tilts: Vec::new(),
            orientations: Vec::new(),
            color: Some(Color { r: 0, g: 0, b: 0 }),
            pen_width,
        }
    })
}

#[cfg(feature = "pdf")]
fn pdf(document: &Document) -> Result<Vec<u8>, crate::PdfError> {
    crate::render_document_pdf(
        document,
        &RenderOptions::default(),
        &crate::PdfOptions::default(),
    )
}

proptest! {
    #![proptest_config(stroke_cases(512))]

    #[test]
    fn degenerate_strokes_render_deterministic_finite_svg(stroke in stroke()) {
        let document = document(stroke);
        let rendered = svg(&document);
        prop_assert!(roxmltree::Document::parse(&rendered).is_ok(), "{rendered}");
        prop_assert!(!rendered.contains("NaN") && !rendered.contains("inf"), "{rendered}");
        prop_assert_eq!(svg(&document), rendered);
    }
}

#[cfg(feature = "pdf")]
proptest! {
    #![proptest_config(stroke_cases(96))]

    #[test]
    fn degenerate_strokes_export_pdf_or_report_why(stroke in stroke()) {
        let has_samples = !stroke.points.is_empty();
        let document = document(stroke);
        match pdf(&document) {
            Ok(bytes) => {
                pdf_page::read_single_page_at_96_dpi(&bytes, (PAGE, PAGE))?;
            }
            Err(crate::PdfError::Conversion(reason)) if has_samples => {
                prop_assert!(!reason.trim().is_empty());
            }
            Err(error) => prop_assert!(false, "unexpected single-page ink error: {error}"),
        }
    }
}

#[cfg(feature = "pdf")]
proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn bounded_strokes_export_single_page_pdf(stroke in bounded_stroke()) {
        let [start, end] = [stroke.points[0], stroke.points[1]].map(|point| [point.x, point.y]);
        let document = document(stroke);
        let bytes = pdf(&document)?;
        let exported = pdf_page::read_single_page_at_96_dpi(&bytes, (PAGE, PAGE))?;
        prop_assert!(pdf_stroke::page_has_stroke_segment(&exported, 1, start, end, 0.01));
    }
}
