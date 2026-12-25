use super::*;
use crate::ink::test_strokes::object_metadata;
use crate::render::tests::{plain_text, sha256_hex};
use std::cell::Cell;

fn path(commands: &[(u8, &[f64])]) -> Vec<u8> {
    let mut bytes = (commands.len() as u32).to_le_bytes().to_vec();
    for &(verb, coordinates) in commands {
        bytes.push(verb);
        bytes.extend(coordinates.iter().flat_map(|n| n.to_le_bytes()));
    }
    bytes
}

fn diamond() -> NativeShape {
    let bounds = BoundingBox::from_f32_edges([10.25, 10.75, 20.25, 20.75]);
    NativeShape {
        metadata: object_metadata(bounds),
        base_source: None,
        shape_type: 4,
        horizontal_flip: false,
        vertical_flip: false,
        text_editable: true,
        text_area_type: None,
        geometry_bbox: BoundingBox::from_f32_edges([11.75, 12.25, 18.75, 19.25]),
        drawn_bbox: bounds,
        rotation_degrees: 0.,
        control_points: Vec::new(),
        path_data: path(&[
            (1, &[15.25, 12.25]),
            (2, &[18.75, 15.75]),
            (2, &[15.25, 19.25]),
            (2, &[11.75, 15.75]),
            (6, &[]),
        ]),
        style: ShapeStyle::default(),
        fill: ShapePaint::None,
        fill_source: None,
        pen_name_id: None,
        pen_settings_id: None,
        pen_data_field_3_raw: None,
        text: Some(Box::new(plain_text(""))),
    }
}

fn diagonal() -> NativeLine {
    let bounds = BoundingBox::from_f32_edges([-1.375, 7.125, 7.625, 14.125]);
    let begin = [0., 12.75];
    let end = [6.25, 8.5];
    NativeLine {
        metadata: object_metadata(bounds),
        base_source: None,
        line_type: 0,
        routing: 0,
        control_points: Vec::new(),
        begin,
        end,
        geometry_bbox: bounds,
        reference_bbox: BoundingBox::from_f32_edges([0., 8.5, 6.25, 12.75]),
        raw_setting: 0,
        pen_name_id: None,
        legacy_pen_source: None,
        pen_settings_id: None,
        path_data: path(&[(1, &begin), (2, &end)]),
        style: ShapeStyle::default(),
    }
}

fn paint(element: PageElement) -> Option<Coverage> {
    let frame = PixelBounds::from_rect([-5., 0., 100., 100.]);
    let page = Cell::new(1_000_000);
    Some(coverage(&element, frame, &mut WorkBudget::new(&page))?.1)
}

fn alpha_digest(mask: &Coverage) -> String {
    sha256_hex(&mask.pixels.iter().map(|p| p[3]).collect::<Vec<_>>())
}

#[test]
fn polygon_uses_the_fractional_translation_of_the_saved_drawing_bounds() {
    let mask = paint(PageElement::Shape(diamond())).unwrap();
    assert_eq!(mask.crop.edges(), [10, 11, 20, 21]);
    assert_eq!(
        alpha_digest(&mask),
        "a8a8faa14e8427156e06d26ef487dc7f30d7783ea09ebf5aff870c163734482e"
    );
}

#[test]
fn straight_line_keeps_butt_caps_across_the_left_page_edge() {
    let mask = paint(PageElement::Line(diagonal())).unwrap();
    assert_eq!(mask.crop.edges(), [-1, 7, 8, 14]);
    let native = [
        [0, 0, 0, 0, 0, 12, 26, 10, 0],
        [0, 0, 0, 0, 37, 141, 191, 97, 0],
        [0, 0, 5, 71, 193, 243, 224, 115, 14],
        [0, 26, 123, 225, 245, 189, 72, 15, 2],
        [66, 183, 241, 228, 133, 31, 6, 0, 0],
        [72, 209, 200, 89, 15, 1, 0, 0, 0],
        [14, 46, 42, 9, 0, 0, 0, 0, 0],
    ];
    assert_eq!(mask.pixels.len(), native.as_flattened().len());
    let error: u32 = mask
        .pixels
        .iter()
        .zip(native.into_iter().flatten())
        .map(|(pixel, alpha)| u32::from(pixel[3].abs_diff(alpha)))
        .sum();
    assert!(error <= 1);
}

