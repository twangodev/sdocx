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
