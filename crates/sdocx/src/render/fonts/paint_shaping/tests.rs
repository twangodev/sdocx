use super::*;
use crate::render::fonts::{FontBook, PaintInkBounds, PaintMetricMode, ResolvedFace};

fn face() -> ResolvedFace {
    FontBook::default().resolve("Roboto", false, false).unwrap()
}

fn domain() -> PositioningDomain {
    let face = face();
    let font = FontRef::from_index(face.bytes(), face.index).unwrap();
    PositioningDomain::new(&font, PaintShapeScale::new(paint()).unwrap(), None).unwrap()
}

fn paint() -> PaintMetricInput {
    PaintMetricInput {
        size: 1700.0,
        scale_x: 1.0,
        skew_x: 0.0,
        mode: PaintMetricMode::Normal,
    }
}

fn simple_request<'a>(source: &'a str, infos: &'a [PaintSourceInfo]) -> PaintShapeRequest<'a> {
    PaintShapeRequest {
        source,
        infos,
        direction: PaintShapeDirection::LeftToRight,
        script: *b"Latn",
        language: None,
        flags: 0,
        cluster_level: PaintShapeClusterLevel::MonotoneGraphemes,
        pre_context: "",
        post_context: "",
        features: &[],
    }
}

fn infos(source: &str) -> Vec<PaintSourceInfo> {
    let mut owner_utf16 = 0;
    source
        .chars()
        .map(|character| {
            let info = PaintSourceInfo {
                character,
                owner_utf16,
            };
            owner_utf16 += character.len_utf16() as u32;
            info
        })
        .collect()
}

#[test]
fn scalar_and_vector_callback_rounding_are_distinct_and_cached() {
    let mut measure_count = 0;
    let mut measure = |_| {
        measure_count += 1;
        Ok(PaintGlyphMetrics {
            advance: 1.0 + 1.0 / 512.0,
            ink: PaintInkBounds::default(),
        })
    };
    let mut cache = HashMap::new();
    let mut callbacks = PaintCallbacks {
        measure: &mut measure,
        cache: &mut cache,
        error: None,
        advance_limit: u32::MAX,
        domain: &domain(),
    };
    let glyph = GlyphId::new(36);
    assert_eq!(callbacks.advance(glyph, true), 257);
    assert_eq!(callbacks.advance(glyph, false), 256);
    assert_eq!(callbacks.advance(glyph, true), 257);
    assert!(callbacks.error.is_none());
    assert_eq!(measure_count, 1);
}

#[test]
fn callback_errors_are_returned_after_shaping_without_silent_metric_fallback() {
    let face = face();
    let font = FontRef::from_index(face.bytes(), face.index).unwrap();
    let data = ShaperData::new(&font);
    let domain =
        PositioningDomain::new(&font, PaintShapeScale::new(paint()).unwrap(), None).unwrap();
    let source_infos = infos("AV");
    let request = simple_request("AV", &source_infos);
    let mut cache = HashMap::new();
    let error = shape_with_metrics(
        (&font, &data),
        request,
        &mut cache,
        &mut |_| Err(PaintMetricError::InvalidGlyph { glyph_id: 36 }.into()),
        &domain,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        PaintShapeError::Metrics(PaintMetricError::InvalidGlyph { glyph_id: 36 })
    ));
    let error = shape_with_metrics(
        (&font, &data),
        request,
        &mut cache,
        &mut |_| {
            Ok(PaintGlyphMetrics {
                advance: f32::NAN,
                ink: PaintInkBounds::default(),
            })
        },
        &domain,
    )
    .unwrap_err();
    assert!(matches!(error, PaintShapeError::AdvanceRange));
}

#[test]
fn utf16_source_validation_rejects_bytes_surrogate_interiors_and_missing_scalars() {
    let face = face();
    let mut shaper = face.paint_shaper(paint()).unwrap();
    let source = "A😀x";
    let valid = infos(source);
    assert_eq!(
        valid
            .iter()
            .map(|info| info.owner_utf16)
            .collect::<Vec<_>>(),
        [0, 1, 3]
    );
    assert!(shaper.shape(simple_request(source, &valid)).is_ok());
    let middle = shaper.shape(simple_request(source, &valid[1..2])).unwrap();
    assert_eq!(middle.source_utf16_length(), 4);
    assert_eq!(middle.source_range_utf16(), 1..3);

    for invalid in [
        vec![valid[0], valid[2]],
        vec![
            valid[0],
            PaintSourceInfo {
                owner_utf16: 2,
                ..valid[1]
            },
        ],
        vec![
            valid[0],
            valid[1],
            PaintSourceInfo {
                owner_utf16: 5,
                ..valid[2]
            },
        ],
        vec![PaintSourceInfo {
            character: 'B',
            ..valid[0]
        }],
    ] {
        assert!(matches!(
            shaper.shape(simple_request(source, &invalid)),
            Err(PaintShapeError::InvalidSource)
        ));
    }
}