#[test]
fn unsupported_paint_text_and_malformed_paths_decline_bitmap_rendering() {
    let unsupported: &[fn(&mut NativeShape)] = &[
        |s| s.style.dash = 1,
        |s| s.style.paint = ShapePaint::Gradient,
        |s| s.fill = ShapePaint::Solid(0xffffffff),
        |s| s.text = Some(Box::new(plain_text("label"))),
        |s| s.style.width = f32::INFINITY,
        |s| s.geometry_bbox.x_max = f64::MAX,
        |s| s.pen_settings_id = Some(42),
        |s| s.rotation_degrees = 90.,
        |s| s.drawn_bbox.x_min += 1.,
        |s| s.path_data.push(0),
        |s| s.path_data.truncate(35),
        |s| s.path_data[4] = 0xff,
        |s| s.path_data[5..13].copy_from_slice(&f64::NAN.to_le_bytes()),
        |s| s.path_data[5..13].copy_from_slice(&0_f64.to_le_bytes()),
    ];
    for change in unsupported {
        let mut shape = diamond();
        change(&mut shape);
        assert!(paint(PageElement::Shape(shape)).is_none());
    }
    let mut arrow = diagonal();
    arrow.style.end_arrow = [1, 1];
    assert!(paint(PageElement::Line(arrow)).is_none());
    for width in [0.2, 1.] {
        let mut line = diagonal();
        line.style.width = width;
        assert!(paint(PageElement::Line(line)).is_none());
    }
}

#[test]
fn an_unavailable_crop_or_mask_budget_never_paints_a_partial_shape() {
    let page = Cell::new(201);
    let shape = PageElement::Shape(diamond());
    let clipped = PixelBounds::from_rect([11., 11., 20., 21.]);
    let full = PixelBounds::from_rect([10., 10., 21., 21.]);
    assert!(coverage(&shape, clipped, &mut WorkBudget::new(&page)).is_none());
    assert_eq!(page.get(), 201);
    assert!(coverage(&shape, full, &mut WorkBudget::new(&page)).is_none());
}

fn crossing_pen() -> crate::Stroke {
    let mut pen = crate::ink::test_strokes::saved_pen(0);
    pen.bbox = BoundingBox::from_f32_edges([10., 20., 90., 20.]);
    pen.rendering.as_mut().unwrap().metadata = Some(Box::new(object_metadata(pen.bbox)));
    pen
}

fn mixed_page(shape: NativeShape) -> (crate::Document, crate::RenderedPage) {
    render_page(vec![
        crossing_pen().into(),
        PageElement::Shape(shape).into(),
        crossing_pen().into(),
    ])
}

fn render_page(objects: Vec<crate::PageObject>) -> (crate::Document, crate::RenderedPage) {
    use crate::render::{
        DocumentTextCache, RenderOptions,
        tests::{document, page_with_uncolored_stroke},
    };

    let mut page = page_with_uncolored_stroke();
    page.objects = objects;
    let doc = document(page);
    let layout = crate::layout_document(&doc);
    let options = RenderOptions::default();
    let scenes = DocumentTextCache::default().render_layout_page_scenes(
        &doc,
        &[&layout.pages[0]],
        &options,
        &crate::fonts::FontBook::default(),
        &mut |_| {},
    );
    (doc, scenes.into_iter().next().unwrap().page)
}

#[test]
fn a_supported_outline_shares_the_pdf_layer_and_keeps_its_svg_path() {
    let (doc, page) = mixed_page(diamond());
    assert_eq!(page.svg.matches("<image").count(), 1);
    assert!(!page.svg.contains("<path"));
    let pixels = crate::render::tests::rasterize_svg(&page.svg);
    let tip = pixels.pixel(15, 12).unwrap();
    assert_eq!((tip.red(), tip.alpha()), (0, 255));
    let svg = &crate::render_document_svg(&doc, &crate::RenderOptions::default())[0].svg;
    assert!(svg.contains("<path"));
    assert!(!svg.contains("sdocx-bitmap-ink-"));
}

