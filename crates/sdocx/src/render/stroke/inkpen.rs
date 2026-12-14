use super::{StrokeDispatch, StrokeRequest};
use crate::ink::stroke_source_color;
use crate::ink::{InkRenderContext, PreparedInkPenV1};
#[cfg(test)]
use crate::render::{
    InkPenRenderProfile,
    vector::{Svg, ViewBox},
};
use crate::render::{
    RenderOptions, RenderTheme,
    vector::{BoundedContours, Group, Paint, Path, ReplayPath, Scene, Styled},
};
use crate::{PreparedStroke, Stroke};
use std::ops::Range;

pub(super) fn try_render(svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
    let StrokeRequest {
        page,
        stroke,
        replay_index,
    } = request;
    if page.viewport.contains(&0) {
        return StrokeDispatch::Fallback;
    }
    let Some((path, argb)) = page_inkpen_vector_path(stroke, page.options, replay_index.is_some())
    else {
        return StrokeDispatch::Fallback;
    };
    let color = page.theme.stroke_foreground(stroke, argb);
    let opacity = f64::from((argb >> 24) as u8) / 255.0;
    svg.with_replay_stroke(replay_index, |svg, _| {
        let path = path.fill(Paint::from_hex(&color));
        svg.push(Group::new().opacity(opacity).add(path));
    });
    StrokeDispatch::Handled
}

pub(super) fn apply_page_replay(
    stroke: &Stroke,
    theme: RenderTheme,
    prepared: &mut PreparedStroke<'_>,
) {
    if let Some(ink) = crate::ink::prepare_inkpen_v1_for_page(stroke)
        && let Some(page) = PageInkPenGeometry::new(ink, &mut BoundedContours::measure(), 1)
    {
        let color = theme.foreground(stroke_source_color(stroke));
        page.apply_to_prepared(prepared, color);
    }
}

pub(super) fn prepare_themed_replay<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    options: &RenderOptions,
) -> Option<PreparedStroke<'a>> {
    let page = prepare_page_inkpen_geometry(
        stroke,
        options,
        InkPenV1Admission::ConfiguredScaleOnly,
        &mut BoundedContours::measure(),
    )?;
    let mut prepared = crate::ink::prepare_stroke_for_context(
        stroke,
        theme.is_dark(),
        InkRenderContext::CanonicalPage,
    );
    let color = theme.stroke_foreground(stroke, page.ink.argb);
    page.apply_to_prepared(&mut prepared, color);
    Some(prepared)
}

pub(super) fn prepare_empty_viewport_replay<'a>(
    stroke: &'a Stroke,
    theme: RenderTheme,
    options: &RenderOptions,
    viewport: [u32; 2],
) -> Option<PreparedStroke<'a>> {
    if !viewport.contains(&0) {
        return None;
    }
    let configured_fixed_width = options
        .inkpen_v1_output_scale
        .is_some_and(|scale| matches!(scale, 1..=8))
        && crate::ink::prepare_inkpen_v1_for_page_with_fixed_width(stroke, true).is_some();
    let needs_canonical_fallback = configured_fixed_width
        || (options.inkpen_profile.is_some()
            && stroke.rendering.as_ref().is_some_and(|rendering| {
                rendering.pen_name.as_deref()
                    == Some("com.samsung.android.sdk.pen.pen.preload.InkPen")
                    && matches!(
                        rendering.advanced_settings.as_deref(),
                        Some("") | Some("4;") | Some("18;0;100;")
                    )
            }));
    needs_canonical_fallback.then(|| {
        crate::ink::prepare_stroke_for_context(
            stroke,
            theme.is_dark(),
            InkRenderContext::CanonicalPage,
        )
    })
}

#[cfg(test)]
fn prepare_page_inkpen(
    stroke: &Stroke,
    profile: Option<InkPenRenderProfile>,
) -> Option<PreparedInkPenV1> {
    let options = RenderOptions {
        inkpen_profile: profile,
        ..RenderOptions::default()
    };
    select_page_inkpen(stroke, &options, InkPenV1Admission::Canonical).map(|(ink, _)| ink)
}

