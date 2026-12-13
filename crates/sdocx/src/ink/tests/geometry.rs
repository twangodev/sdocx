use super::stroke;
use crate::ink::{
    CoverageMesh, InkSupport, OrderedDiskReplay, PreparedGeometry, PreparedInkPen2V9, RectStamp,
    prepare_stroke,
};
use crate::{BoundingBox, Point};

#[test]
fn ordered_disk_batches_preserve_empty_events_and_terminal_suffix() {
    let source = stroke(&[(0., 1.), (2., 3.), (4., 5.)]);
    let mut paint = prepare_stroke(&source, false);
    paint.dot_radii = Some(vec![0., 1., 2.]);
    paint.ordered_disk_replay = Some(OrderedDiskReplay {
        redraw_ends: vec![0, 2],
        terminal_start: 2,
        terminal_part: 4,
    });
    let stamps = paint.ordered_disk_stamps().unwrap().unwrap();
    let batches = stamps.batches().collect::<Vec<_>>();
    assert_eq!(
        batches
            .iter()
            .map(|batch| (batch.source_sample, batch.points.len()))
            .collect::<Vec<_>>(),
        vec![(2, 0), (3, 2), (4, 1)]
    );
    assert!(
        batches
            .iter()
            .all(|batch| batch.points.len() == batch.radii.len())
    );
    assert_eq!(batches[2].radii, &[2.]);

    paint.ordered_disk_replay = Some(OrderedDiskReplay {
        redraw_ends: vec![],
        terminal_start: 0,
        terminal_part: 2,
    });
    assert_eq!(
        paint
            .ordered_disk_stamps()
            .unwrap()
            .unwrap()
            .batches()
            .next()
            .unwrap()
            .points
            .len(),
        3
    );
}

#[test]
fn ordered_disk_validation_rejects_incomplete_or_nonfinite_streams_atomically() {
    let source = stroke(&[(0., 1.), (2., 3.), (4., 5.)]);
    let mut paint = prepare_stroke(&source, false);
    paint.dot_radii = Some(vec![0., 1., 2.]);
    let valid = OrderedDiskReplay {
        redraw_ends: vec![1, 2],
        terminal_start: 2,
        terminal_part: 4,
    };
    for invalid in [
        OrderedDiskReplay {
            terminal_part: 1,
            ..valid.clone()
        },
        OrderedDiskReplay {
            redraw_ends: vec![2],
            ..valid.clone()
        },
        OrderedDiskReplay {
            redraw_ends: vec![2, 1],
            ..valid.clone()
        },
        OrderedDiskReplay {
            redraw_ends: vec![1, 3],
            ..valid.clone()
        },
        OrderedDiskReplay {
            terminal_start: 4,
            ..valid.clone()
        },
        OrderedDiskReplay {
            terminal_start: 3,
            ..valid.clone()
        },
    ] {
        paint.ordered_disk_replay = Some(invalid);
        assert!(paint.ordered_disk_stamps().is_err());
    }
    paint.ordered_disk_replay = Some(valid);
    for radii in [
        vec![1.],
        vec![0., -1., 2.],
        vec![0., f64::NAN, 2.],
        vec![0., f64::INFINITY, 2.],
    ] {
        paint.dot_radii = Some(radii);
        assert!(paint.ordered_disk_stamps().is_err());
    }
    paint.dot_radii = None;
    assert!(paint.ordered_disk_stamps().unwrap().is_none());
    paint.dot_radii = Some(vec![0., 1., 2.]);
    paint.points.to_mut()[0].x = f64::INFINITY;
    assert!(paint.ordered_disk_stamps().is_err());
}