#[test]
fn overlapping_outlines_and_ink_keep_their_saved_order() {
    let mut shape = diamond();
    shape.style.paint = ShapePaint::Solid(0xffff_0000);
    let red: crate::PageObject = PageElement::Shape(shape).into();
    let black: crate::PageObject = crossing_pen().into();
    let crossing = |objects| {
        let (_, page) = render_page(objects);
        assert_eq!(page.svg.matches("<image").count(), 1);
        let pixels = crate::render::tests::rasterize_svg(&page.svg);
        pixels.pixel(15, 19).unwrap().red()
    };
    let red_on_black = crossing(vec![black.clone(), red.clone()]);
    let black_on_red = crossing(vec![red, black]);
    assert!(
        red_on_black > black_on_red,
        "{red_on_black} vs {black_on_red}"
    );
}

#[test]
fn malformed_outlines_preserve_the_vector_diagnostic_between_two_ink_layers() {
    let mut shape = diamond();
    shape.path_data.truncate(8);
    let (_, page) = mixed_page(shape);
    assert_eq!(page.svg.matches("<image").count(), 2);
    assert_eq!(page.geometry_diagnostics.len(), 1);
    assert_eq!(
        page.geometry_diagnostics[0].kind,
        crate::render::GeometryDiagnosticKind::InvalidPath
    );
}

#[test]
fn a_rounded_texture_clips_only_the_overhang_at_the_layer_edge() {
    let mut line = diagonal();
    line.metadata.bbox = BoundingBox::from_f32_edges([-2.25, 7.125, 7.875, 14.125]);
    let element = PageElement::Line(line);
    let full = paint(element.clone()).unwrap();
    assert_eq!(full.crop.edges(), [-2, 7, 9, 14]);
    let page = Cell::new(1_000_000);
    let frame = PixelBounds::from_rect([-3., 7., 8., 15.]);
    let (_, clipped) = coverage(&element, frame, &mut WorkBudget::new(&page)).unwrap();
    assert_eq!(clipped.crop.edges(), [-2, 7, 8, 14]);
    assert_eq!(clipped.pixels.len(), 70);
    for (a, b) in full
        .pixels
        .as_chunks::<11>()
        .0
        .iter()
        .zip(clipped.pixels.as_chunks::<10>().0)
    {
        assert_eq!(&a[..10], b);
    }
}

#[test]
fn texture_origins_on_pixel_centers_round_toward_the_inclusive_edge() {
    for left in [-1.5, -0.5, 0.5] {
        let mut shape = diamond();
        shape.drawn_bbox.x_min = left;
        shape.metadata.bbox = shape.drawn_bbox;
        assert_eq!(
            paint(PageElement::Shape(shape)).unwrap().crop.edges()[0],
            left.floor() as i32
        );
    }
}

#[test]
fn oversized_command_streams_do_not_consume_the_handwriting_budget() {
    let mut shape = diamond();
    shape.path_data = vec![0xff; 50_000];
    let element = PageElement::Shape(shape);
    let frame = PixelBounds::from_rect([0., 0., 30., 30.]);
    let page = Cell::new(100_000);
    assert!(coverage(&element, frame, &mut WorkBudget::new(&page)).is_none());
    assert_eq!(page.get(), 100_000);
}

fn quadratic_path(start: [f64; 2], arcs: &[[[f64; 2]; 2]]) -> Vec<u8> {
    let mut commands = vec![(1, start.as_slice())];
    commands.extend(arcs.iter().map(|arc| (3, arc.as_flattened())));
    commands.push((6, &[]));
    path(&commands)
}

fn ellipse_with_arcs(
    vertical_radius: f64,
    edit: impl FnOnce(&mut Vec<[[f64; 2]; 2]>),
) -> NativeShape {
    use std::f64::consts::{FRAC_PI_4, FRAC_PI_8};
    let (x, y, horizontal_radius) = (49.75, 38.25, 31.);
    let mut shape = diamond();
    shape.shape_type = 1;
    shape.style.width = 3.;
    let bounds = |pad: f64| BoundingBox {
        x_min: x - horizontal_radius - pad,
        x_max: x + horizontal_radius + pad,
        y_min: y - vertical_radius - pad,
        y_max: y + vertical_radius + pad,
    };
    shape.geometry_bbox = bounds(0.);
    shape.drawn_bbox = bounds(1.5);
    shape.metadata.bbox = shape.drawn_bbox;
    let mut arcs: Vec<_> = (0..8)
        .map(|i| {
            let angle = (i + 1) as f64 * FRAC_PI_4;
            let middle = angle - FRAC_PI_8;
            [
                [
                    x + horizontal_radius * middle.cos() / FRAC_PI_8.cos(),
                    y + vertical_radius * middle.sin() / FRAC_PI_8.cos(),
                ],
                [
                    x + horizontal_radius * angle.cos(),
                    y + vertical_radius * angle.sin(),
                ],
            ]
        })
        .collect();
    edit(&mut arcs);
    shape.path_data = quadratic_path([x + horizontal_radius, y], &arcs);
    shape
}