#[derive(Clone, Copy)]
enum InkPenV1Admission {
    // Canonical exports also admit unscaled V1 without fixed-width support.
    Canonical,
    // The themed replay override only tries V1 early for a configured scale.
    ConfiguredScaleOnly,
}

fn select_page_inkpen(
    stroke: &Stroke,
    options: &RenderOptions,
    admission: InkPenV1Admission,
) -> Option<(PreparedInkPenV1, u32)> {
    if let Some(profile) = options.inkpen_profile
        && let Some(ink) = crate::ink::prepare_inkpen_v4_for_page(
            stroke,
            profile.screen_width,
            profile.screen_height,
        )
    {
        let output_scale = options
            .inkpen_v4_output_scale
            .filter(|scale| matches!(scale, 1..=8))
            .unwrap_or(1);
        return Some((ink, output_scale));
    }

    let v1_scale = options
        .inkpen_v1_output_scale
        .filter(|scale| matches!(scale, 1..=8));
    if matches!(admission, InkPenV1Admission::ConfiguredScaleOnly) && v1_scale.is_none() {
        return None;
    }
    let ink = crate::ink::prepare_inkpen_v1_for_page_with_fixed_width(stroke, v1_scale.is_some())?;
    Some((ink, v1_scale.unwrap_or(1)))
}

struct PageInkPenGeometry {
    ink: PreparedInkPenV1,
    sample_ends: Vec<usize>,
}

impl PageInkPenGeometry {
    fn new(
        ink: PreparedInkPenV1,
        contours: &mut BoundedContours<'_>,
        output_scale: u32,
    ) -> Option<Self> {
        let cutoffs = inkpen_v1_contours(
            &ink.points,
            &ink.radii,
            &ink.sample_ends,
            ink.terminal.clone(),
            contours,
            output_scale,
        )?;
        Some(Self {
            ink,
            sample_ends: cutoffs.sample_ends,
        })
    }

    fn apply_to_prepared(self, prepared: &mut PreparedStroke<'_>, color: String) {
        prepared.replace_geometry(crate::ink::PreparedGeometry::SampledDisks {
            points: self.ink.points,
            sample_ends: self.sample_ends,
            radii: self.ink.radii.into_iter().map(f64::from).collect(),
        });
        prepared.bounds = Some(self.ink.bounds);
        prepared.color = color;
        prepared.opacity = f64::from((self.ink.argb >> 24) as u8) / 255.0;
        prepared.top_layer = false;
        prepared.profile = Some("InkPen");
        prepared.support = crate::InkSupport::Reconstructed;
    }
}

fn page_inkpen_vector_path(
    stroke: &Stroke,
    options: &RenderOptions,
    replay: bool,
) -> Option<(Path, u32)> {
    let mut path = ReplayPath::default();
    let page = prepare_page_inkpen_geometry(
        stroke,
        options,
        InkPenV1Admission::Canonical,
        &mut path.bounded_contours(replay),
    )?;
    Some((path.finish(), page.ink.argb))
}

fn prepare_page_inkpen_geometry(
    stroke: &Stroke,
    options: &RenderOptions,
    admission: InkPenV1Admission,
    contours: &mut BoundedContours<'_>,
) -> Option<PageInkPenGeometry> {
    let (ink, output_scale) = select_page_inkpen(stroke, options, admission)?;
    PageInkPenGeometry::new(ink, contours, output_scale)
}

struct InkPenV1Cutoffs {
    sample_ends: Vec<usize>,
    #[cfg(test)]
    source_event_path_ends: Vec<usize>,
}

