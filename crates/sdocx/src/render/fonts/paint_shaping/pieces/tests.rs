use super::*;
use crate::render::fonts::{FontBook, PaintMetricError, PaintMetricMode};

#[test]
fn high_scale_kerning_matches_native_positions() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let mut shaper = face
        .paint_shaper(PaintMetricInput {
            size: 2300.0,
            ..paint()
        })
        .unwrap();
    let itemization = PaintItemization::new("AV", 0..2).unwrap();
    let piece = shaper
        .shape_text(PaintTextRequest::new(
            &itemization,
            PaintShapeDirection::LeftToRight,
        ))
        .unwrap();
    let layout = piece.layout();
    assert_eq!(
        layout
            .glyphs()
            .iter()
            .map(|g| (g.id, g.owner_utf16))
            .collect::<Vec<_>>(),
        [(38, 0), (59, 1)]
    );
    assert_eq!(
        layout
            .glyphs()
            .iter()
            .map(|g| g.full_position[0].to_bits())
            .collect::<Vec<_>>(),
        [0x0, 0x44af55e0]
    );
    assert_eq!(layout.total_advance().to_bits(), 0x45332030);
}

#[test]
fn rtl_runs_preserve_native_chunk_order_and_negative_spacing() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let mut shaper = face
        .paint_shaper(PaintMetricInput {
            size: 1712.5,
            ..paint()
        })
        .unwrap();
    let itemization = PaintItemization::new("😀AVΑΒАВ🙂", 2..8).unwrap();
    let mut request = PaintTextRequest::new(&itemization, PaintShapeDirection::RightToLeft);
    request.letter_spacing = -0.04;
    let piece = shaper.shape_text(request).unwrap();
    let layout = piece.layout();
    assert_eq!(
        layout
            .glyphs()
            .iter()
            .map(|g| (g.id, g.owner_utf16))
            .collect::<Vec<_>>(),
        [(59, 1), (38, 0), (2554, 3), (2553, 2), (2594, 5), (2593, 4)]
    );
    assert_eq!(
        layout
            .glyphs()
            .iter()
            .map(|g| g.full_position[0].to_bits())
            .collect::<Vec<_>>(),
        [
            0xc2090000, 0x44672240, 0x44f6a120, 0x4539a890, 0x457b3090, 0x459cc448
        ]
    );
    assert_eq!(layout.total_advance().to_bits(), 0x45be9a48);
}

#[test]
fn combining_marks_share_absolute_logical_owner_after_a_surrogate_pair() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let mut shaper = face
        .paint_shaper(PaintMetricInput {
            size: 1712.5,
            ..paint()
        })
        .unwrap();
    let itemization = PaintItemization::new("😀x̧́y😀", 2..6).unwrap();
    let piece = shaper
        .shape_text(PaintTextRequest::new(
            &itemization,
            PaintShapeDirection::LeftToRight,
        ))
        .unwrap();
    let geometry = piece.entry_geometry();
    assert_eq!(
        geometry
            .glyphs()
            .iter()
            .map(|g| (g.id(), g.owner_utf16()))
            .collect::<Vec<_>>(),
        [(93, 2), (472, 2), (434, 2), (94, 5)]
    );
    assert_eq!(
        geometry
            .entries()
            .iter()
            .map(|entry| entry.advance().to_bits())
            .collect::<Vec<_>>(),
        [0x4107d70a, 0x0, 0x0, 0x4101c28f]
    );
    assert_eq!(
        geometry.glyphs()[1].position().map(f32::to_bits),
        [0x41159385, 0xbdab47ae]
    );
    assert_eq!(
        geometry.glyphs()[1].ink_bounds().map(f32::to_bits),
        [0x408a770a, 0xbe2b47ae, 0x40ddaa3d, 0x405e4147]
    );
}

#[test]
fn fractional_skew_preserves_native_mark_offsets() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let mut shaper = face
        .paint_shaper(PaintMetricInput {
            size: 1712.5,
            skew_x: f32::from_bits(0xbc0000f5),
            ..paint()
        })
        .unwrap();
    let itemization = PaintItemization::new("AVx̧́y", 0..6).unwrap();
    let piece = shaper
        .shape_text(PaintTextRequest::new(
            &itemization,
            PaintShapeDirection::LeftToRight,
        ))
        .unwrap();
    let layout = piece.layout();
    assert_eq!(
        layout.glyphs()[3].owner_position.map(f32::to_bits),
        [0x4469baae, 0xc105d000]
    );
    assert_eq!(
        layout.glyphs()[3].ink_bounds.map(f32::to_bits),
        [0xc3fbe5a3, 0xc105d000, 0xc372cb46, 0x43b1d180]
    );
    assert_eq!(layout.total_advance().to_bits(), 0x456d0db0);
}