#[test]
fn properties_budgets_and_scale_domain_are_checked() {
    let face = face();
    let mut shaper = face.paint_shaper(paint()).unwrap();
    let source_infos = infos("AV");
    let request = simple_request("AV", &source_infos);
    assert!(matches!(
        shaper.shape(PaintShapeRequest {
            flags: 0x100,
            ..request
        }),
        Err(PaintShapeError::InvalidProperties)
    ));
    assert!(matches!(
        shaper.shape(PaintShapeRequest {
            pre_context: "abcdef",
            ..request
        }),
        Err(PaintShapeError::InputBudget)
    ));
    assert!(matches!(
        shaper.shape(PaintShapeRequest {
            language: Some(""),
            ..request
        }),
        Err(PaintShapeError::InvalidProperties)
    ));
    let invalid_features = [PaintShapeFeature {
        tag: *b"kern",
        value: 1,
        start: 2,
        end: 1,
    }];
    assert!(matches!(
        shaper.shape(PaintShapeRequest {
            features: &invalid_features,
            ..request
        }),
        Err(PaintShapeError::InvalidProperties)
    ));
    let oversized = "A".repeat(MAX_SOURCE_UTF16 + 1);
    assert!(matches!(
        shaper.shape(PaintShapeRequest {
            source: &oversized,
            ..request
        }),
        Err(PaintShapeError::InputBudget)
    ));
    for size in [f32::NAN, f32::INFINITY, 0.0, -1.0, 8_388_608.0] {
        assert!(matches!(
            PaintShapeScale::new(PaintMetricInput { size, ..paint() }),
            Err(PaintShapeError::InvalidScale)
        ));
    }
}

#[test]
fn repeated_shape_calls_reuse_each_paint_metric_without_changing_positions() {
    let face = face();
    let font = FontRef::from_index(face.bytes(), face.index).unwrap();
    let data = ShaperData::new(&font);
    let domain =
        PositioningDomain::new(&font, PaintShapeScale::new(paint()).unwrap(), None).unwrap();
    let metrics = face.paint_metrics(paint()).unwrap();
    let source_infos = infos("AVAV");
    let mut measured = Vec::new();
    let mut cache = HashMap::new();
    let mut measure = |glyph| {
        measured.push(glyph);
        metrics.glyph(glyph).map_err(Into::into)
    };
    let mut shape = || {
        shape_with_metrics(
            (&font, &data),
            simple_request("AVAV", &source_infos),
            &mut cache,
            &mut measure,
            &domain,
        )
        .unwrap()
    };
    let first = shape();
    let second = shape();
    assert_eq!(first, second);
    assert_eq!(measured, [38, 59]);
}

#[test]
fn unverified_parent_extents_fail_explicitly_when_fallback_marks_need_them() {
    let face = face();
    let mut bytes = face.bytes().to_vec();
    let count = usize::from(u16::from_be_bytes(bytes[4..6].try_into().unwrap()));
    let record = bytes[12..12 + count * 16]
        .as_chunks_mut::<16>()
        .0
        .iter_mut()
        .find(|record| &record[..4] == b"GPOS")
        .unwrap();
    record[..4].copy_from_slice(b"ZZZZ");
    let mut shaper = PaintShaper::new(&bytes, face.index, paint()).unwrap();
    let source = "x\u{327}\u{301}";
    let source_infos = infos(source);
    assert!(matches!(
        shaper.shape(simple_request(source, &source_infos)),
        Err(PaintShapeError::UnsupportedCallback("glyph extents"))
    ));
}

#[test]
fn glyph_expansion_budget_returns_a_typed_error_and_preserves_shaper_reuse() {
    let bytes = harfrust::shaping_expansion_test_font(false);
    let mut shaper = PaintShaper::new(&bytes, 0, paint()).unwrap();
    let source = "A".repeat(300);
    let source_infos = infos(&source);
    assert!(matches!(
        shaper.shape(simple_request(&source, &source_infos)),
        Err(PaintShapeError::ShapingBudget)
    ));
    let source_infos = infos("B");
    let run = shaper.shape(simple_request("B", &source_infos)).unwrap();
    assert_eq!(run.glyphs().len(), 1);
    assert!(run.glyphs().iter().all(|glyph| glyph.owner_utf16 == 0));
    assert_eq!(run.source_utf16_length(), 1);
    assert_eq!(run.source_range_utf16(), 0..1);
    assert_eq!(run.script(), *b"Latn");
    assert_eq!(run.paint(), paint());
    assert_eq!(run.scale(), shaper.scale());
    assert_eq!(run.direction(), PaintShapeDirection::LeftToRight);
}

