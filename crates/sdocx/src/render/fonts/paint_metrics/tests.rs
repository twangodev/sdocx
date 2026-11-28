use super::*;
use crate::fonts::{FontBook, UnicodeBuffer};

fn input(size: f32, mode: PaintMetricMode) -> PaintMetricInput {
    PaintMetricInput {
        size,
        scale_x: 1.0,
        skew_x: 0.0,
        mode,
    }
}

#[test]
fn native_fractional_hinted_glyph_keeps_its_ink_extent() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let metrics = face
        .paint_metrics(input(1712.5, PaintMetricMode::Normal))
        .unwrap();
    assert_eq!(metrics.glyph(84).unwrap().ink.right, 901.0);

    let font = FontRef::from_index(face.bytes(), face.index).unwrap();
    let outlines = font.outline_glyphs();
    let hinting = HintingInstance::new(
        &outlines,
        Size::new(1712.5),
        LocationRef::default(),
        HintingOptions {
            engine: Engine::AutoFallback,
            target: skrifa::outline::SmoothMode::Normal.into(),
        },
    )
    .unwrap();
    let mut smooth = ControlBoundsPen::new();
    outlines
        .get(GlyphId::new(84))
        .unwrap()
        .draw(DrawSettings::hinted(&hinting, false), &mut smooth)
        .unwrap();
    assert_eq!(smooth.bounding_box().unwrap().x_max.ceil(), 900.0);
}

#[test]
fn hinted_and_linear_advances_preserve_distinct_fixed_metric_domains() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let hinted = face
        .paint_metrics(input(1700.0, PaintMetricMode::Normal))
        .unwrap();
    let unhinted = face
        .paint_metrics(input(1700.0, PaintMetricMode::Unhinted))
        .unwrap();
    assert_eq!(hinted.glyph(59).unwrap().advance, 1082.0);
    assert_eq!(
        f64::from(unhinted.glyph(59).unwrap().advance),
        1081.591796875
    );
    let font = FontRef::from_index(face.bytes(), face.index).unwrap();
    let outline = font.outline_glyphs().get(GlyphId::new(59)).unwrap();
    let outline_advance = outline
        .draw(
            DrawSettings::unhinted(Size::new(1700.0), LocationRef::default()),
            &mut ControlBoundsPen::new(),
        )
        .unwrap()
        .advance_width
        .unwrap();
    assert_eq!(f64::from(outline_advance), 1081.59375);
    assert_ne!(outline_advance, unhinted.glyph(59).unwrap().advance);
    let raw = rustybuzz::Face::from_slice(face.bytes(), face.index).unwrap();
    let scaled_hmtx = f32::from(
        raw.glyph_hor_advance(rustybuzz::ttf_parser::GlyphId(59))
            .unwrap(),
    ) * 1700.0
        / f32::from(raw.as_ref().units_per_em());
    assert_ne!(scaled_hmtx, hinted.glyph(59).unwrap().advance);
}

#[test]
fn normalization_changes_backend_ink_before_rescaling() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let at = face
        .paint_metrics(input(2048.0, PaintMetricMode::Normal))
        .unwrap()
        .glyph(38)
        .unwrap();
    let above = face
        .paint_metrics(input(2049.0, PaintMetricMode::Normal))
        .unwrap()
        .glyph(38)
        .unwrap();
    assert_eq!(at.ink.left, 28.0);
    assert_eq!(above.ink.left, 0.0);
    assert_eq!(f64::from(above.ink.top), -1472.71875);
    let linear = face
        .paint_metrics(input(1700.0, PaintMetricMode::Linear))
        .unwrap()
        .glyph(38)
        .unwrap();
    let unhinted = face
        .paint_metrics(input(1700.0, PaintMetricMode::Unhinted))
        .unwrap()
        .glyph(38)
        .unwrap();
    assert_eq!(linear.advance, unhinted.advance);
    assert_eq!(linear.ink.left, 0.0);
    assert_eq!(unhinted.ink.left, 23.0);
}