fn inkpen_v1_contours(
    points: &[crate::Point],
    radii: &[f32],
    sample_ends: &[usize],
    terminal: Range<usize>,
    contours: &mut BoundedContours<'_>,
    output_scale: u32,
) -> Option<InkPenV1Cutoffs> {
    use std::fmt::Write as _;

    const VERTICES: usize = 96;
    const MAX_STAMPS: usize = 65_536;
    if points.is_empty()
        || points.len() != radii.len()
        || points.len() > MAX_STAMPS
        || sample_ends.is_empty()
        || sample_ends.windows(2).any(|pair| pair[0] > pair[1])
        || sample_ends.iter().any(|&end| end > terminal.start)
        || sample_ends.last().copied() != Some(terminal.start)
        || terminal.start > terminal.end
        || terminal.end != points.len()
        || points.iter().any(|point| {
            !point.x.is_finite()
                || !point.y.is_finite()
                || !(point.x as f32).is_finite()
                || !(point.y as f32).is_finite()
        })
        || radii
            .iter()
            .any(|radius| !radius.is_finite() || *radius < 0.0)
    {
        return None;
    }

    // The saved V1 prefix table ends before the terminal path suffix. Page
    // replay folds that suffix into the final source event.
    let mut effective_ends = sample_ends.to_vec();
    if let Some(last) = effective_ends.last_mut() {
        *last = terminal.end;
    }

    let mut data = String::with_capacity(VERTICES * 48 + 8);
    let contour_vertices = (0..VERTICES)
        .map(|vertex| {
            let angle = 2.0 * std::f64::consts::PI * vertex as f64 / VERTICES as f64;
            let cos = angle.cos();
            let sin = angle.sin();
            (cos, sin, 0.5 * (cos.abs() + sin.abs()))
        })
        .collect::<Vec<_>>();
    #[cfg(test)]
    let mut source_event_path_ends = Vec::with_capacity(effective_ends.len());
    let mut previous_end = 0;
    for &event_end in &effective_ends {
        if event_end < previous_end || event_end > points.len() {
            return None;
        }
        for (point, radius) in points[previous_end..event_end]
            .iter()
            .zip(&radii[previous_end..event_end])
        {
            let radius = f64::from(*radius);
            data.clear();
            for (vertex, &(cos, sin, coverage_offset)) in contour_vertices.iter().enumerate() {
                // Approximate the native shader's half-coverage contour with
                // a continuous-derivative boundary at one source unit per SVG
                // pixel. Native finite 2x2 `fwidth` coverage differs near edges.
                let contour = (radius - coverage_offset / f64::from(output_scale)).max(0.0);
                let x = point.x + contour * cos;
                let y = point.y + contour * sin;
                if !x.is_finite() || !y.is_finite() {
                    return None;
                }
                if vertex == 0 {
                    write!(data, "M{x:.7},{y:.7}").ok()?;
                } else {
                    write!(data, " L{x:.7},{y:.7}").ok()?;
                }
            }
            data.push_str(" Z");
            contours.append(&data)?;
        }
        #[cfg(test)]
        source_event_path_ends.push(contours.serialized_len());
        previous_end = event_end;
    }
    if previous_end != points.len() {
        return None;
    }

    Some(InkPenV1Cutoffs {
        sample_ends: effective_ends,
        #[cfg(test)]
        source_event_path_ends,
    })
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn inkpen_v1_vector_candidate_svg(
    points: &[crate::Point],
    radii: &[f32],
    sample_ends: &[usize],
    terminal: Range<usize>,
    color: &str,
    opacity: f64,
    viewport: [u32; 2],
    replay: bool,
) -> Option<InkPenV1VectorCandidate> {
    if !opacity.is_finite()
        || !(0.0..=1.0).contains(&opacity)
        || viewport.contains(&0)
        || !matches!(color.len(), 7)
        || !color.starts_with('#')
        || !color[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return None;
    }
    let mut path = ReplayPath::default();
    let cutoffs = inkpen_v1_contours(
        points,
        radii,
        sample_ends,
        terminal,
        &mut path.bounded_contours(replay),
        1,
    )?;
    let root = Svg::new()
        .width(viewport[0])
        .height(viewport[1])
        .view_box(ViewBox::new(
            0.0,
            0.0,
            f64::from(viewport[0]),
            f64::from(viewport[1]),
            1,
        ));
    let mut scene = Scene::new(root);
    scene.scope(Group::new().opacity(opacity), |scene| {
        scene.push(path.finish().fill(Paint::from_hex(color)));
    });
    Some(InkPenV1VectorCandidate {
        svg: scene.finish(),
        sample_ends: cutoffs.sample_ends,
        source_event_path_ends: cutoffs.source_event_path_ends,
    })
}

#[cfg(test)]
pub(crate) struct InkPenV1VectorCandidate {
    pub(crate) svg: String,
    pub(crate) sample_ends: Vec<usize>,
    pub(crate) source_event_path_ends: Vec<usize>,
}

#[cfg(test)]
mod tests;
