use super::PEN_PROFILES;
use crate::{BoundingBox, Point, Stroke};

mod defaultpen;
mod geometry;
mod inkpen;
mod legacy_marker;

pub(super) fn stroke(points: &[(f64, f64)]) -> Stroke {
    Stroke {
        rendering: None,
        bbox: BoundingBox::default(),
        points: points.iter().map(|&(x, y)| Point { x, y }).collect(),
        pressures: vec![],
        timestamps: vec![],
        tilts: vec![],
        orientations: vec![],
        color: None,
        pen_width: 2.5,
    }
}

fn defaultpen_stroke() -> Stroke {
    let mut input = stroke(&[(0., 0.), (10., 0.), (20., 0.), (30., 10.)]);
    input.pen_width = 10.0;
    input.color = Some(crate::Color {
        r: 0x33,
        g: 0x66,
        b: 0x99,
    });
    input.rendering = Some(crate::StrokeRendering {
        metadata: None,
        pen_name: Some("com.samsung.android.sdk.pen.pen.preload.DefaultPen".into()),
        advanced_settings: None,
        tool_type_raw: 1,
        properties: crate::StrokeProperties {
            compressed: true,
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
        },
        style: crate::StrokeStyle {
            color_argb: Some(0x0033_6699),
            color_type_raw: Some(0),
            pen_size: Some(10.0),
            stroke_type_raw: Some(0),
            ..crate::StrokeStyle::default()
        },
    });
    input
}

pub(super) fn oblique_stroke() -> Stroke {
    let mut input = stroke(&[(10., 12.), (22., 15.), (38., 9.)]);
    input.pen_width = 5.0;
    input.rendering = Some(crate::StrokeRendering {
        metadata: None,
        pen_name: Some("com.samsung.android.sdk.pen.pen.preload.ObliquePen".into()),
        advanced_settings: Some("4;".into()),
        tool_type_raw: 8,
        properties: crate::StrokeProperties {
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
        },
        style: crate::StrokeStyle {
            color_argb: Some(0x8033_6699),
            color_type_raw: Some(0),
            pen_size: Some(5.0),
            stroke_type_raw: Some(0),
            ..crate::StrokeStyle::default()
        },
    });
    input
}

pub(super) fn float_stream_sha256(values: impl IntoIterator<Item = f32>) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for value in values {
        hash.update(value.to_le_bytes());
    }
    format!("{:x}", hash.finalize())
}

pub(super) fn disk_stream_sha256(points: &[crate::Point], radii: &[f32]) -> String {
    assert_eq!(points.len(), radii.len());
    float_stream_sha256(
        points
            .iter()
            .zip(radii)
            .flat_map(|(point, radius)| [point.x as f32, point.y as f32, *radius]),
    )
}

#[test]
fn registry_distinguishes_aliases_and_missing_plugins() {
    assert_eq!(PEN_PROFILES.len(), 44);
    let libraries: std::collections::BTreeSet<_> = PEN_PROFILES
        .iter()
        .filter(|p| p.bundled)
        .map(|p| p.library)
        .collect();
    assert_eq!(libraries.len(), 30);
    assert!(
        PEN_PROFILES
            .iter()
            .any(|p| p.name == "StraightHighlighter" && p.library == "Marker4")
    );
    assert!(
        PEN_PROFILES
            .iter()
            .any(|p| p.name == "Crayon" && !p.bundled)
    );
}