#[test]
fn inkless_space_and_zero_advance_marks_remain_distinct() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let metrics = face
        .paint_metrics(input(1700.0, PaintMetricMode::Normal))
        .unwrap();
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(" ");
    let space = metrics
        .glyph(face.shape(buffer, &[]).unwrap().glyphs[0].id)
        .unwrap();
    assert!(space.advance > 0.0);
    assert_eq!(space.ink.edges().map(f32::to_bits), [0; 4]);
    let mark = metrics.glyph(434).unwrap();
    assert_eq!(mark.advance, 0.0);
    assert!(mark.ink.right > mark.ink.left);
}

#[test]
fn paint_metric_input_and_glyph_domains_fail_explicitly() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    for size in [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0,
        0.0,
        0.5,
        8_388_608.0,
    ] {
        assert!(matches!(
            face.paint_metrics(input(size, PaintMetricMode::Normal)),
            Err(PaintMetricError::InvalidSize)
        ));
    }
    for (scale_x, skew_x) in [
        (2.0, 0.0),
        (f32::NAN, 0.0),
        (1.0, f32::INFINITY),
        (1.0, f32::NAN),
    ] {
        assert!(matches!(
            face.paint_metrics(PaintMetricInput {
                scale_x,
                skew_x,
                ..input(1700.0, PaintMetricMode::Normal)
            }),
            Err(PaintMetricError::UnsupportedTransform)
        ));
    }
    let metrics = face
        .paint_metrics(input(1700.0, PaintMetricMode::Normal))
        .unwrap();
    assert!(matches!(
        metrics.glyph(u32::MAX),
        Err(PaintMetricError::InvalidGlyph { glyph_id: u32::MAX })
    ));
    assert!(matches!(
        PaintMetrics::new(&[], 0, input(1700.0, PaintMetricMode::Normal)),
        Err(PaintMetricError::InvalidFont)
    ));
    assert!(matches!(
        PaintMetrics::new(face.bytes(), 1, input(1700.0, PaintMetricMode::Normal)),
        Err(PaintMetricError::InvalidFont)
    ));
}

#[test]
fn table_presence_gates_variable_bitmap_and_varc_fonts() {
    let source = FontBook::default().resolve("Roboto", false, false).unwrap();
    for tag in [b"fvar", b"CBDT", b"VARC"] {
        let mut bytes = source.bytes().to_vec();
        let count = usize::from(u16::from_be_bytes(bytes[4..6].try_into().unwrap()));
        let (records, _) = bytes[12..12 + count * 16].as_chunks_mut::<16>();
        let record = records
            .iter_mut()
            .find(|record| &record[..4] == b"gasp")
            .unwrap();
        record[..4].copy_from_slice(tag);
        records.sort_unstable_by_key(|record| <[u8; 4]>::try_from(&record[..4]).unwrap());
        assert!(matches!(
            PaintMetrics::new(&bytes, 0, input(1700.0, PaintMetricMode::Normal)),
            Err(PaintMetricError::UnsupportedFont)
        ));
    }
}

#[test]
fn backend_ink_coordinates_have_explicit_integer_bounds() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let metrics = face
        .paint_metrics(input(1700.0, PaintMetricMode::Normal))
        .unwrap();
    for coordinates in [[-32769.0, 0.0], [32768.0, 0.0], [0.0, f32::INFINITY]] {
        use skrifa::outline::pen::OutlinePen;
        let mut pen = ControlBoundsPen::new();
        pen.move_to(coordinates[0], coordinates[1]);
        assert!(matches!(
            metrics.ink_bounds(&pen),
            Err(PaintMetricError::MetricRange)
        ));
    }
}

