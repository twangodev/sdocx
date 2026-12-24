use super::{
    InkSupport, OrderedDiskReplay, PreparedInkPen2V9, PreparedStroke, RectStamp, fountain,
};
use crate::{BoundingBox, Point, Stroke};
use std::borrow::Cow;

/// Geometry produced by one preparation route. Only the public stroke and wire
/// representation expose the individual channels.
pub(crate) enum PreparedGeometry<'a> {
    OriginalPolyline {
        points: &'a [Point],
        segment_widths: Option<Vec<f64>>,
    },
    OrderedDisks {
        points: Vec<Point>,
        radii: Vec<f64>,
        replay: OrderedDiskReplay,
    },
    CoverageMesh {
        source_points: &'a [Point],
        mesh: super::CoverageMesh,
    },
    FountainDisks {
        points: Vec<Point>,
        sample_ends: Vec<usize>,
        radii: Vec<f64>,
        directions: Option<Vec<Point>>,
        rgb: Option<Vec<[f32; 3]>>,
        output_scale: Option<f32>,
    },
    SampledDisks {
        points: Vec<Point>,
        sample_ends: Vec<usize>,
        radii: Vec<f64>,
    },
    InkPen2V9(PreparedInkPen2V9),
    SampledPolyline {
        points: Vec<Point>,
        sample_ends: Vec<usize>,
    },
    RectangularStamps {
        points: Vec<Point>,
        sample_ends: Vec<usize>,
        stamp: RectStamp,
    },
    UnindexedPolyline {
        points: Vec<Point>,
    },
}

pub(super) struct StrokePresentation {
    pub(super) width: f64,
    pub(super) bounds: Option<BoundingBox>,
    pub(super) color: String,
    pub(super) opacity: f64,
    pub(super) top_layer: bool,
    pub(super) profile: Option<&'static str>,
    pub(super) support: InkSupport,
}

impl<'a> PreparedGeometry<'a> {
    pub(super) fn fountain_disks(dots: fountain::Dots, output_scale: Option<f32>) -> Self {
        Self::FountainDisks {
            points: dots.points,
            sample_ends: dots.sample_ends,
            radii: dots.radii,
            directions: dots.directions,
            rgb: dots.rgb,
            output_scale,
        }
    }

    pub(super) fn into_prepared(self, presentation: StrokePresentation) -> PreparedStroke<'a> {
        let base = PreparedStroke {
            points: Cow::Borrowed(&[]),
            sample_ends: None,
            dot_radii: None,
            ordered_disk_replay: None,
            inkpen2_v9: None,
            fountain_v17_rgb: None,
            fountain_output_scale: None,
            dot_directions: None,
            rect_stamp: None,
            coverage_mesh: None,
            segment_widths: None,
            width: presentation.width,
            bounds: presentation.bounds,
            color: presentation.color,
            opacity: presentation.opacity,
            top_layer: presentation.top_layer,
            profile: presentation.profile,
            support: presentation.support,
        };
        match self {
            Self::OriginalPolyline {
                points,
                segment_widths,
            } => PreparedStroke {
                points: Cow::Borrowed(points),
                segment_widths,
                ..base
            },
            Self::OrderedDisks {
                points,
                radii,
                replay,
            } => PreparedStroke {
                points: Cow::Owned(points),
                dot_radii: Some(radii),
                ordered_disk_replay: Some(replay),
                ..base
            },
            Self::CoverageMesh {
                source_points,
                mesh,
            } => PreparedStroke {
                points: Cow::Borrowed(source_points),
                coverage_mesh: Some(mesh),
                ..base
            },
            Self::FountainDisks {
                points,
                sample_ends,
                radii,
                directions,
                rgb,
                output_scale,
            } => PreparedStroke {
                points: Cow::Owned(points),
                sample_ends: Some(sample_ends),
                dot_radii: Some(radii),
                dot_directions: directions,
                fountain_v17_rgb: rgb,
                fountain_output_scale: output_scale,
                ..base
            },
            Self::SampledDisks {
                points,
                sample_ends,
                radii,
            } => PreparedStroke {
                points: Cow::Owned(points),
                sample_ends: Some(sample_ends),
                dot_radii: Some(radii),
                ..base
            },
            Self::InkPen2V9(ink) => PreparedStroke {
                points: Cow::Owned(
                    ink.records
                        .iter()
                        .map(|[center_x, center_y, ..]| Point {
                            x: f64::from(*center_x),
                            y: f64::from(*center_y),
                        })
                        .collect(),
                ),
                // The nested V9 records and the generic replay fields both expose cutoffs.
                sample_ends: Some(ink.sample_ends.clone()),
                inkpen2_v9: Some(ink),
                ..base
            },
            Self::SampledPolyline {
                points,
                sample_ends,
            } => PreparedStroke {
                points: Cow::Owned(points),
                sample_ends: Some(sample_ends),
                ..base
            },
            Self::RectangularStamps {
                points,
                sample_ends,
                stamp,
            } => PreparedStroke {
                points: Cow::Owned(points),
                sample_ends: Some(sample_ends),
                rect_stamp: Some(stamp),
                ..base
            },
            Self::UnindexedPolyline { points } => PreparedStroke {
                points: Cow::Owned(points),
                ..base
            },
        }
    }
}

impl<'a> PreparedStroke<'a> {
    /// Nominal geometry for saved tools that supply their own width and
    /// bounds. Their pressure response belongs to the tool's sampler.
    pub(crate) fn saved_polyline(stroke: &'a Stroke, color: String, bounds: BoundingBox) -> Self {
        PreparedGeometry::OriginalPolyline {
            points: &stroke.points,
            segment_widths: None,
        }
        .into_prepared(StrokePresentation {
            width: f64::from(stroke.pen_width),
            bounds: Some(bounds),
            color,
            opacity: 1.,
            top_layer: stroke
                .rendering
                .as_ref()
                .is_some_and(|r| r.properties.top_layer_pen),
            profile: super::stroke_profile_name(stroke),
            support: InkSupport::Approximate,
        })
    }

    pub(crate) fn empty_saved(sample_count: usize, width: f64, color: String) -> Self {
        // Owned empty points serialize as [] so replay cannot reuse a source singleton.
        PreparedGeometry::SampledPolyline {
            points: Vec::new(),
            sample_ends: vec![0; sample_count],
        }
        .into_prepared(StrokePresentation {
            width,
            bounds: None,
            color,
            opacity: 1.0,
            top_layer: false,
            profile: None,
            support: InkSupport::Approximate,
        })
    }

    /// Replace geometry while retaining the caller's presentation fields.
    pub(crate) fn replace_geometry(&mut self, geometry: PreparedGeometry<'a>) {
        // Release pressure widths before expanding InkPen2 records into replay points.
        self.segment_widths = None;
        *self = geometry.into_prepared(StrokePresentation {
            width: self.width,
            bounds: self.bounds,
            color: std::mem::take(&mut self.color),
            opacity: self.opacity,
            top_layer: self.top_layer,
            profile: self.profile,
            support: self.support,
        });
    }
}
