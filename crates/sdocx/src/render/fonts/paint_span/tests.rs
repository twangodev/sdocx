use super::*;

#[test]
fn native_style_bits_keep_underline_fake_bold_and_skew_independent() {
    for (flags, underline, fake_bold, skew, packed) in [
        (0, false, false, 0.0, 0x20000),
        (1, true, false, 0.0, 0x20000),
        (2, false, true, 0.0, 0x20020),
        (4, false, false, -0.25, 0x20000),
        (7, true, true, -0.25, 0x20020),
        (0xc0, false, false, 0.0, 0x20000),
    ] {
        let profile = PaintSpanProfile::new(17.125, flags).unwrap();
        assert_eq!(profile.size(), 1712.5);
        assert_eq!(profile.scale_x(), 1.0);
        assert_eq!(profile.skew_x(), skew);
        assert_eq!(profile.fake_bold(), fake_bold);
        assert_eq!(profile.underline(), underline);
        assert_eq!(profile.packed_flags(), packed);
        if fake_bold {
            assert_eq!(
                profile.metric_input(),
                Err(PaintSpanError::UnsupportedFakeBold)
            );
        } else {
            let metrics = profile.metric_input().unwrap();
            assert_eq!(metrics.size, 1712.5);
            assert_eq!(metrics.skew_x, skew);
            assert_eq!(metrics.mode, PaintMetricMode::Normal);
        }
    }
}

#[test]
fn source_size_rounding_precedes_native_metric_validation() {
    for source_size in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            PaintSpanProfile::new(source_size, 0),
            Err(PaintSpanError::InvalidSourceSize)
        );
    }
    assert_eq!(
        PaintSpanProfile::new(f32::MAX, 0),
        Err(PaintSpanError::NonFinitePaintSize)
    );
    for source_size in [0.000001, 0.005, 100_000.0] {
        let actual = PaintSpanProfile::new(source_size, 0).unwrap();
        assert_eq!(
            actual.metric_input(),
            Err(PaintSpanError::UnsupportedPaintSize)
        );
    }
    assert_eq!(PaintSpanProfile::new(0.01, 0).unwrap().size(), 1.0);
}
