use super::{
    AlphaState, SampledRecord, SamplerError, SavedInput, sample, sample_with_inverse_scale,
};
use crate::Stroke;

pub(crate) fn plan_stroke(stroke: &Stroke, inverse_scale: f32) -> Result<usize, SamplerError> {
    let rendering = stroke
        .rendering
        .as_ref()
        .ok_or(SamplerError::Unsupported("missing saved settings"))?;
    let style = &rendering.style;
    if rendering.pen_name.as_deref() != Some("com.samsung.android.sdk.pen.pen.preload.Pencil2")
        || !matches!(rendering.advanced_settings.as_deref(), Some("" | "14;"))
        || rendering.tool_type_raw != 2
        || !rendering.properties.matches_stylus_curve_source()
        || !style.has_default_source_modes()
    {
        return Err(SamplerError::Unsupported(
            "fresh V14 source-0 stylus profile",
        ));
    }
    if rendering.metadata.as_ref().is_some_and(|metadata| {
        metadata.has_flip_rotation_or_trailing_data()
            || metadata.has_raw_transform_or_extension_bits()
    }) {
        return Err(SamplerError::Unsupported("object transform or extension"));
    }
    if !style.has_only_basic_source_fields() {
        return Err(SamplerError::Unsupported("saved style extension"));
    }
    let color = style
        .color_argb
        .ok_or(SamplerError::Unsupported("missing source ARGB"))?;
    let size = style
        .pen_size
        .ok_or(SamplerError::Unsupported("missing source size"))?;
    if !size.is_finite() || stroke.pen_width.to_bits() != size.to_bits() {
        return Err(SamplerError::Invalid("source size"));
    }
    if stroke.color.is_some_and(|rgb| {
        [rgb.r, rgb.g, rgb.b] != [(color >> 16) as u8, (color >> 8) as u8, color as u8]
    }) {
        return Err(SamplerError::Unsupported(
            "public RGB differs from source ARGB",
        ));
    }
    validate_channels(stroke, 14)?;
    // Match the sampler's validation before checking its record budget.
    if inverse_scale != 1.0 && inverse_scale != 0.5 {
        return Err(SamplerError::Unsupported("uncaptured inverse scale"));
    }
    if size <= 0.0 {
        return Err(SamplerError::Invalid("nonfinite or nonpositive geometry"));
    }
    super::plan_records(stroke.points.len(), |i| super::P {
        x: stroke.points[i].x as f32,
        y: stroke.points[i].y as f32,
    })
}

pub(super) fn validate_channels(stroke: &Stroke, version: u8) -> Result<(), SamplerError> {
    if stroke.points.len() > super::MAX_SOURCE_POINTS {
        return Err(SamplerError::WorkLimit);
    }
    let count = stroke.points.len();
    let angle_count = |len| len == count || (version == 15 && len == 0);
    if count < 2
        || stroke.pressures.len() != count
        || stroke.timestamps.len() != count
        || !angle_count(stroke.tilts.len())
        || !angle_count(stroke.orientations.len())
    {
        return Err(SamplerError::Invalid("source channel counts"));
    }
    let minimum = if version == 15 { -1. } else { 0. };
    if stroke.pressures.iter().any(|&pressure| pressure < minimum) {
        return Err(SamplerError::Invalid("source pressure below range"));
    }
    let finite = |v: f64| -> Result<f32, SamplerError> {
        let f = v as f32;
        if v.is_finite() && f.is_finite() {
            Ok(f)
        } else {
            Err(SamplerError::Invalid("nonfinite source channel"))
        }
    };
    if stroke
        .timestamps
        .iter()
        .any(|&value| i32::try_from(value).is_err())
    {
        return Err(SamplerError::Invalid("native timestamp range"));
    }
    // Validate conversions before planning; planning does not allocate source vectors.
    for point in &stroke.points {
        finite(point.x)?;
        finite(point.y)?;
    }
    for values in [&stroke.pressures, &stroke.tilts, &stroke.orientations] {
        for &value in values {
            finite(value)?;
        }
    }
    Ok(())
}

pub(crate) fn prepare_stroke(
    stroke: &Stroke,
    inverse_scale: f32,
) -> Result<Vec<SampledRecord>, SamplerError> {
    let planned = plan_stroke(stroke, inverse_scale)?;
    let style = &stroke.rendering.as_ref().unwrap().style;
    let color = style.color_argb.unwrap();
    let size = style.pen_size.unwrap();
    let (input, alpha) = curve_input(stroke, 14, color, size);
    let records = if inverse_scale == 1. {
        sample(&input, alpha)?
    } else {
        sample_with_inverse_scale(&input, alpha, inverse_scale)?
    };
    debug_assert_eq!(planned, records.len());
    Ok(records)
}

pub(super) fn curve_input(
    stroke: &Stroke,
    advanced_version: u8,
    color: u32,
    size: f32,
) -> (SavedInput, AlphaState) {
    let angles = |values: &[f64]| {
        if values.is_empty() {
            vec![0.; stroke.points.len()]
        } else {
            values.iter().map(|&value| value as f32).collect()
        }
    };
    let alpha = AlphaState {
        alpha_byte: (color >> 24) as u8,
        square_pressure_flag: 0,
        base: size.clamp(0.4, 800.),
        size_level: 1,
    };
    let input = SavedInput {
        advanced_version,
        tool_type: 2,
        source: 0,
        stroke_type: 0,
        curve_enabled: true,
        color_argb: color,
        size,
        effective_size: alpha.base,
        points: stroke
            .points
            .iter()
            .map(|p| super::P {
                x: p.x as f32,
                y: p.y as f32,
            })
            .collect(),
        pressure: stroke.pressures.iter().map(|&value| value as f32).collect(),
        tilt: angles(&stroke.tilts),
        orientation: angles(&stroke.orientations),
        timestamps: stroke.timestamps.clone(),
    };
    (input, alpha)
}