#[test]
fn feature_profile_preserves_native_script_and_spacing_thresholds() {
    for script in [*b"Latn", *b"Grek", *b"Cyrl", *b"Zyyy"] {
        for sign in [-1.0, 1.0] {
            let below = 0.03_f32 * sign;
            let above = f32::from_bits(0.03_f32.to_bits() + 1) * sign;
            assert_eq!(
                PaintFeatureProfile::for_script(script, below).unwrap(),
                if script == *b"Latn" {
                    PaintFeatureProfile::DisableLigatures
                } else {
                    PaintFeatureProfile::Default
                }
            );
            assert_eq!(
                PaintFeatureProfile::for_script(script, above).unwrap(),
                PaintFeatureProfile::DisableLigatures
            );
        }
    }
    assert!(matches!(
        PaintFeatureProfile::for_script(*b"Latn", f32::NAN),
        Err(PaintPieceError::Layout(PaintLayoutError::NonFinitePaint))
    ));
}

fn paint() -> PaintMetricInput {
    PaintMetricInput {
        size: 1700.0,
        scale_x: 1.0,
        skew_x: 0.0,
        mode: PaintMetricMode::Normal,
    }
}

#[test]
fn factory_rejects_invalid_spacing_features_and_excessive_chunk_work_before_shaping() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let mut shaper = face.paint_shaper(paint()).unwrap();
    let itemization = PaintItemization::new("AV", 0..2).unwrap();
    let mut request = PaintTextRequest::new(&itemization, PaintShapeDirection::LeftToRight);
    request.word_spacing = 1.0;
    assert!(matches!(
        shaper.shape_text(request),
        Err(PaintPieceError::Layout(PaintLayoutError::UnsupportedPaint))
    ));
    request.word_spacing = 0.0;
    request.letter_spacing = f32::INFINITY;
    assert!(matches!(
        shaper.shape_text(request),
        Err(PaintPieceError::Layout(PaintLayoutError::NonFinitePaint))
    ));
    request.letter_spacing = 0.0;
    let features = [PaintShapeFeature {
        tag: *b"liga",
        value: 1,
        start: 0,
        end: u32::MAX,
    }; MAX_FEATURES - 1];
    request.features = &features;
    assert!(matches!(
        shaper.shape_text(request),
        Err(PaintPieceError::InputBudget)
    ));
    let invalid = [PaintShapeFeature {
        tag: *b"liga",
        value: 1,
        start: 2,
        end: 1,
    }];
    request.features = &invalid;
    assert!(matches!(
        shaper.shape_text(request),
        Err(PaintPieceError::Shape(PaintShapeError::InvalidProperties))
    ));
    let source = "AΑ".repeat(MAX_PIECE_CHUNKS / 2 + 1);
    let excessive =
        PaintItemization::new(&source, 0..source.encode_utf16().count() as u32).unwrap();
    assert!(matches!(
        shaper.shape_text(PaintTextRequest::new(
            &excessive,
            PaintShapeDirection::LeftToRight
        )),
        Err(PaintPieceError::InputBudget)
    ));
    assert!(shaper.cache.is_empty());
    assert!(shaper.last_source.is_none());
    let empty = PaintItemization::new("AV", 1..1).unwrap();
    assert!(matches!(
        shaper.shape_text(PaintTextRequest::new(
            &empty,
            PaintShapeDirection::LeftToRight
        )),
        Err(PaintPieceError::Layout(PaintLayoutError::InvalidRange))
    ));
    assert_eq!(
        shaper
            .shape_text(PaintTextRequest::new(
                &itemization,
                PaintShapeDirection::LeftToRight
            ))
            .unwrap()
            .shaped_runs()
            .len(),
        1
    );
}

#[test]
fn factory_preserves_explicit_unsupported_native_metrics_and_shaper_reuse() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let mut shaper = face
        .paint_shaper(PaintMetricInput {
            skew_x: -0.25,
            ..paint()
        })
        .unwrap();
    let composite = PaintItemization::new("Α", 0..1).unwrap();
    assert!(matches!(
        shaper.shape_text(PaintTextRequest::new(
            &composite,
            PaintShapeDirection::LeftToRight
        )),
        Err(PaintPieceError::Shape(PaintShapeError::Metrics(
            PaintMetricError::UnsupportedComposite { .. }
        )))
    ));
    let simple = PaintItemization::new("AV", 0..2).unwrap();
    let piece = shaper
        .shape_text(PaintTextRequest::new(
            &simple,
            PaintShapeDirection::LeftToRight,
        ))
        .unwrap();
    assert_eq!(piece.entry_geometry().entries().len(), 2);
    assert_eq!(piece.shaped_runs()[0].paint(), piece.paint());
}

#[test]
fn factory_keeps_unverified_scripts_as_typed_failures() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let mut shaper = face.paint_shaper(paint()).unwrap();
    let itemization = PaintItemization::new("ع", 0..1).unwrap();
    assert!(matches!(
        shaper.shape_text(PaintTextRequest::new(
            &itemization,
            PaintShapeDirection::RightToLeft
        )),
        Err(PaintPieceError::Shape(
            PaintShapeError::UnsupportedPositioningDomain
        ))
    ));
    assert!(shaper.cache.is_empty());
}
