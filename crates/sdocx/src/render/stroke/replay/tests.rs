use crate::render::tests::{document, inkpen2_color_stroke, page_with_uncolored_stroke};
use crate::render::{self, RenderOptions, RenderTheme, render_document_svg};
use crate::{Point, layout_document};

#[test]
fn saved_singleton_strokes_are_not_admitted_to_page_paint_or_replay() {
    let page = page_with_uncolored_stroke();
    let crate::PageObjectContent::Stroke(generic) = page.objects[0].content.leaf() else {
        panic!("expected stroke fixture");
    };
    let mut generic = generic.clone();
    generic.points.truncate(1);
    generic.points[0] = Point { x: 40.0, y: 40.0 };
    generic.pressures.truncate(1);
    generic.timestamps.truncate(1);
    generic.tilts.truncate(1);
    generic.orientations.truncate(1);

    let mut native = inkpen2_color_stroke(0xff00_0000, None);
    native.points.truncate(1);
    native.points[0] = Point { x: 40.0, y: 40.0 };
    native.pressures.truncate(1);
    native.timestamps.truncate(1);
    native.tilts.truncate(1);
    native.orientations.truncate(1);
    let mut chinese = native.clone();
    chinese.rendering.as_mut().unwrap().pen_name = Some("ChineseBrush".into());

    for stroke in [&generic, &chinese, &native] {
        let options = RenderOptions::default();
        let prepared = [
            render::prepare_stroke_for_page(stroke, false),
            render::prepare_stroke_for_page_with_theme(
                stroke,
                RenderTheme::for_canvas(false),
                &options,
            ),
            render::prepare_stroke_for_viewport_with_theme(
                stroke,
                RenderTheme::for_canvas(false),
                &options,
                [100, 100],
            ),
        ];
        for prepared in &prepared {
            assert!(prepared.points.is_empty());
            assert!(prepared.bounds.is_none());
            assert_eq!(prepared.sample_ends.as_deref(), Some(&[0][..]));
        }
        #[cfg(feature = "serde")]
        {
            let serialized = serde_json::to_value(&prepared[1]).unwrap();
            assert_eq!(serialized["points"], serde_json::json!([]));
            assert_eq!(serialized["bounds"], serde_json::Value::Null);
        }

        let mut page = page_with_uncolored_stroke();
        page.objects = vec![stroke.clone().into()];
        let source = document(page);
        let normal = render_document_svg(&source, &RenderOptions::default())[0]
            .svg
            .clone();
        let replay = render::render_layout_page_replay_svg(
            &source,
            &layout_document(&source),
            0,
            &RenderOptions::default(),
        )
        .unwrap()
        .svg;
        assert!(!normal.contains("<path"), "singleton page export painted");
        assert!(!normal.contains("<circle"), "singleton page export painted");
        assert!(!replay.contains("<path"), "singleton replay painted");
        assert!(!replay.contains("<circle"), "singleton replay painted");
        crate::render::tests::assert_empty_replay_stroke(&replay);

        #[cfg(feature = "pdf")]
        {
            let bytes = crate::render_document_pdf(
                &source,
                &RenderOptions::default(),
                &crate::PdfOptions::default(),
            )
            .unwrap();
            let pdf = lopdf::Document::load_mem(&bytes).unwrap();
            let page_id = *pdf.get_pages().values().next().unwrap();
            let content = pdf.get_page_content(page_id).unwrap();
            let mut blank_page = page_with_uncolored_stroke();
            blank_page.objects.clear();
            let blank = document(blank_page);
            let blank_bytes = crate::render_document_pdf(
                &blank,
                &RenderOptions::default(),
                &crate::PdfOptions::default(),
            )
            .unwrap();
            let blank_pdf = lopdf::Document::load_mem(&blank_bytes).unwrap();
            let blank_id = *blank_pdf.get_pages().values().next().unwrap();
            assert_eq!(
                content,
                blank_pdf.get_page_content(blank_id).unwrap(),
                "singleton PDF export must match a page with no stroke"
            );
        }
    }

    let mut coincident = generic.clone();
    coincident.points.push(coincident.points[0]);
    let mut page = page_with_uncolored_stroke();
    page.objects = vec![coincident.into()];
    let svg = render_document_svg(&document(page), &RenderOptions::default())[0]
        .svg
        .clone();
    assert!(
        svg.contains("<polyline"),
        "two-point tap was rejected: {svg}"
    );

    assert_eq!(crate::prepare_stroke(&generic, false).points.len(), 1);
}