#[test]
fn native_v_advances_and_ink_follow_the_selected_scaler() {
    use PaintMetricMode::{Linear, Normal, Unhinted};
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    for (size, skew, mode, advance, ink) in [
        (
            0x44d48000,
            0x0,
            Normal,
            0x44874000,
            [0x41b80000, 0xc4972000, 0x4484a000, 0x0],
        ),
        (
            0x44d48000,
            0x0,
            Unhinted,
            0x448732f0,
            [0x41b80000, 0xc4972000, 0x4484a000, 0x0],
        ),
        (
            0x44d48000,
            0x0,
            Linear,
            0x448732f0,
            [0x0, 0xc498bc00, 0x4484d000, 0x0],
        ),
        (
            0x44d61000,
            0xbdfcd6de,
            Normal,
            0x448830e6,
            [0x432d0000, 0xc4984000, 0x44986000, 0x0],
        ),
        (
            0x44f84000,
            0xbe800000,
            Normal,
            0x449df1b8,
            [0x43be0000, 0xc4b08000, 0x44c70000, 0x0],
        ),
        (
            0x44f86001,
            0xbe800000,
            Normal,
            0x449e0615,
            [0x43ba4801, 0xc4b28501, 0x44c9ce01, 0x0],
        ),
        (
            0x44d60b0a,
            0xbe800000,
            Normal,
            0x44882e40,
            [0x43a38000, 0xc4984000, 0x44aba000, 0x0],
        ),
    ] {
        let metrics = face
            .paint_metrics(PaintMetricInput {
                skew_x: f32::from_bits(skew),
                ..input(f32::from_bits(size), mode)
            })
            .unwrap();
        let glyph = metrics.glyph(59).unwrap();
        assert_eq!(glyph.advance.to_bits(), advance);
        assert_eq!(glyph.ink.edges().map(f32::to_bits), ink);
    }
}

#[test]
fn tiny_skew_disables_hinting_even_when_fixed_off_diagonal_is_zero() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let metrics = face
        .paint_metrics(PaintMetricInput {
            skew_x: -1e-7,
            ..input(1700.0, PaintMetricMode::Normal)
        })
        .unwrap();
    assert!(metrics.hinting.is_none());
    assert_eq!(metrics.transform.xy, 0);
    assert_eq!(metrics.transform.xx, 65535);
    assert_ne!(metrics.glyph(59).unwrap().advance, 1082.0);
}

#[test]
fn skewed_composites_fail_explicitly_and_unskewed_composites_keep_scaling() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let font = FontRef::from_index(face.bytes(), face.index).unwrap();
    let loca = font.loca(None).unwrap();
    let glyf = font.glyf().unwrap();
    let glyph_id = (0..font
        .glyph_metrics(Size::unscaled(), LocationRef::default())
        .glyph_count())
        .find(|glyph_id| {
            matches!(
                loca.get_glyf(GlyphId::new(*glyph_id), &glyf),
                Ok(Some(Glyph::Composite(_)))
            )
        })
        .unwrap();
    let metrics = face
        .paint_metrics(PaintMetricInput {
            skew_x: -0.25,
            ..input(1700.0, PaintMetricMode::Normal)
        })
        .unwrap();
    assert!(
        matches!(metrics.glyph(glyph_id), Err(PaintMetricError::UnsupportedComposite { glyph_id: rejected }) if rejected == glyph_id)
    );
    assert!(
        face.paint_metrics(input(1700.0, PaintMetricMode::Normal))
            .unwrap()
            .glyph(glyph_id)
            .is_ok()
    );
    assert!(matches!(
        face.paint_metrics(PaintMetricInput {
            skew_x: f32::MAX,
            ..input(1700.0, PaintMetricMode::Normal)
        }),
        Err(PaintMetricError::MetricRange)
    ));
}

#[test]
fn fixed_outline_products_round_separately_before_addition() {
    let transform = FixedTransform {
        xx: 65536,
        xy: 32768,
    };
    assert_eq!(transform.point(0, -1).unwrap(), [-1, -1]);
    assert_eq!(transform.point(1, 1).unwrap(), [2, 1]);
    assert_eq!(mul_fix(-1, 32768), -1);
    assert_eq!(mul_fix(1, 32768), 1);
    let transform = FixedTransform {
        xx: 32768,
        xy: 32768,
    };
    assert_eq!(transform.point(1, 1).unwrap(), [2, 1]);
    assert_ne!(transform.point(1, 1).unwrap()[0], mul_fix(2, 32768));
}