#[cfg(test)]
mod tests {
    use super::super::test_stroke::stroke;
    use super::prepare_stroke;

    #[test]
    fn source_admission_preserves_limits_and_rejection_order() {
        let stroke = stroke(2., 0x80336699);
        let mut over_budget = stroke.clone();
        let last = over_budget.points.len() - 1;
        over_budget.points[last].x = 1_000_000.;
        assert!(matches!(
            prepare_stroke(&over_budget, 1.),
            Err(super::SamplerError::WorkLimit)
        ));
        assert!(matches!(
            prepare_stroke(&over_budget, 0.75),
            Err(super::SamplerError::Unsupported("uncaptured inverse scale"))
        ));
        let mut bad_size = over_budget.clone();
        bad_size.pen_width = 0.;
        bad_size.rendering.as_mut().unwrap().style.pen_size = Some(0.);
        assert!(matches!(
            prepare_stroke(&bad_size, 1.),
            Err(super::SamplerError::Invalid(
                "nonfinite or nonpositive geometry"
            ))
        ));
        assert!(matches!(
            prepare_stroke(&bad_size, 0.75),
            Err(super::SamplerError::Unsupported("uncaptured inverse scale"))
        ));
        let mut bad_channel = over_budget.clone();
        bad_channel.pressures[0] = f64::NAN;
        assert!(matches!(
            prepare_stroke(&bad_channel, 0.75),
            Err(super::SamplerError::Invalid("nonfinite source channel"))
        ));
        let mut bad_count = stroke.clone();
        bad_count.pressures.pop();
        let mut missing_settings = stroke.clone();
        missing_settings.rendering = None;
        assert!(matches!(
            crate::ink::pencil2::plan_stroke(&bad_count, 1.0),
            Err(super::SamplerError::Invalid("source channel counts"))
        ));
        assert!(matches!(
            crate::ink::pencil2::plan_stroke(&missing_settings, 1.0),
            Err(super::SamplerError::Unsupported("missing saved settings"))
        ));
        for (input, scale) in [
            (&over_budget, 1.0),
            (&over_budget, 0.75),
            (&bad_size, 1.0),
            (&bad_channel, 0.75),
            (&bad_count, 1.0),
            (&missing_settings, 1.0),
        ] {
            let plan = crate::ink::pencil2::plan_stroke(input, scale).unwrap_err();
            let prepare = prepare_stroke(input, scale).unwrap_err();
            assert_eq!(format!("{plan:?}"), format!("{prepare:?}"));
        }
        let records = prepare_stroke(&stroke, 1.).unwrap();
        assert_eq!(
            crate::ink::pencil2::plan_stroke(&stroke, 1.).unwrap(),
            records.len()
        );
        assert_eq!(
            crate::ink::pencil2::plan_stroke(&stroke, 0.5).unwrap(),
            prepare_stroke(&stroke, 0.5).unwrap().len()
        );
        let metadata = crate::ObjectMetadata {
            format_version: 0,
            uuid: String::new(),
            modified_time_raw: 0,
            bbox: Default::default(),
            replay_timestamp_raw: 0,
            resize_mode_raw: 0,
            rotatable: false,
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
            rotation_degrees: None,
            property_mask: vec![0x7f, 0x13],
            field_mask: vec![0],
            fixed_trailing_data: vec![],
            flexible_trailing_data: vec![],
        };
        let mut guarded = stroke.clone();
        guarded.rendering.as_mut().unwrap().metadata = Some(Box::new(metadata));
        assert!(prepare_stroke(&guarded, 1.).is_ok());
        for (property, field) in [
            (vec![0x80], vec![]),
            (vec![0, 4], vec![]),
            (vec![0, 0, 1], vec![]),
            (vec![], vec![1]),
            (vec![], vec![2]),
            (vec![], vec![0, 1]),
        ] {
            let metadata = guarded
                .rendering
                .as_mut()
                .unwrap()
                .metadata
                .as_mut()
                .unwrap();
            metadata.property_mask = property;
            metadata.field_mask = field;
            assert!(prepare_stroke(&guarded, 1.).is_err());
        }

        let mut tolerance = stroke.clone();
        tolerance
            .rendering
            .as_mut()
            .unwrap()
            .style
            .initial_tolerance = Some(0.47816235);
        assert!(prepare_stroke(&tolerance, 1.).is_err());
        let mut generated = stroke.clone();
        generated.rendering.as_mut().unwrap().properties.generated = true;
        assert!(prepare_stroke(&generated, 1.).is_err());
        let mut milliseconds = stroke;
        milliseconds
            .rendering
            .as_mut()
            .unwrap()
            .properties
            .millisecond_timestamps = true;
        assert!(prepare_stroke(&milliseconds, 1.).is_err());
    }
}
