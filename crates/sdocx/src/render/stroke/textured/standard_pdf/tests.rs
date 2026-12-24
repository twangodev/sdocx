use super::*;
use crate::ink::test_strokes::saved_pen;
use crate::model::ObjectPlacement;
use crate::render::stroke::StrokeRenderer;
use crate::render::vector::Svg;
use crate::{BoundingBox, PageElement, RenderOptions, RenderTheme, Stroke};
use std::cell::Cell;

fn pen() -> Stroke {
    let mut stroke = saved_pen(0);
    stroke.bbox = BoundingBox {
        x_min: 10.,
        y_min: 20.,
        x_max: 90.,
        y_max: 20.,
    };
    stroke
        .rendering
        .as_mut()
        .unwrap()
        .metadata
        .as_mut()
        .unwrap()
        .bbox = stroke.bbox;
    stroke
}

#[test]
fn pdf_color_unpremultiplies_the_final_layer_with_integer_division() {
    assert_eq!(pdf_color([0, 0, 0, 0]), [0; 4]);
    assert_eq!(pdf_color([17, 1, 0, 115]), [37, 2, 0, 115]);
    assert_eq!(pdf_color([16, 127, 255, 255]), [16, 127, 255, 255]);
}

fn chisel(size: f32, bbox: BoundingBox, points: [crate::Point; 2]) -> Stroke {
    let mut stroke = pen();
    stroke.bbox = bbox;
    stroke.pen_width = size;
    stroke.points = points.into();
    let saved = stroke.rendering.as_mut().unwrap();
    saved.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Marker4".into());
    saved.advanced_settings = Some("8;".into());
    saved.tool_type_raw = 0;
    saved.properties.top_layer_pen = true;
    saved.style.pen_size = Some(size);
    saved.style.color_argb = Some(0x7303_0303);
    saved.metadata = Some(crate::ink::test_strokes::shape_metadata(bbox));
    stroke
}

fn diagonal_chisel() -> Stroke {
    chisel(
        40.,
        BoundingBox::from_f32_edges([19., 19., 59., 59.]),
        [19., 59.].map(|v| crate::Point { x: v, y: v }),
    )
}

#[test]
fn diagonal_chisel_keeps_pixel_pairs_when_transparent_corners_cross_the_frame() {
    let options = RenderOptions::default();
    let page = StrokeRenderer::new(RenderTheme::for_canvas(false), [100, 100], None, &options);
    let stroke = diagonal_chisel();
    let paint = |frame| {
        let request = StrokeRequest {
            page: &page,
            stroke: &stroke,
            replay_index: None,
        };
        marker::coverage(
            request,
            frame,
            &mut WorkBudget::new(&page.budgets.textures.pdf),
        )
        .unwrap()
        .1
    };
    let frame = BitmapBatch::new(&[stroke.clone().into()], RenderPass::Top)
        .unwrap()
        .frame;
    let trimmed = paint(frame);
    let full = paint(PixelBounds::from_rect([-20., -20., 100., 100.]));
    assert_eq!(trimmed.crop.edges(), [-5, -5, 83, 83]);
    let [x, y] = full.crop.offset(trimmed.crop).unwrap();
    let stride = full.crop.dimensions().unwrap()[0] as usize;
    assert_eq!(trimmed.pixels.len(), 88 * 88);
    assert_eq!(trimmed.pixels[44 * 88 + 44][3], 115);
    for (row, pixels) in trimmed.pixels.as_chunks::<88>().0.iter().enumerate() {
        let start = (row + y) * stride + x;
        assert_eq!(pixels, &full.pixels[start..start + 88]);
    }
}

#[test]
fn a_chisel_with_visible_overhang_falls_back_before_compositing() {
    let options = RenderOptions::default();
    let page = StrokeRenderer::new(RenderTheme::for_canvas(false), [100, 100], None, &options);
    let mut stroke = diagonal_chisel();
    stroke.points[1] = crate::Point { x: 65., y: 65. };
    let mut layer = BitmapBatch::new(&[stroke.clone().into()], RenderPass::Top).unwrap();
    let request = StrokeRequest {
        page: &page,
        stroke: &stroke,
        replay_index: None,
    };
    assert!(layer.add(request).is_none());
    assert!(layer.pixels.is_empty());
}

