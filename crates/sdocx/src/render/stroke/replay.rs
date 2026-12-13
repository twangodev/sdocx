//! Prepare the geometry and sample boundaries consumed by page replay.

use super::*;

/// Prepare replay geometry in the same one-source-unit-per-SVG-pixel context
/// used by canonical page exports. The context-free `prepare_stroke` keeps
/// its compatibility behavior.
pub fn prepare_stroke_for_page(stroke: &Stroke, dark_mode: bool) -> crate::PreparedStroke<'_> {
    if stroke.points.len() <= 1 {
        return empty_saved_stroke_paint(stroke, RenderTheme::for_canvas(dark_mode));
    }
    let mut prepared = crate::ink::prepare_stroke_for_context(
        stroke,
        dark_mode,
        crate::ink::InkRenderContext::CanonicalPage,
    );
    if let Some(ink) = crate::ink::prepare_magicpen_v1_source(stroke)
        && magicpen_v1_contours(&ink, 1, &mut BoundedContours::measure()).is_some()
    {
        let color = RenderTheme::for_canvas(dark_mode).stroke_foreground(stroke, ink.argb);
        let mut sample_ends = ink.sample_ends;
        if let Some(last) = sample_ends.last_mut() {
            *last = ink.points.len();
        }
        prepared.replace_geometry(crate::ink::PreparedGeometry::SampledDisks {
            points: ink.points,
            sample_ends,
            radii: ink.radii.into_iter().map(f64::from).collect(),
        });
        prepared.bounds = Some(ink.bounds);
        prepared.color = color;
        prepared.opacity = f64::from((ink.argb >> 24) as u8) / 255.0;
        prepared.top_layer = false;
        prepared.profile = Some("MagicPen");
        prepared.support = crate::InkSupport::Reconstructed;
    }
    if let Some(ink) = crate::ink::prepare_inkpen_v1_for_page(stroke)
        && let Some(page) = PageInkPenGeometry::new(ink, &mut BoundedContours::measure(), 1)
    {
        let color = RenderTheme::for_canvas(dark_mode).foreground(stroke_source_color(stroke));
        page.apply_to_prepared(&mut prepared, color);
    }
    prepared
}

fn empty_saved_stroke_paint(stroke: &Stroke, theme: RenderTheme) -> crate::PreparedStroke<'_> {
    crate::PreparedStroke::empty_saved(
        stroke.points.len(),
        normalized_stroke_width(stroke.pen_width),
        theme.foreground(stroke_source_color(stroke)),
    )
}

/// Prepare replay metadata with a resolved theme and explicit InkPen or
/// InkPen2 screen profile. For canvas-dependent Pencil3 profiles, use
/// [`prepare_stroke_for_viewport_with_theme`] with the actual rendered page size.
pub fn prepare_stroke_for_page_with_theme<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    options: &RenderOptions,
) -> crate::PreparedStroke<'a> {
    if stroke.points.len() <= 1 {
        return empty_saved_stroke_paint(stroke, theme);
    }
    if let Some(page) = prepare_page_inkpen_geometry(
        stroke,
        options,
        InkPenV1Admission::ConfiguredScaleOnly,
        &mut BoundedContours::measure(),
    ) {
        let mut prepared = crate::ink::prepare_stroke_for_context(
            stroke,
            theme.is_dark(),
            crate::ink::InkRenderContext::CanonicalPage,
        );
        let color = theme.stroke_foreground(stroke, page.ink.argb);
        page.apply_to_prepared(&mut prepared, color);
        return prepared;
    }
    let Some(mut ink) = prepare_inkpen2_v9(stroke, options.inkpen2_profile, theme) else {
        return prepare_stroke_for_page(stroke, theme.is_dark());
    };
    let mut prepared = prepare_stroke_for_page(stroke, theme.is_dark());
    prepared.bounds = Some(ink.bounds);
    prepared.color = vector::color_hex(&ink.color);
    prepared.opacity = ink.opacity;
    // The stamp producer grows this buffer geometrically. Replay retains it.
    ink.records.shrink_to_fit();
    prepared.replace_geometry(crate::ink::PreparedGeometry::InkPen2V9(ink));
    prepared.profile = Some("InkPen2V9");
    prepared.support = crate::InkSupport::Reconstructed;
    prepared
}

/// Prepare replay metadata for an actual rendered page viewport. This applies
/// the same canvas eligibility check as SVG/PDF rendering for Pencil3 profiles.
/// Callers rendering transformed descendants must use [`crate::prepare_stroke`]
/// instead, matching the renderer's native-profile exclusion.
pub fn prepare_stroke_for_viewport_with_theme<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    options: &RenderOptions,
    viewport: [u32; 2],
) -> crate::PreparedStroke<'a> {
    if stroke.points.len() <= 1 {
        return empty_saved_stroke_paint(stroke, theme);
    }
    if viewport.contains(&0)
        && options
            .inkpen_v1_output_scale
            .is_some_and(|scale| matches!(scale, 1..=8))
        && crate::ink::prepare_inkpen_v1_for_page_with_fixed_width(stroke, true).is_some()
    {
        return crate::ink::prepare_stroke_for_context(
            stroke,
            theme.is_dark(),
            crate::ink::InkRenderContext::CanonicalPage,
        );
    }
    if viewport.contains(&0)
        && options.inkpen_profile.is_some()
        && stroke.rendering.as_ref().is_some_and(|rendering| {
            rendering.pen_name.as_deref() == Some("com.samsung.android.sdk.pen.pen.preload.InkPen")
                && matches!(
                    rendering.advanced_settings.as_deref(),
                    Some("") | Some("4;") | Some("18;0;100;")
                )
        })
    {
        return crate::ink::prepare_stroke_for_context(
            stroke,
            theme.is_dark(),
            crate::ink::InkRenderContext::CanonicalPage,
        );
    }
    let Some(ink) = options.pencil3_profile.and_then(|profile| {
        let ink = prepare_pencil3_v3(stroke, profile, theme, viewport)?;
        pencil3::eligible(&ink, pencil3_paint_context(profile)).then_some(ink)
    }) else {
        return prepare_stroke_for_page_with_theme(stroke, theme, options);
    };
    let mut prepared = prepare_stroke_for_page(stroke, theme.is_dark());
    prepared.replace_geometry(crate::ink::PreparedGeometry::SampledPolyline {
        points: ink
            .records
            .iter()
            .map(|r| crate::Point {
                x: f64::from(r[0]),
                y: f64::from(r[1]),
            })
            .collect(),
        sample_ends: ink.sample_ends,
    });
    prepared.bounds = Some(ink.bounds);
    prepared.color = vector::color_hex(&ink.color);
    prepared.opacity = f64::from(ink.opacity);
    prepared.profile = Some("Pencil3V3");
    prepared.support = crate::InkSupport::Reconstructed;
    prepared
}

#[cfg(test)]
mod tests;