#[test]
fn scalar_callback_keeps_native_negative_conversion_order() {
    let mut cache = HashMap::new();
    let mut measure = |_| {
        Ok(PaintGlyphMetrics {
            advance: -1.0,
            ink: PaintInkBounds::default(),
        })
    };
    let mut callbacks = PaintCallbacks {
        measure: &mut measure,
        cache: &mut cache,
        error: None,
        advance_limit: u32::MAX,
        domain: &domain(),
    };
    let glyph = GlyphId::new(38);
    assert_eq!(callbacks.advance(glyph, true), -255);
    assert_eq!(callbacks.advance(glyph, false), -256);
}

#[test]
fn measured_callback_advances_cannot_escape_the_font_positioning_bound() {
    let face = face();
    let font = FontRef::from_index(face.bytes(), face.index).unwrap();
    let data = ShaperData::new(&font);
    let domain =
        PositioningDomain::new(&font, PaintShapeScale::new(paint()).unwrap(), None).unwrap();
    let source_infos = infos("AV");
    let advance = 5_000_000.0;
    let mut cache = HashMap::new();
    let error = shape_with_metrics(
        (&font, &data),
        simple_request("AV", &source_infos),
        &mut cache,
        &mut |_| {
            Ok(PaintGlyphMetrics {
                advance,
                ink: PaintInkBounds::default(),
            })
        },
        &domain,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        PaintShapeError::UnsupportedPositioningDomain
    ));
}

#[test]
fn stitched_runs_require_semantically_identical_sources_fonts_and_paint() {
    use crate::render::fonts::{PaintLayout, PaintLayoutError};

    let face = face();
    let mut shaper = face.paint_shaper(paint()).unwrap();
    let source = String::from("AV");
    let first_infos = [PaintSourceInfo {
        character: 'A',
        owner_utf16: 0,
    }];
    let last_infos = [PaintSourceInfo {
        character: 'V',
        owner_utf16: 1,
    }];
    let first = shaper.shape(simple_request(&source, &first_infos)).unwrap();
    let same_text = String::from("AV");
    let last = shaper
        .shape(simple_request(&same_text, &last_infos))
        .unwrap();
    assert!(Arc::ptr_eq(&first.source, &last.source));
    let layout = PaintLayout::from_runs(&[&first, &last], 0.0, 0.0).unwrap();
    assert_eq!(
        PaintLayout::from_runs(&[&last, &first], 0.0, 0.0).unwrap_err(),
        PaintLayoutError::UnsupportedChunks
    );
    assert_eq!(layout.source(), "AV");
    assert_eq!(layout.source_range_utf16(), 0..2);

    let mut independent = face.paint_shaper(paint()).unwrap();
    let independent_last = independent
        .shape(simple_request(&same_text, &last_infos))
        .unwrap();
    assert!(!Arc::ptr_eq(&first.source, &independent_last.source));
    assert_eq!(
        PaintLayout::from_runs(&[&first, &independent_last], 0.0, 0.0).unwrap(),
        layout
    );

    let different_infos = [PaintSourceInfo {
        character: 'B',
        owner_utf16: 1,
    }];
    let different_source = shaper
        .shape(simple_request("AB", &different_infos))
        .unwrap();
    assert_eq!(
        PaintLayout::from_runs(&[&first, &different_source], 0.0, 0.0).unwrap_err(),
        PaintLayoutError::IncompatibleChunks
    );

    let mut font_bytes = face.bytes().to_vec();
    font_bytes.push(0);
    let mut different_font = PaintShaper::new(&font_bytes, face.index, paint()).unwrap();
    let font_last = different_font
        .shape(simple_request("AV", &last_infos))
        .unwrap();
    assert_eq!(
        PaintLayout::from_runs(&[&first, &font_last], 0.0, 0.0).unwrap_err(),
        PaintLayoutError::IncompatibleChunks
    );

    let mut different_paint = face
        .paint_shaper(PaintMetricInput {
            size: 1600.0,
            ..paint()
        })
        .unwrap();
    let paint_last = different_paint
        .shape(simple_request("AV", &last_infos))
        .unwrap();
    assert_eq!(
        PaintLayout::from_runs(&[&first, &paint_last], 0.0, 0.0).unwrap_err(),
        PaintLayoutError::IncompatibleChunks
    );
    assert_eq!(
        PaintLayout::from_runs(&[&first, &first], 0.0, 0.0).unwrap_err(),
        PaintLayoutError::UnsupportedChunks
    );
}

proptest::proptest! {
    #[test]
    fn admitted_paint_sizes_have_positive_shaping_scales(size in super::super::paint_metrics::SUPPORTED_SIZE) {
        let scale = PaintShapeScale::new(PaintMetricInput { size, ..paint() }).unwrap();
        proptest::prop_assert!(scale.x > 0 && scale.y > 0);
    }
}