#[test]
fn ineligible_highlights_leave_the_sampling_budget_for_later_ink() {
    let options = RenderOptions::default();
    let page = StrokeRenderer::new(RenderTheme::for_canvas(false), [100, 100], None, &options);
    let mut unsupported = diagonal_chisel();
    unsupported.rendering.as_mut().unwrap().advanced_settings = Some("7;".into());
    let mut incomplete = diagonal_chisel();
    let saved = incomplete.rendering.as_mut().unwrap();
    saved.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Marker3".into());
    saved.advanced_settings = Some("5;".into());
    incomplete.pressures.clear();
    let mut overlong = diagonal_chisel();
    overlong.points = (0..10_000).map(|i| overlong.points[i % 2]).collect();
    let frame = PixelBounds::from_rect([-5., -5., 83., 83.]);
    let remaining = Cell::new(MAX_STROKE_WORK);
    for stroke in [&unsupported, &incomplete, &overlong] {
        let request = StrokeRequest {
            page: &page,
            stroke,
            replay_index: None,
        };
        assert!(marker::coverage(request, frame, &mut WorkBudget::new(&remaining)).is_none());
        assert_eq!(remaining.get(), MAX_STROKE_WORK);
    }
}

#[test]
fn a_rotated_highlighter_uses_page_points_and_rotates_only_the_frame() {
    let options = RenderOptions::default();
    let page = StrokeRenderer::new(RenderTheme::for_canvas(false), [100, 100], None, &options);
    let mut stroke = chisel(
        18.,
        pen().bbox,
        [
            crate::Point { x: 50., y: -20. },
            crate::Point { x: 50., y: 60. },
        ],
    );
    let saved = stroke.rendering.as_mut().unwrap();
    saved.metadata.as_mut().unwrap().rotation_degrees = Some(270.);
    let request = StrokeRequest {
        page: &page,
        stroke: &stroke,
        replay_index: None,
    };
    let mut layer = BitmapBatch::new(&[stroke.clone().into()], RenderPass::Top).unwrap();
    let [left, top, right, bottom] = layer.frame.edges();
    assert_eq!([left, top, right, bottom], [37, -33, 63, 73]);
    let index = |x: i32, y: i32| ((y - top) * (right - left) + (x - left)) as usize;
    layer.add(request).unwrap();
    assert_eq!(layer.pixels[index(50, 20)][3], 115);
    assert_eq!(layer.pixels[index(58, 20)][3], 115);
    assert_eq!(layer.pixels[index(50, 68)][3], 0);
    layer.add(request).unwrap();
    assert_eq!(layer.pixels[index(50, 20)][3], 178);
}

fn solid_tape(points: &[(f64, f64)]) -> Stroke {
    let mut stroke = saved_pen(0);
    stroke.pen_width = 80.;
    stroke.color = Some(crate::theme::argb_rgb(0xffdb_f0e4));
    stroke.points = points.iter().map(|&(x, y)| crate::Point { x, y }).collect();
    stroke.bbox = points
        .iter()
        .map(|&(x, y)| BoundingBox {
            x_min: x,
            y_min: y,
            x_max: x,
            y_max: y,
        })
        .reduce(BoundingBox::union)
        .unwrap();
    let saved = stroke.rendering.as_mut().unwrap();
    saved.metadata.as_mut().unwrap().bbox = stroke.bbox;
    saved.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.TapePen".into());
    saved.advanced_settings = Some("1;".into());
    saved.tool_type_raw = 0;
    saved.style.pen_size = Some(80.);
    saved.style.fixed_width = Some(80.);
    saved.style.color_argb = Some(0xffdb_f0e4);
    saved.style.pattern_index = Some(1);
    saved.style.pattern_scale = Some(4.);
    stroke
}

fn paint_tape(stroke: &Stroke) -> Option<BitmapBatch> {
    let options = RenderOptions::default();
    let page = StrokeRenderer::new(RenderTheme::for_canvas(false), [120, 120], None, &options);
    let request = StrokeRequest {
        page: &page,
        stroke,
        replay_index: None,
    };
    let mut object = PageObject::from(stroke.clone());
    object.render_layer = crate::ObjectRenderLayer::Masking;
    let mut layer = BitmapBatch::new(&[object], RenderPass::Masking)?;
    layer.add(request)?;
    Some(layer)
}

fn tape_pixel(layer: &BitmapBatch, x: i32, y: i32) -> [u8; 4] {
    let [left, top, right, _] = layer.frame.edges();
    layer.pixels[((y - top) * (right - left) + (x - left)) as usize]
}

