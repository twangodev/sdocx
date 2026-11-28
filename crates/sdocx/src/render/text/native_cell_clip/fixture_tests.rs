use super::*;

pub(in crate::render::text) struct ClipControl {
    pub name: &'static str,
    pub source_bbox: [f32; 4],
    pub run_bbox: [f32; 4],
    pub cell_origin: [f32; 2],
    pub world_clip: Option<[f32; 4]>,
    pub intersects_source: bool,
    #[cfg(feature = "pdf")]
    pub pdf_scale: f32,
    #[cfg(feature = "pdf")]
    pub pdf_bounds: Option<[f64; 4]>,
}

pub(in crate::render::text) const CONTROLS: &[ClipControl] = &[
    ClipControl {
        name: "inside",
        source_bbox: [0.0, 0.0, 30.0, 20.0],
        run_bbox: [2.0, 3.0, 12.0, 15.0],
        cell_origin: [0.0, 0.0],
        world_clip: None,
        intersects_source: false,
        #[cfg(feature = "pdf")]
        pdf_scale: 1.0,
        #[cfg(feature = "pdf")]
        pdf_bounds: None,
    },
    ClipControl {
        name: "equal-height",
        source_bbox: [0.0, 0.0, 30.0, 20.0],
        run_bbox: [2.0, 3.0, 12.0, 20.0],
        cell_origin: [0.0, 0.0],
        world_clip: None,
        intersects_source: false,
        #[cfg(feature = "pdf")]
        pdf_scale: 1.0,
        #[cfg(feature = "pdf")]
        pdf_bounds: None,
    },
    ClipControl {
        name: "above-height",
        source_bbox: [0.0, 0.0, 30.0, 20.0],
        run_bbox: [2.0, 3.0, 12.0, 20.000002],
        cell_origin: [0.0, 0.0],
        world_clip: Some([2.0, 3.0, 12.0, 20.0]),
        intersects_source: true,
        #[cfg(feature = "pdf")]
        pdf_scale: 0.75,
        #[cfg(feature = "pdf")]
        pdf_bounds: Some([1.5, 785.0, 9.0, 797.75]),
    },
    ClipControl {
        name: "overflow",
        source_bbox: [100.25, 200.75, 130.25, 220.75],
        run_bbox: [2.0, 15.0, 12.0, 25.0],
        cell_origin: [100.25, 200.75],
        world_clip: Some([102.25, 215.75, 112.25, 220.75]),
        intersects_source: true,
        #[cfg(feature = "pdf")]
        pdf_scale: 1.0,
        #[cfg(feature = "pdf")]
        pdf_bounds: Some([102.25, 579.25, 112.25, 584.25]),
    },
    ClipControl {
        name: "outside-horizontal",
        source_bbox: [0.0, 0.0, 30.0, 20.0],
        run_bbox: [40.0, 15.0, 50.0, 25.0],
        cell_origin: [0.0, 0.0],
        world_clip: Some([40.0, 15.0, 50.0, 25.0]),
        intersects_source: false,
        #[cfg(feature = "pdf")]
        pdf_scale: 0.75,
        #[cfg(feature = "pdf")]
        pdf_bounds: Some([30.0, 781.25, 37.5, 788.75]),
    },
    ClipControl {
        name: "zero-width",
        source_bbox: [0.0, 0.0, 30.0, 20.0],
        run_bbox: [2.0, 15.0, 2.0, 25.0],
        cell_origin: [0.0, 0.0],
        world_clip: Some([2.0, 15.0, 2.0, 20.0]),
        intersects_source: true,
        #[cfg(feature = "pdf")]
        pdf_scale: 1.0,
        #[cfg(feature = "pdf")]
        pdf_bounds: None,
    },
];

#[test]
fn conditional_cell_clip_matches_native_writer_boundaries() {
    for case in CONTROLS {
        let context = NativeCellTextClipContext::new(case.source_bbox, case.cell_origin).unwrap();
        let expected = case
            .world_clip
            .map_or(NativeCellRunClip::Unclipped, |world_rect| {
                NativeCellRunClip::Clipped {
                    world_rect,
                    intersects_source: case.intersects_source,
                }
            });
        assert_eq!(
            context.decide(case.run_bbox).unwrap(),
            expected,
            "{}",
            case.name
        );
    }
}

#[test]
fn cached_cell_run_at_the_height_boundary_preserves_native_intersection() {
    let run = [13.456_093, 0.0, 66.543_91, 22.95];
    for (source, expected) in [
        ([0.0, 0.0, 100.0, 22.95], NativeCellRunClip::Unclipped),
        (
            [0.0, 0.0, 100.0, f32::from_bits(22.95_f32.to_bits() - 1)],
            NativeCellRunClip::Clipped {
                world_rect: [12.456_093, 0.0, 65.543_91, 21.95],
                intersects_source: true,
            },
        ),
        (
            [1000.0, 1000.0, 1100.0, 1001.0],
            NativeCellRunClip::Clipped {
                world_rect: [12.456_093, -1.0, 65.543_91, 21.95],
                intersects_source: false,
            },
        ),
    ] {
        let context = NativeCellTextClipContext::new(source, [-1.0, -1.0]).unwrap();
        assert_eq!(context.decide(run).unwrap(), expected);
    }
}
