#![cfg(all(feature = "render", feature = "serde"))]

#[path = "helpers/pencil2_receipt.rs"]
mod pencil2_receipt;

use pencil2_receipt::{canvas_context as context, stroke_from_receipt as stroke};
use sdocx::{
    InkRasterCanvas, InkRasterContext, InkRasterError, InkRasterInverseScale, InkRasterOrigin,
};

#[test]
fn grain_offsets_are_per_submission_and_atomic() {
    let source = stroke("channel_baseline", 0x80336699);
    for origin in [InkRasterOrigin::BottomLeft, InkRasterOrigin::TopLeft] {
        let make = || InkRasterCanvas::new(context(origin, 1), [0; 4]).unwrap();
        let mut old = make();
        let mut zero = make();
        old.paint_pencil2_translated(&source, InkRasterInverseScale::One, [6., 9.])
            .unwrap();
        zero.paint_pencil2_with_grain_offset(
            &source,
            InkRasterInverseScale::One,
            [6., 9.],
            [0., 0.],
        )
        .unwrap();
        assert_eq!(old.pixels(), zero.pixels());
        for offset in [[6., 9.], [-7.25, 4.5], [0.125, -9.75]] {
            let mut candidate = make();
            candidate
                .paint_pencil2_with_grain_offset(
                    &source,
                    InkRasterInverseScale::One,
                    [6., 9.],
                    offset,
                )
                .unwrap();
            assert_ne!(candidate.pixels(), zero.pixels(), "{origin:?} {offset:?}");
            let mut repeated = make();
            repeated
                .paint_pencil2_with_grain_offset(
                    &source,
                    InkRasterInverseScale::One,
                    [6., 9.],
                    offset,
                )
                .unwrap();
            repeated
                .paint_pencil2_translated(&source, InkRasterInverseScale::One, [6., 9.])
                .unwrap();
            candidate
                .paint_pencil2_with_grain_offset(
                    &source,
                    InkRasterInverseScale::One,
                    [6., 9.],
                    [0., 0.],
                )
                .unwrap();
            assert_eq!(candidate.pixels(), repeated.pixels());
        }
        let before = zero.pixels().to_vec();
        for offset in [
            [f32::NAN, 0.],
            [0., f32::INFINITY],
            [16_384.5, 0.],
            [0., -16_384.5],
        ] {
            assert!(matches!(
                zero.paint_pencil2_with_grain_offset(
                    &source,
                    InkRasterInverseScale::One,
                    [0., 0.],
                    offset
                ),
                Err(InkRasterError::InvalidContext)
            ));
            assert_eq!(zero.pixels(), before);
        }
        let mut expensive = source.clone();
        expensive.points.last_mut().unwrap().x = 100_000.;
        assert!(matches!(
            zero.paint_pencil2_with_grain_offset(
                &expensive,
                InkRasterInverseScale::One,
                [0., 0.],
                [6., 9.]
            ),
            Err(InkRasterError::WorkLimit)
        ));
        assert_eq!(zero.pixels(), before);
        let mut reference = make();
        reference
            .paint_pencil2_translated(&source, InkRasterInverseScale::One, [6., 9.])
            .unwrap();
        reference
            .paint_pencil2_with_grain_offset(
                &source,
                InkRasterInverseScale::One,
                [0., 0.],
                [6., 9.],
            )
            .unwrap();
        zero.paint_pencil2_with_grain_offset(
            &source,
            InkRasterInverseScale::One,
            [0., 0.],
            [6., 9.],
        )
        .unwrap();
        assert_eq!(zero.pixels(), reference.pixels());
    }
}

#[test]
fn rejected_offsets_do_not_consume_submission_budget() {
    let source = stroke("channel_baseline", 0x80336699);
    let mut canvas = InkRasterCanvas::new(
        InkRasterContext {
            width: 1,
            height: 1,
            ..context(InkRasterOrigin::BottomLeft, 1)
        },
        [0; 4],
    )
    .unwrap();
    assert!(matches!(
        canvas.paint_pencil2_with_grain_offset(
            &source,
            InkRasterInverseScale::One,
            [0., 0.],
            [f32::NAN, 0.]
        ),
        Err(InkRasterError::InvalidContext)
    ));
    let mut bad = source.clone();
    bad.points.last_mut().unwrap().x = 100_000.;
    assert!(matches!(
        canvas.paint_pencil2_with_grain_offset(
            &bad,
            InkRasterInverseScale::One,
            [0., 0.],
            [6., 9.]
        ),
        Err(InkRasterError::WorkLimit)
    ));
    for _ in 0..256 {
        canvas
            .paint_pencil2_with_grain_offset(
                &source,
                InkRasterInverseScale::One,
                [0., 0.],
                [6., 9.],
            )
            .unwrap();
    }
    let before = canvas.pixels().to_vec();
    assert!(matches!(
        canvas.paint_pencil2_with_grain_offset(
            &source,
            InkRasterInverseScale::One,
            [0., 0.],
            [6., 9.]
        ),
        Err(InkRasterError::WorkLimit)
    ));
    assert_eq!(canvas.pixels(), before);
}