#[test]
fn solid_tape_has_an_opaque_face_and_a_separate_translucent_shadow() {
    let stroke = solid_tape(&[(10., 60.), (50., 60.), (90., 60.)]);
    let layer = paint_tape(&stroke).unwrap();
    assert_eq!(layer.frame.edges(), [-74, -24, 174, 144]);
    assert_eq!(tape_pixel(&layer, 50, 60), [0xdb, 0xf0, 0xe4, 255]);
    assert_eq!(tape_pixel(&layer, 50, 100), [0, 0, 0, 51]);
    assert_eq!(tape_pixel(&layer, 50, 102), [0; 4]);
}

#[test]
fn solid_tape_keeps_an_upright_nib_on_taps_and_diagonal_swipes() {
    let tap = solid_tape(&[(50., 60.); 2]);
    let dot = paint_tape(&tap).unwrap();
    assert_eq!(dot.frame.edges(), [-34, -24, 134, 144]);
    assert_eq!(tape_pixel(&dot, 50, 90), [0xdb, 0xf0, 0xe4, 255]);
    assert_eq!(tape_pixel(&dot, 60, 60), [0, 0, 0, 51]);

    let diagonal = solid_tape(&[(10., 20.), (50., 60.), (90., 100.)]);
    let swipe = paint_tape(&diagonal).unwrap();
    assert_eq!(swipe.frame.edges(), [-74, -64, 174, 184]);
    assert_eq!(tape_pixel(&swipe, 50, 60), [0xdb, 0xf0, 0xe4, 255]);
    assert_eq!(tape_pixel(&swipe, 50, 90), [0xdb, 0xf0, 0xe4, 255]);
    assert_eq!(tape_pixel(&swipe, 90, 100), [0xdb, 0xf0, 0xe4, 255]);
    assert_eq!(tape_pixel(&swipe, 100, 100), [0, 0, 0, 51]);
}

#[test]
fn tape_declines_a_stale_frame_instead_of_clipping_the_diagonal() {
    let mut stroke = solid_tape(&[(10., 20.), (50., 20.), (90., 20.)]);
    stroke.points[1].y = 60.;
    stroke.points[2].y = 100.;
    assert!(paint_tape(&stroke).is_none());
}

#[test]
fn tape_masks_reject_nonfinite_points_and_unsupported_transforms() {
    let mut stroke = solid_tape(&[(50., 60.), (90., 100.)]);
    stroke.points[0].x = f64::NAN;
    assert!(paint_tape(&stroke).is_none());
    stroke.points[0].x = 50.;
    stroke
        .rendering
        .as_mut()
        .unwrap()
        .metadata
        .as_mut()
        .unwrap()
        .rotation_degrees = Some(5.);
    assert!(paint_tape(&stroke).is_none());
}

#[test]
fn layer_projection_preserves_tip_texels_in_small_stroke_buffers() {
    use super::super::Stamps;

    let frame = PixelBounds::from_rect([11., 7., 344., 264.]);
    let page = Cell::new(MAX_STROKE_WORK);
    let draw = |stamps| {
        coverage(
            stamps,
            [100., 100.],
            Color { r: 0, g: 0, b: 0 },
            Some(frame),
            &mut WorkBudget::new(&page),
        )
        .unwrap()
    };
    let brush = [[
        99.5 + 1. / 512.,
        100.5,
        3.,
        0.255,
        0.,
        0.5,
        1.,
        0.,
        0.,
        0.,
        0.,
    ]];
    let pencil = [[
        99.25 + 1. / 512.,
        100.5,
        1.5,
        1.5,
        1.,
        0.,
        0.,
        0.6,
        0.8,
        0.4,
        1.,
        0.,
        0.,
        0.,
    ]];
    let brush = draw(Stamps::Brush(&brush));
    let pencil = draw(Stamps::Pencil(&pencil));
    assert_eq!(brush.crop.edges(), [96, 96, 104, 104]);
    assert_eq!(brush.pixels[2 * 8 + 3][3], 178);
    assert_eq!(pencil.crop.edges(), [97, 99, 101, 102]);
    assert_eq!(pencil.pixels[1][3], 0);
    assert_eq!(pencil.pixels[2][3], 62);
}

