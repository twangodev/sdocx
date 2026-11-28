use super::*;
use crate::{
    ObjectSpanLayoutOption, ObjectType, PlacedImage, RichTextObjectContent, RichTextObjectSpan,
};

#[test]
fn malformed_cell_images_preserve_the_preparation_boundary() {
    #[derive(Debug)]
    enum InvalidImage {
        MissingContent,
        WrongType,
        WrongAnchor,
        Rotated,
        EmptyBounds,
        OverflowBounds,
        NonfiniteBounds,
    }
    let mut source = tests::grid(&[100.0; 2], &[80.0; 2]);
    let content = &mut source.rows[0].cells[0].content;
    content.text = String::from("AV\u{fffc}");
    content.object_spans.push(RichTextObjectSpan {
        object_type: ObjectType::Image,
        object_data: Vec::new(),
        content: Some(RichTextObjectContent::Image(Box::new(PlacedImage {
            bbox: BoundingBox::from_f32_edges([7.25, -3.5, 38.75, 39.75]),
            rotation_degrees: None,
            media_id: None,
            media_index: None,
            crop_rect: None,
            original_bbox: None,
            border_media_id: None,
            original_media_id: None,
            nine_patch: None,
            fill_effect_transparency: 0.0,
        }))),
        text_index_utf16: 2,
        layout_option: ObjectSpanLayoutOption::Inline,
        layout_constraint: ObjectSpanLayoutConstraint::Normal,
    });
    assert!(supports_prepared_content(&source));
    let fonts = crate::fonts::FontBook::default();
    let renderer = TextRenderer::new(Default::default(), &fonts);
    let theme = RenderTheme::for_canvas(false);
    for invalid in [
        InvalidImage::MissingContent,
        InvalidImage::WrongType,
        InvalidImage::WrongAnchor,
        InvalidImage::Rotated,
        InvalidImage::EmptyBounds,
        InvalidImage::OverflowBounds,
        InvalidImage::NonfiniteBounds,
    ] {
        let mut table = source.clone();
        let span = &mut table.rows[0].cells[0].content.object_spans[0];
        match invalid {
            InvalidImage::MissingContent => span.content = None,
            InvalidImage::WrongType => span.object_type = ObjectType::CodeBlock,
            InvalidImage::WrongAnchor => span.text_index_utf16 = 0,
            _ => {
                let Some(RichTextObjectContent::Image(image)) = &mut span.content else {
                    unreachable!()
                };
                match invalid {
                    InvalidImage::Rotated => image.rotation_degrees = Some(15.0),
                    InvalidImage::EmptyBounds => image.bbox.x_max = image.bbox.x_min,
                    InvalidImage::OverflowBounds => image.bbox.x_max = f64::MAX,
                    InvalidImage::NonfiniteBounds => image.bbox.y_min = f64::NAN,
                    _ => unreachable!(),
                }
            }
        }
        assert!(
            !supports_prepared_content(&table),
            "invalid image {invalid:?}"
        );
        assert!(
            prepare_table_drawing(
                &table,
                ObjectSpanLayoutConstraint::Normal,
                [0.0; 2],
                theme,
                &renderer,
            )
            .is_none(),
            "invalid image {invalid:?}",
        );
    }
    assert_eq!(
        source.rows[0].cells[0].content.object_spans[0].text_index_utf16,
        2
    );
    assert!(supports_prepared_content(&source));
}
