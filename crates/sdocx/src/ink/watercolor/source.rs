use super::{
    DrawableVersion, MAX_INPUT_POINTS, SampleError, SavedStrokeInput, sample_saved_stroke,
};
use crate::{InkRasterError, ObjectMetadata, Stroke};

pub(crate) fn prepare_stroke(
    stroke: &Stroke,
    screen: [u32; 2],
) -> Result<(Vec<[f32; 6]>, u32), InkRasterError> {
    if screen.iter().any(|&n| n == 0 || n > 16384) {
        return Err(InkRasterError::InvalidContext);
    }
    let rendering = stroke
        .rendering
        .as_ref()
        .ok_or(InkRasterError::UnsupportedStroke("missing saved settings"))?;
    let style = &rendering.style;
    if rendering.pen_name.as_deref()
        != Some("com.samsung.android.sdk.pen.pen.preload.WaterColorBrush")
        || !matches!(rendering.advanced_settings.as_deref(), None | Some(""))
        || rendering.tool_type_raw != 2
        || !rendering.properties.matches_stylus_curve_source()
        || !style.has_default_source_modes()
    {
        return Err(InkRasterError::UnsupportedStroke(
            "normal WaterColor GLV1/GLV2 stylus profile",
        ));
    }
    if rendering
        .metadata
        .as_deref()
        .is_some_and(ObjectMetadata::has_flip_rotation_or_trailing_data)
    {
        return Err(InkRasterError::UnsupportedStroke(
            "object transform or extension",
        ));
    }
    if !style.has_only_basic_source_fields() {
        return Err(InkRasterError::UnsupportedStroke("saved style extension"));
    }
    let color = style
        .color_argb
        .ok_or(InkRasterError::UnsupportedStroke("missing source ARGB"))?;
    let size = style
        .pen_size
        .ok_or(InkRasterError::UnsupportedStroke("missing source size"))?;
    if !size.is_finite() || stroke.pen_width.to_bits() != size.to_bits() {
        return Err(InkRasterError::InvalidStroke("source size"));
    }
    if stroke.color.is_some_and(|rgb| {
        [rgb.r, rgb.g, rgb.b] != [(color >> 16) as u8, (color >> 8) as u8, color as u8]
    }) {
        return Err(InkRasterError::UnsupportedStroke(
            "public RGB differs from source ARGB",
        ));
    }

    let count = stroke.points.len();
    if count > MAX_INPUT_POINTS {
        return Err(InkRasterError::WorkLimit);
    }
    if count < 2
        || stroke.pressures.len() != count
        || stroke.timestamps.len() != count
        || [&stroke.tilts, &stroke.orientations]
            .iter()
            .any(|v| (!v.is_empty() && v.len() != count) || v.iter().any(|n| !n.is_finite()))
    {
        return Err(InkRasterError::InvalidStroke("WaterColor source channels"));
    }
    let version = if rendering.advanced_settings.is_none() {
        DrawableVersion::V1
    } else {
        DrawableVersion::V2
    };
    let input = SavedStrokeInput {
        points: &stroke.points,
        pressures: &stroke.pressures,
        timestamps: &stroke.timestamps,
        pen_size: size,
        color_argb: color,
        color_type: 0,
        stroke_type: 0,
        curve_enabled: true,
        tool_type: 2,
        canvas: screen,
    };
    let rows = sample_saved_stroke(input, version).map_err(|error| match error {
        SampleError::OutputLimit => InkRasterError::WorkLimit,
        SampleError::EmptyCurve => InkRasterError::UnsupportedStroke(error.message()),
        SampleError::InputContract
        | SampleError::InvalidChannel
        | SampleError::InvalidSpacing
        | SampleError::InvalidPhase => InkRasterError::InvalidStroke(error.message()),
    })?;
    Ok((rows, color))
}
