use sdocx::{InkRasterCanvas, InkRasterContext, InkRasterOrigin, InkRasterProfile, Stroke};

pub(super) fn assert_scale_changes_preserve_paint(stroke: &Stroke, profile: InkRasterProfile) {
    for origin in [InkRasterOrigin::TopLeft, InkRasterOrigin::BottomLeft] {
        let initial = InkRasterContext {
            width: 256,
            height: 256,
            pixels_per_unit: 1,
            origin,
        };
        let mut canvas = InkRasterCanvas::new(initial, [30, 20, 10, 128]).unwrap();
        canvas.paint(stroke, profile).unwrap();
        for scale in [2, 1] {
            let prior = canvas.pixels().to_vec();
            canvas.set_pixels_per_unit(scale).unwrap();
            assert_eq!(canvas.pixels(), prior, "{profile:?} {origin:?} at {scale}x");
            let requested = InkRasterContext {
                pixels_per_unit: scale,
                ..initial
            };
            assert_eq!(canvas.context(), requested);
            let mut fresh = InkRasterCanvas::from_pixels(requested, prior.clone()).unwrap();
            canvas.paint(stroke, profile).unwrap();
            fresh.paint(stroke, profile).unwrap();
            assert_eq!(
                canvas.pixels(),
                fresh.pixels(),
                "{profile:?} {origin:?} at {scale}x"
            );
            assert_ne!(canvas.pixels(), prior, "{profile:?} {origin:?} at {scale}x");
        }
    }
}