#[test]
fn circles_and_ellipses_match_the_native_quadratic_outline_masks() {
    for (radius, digest) in [
        (
            31.,
            "8419bec50f147ac4fcd24e9483bcc15eb16e21d58e032ae0a6a64fb507aa3d17",
        ),
        (
            23.,
            "6f463c7f8af1da655dd01c6a3ded1e83f93ec1c171cb0620322f1543b5e96caa",
        ),
    ] {
        let mask = paint(PageElement::Shape(ellipse_with_arcs(radius, |_| {}))).unwrap();
        assert_eq!(alpha_digest(&mask), digest, "vertical radius {radius}");
    }
}

#[test]
fn a_smooth_join_reuses_the_previous_inner_endpoint() {
    let shape = ellipse_with_arcs(31., |arcs| {
        let [control, _] = &mut arcs[2];
        control[1] += 0.25;
    });
    let mask = paint(PageElement::Shape(shape)).unwrap();
    assert_eq!(
        alpha_digest(&mask),
        "e5338ad8241bd9648ff6075d25287285a4a98b82319f61e5d9434b39a569ecef"
    );
}

#[test]
fn a_full_samsung_turn_closes_with_a_short_tangent_line() {
    let closing_lines = |shape: &NativeShape| {
        SavedOutline::from_element(&PageElement::Shape(shape.clone()))
            .unwrap()
            .stroke()
            .unwrap()
            .segments()
            .filter(|s| matches!(s, tiny_skia::PathSegment::LineTo(_)))
            .count()
    };
    let mut shape = ellipse_with_arcs(23., |_| {});
    assert_eq!(closing_lines(&shape), 0);
    let [x, y, right, bottom] = shape.geometry_bbox.f32_edges();
    let points = crate::decode::shape::model_arc::expand([x, y, right, bottom, 0., 360.]).unwrap();
    assert_ne!(points[0], *points.last().unwrap());
    let points: Vec<_> = points.iter().map(|p| p.map(f64::from)).collect();
    shape.path_data = quadratic_path(points[0], points[1..].as_chunks::<2>().0);
    assert_eq!(closing_lines(&shape), 2);
    let (_, page) = mixed_page(shape);
    assert_eq!(page.svg.matches("<image").count(), 1);
    assert!(page.geometry_diagnostics.is_empty());
}

#[test]
fn a_short_perpendicular_seam_or_missing_arc_requires_vector_joins() {
    let corner = ellipse_with_arcs(31., |arcs| {
        let [_, end] = arcs.last_mut().unwrap();
        end[0] -= 0.01;
    });
    let open = ellipse_with_arcs(31., |arcs| {
        arcs.pop();
    });
    for shape in [corner, open] {
        assert!(paint(PageElement::Shape(shape)).is_none());
    }
}

#[test]
fn an_internal_cusp_requires_the_vector_fallback_even_with_smooth_joins() {
    let mut shape = ellipse_with_arcs(31., |_| {});
    shape.metadata.bbox = BoundingBox::from_f32_edges([-8., -4., 108., 64.]);
    shape.drawn_bbox = shape.metadata.bbox;
    shape.style.width = 4.;
    shape.path_data = quadratic_path(
        [50., 50.],
        &[
            [[100., 50.], [50., 50.3125]],
            [[20., 50.5], [20., 25.]],
            [[20., 10.], [10., 10.]],
            [[0., 10.], [0., 25.]],
            [[0., 50.], [50., 50.]],
        ],
    );
    let outline = SavedOutline::from_element(&PageElement::Shape(shape)).unwrap();
    assert!(outline.stroke().is_none());
}