#[test]
fn each_stroke_takes_the_strongest_stamp_then_paints_over_earlier_ink() {
    let page = Cell::new(MAX_STROKE_WORK);
    let mask = || {
        let stamp = [10.5, 20.5, 1., 1., 0.25, 0.5];
        let layer = PixelBounds::from_rect([4., 14., 96., 26.]);
        radial_coverage(&[stamp, stamp], layer, &mut WorkBudget::new(&page)).unwrap()
    };
    let coverage = mask();
    assert_eq!(coverage.pixels[4][3], 128);
    assert_eq!(coverage.pixels.iter().filter(|p| p[3] != 0).count(), 1);
    let mut batch = BitmapBatch::new(&[pen().into()], RenderPass::Base).unwrap();
    assert_eq!(batch.frame.edges(), [4, 14, 96, 26]);
    let center = 6 * batch.width as usize + 6;
    batch
        .composite(coverage, Color { r: 255, g: 0, b: 0 }, &page)
        .unwrap();
    assert_eq!(batch.pixels[center], [128, 0, 0, 128]);
    batch
        .composite(mask(), Color { r: 0, g: 0, b: 255 }, &page)
        .unwrap();
    assert_eq!(batch.pixels[center], [64, 0, 128, 192]);
}

#[test]
fn frame_rounds_outward_and_stops_at_the_first_visible_image() {
    let mut pencil = pen();
    pencil.rendering.as_mut().unwrap().pen_name =
        Some("com.samsung.android.sdk.pen.pen.preload.Pencil2".into());
    pencil.bbox = BoundingBox {
        x_min: 0.5,
        y_min: -1.25,
        x_max: 12.5,
        y_max: 8.25,
    };
    let mut later = pen();
    later.bbox.x_max = 400.;
    let mut top = later.clone();
    top.rendering.as_mut().unwrap().properties.top_layer_pen = true;
    let image = PageElement::Image {
        bbox: BoundingBox::default(),
        media_index: 0,
    };
    let frame = BitmapBatch::new(
        &[
            pen().into(),
            pencil.into(),
            top.into(),
            image.into(),
            later.into(),
        ],
        RenderPass::Base,
    )
    .unwrap();
    assert_eq!(frame.frame.edges(), [-12, -14, 96, 26]);
    assert!(frame.pixels.is_empty());
}

#[test]
fn vector_line_keeps_its_place_and_contributes_to_both_ink_frames() {
    use crate::render::{
        self,
        tests::{document, page_with_uncolored_stroke},
    };

    let line = render::gradient::tests::hf02_line_with_gradient();
    let far_edge = line.metadata.bbox.y_max.ceil() as i32;
    let mut page = page_with_uncolored_stroke();
    page.width = 640;
    page.height = 640;
    page.objects = vec![pen().into(), PageElement::Line(line).into(), pen().into()];
    let doc = document(page);
    let layout = crate::layout_document(&doc);
    let scenes = render::DocumentTextCache::default().render_layout_page_scenes(
        &doc,
        &[&layout.pages[0]],
        &RenderOptions::default(),
        &crate::fonts::FontBook::default(),
        &mut |_| {},
    );
    let svg = &scenes[0].page.svg;
    let tree = roxmltree::Document::parse(svg).unwrap();
    let images = tree
        .descendants()
        .filter(|n| n.has_tag_name("image"))
        .collect::<Vec<_>>();
    assert_eq!(images.len(), 2);
    for image in &images {
        let edge = |name| image.attribute(name).unwrap().parse::<i32>().unwrap();
        assert_eq!(edge("y") + edge("height"), far_edge);
    }
    let line = tree.descendants().find(|n| n.has_tag_name("line")).unwrap();
    assert!(images[0].range().end <= line.range().start);
    assert!(line.range().end <= images[1].range().start);
}

#[test]
fn unsupported_strokes_split_the_layer_in_stored_order() {
    let options = RenderOptions::default();
    let page = StrokeRenderer::new(RenderTheme::for_canvas(false), [100, 100], None, &options);
    let mut scene = Scene::new(Svg::new().width(100).height(100));
    scene.retain_native_paint();
    let mut pass = page.begin_pass(false);
    let pen = pen();
    let mut other = pen.clone();
    other.color = Some(Color {
        r: 0x12,
        g: 0x34,
        b: 0x56,
    });
    other.rendering.as_mut().unwrap().pen_name = Some("unknown".into());
    let strokes = [&pen, &pen, &other, &pen];
    pass.begin_pdf_batch(&strokes.map(|s| s.clone().into()), RenderPass::Base);
    for stroke in strokes {
        pass.paint(&mut scene, stroke, ObjectPlacement::Native);
    }
    pass.finish_batch(&mut scene);
    let svg = scene.finish();
    assert_eq!(svg.matches("<image").count(), 2);
    let (first, last) = svg.split_once("#123456").unwrap();
    assert!(first.contains("sdocx-bitmap-ink-1"));
    assert!(last.contains("sdocx-bitmap-ink-2"));
}

