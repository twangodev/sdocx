use krilla::geom::{Rect, Size};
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
    surface.draw_image(bitmap, bitmap_size(size, surface.ctm()).unwrap_or(size));
    Ok(())
}

fn bitmap_size(size: Size, matrix: krilla::geom::Transform) -> Option<Size> {
    if matrix.kx() != 0. || matrix.ky() != 0. || matrix.sx() <= 0. || matrix.sy() <= 0. {
        return None;
    }
    let span = |position: f32, extent: f32, scale: f32| {
        let end = (position / scale).round() + extent;
        (end * scale - position) / scale
    };
    Size::from_wh(
        span(matrix.tx(), size.width(), matrix.sx()),
        span(matrix.ty(), size.height(), matrix.sy()),
    )
}
