//! Native-compatible stroke query admission for bounded PDF-paper export.
//!
//! The production paper planner uses this for
//! ordinary saved strokes with retained source metadata and unrotated sample geometry.

use crate::{BoundingBox, Stroke};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StrokeAdmission {
    Admit,
    Reject,
    Unsupported(UnsupportedReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UnsupportedReason {
    MissingSavedMetadata,
    MismatchedBoundingBox,
    RotatedStroke,
    InvalidGeometry,
    NegativePenSize,
}

/// Reproduces the verified ordinary `ObjectStroke::getSelectionRect` and partial-sample
/// admission path. Query bounds and all native geometry are interpreted as f32.
pub(super) fn admit_stroke(stroke: &Stroke, query: [f32; 4]) -> StrokeAdmission {
    let Some(rendering) = stroke.rendering.as_ref() else {
        return StrokeAdmission::Unsupported(UnsupportedReason::MissingSavedMetadata);
    };
    let Some(metadata) = rendering.metadata.as_deref() else {
        return StrokeAdmission::Unsupported(UnsupportedReason::MissingSavedMetadata);
    };
    let Some(source_bbox) = rect_from_bbox(metadata.bbox) else {
        return StrokeAdmission::Unsupported(UnsupportedReason::InvalidGeometry);
    };
    let Some(decoded_bbox) = rect_from_bbox(stroke.bbox) else {
        return StrokeAdmission::Unsupported(UnsupportedReason::InvalidGeometry);
    };
    if source_bbox.map(f32::to_bits) != decoded_bbox.map(f32::to_bits) {
        return StrokeAdmission::Unsupported(UnsupportedReason::MismatchedBoundingBox);
    }
    if metadata
        .rotation_degrees
        .is_some_and(|rotation| !rotation.is_finite() || rotation != 0.0)
    {
        return StrokeAdmission::Unsupported(UnsupportedReason::RotatedStroke);
    }

    let raw_size = rendering.style.pen_size.unwrap_or(0.0);
    if !raw_size.is_finite() || raw_size < 0.0 {
        return StrokeAdmission::Unsupported(UnsupportedReason::NegativePenSize);
    }
    let half_size = raw_size * 0.5;
    if !half_size.is_finite() {
        return StrokeAdmission::Unsupported(UnsupportedReason::InvalidGeometry);
    }

    let Some(selection) = native_selection_rect(source_bbox, half_size) else {
        return StrokeAdmission::Unsupported(UnsupportedReason::InvalidGeometry);
    };
    if !valid_rect(query) {
        return StrokeAdmission::Unsupported(UnsupportedReason::InvalidGeometry);
    }

    let points = stroke
        .points
        .iter()
        .map(|point| [point.x as f32, point.y as f32])
        .collect::<Vec<_>>();
    if points.iter().flatten().any(|value| !value.is_finite()) {
        return StrokeAdmission::Unsupported(UnsupportedReason::InvalidGeometry);
    }
    let Some(segment_rects) = points
        .windows(2)
        .map(|segment| expanded_segment(segment[0], segment[1], half_size))
        .collect::<Option<Vec<_>>>()
    else {
        return StrokeAdmission::Unsupported(UnsupportedReason::InvalidGeometry);
    };

    // IsIntersect admits a query that fully contains the selection rectangle, including
    // equality. Partial intersections use strict overlap plus sample-segment bounds.
    if contains(query, selection) {
        StrokeAdmission::Admit
    } else {
        let Some(overlap) = intersection(query, selection) else {
            return StrokeAdmission::Reject;
        };
        if segment_rects
            .iter()
            .any(|segment| strict_intersection(*segment, overlap))
        {
            StrokeAdmission::Admit
        } else {
            StrokeAdmission::Reject
        }
    }
}

fn rect_from_bbox(bbox: BoundingBox) -> Option<[f32; 4]> {
    let rect = bbox.f32_edges();
    valid_rect(rect).then_some(rect)
}

fn native_selection_rect(bbox: [f32; 4], half_size: f32) -> Option<[f32; 4]> {
    let mut base = bbox;
    // Native GetRect gives a zero-width/height saved rectangle one unit of extent.
    if base[0] == base[2] {
        base[2] += 1.0;
    }
    if base[1] == base[3] {
        base[3] += 1.0;
    }
    let selection = [
        base[0] - half_size,
        base[1] - half_size,
        base[2] + half_size,
        base[3] + half_size,
    ];
    valid_rect(selection).then_some(selection)
}

fn valid_rect(rect: [f32; 4]) -> bool {
    rect.into_iter().all(f32::is_finite) && rect[0] <= rect[2] && rect[1] <= rect[3]
}

fn contains(outer: [f32; 4], inner: [f32; 4]) -> bool {
    outer[0] <= inner[0] && outer[1] <= inner[1] && outer[2] >= inner[2] && outer[3] >= inner[3]
}

fn intersection(left: [f32; 4], right: [f32; 4]) -> Option<[f32; 4]> {
    let overlap = [
        left[0].max(right[0]),
        left[1].max(right[1]),
        left[2].min(right[2]),
        left[3].min(right[3]),
    ];
    (overlap[0] < overlap[2] && overlap[1] < overlap[3]).then_some(overlap)
}

fn expanded_segment(start: [f32; 2], end: [f32; 2], half_size: f32) -> Option<[f32; 4]> {
    let segment = [
        start[0].min(end[0]) - half_size,
        start[1].min(end[1]) - half_size,
        start[0].max(end[0]) + half_size,
        start[1].max(end[1]) + half_size,
    ];
    valid_rect(segment).then_some(segment)
}

fn strict_intersection(left: [f32; 4], right: [f32; 4]) -> bool {
    // Native 0x2e6f14–0x2e6f54 calls overlap.IsIntersect(segment). The
    // overlap has positive area; a zero-height/width segment can lie inside it.
    left[0] < right[2] && right[0] < left[2] && left[1] < right[3] && right[1] < left[3]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ObjectMetadata, StrokeProperties, StrokeRendering, StrokeStyle};
    fn metadata(bbox: BoundingBox, rotation_degrees: Option<f64>) -> ObjectMetadata {
        ObjectMetadata {
            format_version: 0,
            uuid: String::new(),
            modified_time_raw: 0,
            bbox,
            replay_timestamp_raw: 0,
            resize_mode_raw: 0,
            rotatable: true,
            selectable: true,
            movable: true,
            visible: true,
            replayable: true,
            out_of_canvas_enabled: false,
            template: false,
            flip_enabled: false,
            float_drawn_rect: false,
            locked: false,
            removable: true,
            rotation_degrees,
            property_mask: Vec::new(),
            field_mask: Vec::new(),
            fixed_trailing_data: Vec::new(),
            flexible_trailing_data: Vec::new(),
        }
    }

    fn stroke(bbox: BoundingBox, samples: &[[f64; 2]], pen_size: Option<f32>) -> Stroke {
        let saved = metadata(bbox, None);
        let properties = StrokeProperties {
            compressed: false,
            replay_only: false,
            stylus_channels: false,
            eraser: false,
            fixed_width: false,
            millisecond_timestamps: false,
            top_layer_pen: false,
            alpha_lock: false,
            binary_added: true,
            generated: false,
            fixed_opacity: false,
            rainbow_effect: false,
            straighten: false,
            reveal_mode: false,
        };
        Stroke {
            rendering: Some(StrokeRendering {
                metadata: Some(Box::new(saved)),
                pen_name: None,
                advanced_settings: None,
                tool_type_raw: 0,
                properties,
                style: StrokeStyle {
                    pen_size,
                    ..StrokeStyle::default()
                },
            }),
            bbox,
            points: samples
                .iter()
                .map(|p| crate::Point { x: p[0], y: p[1] })
                .collect(),
            pressures: Vec::new(),
            timestamps: Vec::new(),
            tilts: Vec::new(),
            orientations: Vec::new(),
            color: None,
            pen_width: 0.8,
        }
    }

    fn horizontal_stroke(pen_size: Option<f32>) -> Stroke {
        stroke(
            BoundingBox {
                x_max: 10.0,
                ..Default::default()
            },
            &[[0.0, 0.0], [10.0, 0.0]],
            pen_size,
        )
    }

    #[test]
    fn native_fixture_covers_containment_partial_sample_and_strict_edges() {
        let source = horizontal_stroke(Some(2.0));
        let selection = [-1.0, -1.0, 11.0, 2.0];
        for (query, expected) in [
            ([-2.0, -2.0, 11.0, 2.0], StrokeAdmission::Admit),
            (selection, StrokeAdmission::Admit),
            ([-2.0, -1.0, -1.0, 2.0], StrokeAdmission::Reject),
            ([9.0, 0.0, 11.0, 0.5], StrokeAdmission::Admit),
            ([5.0, 1.5, 6.0, 1.8], StrokeAdmission::Reject),
            ([5.0, 0.0, 5.0, 1.0], StrokeAdmission::Reject),
        ] {
            assert_eq!(admit_stroke(&source, query), expected, "{query:?}");
        }
        assert_eq!(
            native_selection_rect(rect_from_bbox(source.bbox).unwrap(), 1.0),
            Some(selection)
        );
    }

    #[test]
    fn native_one_point_control_and_unverified_inputs_fail_closed() {
        let point = stroke(BoundingBox::default(), &[[0.0, 0.0]], Some(2.0));
        assert_eq!(
            admit_stroke(&point, [-1.0, -1.0, 2.0, 2.0]),
            StrokeAdmission::Admit
        );
        assert_eq!(
            admit_stroke(&point, [0.0, 0.0, 0.5, 0.5]),
            StrokeAdmission::Reject
        );

        let horizontal = stroke(
            BoundingBox {
                x_min: -1.0,
                y_min: -1.0,
                x_max: 11.0,
                y_max: 2.0,
            },
            &[[0.0, 0.0], [10.0, 0.0]],
            Some(0.0),
        );
        assert_eq!(
            admit_stroke(&horizontal, [5.0, -0.5, 6.0, 0.5]),
            StrokeAdmission::Admit
        );
        let zero_width_selection = [0.0, 0.0, 10.0, 1.0];
        for (raw_size, expected) in [
            (0.0, zero_width_selection),
            (0.2, [-0.1, -0.1, 10.1, 1.1]),
            (800.0, [-400.0, -400.0, 410.0, 401.0]),
            (900.0, [-450.0, -450.0, 460.0, 451.0]),
        ] {
            assert_eq!(
                native_selection_rect([0.0, 0.0, 10.0, 0.0], raw_size * 0.5),
                Some(expected)
            );
        }
        assert_eq!(
            admit_stroke(&horizontal_stroke(None), zero_width_selection),
            StrokeAdmission::Admit
        );

        let mut rotated = horizontal_stroke(Some(2.0));
        rotated
            .rendering
            .as_mut()
            .unwrap()
            .metadata
            .as_mut()
            .unwrap()
            .rotation_degrees = Some(5.0);
        assert_eq!(
            admit_stroke(&rotated, [-2.0, -2.0, 12.0, 3.0]),
            StrokeAdmission::Unsupported(UnsupportedReason::RotatedStroke)
        );
        let mut missing = horizontal_stroke(Some(2.0));
        missing.rendering = None;
        assert_eq!(
            admit_stroke(&missing, [-2.0, -2.0, 12.0, 3.0]),
            StrokeAdmission::Unsupported(UnsupportedReason::MissingSavedMetadata)
        );
        let mut mismatch = horizontal_stroke(Some(2.0));
        mismatch.bbox.x_max += 1.0;
        assert_eq!(
            admit_stroke(&mismatch, [-2.0, -2.0, 12.0, 3.0]),
            StrokeAdmission::Unsupported(UnsupportedReason::MismatchedBoundingBox)
        );
        let mut nonfinite = horizontal_stroke(Some(2.0));
        nonfinite.points[0].x = f64::NAN;
        assert_eq!(
            admit_stroke(&nonfinite, [-2.0, -2.0, 12.0, 3.0]),
            StrokeAdmission::Unsupported(UnsupportedReason::InvalidGeometry)
        );

        let maximum = f64::from(f32::MAX);
        let overflow = stroke(
            BoundingBox {
                x_min: 0.0,
                y_min: 0.0,
                x_max: 0.0,
                y_max: 0.0,
            },
            &[[maximum, 0.0], [maximum, 0.0]],
            Some(f32::MAX),
        );
        assert_eq!(
            admit_stroke(&overflow, [-f32::MAX, -f32::MAX, f32::MAX, f32::MAX]),
            StrokeAdmission::Unsupported(UnsupportedReason::InvalidGeometry)
        );
    }
}
