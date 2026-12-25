use krilla::geom::{Rect, Size, Transform};
use krilla::paint::FillRule;
use krilla::surface::Surface;
use usvg::ImageKind;

use super::util::RectExt;
use super::{ProcessContext, group, raster_image};

/// Render an image into a surface.
///
/// Returns an error if the image could not be rendered.
pub(super) fn render(
    image: &usvg::Image,
    surface: &mut Surface,
    process_context: &mut ProcessContext,
) -> Result<(), String> {
    if !image.is_visible() {
        return Ok(());
    }

    let size = Size::from_wh(image.size().width(), image.size().height()).unwrap();

    if let Some(image) = raster_image(image.kind())? {
        surface.draw_image(image, size);
    } else if let ImageKind::SVG(t) = image.kind() {
        let clip_path = Rect::from_xywh(0.0, 0.0, t.size().width(), t.size().height())
            .ok_or("invalid embedded SVG image dimensions")?
            .to_clip_path();
        surface.push_clip_path(&clip_path, &FillRule::NonZero);
        group::render(t.root(), surface, process_context);
        surface.pop();
    }

    Ok(())
}

pub(in crate::pdf) fn draw_bitmap_ink(
    group: &usvg::Group,
    surface: &mut Surface,
    page_height: f32,
) -> Result<(), String> {
    let [usvg::Node::Image(image)] = group.children() else {
        return Err("retained ink layer lost its image".into());
    };
    if group.should_isolate() || !image.is_visible() {
        return Err("retained ink layer has unexpected effects or visibility".into());
    }
    let size = Size::from_wh(image.size().width(), image.size().height())
        .ok_or("invalid ink layer dimensions")?;
    let bitmap = raster_image(image.kind())?.ok_or("retained ink layer needs a raster image")?;
    if let Some((to_points, extent)) = bitmap_in_points(size, surface.ctm(), page_height) {
        surface.push_transform(&to_points);
        surface.draw_image(bitmap, extent);
        surface.pop();
    } else {
        surface.draw_image(bitmap, size);
    }
    Ok(())
}

fn bitmap_in_points(size: Size, matrix: Transform, page_height: f32) -> Option<(Transform, Size)> {
    if matrix.kx() != 0. || matrix.ky() != 0. || matrix.sx() <= 0. || matrix.sy() <= 0. {
        return None;
    }
    let right = scaled_bitmap_edge(matrix.tx(), size.width(), matrix.sx());
    let bottom = scaled_bitmap_edge(matrix.ty(), size.height(), matrix.sy());
    let width = right - matrix.tx();
    let height = bottom - matrix.ty();

    let pdf_y = page_height - bottom;
    let anchored_top = page_height - pdf_y - height;
    let top_correction = (anchored_top - matrix.ty()) / matrix.sy();
    let to_points = Transform::from_row(
        matrix.sx().recip(),
        0.,
        0.,
        matrix.sy().recip(),
        0.,
        top_correction,
    );
    let extent = Size::from_wh(
        width / (matrix.sx() * to_points.sx()),
        height / (matrix.sy() * to_points.sy()),
    )?;
    Some((to_points, extent))
}

fn scaled_bitmap_edge(start: f32, extent: f32, scale: f32) -> f32 {
    let first_pixel = (start / scale).round();
    (first_pixel + extent) * scale
}
