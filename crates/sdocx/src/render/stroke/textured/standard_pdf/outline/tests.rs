use super::*;
use crate::ink::test_strokes::object_metadata;
use crate::render::tests::{plain_text, sha256_hex};
use crate::{NativeLine, NativeShape};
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
    let error: u32 = mask
        .pixels
        .iter()
        .zip(native.into_iter().flatten())
        .map(|(pixel, alpha)| u32::from(pixel[3].abs_diff(alpha)))
        .sum();
    assert!(error <= 1);
}

#[test]
fn unsupported_outlines_keep_the_vector_paint_and_diagnostics() {
    let unsupported: &[fn(&mut NativeShape)] = &[
        |s| s.style.dash = 1,
        |s| s.style.paint = ShapePaint::Gradient,
        |s| s.fill = ShapePaint::Solid(0xffffffff),
        |s| s.text = Some(Box::new(plain_text("label"))),
        |s| s.style.width = f32::INFINITY,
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
}

#[test]
fn an_unavailable_crop_or_mask_budget_never_paints_a_partial_shape() {
    let page = Cell::new(200);
    let shape = PageElement::Shape(diamond());
    let clipped = PixelBounds::from_rect([11., 11., 20., 21.]);
    let full = PixelBounds::from_rect([10., 10., 21., 21.]);
    assert!(coverage(&shape, clipped, &mut WorkBudget::new(&page)).is_none());
    assert_eq!(page.get(), 200);
    assert!(coverage(&shape, full, &mut WorkBudget::new(&page)).is_none());
}

#[test]
fn a_supported_outline_shares_the_pdf_layer_and_keeps_its_svg_path() {
    use crate::ink::test_strokes::saved_pen;
    use crate::render::{
        DocumentTextCache, RenderOptions,
        tests::{document, page_with_uncolored_stroke},
    };

    let mut pen = saved_pen(0);
    pen.bbox = BoundingBox::from_f32_edges([10., 20., 90., 20.]);
    pen.rendering.as_mut().unwrap().metadata = Some(Box::new(object_metadata(pen.bbox)));
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![
        pen.clone().into(),
        PageElement::Shape(diamond()).into(),
        pen.into(),
    ];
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
    assert_eq!(scenes[0].page.svg.matches("<image").count(), 1);
    assert!(!scenes[0].page.svg.contains("<path"));
    let svg = &crate::render_document_svg(&doc, &options)[0].svg;
    assert!(svg.contains("<path"));
    assert!(!svg.contains("sdocx-bitmap-ink-"));
}