#[test]
fn replacing_geometry_clears_old_profile_channels_and_keeps_presentation() {
    let mut source = stroke(&[(0., 1.), (2., 3.)]);
    source.pressures = vec![0.5];
    let mut paint = prepare_stroke(&source, false);
    assert!(paint.segment_widths.is_some());
    paint.dot_radii = Some(vec![1., 2.]);
    paint.dot_directions = Some(vec![Point { x: 1., y: 0. }; 2]);
    paint.fountain_v17_rgb = Some(vec![[1., 0., 0.]; 2]);
    paint.fountain_output_scale = Some(2.);
    paint.rect_stamp = Some(RectStamp {
        width: 2.,
        height: 1.,
        angle: 0.,
    });
    paint.coverage_mesh = Some(CoverageMesh {
        triangles: vec![],
        sample_ends: vec![0, 0],
        terminal_start: 0,
        terminal_end: 0,
        bounds: None,
    });
    paint.inkpen2_v9 = Some(PreparedInkPen2V9 {
        per_stamp_rgb: false,
        enhanced_antialias: false,
        records: vec![],
        sample_ends: vec![0, 0],
        color: crate::Color { r: 0, g: 0, b: 0 },
        opacity: 1.,
        bounds: BoundingBox::default(),
    });
    paint.ordered_disk_replay = Some(OrderedDiskReplay {
        redraw_ends: vec![],
        terminal_start: 0,
        terminal_part: 2,
    });
    paint.color = "#123456".into();
    paint.opacity = 0.5;
    paint.top_layer = true;
    paint.profile = Some("DefaultPen");
    paint.support = InkSupport::Reconstructed;
    let original_color_storage = paint.color.as_ptr();
    let original_width = paint.width;
    let original_bounds = paint.bounds;
    let points = vec![Point { x: 7., y: 8. }];
    let new_point_storage = points.as_ptr();
    paint.replace_geometry(PreparedGeometry::SampledPolyline {
        points,
        sample_ends: vec![0, 1],
    });
    assert_eq!(paint.points.as_ref(), &[Point { x: 7., y: 8. }]);
    assert_eq!(paint.points.as_ptr(), new_point_storage);
    assert_eq!(paint.sample_ends, Some(vec![0, 1]));
    assert!(paint.dot_radii.is_none());
    assert!(paint.dot_directions.is_none());
    assert!(paint.fountain_v17_rgb.is_none());
    assert!(paint.fountain_output_scale.is_none());
    assert!(paint.rect_stamp.is_none());
    assert!(paint.coverage_mesh.is_none());
    assert!(paint.inkpen2_v9.is_none());
    assert!(paint.ordered_disk_replay.is_none());
    assert!(paint.segment_widths.is_none());
    assert_eq!(paint.color, "#123456");
    assert_eq!(paint.color.as_ptr(), original_color_storage);
    assert_eq!(paint.width, original_width);
    assert_eq!(paint.bounds, original_bounds);
    assert_eq!(paint.opacity, 0.5);
    assert!(paint.top_layer);
    assert_eq!(paint.profile, Some("DefaultPen"));
    assert_eq!(paint.support, InkSupport::Reconstructed);
}

#[test]
fn shared_geometry_borrows_samples_and_bounds_both_sides_of_width_changes() {
    let mut input = stroke(&[(0., 0.), (5., 0.), (5., 4.)]);
    input.pressures = vec![0.2, 0.8, 1.0];
    let ink = prepare_stroke(&input, false);
    assert!(std::ptr::eq(ink.points.as_ptr(), input.points.as_ptr()));
    let widths = ink.segment_widths.as_ref().unwrap();
    let bounds = ink.bounds.unwrap();
    assert_eq!(bounds.x_min, -widths[0] / 2.0);
    assert_eq!(bounds.x_max, 5.0 + widths[1] / 2.0);
    assert_eq!(bounds.y_max, 4.0 + widths[1] / 2.0);
}

#[test]
fn empty_and_single_sample_strokes_have_explicit_bounds() {
    assert!(prepare_stroke(&stroke(&[]), false).bounds.is_none());
    assert_eq!(
        prepare_stroke(&stroke(&[(2., 3.)]), false)
            .bounds
            .unwrap()
            .x_min,
        1.5
    );
}

#[test]
fn nonfinite_source_points_do_not_expand_fallback_bounds() {
    let input = stroke(&[(f64::NAN, 1.0), (2.0, 3.0), (4.0, f64::INFINITY)]);
    assert_eq!(
        prepare_stroke(&input, false).bounds,
        Some(BoundingBox {
            x_min: 1.5,
            y_min: 2.5,
            x_max: 2.5,
            y_max: 3.5,
        })
    );
}

#[cfg(feature = "serde")]
#[test]
fn wire_geometry_omits_borrowed_samples_but_retains_generated_points_and_mapping() {
    let input = stroke(&[(0., 0.), (1., 1.)]);
    let mut ink = prepare_stroke(&input, false);
    let original = serde_json::to_value(&ink).unwrap();
    assert!(original.get("points").is_none());
    assert!(original.get("sample_ends").is_none());
    ink.replace_geometry(PreparedGeometry::SampledPolyline {
        points: vec![
            Point { x: 0., y: 0. },
            Point { x: 0.5, y: 0.25 },
            Point { x: 1., y: 1. },
        ],
        sample_ends: vec![1, 3],
    });
    let generated = serde_json::to_value(&ink).unwrap();
    assert_eq!(generated["points"].as_array().unwrap().len(), 3);
    assert_eq!(generated["sample_ends"], serde_json::json!([1, 3]));
    assert_eq!(input.points.len(), 2);
}