#[test]
fn an_empty_layer_reserves_its_pixels_before_sampling_ink() {
    let options = RenderOptions::default();
    let page = StrokeRenderer::new(RenderTheme::for_canvas(false), [100, 100], None, &options);
    let pen = pen();
    let request = StrokeRequest {
        page: &page,
        stroke: &pen,
        replay_index: None,
    };
    let mut layer = BitmapBatch::new(&[pen.clone().into()], RenderPass::Base).unwrap();
    let budget = &page.budgets.textures.pdf;
    let allocation = layer.allocation_cost();
    budget.set(allocation - 1);
    assert!(layer.add(request).is_none());
    assert_eq!(budget.get(), allocation - 1);

    budget.set(allocation + pen.points.len() * 8);
    assert!(layer.add(request).is_none());
    assert_eq!(budget.get(), allocation);
    assert!(layer.pixels.is_empty());
}

#[test]
fn one_image_overhead_is_paid_per_layer_even_with_repeated_strokes() {
    let options = RenderOptions::default();
    let page = StrokeRenderer::new(RenderTheme::for_canvas(false), [100, 100], None, &options);
    let pen = pen();
    let request = StrokeRequest {
        page: &page,
        stroke: &pen,
        replay_index: None,
    };
    let mut layer = BitmapBatch::new(&[pen.clone().into()], RenderPass::Base).unwrap();
    let mut scene = Scene::new(Svg::new().width(100).height(100));
    scene.retain_native_paint();
    let budget = &page.budgets.textures.pdf;
    let cost = |layer: &mut BitmapBatch| {
        let before = budget.get();
        layer.add(request).unwrap();
        before - budget.get()
    };
    let first = cost(&mut layer);
    let next = cost(&mut layer);
    assert_eq!(first - next, layer.pixel_count() + super::super::IMAGE_COST);
    layer.flush(&mut scene);
    assert_eq!(cost(&mut layer), first);
}

#[test]
fn stale_sparse_paths_must_fit_the_sampling_budget_before_emitting_stamps() {
    let options = RenderOptions::default();
    let page = StrokeRenderer::new(RenderTheme::for_canvas(false), [100, 100], None, &options);
    let mut pen = pen();
    let mut layer = BitmapBatch::new(&[pen.clone().into()], RenderPass::Base).unwrap();
    pen.points[1].x = 30_010.;
    let budget = &page.budgets.textures.pdf;
    let capacity = layer.allocation_cost() + 512;
    budget.set(capacity);
    let request = StrokeRequest {
        page: &page,
        stroke: &pen,
        replay_index: None,
    };
    assert!(layer.add(request).is_none());
    assert_eq!(budget.get(), capacity - pen.points.len() * 8);
    assert!(layer.pixels.is_empty());
}

#[test]
fn stale_bounds_and_exhausted_budgets_do_not_clip_or_replace_ink() {
    let options = RenderOptions::default();
    let page = StrokeRenderer::new(RenderTheme::for_canvas(false), [100, 100], None, &options);
    let pen = pen();
    let request = StrokeRequest {
        page: &page,
        stroke: &pen,
        replay_index: None,
    };
    let mut stale = BitmapBatch::new(&[saved_pen(0).into()], RenderPass::Base).unwrap();
    let remaining = page.budgets.textures.pdf.get();
    assert!(stale.add(request).is_none());
    assert!(stale.pixels.is_empty());
    assert_eq!(
        page.budgets.textures.pdf.get(),
        remaining - pen.points.len() * 8 - 80
    );
    let mut layer = BitmapBatch::new(&[pen.clone().into()], RenderPass::Base).unwrap();
    layer.add(request).unwrap();
    let first = layer.pixels.clone();
    page.budgets.textures.pdf.set(0);
    assert!(layer.add(request).is_none());
    assert_eq!(layer.pixels, first);
    assert_eq!(
        page.budgets.textures.paint.get(),
        super::super::MAX_PAGE_WORK
    );
    let mut huge = pen;
    huge.bbox.x_max = 4000.;
    huge.bbox.y_max = 4000.;
    assert!(BitmapBatch::new(&[huge.into()], RenderPass::Base).is_none());
}
